//! The program's own files and arguments, checked with the real binary.

use std::path::Path;
use std::process::{Command, Output};

/// Runs KRT without a display, so it always ends quickly.
fn krt(home: &Path, xdg: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_krt"));
    command
        .args(["-e", "true"])
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET");
    if let Some(xdg) = xdg {
        command.env("XDG_CONFIG_HOME", xdg);
    }
    command.output().expect("krt starts")
}

#[test]
fn the_users_configuration_is_found() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli-config");
    let (home, xdg, empty) = (base.join("home"), base.join("xdg"), base.join("empty"));
    for (dir, text) in [
        (home.join(".config/krt"), "broken in home"),
        (xdg.join("krt"), "\nbroken in xdg"),
    ] {
        std::fs::create_dir_all(&dir).expect("directory");
        std::fs::write(dir.join("config.toml"), text).expect("file");
    }
    std::fs::create_dir_all(&empty).expect("directory");

    let message = |output: Output| {
        assert!(!output.status.success());
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let text = message(krt(&home, None));
    assert!(text.contains("home/.config/krt/config.toml:1"), "{text}");
    let text = message(krt(&home, Some(&xdg)));
    assert!(text.contains("xdg/krt/config.toml:2"), "{text}");
    // Relative paths are invalid according to the XDG specification.
    let text = message(krt(&home, Some(Path::new("relative"))));
    assert!(text.contains("home/.config/krt/config.toml:1"), "{text}");
    // Without a file the defaults are used and only the display is missing.
    let text = message(krt(&empty, None));
    assert!(
        text.contains("display") && !text.contains("config"),
        "{text}"
    );
}
