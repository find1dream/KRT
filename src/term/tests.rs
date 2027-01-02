use proptest::prelude::*;

use super::*;

const COLORS: ReportedColors = ReportedColors {
    foreground: [255, 176, 0],
    background: [1, 2, 3],
};

fn term(cols: usize, rows: usize) -> Terminal {
    Terminal::new(Size::new(cols, rows), 100, COLORS)
}

fn fed(cols: usize, rows: usize, text: &str) -> Terminal {
    let mut term = term(cols, rows);
    term.feed(text.as_bytes());
    term
}

fn screen(cols: usize, rows: usize, text: &str) -> String {
    fed(cols, rows, text).screen_text()
}

fn at(row: usize, col: usize) -> Point {
    Point { row, col }
}

/// Every line in history and on screen.
fn all_text(term: &Terminal) -> Vec<String> {
    let grid = &term.state.screen().grid;
    let first = grid.line_number(0) - grid.history_len() as u64;
    (first..grid.line_number(0) + term.size().rows() as u64)
        .map(|line| {
            let mut text = String::new();
            push_text(&grid.line(line).unwrap().cells, &mut text);
            text.trim_end().to_owned()
        })
        .collect()
}

#[test]
fn wrapping_is_deferred_until_the_next_character() {
    let mut term = fed(3, 3, "abc");
    assert_eq!(term.cursor(), at(0, 2));
    term.feed(b"d");
    assert_eq!(term.screen_text(), "abc\nd");
    assert!(term.row(0).wrapped);
    // A carriage return cancels the pending wrap.
    assert_eq!(screen(3, 3, "abc\rX"), "Xbc");
    assert_eq!(screen(3, 3, "\x1b[?7labcd"), "abd");
}

#[test]
fn wide_character_at_the_edge() {
    let term = fed(3, 2, "ab中");
    assert_eq!(term.screen_text(), "ab\n中");
    assert!(term.row(0).cells[2].flags.contains(Flags::WRAP_PAD));
    assert_eq!(screen(3, 2, "\x1b[?7lab中"), "a中");
}

#[test]
fn overwriting_half_a_wide_character_clears_the_other_half() {
    assert_eq!(screen(10, 1, "中文\rx"), "x 文");
    assert_eq!(screen(10, 1, "中文\x1b[2Gx"), " x文");
    assert_eq!(screen(10, 1, "中文\x1b[2G字"), " 字");
    assert_eq!(screen(10, 1, "中文\x1b[2G\x1b[K"), "");
    assert_eq!(screen(10, 1, "中文\x1b[1;2H\x1b[P"), " 文");
    assert_eq!(screen(10, 1, "中文\x1b[1;2H\x1b[@"), "   文");
    assert_eq!(screen(4, 1, "中文\x1b[1;1H\x1b[@"), " 中");
}

#[test]
fn combining_marks_join_the_previous_character() {
    assert_eq!(screen(10, 1, "か\u{3099}x"), "か\u{3099}x");
    assert_eq!(screen(3, 1, "abe\u{301}"), "abe\u{301}");
    assert_eq!(screen(3, 1, "\u{301}a"), "a");
    let many = format!("a{}", "\u{301}".repeat(1000));
    assert!(screen(3, 1, &many).chars().count() < 10);
}

#[test]
fn cursor_movement_is_clamped() {
    assert_eq!(fed(5, 4, "\x1b[99;99H").cursor(), at(3, 4));
    assert_eq!(fed(5, 4, "\x1b[3;3H\x1b[99A").cursor(), at(0, 2));
    assert_eq!(fed(5, 4, "\x1b[3;3H\x1b[D\x1b[B").cursor(), at(3, 1));
    assert_eq!(fed(5, 4, "\x1b[3;3H\x1b[65535D").cursor(), at(2, 0));
    assert_eq!(fed(5, 4, "\x1b[3;3H\x1b[F").cursor(), at(1, 0));
    assert_eq!(fed(5, 4, "\x1b[3d\x1b[2G").cursor(), at(2, 1));
}

#[test]
fn scrolling_region() {
    let text = "1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[3;1H\n";
    let term = fed(5, 4, text);
    assert_eq!(term.screen_text(), "1\n3\n\n4");
    assert_eq!(term.state.primary.grid.history_len(), 0);
    assert_eq!(
        screen(5, 4, "1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[2;1H\x1bM"),
        "1\n\n2\n4"
    );
    // Vertical movement stops at the margins only from inside.
    assert_eq!(fed(5, 4, "\x1b[2;3r\x1b[2;1H\x1b[9B").cursor(), at(2, 0));
    assert_eq!(fed(5, 4, "\x1b[2;3r\x1b[4;1H\x1b[9A").cursor(), at(1, 0));
}

#[test]
fn origin_mode() {
    let term = fed(5, 5, "\x1b[2;4r\x1b[?6h\x1b[9;1H");
    assert_eq!(term.cursor(), at(3, 0));
    let mut term = fed(5, 5, "\x1b[2;4r\x1b[?6h\x1b[2;1H\x1b[6n");
    assert_eq!(term.take_replies(), b"\x1b[2;1R");
}

#[test]
fn insert_and_delete_lines() {
    let lines = "1\r\n2\r\n3\r\n4\x1b[2;1H";
    assert_eq!(screen(5, 4, &format!("{lines}\x1b[L")), "1\n\n2\n3");
    let term = fed(5, 4, &format!("\x1b[1;1H{lines}\x1b[1;1H\x1b[2M"));
    assert_eq!(term.screen_text(), "3\n4");
    assert_eq!(term.state.primary.grid.history_len(), 0);
}

#[test]
fn erasing() {
    let text = "abc\r\ndef\r\nghi\x1b[2;2H";
    assert_eq!(screen(3, 3, &format!("{text}\x1b[J")), "abc\nd");
    assert_eq!(screen(3, 3, &format!("{text}\x1b[1J")), "\n  f\nghi");
    assert_eq!(screen(3, 3, &format!("{text}\x1b[2J")), "");
    assert_eq!(screen(3, 3, &format!("{text}\x1b[X")), "abc\nd f\nghi");
    // Erased cells take the current background.
    let term = fed(3, 1, "\x1b[44m\x1b[K");
    assert_eq!(term.row(0).cells[2].bg, Color::Indexed(4));
}

#[test]
fn erase_scrollback() {
    let mut term = fed(3, 2, "1\r\n2\r\n3\r\n4");
    term.scroll_view(1);
    term.feed(b"\x1b[3J");
    assert_eq!(term.state.primary.grid.history_len(), 0);
    assert_eq!(term.view_offset(), 0);
    assert_eq!(term.screen_text(), "3\n4");
}

#[test]
fn repeat_and_tabs() {
    assert_eq!(screen(10, 1, "a\x1b[3b"), "aaaa");
    assert_eq!(fed(20, 1, "a\tb").cursor(), at(0, 9));
    assert_eq!(fed(20, 1, "\x1b[3g\t").cursor(), at(0, 19));
    assert_eq!(fed(20, 1, "\x1b[5G\x1bH\r\t").cursor(), at(0, 4));
    assert_eq!(fed(20, 1, "\x1b[20G\x1b[2Z").cursor(), at(0, 8));
}

#[test]
fn line_drawing_charset() {
    assert_eq!(screen(10, 1, "\x1b(0lqk\x1b(Bq"), "┌─┐q");
    assert_eq!(screen(10, 1, "\x1b)0q\x0eq\x0fq"), "q─q");
}

#[test]
fn alternate_screen_restores_text_and_cursor() {
    let mut term = fed(10, 2, "shell\x1b[?1049h");
    assert!(term.on_alternate_screen());
    assert_eq!(term.screen_text(), "");
    term.feed(b"\x1b[2;5Hvim\x1b[?1049l");
    assert_eq!(term.screen_text(), "shell");
    assert_eq!(term.cursor(), at(0, 5));
    // Alternate screen content never reaches the scrollback.
    term.feed(b"\x1b[?1049h1\r\n2\r\n3\r\n4\x1b[?1049l");
    assert_eq!(term.state.primary.grid.history_len(), 0);
}

#[test]
fn colours() {
    let pen = |sgr: &str| {
        let term = fed(5, 1, &format!("\x1b[{sgr}mx"));
        let cell = &term.row(0).cells[0];
        (cell.fg, cell.bg, cell.flags)
    };
    let none = Flags::default();
    assert_eq!(pen("38;5;200").0, Color::Indexed(200));
    assert_eq!(pen("38;2;1;2;3").0, Color::Rgb(1, 2, 3));
    assert_eq!(pen("38:2::1:2:3").0, Color::Rgb(1, 2, 3));
    assert_eq!(pen("48:2:1:2:3").1, Color::Rgb(1, 2, 3));
    assert_eq!(pen("97;101"), (Color::Indexed(15), Color::Indexed(9), none));
    // The underline colour must not be mistaken for other attributes.
    assert_eq!(pen("58;5;1"), (Color::Default, Color::Default, none));
    assert_eq!(pen("4:3").2, Flags::UNDERLINE);
    assert_eq!(pen("4;4:0").2, none);
    assert_eq!(pen("1;7;0").2, none);
    assert_eq!(pen("1;2;3;22").2, Flags::ITALIC);
    assert_eq!(pen("38;5").0, Color::Default);
    assert_eq!(pen("38;5;999").0, Color::Default);
}

/// The text of each cell that is not covered by another one, and the cursor after it.
fn cells(cols: usize, text: &str) -> (Vec<String>, Point) {
    let term = fed(cols, 3, text);
    let rows = (0..3).flat_map(|row| term.view_row(row).cells.iter());
    let cells = rows.filter(|cell| {
        !cell.flags.contains(Flags::WIDE_SPACER) && (cell.c != ' ' || cell.marks().next().is_some())
    });
    let cells = cells.map(|cell| std::iter::once(cell.c).chain(cell.marks()).collect());
    (cells.collect(), term.cursor())
}

const FAMILY: &str = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
const KISS: &str = "🧑🏻\u{200d}❤\u{fe0f}\u{200d}💋\u{200d}🧑🏿";
const SCOTLAND: &str = "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";

#[test]
fn emoji_of_several_characters_are_one() {
    for emoji in [
        "🇯🇵",
        FAMILY,
        KISS,
        SCOTLAND,
        "👍🏽",
        "☝🏽",
        "❤\u{fe0f}",
        "1\u{fe0f}\u{20e3}",
        "🏳\u{fe0f}\u{200d}🌈",
        "👩🏽\u{200d}💻",
    ] {
        let (found, cursor) = cells(20, &format!("a{emoji}b"));
        assert_eq!(found, ["a", emoji, "b"], "{emoji}");
        assert_eq!(cursor, at(0, 4), "{emoji}");
    }
}

#[test]
fn what_is_not_one_emoji() {
    for (text, expected, col) in [
        ("🇯🇵🇫🇷", vec!["🇯🇵", "🇫🇷"], 4),
        ("🇯🇵🇫", vec!["🇯🇵", "🇫"], 3),
        ("👍👍", vec!["👍", "👍"], 4),
        ("a🏽", vec!["a", "🏽"], 3),
        ("中\u{200d}中", vec!["中\u{200d}", "中"], 4),
        ("❤", vec!["❤"], 1),
        ("a\u{fe0f}", vec!["a\u{fe0f}"], 1),
        // Something happened in between.
        ("🇯\x1b[1;2H🇵", vec!["🇯", "🇵"], 2),
        ("🇯\r\n🇵", vec!["🇯", "🇵"], 1),
    ] {
        let (found, cursor) = cells(20, text);
        assert_eq!(
            (found, cursor.col),
            (expected.iter().map(ToString::to_string).collect(), col),
            "{text:?}"
        );
    }
}

#[test]
fn emoji_at_the_end_of_a_line() {
    // It gets wider when the second part comes, and moves to the next line.
    for emoji in ["🇯🇵", "❤\u{fe0f}", FAMILY] {
        let term = fed(4, 3, &format!("abc{emoji}d"));
        assert!(term.view_row(0).wrapped, "{emoji}");
        assert!(
            term.view_row(0).cells[3].flags.contains(Flags::WRAP_PAD),
            "{emoji}"
        );
        assert_eq!(
            term.view_row(1).cells[0].marks().count(),
            emoji.chars().count() - 1
        );
        assert_eq!(term.cursor(), at(1, 3), "{emoji}");
    }
    // Without wrapping it stays within the line.
    let term = fed(4, 3, "\x1b[?7labc🇯🇵");
    assert!(term.view_row(0).cells[2].flags.contains(Flags::WIDE));
    assert!(!term.view_row(0).wrapped);
}

#[test]
fn emoji_get_wider_in_insert_mode() {
    let term = fed(8, 2, "xyz\r\x1b[4h🇯🇵");
    let text: String = term.view_row(0).cells.iter().map(|cell| cell.c).collect();
    assert_eq!(text, "🇯 xyz   ");
}

#[test]
fn emoji_can_arrive_in_pieces() {
    let mut term = fed(10, 2, "");
    for byte in KISS.bytes() {
        term.feed(&[byte]);
    }
    assert_eq!(term.cursor(), at(0, 2));
}

#[test]
fn replies() {
    let reply = |query: &str| String::from_utf8(fed(80, 24, query).take_replies()).unwrap();
    assert_eq!(reply("\x1b[c"), "\x1b[?62;22c");
    assert_eq!(reply("\x1b[>c"), "\x1b[>0;100;0c");
    assert_eq!(reply("\x1b[5n"), "\x1b[0n");
    assert_eq!(reply("ab\x1b[6n"), "\x1b[1;3R");
    assert_eq!(reply("\x1b[?2004h\x1b[?2004$p"), "\x1b[?2004;1$y");
    assert_eq!(reply("\x1b[?2026$p"), "\x1b[?2026;2$y");
    assert_eq!(reply("\x1b[?2027$p"), "\x1b[?2027;3$y");
    assert_eq!(reply("\x1b[?9999$p"), "\x1b[?9999;0$y");
    assert_eq!(reply("\x1b]11;?\x07"), "\x1b]11;rgb:0101/0202/0303\x1b\\");
    assert_eq!(reply("\x1b]4;1;?\x07"), "\x1b]4;1;rgb:cdcd/3131/3131\x1b\\");
    assert_eq!(reply("\x1b[18t"), "\x1b[8;24;80t");
    // The title must never be sent back, it could contain a command.
    assert_eq!(reply("\x1b]0;rm -rf\x07\x1b[21t"), "");
    assert!(fed(80, 24, &"\x1b[c".repeat(100_000)).take_replies().len() <= MAX_REPLIES);
}

#[test]
fn title_and_clipboard_events() {
    let mut term = fed(80, 24, "\x1b]0;a\u{85}b\x07\x1b]2;新\x07\x1b]52;c;aGk=\x07");
    assert_eq!(
        term.take_events(),
        [
            Event::Title("新".into()),
            Event::SetClipboard {
                primary: false,
                data: "aGk=".into(),
            }
        ]
    );
    assert!(fed(80, 24, "\x1b]52;c;?\x07").take_events().is_empty());
    let long = format!("\x1b]0;{}\x07", "x".repeat(5000));
    let Event::Title(title) = &fed(80, 24, &long).take_events()[0] else {
        panic!("expected a title");
    };
    assert_eq!(title.len(), MAX_TITLE_CHARS);
}

#[test]
fn resets() {
    let mut term = fed(5, 2, "1\r\n2\r\n3\x1b[31m\x1b[?25l\x1b[?1049h\x1bc");
    assert!(!term.on_alternate_screen());
    assert!(term.modes().cursor_visible);
    assert_eq!(term.screen_text(), "");
    assert_eq!(all_text(&term)[0], "1");
    term.feed(b"x");
    assert_eq!(term.row(0).cells[0].fg, Color::Default);

    let term = fed(5, 2, "ab\x1b[1m\x1b[?1h\x1b[!pc");
    assert!(!term.modes().app_cursor);
    assert_eq!(term.row(0).cells[2].flags, Flags::default());
    assert_eq!(term.screen_text(), "abc");
}

#[test]
fn view_follows_its_text() {
    let mut term = fed(3, 2, "1\r\n2\r\n3\r\n4");
    term.scroll_view(1);
    assert_eq!(term.view_row(0).cells[0].c, '2');
    term.feed(b"\r\n5");
    assert_eq!(term.view_row(0).cells[0].c, '2');
    term.scroll_view(100);
    assert_eq!(term.view_row(0).cells[0].c, '1');
    term.scroll_view(-100);
    assert_eq!(term.view_row(0).cells[0].c, '4');
}

#[test]
fn history_is_limited_and_lines_keep_their_number() {
    let mut term = Terminal::new(Size::new(3, 2), 3, COLORS);
    for n in 0..9 {
        term.feed(format!("{n}\r\n").as_bytes());
    }
    let grid = &term.state.primary.grid;
    assert_eq!(grid.history_len(), 3);
    assert_eq!(grid.line(6).unwrap().cells[0].c, '6');
    assert!(grid.line(4).is_none());
}

#[test]
fn reflow_narrow_and_back() {
    let mut term = fed(10, 3, "hello world\r\n$ ");
    assert_eq!(term.screen_text(), "hello worl\nd\n$");
    term.resize(Size::new(5, 3));
    assert_eq!(all_text(&term), ["hello", " worl", "d", "$"]);
    assert_eq!(term.cursor(), at(2, 2));
    term.resize(Size::new(20, 3));
    assert_eq!(all_text(&term), ["hello world", "$", ""]);
    assert_eq!(term.cursor(), at(1, 2));
}

#[test]
fn reflow_keeps_wide_characters_whole() {
    let mut term = fed(4, 3, "中文字");
    term.resize(Size::new(3, 3));
    assert_eq!(term.screen_text(), "中\n文\n字");
    term.resize(Size::new(6, 3));
    assert_eq!(term.screen_text(), "中文字");
}

#[test]
fn growing_pulls_history_but_not_into_a_cleared_screen() {
    let mut term = fed(5, 2, "1\r\n2\r\n3\r\n4");
    term.resize(Size::new(5, 3));
    assert_eq!(term.screen_text(), "2\n3\n4");
    assert_eq!(term.cursor(), at(2, 1));

    let mut term = fed(5, 4, "1\r\n2\r\n3\r\n4\r\n5\r\n6\x1b[H\x1b[2J$");
    term.resize(Size::new(6, 4));
    assert_eq!(term.screen_text(), "$");
}

#[test]
fn shrinking_drops_blank_rows_first() {
    let mut term = fed(5, 5, "1\r\n2");
    term.resize(Size::new(5, 2));
    assert_eq!(term.screen_text(), "1\n2");
    term.resize(Size::new(5, 1));
    assert_eq!(term.screen_text(), "2");
    assert_eq!(all_text(&term), ["1", "2"]);
}

#[test]
fn resizing_on_the_alternate_screen_keeps_the_primary() {
    let mut term = fed(10, 3, "hello world\x1b[?1049h\x1b[Hvim");
    term.resize(Size::new(5, 2));
    assert_eq!(term.screen_text(), "vim");
    term.resize(Size::new(20, 3));
    term.feed(b"\x1b[?1049l!");
    assert!(
        term.screen_text().starts_with("hello world"),
        "{}",
        term.screen_text()
    );
}

/// Checks structural invariants that drawing relies on.
fn check(term: &Terminal) {
    let size = term.size();
    assert!(term.cursor().row < size.rows() && term.cursor().col < size.cols());
    for row in 0..size.rows() {
        let cells = &term.row(row).cells;
        assert_eq!(cells.len(), size.cols());
        for (col, cell) in cells.iter().enumerate() {
            let next = cells.get(col + 1);
            if cell.flags.contains(Flags::WIDE) {
                assert!(next.is_some_and(|next| next.flags.contains(Flags::WIDE_SPACER)));
            } else if let Some(next) = next {
                assert!(
                    !next.flags.contains(Flags::WIDE_SPACER),
                    "row {row} col {col}"
                );
            }
        }
        assert!(!cells[0].flags.contains(Flags::WIDE_SPACER));
        let _ = term.view_row(row);
    }
}

proptest! {
    #[test]
    fn any_output_and_resize_keeps_the_invariants(
        steps in prop::collection::vec(
            prop_oneof![
                6 => prop::sample::select(vec![
                    "a", "bc", "中", "文字", "\u{301}", "\r", "\n", "\r\n", "\t", "\x08",
                    "\x1b[?1049h", "\x1b[?1049l", "\x1b[?47h", "\x1b[?47l", "\x1b7", "\x1b8",
                    "🇯", "👍", "🏽", "\u{200d}", "❤", "\u{fe0f}",
                    "\x1bM", "\x1bD", "\x1bc", "\x1b[!p", "\x1b[4h", "\x1b[4l", "\x1b[?6h",
                    "\x1b[?6l", "\x1b[?7l", "\x1b[?7h", "\x1b#8", "\x1b[3J",
                ]).prop_map(|text| (text.to_owned(), None)),
                6 => (0u16..9, 0u16..9, prop::sample::select(
                    b"@ABCDEFGHIJKLMPSTXZbdefgrsu`".to_vec()))
                    .prop_map(|(a, b, last)| {
                        (format!("\x1b[{a};{b}{}", char::from(last)), None)
                    }),
                1 => (2usize..9, 1usize..7)
                    .prop_map(|(cols, rows)| (String::new(), Some(Size::new(cols, rows)))),
                1 => (-5isize..5).prop_map(|n| (format!("scroll{n}"), None)),
            ],
            0..120,
        ),
    ) {
        let mut term = Terminal::new(Size::new(6, 4), 5, COLORS);
        for (text, size) in steps {
            if let Some(size) = size {
                term.resize(size);
            } else if let Some(n) = text.strip_prefix("scroll") {
                term.scroll_view(n.parse().unwrap());
            } else {
                term.feed(text.as_bytes());
            }
            check(&term);
        }
    }

    #[test]
    fn reflow_preserves_text(
        lines in prop::collection::vec("[a-z中文]{0,20}", 1..8),
        cols in prop::collection::vec(2usize..30, 1..5),
    ) {
        let text = lines.join("\r\n");
        let mut term = Terminal::new(Size::new(12, 5), 1000, COLORS);
        term.feed(text.as_bytes());
        for cols in cols {
            term.resize(Size::new(cols, 5));
        }
        term.resize(Size::new(60, 5));
        let mut all = all_text(&term);
        while all.last().is_some_and(String::is_empty) {
            all.pop();
        }
        let mut expected = lines.clone();
        while expected.last().is_some_and(String::is_empty) {
            expected.pop();
        }
        prop_assert_eq!(all, expected);
    }
}

#[test]
fn typing_continues_after_a_resize() {
    let typed = |cols: usize, text: &str, to: usize, more: &str| {
        let mut term = fed(cols, 3, text);
        term.resize(Size::new(to, 4));
        term.feed(more.as_bytes());
        term.screen_text()
    };
    assert_eq!(typed(5, "abcde", 5, "f"), "abcde\nf");
    assert_eq!(typed(5, "abcde", 8, "f"), "abcdef");
    assert_eq!(typed(10, "abcde", 5, "f"), "abcde\nf");
    assert_eq!(typed(6, "abcd ", 4, "X"), "abcd\n X");
    assert_eq!(typed(9, "$ ", 4, "ls"), "$ ls");
    assert_eq!(typed(4, "ab中", 3, "x"), "ab\n中x");
    assert_eq!(typed(5, "abcde\x1b7", 10, "\x1b8X"), "abcdeX");
    assert_eq!(typed(5, "\x1b[?1049h\x1b[Habcde", 8, "f"), "abcdef");
}

#[test]
fn padding_before_a_wrapped_wide_character_can_be_moved() {
    let text = "abc中\x1b[1;1H\x1b[P\x1b[1;4Hx";
    assert_eq!(screen(4, 2, text), "bc x\n中");
}

fn anchor(line: u64, col: usize, right_half: bool) -> Anchor {
    Anchor {
        line,
        col,
        right_half,
    }
}

fn selected(term: &mut Terminal, kind: SelectionKind, from: Anchor, to: Anchor) -> String {
    term.select(kind, from);
    term.extend_selection(to);
    term.selected_text().unwrap_or_default()
}

#[test]
fn selecting_characters() {
    let mut term = fed(6, 4, "abc  \r\n中文x\r\nlongline");
    let mut text = |from, to| selected(&mut term, SelectionKind::Character, from, to);
    assert_eq!(text(anchor(0, 1, false), anchor(0, 2, true)), "bc");
    assert_eq!(text(anchor(0, 1, true), anchor(0, 2, false)), "");
    // Backwards, across lines; trailing blanks are dropped.
    assert_eq!(text(anchor(1, 1, true), anchor(0, 1, false)), "bc\n中");
    assert_eq!(text(anchor(1, 2, false), anchor(1, 4, true)), "文x");
    // A wrapped line is one line.
    assert_eq!(text(anchor(2, 0, false), anchor(3, 1, true)), "longline");
    assert_eq!(text(anchor(0, 5, true), anchor(2, 0, false)), "\n中文x\n");
}

#[test]
fn selecting_words_and_lines() {
    let mut term = fed(8, 4, "ls ~/a-b/c.txt (x)\r\nend");
    let at = |line, col| anchor(line, col, false);
    let word = SelectionKind::Word;
    assert_eq!(selected(&mut term, word, at(0, 5), at(0, 5)), "~/a-b/c.txt");
    assert_eq!(selected(&mut term, word, at(1, 1), at(1, 1)), "~/a-b/c.txt");
    assert_eq!(selected(&mut term, word, at(1, 7), at(1, 7)), "(");
    let line = SelectionKind::Line;
    assert_eq!(
        selected(&mut term, line, at(1, 0), at(1, 0)),
        "ls ~/a-b/c.txt (x)\n"
    );
}

#[test]
fn selection_survives_scrolling_but_not_changes() {
    let mut term = fed(5, 2, "one\r\ntwo");
    assert_eq!(
        selected(
            &mut term,
            SelectionKind::Character,
            anchor(0, 0, false),
            anchor(0, 2, true)
        ),
        "one"
    );
    term.feed(b"\r\nthree");
    assert_eq!(term.selected_text().unwrap(), "one");
    for change in [
        "\x1b[1;1Hx",
        "\x1b[2J",
        "\x1b[1;1H\x1b[M",
        "\x1b[T",
        "\x1b[3J",
        "\x1b#8",
    ] {
        let mut term = fed(5, 2, "one\r\ntwo");
        term.select(SelectionKind::Line, anchor(0, 0, false));
        assert!(term.selection().is_some());
        term.feed(change.as_bytes());
        assert!(term.selection().is_none(), "{change:?}");
    }
    term.resize(Size::new(9, 2));
    assert!(term.selection().is_none());
}

#[test]
fn a_word_continues_behind_a_wide_character_that_wrapped() {
    let mut terminal = Terminal::new(Size::new(5, 4), 10, WHITE_ON_BLACK);
    terminal.feed("中文中文".as_bytes());
    let at = Anchor {
        line: terminal.view_line(0),
        col: 0,
        right_half: false,
    };
    terminal.select(SelectionKind::Word, at);
    assert_eq!(terminal.selected_text().as_deref(), Some("中文中文"));
}

#[test]
fn a_huge_selection_does_not_slow_down_output() {
    let mut terminal = Terminal::new(Size::new(100, 30), 20_000, WHITE_ON_BLACK);
    terminal.feed("a".repeat(300_000).as_bytes());
    terminal.feed(&b"\r\n".repeat(40));
    terminal.scroll_view(60);
    let at = Anchor {
        line: terminal.view_line(0),
        col: 5,
        right_half: false,
    };
    terminal.select(SelectionKind::Word, at);
    let start = std::time::Instant::now();
    terminal.feed(&b"hello\r\n".repeat(600));
    // Walking the selection for every character takes many seconds.
    assert!(start.elapsed() < std::time::Duration::from_secs(1));
    assert!(terminal.selection().is_some());
}

#[test]
fn only_changes_ask_for_a_new_frame() {
    let mut term = fed(10, 2, "1\r\n2\r\n3\r\n4");
    assert!(term.take_dirty());
    assert!(!term.take_dirty(), "asking resets it");
    term.feed(b"");
    assert!(!term.take_dirty());

    term.scroll_view(1);
    assert_eq!(term.view_offset(), 1);
    assert!(term.take_dirty());
    term.scroll_view(0);
    assert!(!term.take_dirty());
    term.scroll_view(isize::MAX);
    assert_eq!(term.view_offset(), 2);
    assert!(term.take_dirty());
    term.scroll_view(1);
    assert!(!term.take_dirty(), "already at the top");

    term.select(SelectionKind::Character, anchor(0, 0, false));
    assert!(term.take_dirty());
    term.extend_selection(anchor(0, 0, true));
    assert!(term.take_dirty());
    term.extend_selection(anchor(0, 0, true));
    assert!(!term.take_dirty());
}

#[test]
fn several_changes_ask_for_one_frame() {
    let mut term = fed(10, 2, "a");
    term.scroll_view(0);
    term.feed(b"");
    assert!(term.take_dirty(), "a later call without effect keeps it");
    term.select(SelectionKind::Character, anchor(0, 0, false));
    term.extend_selection(anchor(0, 0, false));
    term.scroll_view(0);
    assert!(term.take_dirty());
}

#[test]
fn synchronized_updates_can_be_given_up() {
    let mut term = fed(10, 2, "\x1b[?2026h");
    assert!(term.modes().synchronized);
    term.take_dirty();
    term.end_synchronized();
    assert!(!term.modes().synchronized);
    assert!(term.take_dirty(), "what was held back must be drawn");
}

#[test]
fn cursor_shapes() {
    for (code, shape) in [
        (0, CursorShape::Block),
        (1, CursorShape::Block),
        (2, CursorShape::Block),
        (3, CursorShape::Underline),
        (4, CursorShape::Underline),
        (5, CursorShape::Bar),
        (6, CursorShape::Bar),
    ] {
        let term = fed(10, 2, &format!("\x1b[6 q\x1b[{code} q"));
        assert_eq!(term.cursor_shape(), shape, "{code}");
    }
}

/// Styles as xterm documents them: on, off, and what stays untouched.
#[test]
fn styles_switch_on_and_off() {
    let pen = |sgr: &str| fed(10, 1, &format!("\x1b[{sgr}mx")).row(0).cells[0].flags;
    for (on, off, flag) in [
        (1, 22, Flags::BOLD),
        (2, 22, Flags::DIM),
        (3, 23, Flags::ITALIC),
        (4, 24, Flags::UNDERLINE),
        (21, 24, Flags::UNDERLINE),
        (7, 27, Flags::INVERSE),
        (8, 28, Flags::HIDDEN),
        (9, 29, Flags::STRIKE),
    ] {
        assert_eq!(pen(&on.to_string()), flag, "{on}");
        assert_eq!(pen(&format!("{on};{off}")), Flags::default(), "{off}");
        assert_eq!(pen(&format!("{on};0")), Flags::default(), "{on};0");
        assert_eq!(pen(&format!("{on};39;49")), flag, "{on};39;49");
    }
    assert_eq!(pen("4:0"), Flags::default());
    assert_eq!(pen("4:3"), Flags::UNDERLINE);
    let all = "1;2;3;4;7;8;9";
    assert!(!pen(&format!("{all};27")).contains(Flags::INVERSE));
    assert!(pen(&format!("{all};27")).contains(Flags::HIDDEN));
}

#[test]
fn colours_by_number() {
    let colors = |sgr: &str| {
        let term = fed(10, 1, &format!("\x1b[{sgr}mx"));
        let cell = &term.row(0).cells[0];
        (cell.fg, cell.bg)
    };
    for n in 0..8u8 {
        let (normal, bright) = (Color::Indexed(n), Color::Indexed(n + 8));
        assert_eq!(colors(&(30 + n).to_string()), (normal, Color::Default));
        assert_eq!(colors(&(40 + n).to_string()), (Color::Default, normal));
        assert_eq!(colors(&(90 + n).to_string()), (bright, Color::Default));
        assert_eq!(colors(&(100 + n).to_string()), (Color::Default, bright));
    }
    assert_eq!(
        colors("31;42;39"),
        (Color::Default, Color::Indexed(2)),
        "39 resets the foreground only"
    );
    assert_eq!(colors("31;42;49"), (Color::Indexed(1), Color::Default));
}

/// Where the cursor ends up in a 20x10 terminal, starting at row 4, column 5 (from zero).
#[test]
fn cursor_movement() {
    for (sequence, row, col) in [
        ("\x08", 4, 4),
        ("\x1b[A", 3, 5),
        ("\x1b[2A", 2, 5),
        ("\x1b[3B", 7, 5),
        ("\x1b[3e", 7, 5),
        ("\x1b[C", 4, 6),
        ("\x1b[4C", 4, 9),
        ("\x1b[4a", 4, 9),
        ("\x1b[99C", 4, 19),
        ("\x1b[2D", 4, 3),
        ("\x1b[99D", 4, 0),
        ("\x1b[2E", 6, 0),
        ("\x1b[2F", 2, 0),
        ("\x1b[9G", 4, 8),
        ("\x1b[9`", 4, 8),
        ("\x1b[9d", 8, 5),
        ("\x1b[3;7H", 2, 6),
        ("\x1b[3;7f", 2, 6),
        ("\x1b[H", 0, 0),
        ("\x1b[I", 4, 8),
        ("\x1b[2I", 4, 16),
        ("\x1b[Z", 4, 0),
        ("\x1bD", 5, 5),
        ("\x1bE", 5, 0),
        ("\x1bM", 3, 5),
        ("\n", 5, 5),
        ("\x0b", 5, 5),
        ("\r", 4, 0),
        ("\x1b[20h\n", 5, 0),
        ("\x1b[20h\x1b[20l\n", 5, 5),
    ] {
        let term = fed(20, 10, &format!("\x1b[5;6H{sequence}"));
        assert_eq!(term.cursor(), at(row, col), "{sequence:?}");
    }
}

#[test]
fn every_way_to_save_and_restore_the_cursor() {
    for (save, restore) in [
        ("\x1b7", "\x1b8"),
        ("\x1b[s", "\x1b[u"),
        ("\x1b[?1048h", "\x1b[?1048l"),
    ] {
        let term = fed(
            20,
            5,
            &format!("\x1b[3;4H\x1b[1m{save}\x1b[0m\x1b[H{restore}x"),
        );
        assert_eq!(term.cursor(), at(2, 4), "{save:?}");
        assert_eq!(term.row(2).cells[3].flags, Flags::BOLD, "{save:?}");
    }
}

/// Erasing, inserting, deleting and scrolling in a screen of `abcde` lines.
#[test]
fn editing() {
    let start = "abcde\r\nfghij\r\nklmno\x1b[2;3H";
    for (sequence, expected) in [
        ("\x1b[K", "abcde\nfg\nklmno"),
        ("\x1b[0K", "abcde\nfg\nklmno"),
        ("\x1b[1K", "abcde\n   ij\nklmno"),
        ("\x1b[2K", "abcde\n\nklmno"),
        ("\x1b[7K", "abcde\nfghij\nklmno"),
        ("\x1b[J", "abcde\nfg"),
        ("\x1b[1J", "\n   ij\nklmno"),
        ("\x1b[2J", ""),
        ("\x1b[X", "abcde\nfg ij\nklmno"),
        ("\x1b[2X", "abcde\nfg  j\nklmno"),
        ("\x1b[@", "abcde\nfg hi\nklmno"),
        ("\x1b[2P", "abcde\nfgj\nklmno"),
        ("\x1b[L", "abcde\n\nfghij"),
        ("\x1b[M", "abcde\nklmno"),
        ("\x1b[S", "fghij\nklmno"),
        ("\x1b[T", "\nabcde\nfghij"),
        ("\x1b[4hX\x1b[4lY", "abcde\nfgXYi\nklmno"),
        // Outside the scrolling region nothing is inserted or deleted.
        ("\x1b[2;3r\x1b[HZ\x1b[L", "Zbcde\nfghij\nklmno"),
        ("\x1b[2;3r\x1b[HZ\x1b[M", "Zbcde\nfghij\nklmno"),
        ("\x1b[2;3r\x1b[S", "abcde\nklmno"),
        ("\x1b[2;3r\x1b[T", "abcde\n\nfghij"),
    ] {
        let text = screen(5, 3, &format!("{start}{sequence}"));
        assert_eq!(text, expected, "{sequence:?}");
    }
}

#[test]
fn scrolling_regions_keep_the_cursor_inside() {
    // Up and down stop at the edges of the region if the cursor is inside.
    let row = |text: &str| fed(10, 10, &format!("\x1b[3;6r{text}")).cursor().row;
    assert_eq!(row("\x1b[4;1H\x1b[9A"), 2);
    assert_eq!(row("\x1b[4;1H\x1b[9B"), 5);
    assert_eq!(row("\x1b[3;1H\x1b[A"), 2, "first row of the region");
    assert_eq!(row("\x1b[6;1H\x1b[B"), 5, "last row of the region");
    assert_eq!(row("\x1b[2;1H\x1b[9A"), 0);
    assert_eq!(row("\x1b[7;1H\x1b[9B"), 9);
    // Below the region a line feed stops at the last row without scrolling.
    let term = fed(10, 4, "a\x1b[1;2r\x1b[4;1Hb\n\n");
    assert_eq!(term.cursor().row, 3);
    assert_eq!(term.screen_text(), "a\n\n\nb");
}

#[test]
fn modes_can_be_queried() {
    for mode in [
        "4", "20", "?1", "?6", "?7", "?25", "?47", "?1000", "?1002", "?1003", "?1004", "?1006",
        "?1007", "?1047", "?1049", "?2004", "?2026",
    ] {
        for (last, value) in [('h', 1), ('l', 2)] {
            let mut term = fed(10, 3, &format!("\x1b[{mode}{last}\x1b[{mode}$p"));
            let reply = String::from_utf8(term.take_replies()).unwrap();
            assert_eq!(reply, format!("\x1b[{mode};{value}$y"), "{mode}{last}");
        }
    }
    let mut term = fed(10, 3, "\x1b[?1002h\x1b[?1003$p\x1b[?9999$p");
    assert_eq!(term.take_replies(), b"\x1b[?1003;2$y\x1b[?9999;0$y");
}

#[test]
fn identification_and_status() {
    for (request, reply) in [
        ("\x1b[c", "\x1b[?62;22c"),
        ("\x1b[0c", "\x1b[?62;22c"),
        ("\x1b[1c", ""),
        ("\x1bZ", "\x1b[?62;22c"),
        ("\x1b[>c", "\x1b[>0;100;0c"),
        ("\x1b[>1c", ""),
        ("\x1b[5n", "\x1b[0n"),
        ("\x1b[?5n", ""),
        ("\x1b[2;3H\x1b[6n", "\x1b[2;3R"),
        ("\x1b[2;3H\x1b[?6n", "\x1b[?2;3R"),
        ("\x1b[18t", "\x1b[8;5;20t"),
        ("\x1b[19t", ""),
        (
            "\x1b[>q",
            concat!("\x1bP>|KRT ", env!("CARGO_PKG_VERSION"), "\x1b\\"),
        ),
        ("\x1b]10;?\x07", "\x1b]10;rgb:ffff/ffff/ffff\x07"),
        ("\x1b]11;?\x07", "\x1b]11;rgb:0000/0000/0000\x07"),
        ("\x1b]12;?\x07", "\x1b]12;rgb:ffff/ffff/ffff\x07"),
        ("\x1b]10;red\x07", ""),
        ("\x1b]11;red\x07", ""),
        ("\x1b]12;red\x07", ""),
    ] {
        let mut term = Terminal::new(Size::new(20, 5), 0, WHITE_ON_BLACK);
        term.feed(request.as_bytes());
        let got = String::from_utf8(term.take_replies()).unwrap();
        // Either terminator is valid.
        assert_eq!(
            got.replace("\x1b\\", "\x07"),
            reply.replace("\x1b\\", "\x07"),
            "{request:?}"
        );
    }
}

const WHITE_ON_BLACK: ReportedColors = ReportedColors {
    foreground: [255; 3],
    background: [0; 3],
};

#[test]
fn tab_stops_after_growing() {
    let mut term = term(10, 2);
    term.resize(Size::new(40, 2));
    for col in [8, 16, 24, 32, 39, 39] {
        term.feed(b"\t");
        assert_eq!(term.cursor().col, col);
    }
}

#[test]
fn changes_elsewhere_keep_the_selection() {
    let mut term = fed(5, 3, "one\r\ntwo");
    selected(
        &mut term,
        SelectionKind::Character,
        anchor(1, 0, false),
        anchor(1, 2, true),
    );
    term.feed(b"\x1b[1;1Hx\x1b[3;1Hy");
    assert_eq!(term.selected_text().as_deref(), Some("two"));
}

#[test]
fn scrolling_without_history_ends_the_selection() {
    for (scrollback, sequence) in [(0, "\n"), (100, "\x1b[1;2r\x1b[2;1H\n")] {
        let mut term = Terminal::new(Size::new(5, 3), scrollback, COLORS);
        term.feed(b"one\r\ntwo\r\nsix");
        term.select(SelectionKind::Character, anchor(0, 0, false));
        term.extend_selection(anchor(0, 2, true));
        assert!(term.selection().is_some());
        term.feed(sequence.as_bytes());
        assert!(term.selection().is_none(), "{scrollback}");
    }
}

#[test]
fn unread_replies_are_limited_but_not_too_early() {
    let mut term = term(5, 2);
    term.feed(&b"\x1b[5n".repeat(10_000));
    assert_eq!(term.take_replies().len(), 40_000);
    term.feed(&b"\x1b[5n".repeat(100_000));
    assert_eq!(term.take_replies().len(), 64 * 1024);
}

#[test]
fn clipboard_targets() {
    for (target, primary) in [
        ("c", false),
        ("p", true),
        ("", false),
        ("pc", false),
        ("s", false),
    ] {
        let mut term = fed(10, 1, &format!("\x1b]52;{target};aGk=\x07"));
        let data = "aGk=".to_owned();
        assert_eq!(
            term.take_events(),
            [Event::SetClipboard { primary, data }],
            "{target:?}"
        );
    }
}

/// Programs that count columns give it one, like xterm.
#[test]
fn soft_hyphens_take_a_column() {
    let term = fed(10, 1, "a\u{ad}b");
    assert_eq!(term.cursor().col, 3);
    assert_eq!(term.row(0).cells[1].c, '\u{ad}');
}

#[test]
fn narrowing_for_a_moment_loses_no_history() {
    let mut term = Terminal::new(Size::new(20, 5), 100, COLORS);
    for n in 0..105 {
        term.feed(format!("\r\n{n:020}").as_bytes());
    }
    let before = all_text(&term);
    term.resize(Size::new(10, 5));
    term.resize(Size::new(20, 5));
    let mut after = all_text(&term);
    // The top row stayed in place, which leaves room at the bottom.
    after.truncate(after.iter().rposition(|row| !row.is_empty()).unwrap() + 1);
    assert_eq!(after, before);

    // Output while narrow does not remove everything above the limit at once.
    term.resize(Size::new(10, 5));
    let rows = term.state.screen().grid.history_len();
    assert!(rows > 150);
    term.feed(b"\r\nx");
    assert!(term.state.screen().grid.history_len() >= rows);
    // But there is a limit.
    term.resize(Size::new(2, 5));
    assert!(term.state.screen().grid.history_len() <= 400);
}

#[test]
fn entering_the_alternate_screen_again_clears_it() {
    let term = fed(10, 2, "\x1b[?1049h\x1b[Hfoo\x1b[?1049h");
    assert_eq!(term.screen_text(), "");
    // Only this mode does, like in xterm.
    let term = fed(10, 2, "\x1b[?1047h\x1b[Hfoo\x1b[?1047h");
    assert_eq!(term.screen_text(), "foo");
}

#[test]
fn both_clipboards_in_one_go() {
    let mut term = fed(
        10,
        1,
        "\x1b]52;c;YQ==\x07\x1b]52;p;Yg==\x07\x1b]52;c;Yw==\x07",
    );
    let copy = |primary, data: &str| Event::SetClipboard {
        primary,
        data: data.into(),
    };
    assert_eq!(
        term.take_events(),
        [copy(true, "Yg=="), copy(false, "Yw==")]
    );
}

/// Short lines may take more rows than the limit for a while, but never more memory.
#[test]
fn rewrapping_does_not_raise_the_limit_for_good() {
    let mut term = Terminal::new(Size::new(80, 5), 100, COLORS);
    for _ in 0..200 {
        term.feed(format!("\r\n{}", "x".repeat(80)).as_bytes());
    }
    term.resize(Size::new(20, 5));
    term.feed("\r\ny".repeat(1000).as_bytes());
    term.resize(Size::new(80, 5));
    for _ in 0..1000 {
        term.feed(format!("\r\n{}", "x".repeat(80)).as_bytes());
    }
    assert!((100..=105).contains(&term.state.screen().grid.history_len()));
}

#[test]
fn sizes_in_pixels() {
    let mut term = fed(80, 24, "\x1b[14t\x1b[16t");
    assert!(term.take_replies().is_empty(), "not known yet");
    term.set_cell_size((11, 20));
    term.feed(b"\x1b[14t\x1b[16t");
    assert_eq!(term.take_replies(), b"\x1b[4;480;880t\x1b[6;20;11t");
    // A reset does not change the window.
    term.feed(b"\x1bc\x1b[16t");
    assert_eq!(term.take_replies(), b"\x1b[6;20;11t");
}

/// How programs find out whether images are supported.
#[test]
fn image_queries_are_answered_in_order() {
    let mut term = fed(80, 24, "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[c");
    let replies = String::from_utf8(term.take_replies()).unwrap();
    assert!(
        replies.starts_with("\x1b_Gi=31;OK\x1b\\\x1b[?"),
        "{replies:?}"
    );
    assert_eq!(term.screen_text(), "");
    // Other application commands are ignored.
    term.feed(b"\x1b_X\x1b\\");
    assert!(term.take_replies().is_empty());
}

/// Otherwise a reset after each image would lift the limit for decompression.
#[test]
fn a_reset_keeps_the_limits_for_images() {
    let image = "\x1b_Ga=t,I=1,s=1,v=1;AAAAAA==\x1b\\";
    let mut term = fed(10, 1, &format!("{image}\x1bc{image}"));
    let replies = String::from_utf8(term.take_replies()).unwrap();
    assert!(
        replies.contains("i=1,") && replies.contains("i=2,"),
        "{replies:?}"
    );
}

const PROMPT: &str = "\x1b]133;A\x07$ \x1b]133;B\x07";

/// A prompt, a command and its output, as a shell shows them.
fn command(name: &str, output: &str, status: u8) -> String {
    format!("{PROMPT}{name}\r\n\x1b]133;C\x07{output}\x1b]133;D;{status}\x07")
}

fn top(term: &Terminal) -> String {
    let mut text = String::new();
    push_text(&term.view_row(0).cells, &mut text);
    text.trim_end().to_owned()
}

#[test]
fn the_view_goes_from_prompt_to_prompt() {
    let long = "x\r\n".repeat(6);
    let mut term = term(10, 4);
    for name in ["one", "two", "three"] {
        term.feed(command(name, &long, 0).as_bytes());
    }
    term.feed(PROMPT.as_bytes());
    let mut seen = Vec::new();
    while term.show_previous_prompt() {
        seen.push(top(&term));
    }
    assert_eq!(seen, ["$ three", "$ two", "$ one"]);
    assert!(term.show_next_prompt());
    assert_eq!(top(&term), "$ two");
    assert!(term.show_next_prompt() && term.show_next_prompt());
    assert_eq!(term.view_offset(), 0, "the last one is on the screen");
    // Programs that fill the screen have no prompts.
    term.feed(b"\x1b[?1049h");
    assert!(!term.show_previous_prompt());
    term.feed(PROMPT.as_bytes());
    term.feed(b"\x1b[?1049l");
    assert!(term.show_previous_prompt());
    assert_eq!(top(&term), "$ three");
}

#[test]
fn without_marks_there_are_no_prompts() {
    let mut term = fed(10, 3, &"$ ls\r\nx\r\n".repeat(9));
    assert!(!term.show_previous_prompt() && !term.show_next_prompt());
    assert_eq!(term.view_offset(), 0);
    assert_eq!(term.last_output(), None);
}

#[test]
fn the_output_of_the_last_command() {
    let mut term = fed(10, 4, &command("a", "one\r\n  two  \r\n\r\n", 0));
    assert_eq!(term.last_output().unwrap(), "one\n  two");
    // Long lines are one, and a missing line end is no problem.
    term.feed(command("b", "0123456789abcdef", 1).as_bytes());
    assert_eq!(term.last_output().unwrap(), "0123456789abcdef");
    // The next one has not ended.
    term.feed(format!("\r\n{PROMPT}c\r\n\x1b]133;C\x07more").as_bytes());
    assert_eq!(term.last_output().unwrap(), "0123456789abcdef");
    term.feed(b"\x1b]133;D\x07\r\n");
    assert_eq!(term.last_output().unwrap(), "more");
    term.feed(command("true", "", 0).as_bytes());
    assert_eq!(term.last_output(), None);
}

#[test]
fn output_that_left_the_history_is_gone() {
    let mut term = fed(10, 3, &command("a", "x\r\n", 0));
    term.feed("y\r\n".repeat(300).as_bytes());
    assert!(!term.show_previous_prompt());
    assert_eq!(term.last_output(), None);
    term.feed(command("b", "z\r\n", 0).as_bytes());
    term.feed(b"\r\n\r\n\r\n\x1b[3J");
    assert!(!term.show_previous_prompt());
}

#[test]
fn commands_are_reported() {
    let mut term = term(10, 3);
    term.feed(b"\x1b]133;C\x07");
    assert_eq!(term.take_events(), [Event::CommandStarted]);
    for (mark, failed) in [
        ("D", false),
        ("D;0", false),
        ("D;1", true),
        ("D;130;x", true),
    ] {
        term.feed(format!("\x1b]133;{mark}\x07\x1b]133;D;9\x07").as_bytes());
        let ended = term.take_events();
        term.feed(b"\x1b]133;C\x07");
        term.take_events();
        assert_eq!(ended, [Event::CommandEnded { failed }], "{mark}");
    }
    term.feed(b"\x1b]133;\x07\x1b]133\x07\x1b]133;Z;;\x07\x1b[?1049h\x1b]133;C\x07");
    assert_eq!(term.take_events(), []);
}

#[test]
fn further_lines_of_a_prompt_are_no_prompts() {
    let mut term = fed(10, 2, &format!("{PROMPT}for\r\n\x1b]133;A;k=s\x07> x\r\n"));
    term.feed("x\r\n".repeat(5).as_bytes());
    assert!(term.show_previous_prompt());
    assert_eq!(top(&term), "$ for");
}

proptest! {
    /// Each prompt has its own text, and is found by it after anything that moves text.
    #[test]
    fn prompts_stay_with_their_text(
        steps in prop::collection::vec((0..5u8, 1..40usize, 2..9usize), 1..40),
    ) {
        let mut term = term(12, 5);
        for (number, (kind, cols, rows)) in steps.into_iter().enumerate() {
            match kind {
                0 => term.resize(Size::new(cols.max(6), rows)),
                1 => term.feed("out ".repeat(cols).as_bytes()),
                2 => term.feed(b"\x1b[1;3r\x1b[3;1H\n\n\x1b[r\x1b[99;1H\r\n"),
                _ => {
                    let text = format!("\r\n{}", command(&number.to_string(), "o\r\n", 0));
                    term.feed(text.as_bytes());
                }
            }
            term.scroll_view(isize::MIN);
            let last = term.view_line(0);
            while term.show_previous_prompt() {
                prop_assert!(top(&term).starts_with("$ "), "{:?}", top(&term));
                prop_assert!(term.view_line(0) < last);
            }
            term.scroll_view(isize::MIN);
        }
    }
}

/// Whatever programs join, no emoji may vanish.
#[test]
fn emoji_after_a_full_cell_are_kept() {
    let joiner = '\u{200d}';
    for start in [
        format!("❤\u{fe0f}{joiner}🔥{joiner}"),
        format!("🧑🏻{joiner}❤\u{fe0f}{joiner}💋{joiner}🧑🏿{joiner}"),
        format!("👍🏽{}", format!("{joiner}😀").repeat(9)),
    ] {
        let text = screen(40, 2, &format!("{start}{joiner}😃😁😂abc"));
        for c in ['😃', '😁', '😂'] {
            assert!(text.contains(c), "{c} is missing in {text:?}");
        }
        assert!(text.ends_with("abc"));
    }
}

#[test]
fn emoji_that_do_not_ask_for_a_picture_are_joined() {
    for text in [
        "❤\u{200d}🔥",
        "🏳\u{200d}🌈",
        "⛹\u{200d}♂\u{fe0f}",
        "👁\u{200d}🗨",
    ] {
        let term = fed(20, 2, text);
        assert_eq!(term.cursor(), at(0, 2), "{text}");
        assert_eq!(term.screen_text(), text);
    }
    for (text, col) in [
        ("─\u{200d}─", 2),
        ("1\u{200d}😀", 3),
        ("ب\u{200d}ب", 2),
        ("中\u{200d}😀", 4),
    ] {
        assert_eq!(fed(20, 2, text).cursor(), at(0, col), "{text}");
    }
}

#[test]
fn an_address_ends_before_an_emoji() {
    let term = fed(60, 2, "https://a.example/1\u{fe0f}\u{20e3}x/y");
    let link = term.link_at(at(0, 5)).unwrap();
    assert_eq!(&*link.address, "https://a.example/");
    let cells: Vec<&Cell> = term.row(0).cells.iter().collect();
    assert_eq!(&*link::in_cells(&cells)[0].1, "https://a.example/");
}

#[test]
fn a_command_typed_ahead_does_not_hide_the_end_of_the_last_one() {
    let mut term = term(10, 3);
    term.feed(b"\x1b]133;C\x07");
    term.take_events();
    term.feed(b"\x1b]133;D;1\x07\x1b]133;A\x07\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;C\x07");
    let ended = Event::CommandEnded { failed: true };
    assert_eq!(term.take_events(), [ended, Event::CommandStarted]);
}

#[test]
fn the_first_end_counts() {
    // zsh marks a missing line end before it lets anyone know.
    let text = format!("{PROMPT}x\r\n\x1b]133;C\x07foo\x1b]133;D;0\x07%      \r\n\x1b]133;D;0\x07");
    assert_eq!(fed(10, 4, &text).last_output().unwrap(), "foo");
}

#[test]
fn prompts_move_with_lines_inside_the_screen() {
    let text = format!("top\r\n{PROMPT}one\r\nx\r\n{PROMPT}two");
    for (keys, line) in [
        ("\x1b[H\x1b[2L", 3),
        ("\x1b[2;1H\x1b[L", 2),
        ("\x1b[2T", 3),
        ("\x1b[3;1H\x1b[M", 1),
        ("\x1b[2;6r\x1b[2;1H\x1bM\x1b[r", 2),
    ] {
        let mut term = fed(10, 8, &text);
        term.feed(keys.as_bytes());
        assert_eq!(term.state.commands.after(0), Some(line), "{keys:?}");
        let found = term.state.commands.before(u64::MAX).unwrap() as usize;
        assert_eq!(
            term.screen_text().lines().nth(found),
            Some("$ two"),
            "{keys:?}"
        );
    }
    // There is nothing above the first line.
    let mut term = fed(10, 8, &format!("{PROMPT}one"));
    term.feed(b"\x1b[H\x1b[M");
    assert_eq!(term.state.commands.before(u64::MAX), None);
    for keys in ["\x1b[2J", "\x1bc", "\x1b[H\x1b[J\x1b[2J"] {
        let mut term = fed(10, 8, &text);
        term.feed(keys.as_bytes());
        assert_eq!(term.state.commands.before(u64::MAX), None, "{keys:?}");
    }
}

#[test]
fn prompts_in_the_history_survive_a_reset_but_not_their_lines() {
    let mut term = fed(10, 3, &format!("{PROMPT}one\r\n{}", "x\r\n".repeat(5)));
    term.feed(b"\x1bc");
    assert!(term.show_previous_prompt());
    // A narrow window needs more lines than there are.
    let mut term = Terminal::new(Size::new(40, 2), 5, COLORS);
    term.feed(format!("{PROMPT}one\r\n{}", "0123456789".repeat(16)).as_bytes());
    term.resize(Size::new(4, 2));
    assert!(!term.show_previous_prompt());
}
