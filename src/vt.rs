//! Escape-sequence parser: turns a byte stream into [`Action`]s.
//!
//! The parser is a state machine in the style of DEC-compatible terminals. It is total:
//! every byte sequence is accepted, buffers are bounded, and a sequence may be split
//! across any number of [`Parser::advance`] calls.

const MAX_PARAMS: usize = 32;
const MAX_INTERMEDIATES: usize = 4;
/// Limit for every string. Large enough for clipboard writes (OSC 52), small enough to bound memory.
const MAX_OSC: usize = 1 << 20;
/// String buffers that grew beyond this are released after use. Images arrive in many strings
/// of 4 KiB.
const KEEP_STRING: usize = 8192;

/// One decoded unit of terminal output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action<'a> {
    /// A printable character.
    Print(char),
    /// A C0 control byte.
    Execute(u8),
    /// A control sequence, `ESC [ ... final`.
    Csi(Csi<'a>),
    /// An escape sequence, `ESC ... final`.
    Esc { intermediates: &'a [u8], last: u8 },
    /// The body of an operating system command, without introducer and terminator.
    Osc(&'a [u8]),
    /// The body of an application program command, without introducer and terminator.
    Apc(&'a [u8]),
}

/// A control sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Csi<'a> {
    /// Private marker (`<`, `=`, `>` or `?`), if any.
    pub private: Option<u8>,
    pub intermediates: &'a [u8],
    pub params: &'a Params,
    pub last: u8,
}

/// Numeric parameters, each with optional colon-separated subparameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Params {
    values: [u16; MAX_PARAMS],
    len: usize,
    /// Bit `i` is set when `values[i]` continues the group of `values[i - 1]`.
    continues: u32,
}

impl Params {
    fn new() -> Self {
        Self {
            values: [0; MAX_PARAMS],
            len: 0,
            continues: 0,
        }
    }

    /// Value of parameter group `index`, or `default` if it is absent or zero.
    pub fn get_or(&self, index: usize, default: u16) -> u16 {
        match self.groups().nth(index) {
            Some([first, ..]) if *first != 0 => *first,
            _ => default,
        }
    }

    /// Parameter groups in order. Every group has at least one value.
    pub fn groups(&self) -> impl Iterator<Item = &[u16]> {
        let mut start = 0;
        std::iter::from_fn(move || {
            if start >= self.len {
                return None;
            }
            let mut end = start + 1;
            while end < self.len && self.continues & (1 << end) != 0 {
                end += 1;
            }
            let group = &self.values[start..end];
            start = end;
            Some(group)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    /// Inside a UTF-8 sequence: `needed` more bytes, the next within `low..=high`.
    Utf8 {
        needed: u8,
        low: u8,
        high: u8,
    },
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    Osc,
    Apc,
    /// DCS, SOS and PM strings are recognized and discarded.
    IgnoredString,
}

/// Streaming parser. See the module documentation.
#[derive(Debug)]
pub struct Parser {
    state: State,
    code_point: u32,
    private: Option<u8>,
    intermediates: [u8; MAX_INTERMEDIATES],
    intermediate_len: usize,
    params: Params,
    /// Whether the parameter being read still fits into `params`.
    param_overflow: bool,
    /// Body of the OSC or APC in progress.
    string: Vec<u8>,
    string_overflow: bool,
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser {
    pub fn new() -> Self {
        Self {
            state: State::Ground,
            code_point: 0,
            private: None,
            intermediates: [0; MAX_INTERMEDIATES],
            intermediate_len: 0,
            params: Params::new(),
            param_overflow: false,
            string: Vec::new(),
            string_overflow: false,
        }
    }

    /// Consumes `bytes`, calling `sink` for every complete action.
    pub fn advance(&mut self, bytes: &[u8], sink: &mut impl FnMut(Action<'_>)) {
        let mut rest = bytes;
        while let Some((&byte, after)) = rest.split_first() {
            if self.state == State::Apc {
                // Images are megabytes long, so this does not go byte by byte.
                let end = rest.iter().position(|byte| *byte < 0x20);
                let (body, after) = rest.split_at(end.unwrap_or(rest.len()));
                if !body.is_empty() {
                    self.push_string(body);
                    rest = after;
                    continue;
                }
            }
            self.step(byte, sink);
            rest = after;
        }
    }

    fn step(&mut self, byte: u8, sink: &mut impl FnMut(Action<'_>)) {
        if let State::Utf8 { needed, low, high } = self.state {
            if (low..=high).contains(&byte) {
                self.continue_utf8(byte, needed, sink);
                return;
            }
            // The broken sequence becomes one replacement character and this byte is
            // interpreted afresh.
            self.state = State::Ground;
            sink(Action::Print(char::REPLACEMENT_CHARACTER));
        }

        match byte {
            // ESC ends strings and restarts any other sequence.
            0x1b => {
                self.finish_string(sink);
                self.enter_escape();
                return;
            }
            // CAN and SUB abort whatever is in progress.
            0x18 | 0x1a => {
                self.state = State::Ground;
                return;
            }
            _ => {}
        }

        match self.state {
            State::Ground | State::Utf8 { .. } => self.ground(byte, sink),
            State::Osc => self.osc_byte(byte, sink),
            // Controls inside a string; the rest was handled in `advance`.
            State::Apc | State::IgnoredString => {}
            _ => self.sequence_byte(byte, sink),
        }
    }

    /// A byte inside an escape or control sequence.
    fn sequence_byte(&mut self, byte: u8, sink: &mut impl FnMut(Action<'_>)) {
        match byte {
            0x00..=0x1f => sink(Action::Execute(byte)),
            0x7f => {}
            // Not part of any sequence: drop the sequence, keep the text.
            0x80.. => {
                self.state = State::Ground;
                self.ground(byte, sink);
            }
            _ => match self.state {
                State::Escape => self.escape_byte(byte, sink),
                State::EscapeIntermediate => match byte {
                    0x20..=0x2f => self.push_intermediate(byte),
                    _ => self.dispatch_esc(byte, sink),
                },
                _ => self.csi_byte(byte, sink),
            },
        }
    }

    fn ground(&mut self, byte: u8, sink: &mut impl FnMut(Action<'_>)) {
        let (needed, low, high, bits) = match byte {
            0x00..=0x1f => return sink(Action::Execute(byte)),
            0x20..=0x7e => return sink(Action::Print(char::from(byte))),
            0x7f => return,
            // The narrowed ranges exclude overlong forms, surrogates and values above
            // U+10FFFF.
            0xc2..=0xdf => (1, 0x80, 0xbf, byte & 0x1f),
            0xe0 => (2, 0xa0, 0xbf, byte & 0x0f),
            0xed => (2, 0x80, 0x9f, byte & 0x0f),
            0xe1..=0xef => (2, 0x80, 0xbf, byte & 0x0f),
            0xf0 => (3, 0x90, 0xbf, byte & 0x07),
            0xf1..=0xf3 => (3, 0x80, 0xbf, byte & 0x07),
            0xf4 => (3, 0x80, 0x8f, byte & 0x07),
            _ => return sink(Action::Print(char::REPLACEMENT_CHARACTER)),
        };
        self.code_point = u32::from(bits);
        self.state = State::Utf8 { needed, low, high };
    }

    fn continue_utf8(&mut self, byte: u8, needed: u8, sink: &mut impl FnMut(Action<'_>)) {
        self.code_point = self.code_point << 6 | u32::from(byte & 0x3f);
        if needed > 1 {
            self.state = State::Utf8 {
                needed: needed - 1,
                low: 0x80,
                high: 0xbf,
            };
            return;
        }
        self.state = State::Ground;
        let c = char::from_u32(self.code_point).unwrap_or(char::REPLACEMENT_CHARACTER);
        // C1 controls encoded as UTF-8 are not printable.
        if !c.is_control() {
            sink(Action::Print(c));
        }
    }

    fn enter_escape(&mut self) {
        self.state = State::Escape;
        self.private = None;
        self.intermediate_len = 0;
        self.params.len = 0;
        self.params.continues = 0;
        self.param_overflow = false;
    }

    fn escape_byte(&mut self, byte: u8, sink: &mut impl FnMut(Action<'_>)) {
        match byte {
            b'[' => self.state = State::CsiEntry,
            b']' => self.start_string(State::Osc),
            b'_' => self.start_string(State::Apc),
            b'P' | b'X' | b'^' => self.state = State::IgnoredString,
            0x20..=0x2f => {
                self.push_intermediate(byte);
                self.state = State::EscapeIntermediate;
            }
            _ => self.dispatch_esc(byte, sink),
        }
    }

    fn dispatch_esc(&mut self, last: u8, sink: &mut impl FnMut(Action<'_>)) {
        self.state = State::Ground;
        sink(Action::Esc {
            intermediates: &self.intermediates[..self.intermediate_len],
            last,
        });
    }

    fn csi_byte(&mut self, byte: u8, sink: &mut impl FnMut(Action<'_>)) {
        match (self.state, byte) {
            (State::CsiIgnore, 0x40..) => self.state = State::Ground,
            (State::CsiIgnore, _) => {}
            (_, 0x40..) => {
                self.state = State::Ground;
                sink(Action::Csi(Csi {
                    private: self.private,
                    intermediates: &self.intermediates[..self.intermediate_len],
                    params: &self.params,
                    last: byte,
                }));
            }
            (_, 0x20..=0x2f) => {
                if self.intermediate_len == MAX_INTERMEDIATES {
                    self.state = State::CsiIgnore;
                } else {
                    self.push_intermediate(byte);
                    self.state = State::CsiIntermediate;
                }
            }
            (State::CsiEntry, b'<'..=b'?') => {
                self.private = Some(byte);
                self.state = State::CsiParam;
            }
            (State::CsiEntry | State::CsiParam, b'0'..=b';') => {
                self.state = State::CsiParam;
                self.param_byte(byte);
            }
            // Parameters after intermediates or a misplaced private marker.
            _ => self.state = State::CsiIgnore,
        }
    }

    fn param_byte(&mut self, byte: u8) {
        if self.params.len == 0 {
            self.params.values[0] = 0;
            self.params.len = 1;
        }
        match byte {
            b';' | b':' => {
                if self.params.len == MAX_PARAMS {
                    self.param_overflow = true;
                    return;
                }
                let index = self.params.len;
                self.params.values[index] = 0;
                if byte == b':' {
                    self.params.continues |= 1 << index;
                }
                self.params.len += 1;
            }
            _ if self.param_overflow => {}
            _ => {
                let value = &mut self.params.values[self.params.len - 1];
                *value = value
                    .saturating_mul(10)
                    .saturating_add(u16::from(byte - b'0'));
            }
        }
    }

    fn push_intermediate(&mut self, byte: u8) {
        if let Some(slot) = self.intermediates.get_mut(self.intermediate_len) {
            *slot = byte;
            self.intermediate_len += 1;
        }
    }

    fn start_string(&mut self, state: State) {
        self.string.clear();
        self.string_overflow = false;
        self.state = state;
    }

    fn push_string(&mut self, bytes: &[u8]) {
        if self.string.len() + bytes.len() > MAX_OSC {
            self.string_overflow = true;
        } else {
            self.string.extend_from_slice(bytes);
        }
    }

    fn osc_byte(&mut self, byte: u8, sink: &mut impl FnMut(Action<'_>)) {
        match byte {
            0x07 => {
                self.finish_string(sink);
                self.state = State::Ground;
            }
            0x00..=0x1f => {}
            _ => self.push_string(&[byte]),
        }
    }

    /// Delivers a pending string. Oversized ones are dropped rather than truncated.
    fn finish_string(&mut self, sink: &mut impl FnMut(Action<'_>)) {
        let action = match self.state {
            State::Osc => Action::Osc(&self.string),
            State::Apc => Action::Apc(&self.string),
            _ => return,
        };
        if !self.string_overflow {
            sink(action);
        }
        self.string.clear();
        self.string.shrink_to(KEEP_STRING);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Runs the parser and describes each action as text; printed text is merged.
    fn trace_chunks<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut parser = Parser::new();
        for chunk in chunks {
            parser.advance(chunk, &mut |action| match action {
                Action::Print(c) => match out.last_mut() {
                    Some(last) if last.starts_with("print ") => last.push(c),
                    _ => out.push(format!("print {c}")),
                },
                Action::Execute(b) => out.push(format!("exec {b:02x}")),
                Action::Csi(csi) => {
                    let private = csi.private.map(char::from);
                    let params: Vec<&[u16]> = csi.params.groups().collect();
                    let inter = String::from_utf8_lossy(csi.intermediates);
                    out.push(format!(
                        "csi {private:?} {params:?} {inter:?} {}",
                        char::from(csi.last)
                    ));
                }
                Action::Esc {
                    intermediates,
                    last,
                } => {
                    let inter = String::from_utf8_lossy(intermediates);
                    out.push(format!("esc {inter:?} {}", char::from(last)));
                }
                Action::Osc(body) => out.push(format!("osc {}", String::from_utf8_lossy(body))),
                Action::Apc(body) => out.push(format!("apc {}", String::from_utf8_lossy(body))),
            });
        }
        out
    }

    fn trace(bytes: &[u8]) -> Vec<String> {
        trace_chunks([bytes])
    }

    #[test]
    fn text_and_controls() {
        assert_eq!(
            trace(b"ab\r\nc"),
            ["print ab", "exec 0d", "exec 0a", "print c"]
        );
    }

    #[test]
    fn application_commands() {
        assert_eq!(
            trace(b"a\x1b_Gi=1;AA==\x1b\\b"),
            ["print a", "apc Gi=1;AA==", "esc \"\" \\", "print b"]
        );
        // Unlike an OSC it does not end with BEL. Controls are not part of it.
        assert_eq!(trace(b"\x1b_a\x07\nb\x1b\\"), ["apc ab", "esc \"\" \\"]);
        assert_eq!(trace(b"\x1b_abc\x18d"), ["print d"]);
        assert_eq!(trace(b"\x1b_abc\x18\x1b_d\x1b"), ["apc d"]);
        // The other strings are still ignored.
        assert_eq!(
            trace(b"\x1bPa\x1b\\\x1b^b\x1b\\\x1bXc\x1b\\"),
            vec!["esc \"\" \\"; 3]
        );
        let mut long = b"\x1b_".to_vec();
        long.resize(MAX_OSC + 100, b'A');
        long.extend_from_slice(b"\x1b\\x");
        assert_eq!(trace(&long), ["esc \"\" \\", "print x"]);
    }

    #[test]
    fn csi_parameters() {
        assert_eq!(trace(b"\x1b[m"), ["csi None [] \"\" m"]);
        assert_eq!(trace(b"\x1b[;5H"), ["csi None [[0], [5]] \"\" H"]);
        assert_eq!(
            trace(b"\x1b[38:2::1:2:3;4m"),
            ["csi None [[38, 2, 0, 1, 2, 3], [4]] \"\" m"]
        );
        assert_eq!(trace(b"\x1b[?25$p"), ["csi Some('?') [[25]] \"$\" p"]);
        assert_eq!(trace(b"\x1b[99999999m"), ["csi None [[65535]] \"\" m"]);
    }

    #[test]
    fn surplus_parameters_are_dropped_without_corrupting_the_last() {
        let many = format!("\x1b[{}m", vec!["7"; 40].join(";"));
        let expected = format!("csi None {:?} \"\" m", vec![[7]; MAX_PARAMS]);
        assert_eq!(trace(many.as_bytes()), [expected]);
    }

    #[test]
    fn controls_inside_a_sequence_are_executed() {
        assert_eq!(trace(b"\x1b[3\r1m"), ["exec 0d", "csi None [[31]] \"\" m"]);
    }

    #[test]
    fn malformed_sequences_are_swallowed() {
        assert_eq!(trace(b"\x1b[1?2mx"), ["print x"]);
        assert_eq!(trace(b"\x1b[ 1mx"), ["print x"]);
        assert_eq!(trace(b"\x1b[!!!!!!mx"), ["print x"]);
        assert_eq!(trace(b"\x1b[3\x18x"), ["print x"]);
        assert_eq!(trace("\x1b[3中".as_bytes()), ["print 中"]);
    }

    #[test]
    fn escape_restarts_a_sequence() {
        assert_eq!(
            trace(b"\x1b[3\x1b[4mx"),
            ["csi None [[4]] \"\" m", "print x"]
        );
    }

    #[test]
    fn escape_sequences() {
        assert_eq!(trace(b"\x1b7\x1b(0"), ["esc \"\" 7", "esc \"(\" 0"]);
    }

    #[test]
    fn osc_terminators() {
        assert_eq!(trace(b"\x1b]0;hi\x07x"), ["osc 0;hi", "print x"]);
        assert_eq!(
            trace("\x1b]0;题\x1b\\x".as_bytes()),
            ["osc 0;题", "esc \"\" \\", "print x"]
        );
        assert_eq!(trace(b"\x1b]0;hi\x18x"), ["print x"]);
    }

    #[test]
    fn oversized_osc_is_dropped() {
        let mut bytes = b"\x1b]52;c;".to_vec();
        bytes.resize(MAX_OSC + 100, b'A');
        bytes.extend_from_slice(b"\x07ok");
        assert_eq!(trace(&bytes), ["print ok"]);
    }

    #[test]
    fn device_control_strings_are_ignored() {
        assert_eq!(trace(b"\x1bP1$qm\x1b\\x"), ["esc \"\" \\", "print x"]);
    }

    #[test]
    fn broken_utf8_is_replaced() {
        assert_eq!(trace(b"a\xffb"), ["print a\u{fffd}b"]);
        assert_eq!(trace(b"\xe4\xbdx"), ["print \u{fffd}x"]);
        assert_eq!(trace(b"\xe4\xbd\x1b[mx").first().unwrap(), "print \u{fffd}");
    }

    proptest! {
        #[test]
        fn chunking_does_not_matter(
            bytes in prop::collection::vec(
                prop_oneof![
                    any::<u8>(),
                    prop::sample::select(b"\x1b\x1b\x1b[]?;:0123m\x07\x18\\P_".to_vec()),
                ],
                0..200,
            ),
            split in any::<prop::sample::Index>(),
        ) {
            let (a, b) = bytes.split_at(split.index(bytes.len() + 1));
            prop_assert_eq!(trace_chunks([a, b]), trace(&bytes));
        }

        #[test]
        fn text_decodes_like_the_standard_library(
            bytes in prop::collection::vec(prop_oneof![0x20u8..0x7f, 0xa0u8..], 0..100),
        ) {
            // The trailing space completes a sequence that is cut off at the end.
            let bytes = [&bytes[..], b" "].concat();
            let mut text = String::new();
            Parser::new().advance(&bytes, &mut |action| {
                if let Action::Print(c) = action {
                    text.push(c);
                }
            });
            let expected: String = String::from_utf8_lossy(&bytes)
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            prop_assert_eq!(text, expected);
        }
    }
}
