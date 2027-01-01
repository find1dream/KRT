//! Tells when the configuration file or the power supply changes. Both threads only wake up
//! when the kernel has something to say.

use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;
use rustix::net::netlink::{self, SocketAddrNetlink};
use rustix::net::sockopt::{Timeout, set_socket_timeout};
use rustix::net::{AddressFamily, RecvFlags, SocketFlags, SocketType};
use tracing::{debug, warn};

/// Editors write files in several steps.
const SETTLE: Duration = Duration::from_millis(50);
const POWER_SETTLE: Duration = Duration::from_secs(2);
const POWER_SUPPLIES: &str = "/sys/class/power_supply";
/// The kernel sends its events to this group.
const KERNEL_EVENTS: u32 = 1;

/// Calls `changed` from another thread whenever a file was written or replaced. Its directory
/// must exist.
pub fn file(path: &Path, mut changed: impl FnMut() + Send + 'static) -> io::Result<()> {
    let path = std::path::absolute(path)?;
    let watcher = inotify::init(CreateFlags::CLOEXEC)?;
    let (mut names, watched) = add_watches(&watcher, &path);
    watched?;
    thread::Builder::new()
        .name("config".into())
        .spawn(move || {
            let mut buffer = [std::mem::MaybeUninit::uninit(); 4096];
            let mut events = inotify::Reader::new(&watcher, &mut buffer);
            loop {
                match events.next() {
                    Ok(event) => {
                        // The directory is gone, or something was missed.
                        let lost = ReadFlags::IGNORED | ReadFlags::QUEUE_OVERFLOW;
                        if !event.events().intersects(lost) {
                            let name = event.file_name().map(|name| name.to_bytes());
                            // New files are still empty, and another event follows.
                            let created = event.events().contains(ReadFlags::CREATE);
                            let matters = |path: &PathBuf| {
                                let data = path.symlink_metadata();
                                !(created && data.is_ok_and(|data| data.is_file()))
                            };
                            // A link often has the same name as its file.
                            let same = |known: &&PathBuf| {
                                known.file_name().map(OsStrExt::as_bytes) == name
                            };
                            if !names.iter().filter(same).any(matters) {
                                continue;
                            }
                        }
                    }
                    Err(Errno::INTR) => continue,
                    Err(error) => {
                        warn!(%error, "cannot watch the configuration any more");
                        return;
                    }
                }
                thread::sleep(SETTLE);
                // A link may lead to another file now. What is missing may come back later.
                names = add_watches(&watcher, &path).0;
                changed();
            }
        })?;
    Ok(())
}

/// Watches every place that decides what the file contains. Returns them, and whether the
/// directory of the file itself could be watched.
fn add_watches(watcher: impl rustix::fd::AsFd, path: &Path) -> (Vec<PathBuf>, io::Result<()>) {
    // Several names may be in the same directory.
    let replaced = WatchFlags::MASK_ADD | WatchFlags::CREATE | WatchFlags::MOVED_TO;
    let written = replaced | WatchFlags::CLOSE_WRITE;
    let watch = |place: &Path, flags| {
        let directory = place.parent().unwrap_or(Path::new("/"));
        inotify::add_watch(&watcher, directory, flags).map(drop)
    };
    let (links, file) = resolve(path);
    for link in &links {
        // If this fails, the link is gone again and its directory reports that.
        let _ = watch(link, replaced);
    }
    let result = watch(&file, written);
    let mut places = links;
    // For when one of them is removed and created again.
    for directory in file.ancestors().skip(1) {
        if directory.parent().is_some() && watch(directory, replaced).is_ok() {
            places.push(directory.to_owned());
        }
    }
    places.push(file);
    (places, result.map_err(io::Error::from))
}

/// Follows links one at a time, also those to directories. Returns all of them, and the file at
/// the end.
fn resolve(path: &Path) -> (Vec<PathBuf>, PathBuf) {
    let mut links = Vec::new();
    let mut at = PathBuf::from("/");
    let parts = |path: &Path| -> Vec<OsString> {
        let parts = path.components().rev();
        parts.map(|part| part.as_os_str().to_owned()).collect()
    };
    let mut left = parts(path);
    while let Some(part) = left.pop() {
        if part == ".." {
            at.pop();
            continue;
        }
        // Starts again at the root if the part is that.
        let next = at.join(&part);
        match next.read_link() {
            // As many as the kernel follows.
            Ok(target) if links.len() < 40 => {
                links.push(next);
                left.extend(parts(&target));
            }
            _ => at = next,
        }
    }
    (links, at)
}

/// Calls `report` from another thread with whether the computer runs on its battery, now and
/// whenever that changes.
pub fn power(report: impl Fn(bool) + Send + 'static) -> io::Result<()> {
    let socket = rustix::net::socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC,
        Some(netlink::KOBJECT_UEVENT),
    )?;
    rustix::net::bind(&socket, &SocketAddrNetlink::new(0, KERNEL_EVENTS))?;
    thread::Builder::new().name("power".into()).spawn(move || {
        let mut last = None;
        let mut buffer = [0; 8192];
        // Drivers may still tell the old state right after an event.
        let mut again = false;
        loop {
            let wait = std::mem::take(&mut again).then_some(POWER_SETTLE);
            if let Err(error) = set_socket_timeout(&socket, Timeout::Recv, wait) {
                debug!(%error, "cannot look at the power supply again");
            }
            let now = on_battery(Path::new(POWER_SUPPLIES));
            if last.replace(now) != Some(now) {
                report(now);
            }
            loop {
                match rustix::net::recv(&socket, &mut buffer[..], RecvFlags::empty()) {
                    Ok((_, length)) => {
                        if is_about_power(&buffer[..length.min(buffer.len())]) {
                            again = true;
                            break;
                        }
                    }
                    Err(Errno::INTR) => {}
                    // The time is over, or events were lost.
                    Err(Errno::AGAIN | Errno::NOBUFS) => break,
                    Err(error) => {
                        warn!(%error, "cannot watch the power supply any more");
                        return;
                    }
                }
            }
        }
    })?;
    Ok(())
}

/// Whether an event of the kernel, a list of texts that end with zero, is about power supplies.
fn is_about_power(event: &[u8]) -> bool {
    event
        .split(|byte| *byte == 0)
        .any(|text| text == b"SUBSYSTEM=power_supply")
}

/// Whether a battery of the computer itself, not of a mouse, is being used up.
fn on_battery(supplies: &Path) -> bool {
    let Ok(entries) = supplies.read_dir() else {
        return false;
    };
    entries.flatten().any(|entry| {
        let is = |file: &str, expected: &str| {
            let path: PathBuf = entry.path().join(file);
            std::fs::read(path).is_ok_and(|text| text.trim_ascii() == expected.as_bytes())
        };
        is("type", "Battery") && is("status", "Discharging") && !is("scope", "Device")
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    use super::*;

    /// An empty directory, removed at the end.
    struct Directory(PathBuf);

    impl Directory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("krt-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn watch(path: &Path) -> Receiver<()> {
        let (sender, receiver) = channel();
        file(path, move || {
            let _ = sender.send(());
        })
        .unwrap();
        receiver
    }

    const LONG: Duration = Duration::from_secs(5);

    /// Waits for a change, and until there are no more.
    fn expect(changes: &Receiver<()>, what: &str) {
        assert!(changes.recv_timeout(LONG).is_ok(), "{what}");
        while changes.recv_timeout(4 * SETTLE).is_ok() {}
    }

    #[test]
    fn writing_and_replacing_a_file_is_noticed() {
        let directory = Directory::new("watch");
        let path = directory.0.join("config.toml");
        let changes = watch(&path);
        fs::write(&path, "a").unwrap();
        expect(&changes, "created");
        fs::write(&path, "b").unwrap();
        expect(&changes, "written");
        let other = directory.0.join("other");
        fs::write(&other, "c").unwrap();
        assert!(changes.recv_timeout(4 * SETTLE).is_err(), "another file");
        fs::rename(&other, &path).unwrap();
        expect(&changes, "replaced");
        fs::write(&path, "d").unwrap();
        expect(&changes, "the new file");
    }

    #[test]
    fn links_are_followed() {
        let directory = Directory::new("links");
        let (a, b) = (directory.0.join("a"), directory.0.join("b"));
        for path in [&a, &b] {
            fs::create_dir(path).unwrap();
            fs::write(path.join("real.toml"), "").unwrap();
        }
        let links = directory.0.join("links");
        fs::create_dir(&links).unwrap();
        let path = links.join("config.toml");
        std::os::unix::fs::symlink(a.join("real.toml"), &path).unwrap();
        let changes = watch(&path);
        fs::write(a.join("real.toml"), "1").unwrap();
        expect(&changes, "the file behind the link");
        // As home-manager does it.
        let new = links.join("new");
        std::os::unix::fs::symlink(b.join("real.toml"), &new).unwrap();
        fs::rename(&new, &path).unwrap();
        expect(&changes, "the link");
        fs::write(b.join("real.toml"), "2").unwrap();
        expect(&changes, "the file behind the new link");
    }

    /// Replaces a link in one step, as home-manager does it.
    fn relink(target: &Path, link: &Path) {
        let new = link.with_extension("new");
        std::os::unix::fs::symlink(target, &new).unwrap();
        fs::rename(&new, link).unwrap();
    }

    #[test]
    fn links_to_directories_and_to_links_are_followed() {
        let directory = Directory::new("chain");
        for name in ["a", "b"] {
            fs::create_dir(directory.0.join(name)).unwrap();
            fs::write(directory.0.join(name).join("real.toml"), name).unwrap();
        }
        // link/config.toml -> ../middle/real.toml, where middle -> a
        let middle = directory.0.join("middle");
        relink(Path::new("a"), &middle);
        fs::create_dir(directory.0.join("real")).unwrap();
        let link = directory.0.join("link");
        relink(Path::new("real"), &link);
        let path = link.join("config.toml");
        relink(Path::new("../middle/real.toml"), &path);
        assert_eq!(fs::read(&path).unwrap(), b"a");
        let changes = watch(&path);
        relink(Path::new("b"), &middle);
        expect(&changes, "the link to the directory of the file");
        fs::write(directory.0.join("b/real.toml"), "c").unwrap();
        expect(&changes, "the file");
        relink(Path::new("b"), &link);
        expect(&changes, "the link to the directory with the link");
    }

    #[test]
    fn a_directory_that_comes_back_is_watched() {
        let directory = Directory::new("again");
        let inner = directory.0.join("krt");
        let path = inner.join("config.toml");
        fs::create_dir(&inner).unwrap();
        let changes = watch(&path);
        for text in ["a", "b"] {
            let _ = fs::remove_dir_all(&inner);
            fs::create_dir(&inner).unwrap();
            expect(&changes, "the directory");
            fs::write(&path, text).unwrap();
            expect(&changes, "the file in it");
        }
    }

    #[test]
    fn a_link_with_the_name_of_its_file_can_be_replaced() {
        let directory = Directory::new("same");
        for name in ["a", "b", "l"] {
            fs::create_dir(directory.0.join(name)).unwrap();
            fs::write(directory.0.join(name).join("config.toml"), name).unwrap();
        }
        let path = directory.0.join("l/config.toml");
        relink(&directory.0.join("a/config.toml"), &path);
        let changes = watch(&path);
        // In two steps, as `ln -sf` does it.
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(directory.0.join("b/config.toml"), &path).unwrap();
        expect(&changes, "the link");
        fs::write(directory.0.join("b/config.toml"), "x").unwrap();
        expect(&changes, "the new file");
    }

    #[test]
    fn directories_further_up_may_come_back() {
        let directory = Directory::new("up");
        // The same name twice.
        let inner = directory.0.join("x/krt");
        let path = inner.join("krt");
        fs::create_dir_all(&inner).unwrap();
        fs::write(&path, "a").unwrap();
        let changes = watch(&path);
        fs::remove_dir_all(directory.0.join("x")).unwrap();
        while changes.recv_timeout(Duration::from_millis(300)).is_ok() {}
        fs::create_dir_all(&inner).unwrap();
        expect(&changes, "the directory");
        fs::write(&path, "b").unwrap();
        expect(&changes, "the file");
    }

    #[test]
    fn endless_links_end() {
        let directory = Directory::new("endless");
        let path = directory.0.join("config.toml");
        relink(&path, &path);
        let _ = watch(&path);
    }

    #[test]
    fn a_missing_directory_is_an_error() {
        assert!(file(Path::new("/nonexistent/config.toml"), || {}).is_err());
    }

    #[test]
    fn batteries_of_the_computer_count() {
        let directory = Directory::new("power");
        let supply = |name: &str, files: &[(&str, &str)]| {
            let path = directory.0.join(name);
            fs::create_dir_all(&path).unwrap();
            for (file, text) in files {
                fs::write(path.join(file), format!("{text}\n")).unwrap();
            }
        };
        assert!(!on_battery(Path::new("/nonexistent")));
        assert!(!on_battery(&directory.0), "a desktop computer");
        supply("AC", &[("type", "Mains"), ("online", "0")]);
        let mouse = [
            ("type", "Battery"),
            ("scope", "Device"),
            ("status", "Discharging"),
        ];
        supply("mouse", &mouse);
        assert!(!on_battery(&directory.0));
        supply("BAT0", &[("type", "Battery"), ("status", "Not charging")]);
        assert!(!on_battery(&directory.0));
        supply("BAT1", &[("type", "Battery"), ("status", "Discharging")]);
        assert!(on_battery(&directory.0));
    }

    #[test]
    fn events_about_power_are_recognized() {
        let event = |subsystem: &str| {
            format!("change@/devices/x\0ACTION=change\0SUBSYSTEM={subsystem}\0SEQNUM=1\0")
        };
        assert!(is_about_power(event("power_supply").as_bytes()));
        assert!(!is_about_power(event("usb").as_bytes()));
        assert!(!is_about_power(b""));
    }

    #[test]
    fn the_state_of_the_power_supply_is_reported_at_once() {
        let (sender, receiver) = channel();
        let start = Instant::now();
        power(move |on| {
            let _ = sender.send(on);
        })
        .unwrap();
        assert!(receiver.recv_timeout(LONG).is_ok(), "{:?}", start.elapsed());
    }
}
