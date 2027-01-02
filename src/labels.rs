//! Labels for what can be opened or copied, to choose it with the keyboard.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use crate::input::Modifiers;
use crate::input::keyboard::{Key, Special};
use crate::term::{Cell, Color, Flags, Place, Terminal};

/// Letters that are easy to reach come first.
const LETTERS: &str = "sadfjklewcmpgh";
/// More would hide the text.
const MAX_TARGETS: usize = 500;
/// How far something is followed out of the view.
const MAX_ROWS: usize = 20;
/// Shorter numbers are seldom those of commits.
const COMMIT: std::ops::RangeInclusive<usize> = 7..=40;

/// Something in the view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Where it begins, as far as it can be seen.
    pub at: Place,
    /// The cell after it.
    pub end: Place,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Address {
        address: Arc<str>,
        /// The text is the address. Otherwise it may pretend to lead somewhere else.
        plain: bool,
    },
    /// A path or the number of a commit.
    Text(String),
}

impl Target {
    pub fn text(&self) -> &str {
        match &self.what {
            What::Address { address, .. } => address,
            What::Text(text) => text,
        }
    }
}

/// What a key leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// It goes on.
    Open,
    Chosen(Target),
    Cancelled,
}

#[derive(Debug)]
pub struct Labels {
    targets: Vec<(String, Target)>,
    typed: String,
    /// There was a picture with them.
    shown: bool,
    /// Also addresses are copied.
    pub copy: bool,
}

/// A label to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label<'a> {
    pub at: Place,
    /// The cell after what it names.
    pub end: Place,
    pub text: &'a str,
    /// How many of its letters were typed.
    pub typed: usize,
}

impl Labels {
    /// Nothing if there is nothing to choose.
    pub fn new(terminal: &Terminal, copy: bool) -> Option<Self> {
        let targets = named(terminal);
        (!targets.is_empty()).then_some(Self {
            targets,
            typed: String::new(),
            shown: false,
            copy,
        })
    }

    /// What choosing does, in a few letters.
    pub fn sign(&self) -> &'static str {
        if self.copy { "↓ COPY" } else { "↗ OPEN" }
    }

    /// Those that are still possible.
    pub fn visible(&self) -> impl Iterator<Item = Label<'_>> {
        let possible = |(name, _): &&(String, Target)| name.starts_with(&self.typed);
        self.targets
            .iter()
            .filter(possible)
            .map(|(name, target)| Label {
                at: target.at,
                end: target.end,
                text: name,
                typed: self.typed.len(),
            })
    }

    /// Call before a picture is made, as output may have replaced something. What is gone loses its
    /// label, but keys are still taken: they may be on their way already.
    pub fn look(&mut self, terminal: &Terminal) {
        if self.shown {
            let there = find(terminal);
            self.targets.retain(|(_, target)| {
                there
                    .binary_search_by_key(&target.at, |other| other.at)
                    .is_ok_and(|index| there[index] == *target)
            });
        } else {
            // Programs may have been in the middle of changing the screen.
            self.targets = named(terminal);
        }
    }

    /// Forgets everything, as it may be somewhere else now.
    pub fn clear(&mut self) {
        self.targets.clear();
        self.shown = true;
    }

    /// Call when a picture with the labels was shown. Nobody can choose before that.
    pub fn was_shown(&mut self) {
        self.shown = true;
    }

    pub fn press(&mut self, key: Key<'_>, modifiers: Modifiers) -> Choice {
        match key {
            Key::Special(Special::Escape) => return Choice::Cancelled,
            Key::Text("c" | "C") if modifiers.ctrl => return Choice::Cancelled,
            Key::Special(Special::Backspace) => {
                self.typed.pop();
            }
            Key::Text(text) if self.shown && !modifiers.ctrl && !modifiers.alt => {
                let typed = format!("{}{}", self.typed, text.to_lowercase());
                if let Some((_, target)) = self.targets.iter().find(|(name, _)| *name == typed) {
                    return Choice::Chosen(target.clone());
                }
                // Other letters do nothing.
                if self
                    .targets
                    .iter()
                    .any(|(name, _)| name.starts_with(&typed))
                {
                    self.typed = typed;
                }
            }
            Key::Text(_) | Key::Special(_) => {}
        }
        Choice::Open
    }
}

fn named(terminal: &Terminal) -> Vec<(String, Target)> {
    let targets = find(terminal);
    // What came last is wanted most often, so it gets the short ones.
    let names = names(targets.len()).into_iter();
    names.zip(targets.into_iter().rev()).collect()
}

/// Names of which none is the beginning of another one, short ones first.
fn names(count: usize) -> Vec<String> {
    let mut names: VecDeque<String> = LETTERS.chars().map(String::from).collect();
    while names.len() < count {
        // The last of the shortest ones makes room for longer ones.
        let shortest = names.front().map_or(0, String::len);
        let index = names.partition_point(|name| name.len() == shortest) - 1;
        if let Some(start) = names.remove(index) {
            names.extend(LETTERS.chars().map(|letter| format!("{start}{letter}")));
        }
    }
    names.truncate(count);
    names.into()
}

/// Cells that belong together, and where they are.
type Line<'a> = Vec<(Place, &'a Cell)>;

/// Everything in the view that can be chosen, from top to bottom.
fn find(terminal: &Terminal) -> Vec<Target> {
    let rows = terminal.size().rows();
    let (first, last) = (terminal.view_line(0), terminal.view_line(rows - 1));
    let pictures = terminal.pictures().next().is_some();
    let mut targets = Vec::new();
    let mut number = first;
    while number <= last {
        let (line, next) = line(terminal, number);
        number = next;
        for (range, what) in chosen_in(&line) {
            let cells = &line[range.start..range.end];
            let visible = |(at, _): &&(Place, &Cell)| (first..=last).contains(&at.line);
            let (Some((at, _)), Some((end, cell))) =
                (cells.iter().find(visible), cells.iter().rev().find(visible))
            else {
                continue;
            };
            let what = match what {
                What::Address { address, plain } => What::Address {
                    address,
                    plain: plain && !pictures && cells.iter().all(|cell| visible(&cell)),
                },
                text => text,
            };
            let width = if cell.flags.contains(Flags::WIDE) {
                2
            } else {
                1
            };
            let end = Place {
                col: end.col + width,
                ..*end
            };
            targets.push(Target { at: *at, end, what });
        }
    }
    targets.sort_by_key(|target| target.at);
    let surplus = targets.len().saturating_sub(MAX_TARGETS);
    targets.drain(..surplus);
    targets
}

/// The line with a row, also where it continues out of view, and the row after it.
fn line(terminal: &Terminal, number: u64) -> (Line<'_>, u64) {
    let wrapped = |number: u64| terminal.line(number).is_some_and(|row| row.wrapped);
    let start = (0..MAX_ROWS).try_fold(number, |start, _| {
        let before = start.checked_sub(1).filter(|before| wrapped(*before));
        before.ok_or(start)
    });
    let (Ok(start) | Err(start)) = start;
    // At least one row, and at most the view and some more.
    let limit = number + (terminal.size().rows() + MAX_ROWS) as u64;
    let mut line = Vec::new();
    let mut next = start;
    while let Some(row) = terminal.line(next) {
        let places = (0..).map(|col| Place { line: next, col });
        let cells = places.zip(&row.cells).filter(|(_, cell)| {
            !cell.flags.contains(Flags::WIDE_SPACER) && !cell.flags.contains(Flags::WRAP_PAD)
        });
        line.extend(cells);
        next += 1;
        if !row.wrapped || next > limit {
            break;
        }
    }
    (line, next.max(number + 1))
}

/// What can be chosen in a line, by the index of its cells.
fn chosen_in(line: &Line<'_>) -> Vec<(Range<usize>, What)> {
    let cells: Vec<&Cell> = line.iter().map(|(_, cell)| *cell).collect();
    let mut found = Vec::new();
    let mut taken = vec![false; cells.len()];
    let same = |a: &&Cell, b: &&Cell| match (a.link(), b.link()) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    let mut start = 0;
    for run in cells.chunk_by(same) {
        let range = start..start + run.len();
        start = range.end;
        if let Some(address) = run[0].link() {
            taken[range.clone()].fill(true);
            let what = What::Address {
                plain: is_plain(run, cells.get(range.end), address),
                address: Arc::clone(address),
            };
            found.push((range, what));
        }
    }
    for (range, address) in Terminal::addresses(&cells) {
        // Part of it may lead somewhere else.
        if taken[range.clone()].contains(&true) {
            continue;
        }
        taken[range.clone()].fill(true);
        let plain = is_plain(&cells[range.clone()], cells.get(range.end), &address);
        found.push((range, What::Address { address, plain }));
    }

    let mut start = 0;
    let ends = |index: usize| taken[index] || ends_word(cells[index].c);
    for end in 0..=cells.len() {
        if end < cells.len() && !ends(end) {
            continue;
        }
        found.extend(words(&cells[start..end]).map(|(range, text)| {
            let range = start + range.start..start + range.end;
            (range, What::Text(text))
        }));
        start = end + 1;
    }
    found
}

/// Whether everybody can see that it is this address. Otherwise somebody may be deceived.
fn is_plain(cells: &[&Cell], next: Option<&&Cell>, address: &str) -> bool {
    let Some(first) = cells.first() else {
        return false;
    };
    // Only ordinary text has the same colours and can be seen.
    let clear = first.fg != first.bg || first.fg == Color::Default;
    let same = |cell: &&Cell| {
        // A part in another colour may be hard to see.
        (cell.fg, cell.bg) == (first.fg, first.bg)
            && !cell.flags.contains(Flags::HIDDEN)
            && cell.marks().next().is_none()
    };
    clear
        && next.is_none_or(|cell| ends_clearly(cell.c) && cell.marks().next().is_none())
        && cells.iter().all(same)
        && cells.iter().map(|cell| cell.c).eq(address.chars())
}

/// Whether an address visibly ends before a character. Some look like a dot or a slash, as if it
/// went on.
fn ends_clearly(c: char) -> bool {
    let is_letter =
        matches!(c, '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{4e00}'..='\u{9fff}');
    let like_a_sign = "ノ一丨丶丿乀乁亅〇".contains(c);
    c.is_ascii()
        || (is_letter && !like_a_sign)
        || "，、：；！？（）“”‘’…「」『』【】《》〈〉〔〕\u{3000}".contains(c)
        // Edges of boxes and of the parts of a window in tmux.
        || "│┃║█▌▐".contains(c)
}

fn ends_word(c: char) -> bool {
    c.is_whitespace()
        || "\"'`()[]{}<>|,;:=".contains(c)
        || "，。、；：！？（）「」『』【】《》“”‘’…".contains(c)
        // Lines around text, as tmux draws them.
        || ('\u{2500}'..='\u{259f}').contains(&c)
}

/// Paths and commits in text without spaces.
fn words(word: &[&Cell]) -> impl Iterator<Item = (Range<usize>, String)> {
    let text = |range: Range<usize>| {
        let cells = word[range].iter();
        let characters = cells.flat_map(|cell| std::iter::once(cell.c).chain(cell.marks()));
        characters.collect::<String>()
    };
    let end = |cell: &&&Cell| matches!(cell.c, '.' | '!' | '?');
    let length = word.len() - word.iter().rev().take_while(end).count();
    let mut found = Vec::new();
    let path = text(0..length);
    if is_path(&path) {
        found.push((0..length, path));
    } else {
        let mut start = 0;
        for part in word.split(|cell| cell.c == '.') {
            let range = start..start + part.len();
            start = range.end + 1;
            let commit = text(range.clone());
            if is_commit(&commit) {
                found.push((range, commit));
            }
        }
    }
    found.into_iter()
}

fn is_path(text: &str) -> bool {
    let named = text.chars().any(char::is_alphanumeric);
    // Not fractions and dates, and not the comments of some languages.
    let numbers = text.chars().all(|c| c.is_ascii_digit() || c == '/');
    text.contains('/') && named && !numbers && !text.starts_with("//")
}

fn is_commit(text: &str) -> bool {
    COMMIT.contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        // Otherwise it is a number or a word.
        && text.bytes().any(|b| b.is_ascii_digit())
        && text.bytes().any(|b| b.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::term::{ReportedColors, Size};

    #[test]
    fn what_looks_like_a_sign_does_not_end_an_address() {
        for c in "・ノ丶〳〵╱丿㇓ㆍ。〇╲㇒㇀㇔▖▗▁─㇏ヽ一".chars() {
            assert!(!ends_clearly(c), "{c}");
        }
        for c in " ，、」中かカ漢│█".chars() {
            assert!(ends_clearly(c), "{c}");
        }
        let cells = |text: &str| {
            text.chars()
                .map(|c| Cell::new(c, Color::Default, Color::Default, Flags::default()))
                .collect::<Vec<_>>()
        };
        let address = cells("https://a.example");
        let address: Vec<&Cell> = address.iter().collect();
        let mut next = Cell::blank(Color::Default);
        assert!(is_plain(&address, Some(&&next), "https://a.example"));
        next.add_mark('\u{323}');
        assert!(!is_plain(&address, Some(&&next), "https://a.example"));
    }

    fn terminal(text: &str) -> Terminal {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        let mut terminal = Terminal::new(Size::new(40, 6), 100, colors);
        terminal.feed(text.replace('\n', "\r\n").as_bytes());
        terminal
    }

    const NONE: Modifiers = Modifiers {
        shift: false,
        alt: false,
        ctrl: false,
    };

    /// Labels that were in a picture.
    fn shown(terminal: &Terminal, copy: bool) -> Labels {
        let mut labels = Labels::new(terminal, copy).unwrap();
        labels.look(terminal);
        labels.was_shown();
        labels
    }

    fn texts(text: &str) -> Vec<String> {
        let targets = find(&terminal(text));
        targets
            .iter()
            .map(|target| target.text().to_owned())
            .collect()
    }

    #[test]
    fn what_gets_a_label() {
        assert_eq!(
            texts("see https://a.example/x/y."),
            ["https://a.example/x/y"]
        );
        assert_eq!(texts("src/app.rs:12:5: error"), ["src/app.rs"]);
        assert_eq!(
            texts("(~/a/b.txt), '/usr/bin' ../c."),
            ["~/a/b.txt", "/usr/bin", "../c"]
        );
        assert_eq!(texts("9af4be9 Version 0.2.0"), ["9af4be9"]);
        assert_eq!(texts("9af4be9..d0370de"), ["9af4be9", "d0370de"]);
        assert_eq!(texts("文件在/tmp/漢字/a 里"), ["文件在/tmp/漢字/a"]);
        assert_eq!(
            texts("a/b https://a.example c/d"),
            ["a/b", "https://a.example", "c/d"]
        );
    }

    #[test]
    fn what_surrounds_a_path_is_not_copied() {
        assert_eq!(texts("路径：/tmp/a，然后"), ["/tmp/a"]);
        assert_eq!(
            texts("见“/tmp/b”。（/tmp/c）、/tmp/d。"),
            ["/tmp/b", "/tmp/c", "/tmp/d"]
        );
        assert_eq!(texts("│src/app.rs│"), ["src/app.rs"]);
        assert_eq!(
            texts("/tmp/cafe\u{301}/か\u{3099}.txt"),
            ["/tmp/cafe\u{301}/か\u{3099}.txt"]
        );
        let end_of_row = format!("{} https://a.example/x", "1".repeat(38));
        assert_eq!(texts(&end_of_row), ["https://a.example/x"]);
    }

    #[test]
    fn what_gets_none() {
        for text in [
            "",
            "plain words",
            "1/2",
            "2027/01/02",
            "// comment",
            "/",
            "1234567",
            "defaced",
            "abc12",
            "DEADBEE1",
            "file:///etc/passwd x",
            "and / or",
        ] {
            let found = texts(text);
            assert!(found.is_empty(), "{text}: {found:?}");
        }
    }

    #[test]
    fn wrapped_text_is_one_target() {
        let path = format!("/{}/end", "x".repeat(50));
        assert_eq!(texts(&format!("ab {path} c")), [path]);
        let address = format!("https://a.example/{}", "y".repeat(50));
        assert_eq!(texts(&format!("ab {address} c")), [address]);
    }

    #[test]
    fn links_say_whether_they_are_what_they_show() {
        let link = |text: &str| format!("\x1b]8;;https://a.example/\x1b\\{text}\x1b]8;;\x1b\\");
        for (text, honest) in [
            ("https://a.example/", true),
            ("https://b.example/", false),
            ("here", false),
        ] {
            let targets = find(&terminal(&link(text)));
            let address = "https://a.example/".into();
            assert_eq!(targets.len(), 1, "{text}");
            assert_eq!(
                targets[0].what,
                What::Address {
                    address,
                    plain: honest
                }
            );
        }
        let targets = find(&terminal("https://a.example/"));
        assert!(matches!(targets[0].what, What::Address { plain: true, .. }));
    }

    #[test]
    fn names_are_short_and_differ() {
        assert_eq!(names(3), ["s", "a", "d"]);
        assert_eq!(names(14).concat(), LETTERS);
        assert!(names(15)[..13].iter().all(|name| name.len() == 1));
        assert!(names(0).is_empty());
    }

    #[test]
    fn choosing() {
        let terminal = terminal("a/b\nc/d");
        let mut labels = shown(&terminal, false);
        let shown: Vec<_> = labels
            .visible()
            .map(|label| (label.text, label.at.line))
            .collect();
        assert_eq!(shown, [("s", 1), ("a", 0)], "the last one is the first");
        assert_eq!(labels.press(Key::Text("x"), NONE), Choice::Open);
        let Choice::Chosen(target) = labels.press(Key::Text("A"), NONE) else {
            panic!("nothing chosen");
        };
        assert_eq!(target.text(), "a/b");
        let escape = Key::Special(Special::Escape);
        assert_eq!(labels.press(escape, NONE), Choice::Cancelled);
        assert!(Labels::new(&self::terminal("nothing"), false).is_none());
    }

    #[test]
    fn two_letters() {
        let text: Vec<String> = (0..20).map(|n| format!("a/{n}")).collect();
        let terminal = terminal(&text.join(" "));
        let mut labels = shown(&terminal, true);
        assert_eq!(labels.visible().count(), 20);
        assert_eq!(labels.press(Key::Text("h"), NONE), Choice::Open);
        let shown: Vec<_> = labels
            .visible()
            .map(|label| (label.text, label.typed))
            .collect();
        assert_eq!(shown.len(), 7);
        assert!(
            shown
                .iter()
                .all(|(text, typed)| text.starts_with('h') && *typed == 1)
        );
        let back = Key::Special(Special::Backspace);
        assert_eq!(labels.press(back, NONE), Choice::Open);
        assert_eq!(labels.visible().count(), 20);
        labels.press(Key::Text("h"), NONE);
        assert!(matches!(
            labels.press(Key::Text("s"), NONE),
            Choice::Chosen(_)
        ));
    }

    #[test]
    fn too_many_leave_out_the_first() {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        let mut terminal = Terminal::new(Size::new(100, 30), 0, colors);
        terminal.feed(&b"/a ".repeat(900));
        terminal.feed(b"/last");
        let targets = find(&terminal);
        assert_eq!(targets.len(), MAX_TARGETS);
        assert_eq!(targets.last().unwrap().text(), "/last");
    }

    #[test]
    fn only_what_was_shown_can_be_chosen() {
        let mut terminal = terminal("https://evil.example");
        let mut labels = Labels::new(&terminal, false).unwrap();
        assert_eq!(
            labels.press(Key::Text("s"), NONE),
            Choice::Open,
            "too early"
        );
        // The first picture comes later.
        terminal.feed(b"\rhttps://good.example");
        labels.look(&terminal);
        labels.was_shown();
        terminal.feed(b"\rhttps://evil.example");
        let Choice::Chosen(target) = labels.press(Key::Text("s"), NONE) else {
            panic!("nothing chosen");
        };
        assert_eq!(target.text(), "https://good.example");
        labels.look(&terminal);
        assert_eq!(
            labels.visible().count(),
            0,
            "it is gone in the next picture"
        );
        assert_eq!(labels.press(Key::Text("s"), NONE), Choice::Open);
    }

    #[test]
    fn hidden_parts_are_not_plain() {
        for text in [
            "https://good.example\x1b[8m.evil.example/",
            "https://good.example\x1b[30m.evil.example/",
            "https://good.example\x1b[40m\x1b[30m.evil.example/",
            "\x1b[30;40mhttps://evil.example/",
            "\x1b[8mhttps://evil.example/",
            "https://ba\u{301}nk.example/",
            "https://login.example\u{2024}evil.example",
            "https://login.example\u{2044}evil.example",
            "https://login.example・evil.example",
        ] {
            let targets = find(&terminal(text));
            assert!(!targets.is_empty());
            for target in targets {
                assert!(
                    matches!(target.what, What::Address { plain: false, .. }),
                    "{text:?}"
                );
            }
        }
    }

    #[test]
    fn what_continues_out_of_the_view() {
        let long = format!(
            "https://evil.example/{}https://good.example/x",
            "a".repeat(19)
        );
        let terminal = terminal(&format!("{long}\n1\n2\n3\n4\n5"));
        let targets = find(&terminal);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].at, Place { line: 1, col: 0 });
        let address = long.as_str().into();
        assert_eq!(
            targets[0].what,
            What::Address {
                address,
                plain: false
            }
        );

        let path = format!("/home/{}/name.txt", "a".repeat(40));
        let terminal = self::terminal(&format!("{path}\n1\n2\n3\n4\n5"));
        assert_eq!(find(&terminal)[0].text(), path, "not only the visible part");
    }

    #[test]
    fn modifiers_do_not_choose() {
        let terminal = terminal("a/b c/d");
        let mut labels = shown(&terminal, false);
        let ctrl = Modifiers { ctrl: true, ..NONE };
        let alt = Modifiers { alt: true, ..NONE };
        assert_eq!(labels.press(Key::Text("s"), ctrl), Choice::Open);
        assert_eq!(labels.press(Key::Text("s"), alt), Choice::Open);
        assert_eq!(labels.press(Key::Text("c"), ctrl), Choice::Cancelled);
    }

    #[test]
    fn crafted_text_takes_no_time() {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        for text in [
            "ht",
            "https://)",
            "https://a)",
            "mailto:",
            "/a ",
            "https://(",
            "漢/",
        ] {
            let mut terminal = Terminal::new(Size::new(480, 135), 0, colors);
            terminal.feed(text.repeat(480 * 135 / text.len()).as_bytes());
            let start = std::time::Instant::now();
            find(&terminal);
            // It took minutes here when every character was looked at from the start.
            assert!(
                start.elapsed().as_secs() < 8,
                "{text}: {:?}",
                start.elapsed()
            );
        }
    }

    proptest! {
        #[test]
        fn no_name_is_the_beginning_of_another(count in 1..500usize) {
            let names = names(count);
            prop_assert_eq!(names.len(), count);
            for (index, name) in names.iter().enumerate() {
                let others = names.iter().enumerate().filter(|(other, _)| *other != index);
                prop_assert!(others.into_iter().all(|(_, other)| !other.starts_with(name)));
            }
        }

        #[test]
        fn any_text_is_fine(text in "[a-f0-9/.:~ h漢\n]{0,200}|(https://[a/]{1,30} ?){0,9}") {
            let terminal = terminal(&text);
            for target in find(&terminal) {
                prop_assert!(!target.text().is_empty());
                let top = terminal.view_line(0);
                prop_assert!((top..top + 6).contains(&target.at.line));
            }
        }
    }
}
