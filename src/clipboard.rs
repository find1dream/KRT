//! The system clipboard, used from other threads because its current owner, another program,
//! may take forever to answer.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use arboard::{GetExtLinux, LinuxClipboardKind, SetExtLinux};
use tracing::{debug, warn};

/// Copies waiting for the thread. Copying does not depend on other programs.
const QUEUE: usize = 8;
/// Text that arrives later than this is not pasted any more: by then the user may be doing
/// something else.
const PASTE_TIMEOUT: Duration = Duration::from_secs(3);
/// Pastes that may wait at the same time. arboard cannot be interrupted, so every owner that
/// never answers costs a thread.
const MAX_PASTES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    /// Explicit copy and paste.
    Clipboard,
    /// Filled by selecting, pasted with the middle mouse button.
    Primary,
}

impl Board {
    fn kind(self) -> LinuxClipboardKind {
        match self {
            Self::Clipboard => LinuxClipboardKind::Clipboard,
            Self::Primary => LinuxClipboardKind::Primary,
        }
    }
}

pub struct Clipboard {
    copies: SyncSender<(Board, String)>,
    /// Counted by the waiting threads, each of which holds a reference.
    deliver: Arc<dyn Fn(String) + Send + Sync>,
}

impl Clipboard {
    /// `deliver` receives pasted text on another thread.
    pub fn start(deliver: impl Fn(String) + Send + Sync + 'static) -> std::io::Result<Self> {
        let (copies, receiver) = mpsc::sync_channel(QUEUE);
        thread::Builder::new()
            .name("copy".into())
            .spawn(move || serve_copies(&receiver))?;
        Ok(Self {
            copies,
            deliver: Arc::new(deliver),
        })
    }

    pub fn copy(&self, board: Board, text: String) {
        if self.copies.try_send((board, text)).is_err() {
            warn!("the clipboard does not respond");
        }
    }

    /// Asks for the contents, which arrive through `deliver`.
    pub fn paste(&self, board: Board) {
        if Arc::strong_count(&self.deliver) > MAX_PASTES {
            warn!("too many unanswered pastes");
            return;
        }
        let deliver = Arc::clone(&self.deliver);
        let asked = Instant::now();
        let thread = thread::Builder::new().name("paste".into()).spawn(move || {
            let text = arboard::Clipboard::new()
                .and_then(|mut clipboard| clipboard.get().clipboard(board.kind()).text());
            match text {
                Ok(text) if asked.elapsed() < PASTE_TIMEOUT => deliver(text),
                Ok(_) => debug!("the clipboard answered too late"),
                Err(error) => debug!(%error, "cannot paste"),
            }
        });
        if let Err(error) = thread {
            warn!(%error, "cannot paste");
        }
    }
}

/// Keeps one clipboard object for all copies: on X11 it also hands the text out.
fn serve_copies(copies: &Receiver<(Board, String)>) {
    let mut clipboard = None;
    while let Ok((board, text)) = copies.recv() {
        if clipboard.is_none() {
            clipboard = arboard::Clipboard::new()
                .inspect_err(|error| warn!(%error, "no clipboard"))
                .ok();
        }
        if let Some(clipboard) = &mut clipboard
            && let Err(error) = clipboard.set().clipboard(board.kind()).text(text)
        {
            warn!(%error, "cannot copy");
        }
    }
}

/// Decodes base64 as sent by OSC 52. Returns nothing for malformed input or if the result
/// is not text.
pub fn decode_base64(data: &str) -> Option<String> {
    let digits = data.trim_end_matches('=');
    if data.len() - digits.len() > 2 || digits.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(digits.len() / 4 * 3 + 2);
    let mut bits = 0u32;
    let mut count = 0;
    for digit in digits.bytes() {
        let value = match digit {
            b'A'..=b'Z' => digit - b'A',
            b'a'..=b'z' => digit - b'a' + 26,
            b'0'..=b'9' => digit - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            // The low byte is the decoded one; older bits above it are done with.
            bytes.push((bits >> count) as u8);
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn encode(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let mut group = [0; 3];
            group[..chunk.len()].copy_from_slice(chunk);
            let bits = u32::from_be_bytes([0, group[0], group[1], group[2]]);
            for index in 0..4 {
                out.push(if index <= chunk.len() {
                    char::from(DIGITS[(bits >> (18 - 6 * index) & 63) as usize])
                } else {
                    '='
                });
            }
        }
        out
    }

    #[test]
    fn known_values() {
        assert_eq!(decode_base64("").as_deref(), Some(""));
        assert_eq!(decode_base64("aGk=").as_deref(), Some("hi"));
        assert_eq!(decode_base64("aGk").as_deref(), Some("hi"));
        assert_eq!(decode_base64("5L2g").as_deref(), Some("你"));
    }

    #[test]
    fn malformed_values() {
        for bad in ["a", "aGk*", "a=Gk", "aG=k", "/w==", "aGk====="] {
            assert_eq!(decode_base64(bad), None, "{bad}");
        }
    }

    proptest! {
        #[test]
        fn round_trip(text in any::<String>()) {
            prop_assert_eq!(decode_base64(&encode(text.as_bytes())), Some(text));
        }
    }
}
