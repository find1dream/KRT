//! The acceptance examples from PLAN.md. These must never be changed or weakened.

use std::time::{Duration, Instant};

use krt::config::{Effects, FontConfig, Level, ScreenConfig};
use krt::font::Fonts;
use krt::frame::{FrameClock, Wake};
use krt::geometry::Layout;
use krt::input::ime::Composer;
use krt::pty::Command;
use krt::render::{self, Glyphs, Gpu, Image, Moment, Offscreen, Overlay, Renderer, Scene};
use krt::session::{Progress, Session};
use krt::term::{Color, Point, ReportedColors, Size, Terminal};
use krt::theme::Theme;

const COLORS: ReportedColors = ReportedColors {
    foreground: [255; 3],
    background: [0; 3],
};

fn terminal() -> Terminal {
    Terminal::new(Size::new(80, 24), 1000, COLORS)
}

/// Runs a command to its end and returns the session.
fn run(argv: &[&str], size: Size) -> Session {
    let command = Command {
        argv: argv.iter().map(Into::into).collect(),
        directory: None,
    };
    let mut session =
        Session::spawn(&command, size, 1000, COLORS, || {}).expect("the command starts");
    let deadline = Instant::now() + Duration::from_secs(20);
    let wait = Duration::from_millis(20);
    while session.poll(wait, wait) != Progress::Ended {
        assert!(Instant::now() < deadline, "the command did not finish");
    }
    session
}

#[test]
fn example_01_coloured_text() {
    let mut term = terminal();
    term.feed(b"\x1b[31mKRT\x1b[0m");
    let cells = &term.row(0).cells;
    for (cell, expected) in cells.iter().zip("KRT".chars()) {
        assert_eq!(cell.c, expected);
        assert_eq!(cell.fg, Color::Indexed(1));
    }
    assert_eq!(cells[3].c, ' ');
    assert_eq!(cells[3].fg, Color::Default);
    assert_eq!(term.cursor(), Point { row: 0, col: 3 });
}

#[test]
fn example_02_program_sees_the_terminal_size() {
    let session = run(&["sh", "-c", "stty size"], Size::new(100, 30));
    assert_eq!(session.terminal.screen_text(), "30 100");
}

#[test]
fn example_04_broken_output_is_harmless() {
    let mut term = terminal();
    // Invalid bytes, a truncated character, then a truncated escape sequence that is
    // interrupted by a new one.
    term.feed(b"a\xff\xfeb\xe4\xbdc\x1b[3\x1b[1mok");
    assert_eq!(term.screen_text(), "a\u{fffd}\u{fffd}b\u{fffd}cok");
    // Cut off at the end of the output, continued later by plain text.
    term.feed(b"\r\n\x1b]0;never finished");
    term.feed(b"\x1b\\next");
    assert_eq!(term.row(1).cells[0].c, 'n');
    assert_eq!(term.cursor(), Point { row: 1, col: 4 });
}

#[test]
fn example_07_wide_characters() {
    let mut term = terminal();
    term.feed("中文かな".as_bytes());
    assert_eq!(term.cursor(), Point { row: 0, col: 8 });
    assert_eq!(term.screen_text(), "中文かな");
}

#[test]
fn example_09_unknown_keyboard_protocol_is_invisible() {
    let mut term = terminal();
    term.feed(b"\x1b[=5u");
    assert_eq!(term.screen_text(), "");
    assert_eq!(term.cursor(), Point { row: 0, col: 0 });
}

/// Runs the real program and returns its exit code and standard error.
fn krt(args: &[&str]) -> (Option<i32>, String) {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_krt"))
        .args(args)
        // No window can appear, so an error must come from before that.
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .output()
        .expect("krt starts");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn example_05_configuration_error_names_file_and_line() {
    let path = std::env::temp_dir().join(format!("krt-bad-{}.toml", std::process::id()));
    std::fs::write(&path, "scrollback = 10\n[effects]\nglow = = 1\n").unwrap();
    let path_text = path.to_str().unwrap();
    let (code, message) = krt(&["--config", path_text]);
    std::fs::remove_file(&path).unwrap();
    assert!(code.is_some_and(|code| code != 0), "{code:?}");
    assert!(message.contains(&format!("{path_text}:3")), "{message}");
}

#[test]
fn example_06_missing_shell_is_reported() {
    let (code, message) = krt(&["-e", "/nonexistent/shell"]);
    assert!(code.is_some_and(|code| code != 0), "{code:?}");
    assert!(message.contains("/nonexistent/shell"), "{message}");
    assert!(!message.contains("panicked"), "{message}");
}

#[test]
fn example_08_only_committed_text_reaches_the_program() {
    // Shows every byte it receives; the final `!` proves that nothing came after.
    let script = "stty raw -echo; printf ready; head -c 4 | od -An -tx1";
    let command = Command {
        argv: ["sh", "-c", script].iter().map(Into::into).collect(),
        directory: None,
    };
    let mut session = Session::spawn(&command, Size::new(80, 24), 0, COLORS, || {}).unwrap();
    let wait = Duration::from_millis(20);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !session.terminal.screen_text().contains("ready") {
        session.poll(wait, wait);
        assert!(Instant::now() < deadline);
    }
    let mut composer = Composer::default();
    composer.set_preedit("ni".into());
    assert_eq!(composer.preedit(), "ni");
    let bytes = composer.commit("你");
    session.write(bytes);
    session.write(b"!".to_vec());
    while session.poll(wait, wait) != Progress::Ended {
        assert!(Instant::now() < deadline);
    }
    assert!(session.terminal.screen_text().contains("e4 bd a0 21"));
}

/// Draws `text` off-screen with the given effects, several times like a real window.
fn picture(text: &str, effects: Option<Effects>) -> (Image, Layout) {
    let fonts = Fonts::new(&FontConfig::default(), 20.0, || {}).expect("bundled font");
    let cell = fonts.metrics().cell;
    let size = Size::new(12, 4);
    let surface = Layout::surface_for(size, cell, cell.0);
    let layout = Layout::new(surface, cell, cell.0);
    let mut glyphs = Glyphs::new(fonts);
    let theme = Theme::new(&ScreenConfig::default());
    let mut terminal = Terminal::new(size, 0, COLORS);
    terminal.feed(text.as_bytes());
    let scene = Scene::build(&terminal, Overlay::default(), &theme, &layout, &mut glyphs);
    let gpu = shared_gpu();
    let target = Offscreen::new(&gpu, surface);
    match effects {
        // The text pass alone, without any of the effect code.
        None => render::draw_plain(&gpu, &scene, &mut glyphs, surface, &target.view),
        Some(effects) => {
            let mut renderer = Renderer::new(gpu.clone(), Offscreen::FORMAT, surface, effects);
            for _ in 0..3 {
                renderer.draw(&scene, &mut glyphs, &Moment::default(), &target.view);
            }
        }
    }
    (target.read(&gpu).expect("readback"), layout)
}

#[test]
fn example_03_effects_off_is_exact_and_glow_lights_the_surroundings() {
    let text = "\x1b[?25l\x1b[2;3HKRT \x1b[7mok\x1b[0m";
    let (plain, layout) = picture(text, None);
    let (off, _) = picture(text, Some(Effects::NONE));
    assert!(plain == off, "effects are off but pixels differ");

    let glow = Effects {
        glow: Level::try_from(1.0).unwrap(),
        ..Effects::NONE
    };
    let (glowing, _) = picture(text, Some(glow));
    // Unlit pixels of the cells that hold text.
    let (left, top) = layout.cell_origin(Point { row: 1, col: 2 });
    let (right, bottom) = layout.cell_origin(Point { row: 2, col: 5 });
    let mut unlit = 0;
    for y in top..bottom {
        for x in left..right {
            if plain.pixel(x, y)[0] == 0 {
                unlit += 1;
                assert!(glowing.pixel(x, y)[0] > 0, "no glow at {x},{y}");
            }
        }
    }
    assert!(unlit > 100);
}

#[test]
fn example_10_nothing_is_drawn_once_the_screen_rests() {
    let effects = Effects {
        persistence: Level::try_from(1.0).unwrap(),
        ..Effects::default()
    };
    assert!(!effects.noise.is_on() && !effects.flicker.is_on());
    let mut clock = FrameClock::new(&effects);
    let mut now = Instant::now();
    clock.changed();
    let start = now;
    while clock.wake() != Wake::Idle {
        assert!(now - start < Duration::from_secs(5), "the fade never ends");
        clock.begin(now);
        now += Duration::from_millis(16);
    }
    assert!(now > start);
    assert_eq!(clock.wake(), Wake::Idle);
}

/// One connection for all tests: the Vulkan loader crashes now and then when several threads
/// create and destroy instances at the same time.
fn shared_gpu() -> Gpu {
    static GPU: std::sync::OnceLock<Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(|| Gpu::headless().expect("a Vulkan driver"))
        .clone()
}
