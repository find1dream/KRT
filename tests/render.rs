//! Off-screen drawing with a real (software) Vulkan driver.

use std::time::{Duration, Instant};

use std::sync::mpsc;

use krt::base64;
use krt::config::{Effects, FontConfig, ScreenConfig, ScreenMode};
use krt::font::Fonts;
use krt::geometry::Layout;
use krt::labels::Label;
use krt::render::{Glyphs, Gpu, Image, Moment, Offscreen, Overlay, Renderer, Scene};
use krt::term::{Place, Point, Seek, SelectionKind, Size, Span, Terminal};
use krt::theme::{Theme, xterm_color};

const FOCUSED: Overlay<'static> = Overlay {
    focused: true,
    preedit: "",
    bar: "",
    link: None,
    cursor: None,
    labels: &[],
    sign: "",
};

struct Setup {
    gpu: Gpu,
    renderer: Renderer,
    glyphs: Glyphs,
    theme: Theme,
    layout: Layout,
    fonts_ready: mpsc::Receiver<()>,
}

impl Setup {
    fn new(cols: usize, rows: usize) -> Self {
        let (sender, fonts_ready) = mpsc::channel();
        let notify = move || {
            let _ = sender.send(());
        };
        let fonts = Fonts::new(&FontConfig::default(), 20.0, notify).expect("bundled font");
        let cell = fonts.metrics().cell;
        let surface = Layout::surface_for(Size::new(cols, rows), cell, 8);
        let gpu = shared_gpu();
        Self {
            renderer: Renderer::new(gpu.clone(), Offscreen::FORMAT, surface, Effects::NONE),
            gpu,
            glyphs: Glyphs::new(fonts),
            theme: Theme::new(&ScreenConfig::default()),
            layout: Layout::new(surface, cell, 8),
            fonts_ready,
        }
    }

    fn terminal(&self, text: &str) -> Terminal {
        let mut terminal = Terminal::new(self.layout.size, 100, self.theme.reported_colors());
        terminal.feed(text.as_bytes());
        terminal
    }

    fn draw(&mut self, terminal: &Terminal, overlay: Overlay<'_>) -> Image {
        let scene = Scene::build(
            terminal,
            overlay,
            &self.theme,
            &self.layout,
            &mut self.glyphs,
        );
        let target = Offscreen::new(&self.gpu, self.layout.surface);
        self.renderer
            .draw(&scene, &mut self.glyphs, &Moment::default(), &target.view);
        target.read(&self.gpu).expect("readback")
    }

    /// Sum of the red channel over the cells `col..col + width` of `row`.
    fn light(&self, image: &Image, row: u32, col: u32, width: u32) -> u64 {
        let (w, h) = self.layout.cell;
        let (x, y) = (
            self.layout.origin.0 + col * w,
            self.layout.origin.1 + row * h,
        );
        (y..y + h)
            .flat_map(|y| (x..x + w * width).map(move |x| (x, y)))
            .map(|(x, y)| u64::from(image.pixel(x, y)[0]))
            .sum()
    }
}

#[test]
fn text_lights_only_its_own_cells() {
    let mut setup = Setup::new(10, 3);
    let image = setup.draw(&setup.terminal("\x1b[?25l\r\n  A"), FOCUSED);
    assert!(setup.light(&image, 1, 2, 1) > 0);
    let total: u64 = (0..3).map(|row| setup.light(&image, row, 0, 10)).sum();
    assert_eq!(total, setup.light(&image, 1, 2, 1));
}

#[test]
fn backgrounds_fill_the_cell_exactly() {
    let mut setup = Setup::new(10, 3);
    let image = setup.draw(&setup.terminal("\x1b[?25l\x1b[2;3H\x1b[7m  "), FOCUSED);
    let (w, h) = setup.layout.cell;
    let (x, y) = (setup.layout.origin.0 + 2 * w, setup.layout.origin.1 + h);
    let inside = image.pixel(x, y);
    assert!(inside[0] > 150 && inside[2] == 0, "amber, got {inside:?}");
    assert_eq!(image.pixel(x + 2 * w - 1, y + h - 1), inside);
    for outside in [(x - 1, y), (x, y - 1), (x + 2 * w, y), (x, y + h)] {
        assert_eq!(image.pixel(outside.0, outside.1), [0, 0, 0, 255]);
    }
}

#[test]
fn cursor_shapes_and_focus() {
    let mut setup = Setup::new(4, 1);
    let mut light = |text: &str, focused| {
        let overlay = Overlay {
            focused,
            preedit: "",
            bar: "",
            link: None,
            cursor: None,
            labels: &[],
            sign: "",
        };
        let image = setup.draw(&setup.terminal(text), overlay);
        setup.light(&image, 0, 0, 1)
    };
    let block = light("", true);
    let hollow = light("", false);
    let bar = light("\x1b[6 q", true);
    assert!(block > hollow && hollow > bar && bar > 0);
    assert_eq!(light("\x1b[?25l", true), 0);
}

#[test]
fn the_cursor_for_selecting_replaces_the_other_one() {
    let mut setup = Setup::new(4, 2);
    let overlay = Overlay {
        cursor: Some(Place { line: 1, col: 2 }),
        ..FOCUSED
    };
    for text in ["", "\x1b[?25l", "\x1b[6 q"] {
        let image = setup.draw(&setup.terminal(text), overlay);
        assert_eq!(setup.light(&image, 0, 0, 4), 0);
        assert_eq!(setup.light(&image, 1, 0, 2), 0);
        assert!(setup.light(&image, 1, 2, 1) > 0);
    }
}

#[test]
fn selected_text_is_lit_a_little() {
    let mut setup = Setup::new(6, 2);
    let hidden = "\x1b[?25l";
    for text in ["", "ab", "\x1b[7mab", "\x1b[30mab"] {
        let text = format!("{hidden}{text}");
        let mut terminal = setup.terminal(&text);
        let at = |col| Place { line: 0, col };
        let plain = setup.draw(&terminal, FOCUSED);
        terminal.select_between(SelectionKind::Line, at(0), at(5));
        let selected = setup.draw(&terminal, FOCUSED);
        let reverse = setup.draw(&setup.terminal(&format!("{hidden}\x1b[7m      ")), FOCUSED);
        // The end of the line has no text.
        let (before, now) = (
            setup.light(&plain, 0, 3, 3),
            setup.light(&selected, 0, 3, 3),
        );
        assert!(now > before, "{text:?}");
        assert!(4 * now < setup.light(&reverse, 0, 3, 3), "{text:?}");
        if text.ends_with("ab") {
            let (with_text, without) = (
                setup.light(&selected, 0, 0, 2),
                setup.light(&selected, 0, 3, 2),
            );
            assert!(with_text > without, "{text:?}: {with_text} {without}");
        }
    }
}

#[test]
fn a_sign_makes_room() {
    let mut setup = Setup::new(20, 4);
    let terminal = setup.terminal("\x1b[?25l");
    let plain = setup.draw(&terminal, FOCUSED);
    let mut rows = |overlay: Overlay<'_>| -> Vec<u32> {
        let image = setup.draw(
            &terminal,
            Overlay {
                sign: "VIM",
                ..overlay
            },
        );
        let light = |row| setup.light(&image, row, 15, 5) > setup.light(&plain, row, 15, 5);
        (0..4).filter(|row| light(*row)).collect()
    };
    let at = |line, col| Place { line, col };
    assert_eq!(rows(FOCUSED), [0]);
    let cursor = |col| Overlay {
        cursor: Some(at(0, col)),
        ..FOCUSED
    };
    assert_eq!(rows(cursor(3)), [0]);
    assert_eq!(rows(cursor(16)), [0, 1], "the cursor and below it the sign");
    let label = Label {
        at: at(0, 17),
        end: at(0, 19),
        text: "s",
        typed: 0,
    };
    let labels = Overlay {
        labels: &[label],
        ..FOCUSED
    };
    assert_eq!(rows(labels), [0, 1], "the label and below it the sign");
}

#[test]
fn a_sign_does_not_hide_a_wide_cursor() {
    let mut setup = Setup::new(20, 4);
    let terminal = setup.terminal(&format!("\x1b[?25l{}漢", " ".repeat(15)));
    let overlay = Overlay {
        cursor: Some(Place { line: 0, col: 15 }),
        ..FOCUSED
    };
    let plain = setup.draw(&terminal, overlay);
    let signed = setup.draw(
        &terminal,
        Overlay {
            sign: "VIM",
            ..overlay
        },
    );
    assert_eq!(
        setup.light(&signed, 0, 15, 2),
        setup.light(&plain, 0, 15, 2)
    );
}

#[test]
fn a_sign_wider_than_the_window_is_left_out() {
    let mut setup = Setup::new(4, 2);
    let terminal = setup.terminal("ab");
    let plain = setup.draw(&terminal, FOCUSED);
    let signed = setup.draw(
        &terminal,
        Overlay {
            sign: "VISUAL",
            ..FOCUSED
        },
    );
    assert_eq!(plain.rgba, signed.rgba);
}

#[test]
fn labels_show_what_they_name() {
    let mut setup = Setup::new(8, 2);
    let terminal = setup.terminal("\x1b[?25lab cdefg");
    let plain = setup.draw(&terminal, FOCUSED);
    let mut label = |from, to, typed| {
        let label = Label {
            at: Place { line: 0, col: from },
            end: Place { line: 0, col: to },
            text: "sa",
            typed,
        };
        let overlay = Overlay {
            labels: &[label],
            ..FOCUSED
        };
        setup.draw(&terminal, overlay)
    };
    let (start, edge, typed) = (label(3, 6, 0), label(7, 8, 0), label(3, 6, 1));
    // One letter fits before it, so the other one covers its beginning.
    assert!(setup.light(&start, 0, 2, 1) > setup.light(&plain, 0, 2, 1));
    assert_ne!(setup.light(&start, 0, 3, 1), setup.light(&plain, 0, 3, 1));
    assert_eq!(setup.light(&start, 0, 4, 2), setup.light(&plain, 0, 4, 2));
    // The rest is darker, but can still be read.
    let (faint, before) = (setup.light(&start, 0, 0, 2), setup.light(&plain, 0, 0, 2));
    assert!(faint < before && faint > 0, "{faint} {before}");
    assert!(setup.light(&start, 0, 6, 2) < setup.light(&plain, 0, 6, 2));
    // It stays within the screen.
    assert!(setup.light(&edge, 0, 6, 2) > setup.light(&plain, 0, 6, 2));
    assert_ne!(setup.light(&typed, 0, 2, 1), setup.light(&start, 0, 2, 1));
    assert_eq!(setup.light(&typed, 0, 3, 1), setup.light(&start, 0, 3, 1));
}

#[test]
fn chinese_appears_once_the_font_is_loaded() {
    let mut setup = Setup::new(10, 1);
    let terminal = setup.terminal("\x1b[?25l中");
    let before = setup.draw(&terminal, FOCUSED);
    assert_eq!(setup.light(&before, 0, 0, 10), 0);
    setup
        .fonts_ready
        .recv_timeout(Duration::from_secs(60))
        .expect("fonts");
    assert!(setup.glyphs.receive());
    let after = setup.draw(&terminal, FOCUSED);
    let total = setup.light(&after, 0, 0, 10);
    assert!(total > 0);
    assert!(setup.light(&after, 0, 0, 2) * 100 >= total * 99);
}

#[test]
fn decomposed_characters_look_composed() {
    let mut setup = Setup::new(4, 1);
    let composed = setup.draw(&setup.terminal("\x1b[?25l\u{e9}"), FOCUSED);
    let decomposed = setup.draw(&setup.terminal("\x1b[?25le\u{301}"), FOCUSED);
    assert!(setup.light(&composed, 0, 0, 1) > 0);
    assert_eq!(composed, decomposed);
}

#[test]
fn preedit_covers_the_cells_at_the_cursor() {
    let mut setup = Setup::new(6, 1);
    let terminal = setup.terminal("abcdef\x1b[1;2H");
    let overlay = Overlay {
        focused: true,
        preedit: "ni",
        bar: "",
        link: None,
        cursor: None,
        labels: &[],
        sign: "",
    };
    let with = setup.draw(&terminal, overlay);
    let without = setup.draw(&setup.terminal("abcdef\x1b[?25l"), FOCUSED);
    for col in [0, 3, 4, 5] {
        assert_eq!(
            setup.light(&with, 0, col, 1),
            setup.light(&without, 0, col, 1)
        );
    }
    assert_ne!(setup.light(&with, 0, 1, 2), setup.light(&without, 0, 1, 2));
}

#[test]
fn preedit_is_visible_when_the_program_hides_the_cursor() {
    let mut setup = Setup::new(6, 1);
    let terminal = setup.terminal("\x1b[?25l");
    let overlay = Overlay {
        focused: true,
        preedit: "ni",
        bar: "",
        link: None,
        cursor: None,
        labels: &[],
        sign: "",
    };
    let image = setup.draw(&terminal, overlay);
    assert!(setup.light(&image, 0, 0, 2) > 0);
}

#[test]
fn hidden_text_is_not_drawn() {
    let mut setup = Setup::new(6, 1);
    let image = setup.draw(&setup.terminal("\x1b[?25l\x1b[8msecret"), FOCUSED);
    assert_eq!(setup.light(&image, 0, 0, 6), 0);
}

/// Colour mode, and a terminal that knows the size of its cells.
fn with_images(setup: &mut Setup, mode: ScreenMode, text: &str) -> Image {
    setup.theme = Theme::new(&ScreenConfig {
        mode,
        ..ScreenConfig::default()
    });
    let mut terminal = setup.terminal("\x1b[?25l");
    terminal.set_cell_size(setup.layout.cell);
    terminal.feed(text.as_bytes());
    setup.draw(&terminal, FOCUSED)
}

/// An escape code that displays these pixels.
fn picture(width: usize, pixels: &[[u8; 4]], keys: &str) -> String {
    let height = pixels.len() / width;
    let data = base64::encode(pixels.as_flattened());
    format!("\x1b_Ga=T,f=32,s={width},v={height},{keys};{data}\x1b\\")
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255; 4];
const NOTHING: [u8; 4] = [0, 255, 0, 0];

/// Pixel `x`, `y` from the corner of a cell.
fn in_cell(setup: &Setup, image: &Image, (row, col): (usize, usize), x: u32, y: u32) -> [u8; 4] {
    let (left, top) = setup.layout.cell_origin(Point { row, col });
    image.pixel(left + x, top + y)
}

fn close(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

#[test]
fn images_keep_every_pixel_at_their_own_size() {
    let mut setup = Setup::new(10, 4);
    let pixels = [RED, BLUE, WHITE, [10, 20, 30, 255], BLUE, RED];
    let text = format!("\x1b[2;3H{}", picture(3, &pixels, "X=2,Y=1"));
    let image = with_images(&mut setup, ScreenMode::Color, &text);
    for (index, pixel) in (0u32..).zip(pixels) {
        let found = in_cell(&setup, &image, (1, 2), 2 + index % 3, 1 + index / 3);
        assert_eq!(found, pixel, "{index}");
    }
    let lit = image
        .rgba
        .chunks(4)
        .filter(|pixel| pixel[..3] != [0; 3])
        .count();
    assert_eq!(lit, 6);
}

#[test]
fn a_mono_screen_shows_images_in_its_own_light() {
    let mut setup = Setup::new(10, 4);
    let grey = [128, 128, 128, 255];
    let text = picture(4, &[WHITE, grey, BLUE, RED], "q=0");
    let image = with_images(&mut setup, ScreenMode::Mono, &text);
    let [white, grey, blue, red] = [0, 1, 2, 3].map(|x| in_cell(&setup, &image, (0, 0), x, 0));
    assert!(close(white, [255, 176, 0, 255]), "{white:?}");
    for (brighter, darker) in [(white, grey), (grey, blue), (white, red), (red, blue)] {
        assert!(
            brighter[0] > darker[0] + 10 && brighter[1] > darker[1],
            "{brighter:?} {darker:?}"
        );
    }
    assert!([grey, blue, red].iter().all(|pixel| pixel[2] == 0));
}

#[test]
fn pictures_are_stacked() {
    let mut setup = Setup::new(10, 4);
    let (w, h) = setup.layout.cell;
    let centre = |setup: &Setup, image: &Image, col| in_cell(setup, image, (0, col), w / 2, h / 2);
    // A block character, a cell with a background, and an empty one.
    let text = "\x1b[32m█\x1b[0;42m \x1b[m \r";
    let [r, g, b] = xterm_color(2);
    let green = [r, g, b, 255];
    for (z, expected) in [
        (0, [RED, RED, RED]),
        (-1, [green, RED, RED]),
        (-1_073_741_824, [green, RED, RED]),
        (-1_073_741_825, [green, green, RED]),
    ] {
        let text = format!("{text}{}", picture(1, &[RED], &format!("c=3,r=1,z={z}")));
        let image = with_images(&mut setup, ScreenMode::Color, &text);
        for (col, expected) in expected.into_iter().enumerate() {
            let found = centre(&setup, &image, col);
            assert!(close(found, expected), "z={z} column {col}: {found:?}");
        }
    }
    // The order follows z, then the id, not the time.
    for (first, second, top) in [
        ("i=1", "i=2", BLUE),
        ("i=2", "i=1", RED),
        ("z=1", "z=0", RED),
    ] {
        let text = [
            picture(1, &[RED], &format!("c=1,r=1,C=1,{first}")),
            picture(1, &[BLUE], &format!("c=1,r=1,C=1,{second}")),
        ]
        .concat();
        let image = with_images(&mut setup, ScreenMode::Color, &text);
        assert_eq!(centre(&setup, &image, 0), top, "{first} {second}");
    }
}

#[test]
fn transparent_pixels_show_what_is_below() {
    let mut setup = Setup::new(10, 4);
    let text = [
        "\x1b[44m          \x1b[m\r".to_owned(),
        picture(2, &[NOTHING, [255, 0, 0, 128]], "C=1"),
        picture(2, &[NOTHING, WHITE], "C=1,c=8,r=4,X=0"),
    ]
    .concat();
    let image = with_images(&mut setup, ScreenMode::Color, &text);
    let blue = in_cell(&setup, &image, (0, 9), 5, 5);
    assert_eq!(in_cell(&setup, &image, (0, 0), 0, 0), blue);
    let mixed = in_cell(&setup, &image, (0, 0), 1, 0);
    // Half of the light of each.
    let half = |a: u8, b: u8| {
        let light = |value: u8| (f32::from(value) / 255.0).powf(2.2);
        (((light(a) + light(b)) / 2.0).powf(1.0 / 2.2) * 255.0) as u8
    };
    let expected = [half(255, blue[0]), half(0, blue[1]), half(0, blue[2]), 255];
    let near = mixed.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 4);
    assert!(near, "{mixed:?} {expected:?}");
    // The green of the invisible pixels appears nowhere between them and white.
    for x in 0..setup.layout.cell.0 * 8 {
        let [r, g, b, _] = in_cell(&setup, &image, (2, 0), x, 0);
        assert!(r == g && g == b, "{x}: {r} {g} {b}");
    }
}

#[test]
fn scaling_fills_the_cells_and_takes_all_pixels_into_account() {
    let mut setup = Setup::new(10, 4);
    let (w, h) = setup.layout.cell;
    let text = picture(1, &[RED], "c=4,r=2");
    let image = with_images(&mut setup, ScreenMode::Color, &text);
    let lit = image
        .rgba
        .chunks(4)
        .filter(|pixel| pixel[..3] == RED[..3])
        .count();
    assert_eq!(lit as u32, 4 * w * 2 * h);

    // Fine stripes become an even grey, with half of the light of white.
    let stripes: Vec<[u8; 4]> = (0..160 * 160)
        .map(|index| {
            if index % 2 == 0 {
                WHITE
            } else {
                [0, 0, 0, 255]
            }
        })
        .collect();
    let image = with_images(
        &mut setup,
        ScreenMode::Color,
        &picture(160, &stripes, "c=2,r=1"),
    );
    for x in 0..2 * w {
        let found = in_cell(&setup, &image, (0, 0), x, h / 2);
        assert!(found[0].abs_diff(188) <= 12, "{x}: {found:?}");
    }
}

#[test]
fn a_part_of_an_image_is_sampled_as_asked() {
    let mut setup = Setup::new(10, 4);
    let pixels = [RED, WHITE, BLUE, RED];
    let mut row = |keys: &str| {
        let text = picture(4, &pixels, &format!("x=1,w=2,c=8,r=1,{keys}"));
        let image = with_images(&mut setup, ScreenMode::Color, &text);
        let width = setup.layout.cell.0 * 8;
        (0..width)
            .map(|x| in_cell(&setup, &image, (0, 0), x, 3))
            .collect::<Vec<_>>()
    };
    let nearest = row("k=2");
    let half = nearest.len() / 2;
    assert!(nearest[..half].iter().all(|pixel| *pixel == WHITE));
    assert!(nearest[half..].iter().all(|pixel| *pixel == BLUE));
    let separate = row("k=1");
    assert_eq!((separate[0], separate[2 * half - 1]), (WHITE, BLUE));
    assert!(separate[half][0] > 20 && separate[half][0] < 235, "blended");
    let smooth = row("k=0");
    assert!(smooth[0][1] < 250, "blended with the red pixel beside it");
}

#[test]
fn images_stay_within_their_cells() {
    let mut setup = Setup::new(10, 4);
    let (w, h) = setup.layout.cell;
    let rows = |setup: &Setup, image: &Image| -> Vec<bool> {
        let lit = |row| in_cell(setup, image, (row, 0), 1, h / 2)[0] > 0;
        (0..4).map(lit).collect()
    };
    // Scrolled half out at the top.
    let tall = picture(1, &[RED], "c=1,r=3,C=1");
    let image = with_images(&mut setup, ScreenMode::Color, &format!("{tall}\x1b[4;1H\n"));
    assert_eq!(rows(&setup, &image), [true, true, false, false]);
    // Cut off at a margin: the lower part is left.
    let text = format!(
        "\x1b[2;1H{}\x1b[2;4r\x1b[S",
        picture(1, &[RED, BLUE], "c=1,r=2,C=1")
    );
    let image = with_images(&mut setup, ScreenMode::Color, &text);
    assert_eq!(in_cell(&setup, &image, (1, 0), 1, h / 2), BLUE);
    assert_eq!(in_cell(&setup, &image, (2, 0), 1, h / 2)[..3], [0; 3]);
    // Past the right edge and the bottom: not in the padding around the text.
    let text = format!("\x1b[4;10H{}", picture(1, &[RED], "c=5,r=5,C=1"));
    let image = with_images(&mut setup, ScreenMode::Color, &text);
    let lit = image.rgba.chunks(4).filter(|pixel| pixel[0] > 0).count();
    assert_eq!(lit as u32, w * h);
}

#[test]
fn images_disappear_and_change_between_frames() {
    let mut setup = Setup::new(10, 4);
    let mut terminal = setup.terminal("\x1b[?25l");
    terminal.set_cell_size(setup.layout.cell);
    let mut light = |setup: &mut Setup, text: &str| {
        terminal.feed(text.as_bytes());
        let image = setup.draw(&terminal, FOCUSED);
        in_cell(setup, &image, (0, 0), 1, 1)[0]
    };
    assert_eq!(
        light(&mut setup, &picture(1, &[WHITE], "i=1,c=1,r=1,C=1")),
        255
    );
    let dark = picture(1, &[[0, 0, 0, 255]], "i=1,c=1,r=1,C=1");
    assert_eq!(light(&mut setup, &dark), 0);
    assert_eq!(
        light(&mut setup, &picture(1, &[WHITE], "i=1,c=1,r=1,C=1")),
        255
    );
    assert_eq!(light(&mut setup, "\x1b[2J"), 0);
}

/// One connection for all tests: the Vulkan loader crashes now and then when several threads
/// create and destroy instances at the same time.
fn shared_gpu() -> Gpu {
    static GPU: std::sync::OnceLock<Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(|| Gpu::headless().expect("a Vulkan driver"))
        .clone()
}

#[test]
fn flat_images_stay_visible() {
    let mut setup = Setup::new(20, 6);
    let line = picture(300, &[RED; 300], "c=5");
    let image = with_images(&mut setup, ScreenMode::Color, &line);
    let lit = (0..image.height).any(|y| image.pixel(setup.layout.origin.0 + 5, y) == RED);
    assert!(lit);
}

/// A red image on the first cells, with the cursor on it.
fn under_cursor(setup: &mut Setup, z: i32, preedit: &str) -> Image {
    setup.theme = Theme::new(&ScreenConfig {
        mode: ScreenMode::Color,
        ..ScreenConfig::default()
    });
    let mut terminal = setup.terminal("");
    terminal.set_cell_size(setup.layout.cell);
    terminal.feed(picture(1, &[RED], &format!("c=6,r=2,C=1,z={z}")).as_bytes());
    let overlay = Overlay {
        focused: true,
        preedit,
        bar: "",
        link: None,
        cursor: None,
        labels: &[],
        sign: "",
    };
    setup.draw(&terminal, overlay)
}

#[test]
fn the_cursor_is_above_images_below_the_text() {
    let mut setup = Setup::new(20, 6);
    let image = under_cursor(&mut setup, -1, "");
    assert_ne!(in_cell(&setup, &image, (0, 0), 3, 3), RED);
    assert_eq!(in_cell(&setup, &image, (0, 1), 3, 3), RED);
    let image = under_cursor(&mut setup, 0, "");
    assert_eq!(in_cell(&setup, &image, (0, 0), 3, 3), RED);

    // Where the colours are swapped already, it has those of ordinary text.
    setup.theme = Theme::new(&ScreenConfig {
        mode: ScreenMode::Color,
        ..ScreenConfig::default()
    });
    let mut terminal = setup.terminal("\x1b[7m      \x1b[H");
    terminal.set_cell_size(setup.layout.cell);
    terminal.feed(picture(1, &[RED], "c=6,r=2,C=1,z=-1").as_bytes());
    let image = setup.draw(&terminal, FOCUSED);
    assert_ne!(in_cell(&setup, &image, (0, 0), 3, 3), RED);
}

#[test]
fn composed_text_is_above_all_images() {
    let mut setup = Setup::new(20, 6);
    for z in [-1, 0, 5] {
        let image = under_cursor(&mut setup, z, "ni");
        for col in 0..2 {
            assert_ne!(in_cell(&setup, &image, (0, col), 0, 0), RED, "{z} {col}");
        }
        assert_eq!(in_cell(&setup, &image, (0, 3), 0, 0), RED);
    }
}

#[test]
fn a_bar_covers_the_last_row_or_the_first_one() {
    let mut setup = Setup::new(20, 6);
    let mut terminal = setup.terminal("\x1b[?25lup\x1b[6;1Hdown");
    let overlay = Overlay {
        bar: "Search: 中x",
        ..FOCUSED
    };
    // The end of a row, where the bar has no text.
    let covered = |setup: &mut Setup, terminal: &Terminal| {
        let image = setup.draw(terminal, overlay);
        [0, 5].map(|row| in_cell(setup, &image, (row, 19), 2, 2)[0] > 100)
    };
    assert_eq!(covered(&mut setup, &terminal), [false, true]);
    let mut search = terminal.start_search("down", Seek::Here);
    let later = Instant::now() + Duration::from_secs(60);
    assert_eq!(terminal.search(&mut search, later), Some(true));
    assert_eq!(covered(&mut setup, &terminal), [true, false]);
    // The end of long text is what counts.
    let long = "x".repeat(50) + "中";
    let bar = |text| Overlay {
        bar: text,
        ..FOCUSED
    };
    terminal.clear_selection();
    let short = setup.draw(&terminal, bar(&long[32..]));
    assert!(setup.draw(&terminal, bar(&long)) == short);
}

#[test]
fn a_link_is_underlined() {
    let mut setup = Setup::new(20, 6);
    let terminal = setup.terminal("\x1b[?25lab cd");
    let link = Overlay {
        link: Some(Span {
            start: (0, 1),
            end: (0, 2),
        }),
        ..FOCUSED
    };
    let plain = setup.draw(&terminal, FOCUSED);
    let image = setup.draw(&terminal, link);
    for (col, different) in [(0, false), (1, true), (3, false)] {
        let light = |image| setup.light(image, 0, col, 1);
        assert_eq!(light(&image) > light(&plain), different, "{col}");
    }
}

#[test]
fn a_mark_around_a_letter_is_drawn() {
    let mut setup = Setup::new(8, 2);
    let start = Instant::now();
    loop {
        let plain = setup.draw(&setup.terminal("\x1b[?25lA"), FOCUSED);
        let marked = setup.draw(&setup.terminal("\x1b[?25lA\u{20e3}"), FOCUSED);
        if plain.rgba != marked.rgba {
            break;
        }
        // System fonts need a moment.
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the mark is missing"
        );
        std::thread::sleep(Duration::from_millis(20));
        setup.glyphs.receive();
    }
}

#[test]
fn a_flag_is_one_picture() {
    let mut setup = Setup::new(8, 2);
    // No country has the second code, so its letters are shown next to each other.
    let mut drawn = |text: &str| {
        let text = format!("\x1b[?25l{text}");
        let start = Instant::now();
        let mut last = setup.draw(&setup.terminal(&text), FOCUSED);
        let mut same = 0;
        // System fonts need a moment.
        while same < 20 || setup.light(&last, 0, 0, 2) == 0 {
            assert!(start.elapsed() < Duration::from_secs(60), "no emoji");
            std::thread::sleep(Duration::from_millis(20));
            setup.glyphs.receive();
            let next = setup.draw(&setup.terminal(&text), FOCUSED);
            same = if next.rgba == last.rgba { same + 1 } else { 0 };
            last = next;
        }
        (
            setup.light(&last, 0, 0, 1),
            setup.light(&last, 0, 1, 1),
            setup.light(&last, 0, 2, 2),
        )
    };
    // Green, white and red.
    let (left, right, after) = drawn("🇮🇹");
    assert!(
        left > 0 && right > 0 && after == 0,
        "{left} {right} {after}"
    );
    let (left, right, after) = drawn("🇽🇽");
    assert!(
        left > 0 && right > 0 && after == 0,
        "{left} {right} {after}"
    );
}

#[test]
fn emoji_have_their_colours_unless_the_screen_has_only_one() {
    let mut setup = Setup::new(20, 6);
    let mut hues = |mode| {
        let mut image = with_images(&mut setup, mode, "\u{1f34e}");
        // System fonts need a moment.
        let start = Instant::now();
        while image.rgba.iter().all(|value| matches!(value, 0 | 255)) {
            assert!(start.elapsed() < Duration::from_secs(60), "no emoji");
            std::thread::sleep(Duration::from_millis(20));
            setup.glyphs.receive();
            image = with_images(&mut setup, mode, "\u{1f34e}");
        }
        let (mut red, mut amber) = (0, 0);
        for y in 0..setup.layout.cell.1 {
            for x in 0..2 * setup.layout.cell.0 {
                let [r, g, b, _] = in_cell(&setup, &image, (0, 0), x, y);
                red += usize::from(r > 120 && g < r / 2 && b > 10);
                amber += usize::from(r > 120 && g > r / 2 && b < 10);
            }
        }
        (red, amber)
    };
    // An apple.
    let (red, _) = hues(ScreenMode::Color);
    assert!(red > 30, "{red}");
    let (red, amber) = hues(ScreenMode::Mono);
    assert!(red == 0 && amber > 30, "{red} {amber}");
}
