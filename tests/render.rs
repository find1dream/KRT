//! Off-screen drawing with a real (software) Vulkan driver.

use std::sync::mpsc;
use std::time::Duration;

use krt::config::{Effects, FontConfig, ScreenConfig};
use krt::font::Fonts;
use krt::geometry::Layout;
use krt::render::{Glyphs, Gpu, Image, Moment, Offscreen, Overlay, Renderer, Scene};
use krt::term::{Size, Terminal};
use krt::theme::Theme;

const FOCUSED: Overlay<'static> = Overlay {
    focused: true,
    preedit: "",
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

/// One connection for all tests: the Vulkan loader crashes now and then when several threads
/// create and destroy instances at the same time.
fn shared_gpu() -> Gpu {
    static GPU: std::sync::OnceLock<Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(|| Gpu::headless().expect("a Vulkan driver"))
        .clone()
}
