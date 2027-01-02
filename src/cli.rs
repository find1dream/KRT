//! Command line arguments.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::pty::Command;

pub const HELP: &str = "\
Kinescope Retro Terminal: old glass, fast shell.

Usage: krt [OPTIONS] [-e COMMAND [ARGUMENTS...]]

Options:
  -c, --config FILE      Read this configuration file
  -d, --directory DIR    Start in this directory
  -e, --command COMMAND  Run a command instead of the shell; takes all remaining
                         arguments and must come last
      --integration SHELL
                         Print what tells KRT about commands, for zsh or bash
  -h, --help             Show this help
  -V, --version          Show the version
";

pub const VERSION: &str = concat!(
    "krt ",
    env!("CARGO_PKG_VERSION"),
    " (Kinescope Retro Terminal, a true Kathode Ray Term)\n"
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Help,
    Version,
    /// Print this text, which a shell runs.
    Integration(&'static str),
    Run(Options),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub config: Option<PathBuf>,
    pub command: Command,
}

/// Parses arguments, without the program name.
pub fn parse<I>(args: I) -> Result<Invocation, lexopt::Error>
where
    I: IntoIterator<Item = OsString>,
    I::IntoIter: 'static,
{
    use lexopt::prelude::*;

    let mut options = Options::default();
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next()? {
        match arg {
            Short('h') | Long("help") => return Ok(Invocation::Help),
            Short('V') | Long("version") => return Ok(Invocation::Version),
            Long("integration") => {
                return match parser.value()?.to_str() {
                    Some("zsh") => Ok(Invocation::Integration(include_str!(
                        "../assets/shell/krt.zsh"
                    ))),
                    Some("bash") => Ok(Invocation::Integration(include_str!(
                        "../assets/shell/krt.bash"
                    ))),
                    Some("fish") => Err("fish needs no integration, it has one".into()),
                    _ => Err("integration is for zsh or bash".into()),
                };
            }
            Short('c') | Long("config") => options.config = Some(parser.value()?.into()),
            Short('d') | Long("directory") => {
                options.command.directory = Some(parser.value()?.into());
            }
            Short('e') | Long("command") => {
                options.command.argv = vec![parser.value()?];
                options.command.argv.extend(parser.raw_args()?);
            }
            _ => return Err(arg.unexpected()),
        }
    }
    Ok(Invocation::Run(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Options {
        match parse(args.iter().map(OsString::from).collect::<Vec<_>>()) {
            Ok(Invocation::Run(options)) => options,
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn command_takes_everything_that_follows() {
        let options = run(&["-d", "/tmp", "-e", "ls", "-c", "--help"]);
        assert_eq!(options.command.argv, ["ls", "-c", "--help"]);
        assert_eq!(options.command.directory, Some("/tmp".into()));
        assert_eq!(options.config, None);
    }

    #[test]
    fn help_and_version() {
        for (arg, expected) in [
            ("-h", Invocation::Help),
            ("--help", Invocation::Help),
            ("-V", Invocation::Version),
            ("--version", Invocation::Version),
        ] {
            assert_eq!(parse([OsString::from(arg)]).unwrap(), expected);
        }
    }

    #[test]
    fn integration_is_for_known_shells() {
        let parse = |shell: &str| parse(["--integration", shell].map(OsString::from));
        for shell in ["zsh", "bash"] {
            let Ok(Invocation::Integration(text)) = parse(shell) else {
                panic!("nothing for {shell}");
            };
            assert!(text.contains("133;A") && text.contains("133;C") && text.contains("133;D"));
        }
        for shell in ["fish", "tcsh", ""] {
            assert!(parse(shell).is_err(), "{shell}");
        }
    }

    #[test]
    fn defaults_and_errors() {
        assert_eq!(run(&[]), Options::default());
        assert_eq!(run(&["--config=a.toml"]).config, Some("a.toml".into()));
        for bad in [&["--bogus"][..], &["stray"], &["-e"], &["--config"]] {
            let args: Vec<OsString> = bad.iter().map(OsString::from).collect();
            assert!(parse(args).is_err(), "{bad:?}");
        }
    }
}
