//! Behaviour of real programs on a real pseudo terminal.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use krt::pty::{Command, Pty, PtyError};
use krt::session::{Progress, Session};
use krt::term::{Event, ReportedColors, Size};

const COLORS: ReportedColors = ReportedColors {
    foreground: [255; 3],
    background: [0; 3],
};
const TICK: Duration = Duration::from_millis(20);

fn command(script: &str) -> Command {
    Command {
        argv: vec!["sh".into(), "-c".into(), script.into()],
        directory: None,
    }
}

fn start(script: &str) -> Session {
    Session::spawn(&command(script), Size::new(80, 24), 1000, COLORS, || {})
        .expect("the shell starts")
}

fn poll_until(session: &mut Session, what: &str, mut done: impl FnMut(&Session, Progress) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let progress = session.poll(TICK, TICK);
        if done(session, progress) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
    }
}

fn finish(session: &mut Session) {
    poll_until(session, "the end", |_, progress| {
        progress == Progress::Ended
    });
}

#[test]
fn all_output_arrives_before_the_end() {
    for _ in 0..10 {
        let mut session = start("seq 1 5000; printf last");
        finish(&mut session);
        assert!(session.terminal.screen_text().ends_with("5000\nlast"));
    }
}

#[test]
fn background_process_does_not_keep_the_session_alive() {
    let mut session = start("sleep 30 & printf done");
    let start = Instant::now();
    finish(&mut session);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(session.terminal.screen_text(), "done");
}

#[test]
fn input_and_queries_are_answered() {
    let mut session = start(
        "stty raw -echo; printf '\\033[6n'; dd bs=1 count=6 2>/dev/null | tail -c +2; \
         printf ready; head -c 3",
    );
    poll_until(&mut session, "the prompt", |session, _| {
        session.terminal.screen_text().contains("ready")
    });
    session.write(b"abc".to_vec());
    finish(&mut session);
    assert_eq!(session.terminal.screen_text(), "[1;1Rreadyabc");
}

#[test]
fn resize_reaches_the_program() {
    let mut session = start("read _; stty size");
    session.fit(Size::new(90, 20), (0, 0), []);
    session.write(b"\n".to_vec());
    finish(&mut session);
    assert!(session.terminal.screen_text().ends_with("20 90"));
}

#[test]
fn endless_output_respects_the_budget() {
    let mut session = start("yes");
    poll_until(&mut session, "output", |_, progress| {
        progress == Progress::More
    });
    let start = Instant::now();
    session.poll(Duration::ZERO, Duration::from_millis(5));
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn input_nobody_reads_is_refused_not_blocking() {
    let session = start("stty raw; sleep 30");
    let chunk = vec![b'x'; 1 << 20];
    let pty = Pty::spawn(
        &command("stty raw; sleep 30"),
        Size::new(80, 24),
        (0, 0),
        || {},
    )
    .unwrap();
    let refused = (0..64).any(|_| matches!(pty.write(chunk.clone()), Err(PtyError::InputFull(_))));
    assert!(refused);
    drop(session);
}

#[test]
fn notifications_are_coalesced() {
    let marker = std::env::temp_dir().join(format!("krt-notify-{}", std::process::id()));
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    let notify = move || {
        counter.fetch_add(1, Ordering::SeqCst);
    };
    let pty = Pty::spawn(
        &command(&format!(
            "seq 1 3; sleep 0.2; seq 1 3; : > {}",
            marker.display()
        )),
        Size::new(80, 24),
        (0, 0),
        notify,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !marker.exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(200));
    let _ = std::fs::remove_file(&marker);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(pty.next_event(Duration::ZERO).is_some());
}

#[test]
fn dropping_the_session_hangs_up_the_program() {
    let marker = std::env::temp_dir().join(format!("krt-hup-{}", std::process::id()));
    let script = format!(
        "trap 'echo > {}; exit' HUP; printf up; while :; do sleep 0.05; done",
        marker.display()
    );
    let mut session = start(&script);
    poll_until(&mut session, "start", |session, _| {
        session.terminal.screen_text() == "up"
    });
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !marker.exists() {
        assert!(Instant::now() < deadline, "the program was not hung up");
        std::thread::sleep(TICK);
    }
    std::fs::remove_file(marker).unwrap();
}

#[test]
fn missing_program_is_an_error() {
    let command = Command {
        argv: vec!["/nonexistent/shell".into()],
        directory: None,
    };
    let error = Pty::spawn(&command, Size::new(80, 24), (0, 0), || {})
        .err()
        .unwrap();
    assert!(error.to_string().contains("/nonexistent/shell"), "{error}");
}

#[test]
fn environment_and_directory() {
    let mut command = command("echo $TERM $COLORTERM $COLUMNS; pwd");
    command.directory = Some("/usr".into());
    let mut session = Session::spawn(&command, Size::new(80, 24), 1000, COLORS, || {}).unwrap();
    finish(&mut session);
    assert_eq!(
        session.terminal.screen_text(),
        "xterm-256color truecolor\n/usr"
    );
}

#[test]
fn closing_never_submits_unfinished_input() {
    let marker = std::env::temp_dir().join(format!("krt-line-{}", std::process::id()));
    for _ in 0..10 {
        // Survives the hangup, so a stray newline would be noticed.
        let script = format!(
            "trap '' HUP; printf up; read line && echo \"$line\" > {}",
            marker.display()
        );
        let mut session = start(&script);
        poll_until(&mut session, "start", |session, _| {
            session.terminal.screen_text() == "up"
        });
        session.write(b"reboot".to_vec());
        std::thread::sleep(TICK);
        drop(session);
        std::thread::sleep(2 * TICK);
        assert!(!marker.exists(), "the unfinished line was submitted");
    }
}

#[test]
fn stubborn_background_process_does_not_delay_the_end() {
    let mut session = start("(trap '' HUP; exec sleep 15) & sleep 0.2; printf done");
    let start = Instant::now();
    finish(&mut session);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(session.terminal.screen_text(), "done");
}

#[test]
fn every_batch_of_events_is_announced() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let notify = move || {
        let _ = sender.send(());
    };
    let pty = Pty::spawn(
        &command("printf a; read _; printf b; read _"),
        Size::new(80, 24),
        (0, 0),
        notify,
    )
    .unwrap();
    for _ in 0..2 {
        receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        while pty.next_event(Duration::from_millis(50)).is_some() {}
        pty.write(b"\n".to_vec()).unwrap();
    }
}

#[test]
fn expensive_output_respects_the_budget() {
    // Each of these short sequences clears or scrolls the whole screen.
    let script = "while :; do printf '\\033#8\\033[2J\\033[99S%.0s' 1 2 3 4 5 6 7 8; done";
    let mut session =
        Session::spawn(&command(script), Size::new(400, 200), 1000, COLORS, || {}).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..5 {
        let start = Instant::now();
        session.poll(Duration::ZERO, Duration::from_millis(5));
        assert!(
            start.elapsed() < Duration::from_millis(600),
            "{:?}",
            start.elapsed()
        );
    }
}

#[test]
fn a_missing_directory_is_an_error() {
    let command = Command {
        argv: vec!["true".into()],
        directory: Some("/no/such/directory".into()),
    };
    let Err(error) = Pty::spawn(&command, Size::new(80, 24), (0, 0), || {}) else {
        panic!("started somewhere else");
    };
    assert!(error.to_string().contains("/no/such/directory"), "{error}");
}

#[test]
fn programs_see_the_size_in_pixels() {
    let mut session = start(
        r#"read _; perl -e 'ioctl(STDIN, 0x5413, $w = ""); print "<", join(" ", unpack("S4", $w)), ">"'"#,
    );
    session.fit(Size::new(90, 20), (11, 21), []);
    session.write(b"\n".to_vec());
    finish(&mut session);
    let text = session.terminal.screen_text();
    assert!(text.contains("<20 90 990 420>"), "{text}");
}

/// Programs ask for it at once to scale images.
#[test]
fn the_size_in_pixels_is_known_from_the_start() {
    let script =
        r#"perl -e 'ioctl(STDIN, 0x5413, $w = ""); print "<", join(" ", unpack("S4", $w)), ">"'; "#
            .to_owned()
            + "printf '\\033[14t'; stty raw -echo min 0 time 20; dd bs=1 count=14 2>/dev/null | tail -c +2;";
    let mut session = Session::with_cell(
        &command(&script),
        Size::new(80, 24),
        (9, 18),
        1000,
        COLORS,
        || {},
    )
    .expect("the shell starts");
    finish(&mut session);
    let text = session.terminal.screen_text();
    assert!(text.contains("<24 80 720 432>"), "{text}");
    assert!(session.terminal.screen_text().contains("[4;432;720t"));
}

#[test]
fn the_directory_is_that_of_the_program_in_the_foreground() {
    let mut session = start("cd /usr/share && printf ready && exec sleep 20");
    poll_until(&mut session, "the directory", |session, _| {
        session.terminal.screen_text().contains("ready")
    });
    assert_eq!(session.directories()[0], std::path::Path::new("/usr/share"));
    // A shell that waits for another one.
    let mut session = start("set -m; cd /usr; (cd /usr/share && printf ready && sleep 20)");
    poll_until(&mut session, "the directory", |session, _| {
        session.terminal.screen_text().contains("ready")
    });
    assert_eq!(session.directories()[0], std::path::Path::new("/usr/share"));
}

/// Runs an interactive shell with the lines that the README recommends. `setup` comes before.
fn integrated(shell: &str, setup: &str) -> Session {
    static NUMBER: AtomicUsize = AtomicUsize::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("krt-{shell}-{}-{number}", std::process::id());
    let home = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&home).expect("a writable directory");
    let marks = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/shell/krt.");
    let setup = format!("PS1='> '\n{setup}\n. {marks}{shell}\n");
    for file in [".zshrc", ".bashrc"] {
        std::fs::write(home.join(file), &setup).expect("a writable directory");
    }
    let home = format!("HOME={}", home.display());
    let argv = ["env", &home, "LC_ALL=C.UTF-8", shell, "-i"];
    let command = Command {
        argv: argv.map(Into::into).into(),
        directory: None,
    };
    Session::spawn(&command, Size::new(60, 8), 1000, COLORS, || {}).expect("the shell starts")
}

/// Runs a line and waits for the next prompt. Returns what was told about commands.
fn run_line(session: &mut Session, line: &str) -> Vec<Event> {
    let ready = |session: &Session| session.terminal.screen_text().ends_with('>');
    poll_until(session, "a prompt", |session, _| ready(session));
    session.terminal.take_events();
    session.write(format!("{line}\n").into());
    let mut events = Vec::new();
    let mut ended = false;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        session.poll(TICK, TICK);
        // Before the terminal handles more than one of them.
        for event in session.terminal.take_events() {
            ended |= matches!(event, Event::CommandEnded { .. });
            if matches!(event, Event::CommandStarted | Event::CommandEnded { .. }) {
                events.push(event);
            }
        }
        let text = session.terminal.screen_text();
        let echoed = text
            .lines()
            .last()
            .is_some_and(|last| last != format!("> {line}"));
        if ended && echoed && ready(session) {
            return events;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {line}: {text}"
        );
    }
}

const SHELLS: [&str; 2] = ["zsh", "bash"];

#[test]
fn shells_tell_about_commands() {
    for shell in SHELLS {
        let mut session = integrated(shell, "");
        let events = run_line(&mut session, "sleep 0.3; (exit 3)");
        let failed = Event::CommandEnded { failed: true };
        assert_eq!(events, [Event::CommandStarted, failed], "{shell}");
        let events = run_line(&mut session, "seq 20; sleep 0.3");
        let ended = Event::CommandEnded { failed: false };
        assert_eq!(events, [Event::CommandStarted, ended], "{shell}");
        let output = session.terminal.last_output().unwrap();
        assert!(
            output.starts_with("1\n2\n") && output.ends_with("\n20"),
            "{shell}: {output}"
        );
        // A missing line end is the shell's problem.
        run_line(&mut session, "printf foo; sleep 0.3");
        assert_eq!(session.terminal.last_output().unwrap(), "foo", "{shell}");
        let mut prompts = Vec::new();
        while prompts.len() < 9 && session.terminal.show_previous_prompt() {
            let cells = session.terminal.view_row(0).cells.iter();
            prompts.push(cells.map(|cell| cell.c).collect::<String>());
        }
        let found = prompts.iter().any(|prompt| prompt.starts_with("> seq 20"));
        assert!(found, "{shell}: {prompts:?}");
    }
}

/// Others change the prompt each time too, and want to know how the command ended.
#[test]
fn marks_get_along_with_other_setups() {
    let again = concat!("\n. ", env!("CARGO_MANIFEST_DIR"), "/assets/shell/krt.");
    let theme = "theme() { seen=$?; PS1=\"$seen> \"; }; ";
    for (shell, setup) in [
        ("zsh", format!("{theme} precmd_functions=(theme)")),
        ("bash", format!("{theme} PROMPT_COMMAND=theme")),
        ("bash", format!("{theme} PROMPT_COMMAND=(true theme)")),
        (
            "bash",
            format!("{theme} set -u; PROMPT_COMMAND='theme; true;'"),
        ),
        (
            "bash",
            format!("{theme} PROMPT_COMMAND=theme{again}bash\nPROMPT_COMMAND=theme"),
        ),
        (
            "zsh",
            format!("{theme} precmd_functions=(theme){again}zsh\nprecmd_functions=(theme)"),
        ),
    ] {
        let mut session = integrated(shell, &setup);
        run_line(&mut session, "sleep 0.3; (exit 3)");
        let text = session.terminal.screen_text();
        assert!(text.ends_with("3>"), "{shell} {setup}: {text}");
        run_line(&mut session, "echo fine; sleep 0.3");
        assert_eq!(
            session.terminal.last_output().as_deref(),
            Some("fine"),
            "{shell} {setup}"
        );
    }
}

/// The marks do not end a shell that ends at the first error, nor look like one.
#[test]
fn marks_are_no_errors() {
    let mut session = integrated("bash", "trap 'echo trapped' ERR; set -e");
    run_line(&mut session, "! true; sleep 0.3");
    run_line(&mut session, "! sleep 0.3");
    let text = session.terminal.screen_text();
    assert!(!text.contains("trapped"), "{text}");
}
