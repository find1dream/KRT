//! Turns colour attributes into RGB.

use crate::config::{ScreenConfig, ScreenMode};
use crate::term::{Color, Flags, ReportedColors};

/// The sixteen base colours, close to those of xterm but with a readable blue.
const BASE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0xcd, 0x31, 0x31],
    [0x0d, 0xbc, 0x79],
    [0xe5, 0xe5, 0x10],
    [0x3b, 0x78, 0xff],
    [0xbc, 0x3f, 0xbc],
    [0x11, 0xa8, 0xcd],
    [0xe5, 0xe5, 0xe5],
    [0x66, 0x66, 0x66],
    [0xf1, 0x4c, 0x4c],
    [0x23, 0xd1, 0x8b],
    [0xf5, 0xf5, 0x43],
    [0x6c, 0xa0, 0xff],
    [0xd6, 0x70, 0xd6],
    [0x29, 0xb8, 0xdb],
    [0xff, 0xff, 0xff],
];

/// Colour `index` of the standard 256-colour palette.
pub fn xterm_color(index: u8) -> [u8; 3] {
    match index {
        0..=15 => BASE[usize::from(index)],
        16..=231 => {
            let level = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            let n = index - 16;
            [level(n / 36), level(n / 6 % 6), level(n % 6)]
        }
        232..=255 => [8 + (index - 232) * 10; 3],
    }
}

/// Smallest brightness difference between text and its background in monochrome mode.
const MIN_CONTRAST: f32 = 0.4;
/// The same for dim text.
const MIN_DIM_CONTRAST: f32 = 0.2;
/// Brightness of ordinary text; leaves room for bold text to glow brighter.
const NORMAL: f32 = 0.82;

/// Maps cell attributes to the colours that are drawn.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    mode: ScreenMode,
    phosphor: [u8; 3],
    /// Of the background where nothing is lit.
    opacity: f32,
}

/// Foreground and background of one cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paint {
    pub fg: [u8; 3],
    pub bg: [u8; 3],
}

impl Theme {
    pub fn new(config: &ScreenConfig) -> Self {
        Self {
            mode: config.mode,
            phosphor: config.phosphor.0,
            opacity: config.opacity.get(),
        }
    }

    /// Colours of a cell. `highlighted` swaps them, for the cursor and the selection.
    pub fn paint(&self, fg: Color, bg: Color, flags: Flags, highlighted: bool) -> Paint {
        let swap = flags.contains(Flags::INVERSE) != highlighted;
        match self.mode {
            ScreenMode::Mono => self.paint_mono(fg, bg, flags, swap),
            ScreenMode::Color => self.paint_color(fg, bg, flags, swap),
        }
    }

    /// The colour of the phosphor if everything is shown in its light.
    pub fn only_color(&self) -> Option<[u8; 3]> {
        (self.mode == ScreenMode::Mono).then_some(self.phosphor)
    }

    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    pub fn reported_colors(&self) -> ReportedColors {
        let paint = self.paint(Color::Default, Color::Default, Flags::default(), false);
        ReportedColors {
            foreground: paint.fg,
            background: paint.bg,
        }
    }

    fn paint_mono(&self, fg: Color, bg: Color, flags: Flags, swap: bool) -> Paint {
        let mut fg = rgb(fg).map_or(NORMAL, brightness);
        let mut bg = rgb(bg).map_or(0.0, brightness);
        if flags.contains(Flags::BOLD) {
            fg = (fg * 1.25).min(1.0);
        }
        let mut contrast = MIN_CONTRAST;
        if flags.contains(Flags::DIM) {
            fg *= 0.6;
            contrast = MIN_DIM_CONTRAST;
        }
        if swap {
            std::mem::swap(&mut fg, &mut bg);
        }
        // Coloured text on a dark background would otherwise look much dimmer than it does in
        // colour. Keeps the order of brightness.
        if fg > bg {
            fg = fg.powf(0.7);
        }
        // Different hues can have the same brightness; text must stay readable.
        if (fg - bg).abs() < contrast {
            let darker = bg - contrast;
            let lighter = bg + contrast;
            fg = if lighter > 1.0 || (fg < bg && darker >= 0.0) {
                darker
            } else {
                lighter
            };
        }
        Paint {
            fg: self.glow(fg),
            bg: self.glow(bg),
        }
    }

    fn paint_color(&self, fg: Color, bg: Color, flags: Flags, swap: bool) -> Paint {
        let mut fg = rgb(fg).unwrap_or(self.phosphor);
        let mut bg = rgb(bg).unwrap_or([0; 3]);
        if flags.contains(Flags::DIM) {
            fg = fg.map(|channel| (f32::from(channel) * 0.6) as u8);
        }
        if swap {
            std::mem::swap(&mut fg, &mut bg);
        }
        Paint { fg, bg }
    }

    /// The phosphor lit at `level` from 0 to 1.
    fn glow(&self, level: f32) -> [u8; 3] {
        self.phosphor
            .map(|channel| (f32::from(channel) * level).round() as u8)
    }
}

fn rgb(color: Color) -> Option<[u8; 3]> {
    match color {
        Color::Default => None,
        Color::Indexed(index) => Some(xterm_color(index)),
        Color::Rgb(r, g, b) => Some([r, g, b]),
    }
}

/// Perceived brightness from 0 to 1.
fn brightness(rgb: [u8; 3]) -> f32 {
    let [r, g, b] = rgb.map(|channel| (f32::from(channel) / 255.0).powf(2.2));
    (0.2126 * r + 0.7152 * g + 0.0722 * b).powf(1.0 / 2.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Phosphor;

    fn theme(mode: ScreenMode) -> Theme {
        Theme::new(&ScreenConfig {
            mode,
            phosphor: Phosphor([200, 100, 0]),
            ..ScreenConfig::default()
        })
    }

    #[test]
    fn palette_landmarks() {
        assert_eq!(xterm_color(16), [0, 0, 0]);
        assert_eq!(xterm_color(21), [0, 0, 255]);
        assert_eq!(xterm_color(67), [95, 135, 175]);
        assert_eq!(xterm_color(231), [255, 255, 255]);
        assert_eq!(xterm_color(232), [8, 8, 8]);
        assert_eq!(xterm_color(255), [238, 238, 238]);
    }

    #[test]
    fn mono_text_is_always_readable() {
        let theme = theme(ScreenMode::Mono);
        let colors = || std::iter::once(Color::Default).chain((0..=255).map(Color::Indexed));
        for (flags, contrast) in [
            (Flags::default(), MIN_CONTRAST),
            (Flags::BOLD, MIN_CONTRAST),
            (Flags::INVERSE, MIN_CONTRAST),
            (Flags::DIM, MIN_DIM_CONTRAST),
        ] {
            for fg in colors() {
                for bg in colors() {
                    let paint = theme.paint(fg, bg, flags, false);
                    let difference = f32::from(paint.fg[0].abs_diff(paint.bg[0])) / 200.0;
                    assert!(difference > contrast - 0.01, "{fg:?} on {bg:?}: {paint:?}");
                }
            }
        }
    }

    #[test]
    fn mono_keeps_the_hue_and_ranks_by_brightness() {
        let theme = theme(ScreenMode::Mono);
        let fg = |color, flags| theme.paint(color, Color::Default, flags, false).fg;
        let normal = fg(Color::Default, Flags::default());
        let bold = fg(Color::Default, Flags::BOLD);
        let dim = fg(Color::Default, Flags::DIM);
        assert!(bold[0] > normal[0] && normal[0] > dim[0]);
        assert!(
            fg(Color::Indexed(15), Flags::default())[0]
                > fg(Color::Indexed(4), Flags::default())[0]
        );
        for [r, g, b] in [normal, bold, dim] {
            assert_eq!(b, 0);
            assert!(r.abs_diff(2 * g) <= 1);
        }
    }

    #[test]
    fn color_mode_keeps_program_colors() {
        let theme = theme(ScreenMode::Color);
        let (fg, bg) = (Color::Rgb(1, 2, 3), Color::Rgb(4, 5, 6));
        let plain = Paint {
            fg: [1, 2, 3],
            bg: [4, 5, 6],
        };
        let swapped = Paint {
            fg: [4, 5, 6],
            bg: [1, 2, 3],
        };
        assert_eq!(theme.paint(fg, bg, Flags::default(), false), plain);
        assert_eq!(theme.paint(fg, bg, Flags::INVERSE, false), swapped);
        assert_eq!(theme.paint(fg, bg, Flags::default(), true), swapped);
        assert_eq!(theme.paint(fg, bg, Flags::INVERSE, true), plain);
        assert_eq!(theme.reported_colors().foreground, [200, 100, 0]);
    }
}
