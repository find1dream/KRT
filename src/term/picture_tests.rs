//! Images among text. Cells are 10x20 pixels.

use proptest::prelude::*;

use super::*;
use crate::base64::encode;

const COLORS: ReportedColors = ReportedColors {
    foreground: [255; 3],
    background: [0; 3],
};

fn terminal(cols: usize, rows: usize, history: usize) -> Terminal {
    let mut term = Terminal::new(Size::new(cols, rows), history, COLORS);
    term.set_cell_size((10, 20));
    term
}

/// Transmits and displays an image of this size in pixels.
fn image(width: usize, height: usize, keys: &str) -> String {
    let data = encode(&vec![0; width * height * 3]);
    format!("\x1b_Ga=T,f=24,s={width},v={height},{keys};{data}\x1b\\")
}

/// z-index, row, column, columns and rows of each picture in view.
fn shown(term: &Terminal) -> Vec<(i32, isize, usize, u32, u32)> {
    let pictures = term.pictures();
    pictures
        .map(|p| (p.z, p.row, p.col as usize, p.cols, p.rows))
        .collect()
}

/// Rows in which a picture is visible, relative to the view.
fn visible_rows(term: &Terminal, z: i32) -> Option<std::ops::Range<isize>> {
    let picture = term.pictures().find(|picture| picture.z == z)?;
    let (from, to) = (picture.kept.start as isize, picture.kept.end as isize);
    Some(picture.row + from..picture.row + to)
}

fn at(term: &Terminal) -> (usize, usize) {
    (term.cursor().row, term.cursor().col)
}

fn replies(term: &mut Terminal) -> String {
    let replies = String::from_utf8(term.take_replies()).unwrap();
    replies.replace("\x1b_G", "<").replace("\x1b\\", ">")
}

#[test]
fn an_image_takes_the_cells_it_needs() {
    for (width, height, keys, size) in [
        (25, 30, "q=0", (3, 2)),
        (20, 40, "q=0", (2, 2)),
        (20, 40, "X=1,Y=1", (3, 3)),
        (20, 40, "c=4", (4, 4)),
        (20, 40, "r=1", (1, 1)),
        (20, 40, "c=5,r=3", (5, 3)),
        (20, 40, "c=5,r=3,X=9", (5, 3)),
        (40, 40, "x=10,w=10", (1, 2)),
        (40, 40, "x=35,y=35,w=100,h=100", (1, 1)),
    ] {
        let mut term = terminal(20, 10, 0);
        term.feed(format!("\x1b[2;3H{}", image(width, height, keys)).as_bytes());
        assert_eq!(shown(&term), [(0, 1, 2, size.0, size.1)], "{keys}");
        // Behind the last row, like kitty.
        let expected = (size.1 as usize, 2 + size.0 as usize);
        assert_eq!(at(&term), expected, "{keys}");
    }
}

#[test]
fn impossible_placements_are_refused() {
    let mut term = terminal(20, 10, 0);
    for keys in ["x=20", "y=40", "c=4000000000", "r=4000000000", "U=2", "P=3"] {
        term.feed(image(20, 40, &format!("i=5,{keys}")).as_bytes());
        assert!(replies(&mut term).contains("EINVAL"), "{keys}");
        assert_eq!(shown(&term), [], "{keys}");
        assert_eq!(at(&term), (0, 0), "{keys}");
    }
    term.feed(b"\x1b_Ga=p,i=99\x1b\\\x1b_Ga=p,I=98\x1b\\");
    let replies = replies(&mut term);
    assert!(replies.contains("i=99;ENOENT") && replies.contains("I=98;ENOENT"));
}

#[test]
fn the_cursor_can_stay_or_wrap_or_scroll() {
    let mut term = terminal(5, 4, 10);
    term.feed(image(20, 40, "C=1").as_bytes());
    assert_eq!(at(&term), (0, 0));
    term.feed(format!("\x1b[1;4H{}", image(20, 40, "z=1")).as_bytes());
    assert_eq!(at(&term), (2, 0), "the next row at the right edge");
    term.feed(format!("\x1b[4;1H{}", image(10, 60, "z=2")).as_bytes());
    assert_eq!(at(&term), (3, 1));
    assert_eq!(visible_rows(&term, 2), Some(1..4), "scrolled by two rows");
    assert_eq!(visible_rows(&term, 0), None);
    term.scroll_view(2);
    assert_eq!(visible_rows(&term, 0), Some(0..2), "in the history");
}

#[test]
fn an_image_taller_than_the_screen_is_kept_in_the_history() {
    let mut term = terminal(5, 3, 100);
    term.feed(image(10, 200, "q=0").as_bytes());
    assert_eq!(visible_rows(&term, 0), Some(-7..3));
    term.scroll_view(7);
    assert_eq!(visible_rows(&term, 0), Some(0..10));
}

#[test]
fn images_leave_with_their_history() {
    let mut term = terminal(5, 2, 3);
    term.feed(image(10, 40, "q=0").as_bytes());
    term.feed(b"\n\n\n\n");
    term.scroll_view(9);
    assert_eq!(visible_rows(&term, 0), Some(-1..1), "one row is left");
    term.feed(b"\n");
    assert_eq!(term.picture_count(), 0);

    let mut term = terminal(5, 2, 0);
    term.feed(image(10, 40, "q=0").as_bytes());
    term.feed(b"\n");
    assert_eq!(visible_rows(&term, 0), Some(-1..1));
    term.feed(b"\n");
    assert_eq!(term.picture_count(), 0);
}

#[test]
fn margins_move_and_cut_only_images_between_them() {
    for history in [0, 10] {
        // Rows 1 to 3 scroll; the images are above, across, inside and below.
        let setup = [
            image(10, 20, "C=1,z=1"),
            format!("\x1b[1;2H{}", image(10, 40, "C=1,z=2")),
            format!("\x1b[3;3H{}", image(10, 40, "C=1,z=3")),
            format!("\x1b[5;4H{}", image(10, 20, "C=1,z=4")),
            "\x1b[2;4r".to_owned(),
        ]
        .concat();
        let after = |scroll: &str| {
            let mut term = terminal(8, 6, history);
            term.feed(setup.as_bytes());
            term.feed(scroll.as_bytes());
            [1, 2, 3, 4].map(|z| visible_rows(&term, z))
        };
        let (above, across, below) = (Some(0..1), Some(0..2), Some(4..5));
        let rows = |inside| [above.clone(), across.clone(), inside, below.clone()];
        assert_eq!(after("\x1b[S"), rows(Some(1..3)), "{history}");
        assert_eq!(after("\x1b[2S"), rows(Some(1..2)));
        assert_eq!(
            after("\x1b[2S\x1b[T"),
            rows(Some(2..3)),
            "what is cut is lost"
        );
        assert_eq!(after("\x1b[3S"), rows(None));
        assert_eq!(after("\x1b[T"), rows(Some(3..4)));
        assert_eq!(after("\x1b[2T"), rows(None));
        // Inserted and deleted lines, from the row of the cursor.
        assert_eq!(after("\x1b[3;1H\x1b[L"), rows(Some(3..4)));
        assert_eq!(after("\x1b[3;1H\x1b[M"), rows(Some(2..3)));
        assert_eq!(after("\x1b[4;1H\x1b[M"), rows(Some(2..4)), "not across it");
    }
}

#[test]
fn a_margin_at_the_bottom_keeps_images_below_it_in_place() {
    for history in [0, 10] {
        let mut term = terminal(8, 4, history);
        term.feed(format!("\x1b[4;1H{}", image(10, 20, "C=1,z=1")).as_bytes());
        term.feed(format!("\x1b[1;1H{}", image(10, 20, "C=1,z=2")).as_bytes());
        term.feed(b"\x1b[1;3r\x1b[3;1H\n\n");
        assert_eq!(visible_rows(&term, 1), Some(3..4), "{history}");
        assert_eq!(visible_rows(&term, 2), None);
        assert_eq!(term.picture_count(), if history > 0 { 2 } else { 1 });
    }
}

#[test]
fn scrolling_back_down_moves_everything() {
    let mut term = terminal(8, 3, 0);
    term.feed(image(10, 40, "C=1").as_bytes());
    term.feed(b"\x1b[S");
    assert_eq!(visible_rows(&term, 0), Some(-1..1));
    term.feed(b"\x1b[T");
    assert_eq!(visible_rows(&term, 0), Some(0..2));
    term.feed(b"\x1b[3T");
    assert_eq!(term.picture_count(), 0);
}

#[test]
fn only_clearing_the_screen_clears_images() {
    let mut term = terminal(5, 2, 10);
    term.feed(image(10, 20, "z=1").as_bytes());
    term.feed(format!("\n\n{}", image(10, 20, "z=2,C=1")).as_bytes());
    term.feed(b"\x1b[H\x1b[J\x1b[1J\x1b[2K\x1b[9X\x1b[9P\x1b[9@text");
    assert!(visible_rows(&term, 2).is_some());
    term.feed(b"\x1b[2J");
    assert_eq!(visible_rows(&term, 2), None);
    assert_eq!(term.picture_count(), 1, "the history stays");
    term.feed(b"\x1b[3J");
    assert_eq!(term.picture_count(), 0);

    term.feed(image(10, 20, "z=3").as_bytes());
    term.feed(b"\x1bc");
    assert_eq!(term.picture_count(), 0);
}

#[test]
fn each_screen_has_its_own_images() {
    let mut term = terminal(5, 3, 10);
    term.feed(image(10, 20, "z=1").as_bytes());
    term.feed(b"\x1b[?1049h");
    assert_eq!(shown(&term), []);
    term.feed(image(10, 20, "z=2").as_bytes());
    term.feed(b"\x1b_Ga=d\x1b\\");
    assert_eq!(shown(&term), []);
    term.feed(image(10, 20, "z=2").as_bytes());
    term.feed(b"\x1b[?1049h");
    assert_eq!(shown(&term), [], "cleared like the text");
    term.feed(image(10, 20, "z=2").as_bytes());
    term.feed(b"\x1b[?1049l");
    assert_eq!(visible_rows(&term, 1), Some(0..1));
    assert_eq!(visible_rows(&term, 2), None);
    term.feed(b"\x1b[?1049h");
    assert_eq!(shown(&term), []);
}

#[test]
fn placements_have_names() {
    let mut term = terminal(20, 5, 0);
    term.feed(image(10, 20, "i=7,p=1,z=1").as_bytes());
    assert_eq!(replies(&mut term), "<i=7,p=1;OK>");
    term.feed(b"\x1b[3;5H\x1b_Ga=p,i=7,p=1,z=2\x1b\\");
    assert_eq!(replies(&mut term), "<i=7,p=1;OK>");
    assert_eq!(shown(&term), [(2, 2, 4, 1, 1)], "moved");
    term.feed(b"\x1b_Ga=p,i=7\x1b\\\x1b_Ga=p,i=7\x1b\\");
    assert_eq!(shown(&term).len(), 3, "nameless ones add up");

    // A number means the newest image with it.
    term.feed(image(10, 20, "I=4").as_bytes());
    term.feed(image(20, 20, "I=4").as_bytes());
    term.feed(b"\x1b[2J\x1b_Ga=p,I=4,p=9\x1b\\");
    assert!(replies(&mut term).ends_with("I=4,p=9;OK>"));
    assert_eq!(shown(&term)[0].3, 2);

    term.feed(image(10, 20, "i=7,C=1,z=8").as_bytes());
    term.feed(b"\x1b_Ga=t,f=24,i=7,s=1,v=1;AAAA\x1b\\");
    assert!(
        shown(&term).iter().all(|picture| picture.0 != 8),
        "replaced"
    );
}

#[test]
fn deleting() {
    let setup = [
        format!("\x1b[1;1H{}", image(20, 40, "i=1,p=5,C=1,z=1")),
        format!("\x1b[1;5H{}", image(10, 20, "i=2,C=1,z=2")),
        format!("\x1b[4;2H{}", image(10, 20, "i=3,C=1,z=3")),
        "\x1b[4;6H\x1b_Ga=p,i=3,p=6,C=1,z=4\x1b\\".to_owned(),
        "\x1b[2;2H".to_owned(),
    ]
    .concat();
    // What is deleted, the pictures that remain, and the images whose data does if the letter
    // is a capital one.
    let cases: [(&str, &[i32], &[u32]); 17] = [
        ("d=a", &[], &[]),
        ("d=i,i=3", &[1, 2], &[1, 2]),
        ("d=i,i=3,p=6", &[1, 2, 3], &[1, 2, 3]),
        ("d=i,i=1,p=9", &[1, 2, 3, 4], &[1, 2, 3]),
        ("d=i", &[1, 2, 3, 4], &[1, 2, 3]),
        ("d=c", &[2, 3, 4], &[2, 3]),
        ("d=p,x=2,y=1", &[2, 3, 4], &[2, 3]),
        ("d=p,x=3,y=1", &[1, 2, 3, 4], &[1, 2, 3]),
        ("d=p,y=1", &[1, 2, 3, 4], &[1, 2, 3]),
        ("d=q,x=5,y=1,z=2", &[1, 3, 4], &[1, 3]),
        ("d=q,x=5,y=1,z=3", &[1, 2, 3, 4], &[1, 2, 3]),
        ("d=x,x=2", &[2, 4], &[2, 3]),
        ("d=y,y=4", &[1, 2], &[1, 2]),
        ("d=z,z=4", &[1, 2, 3], &[1, 2, 3]),
        ("d=r,x=2,y=3", &[1], &[1]),
        ("d=f,i=1", &[1, 2, 3, 4], &[1, 2, 3]),
        ("d=?", &[1, 2, 3, 4], &[1, 2, 3]),
    ];
    for (keys, pictures, images) in cases {
        for capital in [false, true] {
            let mut keys = keys.to_owned();
            if capital {
                keys[2..3].make_ascii_uppercase();
            }
            let mut term = terminal(10, 5, 0);
            term.feed(setup.as_bytes());
            term.take_replies();
            term.feed(format!("\x1b_Ga=d,{keys}\x1b\\").as_bytes());
            assert_eq!(replies(&mut term), "");
            let left: Vec<i32> = shown(&term).iter().map(|picture| picture.0).collect();
            assert_eq!(left, pictures, "{keys}");
            let kept: Vec<u32> = term.images().iter().map(|image| image.id).collect();
            let expected: &[u32] = if capital { images } else { &[1, 2, 3] };
            assert_eq!(kept, expected, "{keys}");
        }
    }
}

#[test]
fn deleting_by_number_and_without_pictures() {
    let mut term = terminal(10, 5, 0);
    term.feed(image(10, 20, "I=4,z=1").as_bytes());
    term.feed(image(10, 20, "I=4,z=2").as_bytes());
    term.feed(b"\x1b_Ga=d,d=n,I=4\x1b\\");
    assert_eq!(visible_rows(&term, 2), None);
    assert!(visible_rows(&term, 1).is_some());
    assert_eq!(term.images().len(), 2);
    term.feed(b"\x1b_Ga=d,d=N,I=4\x1b\\");
    assert_eq!(term.images().len(), 1, "data without a picture");
}

#[test]
fn history_survives_deleting_what_is_visible() {
    let mut term = terminal(10, 2, 10);
    term.feed(image(10, 20, "i=1,z=1").as_bytes());
    term.feed(b"\n\n\x1b_Ga=p,i=1,z=2\x1b\\\x1b_Ga=d,d=A\x1b\\");
    assert_eq!(shown(&term), []);
    assert_eq!(term.picture_count(), 1);
    assert_eq!(term.images().len(), 1, "still used in the history");
}

#[test]
fn images_follow_rewrapped_text() {
    // In the text, behind its end, on a blank row, and below everything.
    let mut term = terminal(10, 6, 20);
    term.feed(b"abcdefgh\r\n\r\nxy");
    for (row, col, z) in [(0, 5, 1), (0, 9, 2), (1, 2, 3), (4, 1, 4)] {
        let place = image(10, 20, &format!("C=1,z={z}"));
        term.feed(format!("\x1b7\x1b[{};{}H{place}\x1b8", row + 1, col + 1).as_bytes());
    }
    let positions = |term: &Terminal| -> Vec<(i32, isize, usize)> {
        shown(term).iter().map(|p| (p.0, p.1, p.2)).collect()
    };
    let before = positions(&term);
    assert_eq!(before, [(1, 0, 5), (2, 0, 9), (3, 1, 2), (4, 4, 1)]);
    term.resize(Size::new(4, 8));
    assert_eq!(
        positions(&term),
        [(1, 1, 1), (2, 1, 5), (3, 2, 2), (4, 5, 1)]
    );
    term.resize(Size::new(10, 6));
    assert_eq!(positions(&term), before);
}

#[test]
fn images_alone_in_their_rows_stay_in_view() {
    let mut term = terminal(20, 4, 20);
    term.feed(format!("\x1b[1;9H{}", image(40, 20, "C=1")).as_bytes());
    term.resize(Size::new(10, 4));
    assert_eq!(shown(&term)[0].2, 6);
    term.feed(b"\x1b[1;1Htext");
    term.resize(Size::new(9, 4));
    assert_eq!(shown(&term)[0].2, 5, "also next to new text");
    term.feed(b"\x1b[2K\r");
    term.resize(Size::new(3, 4));
    assert_eq!(shown(&term)[0].2, 0);
    term.resize(Size::new(20, 4));
    assert_eq!(shown(&term)[0].2, 8);

    // One that was cut off before is not moved.
    let mut term = terminal(20, 4, 20);
    term.feed(format!("\x1b[1;19H{}", image(40, 20, "C=1")).as_bytes());
    term.resize(Size::new(19, 4));
    assert_eq!(shown(&term)[0].2, 18);
}

#[test]
fn the_alternate_screen_does_not_move_images_on_resize() {
    let mut term = terminal(10, 5, 20);
    term.feed(b"\x1b[?1049h\x1b[5;1H");
    term.feed(format!("\x1b[3;8H{}\x1b[5;1H", image(20, 20, "C=1")).as_bytes());
    for (cols, rows) in [(5, 2), (10, 5)] {
        term.resize(Size::new(cols, rows));
        assert_eq!(term.picture_count(), 1);
    }
    assert_eq!(shown(&term), [(0, 2, 7, 2, 1)]);
}

#[test]
fn resizing_without_history() {
    let mut term = terminal(10, 3, 0);
    term.feed(b"a\r\nb\r\nc");
    term.feed(image(10, 20, "C=1").as_bytes());
    term.resize(Size::new(10, 2));
    assert_eq!(visible_rows(&term, 0), Some(1..2));
    term.feed(b"\n\n");
    assert_eq!(term.picture_count(), 0);
}

#[test]
fn another_font_size_keeps_images_in_their_cells() {
    for (keys, smaller, larger) in [
        ("c=4,r=3", (4, 3), (4, 3)),
        ("c=4", (4, 4), (4, 4)),
        ("z=0", (2, 2), (2, 2)),
    ] {
        let mut term = terminal(20, 10, 0);
        term.feed(image(20, 40, keys).as_bytes());
        for (cell, size) in [((5, 10), smaller), ((20, 40), larger), ((10, 20), larger)] {
            term.set_cell_size(cell);
            let (_, _, _, cols, rows) = shown(&term)[0];
            assert_eq!((cols, rows), size, "{keys} {cell:?}");
        }
    }
    // Relatively narrower cells: as large as fits.
    let mut term = terminal(20, 10, 0);
    term.feed(image(20, 40, "C=1").as_bytes());
    term.set_cell_size((5, 20));
    assert_eq!(shown(&term), [(0, 0, 0, 2, 1)]);
}

#[test]
fn the_number_of_placements_is_limited() {
    let mut term = terminal(20, 10, 0);
    term.feed(image(10, 20, "i=1,C=1").as_bytes());
    for _ in 0..3000 {
        term.feed(b"\x1b_Ga=p,i=1,C=1,q=2\x1b\\");
    }
    assert!((100..=1100).contains(&term.picture_count()));
}

#[test]
fn images_without_pictures_make_room_first() {
    let mut term = terminal(20, 10, 0);
    term.feed(image(10, 20, "i=1,C=1").as_bytes());
    for _ in 0..1100 {
        term.feed(b"\x1b_Ga=t,I=1,q=2,f=24,s=1,v=1;AAAA\x1b\\");
    }
    assert_eq!(shown(&term).len(), 1);
    for _ in 0..1100 {
        term.feed(b"\x1b_Ga=T,C=1,q=2,f=24,s=1,v=1;AAAA\x1b\\");
    }
    assert!(shown(&term).len() <= 1024);
    assert!(term.images().len() <= 1024);
}

/// Nothing could display them again, e.g. the frames of a video.
#[test]
fn nameless_images_go_with_their_last_picture() {
    let removals = [
        "\x1b_Ga=d\x1b\\",
        "\x1b[2J",
        "\x1b[9T",
        "\n\n\n\n\n\n\n\n\n\n\n\n",
        "\x1b[2;3r\x1b[2S",
        "\x1b[2;3r\x1b[2T",
    ];
    for history in [0, 3] {
        for removal in removals {
            let mut term = terminal(10, 4, history);
            term.feed(b"\x1b[2;1H");
            term.feed(image(10, 20, "C=1").as_bytes());
            term.feed(image(10, 20, "C=1,i=7").as_bytes());
            assert_eq!(term.images().len(), 2);
            term.feed(removal.as_bytes());
            assert_eq!(term.picture_count(), 0, "{removal:?}");
            let left: Vec<u32> = term.images().iter().map(|image| image.id).collect();
            assert_eq!(left, [7], "{removal:?}");
        }
    }
    let mut term = terminal(10, 4, 0);
    term.feed(format!("\x1b[?1049h{}\x1b[?1049l", image(10, 20, "C=1")).as_bytes());
    assert_eq!(term.images().len(), 0);
}

#[test]
fn clearing_includes_what_is_below_the_screen() {
    for clear in ["\x1b[2J", "\x1b_Ga=d\x1b\\"] {
        let mut term = terminal(10, 10, 5);
        term.feed(format!("\x1b[9;1H{}\x1b[H", image(10, 20, "C=1")).as_bytes());
        term.resize(Size::new(10, 5));
        assert_eq!(term.picture_count(), 1);
        term.feed(clear.as_bytes());
        assert_eq!(term.picture_count(), 0);
    }
}

#[test]
fn deleting_one_placement_that_does_not_exist_keeps_the_image() {
    for keys in ["d=I,i=7,p=3", "d=N,I=8,p=3"] {
        let mut term = terminal(10, 4, 0);
        let name = if keys.contains("i=7") { "i=7" } else { "I=8" };
        term.feed(
            format!("\x1b_Ga=t,f=24,s=1,v=1,{name};AAAA\x1b\\\x1b_Ga=d,{keys}\x1b\\").as_bytes(),
        );
        assert_eq!(term.images().len(), 1, "{keys}");
    }
}

#[test]
fn screens_share_images_but_not_placements() {
    let mut term = terminal(10, 4, 0);
    term.feed(image(10, 20, "i=1,p=1,z=1").as_bytes());
    term.feed(b"\x1b[?1049h\x1b_Ga=p,i=1,p=1,z=2\x1b\\");
    assert_eq!(term.picture_count(), 2);
    term.feed(b"\x1b[?1049l");
    assert_eq!(visible_rows(&term, 1), Some(0..1));

    // New data for an id removes the old image from both.
    term.feed(b"\x1b[?1049h\x1b_Ga=t,f=24,i=1,s=1,v=1;AAAA\x1b\\");
    assert_eq!(term.picture_count(), 0);
}

#[test]
fn what_a_margin_cut_off_stays_cut_off_at_another_font_size() {
    let mut term = terminal(10, 8, 0);
    term.feed(image(20, 80, "C=1").as_bytes());
    term.feed(b"\x1b[S\x1b[T");
    term.feed(format!("\x1b[2;1H{}", image(20, 80, "C=1,z=1")).as_bytes());
    term.feed(b"\x1b[2;7r\x1b[2S");
    let before = term.pictures().last().map(|picture| picture.kept);
    assert_eq!(before, Some(2..4));
    term.set_cell_size((5, 40));
    term.feed(b"\x1b[T");
    term.set_cell_size((10, 20));
    assert_eq!(term.pictures().last().map(|picture| picture.kept), before);
}

#[test]
fn a_nameless_image_that_cannot_be_displayed_is_not_kept() {
    let mut term = terminal(10, 4, 0);
    term.feed(image(10, 20, "c=4000000").as_bytes());
    assert_eq!(term.images().len(), 0);
}

#[test]
fn placing_scrolls_a_limited_number_of_rows() {
    let mut term = terminal(10, 4, 5000);
    term.feed(image(10, 20, "r=9000").as_bytes());
    term.scroll_view(isize::MAX);
    assert!(
        (400..=500).contains(&term.view_offset()),
        "{}",
        term.view_offset()
    );
}

#[test]
fn placing_below_the_margins_does_not_scroll() {
    let mut term = terminal(10, 5, 10);
    term.feed(b"top\x1b[1;3r\x1b[5;1H");
    term.feed(image(10, 60, "q=0").as_bytes());
    assert_eq!(at(&term), (4, 1));
    assert!(term.screen_text().starts_with("top"));
}

/// This is how mpv plays videos: otherwise every frame would be kept and drawn.
#[test]
fn a_nameless_picture_that_covers_another_replaces_it() {
    let rgba = |alpha: u8, keys: &str| {
        let data = encode(&[9, 9, 9, alpha]);
        format!("\x1b_Ga=T,f=32,s=1,v=1,C=1,{keys};{data}\x1b\\")
    };
    // The second of two pictures, and how many are left.
    for (second, count) in [
        (rgba(255, "c=3,r=2"), 1),
        (image(5, 5, "C=1,c=3,r=2"), 1),
        (rgba(254, "c=3,r=2"), 2),
        (rgba(255, "c=3,r=1"), 2),
        (rgba(255, "c=2,r=2"), 2),
        (rgba(255, "c=3,r=2,X=1"), 2),
        (rgba(255, "c=3,r=2,z=1"), 2),
        (rgba(255, "c=3,r=2,i=3"), 2),
        (format!("\x1b[2C{}", rgba(255, "c=3,r=2")), 2),
    ] {
        let mut term = terminal(20, 10, 0);
        term.feed(format!("{}{second}", rgba(200, "c=3,r=2")).as_bytes());
        assert_eq!(term.picture_count(), count, "{second:?}");
        assert_eq!(term.images().len(), count, "{second:?}");
        // An image with a name can be used again.
        let mut term = terminal(20, 10, 0);
        term.feed(format!("{}{second}", rgba(200, "c=3,r=2,i=9")).as_bytes());
        assert_eq!(term.picture_count(), 2, "{second:?}");
    }
}

#[derive(Debug, Clone)]
enum Step {
    Text(String),
    Picture,
    Resize(usize, usize),
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        3 => "[a-z ]{0,12}(\r\n){0,3}".prop_map(Step::Text),
        2 => Just(Step::Picture),
        1 => (2usize..12, 1usize..7).prop_map(|(cols, rows)| Step::Resize(cols, rows)),
    ];
    proptest::collection::vec(step, 1..40)
}

proptest! {
    /// Each picture is placed on a character of its own and must never leave it.
    #[test]
    fn pictures_stay_with_their_text(steps in steps(), history in 0usize..12) {
        let mut term = terminal(8, 4, history);
        let mut count = 0u32;
        for step in steps {
            match step {
                Step::Text(text) => term.feed(text.as_bytes()),
                Step::Picture => {
                    // Does not start on a line that is about to wrap.
                    term.feed(b"\r\n");
                    count += 1;
                    let mark = char::from_u32(0x100 + count).unwrap();
                    term.feed(format!("{}{mark}", image(1, 1, &format!("C=1,z={count}"))).as_bytes());
                }
                Step::Resize(cols, rows) => term.resize(Size::new(cols, rows)),
            }
            let mut found = 0;
            term.scroll_view(isize::MIN);
            loop {
                for picture in term.pictures() {
                    let mark = char::from_u32(0x100 + picture.z as u32).unwrap();
                    let row = usize::try_from(picture.row).unwrap();
                    let cell = term.view_row(row).cells.get(picture.col as usize);
                    prop_assert_eq!(cell.map(|cell| cell.c), Some(mark));
                    found += usize::from(row == 0 || term.view_offset() == 0);
                }
                let offset = term.view_offset();
                term.scroll_view(1);
                if term.view_offset() == offset {
                    break;
                }
            }
            prop_assert_eq!(found, term.picture_count());
            term.scroll_view(isize::MIN);
        }
    }
}

// ----- Placeholders -----

/// A virtual placement of a 40x20 image, 4 columns and 2 rows: shown 40x20, 10 pixels below
/// the top.
fn virtual_image(id: u32) -> String {
    image(40, 20, &format!("i={id},U=1,c=4,r=2,q=2"))
}

const RESET: &str = "\x1b[m";

#[test]
fn placeholders_show_their_part_of_an_image() {
    let mut term = terminal(20, 6, 10);
    term.feed(virtual_image(42).as_bytes());
    assert_eq!(at(&term), (0, 0), "nothing is displayed yet");
    assert_eq!(term.pictures().count(), 0);
    let row =
        |mark: char| format!("\x1b[38;5;42m\u{10EEEE}{mark}\u{10EEEE}\u{10EEEE}\u{10EEEE}{RESET}");
    term.feed(format!("\x1b[2;3H{}\x1b[3;3H{}", row('\u{305}'), row('\u{30D}')).as_bytes());
    let pictures: Vec<_> = term.pictures().collect();
    assert_eq!(pictures.len(), 2, "one for each row");
    for (index, picture) in (0u32..).zip(&pictures) {
        assert_eq!((picture.row, picture.col), (1, 2));
        assert_eq!(picture.kept, index..index + 1);
        assert_eq!(picture.kept_cols, 0..4);
        assert_eq!((picture.offset, picture.size), ([0.0, 10.0], [40.0, 20.0]));
    }

    // They are text: they move, and are erased with it, and not by graphics commands.
    term.feed(b"\x1b_Ga=d\x1b\\\x1b_Ga=d,d=c\x1b\\\x1b[6;1H\n");
    assert_eq!(term.pictures().next().map(|picture| picture.row), Some(0));
    term.feed(b"\x1b[2;3H\x1b[1X");
    // The others took their values from the erased one, and count from zero now.
    let second = term
        .pictures()
        .last()
        .map(|picture| (picture.col, picture.kept_cols));
    assert_eq!(second, Some((3, 0..3)));
    assert!(!term.screen_text().contains('\u{10EEEE}'));
    term.feed(b"\x1b_Ga=d,d=i,i=42\x1b\\");
    assert_eq!(term.pictures().count(), 0);
}

#[test]
fn placeholders_name_an_image_and_a_placement() {
    let place = |color: &str| {
        let mut term = terminal(20, 6, 0);
        let id = 0x0201_0305;
        term.feed(virtual_image(id).as_bytes());
        term.feed(format!("\x1b_Ga=p,U=1,i={id},p=7,c=2,r=1,q=2\x1b\\").as_bytes());
        // 2 is the high byte of the id.
        term.feed(format!("\x1b[{color}m\u{10EEEE}\u{305}\u{305}\u{30E}").as_bytes());
        let first = term.pictures().next();
        first.map(|picture| (picture.cols, picture.rows))
    };
    assert_eq!(place("38;2;1;3;5"), Some((2, 1)), "any");
    assert_eq!(place("38;2;1;3;5;58;5;7"), Some((2, 1)));
    assert_eq!(place("38;2;1;3;5;58;2;0;0;7"), Some((2, 1)));
    assert_eq!(place("38;2;1;3;5;58:5:8"), None, "no such placement");
    assert_eq!(place("38;2;1;3;5;58;5;8;59"), Some((2, 1)));
    assert_eq!(place("38;2;1;3;6"), None, "no such image");
    assert_eq!(place("39"), None);
}

#[test]
fn placeholders_outside_of_the_image_are_blank() {
    let mut term = terminal(20, 6, 0);
    term.feed(virtual_image(1).as_bytes());
    // Row 2 and column 4 do not exist.
    term.feed("\x1b[38;5;1m\u{10EEEE}\u{30E}\r\n\u{10EEEE}\u{305}\u{33D}".as_bytes());
    assert_eq!(term.pictures().count(), 0);
    // More columns than the image has: only part of it is shown.
    term.feed("\r\n\u{10EEEE}\u{305}\u{310}\u{10EEEE}\u{10EEEE}".as_bytes());
    let kept: Vec<_> = term.pictures().map(|picture| picture.kept_cols).collect();
    assert_eq!((kept.len(), kept[0].clone()), (1, 3..4));
}

#[test]
fn placeholders_keep_their_part_when_rewrapped() {
    let mut term = terminal(8, 6, 10);
    term.feed(virtual_image(1).as_bytes());
    let text = format!("ab\x1b[38;5;1m{}{RESET}", "\u{10EEEE}".repeat(4));
    term.feed(text.as_bytes());
    term.resize(Size::new(4, 6));
    let parts: Vec<_> = term
        .pictures()
        .map(|p| (p.row, p.col, p.kept_cols.clone()))
        .collect();
    assert_eq!(parts, [(0, 2, 0..2), (1, -2, 2..4)]);
}

#[test]
fn wide_images_survive_rewrapping() {
    let mut term = terminal(400, 6, 10);
    term.feed(image(40, 20, "i=1,U=1,c=400,r=2,q=2").as_bytes());
    term.feed(format!("\x1b[38;5;1m{}{RESET}", "\u{10EEEE}".repeat(400)).as_bytes());
    for cols in [350, 150] {
        term.resize(Size::new(cols, 6));
        let parts: Vec<_> = term.pictures().map(|p| p.kept_cols.clone()).collect();
        let cols = cols as u32;
        let expected: Vec<_> = (0..400u32)
            .step_by(cols as usize)
            .map(|start| start..(start + cols).min(400))
            .collect();
        assert_eq!(parts, expected);
    }
}

#[test]
fn virtual_images_are_used_and_deleted_by_name_only() {
    for (keys, left) in [
        ("d=A", 1),
        ("d=Z,z=0", 1),
        ("d=I,i=1", 0),
        ("d=R,x=1,y=3", 0),
        ("d=I,i=1,p=7", 1),
        ("d=I,i=1,p=5", 0),
    ] {
        let mut term = terminal(8, 6, 10);
        let image = image(40, 20, "i=1,p=5,U=1,c=4,r=2,q=2");
        term.feed(format!("{image}\x1b_Ga=d,{keys}\x1b\\").as_bytes());
        assert_eq!(term.images().len(), left, "{keys}");
    }
    let mut term = terminal(8, 6, 10);
    term.feed(image(5, 5, "U=1").as_bytes());
    assert_eq!(term.images().len(), 0, "nothing can refer to it");
}

#[test]
fn only_visible_images_are_animated() {
    use std::time::{Duration, Instant};

    let mut term = terminal(20, 4, 10);
    let frame = encode(&[0, 0, 0, 255]);
    term.feed(format!("\x1b_Ga=T,i=1,s=1,v=1,q=2;{frame}\x1b\\").as_bytes());
    term.feed(format!("\x1b_Ga=f,i=1,s=1,v=1,z=10,q=2;{frame}\x1b\\").as_bytes());
    let now = Instant::now();
    assert_eq!(term.animate(now), None, "not started");
    term.feed(b"\x1b_Ga=a,i=1,r=1,z=10,s=3\x1b\\");
    term.take_dirty();
    let second = now + Duration::from_millis(10);
    assert_eq!(term.animate(now), Some(second));
    assert!(!term.take_dirty(), "still the same frame");
    assert_eq!(
        term.animate(second),
        Some(second + Duration::from_millis(10))
    );
    assert!(term.take_dirty());

    term.feed(b"\n\n\n\n\n\n");
    term.take_dirty();
    assert_eq!(term.animate(second + Duration::from_millis(10)), None);
    assert!(!term.take_dirty(), "it is out of view");
}

#[test]
fn marks_after_a_resize_still_count() {
    let mut term = terminal(20, 6, 10);
    term.feed(image(40, 40, "i=1,U=1,c=4,r=2,q=2").as_bytes());
    term.feed("\x1b[38;5;1m\u{10EEEE}".as_bytes());
    term.resize(Size::new(19, 6));
    // Row 1, column 2.
    term.feed("\u{30D}\u{30E}".as_bytes());
    let parts: Vec<_> = term
        .pictures()
        .map(|p| (p.kept.clone(), p.kept_cols.clone()))
        .collect();
    assert_eq!(parts, [(1..2, 2..3)]);
}
