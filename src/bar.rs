//! The line at the edge of the window: what the user searches for, or where a link leads.

use std::time::Instant;

use unicode_width::UnicodeWidthStr;

use crate::term::{Link, Search, Seek, Terminal};

/// Characters that can be searched for.
const MAX_SEARCH: usize = 200;

#[derive(Debug, Default)]
pub struct Bar {
    finder: Option<Finder>,
    /// How often searching was started.
    searches: u64,
    /// Under the pointer.
    link: Option<Link>,
    /// The one in the last picture.
    shown: Option<Link>,
}

#[derive(Debug)]
struct Finder {
    text: String,
    state: State,
}

#[derive(Debug)]
enum State {
    Running(Search),
    Found,
    Missing,
}

/// Whether a search goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Idle,
    More,
    /// The result is new.
    Done,
}

impl Bar {
    pub fn is_searching(&self) -> bool {
        self.finder.is_some()
    }

    /// Returns whether that was not open yet.
    pub fn open_search(&mut self) -> bool {
        if self.is_searching() {
            return false;
        }
        self.searches += 1;
        self.finder = Some(Finder {
            text: String::new(),
            state: State::Missing,
        });
        true
    }

    pub fn close_search(&mut self) {
        self.finder = None;
    }

    /// Stands for the search that is open now, for text that arrives later.
    pub fn target(&self) -> Option<u64> {
        self.is_searching().then_some(self.searches)
    }

    /// Adds to what is searched for and looks for it.
    pub fn insert(&mut self, text: &str, terminal: &Terminal) {
        if let Some(finder) = &mut self.finder {
            let room = MAX_SEARCH.saturating_sub(finder.text.chars().count());
            let text = text.chars().filter(|c| !c.is_control()).take(room);
            finder.text.extend(text);
        }
        self.seek(Seek::Here, terminal);
    }

    /// Removes the last character.
    pub fn erase(&mut self, terminal: &Terminal) {
        if let Some(finder) = &mut self.finder {
            finder.text.pop();
        }
        self.seek(Seek::Here, terminal);
    }

    /// Starts to look for the text. [`Bar::advance`] does the work.
    pub fn seek(&mut self, seek: Seek, terminal: &Terminal) {
        if let Some(finder) = &mut self.finder {
            // Going on from a match that is not known yet makes no sense.
            if seek == Seek::Here || !matches!(finder.state, State::Running(_)) {
                finder.state = State::Running(terminal.start_search(&finder.text, seek));
            }
        }
    }

    /// Searches until `until` at the latest.
    pub fn advance(&mut self, terminal: &mut Terminal, until: Instant) -> Progress {
        let Some(finder) = &mut self.finder else {
            return Progress::Idle;
        };
        let State::Running(search) = &mut finder.state else {
            return Progress::Idle;
        };
        finder.state = match terminal.search(search, until) {
            None => return Progress::More,
            Some(true) => State::Found,
            Some(false) => State::Missing,
        };
        Progress::Done
    }

    pub fn link(&self) -> Option<&Link> {
        self.link.as_ref()
    }

    /// Returns whether it is another one.
    pub fn set_link(&mut self, link: Option<Link>) -> bool {
        let changed = self.link != link;
        self.link = link;
        changed
    }

    /// Call when a picture with the bar was shown.
    pub fn was_shown(&mut self) {
        self.shown.clone_from(&self.link);
    }

    /// The address to open with a click. Programs can replace a link after the last picture, so
    /// it must be the one that the user saw.
    pub fn visible_address(&self) -> Option<&str> {
        let link = self.link.as_ref()?;
        (self.shown.as_ref() == Some(link)).then_some(&*link.address)
    }

    /// What is in the bar, empty without one, and the column where text is inserted.
    pub fn text(&self, cols: usize, preedit: &str) -> (String, Option<usize>) {
        let cols = cols.saturating_sub(1);
        // The text of a link may say something else than where it leads.
        if let Some(link) = &self.link {
            return (format!(" {}", link.shown(cols)), None);
        }
        let Some(finder) = &self.finder else {
            return (String::new(), None);
        };
        let before = format!(" Search: {}", finder.text);
        let note = match finder.state {
            State::Missing if !finder.text.is_empty() => "  (not found)",
            State::Running(_) => "  ...",
            _ => "",
        };
        let text = format!("{before}{preedit}_{note}");
        // If it is too long, its end is visible.
        let hidden = text.width().saturating_sub(cols + 1);
        (text, Some(before.width().saturating_sub(hidden)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::term::{Point, ReportedColors, Size};

    fn terminal(text: &str) -> Terminal {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        let mut terminal = Terminal::new(Size::new(40, 3), 1000, colors);
        terminal.feed(text.as_bytes());
        terminal
    }

    fn finish(bar: &mut Bar, terminal: &mut Terminal) {
        let until = Instant::now() + Duration::from_secs(60);
        assert_eq!(bar.advance(terminal, until), Progress::Done);
        assert_eq!(bar.advance(terminal, until), Progress::Idle);
    }

    #[test]
    fn searching() {
        let mut terminal = terminal("one two\r\none");
        let mut bar = Bar::default();
        bar.insert("x", &terminal);
        assert_eq!(bar.text(40, ""), (String::new(), None));
        assert!(bar.open_search());
        assert!(!bar.open_search(), "it is open");
        assert_eq!(bar.text(40, ""), (" Search: _".into(), Some(9)));
        bar.insert("on\x1be\n", &terminal);
        assert_eq!(
            bar.text(40, "ni"),
            (" Search: oneni_  ...".into(), Some(12))
        );
        finish(&mut bar, &mut terminal);
        assert_eq!(bar.text(40, ""), (" Search: one_".into(), Some(12)));
        bar.seek(Seek::Up, &terminal);
        finish(&mut bar, &mut terminal);
        assert_eq!(terminal.selection().map(|span| span.start), Some((0, 0)));
        bar.insert("x", &terminal);
        // The match before it is not known.
        bar.seek(Seek::Down, &terminal);
        finish(&mut bar, &mut terminal);
        assert!(bar.text(40, "").0.ends_with("onex_  (not found)"));
        bar.erase(&terminal);
        finish(&mut bar, &mut terminal);
        assert!(terminal.selection().is_some());
        bar.insert(&"y".repeat(500), &terminal);
        assert_eq!(bar.text(40, "").1, Some(34), "before _ and ...");
        assert!(bar.text(40, "").0.len() < 250);
    }

    #[test]
    fn late_text_belongs_to_the_search_that_asked_for_it() {
        let mut bar = Bar::default();
        assert_eq!(bar.target(), None);
        bar.open_search();
        let first = bar.target();
        assert!(first.is_some());
        bar.close_search();
        assert_eq!(bar.target(), None);
        bar.open_search();
        assert_ne!(bar.target(), first);
    }

    #[test]
    fn only_a_visible_address_opens() {
        let link = |address: &str| {
            let text = format!("\x1b]8;;{address}\x1b\\a");
            terminal(&text).link_at(Point { row: 0, col: 0 })
        };
        let mut bar = Bar::default();
        bar.open_search();
        assert!(bar.set_link(link("https://good.example")));
        assert_eq!(bar.visible_address(), None, "not shown yet");
        assert_eq!(bar.text(40, "").0, " https://good.example");
        bar.was_shown();
        assert!(!bar.set_link(link("https://good.example")));
        assert_eq!(bar.visible_address(), Some("https://good.example"));
        assert!(bar.set_link(link("https://evil.example")));
        assert_eq!(bar.visible_address(), None, "replaced since");
        assert!(bar.set_link(None));
        assert_eq!(bar.visible_address(), None);
        assert!(bar.text(40, "").0.starts_with(" Search"));
    }
}
