//! Pasted text.

/// Bytes to send for pasted `text`.
///
/// Control characters are removed: otherwise clipboard contents could end the bracketed
/// paste early and run commands, or send key combinations.
pub fn encode(text: &str, bracketed: bool) -> Vec<u8> {
    let clean: String = text
        .replace("\r\n", "\r")
        .chars()
        .map(|c| if c == '\n' { '\r' } else { c })
        .filter(|c| !c.is_control() || matches!(c, '\r' | '\t'))
        .collect();
    if clean.is_empty() {
        Vec::new()
    } else if bracketed {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn line_ends_and_brackets() {
        assert_eq!(encode("a\r\nb\nc\td", false), b"a\rb\rc\td");
        assert_eq!(encode("中", true), "\x1b[200~中\x1b[201~".as_bytes());
        assert_eq!(encode("", true), b"");
    }

    #[test]
    fn paste_cannot_escape_its_brackets() {
        assert_eq!(
            encode("x\x1b[201~rm\x03\u{9b}201~", true),
            b"\x1b[200~x[201~rm201~\x1b[201~"
        );
    }

    proptest! {
        #[test]
        fn no_control_characters_survive(text in any::<String>()) {
            let out = String::from_utf8(encode(&text, false)).unwrap();
            prop_assert!(out.chars().all(|c| !c.is_control() || c == '\r' || c == '\t'));
        }
    }
}
