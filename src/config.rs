//! The configuration file.

use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("{}:{line}: {message}", path.display())]
    Invalid {
        path: PathBuf,
        line: usize,
        message: String,
    },
}

/// Strength of an effect, from 0 (off) to 1.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Deserialize)]
#[serde(try_from = "f32")]
pub struct Level(f32);

impl Level {
    pub const OFF: Self = Self(0.0);

    pub fn get(self) -> f32 {
        self.0
    }

    pub fn is_on(self) -> bool {
        self.0 > 0.0
    }
}

impl TryFrom<f32> for Level {
    type Error = String;

    fn try_from(value: f32) -> Result<Self, String> {
        if (0.0..=1.0).contains(&value) {
            Ok(Self(value))
        } else {
            Err(format!("{value} is not between 0 and 1"))
        }
    }
}

/// Colour of the glowing phosphor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Phosphor(pub [u8; 3]);

impl Phosphor {
    pub const AMBER: Self = Self([0xff, 0xb0, 0x00]);
    pub const GREEN: Self = Self([0x33, 0xff, 0x66]);
    pub const WHITE: Self = Self([0xe8, 0xf0, 0xff]);
}

impl TryFrom<String> for Phosphor {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        match name.as_str() {
            "amber" => return Ok(Self::AMBER),
            "green" => return Ok(Self::GREEN),
            "white" => return Ok(Self::WHITE),
            _ => {}
        }
        name.strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .map(|value| {
                let [_, r, g, b] = value.to_be_bytes();
                Self([r, g, b])
            })
            .ok_or_else(|| {
                format!("{name:?} is neither amber, green, white nor a colour like \"#ffb000\"")
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenMode {
    /// One phosphor colour; program colours become brightness.
    #[default]
    Mono,
    /// Program colours are kept.
    Color,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Program and arguments to run instead of the login shell.
    pub shell: Vec<String>,
    /// Lines kept above the screen.
    pub scrollback: Scrollback,
    /// Show the power-on banner.
    pub banner: bool,
    /// Draw less, to save power.
    pub power_saving: bool,
    pub window: WindowConfig,
    pub font: FontConfig,
    pub screen: ScreenConfig,
    pub effects: Effects,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            shell: Vec::new(),
            scrollback: Scrollback(10_000),
            banner: true,
            power_saving: false,
            window: WindowConfig::default(),
            font: FontConfig::default(),
            screen: ScreenConfig::default(),
            effects: Effects::default(),
        }
    }
}

/// Number of scrollback lines, limited so that memory stays bounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "usize")]
pub struct Scrollback(usize);

impl Scrollback {
    pub fn get(self) -> usize {
        self.0
    }
}

impl TryFrom<usize> for Scrollback {
    type Error = String;

    fn try_from(lines: usize) -> Result<Self, String> {
        if lines <= 1_000_000 {
            Ok(Self(lines))
        } else {
            Err(format!("{lines} is more than 1000000 lines"))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowConfig {
    pub columns: u16,
    pub rows: u16,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            columns: 100,
            rows: 30,
        }
    }
}

/// Font size in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f32")]
pub struct FontSize(f32);

impl FontSize {
    const MIN: f32 = 6.0;
    const MAX: f32 = 128.0;

    pub fn get(self) -> f32 {
        self.0
    }

    /// This size changed by `delta`, kept within the allowed range.
    pub fn adjusted(self, delta: f32) -> Self {
        Self((self.0 + delta).clamp(Self::MIN, Self::MAX))
    }
}

impl TryFrom<f32> for FontSize {
    type Error = String;

    fn try_from(size: f32) -> Result<Self, String> {
        if (Self::MIN..=Self::MAX).contains(&size) {
            Ok(Self(size))
        } else {
            Err(format!(
                "font size {size} is not between {} and {}",
                Self::MIN,
                Self::MAX
            ))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FontConfig {
    /// Installed font family; the bundled IBM 3270 font if absent.
    pub family: Option<String>,
    pub size: FontSize,
    /// Families to search first for characters the main font lacks.
    pub fallback: Vec<String>,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            family: None,
            size: FontSize(20.0),
            fallback: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScreenConfig {
    pub mode: ScreenMode,
    pub phosphor: Phosphor,
    /// Of the glass where nothing is lit.
    pub opacity: Level,
}

impl Default for ScreenConfig {
    fn default() -> Self {
        Self {
            mode: ScreenMode::default(),
            phosphor: Phosphor::AMBER,
            opacity: Level(1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Effects {
    pub curvature: Level,
    pub scanlines: Level,
    pub glow: Level,
    pub persistence: Level,
    pub vignette: Level,
    /// Animated, so it redraws continuously.
    pub noise: Level,
    /// Animated, so it redraws continuously.
    pub flicker: Level,
}

impl Effects {
    pub const NONE: Self = Self {
        curvature: Level::OFF,
        scanlines: Level::OFF,
        glow: Level::OFF,
        persistence: Level::OFF,
        vignette: Level::OFF,
        noise: Level::OFF,
        flicker: Level::OFF,
    };
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            curvature: Level(0.3),
            scanlines: Level(0.35),
            glow: Level(0.5),
            persistence: Level(0.3),
            vignette: Level(0.3),
            noise: Level::OFF,
            flicker: Level::OFF,
        }
    }
}

impl Config {
    /// Loads `explicit` if given, otherwise the user's file if there is one.
    pub fn load(explicit: Option<&Path>) -> Result<Self, ConfigError> {
        if let Some(path) = explicit {
            return Self::read(path);
        }
        match default_path() {
            Some(path) if path.exists() => Self::read(&path),
            _ => Ok(Self::default()),
        }
    }

    /// The effects to draw, which are fewer while saving power.
    pub fn active_effects(&self) -> Effects {
        if !self.power_saving {
            return self.effects;
        }
        // What is left needs one cheap pass, and nothing after the picture changed.
        Effects {
            persistence: Level::OFF,
            glow: Level::OFF,
            noise: Level::OFF,
            flicker: Level::OFF,
            ..self.effects
        }
    }

    fn read(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text, path)
    }

    /// Parses configuration text; `path` is only used in errors.
    pub fn parse(text: &str, path: &Path) -> Result<Self, ConfigError> {
        toml::from_str(text).map_err(|error| {
            let offset = error.span().map_or(0, |span| span.start);
            let before = text.as_bytes().iter().take(offset);
            ConfigError::Invalid {
                path: path.to_owned(),
                line: 1 + before.filter(|byte| **byte == b'\n').count(),
                message: error.message().to_owned(),
            }
        })
    }
}

fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".config")))?;
    Some(base.join("krt").join("config.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config, String> {
        Config::parse(text, Path::new("test.toml")).map_err(|error| error.to_string())
    }

    #[test]
    fn empty_file_gives_the_defaults() {
        let config = parse("").unwrap();
        assert_eq!(config, Config::default());
        assert!(!config.effects.noise.is_on() && !config.effects.flicker.is_on());
    }

    #[test]
    fn example_file_shows_the_defaults() {
        let example = include_str!("../assets/config.example.toml");
        assert_eq!(parse(example).unwrap(), Config::default());
    }

    #[test]
    fn phosphors_have_names() {
        let phosphor = |name| {
            let config = parse(&format!("[screen]\nphosphor = '{name}'"));
            config.unwrap().screen.phosphor
        };
        assert_eq!(phosphor("amber"), Phosphor([0xff, 0xb0, 0x00]));
        assert_eq!(phosphor("green"), Phosphor([0x33, 0xff, 0x66]));
        assert_eq!(phosphor("white"), phosphor("#e8f0ff"));
        assert!(parse("[screen]\nphosphor = 'mauve'").is_err());
    }

    #[test]
    fn font_size_changes_in_steps() {
        let size = FontSize::try_from(20.0).unwrap();
        assert_eq!(size.adjusted(2.0).get(), 22.0);
        assert_eq!(size.adjusted(-2.0).get(), 18.0);
    }

    #[test]
    fn saving_power_turns_expensive_effects_off() {
        let text = "[effects]\ncurvature = 0.7\nglow = 1\nnoise = 1\nflicker = 1\n";
        let config = parse(text).unwrap();
        assert_eq!(config.active_effects(), config.effects);
        let config = parse(&format!("power_saving = true\n{text}")).unwrap();
        let active = config.active_effects();
        for effect in [
            active.persistence,
            active.glow,
            active.noise,
            active.flicker,
        ] {
            assert!(!effect.is_on());
        }
        assert_eq!(active.curvature, config.effects.curvature);
        assert_eq!(active.scanlines, config.effects.scanlines);
        assert_eq!(active.vignette, config.effects.vignette);
    }

    #[test]
    fn values_are_read() {
        let config = parse(
            "shell = ['fish', '-l']\nscrollback = 5\n[screen]\nmode = 'color'\n\
             phosphor = '#0a0B0c'\n[effects]\nglow = 1\nnoise = 0.25\n",
        )
        .unwrap();
        assert_eq!(config.shell, ["fish", "-l"]);
        assert_eq!(config.scrollback.get(), 5);
        assert_eq!(config.screen.mode, ScreenMode::Color);
        assert_eq!(config.screen.phosphor, Phosphor([10, 11, 12]));
        assert_eq!(config.effects.glow.get(), 1.0);
        assert_eq!(config.effects.noise.get(), 0.25);
    }

    #[test]
    fn errors_name_file_and_line() {
        for (text, line) in [
            ("scrollback = 1\nshell = [", 2),
            ("[effects]\n\nglow = 1.5\n", 3),
            ("[effects]\nglow = nan\n", 2),
            ("[effects]\nsparkle = 1\n", 2),
            ("[screen]\nphosphor = 'blurple'\n", 2),
            ("[screen]\nphosphor = '#+12345'\n", 2),
            ("[font]\nsize = 0\n", 2),
            ("scrollback = 99999999", 1),
            ("scrollback = -1", 1),
        ] {
            let error = parse(text).unwrap_err();
            assert!(
                error.starts_with(&format!("test.toml:{line}: ")),
                "{text:?}: {error}"
            );
        }
    }

    #[test]
    fn font_size_stays_in_range() {
        let size = FontConfig::default().size;
        assert_eq!(size.adjusted(-1000.0).get(), FontSize::MIN);
        assert_eq!(size.adjusted(1000.0).get(), FontSize::MAX);
    }
}
