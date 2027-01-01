//! Opens addresses with the program the user chose for them.

use std::process::{Command, Stdio};
use std::thread;

use tracing::warn;

/// Returns at once. The address must start with its scheme, so it cannot be an option.
pub fn open(address: &str) {
    let child = Command::new("xdg-open")
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let waiting = child.and_then(|mut child| {
        let wait = move || match child.wait() {
            Ok(status) if status.success() => {}
            Ok(status) => warn!(%status, "xdg-open failed"),
            Err(error) => warn!(%error, "xdg-open is lost"),
        };
        // Some of these only end together with the browser.
        thread::Builder::new().name("open".into()).spawn(wait)
    });
    if let Err(error) = waiting {
        warn!(%error, "cannot run xdg-open");
    }
}
