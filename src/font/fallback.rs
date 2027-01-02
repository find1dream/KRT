//! Looks characters up in the system fonts on a background thread.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use fontdb::{Database, FaceInfo, ID, Source, Style};
use swash::FontRef;
use swash::scale::ScaleContext;
use tracing::{debug, info, warn};
use unicode_width::UnicodeWidthChar;

use super::raster::{self, Request};
use super::{FontError, Glyph, GlyphKey, glyph_id, sequence};

/// Glyphs waiting to be drawn; if there are more, the oldest are given up.
const MAX_WAITING: usize = 4096;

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
        /// Without a request: everything of older generations is stale.
        requests: Sender<(u64, Option<Request>)>,
        /// Without a glyph: given up, ask again if it is still needed.
        results: Receiver<(u64, GlyphKey, Option<Glyph>)>,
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
    /// the same glyph again while it is pending.
    pub fn request(&mut self, request: Request) -> bool {
        if let State::Idle { families, database } = &mut self.state {
            let families = std::mem::take(families);
            let database = database.take();
            self.state = start(families, database, Arc::clone(&self.notify));
        }
        match &self.state {
            State::Running { requests, .. } => {
                requests.send((self.generation, Some(request))).is_ok()
            }
            State::Idle { .. } | State::Failed => false,
        }
    }

    pub fn forget_pending(&mut self) {
        self.generation += 1;
        if let State::Running { requests, .. } = &self.state {
            // Fails only if the thread is gone, which the next request reports.
            let _ = requests.send((self.generation, None));
        }
    }

    /// Finished glyphs, and keys without one that were given up.
    pub fn take_delivered(&mut self) -> Vec<(GlyphKey, Option<Glyph>)> {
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
    let (requests, request_receiver) = mpsc::channel();
    let (result_sender, results) = mpsc::channel();
    let thread = thread::Builder::new().name("fonts".into()).spawn(move || {
        let mut finder = Finder::new(database.unwrap_or_else(scan), &families);
        serve(&request_receiver, &result_sender, &mut finder, &notify);
    });
    match thread {
        Ok(_) => State::Running { requests, results },
        Err(error) => {
            warn!(%error, "cannot start the font thread");
            State::Failed
        }
    }
}

/// Draws the newest request first: that one is most likely still on the screen. Ends when the
/// front is dropped.
fn serve(
    requests: &Receiver<(u64, Option<Request>)>,
    results: &Sender<(u64, GlyphKey, Option<Glyph>)>,
    finder: &mut Finder,
    notify: &Notify,
) {
    let mut waiting: VecDeque<Request> = VecDeque::new();
    let mut current = 0;
    loop {
        let first = if waiting.is_empty() {
            match requests.recv() {
                Ok(first) => Some(first),
                Err(_) => return,
            }
        } else {
            None
        };
        for (generation, request) in first.into_iter().chain(requests.try_iter()) {
            if generation != current {
                current = generation;
                waiting.clear();
            }
            waiting.extend(request);
            if waiting.len() > MAX_WAITING
                && let Some(old) = waiting.pop_front()
                && results.send((current, old.key, None)).is_err()
            {
                return;
            }
        }
        let Some(request) = waiting.pop_back() else {
            continue;
        };
        let glyph = finder.draw(&request);
        if results.send((current, request.key, Some(glyph))).is_err() {
            return;
        }
        notify();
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
fn is_for_emoji(face: &FaceInfo) -> bool {
    let mut names = face.families.iter().map(|(name, _)| name);
    names.any(|name| name.to_lowercase().contains("emoji"))
}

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

/// Whether a character may be a picture by default. In these blocks those are two cells wide, as
/// are a few others that emoji fonts do not have.
fn is_emoji(c: char) -> bool {
    matches!(c, '\u{2300}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}') && c.width() == Some(2)
}

struct Finder {
    database: Database,
    /// Faces in the order they are tried.
    order: Vec<ID>,
    /// Faces made for emoji. Others have some of them too, but without colours.
    emoji: Vec<ID>,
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
            (
                rank(face),
                is_for_emoji(face),
                !face.monospaced,
                irregularity(face),
                family,
            )
        });
        let emoji = faces.iter().filter(|face| is_for_emoji(face));
        let emoji = emoji.map(|face| face.id).collect();
        let order = faces.into_iter().map(|face| face.id).collect();
        Self {
            database,
            order,
            emoji,
            found: HashMap::new(),
            context: ScaleContext::new(),
        }
    }

    fn draw(&mut self, request: &Request) -> Glyph {
        if let Some(text) = &request.text {
            return self.draw_sequence(text, request);
        }
        let c = request.key.c;
        if let Some(found) = self.found.get(&c) {
            let glyph = found.and_then(|face| self.draw_with(face, request));
            return glyph.unwrap_or_default();
        }
        let emoji = is_emoji(c);
        let first = if emoji { self.emoji.as_slice() } else { &[] };
        let faces: Vec<ID> = first.iter().chain(&self.order).copied().collect();
        for face in faces {
            let Some(glyph) = self.draw_with(face, request) else {
                continue;
            };
            // Some fonts have emoji in a format that is not supported.
            if emoji && glyph.coverage.is_empty() {
                continue;
            }
            self.found.insert(c, Some(face));
            return glyph;
        }
        debug!("a character is missing from every font");
        self.found.insert(c, None);
        Glyph::default()
    }

    /// Blank unless a font has one picture for all characters together.
    fn draw_sequence(&mut self, text: &str, request: &Request) -> Glyph {
        for (index, face) in self.emoji.iter().enumerate() {
            let context = &mut self.context;
            let draw = |data: &[u8], face: u32| {
                let font = FontRef::from_index(data, face as usize)?;
                let id = [index as u64, 1];
                let glyph = sequence::glyph(data, face, text)?;
                let drawn = raster::draw(context, font, id, glyph, request);
                (!drawn.coverage.is_empty()).then_some(drawn)
            };
            if let Some(glyph) = self.database.with_face_data(*face, draw).flatten() {
                return glyph;
            }
        }
        debug!("no font has a picture for a sequence");
        Glyph::default()
    }

    /// Nothing if the font does not have the character.
    fn draw_with(&mut self, face: ID, request: &Request) -> Option<Glyph> {
        let position = self.order.iter().position(|id| *id == face).unwrap_or(0) as u64;
        let context = &mut self.context;
        let draw = |data: &[u8], index: u32| {
            let font = FontRef::from_index(data, index as usize)?;
            let id = glyph_id(&font, request.key.c)?;
            Some(raster::draw(context, font, [position, 0], id, request))
        };
        self.database.with_face_data(face, draw).flatten()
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

    fn request(c: char) -> Request {
        Request {
            key: GlyphKey {
                c,
                bold: false,
                italic: false,
                wide: false,
                sequence: 0,
            },
            text: None,
            pixels: 20.0,
            metrics: crate::font::Metrics {
                cell: (11, 20),
                baseline: 16,
                stroke: 1,
            },
        }
    }

    /// A file full of characters that no font has must not delay what comes after it.
    #[test]
    fn the_latest_glyphs_come_first() {
        let (sender, ready) = mpsc::channel();
        let notify = move || {
            let _ = sender.send(());
        };
        let mut fallback = Fallback::new(Vec::new(), None, Arc::new(notify));
        let flood = (0xf0000..).filter_map(char::from_u32).take(3 * MAX_WAITING);
        for c in flood.chain(['中']) {
            assert!(fallback.request(request(c)));
        }
        let wait = std::time::Duration::from_secs(60);
        let start = Instant::now();
        let mut given_up = 0;
        let mut arrived = false;
        while !arrived {
            ready.recv_timeout(wait).unwrap();
            for (key, glyph) in fallback.take_delivered() {
                given_up += usize::from(glyph.is_none());
                arrived |= key.c == '中' && glyph.is_some();
            }
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        // Reported, so that they can be asked for again.
        assert!(given_up >= MAX_WAITING, "{given_up}");

        // What was asked for before a change of size is not drawn at all.
        fallback.forget_pending();
        let start = Instant::now();
        assert!(fallback.request(request('文')));
        while !fallback
            .take_delivered()
            .iter()
            .any(|(key, _)| key.c == '文')
        {
            ready.recv_timeout(wait).unwrap();
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn configured_families_come_first() {
        let first_family = |families: &[String]| {
            let mut finder = Finder::new(scan(), families);
            finder.draw(&request('直'));
            let face = finder.found[&'直'].unwrap();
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
