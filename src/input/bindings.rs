//! Shortcuts that the user chose.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use super::Modifiers;
use super::keyboard::{self, Key, OTHER_SCRIPTS, Shortcut, Special};

/// A key with modifiers, such as `ctrl+shift+f`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Chord {
    ctrl: bool,
    alt: bool,
    shift: bool,
    key: ChordKey,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ChordKey {
    /// In lower case.
    Text(char),
    Special(Special),
}

/// What a key does, or nothing if it is left to the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Action(Option<Shortcut>);

/// A key as it is in the file, for messages.
#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Written {
    chord: Chord,
    name: String,
}

impl TryFrom<String> for Written {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        let chord = Chord::try_from(name.clone())?;
        Ok(Self { chord, name })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bindings(BTreeMap<Chord, Action>);

impl<'de> Deserialize<'de> for Bindings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Table;

        impl<'de> Visitor<'de> for Table {
            type Value = Bindings;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a table of keys and actions")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Bindings, A::Error> {
                let mut bindings = BTreeMap::new();
                let mut names = BTreeMap::new();
                while let Some((Written { chord, name }, action)) = map.next_entry()? {
                    // There are several names for some keys.
                    if let Some(other) = names.insert(chord.clone(), name.clone()) {
                        let message = format!("{other:?} and {name:?} are the same key");
                        return Err(A::Error::custom(message));
                    }
                    bindings.insert(chord, action);
                }
                Ok(Bindings(bindings))
            }
        }

        deserializer.deserialize_map(Table)
    }
}

const ACTIONS: [(&str, Shortcut); 16] = [
    ("copy", Shortcut::Copy),
    ("paste", Shortcut::Paste),
    ("search", Shortcut::Search),
    ("select", Shortcut::Select),
    ("labels", Shortcut::Labels),
    ("previous-prompt", Shortcut::PreviousPrompt),
    ("next-prompt", Shortcut::NextPrompt),
    ("copy-output", Shortcut::CopyOutput),
    ("new-window", Shortcut::NewWindow),
    ("zoom-in", Shortcut::ZoomIn),
    ("zoom-out", Shortcut::ZoomOut),
    ("zoom-reset", Shortcut::ZoomReset),
    ("page-up", Shortcut::PageUp),
    ("page-down", Shortcut::PageDown),
    ("top", Shortcut::Top),
    ("bottom", Shortcut::Bottom),
];

impl ChordKey {
    fn named(name: &str) -> Option<Self> {
        let special = match name {
            "enter" => Special::Enter,
            "tab" => Special::Tab,
            "backspace" => Special::Backspace,
            "escape" => Special::Escape,
            "up" => Special::Up,
            "down" => Special::Down,
            "left" => Special::Left,
            "right" => Special::Right,
            "home" => Special::Home,
            "end" => Special::End,
            "insert" => Special::Insert,
            "delete" => Special::Delete,
            "pageup" => Special::PageUp,
            "pagedown" => Special::PageDown,
            "space" => return Some(Self::Text(' ')),
            "plus" => return Some(Self::Text('+')),
            _ => {
                let mut chars = name.chars();
                if let (Some(c), None) = (chars.next(), chars.next()) {
                    return (!c.is_whitespace() && !c.is_control()).then_some(Self::Text(c));
                }
                let number = name.strip_prefix('f')?.parse().ok()?;
                return (1..=12)
                    .contains(&number)
                    .then_some(Self::Special(Special::Function(number)));
            }
        };
        Some(Self::Special(special))
    }

    fn pressed(key: Key<'_>) -> Option<Self> {
        let text = match key {
            Key::Special(special) => return Some(Self::Special(special)),
            Key::Text(text) => text.to_lowercase(),
        };
        let mut chars = text.chars();
        let c = chars.next()?;
        chars.next().is_none().then_some(Self::Text(c))
    }
}

impl TryFrom<String> for Chord {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let lower = text.to_lowercase();
        // The last one can be a plus sign itself.
        let (modifiers, key) = match lower.strip_suffix("++") {
            Some(modifiers) => (modifiers, "+"),
            None => lower.rsplit_once('+').unwrap_or(("", &lower)),
        };
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        for name in modifiers.split('+').filter(|_| !modifiers.is_empty()) {
            let modifier = match name {
                "ctrl" => &mut ctrl,
                "alt" => &mut alt,
                "shift" => &mut shift,
                _ => return Err(format!("{name:?} in {text:?} is not ctrl, alt or shift")),
            };
            if std::mem::replace(modifier, true) {
                return Err(format!("{name} is in {text:?} twice"));
            }
        }
        let key = match key {
            "" | "ctrl" | "alt" | "shift" => return Err(format!("{text:?} has no key")),
            _ => ChordKey::named(key)
                .ok_or_else(|| format!("there is no key {key:?}, as in {text:?}"))?,
        };
        if let ChordKey::Text(c) = key {
            // They would never match: another character arrives.
            if c >= OTHER_SCRIPTS {
                return Err(format!("{text:?} needs the Latin letter on the same key"));
            }
            if shift && !c.is_alphabetic() && c != ' ' {
                return Err(format!(
                    "{text:?}: leave out shift and write the character itself, such as ctrl+@"
                ));
            }
        }
        let types = match key {
            ChordKey::Special(Special::Function(_)) => false,
            ChordKey::Special(_) | ChordKey::Text(' ') => !(ctrl || alt || shift),
            ChordKey::Text(_) => !(ctrl || alt),
        };
        if types {
            return Err(format!("{text:?} is needed for typing; add ctrl or alt"));
        }
        Ok(Self {
            ctrl,
            alt,
            shift,
            key,
        })
    }
}

impl TryFrom<String> for Action {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        if name == "none" {
            return Ok(Self(None));
        }
        let found = ACTIONS.iter().find(|(known, _)| *known == name);
        found
            .map(|(_, shortcut)| Self(Some(*shortcut)))
            .ok_or_else(|| {
                let names: Vec<&str> = ACTIONS.iter().map(|(name, _)| *name).collect();
                format!(
                    "there is no action {name:?}, only {} and none",
                    names.join(", ")
                )
            })
    }
}

impl Bindings {
    /// The shortcut for a key, from here or the usual one. `alternate` as in
    /// [`super::keyboard::shortcut`].
    pub fn shortcut(&self, key: Key<'_>, mods: Modifiers, alternate: bool) -> Option<Shortcut> {
        let Some(Action(chosen)) = self.chosen(key, mods) else {
            return keyboard::shortcut(key, mods, alternate);
        };
        chosen.filter(|shortcut| !(alternate && shortcut.scrolls()))
    }

    fn chosen(&self, key: Key<'_>, mods: Modifiers) -> Option<Action> {
        if self.0.is_empty() {
            return None;
        }
        let mut chord = Chord {
            ctrl: mods.ctrl,
            alt: mods.alt,
            shift: mods.shift,
            key: ChordKey::pressed(key)?,
        };
        let exact = self.0.get(&chord).copied();
        // Shift may only be needed to type the character.
        let is_sign = matches!(chord.key, ChordKey::Text(c) if !c.is_alphabetic() && c != ' ');
        if exact.is_some() || !is_sign {
            return exact;
        }
        chord.shift = false;
        self.0.get(&chord).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers {
        shift: false,
        alt: false,
        ctrl: true,
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        alt: false,
        ctrl: false,
    };
    const ALT: Modifiers = Modifiers {
        shift: false,
        alt: true,
        ctrl: false,
    };
    const CTRL_SHIFT: Modifiers = Modifiers {
        shift: true,
        alt: false,
        ctrl: true,
    };

    fn bindings(toml: &str) -> Bindings {
        toml::from_str(toml).unwrap()
    }

    #[test]
    fn chosen_keys() {
        let keys = bindings(
            "'alt+c' = 'copy'\n'Ctrl+Shift+Y' = 'search'\n'ctrl+shift+pagedown' = 'top'\n\
             'F5' = 'select'\n'shift+space' = 'paste'\n'alt+pageup' = 'page-up'\n'ctrl++' = 'bottom'",
        );
        let at = |key, mods| keys.shortcut(key, mods, false);
        assert_eq!(at(Key::Text("c"), ALT), Some(Shortcut::Copy));
        assert_eq!(at(Key::Text("c"), Modifiers::default()), None);
        assert_eq!(at(Key::Text("Y"), CTRL_SHIFT), Some(Shortcut::Search));
        assert_eq!(at(Key::Text("y"), CTRL_SHIFT), Some(Shortcut::Search));
        assert_eq!(at(Key::Text("y"), CTRL), None);
        assert_eq!(at(Key::Text("+"), CTRL), Some(Shortcut::Bottom));
        // It takes Shift to type it on many keyboards.
        assert_eq!(at(Key::Text("+"), CTRL_SHIFT), Some(Shortcut::Bottom));
        let f5 = Key::Special(Special::Function(5));
        assert_eq!(at(f5, Modifiers::default()), Some(Shortcut::Select));
        assert_eq!(at(f5, SHIFT), None);
        assert_eq!(at(Key::Text(" "), SHIFT), Some(Shortcut::Paste));
        let page = Key::Special(Special::PageUp);
        assert_eq!(at(page, ALT), Some(Shortcut::PageUp));
        assert_eq!(keys.shortcut(page, ALT, true), None, "nothing to scroll");
        assert_eq!(at(Key::Text("ab"), CTRL), None);
    }

    #[test]
    fn the_usual_keys_stay_until_they_get_another_meaning() {
        let keys = bindings("'ctrl+shift+c' = 'none'\n'ctrl+shift+f' = 'paste'");
        let at = |text| keys.shortcut(Key::Text(text), CTRL_SHIFT, false);
        assert_eq!(at("C"), None);
        assert_eq!(at("F"), Some(Shortcut::Paste));
        assert_eq!(at("V"), Some(Shortcut::Paste));
        assert_eq!(at(" "), Some(Shortcut::Select));
    }

    #[test]
    fn a_key_has_one_meaning() {
        let error = toml::from_str::<Bindings>("'ctrl++' = 'top'\n'Ctrl+Plus' = 'copy'");
        let error = error.unwrap_err().to_string();
        assert!(
            error.contains("ctrl++") && error.contains("Ctrl+Plus"),
            "{error}"
        );
    }

    #[test]
    fn every_action_has_a_name() {
        for name in [
            "copy",
            "paste",
            "search",
            "select",
            "labels",
            "zoom-in",
            "zoom-out",
            "zoom-reset",
            "page-up",
            "page-down",
            "top",
            "bottom",
            "none",
        ] {
            assert!(Action::try_from(name.to_owned()).is_ok(), "{name}");
        }
        let error = Action::try_from("jump".to_owned()).unwrap_err();
        assert!(
            error.contains("\"jump\"") && error.contains("zoom-reset"),
            "{error}"
        );
    }

    #[test]
    fn mistakes_are_explained() {
        for (chord, reason) in [
            ("", "no key"),
            ("ctrl+", "no key"),
            ("ctrl", "no key"),
            ("hyper+a", "hyper"),
            ("ctrl+f13", "f13"),
            ("ctrl+enterr", "enterr"),
            ("a", "typing"),
            ("shift+a", "typing"),
            ("space", "typing"),
            ("enter", "typing"),
            ("ctrl+ctrl+a", "twice"),
            ("ctrl+shift+2", "character itself"),
            ("ctrl+\u{441}", "Latin"),
        ] {
            let error = Chord::try_from(chord.to_owned()).unwrap_err();
            assert!(error.contains(reason), "{chord:?}: {error}");
        }
    }
}
