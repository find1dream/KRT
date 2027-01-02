//! Draws standard input with the default look and writes a PPM picture to standard output.
//!
//! `ls --color=always | cargo run --example screenshot > picture.ppm`

use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use krt::config::Config;
use krt::font::Fonts;
use krt::geometry::Layout;
use krt::labels::Labels;
use krt::render::{Glyphs, Gpu, Moment, Offscreen, Overlay, Renderer, Scene};
use krt::term::{Size, Terminal};
use krt::theme::Theme;

fn main() -> anyhow::Result<()> {
    let config = Config::load(std::env::args_os().nth(1).as_deref().map(Path::new))?;
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input)?;

    let (sender, glyphs_ready) = mpsc::channel();
    let fonts = Fonts::new(&config.font, config.font.size.get(), move || {
        // The receiver lives until the end of `main`.
        let _ = sender.send(());
    })?;
    let cell = fonts.metrics().cell;
    let size = Size::new(config.window.columns.into(), config.window.rows.into());
    let surface = Layout::surface_for(size, cell, cell.0);
    let layout = Layout::new(surface, cell, cell.0);
    let theme = Theme::new(&config.screen);
    let mut glyphs = Glyphs::new(fonts);
    let mut terminal = Terminal::new(size, 0, theme.reported_colors());
    for line in input.split_inclusive(|byte| *byte == b'\n') {
        terminal.feed(line);
        if line.ends_with(b"\n") {
            terminal.feed(b"\r");
        }
    }

    let gpu = Gpu::headless()?;
    let target = Offscreen::new(&gpu, surface);
    let mut renderer = Renderer::new(
        gpu.clone(),
        Offscreen::FORMAT,
        surface,
        config.active_effects(false),
    );
    // With "labels" as the second argument they are shown.
    let labels = Labels::new(&terminal, false).filter(|_| std::env::args().nth(2).is_some());
    let labels: Vec<_> = labels.iter().flat_map(Labels::visible).collect();
    let overlay = Overlay {
        focused: true,
        preedit: "",
        bar: "",
        link: None,
        cursor: None,
        labels: &labels,
        sign: if labels.is_empty() { "" } else { "↓ COPY" },
    };
    loop {
        let scene = Scene::build(&terminal, overlay, &theme, &layout, &mut glyphs);
        renderer.draw(&scene, &mut glyphs, &Moment::default(), &target.view);
        // Glyphs from system fonts arrive one by one.
        if glyphs_ready.recv_timeout(Duration::from_secs(1)).is_err() {
            break;
        }
        glyphs.receive();
    }
    let image = target.read(&gpu)?;
    let mut out = format!("P6 {} {} 255\n", image.width, image.height).into_bytes();
    let (pixels, _) = image.rgba.as_chunks::<4>();
    out.extend(pixels.iter().flat_map(|pixel| &pixel[..3]));
    std::io::stdout().write_all(&out)?;
    Ok(())
}
