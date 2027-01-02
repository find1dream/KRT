//! Starts other programs that go on by themselves.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;

use tracing::warn;

/// Opens an address with the program the user chose for it. The address must start with its
/// scheme, so it cannot be an option.
pub fn open(address: &str) {
    let mut command = Command::new("xdg-open");
    command.arg(address);
    run(command);
}

/// Opens another window in the first of the directories that exists.
pub fn window(directories: Vec<PathBuf>, config: Option<PathBuf>) {
    let open = move || {
        let mut command = Command::new(own_program());
        command.arg0("krt");
        if let Some(config) = config {
            command.arg("--config").arg(config);
        }
        if let Some(directory) = directories.iter().find(|directory| directory.is_dir()) {
            command.arg("--directory").arg(directory);
        }
        run(command);
    };
    // A directory on a network may not answer.
    if let Err(error) = thread::Builder::new().name("window".into()).spawn(open) {
        warn!(%error, "cannot open a window");
    }
}

fn own_program() -> PathBuf {
    let program = std::env::current_exe().ok();
    // After an update the file has another name, but the system still knows it.
    let program = program.filter(|program| program.exists());
    program.unwrap_or_else(|| "/proc/self/exe".into())
}

/// Returns at once.
pub(crate) fn run(mut command: Command) {
    let name = command.get_program().to_owned();
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Ctrl+C in the terminal that this one was started from is not for them.
        .process_group(0)
        .spawn();
    let program = name.clone();
    let waiting = child.and_then(|mut child| {
        let wait = move || match child.wait() {
            Ok(status) if status.success() => {}
            Ok(status) => warn!(?program, %status, "a program failed"),
            Err(error) => warn!(?program, %error, "a program is lost"),
        };
        // Some of these only end together with the browser.
        thread::Builder::new().name("open".into()).spawn(wait)
    });
    if let Err(error) = waiting {
        warn!(program = ?name, %error, "cannot run a program");
    }
}
