//! Each CRT effect does what it says, drawn off-screen.

use std::time::Duration;

use krt::config::{Effects, FontConfig, Level, ScreenConfig, ScreenMode};
use krt::font::Fonts;
use krt::frame::Afterglow;
use krt::geometry::{Curvature, Layout};
use krt::render::{Glyphs, Gpu, Image, Moment, Offscreen, Overlay, Renderer, Scene};
use krt::term::{Size, Terminal};
use krt::theme::Theme;
use krt::tube::Beam;

fn level(value: f32) -> Level {
    Level::try_from(value).expect("valid level")
}

struct Screen {
    gpu: Gpu,
    renderer: Renderer,
    glyphs: Glyphs,
    theme: Theme,
    layout: Layout,
    target: Offscreen,
}

impl Screen {
    fn new(effects: Effects) -> Self {
        let fonts = Fonts::new(&FontConfig::default(), 20.0, || {}).expect("bundled font");
        let cell = fonts.metrics().cell;
        let surface = Layout::surface_for(Size::new(20, 8), cell, cell.0);
        let gpu = shared_gpu();
        Self {
            renderer: Renderer::new(gpu.clone(), Offscreen::FORMAT, surface, effects),
            glyphs: Glyphs::new(fonts),
            theme: Theme::new(&ScreenConfig::default()),
            layout: Layout::new(surface, cell, cell.0),
            target: Offscreen::new(&gpu, surface),
            gpu,
        }
    }

    fn draw(&mut self, text: &str, moment: &Moment) -> Image {
        let mut terminal = Terminal::new(self.layout.size, 0, self.theme.reported_colors());
        terminal.feed(b"\x1b[?25l");
        terminal.feed(text.as_bytes());
        self.draw_terminal(&terminal, Overlay::default(), moment)
    }

    fn draw_terminal(
        &mut self,
        terminal: &Terminal,
        overlay: Overlay<'_>,
        moment: &Moment,
    ) -> Image {
        let scene = Scene::build(
            terminal,
            overlay,
            &self.theme,
            &self.layout,
            &mut self.glyphs,
        );
        self.renderer
            .draw(&scene, &mut self.glyphs, moment, &self.target.view);
        self.target.read(&self.gpu).expect("readback")
    }
}

fn draw(effects: Effects, text: &str) -> Image {
    Screen::new(effects).draw(text, &Moment::default())
}

/// A screen filled with light.
const FULL: &str = "\x1b[48;5;15m\x1b[2J";

fn total(image: &Image) -> u64 {
    image.rgba.iter().map(|value| u64::from(*value)).sum()
}

#[test]
fn the_mask_separates_the_colours() {
    let masked = Effects {
        mask: level(1.0),
        ..Effects::NONE
    };
    let mut screen = Screen::new(masked);
    screen.theme = Theme::new(&ScreenConfig {
        mode: ScreenMode::Color,
        ..ScreenConfig::default()
    });
    let image = screen.draw("\x1b[48;2;120;120;120m\x1b[2J", &Moment::default());
    let (x, y) = (image.width / 2, image.height / 2);
    let mut seen = [0; 3];
    for x in x..x + 30 {
        let pixel = image.pixel(x, y);
        assert_eq!(pixel, image.pixel(x, y + 1), "stripes are vertical");
        let bright: Vec<usize> = (0..3).filter(|channel| pixel[*channel] > 120).collect();
        assert_eq!(bright.len(), 1, "{pixel:?}");
        seen[bright[0]] += 1;
    }
    assert!(
        seen.iter().all(|count| (6..=12).contains(count)),
        "{seen:?}"
    );
}

#[test]
fn a_collapsed_picture_is_a_bright_line() {
    let mut screen = Screen::new(Effects {
        curvature: level(0.3),
        glow: level(0.5),
        ..Effects::NONE
    });
    let usual = screen.draw("text", &Moment::default());
    let beam = |width, height| Moment {
        beam: Beam {
            width,
            height,
            brightness: 1.5,
        },
        ..Moment::default()
    };
    let line = screen.draw("text", &beam(0.5, 0.02));
    let (middle, height) = (line.width / 2, line.height);
    assert!(line.pixel(middle, height / 2)[0] > 200);
    assert_eq!(line.pixel(0, 0), usual.pixel(0, 0), "the frame stays");
    for (x, y) in [(middle, height / 3), (middle / 3, height / 2), (middle, 0)] {
        assert!(line.pixel(x, y)[0] < 20, "{x} {y}");
    }
    assert!(
        screen.draw("text", &Moment::default()) == usual,
        "nothing remains"
    );
    let nothing = screen.draw("text", &beam(0.0, 0.02));
    assert!(
        nothing
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|[r, ..]| *r < 20)
    );
}

#[test]
fn scanlines_alternate_on_whole_pixels() {
    let image = draw(
        Effects {
            scanlines: level(1.0),
            ..Effects::NONE
        },
        FULL,
    );
    let middle = image.width / 2;
    let column: Vec<u8> = (image.height / 4..image.height * 3 / 4)
        .map(|y| image.pixel(middle, y)[0])
        .collect();
    let (dark, bright) = (column.iter().min().unwrap(), column.iter().max().unwrap());
    assert!(bright - dark > 40, "{dark} {bright}");
    // Every row of pixels is uniform, so text stays sharp.
    for y in image.height / 4..image.height * 3 / 4 {
        assert_eq!(image.pixel(middle, y), image.pixel(middle + 1, y));
    }
    // A regular pattern of whole pixels: the same brightness returns after each period.
    let period = (1..8).find(|n| (0..column.len() - n).all(|i| column[i] == column[i + n]));
    assert!(period.is_some_and(|period| period >= 2), "{column:?}");
}

#[test]
fn vignette_darkens_corners_only() {
    let image = draw(
        Effects {
            vignette: level(1.0),
            ..Effects::NONE
        },
        FULL,
    );
    let plain = draw(Effects::NONE, FULL);
    let centre = (image.width / 2, image.height / 2);
    let corner = (12, 12);
    assert!(image.pixel(centre.0, centre.1)[0].abs_diff(plain.pixel(centre.0, centre.1)[0]) <= 2);
    assert!(image.pixel(corner.0, corner.1)[0] < plain.pixel(corner.0, corner.1)[0] - 30);
}

#[test]
fn curvature_matches_the_mouse_mapping() {
    let strength = level(1.0);
    // One bright cell near a corner.
    let image = draw(
        Effects {
            curvature: strength,
            ..Effects::NONE
        },
        "\x1b[2;3H\x1b[48;5;15m \x1b[0m",
    );
    let screen = Screen::new(Effects::NONE);
    let (w, h) = (image.width as f32, image.height as f32);
    let curvature = Curvature::new(strength);
    let mut lit = 0;
    for y in 0..image.height {
        for x in 0..image.width {
            let (px, py) = curvature.to_picture(((x as f32 + 0.5) / w, (y as f32 + 0.5) / h));
            let brightness = image.pixel(x, y)[0];
            let (at, _) = screen.layout.cell_at(px * w, py * h);
            if brightness > 200 {
                lit += 1;
                assert_eq!((at.row, at.col), (1, 2), "pixel {x},{y}");
            }
        }
    }
    assert!(lit > 50);
    // The corners of the window show the bezel, not the picture.
    let full = draw(
        Effects {
            curvature: strength,
            ..Effects::NONE
        },
        FULL,
    );
    assert!(full.pixel(0, 0)[0] < 60);
    // The middle of the upper edge stays in place; cells start behind the margin.
    let margin = screen.layout.origin.1;
    assert!(full.pixel(image.width / 2, margin + 2)[0] > 100);
}

#[test]
fn persistence_fades_and_ends_exactly() {
    let effects = Effects {
        persistence: level(1.0),
        ..Effects::NONE
    };
    let mut screen = Screen::new(effects);
    let fade = |ms| Moment {
        afterglow: Afterglow::Fade(Duration::from_millis(ms)),
        ..Moment::default()
    };
    let text = screen.draw("\x1b[1mKRT", &Moment::default());
    let fresh = screen.draw("", &fade(0));
    assert!(
        total(&fresh) * 10 > total(&text) * 9,
        "old text stays lit at first"
    );
    let mut previous = total(&fresh);
    for _ in 0..5 {
        let now = total(&screen.draw("", &fade(50)));
        assert!(now < previous, "{now} {previous}");
        previous = now;
    }
    let empty = draw(Effects::NONE, "");
    let cleared = screen.draw("", &Moment::default());
    assert!(cleared == empty, "a ghost remains");
    // And the history is really gone.
    assert!(screen.draw("", &fade(0)) == empty);
}

#[test]
fn fading_does_not_depend_on_the_frame_rate() {
    let effects = Effects {
        persistence: level(1.0),
        ..Effects::NONE
    };
    let after = |steps: u64| {
        let mut screen = Screen::new(effects);
        screen.draw(FULL, &Moment::default());
        let moment = Moment {
            afterglow: Afterglow::Fade(Duration::from_millis(200 / steps)),
            ..Moment::default()
        };
        let mut image = None;
        for _ in 0..steps {
            image = Some(screen.draw("", &moment));
        }
        let image = image.expect("at least one step");
        image.pixel(image.width / 2, image.height / 2)[0]
    };
    let (coarse, fine) = (after(4), after(20));
    assert!(coarse.abs_diff(fine) <= 12, "{coarse} {fine}");
    assert!(coarse > 20 && coarse < 230);
}

#[test]
fn fading_works_at_high_refresh_rates() {
    let effects = Effects {
        persistence: level(1.0),
        ..Effects::NONE
    };
    for rate in [60, 144, 240, 480] {
        let mut screen = Screen::new(effects);
        screen.draw(FULL, &Moment::default());
        let moment = Moment {
            afterglow: Afterglow::Fade(Duration::from_secs(1) / rate),
            ..Moment::default()
        };
        let mut image = None;
        for _ in 0..rate {
            image = Some(screen.draw("", &moment));
        }
        let image = image.expect("at least one frame");
        let left = image.pixel(image.width / 2, image.height / 2)[0];
        assert!(left < 25, "{left} left at {rate} Hz");
    }
}

#[test]
fn animated_effects_change_over_time_and_others_do_not() {
    let at = |seconds| Moment {
        seconds,
        ..Moment::default()
    };
    for (effects, animated) in [
        (
            Effects {
                noise: level(1.0),
                ..Effects::NONE
            },
            true,
        ),
        (
            Effects {
                flicker: level(1.0),
                ..Effects::NONE
            },
            true,
        ),
        (
            Effects {
                curvature: level(1.0),
                scanlines: level(1.0),
                glow: level(1.0),
                vignette: level(1.0),
                ..Effects::NONE
            },
            false,
        ),
    ] {
        let mut screen = Screen::new(effects);
        let first = screen.draw(FULL, &at(0.1));
        let second = screen.draw(FULL, &at(0.35));
        assert_eq!(first != second, animated, "{effects:?}");
    }
}

#[test]
fn resizing_keeps_working() {
    let mut screen = Screen::new(Effects::default());
    screen.draw("x", &Moment::default());
    for size in [(1, 1), (300, 200), (641, 399)] {
        screen.renderer.resize(size);
        screen.target = Offscreen::new(&screen.gpu, size);
        screen.layout = Layout::new(size, screen.layout.cell, 4);
        let image = screen.draw("x", &Moment::default());
        assert_eq!((image.width, image.height), size);
    }
}

#[test]
fn glow_is_smooth_at_large_sizes() {
    // Brightness next to a thin line must only fall, also on high-resolution monitors.
    let fonts = Fonts::new(&FontConfig::default(), 40.0, || {}).expect("bundled font");
    let cell = fonts.metrics().cell;
    let surface = Layout::surface_for(Size::new(20, 8), cell, cell.0);
    let mut screen = Screen::new(Effects {
        glow: level(1.0),
        ..Effects::NONE
    });
    screen.glyphs = Glyphs::new(fonts);
    screen.layout = Layout::new(surface, cell, cell.0);
    screen.renderer.resize(surface);
    screen.target = Offscreen::new(&screen.gpu, surface);
    let image = screen.draw("\x1b[4;5H│\x1b[3;5H│\x1b[5;5H│", &Moment::default());
    let (x, y) = (
        screen.layout.origin.0 + 5 * cell.0,
        screen.layout.origin.1 + 3 * cell.1,
    );
    let row: Vec<u8> = (x..x + 2 * cell.0)
        .map(|x| image.pixel(x, y + cell.1 / 2)[0])
        .collect();
    assert!(row[0] > 20, "{row:?}");
    assert!(row.windows(2).all(|pair| pair[1] <= pair[0] + 1), "{row:?}");
}

/// Effects of every kind, and none at all.
fn all_kinds() -> [Effects; 3] {
    let lively = Effects {
        noise: level(0.5),
        flicker: level(0.5),
        ..Effects::default()
    };
    [Effects::NONE, Effects::default(), lively]
}

fn with_opacity(effects: Effects, opacity: f32) -> Screen {
    Screen {
        theme: Theme::new(&ScreenConfig {
            opacity: level(opacity),
            ..ScreenConfig::default()
        }),
        ..Screen::new(effects)
    }
}

/// Centre of a cell in the middle rows, where the curvature moves little.
fn cell_centre(screen: &Screen, row: usize, col: usize) -> (u32, u32) {
    let (x, y) = screen.layout.cell_origin(krt::term::Point { row, col });
    let (w, h) = screen.glyphs.metrics().cell;
    (x + w / 2, y + h / 2)
}

#[test]
fn only_the_empty_glass_is_transparent() {
    // A full block, and a cell with a background of its own.
    let text = "\x1b[4;10H█\x1b[6;10H\x1b[48;5;8m \x1b[m";
    for effects in all_kinds() {
        let mut screen = with_opacity(effects, 0.5);
        let image = screen.draw(text, &Moment::default());
        let opaque = with_opacity(effects, 1.0).draw(text, &Moment::default());
        let alpha = |row, col| {
            let (x, y) = cell_centre(&screen, row, col);
            image.pixel(x, y)[3]
        };
        assert!(alpha(4, 3).abs_diff(128) <= 1, "{effects:?}");
        assert_eq!(alpha(3, 9), 255, "text, {effects:?}");
        assert_eq!(alpha(5, 9), 255, "background, {effects:?}");
        // Light is added to what is behind the window, so it is not weakened.
        for (pixel, same) in image.rgba.chunks(4).zip(opaque.rgba.chunks(4)) {
            for channel in 0..3 {
                assert!(
                    pixel[channel].abs_diff(same[channel]) <= 1,
                    "{pixel:?} {same:?}"
                );
            }
        }
        if effects.curvature.is_on() {
            assert_eq!(image.pixel(0, 0)[3], 255, "the frame around the glass");
        }
    }
}

/// Status lines and full-screen programs paint black on purpose.
#[test]
fn a_black_background_set_by_the_program_is_opaque() {
    for mode in [ScreenMode::Mono, ScreenMode::Color] {
        let mut screen = Screen {
            theme: Theme::new(&ScreenConfig {
                mode,
                opacity: level(0.5),
                ..ScreenConfig::default()
            }),
            ..Screen::new(Effects::NONE)
        };
        let (x, y) = cell_centre(&screen, 3, 9);
        for color in ["40", "48;5;16", "48;2;0;0;0", "7;30;47"] {
            let text = format!("\x1b[4;10H\x1b[{color}m \x1b[m");
            let image = screen.draw(&text, &Moment::default());
            assert_eq!(image.pixel(x, y)[3], 255, "{color}, {mode:?}");
        }
        let image = screen.draw("\x1b[4;10H\x1b[31m \x1b[m", &Moment::default());
        assert!(image.pixel(x, y)[3] < 255, "no background, {mode:?}");
    }
}

#[test]
fn nothing_is_transparent_by_default() {
    for effects in all_kinds() {
        let image = draw(effects, "text");
        assert!(
            image.rgba.chunks(4).all(|pixel| pixel[3] == 255),
            "{effects:?}"
        );
    }
}

#[test]
fn images_are_opaque_and_go_through_the_effects() {
    let data = krt::base64::encode(&[255, 255, 255]);
    let text = format!("\x1b[4;9H\x1b_Ga=T,f=24,s=1,v=1,c=3,r=1;{data}\x1b\\");
    let mut screen = with_opacity(Effects::NONE, 0.5);
    let image = screen.draw(&text, &Moment::default());
    let (x, y) = cell_centre(&screen, 3, 9);
    assert_eq!(image.pixel(x, y), [255, 176, 0, 255]);

    let effects = Effects {
        glow: level(1.0),
        ..Effects::NONE
    };
    let mut screen = Screen::new(effects);
    let image = screen.draw(&text, &Moment::default());
    let (x, y) = cell_centre(&screen, 4, 9);
    assert!(
        image.pixel(x, y - screen.layout.cell.1 / 3)[0] > 20,
        "it glows"
    );
}

#[test]
fn old_text_glows_on_transparent_glass() {
    let effects = Effects {
        persistence: level(1.0),
        ..Effects::NONE
    };
    let mut screen = with_opacity(effects, 0.25);
    screen.draw("\x1b[4;10H█", &Moment::default());
    let moment = Moment {
        afterglow: Afterglow::Fade(Duration::from_millis(33)),
        ..Moment::default()
    };
    let image = screen.draw("", &moment);
    let (x, y) = cell_centre(&screen, 3, 9);
    let pixel = image.pixel(x, y);
    assert!(pixel[0] > 50, "{pixel:?}");
    assert!(pixel[3].abs_diff(64) <= 1, "{pixel:?}");
}

/// One connection for all tests: the Vulkan loader crashes now and then when several threads
/// create and destroy instances at the same time.
fn shared_gpu() -> Gpu {
    static GPU: std::sync::OnceLock<Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(|| Gpu::headless().expect("a Vulkan driver"))
        .clone()
}

/// Drawing only what changed must look the same as drawing everything.
#[test]
fn partial_drawing_is_invisible() {
    let steps = [
        "one\r\ntwo\r\nthree",
        "one\r\ntwo!\r\nthree",
        "one\r\ntwo!\r\nthree",
        "one\r\ntw\r\nthree\x1b[8;1H\x1b[7mlast",
        "\x1b[3;5H\x1b[41m red \x1b[m",
        "",
        "\x1b[1;1Htop\x1b[4;1H\x1b[4mline",
        "\x1b[1;1Htop\x1b[4;1H\x1b[4mline",
    ];
    for (persistence, glow, curvature) in [
        (0.0, 1.0, 0.3),
        (1.0, 0.0, 0.0),
        (0.6, 0.7, 0.0),
        (0.5, 0.5, 1.0),
    ] {
        let effects = Effects {
            persistence: level(persistence),
            glow: level(glow),
            curvature: level(curvature),
            scanlines: level(0.5),
            vignette: level(0.5),
            mask: level(0.5),
            ..Effects::NONE
        };
        let (mut partial, mut whole) = (Screen::new(effects), Screen::new(effects));
        for (index, text) in steps.into_iter().enumerate() {
            for (step, afterglow) in [
                Afterglow::Fade(Duration::ZERO),
                // Some changes are gone before others.
                Afterglow::Fade(Duration::from_millis(33)),
                Afterglow::Fade(Duration::from_millis(250)),
                Afterglow::Clear,
            ]
            .into_iter()
            // The afterglow of some changes lasts until after the next one.
            .take(if index % 5 == 4 { 4 } else { 3 })
            .enumerate()
            {
                let moment = Moment {
                    seconds: 0.0,
                    afterglow,
                    ..Moment::default()
                };
                let partial = partial.draw(text, &moment);
                // That makes everything count as changed.
                whole.glyphs.clear();
                let whole = whole.draw(text, &moment);
                let differs = partial
                    .rgba
                    .iter()
                    .zip(&whole.rgba)
                    .position(|(a, b)| a != b);
                let row = differs.map(|at| at as u32 / 4 / partial.width);
                assert_eq!(row, None, "{persistence} {glow}: picture {index}.{step}");
            }
        }
    }
}

fn resize(screen: &mut Screen, size: (u32, u32)) {
    screen.renderer.resize(size);
    screen.target = Offscreen::new(&screen.gpu, size);
    screen.layout = Layout::new(size, screen.layout.cell, screen.layout.cell.0);
}

#[test]
fn resizing_keeps_the_picture() {
    let effects = Effects::default();
    let mut screen = Screen::new(effects);
    let (width, height) = screen.layout.surface;
    let picture = screen.draw("hello", &Moment::default());
    // Back again before anything is drawn.
    resize(&mut screen, (width + 50, height + 50));
    resize(&mut screen, (width, height));
    assert!(screen.draw("hello", &Moment::default()) == picture);
    // All cells stay where they are.
    for more in 1..4 {
        resize(&mut screen, (width + more, height));
        let mut fresh = Screen::new(effects);
        resize(&mut fresh, (width + more, height));
        let expected = fresh.draw("hello", &Moment::default());
        assert!(
            screen.draw("hello", &Moment::default()) == expected,
            "{more}"
        );
    }
}

/// Any combination of effects and changes looks as if everything was drawn again.
#[test]
fn partial_drawing_is_invisible_in_many_cases() {
    // Xorshift, the same every time.
    let mut seed = 12345_u32;
    let mut random = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    let image = krt::base64::encode(&[255, 9, 255, 0, 200, 3]);
    for case in 0..40 {
        let mut some = || level(random(5) as f32 / 4.0);
        let effects = Effects {
            persistence: some(),
            glow: some(),
            curvature: some(),
            scanlines: some(),
            vignette: some(),
            mask: some(),
            ..Effects::NONE
        };
        if effects == Effects::NONE {
            continue;
        }
        let opacity = [1.0, 1.0, 0.5, 0.0][random(4) as usize];
        // Tall ones bend rows much further.
        let size = (100 + random(200), 60 + random(900));
        let [mut partial, mut full] = [(); 2].map(|()| {
            let mut screen = with_opacity(effects, opacity);
            resize(&mut screen, size);
            screen
        });
        let life = krt::frame::glow_time(effects.persistence);
        let mut left = Duration::ZERO;
        let colors = partial.theme.reported_colors();
        // The same one all the time, so that images stay the same too.
        let mut terminal = Terminal::new(partial.layout.size, 0, colors);
        terminal.feed(b"\x1b[?25l");
        let mut bar = "";
        for step in 0..12 {
            let changes = step == 0 || random(3) > 0;
            if changes {
                let (row, col) = (1 + random(40), 1 + random(18));
                let mut text = format!("\x1b[{row};{col}H");
                match random(7) {
                    0 => text += "\x1b[2J",
                    6 => bar = ["", "bar", "another"][random(3) as usize],
                    1 => text += &format!("\x1b[48;5;{}m  x\x1b[m", random(256)),
                    2 => {
                        let z = [-1, 1, -2_000_000_000][random(3) as usize];
                        text += &format!("\x1b_Ga=T,f=24,s=2,v=1,c=3,r=2,z={z};{image}\x1b\\");
                    }
                    3 => text += "\x1b[4;9mg\u{301}j\x1b[m",
                    _ => text += &format!("w{step}"),
                }
                terminal.feed(text.as_bytes());
            }
            let elapsed = Duration::from_millis([0, 16, 33, 90, 400][random(5) as usize]);
            let elapsed = if left.is_zero() {
                Duration::ZERO
            } else {
                elapsed
            };
            left = if changes {
                life
            } else {
                left.saturating_sub(elapsed)
            };
            let moment = Moment {
                afterglow: if left.is_zero() {
                    Afterglow::Clear
                } else {
                    Afterglow::Fade(elapsed)
                },
                beam: if random(8) == 0 {
                    Beam {
                        height: 0.5,
                        ..Beam::FULL
                    }
                } else {
                    Beam::FULL
                },
                ..Moment::default()
            };
            let overlay = Overlay {
                bar,
                ..Overlay::default()
            };
            let picture = partial.draw_terminal(&terminal, overlay, &moment);
            full.glyphs.clear();
            let same = picture == full.draw_terminal(&terminal, overlay, &moment);
            assert!(
                same,
                "case {case}, step {step}: {size:?}, {opacity}, {effects:?}"
            );
        }
    }
}
