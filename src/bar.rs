//! The line at the edge of the window: what the user searches for, or where a link leads.

use std::time::Instant;

use unicode_width::UnicodeWidthStr;

use crate::term::{Link, Place, Search, Seek, Terminal};

/// Characters that can be searched for.
const MAX_SEARCH: usize = 200;

#[derive(Debug, Default)]
pub struct Bar {
    finder: Option<Finder>,
    /// What was searched for with the cursor for selecting, and whether upwards.
    last: Option<(String, bool)>,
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
    /// Where a search with the cursor for selecting began, and whether it goes up.
    origin: Option<(Place, bool)>,
    /// The same for the last step from there.
    from: Option<(Place, bool)>,
    /// It is known what to look for. Keys do not change it any more.
    settled: bool,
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
        self.finder.as_ref().is_some_and(|finder| !finder.settled)
    }

    /// Returns whether that was not open yet. With an `origin` it goes from there in one
    /// direction, up if that is true.
    pub fn open_search(&mut self, origin: Option<(Place, bool)>) -> bool {
        if self.is_searching() {
            return false;
        }
        self.searches += 1;
        self.finder = Some(Finder {
            text: String::new(),
            state: State::Missing,
            origin,
            from: None,
            settled: false,
        });
        true
    }

    /// Returns where it began.
    pub fn close_search(&mut self) -> Option<Place> {
        let finder = self.finder.take()?;
        finder.origin.map(|(place, _)| place)
    }

    /// What to look for is complete. It goes on without the bar.
    pub fn settle(&mut self) {
        match &mut self.finder {
            Some(finder) if !finder.text.is_empty() => {
                finder.settled = true;
                let up = finder.origin.is_some_and(|(_, up)| up);
                self.last = Some((finder.text.clone(), up));
            }
            _ => self.finder = None,
        }
    }

    /// Forgets that nothing was found.
    pub fn dismiss(&mut self) {
        if !self.is_searching() && !self.is_running() {
            self.finder = None;
        }
    }

    pub fn is_running(&self) -> bool {
        let state = self.finder.as_ref().map(|finder| &finder.state);
        matches!(state, Some(State::Running(_)))
    }

    pub fn has_found(&self) -> bool {
        let state = self.finder.as_ref().map(|finder| &finder.state);
        matches!(state, Some(State::Found))
    }

    /// Where the current search began.
    pub fn origin(&self) -> Option<Place> {
        self.finder.as_ref()?.origin.map(|(place, _)| place)
    }

    /// What has to stay with its text when the size changes. [`Bar::resume`] comes next.
    pub fn places(&mut self) -> impl Iterator<Item = &mut Place> {
        let finder = self.finder.iter_mut();
        let places = finder.flat_map(|finder| finder.origin.iter_mut().chain(&mut finder.from));
        places.map(|(place, _)| place)
    }

    /// The cursor is on its way to a match, and the next keys are meant for that place.
    pub fn is_moving(&self) -> bool {
        !self.is_searching() && self.is_running()
    }

    /// Nothing was found, and no key was pressed since.
    pub fn is_in_vain(&self) -> bool {
        let finder = self.finder.as_ref();
        finder.is_some_and(|finder| finder.settled && matches!(finder.state, State::Missing))
    }

    /// Looks for the last text again, in the direction of that search or against it.
    pub fn repeat(&mut self, at: Place, reverse: bool, terminal: &Terminal) {
        if let Some((text, up)) = self.last.clone() {
            self.finder = Some(Finder {
                text,
                state: State::Missing,
                origin: Some((at, up)),
                from: None,
                settled: true,
            });
            self.look(at, up != reverse, terminal);
        }
    }

    /// Goes on from a place instead of the selection.
    pub fn look(&mut self, at: Place, up: bool, terminal: &Terminal) {
        if let Some(finder) = &mut self.finder {
            finder.from = Some((at, up));
            let search = terminal.start_search_at(&finder.text, at, direction(up));
            finder.state = State::Running(search);
        }
    }

    /// Starts a search that goes on once more, because lines have other numbers now.
    pub fn resume(&mut self, terminal: &Terminal) {
        if !self.is_running() {
            return;
        }
        match self.finder.as_ref().and_then(|finder| finder.from) {
            Some((at, up)) => self.look(at, up, terminal),
            None => self.seek(Seek::Here, terminal),
        }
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
                if seek == Seek::Here {
                    finder.from = None;
                }
                let search = match finder.origin {
                    Some((place, up)) if seek == Seek::Here => {
                        terminal.start_search_at(&finder.text, place, direction(up))
                    }
                    _ => terminal.start_search(&finder.text, seek),
                };
                finder.state = State::Running(search);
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
        if self.is_in_vain() {
            self.shown = None;
        } else {
            self.shown.clone_from(&self.link);
        }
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
        if let Some(link) = self.link.as_ref().filter(|_| !self.is_in_vain()) {
            return (format!(" {}", link.shown(cols)), None);
        }
        let Some(finder) = &self.finder else {
            return (String::new(), None);
        };
        if finder.settled && !matches!(finder.state, State::Missing) {
            return (String::new(), None);
        }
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

fn direction(up: bool) -> Seek {
    if up { Seek::Up } else { Seek::Down }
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
        assert!(bar.open_search(None));
        assert!(!bar.open_search(None), "it is open");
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
    fn searching_from_a_cursor() {
        let mut terminal = terminal("ab abc ab\r\nabc");
        let start = |terminal: &Terminal| terminal.selection().map(|span| span.start);
        let place = |line, col| Place { line, col };
        let mut bar = Bar::default();
        bar.open_search(Some((place(0, 0), false)));
        bar.insert("ab", &terminal);
        finish(&mut bar, &mut terminal);
        assert_eq!(start(&terminal), Some((0, 3)), "not the one at the cursor");
        bar.insert("c", &terminal);
        finish(&mut bar, &mut terminal);
        assert_eq!(start(&terminal), Some((0, 3)), "still from the cursor");
        bar.settle();
        assert!(!bar.is_searching());
        assert_eq!(bar.text(40, ""), (String::new(), None));
        bar.repeat(place(0, 3), false, &terminal);
        finish(&mut bar, &mut terminal);
        assert_eq!(start(&terminal), Some((1, 0)));
        bar.repeat(place(1, 0), true, &terminal);
        finish(&mut bar, &mut terminal);
        assert_eq!(start(&terminal), Some((0, 3)));
        assert!(bar.open_search(Some((place(1, 0), true))));
        bar.insert("ab", &terminal);
        finish(&mut bar, &mut terminal);
        assert_eq!(start(&terminal), Some((0, 7)), "upwards");
        bar.insert("x", &terminal);
        finish(&mut bar, &mut terminal);
        bar.settle();
        assert!(bar.text(40, "").0.contains("not found"));
        assert_eq!(bar.close_search(), Some(place(1, 0)));
        assert_eq!(bar.text(40, ""), (String::new(), None));
    }

    #[test]
    fn the_last_search_is_remembered() {
        let mut terminal = terminal("ab ab ab");
        let start = |terminal: &Terminal| terminal.selection().map(|span| span.start);
        let at = |col| Place { line: 0, col };
        let mut bar = Bar::default();
        bar.repeat(at(0), false, &terminal);
        assert!(!bar.is_running(), "there is none");
        bar.open_search(Some((at(0), false)));
        bar.settle();
        assert_eq!(
            bar.text(40, ""),
            (String::new(), None),
            "nothing to look for"
        );
        bar.open_search(Some((at(0), false)));
        bar.insert("ab", &terminal);
        bar.settle();
        assert!(bar.is_running(), "still");
        finish(&mut bar, &mut terminal);
        bar.open_search(Some((at(3), false)));
        bar.insert("x", &terminal);
        assert_eq!(bar.close_search(), Some(at(3)));
        bar.repeat(at(3), false, &terminal);
        finish(&mut bar, &mut terminal);
        assert_eq!(start(&terminal), Some((0, 6)));
        bar.open_search(Some((at(0), false)));
        bar.insert("ab", &terminal);
        finish(&mut bar, &mut terminal);
        // From the match on, whatever is selected.
        terminal.clear_selection();
        bar.look(at(3), false, &terminal);
        finish(&mut bar, &mut terminal);
        assert_eq!(start(&terminal), Some((0, 6)));
    }

    #[test]
    fn a_resize_moves_a_search_that_goes_on() {
        let mut terminal = terminal(&format!("{}\r\nab\r\nab\r\nab", "x".repeat(70)));
        let mut bar = Bar::default();
        bar.open_search(Some((Place { line: 2, col: 0 }, false)));
        bar.insert("ab", &terminal);
        terminal.resize_with(Size::new(10, 3), bar.places());
        bar.resume(&terminal);
        finish(&mut bar, &mut terminal);
        // Seven rows of x, and the match after the one at the cursor.
        assert_eq!(terminal.selection().map(|span| span.start), Some((8, 0)));
        assert_eq!(bar.close_search(), Some(Place { line: 7, col: 0 }));
    }

    #[test]
    fn a_hidden_address_does_not_open() {
        let mut terminal = terminal("https://a.example");
        let at = Place { line: 0, col: 0 };
        let mut bar = Bar::default();
        bar.open_search(Some((at, false)));
        bar.insert("absent", &terminal);
        bar.settle();
        finish(&mut bar, &mut terminal);
        bar.set_link(terminal.link_at(Point { row: 0, col: 0 }));
        assert!(bar.text(40, "").0.contains("not found"));
        bar.was_shown();
        assert_eq!(bar.visible_address(), None);
        bar.dismiss();
        assert!(bar.text(40, "").0.contains("a.example"));
        assert_eq!(bar.visible_address(), None, "not shown yet");
        bar.was_shown();
        assert!(bar.visible_address().is_some());
    }

    #[test]
    fn late_text_belongs_to_the_search_that_asked_for_it() {
        let mut bar = Bar::default();
        assert_eq!(bar.target(), None);
        bar.open_search(None);
        let first = bar.target();
        assert!(first.is_some());
        bar.close_search();
        assert_eq!(bar.target(), None);
        bar.open_search(None);
        assert_ne!(bar.target(), first);
    }

    #[test]
    fn only_a_visible_address_opens() {
        let link = |address: &str| {
            let text = format!("\x1b]8;;{address}\x1b\\a");
            terminal(&text).link_at(Point { row: 0, col: 0 })
        };
        let mut bar = Bar::default();
        bar.open_search(None);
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
