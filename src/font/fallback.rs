//! Looks characters up in the system fonts on a background thread.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use fontdb::{Database, FaceInfo, ID, Source, Style};
use swash::FontRef;
use swash::scale::ScaleContext;
use tracing::{debug, info, warn};

use super::raster::{self, Request};
use super::{FontError, Glyph, GlyphKey, glyph_id};

type Notify = Arc<dyn Fn() + Send + Sync>;

/// Front of the lookup thread, which is started by the first request.
pub(super) struct Fallback {
    state: State,
    /// Requests of older generations are stale.
    generation: u64,
    notify: Notify,
}

enum State {
    Idle {
        families: Vec<String>,
        database: Option<Database>,
    },
    Running {
        requests: Sender<(u64, Request)>,
        results: Receiver<(u64, GlyphKey, Glyph)>,
    },
    Failed,
}

impl Fallback {
    pub fn new(families: Vec<String>, database: Option<Database>, notify: Notify) -> Self {
        Self {
            state: State::Idle { families, database },
            generation: 0,
            notify,
        }
    }

    /// Asks for a glyph. Returns false if that is impossible. The caller must not ask for
    /// the same glyph again while it is pending, which also bounds the queue.
    pub fn request(&mut self, request: Request) -> bool {
        if let State::Idle { families, database } = &mut self.state {
            let families = std::mem::take(families);
            let database = database.take();
            self.state = start(families, database, Arc::clone(&self.notify));
        }
        match &self.state {
            State::Running { requests, .. } => requests.send((self.generation, request)).is_ok(),
            State::Idle { .. } | State::Failed => false,
        }
    }

    pub fn forget_pending(&mut self) {
        self.generation += 1;
    }

    pub fn take_delivered(&mut self) -> Vec<(GlyphKey, Glyph)> {
        match &self.state {
            State::Running { results, .. } => results
                .try_iter()
                .filter(|(generation, ..)| *generation == self.generation)
                .map(|(_, key, glyph)| (key, glyph))
                .collect(),
            State::Idle { .. } | State::Failed => Vec::new(),
        }
    }
}

fn start(families: Vec<String>, database: Option<Database>, notify: Notify) -> State {
    let (requests, request_receiver) = mpsc::channel::<(u64, Request)>();
    let (result_sender, results) = mpsc::channel();
    let thread = thread::Builder::new().name("fonts".into()).spawn(move || {
        let mut finder = Finder::new(database.unwrap_or_else(scan), &families);
        // Ends when the front is dropped.
        for (generation, request) in request_receiver {
            let glyph = finder.draw(&request);
            if result_sender
                .send((generation, request.key, glyph))
                .is_err()
            {
                return;
            }
            notify();
        }
    });
    match thread {
        Ok(_) => State::Running { requests, results },
        Err(error) => {
            warn!(%error, "cannot start the font thread");
            State::Failed
        }
    }
}

pub(super) fn scan() -> Database {
    let start = Instant::now();
    let mut database = Database::new();
    database.load_system_fonts();
    info!(faces = database.len(), elapsed = ?start.elapsed(), "scanned system fonts");
    database
}

/// Reads the regular face of an installed family.
pub(super) fn load_family(
    database: &Database,
    family: &str,
) -> Result<(Vec<u8>, usize), FontError> {
    let face = database
        .faces()
        .filter(|face| has_family(face, family))
        .min_by_key(|face| irregularity(face))
        .ok_or_else(|| FontError::UnknownFamily(family.to_owned()))?;
    let data = match &face.source {
        Source::File(path) | Source::SharedFile(path, _) => {
            std::fs::read(path).map_err(|source| FontError::Read {
                path: path.display().to_string(),
                source,
            })?
        }
        Source::Binary(data) => data.as_ref().as_ref().to_vec(),
    };
    Ok((data, face.index as usize))
}

fn has_family(face: &FaceInfo, family: &str) -> bool {
    face.families
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case(family))
}

/// Zero for the regular face of a family, more the further a face is from it.
fn irregularity(face: &FaceInfo) -> u32 {
    let slanted = u32::from(face.style != Style::Normal);
    let stretched = u32::from(face.stretch.to_number().abs_diff(5));
    u32::from(face.weight.0.abs_diff(400)) + 1000 * slanted + 1000 * stretched
}

/// Families with Chinese, Japanese and Korean glyphs, preferred ones first. The same
/// character looks different per language, so the locale decides.
fn cjk_families(locale: &str) -> Vec<String> {
    let region = if locale.starts_with("ja") {
        "JP"
    } else if locale.starts_with("ko") {
        "KR"
    } else if locale.starts_with("zh_HK") {
        "HK"
    } else if locale.starts_with("zh_TW") {
        "TC"
    } else {
        "SC"
    };
    let mut families: Vec<String> = [
        "Noto Sans Mono CJK",
        "Noto Sans CJK",
        "Source Han Mono",
        "Source Han Sans",
        "Noto Sans",
    ]
    .iter()
    .map(|family| format!("{family} {region}"))
    .collect();
    if region == "JP" {
        // The Japanese editions carry no suffix.
        families.extend(["Source Han Mono".into(), "Source Han Sans".into()]);
    }
    families
}

fn locale() -> String {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default()
}

struct Finder {
    database: Database,
    /// Faces in the order they are tried.
    order: Vec<ID>,
    /// Which face has a character, if any.
    found: HashMap<char, Option<ID>>,
    context: ScaleContext,
}

impl Finder {
    fn new(database: Database, families: &[String]) -> Self {
        let preferred: Vec<String> = families
            .iter()
            .cloned()
            .chain(cjk_families(&locale()))
            .collect();
        let rank = |face: &FaceInfo| {
            preferred
                .iter()
                .position(|family| has_family(face, family))
                .unwrap_or(preferred.len())
        };
        let mut faces: Vec<&FaceInfo> = database.faces().collect();
        faces.sort_by_cached_key(|face| {
            let family = face.families.first().map(|(name, _)| name.clone());
            (rank(face), !face.monospaced, irregularity(face), family)
        });
        let order = faces.into_iter().map(|face| face.id).collect();
        Self {
            database,
            order,
            found: HashMap::new(),
            context: ScaleContext::new(),
        }
    }

    fn face_for(&mut self, c: char) -> Option<ID> {
        if let Some(found) = self.found.get(&c) {
            return *found;
        }
        let found = self.order.iter().copied().find(|id| {
            self.database
                .with_face_data(*id, |data, index| {
                    FontRef::from_index(data, index as usize)
                        .is_some_and(|font| glyph_id(&font, c).is_some())
                })
                .unwrap_or(false)
        });
        if found.is_none() {
            debug!("a character is missing from every font");
        }
        self.found.insert(c, found);
        found
    }

    fn draw(&mut self, request: &Request) -> Glyph {
        let Some(face) = self.face_for(request.key.c) else {
            return Glyph::default();
        };
        let position = self.order.iter().position(|id| *id == face).unwrap_or(0) as u64;
        let context = &mut self.context;
        self.database
            .with_face_data(face, |data, index| {
                let font = FontRef::from_index(data, index as usize)?;
                let id = glyph_id(&font, request.key.c)?;
                Some(raster::draw(context, font, [position, 0], id, request))
            })
            .flatten()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_selects_the_glyph_shapes() {
        assert_eq!(cjk_families("ja_JP.UTF-8")[1], "Noto Sans CJK JP");
        assert_eq!(cjk_families("zh_TW.UTF-8")[1], "Noto Sans CJK TC");
        assert_eq!(cjk_families("zh_CN.UTF-8")[1], "Noto Sans CJK SC");
        assert_eq!(cjk_families("en_US.UTF-8")[1], "Noto Sans CJK SC");
    }

    #[test]
    fn configured_families_come_first() {
        let first_family = |families: &[String]| {
            let mut finder = Finder::new(scan(), families);
            let face = finder.face_for('直').unwrap();
            finder.database.face(face).unwrap().families[0].0.clone()
        };
        assert_eq!(
            first_family(&["Noto Sans CJK JP".into()]),
            "Noto Sans CJK JP"
        );
        assert_eq!(
            first_family(&["Noto Sans CJK TC".into()]),
            "Noto Sans CJK TC"
        );
    }
}
