//! Runs a command in an 80x24 terminal without a window and prints the final screen.
//!
//! `cargo run --example headless -- ls --color`

use std::time::Duration;

use krt::pty::Command;
use krt::session::{Progress, Session};
use krt::term::{ReportedColors, Size};

fn main() -> Result<(), krt::pty::PtyError> {
    let command = Command {
        argv: std::env::args_os().skip(1).collect(),
        directory: None,
    };
    let colors = ReportedColors {
        foreground: [255; 3],
        background: [0; 3],
    };
    let mut session = Session::spawn(&command, Size::new(80, 24), 1000, colors, || {})?;
    let wait = Duration::from_millis(50);
    while session.poll(wait, wait) != Progress::Ended {}
    println!("{}", session.terminal.screen_text());
    Ok(())
}
