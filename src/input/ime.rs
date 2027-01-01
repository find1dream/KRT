//! Text composed by the input method, e.g. for Chinese and Japanese.

/// Tracks the composition. Only committed text ever reaches the program.
#[derive(Debug, Default)]
pub struct Composer {
    preedit: String,
}

impl Composer {
    /// Text being composed; empty if there is none.
    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    /// While composing, key presses belong to the input method.
    pub fn is_composing(&self) -> bool {
        !self.preedit.is_empty()
    }

    /// Returns whether it is different now. Input methods repeat themselves, for example
    /// whenever they are told where the cursor is.
    pub fn set_preedit(&mut self, text: String) -> bool {
        let changed = self.preedit != text;
        self.preedit = text;
        changed
    }

    /// Ends the composition and returns the bytes for the program.
    pub fn commit(&mut self, text: &str) -> Vec<u8> {
        self.preedit.clear();
        text.as_bytes().to_vec()
    }

    /// Abandons the composition, e.g. because the input method was turned off.
    pub fn cancel(&mut self) {
        self.preedit.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composition_life_cycle() {
        let mut composer = Composer::default();
        assert!(!composer.is_composing());
        composer.set_preedit("にほん".into());
        assert!(composer.is_composing());
        assert_eq!(composer.commit("日本"), "日本".as_bytes());
        assert!(!composer.is_composing());
        composer.set_preedit("x".into());
        composer.cancel();
        assert_eq!(composer.preedit(), "");
    }

    /// Otherwise each picture causes an answer of the input method and that the next picture.
    #[test]
    fn repeated_text_is_not_a_change() {
        let mut composer = Composer::default();
        assert!(!composer.set_preedit(String::new()));
        assert!(composer.set_preedit("x".into()));
        assert!(!composer.set_preedit("x".into()));
        assert!(composer.set_preedit(String::new()));
    }
}
