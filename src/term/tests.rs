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

#[test]
fn replies() {
    let reply = |query: &str| String::from_utf8(fed(80, 24, query).take_replies()).unwrap();
    assert_eq!(reply("\x1b[c"), "\x1b[?62;22c");
    assert_eq!(reply("\x1b[>c"), "\x1b[>0;100;0c");
    assert_eq!(reply("\x1b[5n"), "\x1b[0n");
    assert_eq!(reply("ab\x1b[6n"), "\x1b[1;3R");
    assert_eq!(reply("\x1b[?2004h\x1b[?2004$p"), "\x1b[?2004;1$y");
    assert_eq!(reply("\x1b[?2026$p"), "\x1b[?2026;2$y");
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
            Event::SetClipboard("aGk=".into())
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
    let mut terminal = Terminal::new(
        Size::new(5, 4),
        10,
        ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        },
    );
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
    let mut terminal = Terminal::new(
        Size::new(100, 30),
        20_000,
        ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        },
    );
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
