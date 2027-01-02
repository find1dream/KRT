use std::process::ExitCode;

use anyhow::Context;
use krt::cli::{self, Invocation, Options};
use krt::config::Config;

fn main() -> ExitCode {
    let invocation = match cli::parse(std::env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(invocation) => invocation,
        Err(error) => {
            eprintln!("krt: {error}\nTry 'krt --help'.");
            return ExitCode::from(2);
        }
    };
    let options = match invocation {
        Invocation::Help => {
            print!("{}", cli::HELP);
            return ExitCode::SUCCESS;
        }
        Invocation::Version => {
            print!("{}", cli::VERSION);
            return ExitCode::SUCCESS;
        }
        Invocation::Integration(text) => {
            print!("{text}");
            return ExitCode::SUCCESS;
        }
        Invocation::Run(options) => options,
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("KRT_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("krt: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: Options) -> anyhow::Result<()> {
    let config = Config::load(options.config.as_deref()).context("invalid configuration")?;
    krt::app::run(
        config,
        Config::path(options.config.as_deref()),
        options.config,
        options.command,
    )?;
    Ok(())
}
