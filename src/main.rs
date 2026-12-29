use std::{
    env,
    error::Error,
    ffi::OsString,
    fs::File,
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process::ExitCode,
};

use hiroen::{
    config::{self, Config},
    git::Repository,
    run::{Setup, run_with},
    terminal::Screen,
    text,
    theme::Colors,
};

const HELP: &str = "\
Shows the state of a git repository in the terminal and changes nothing.

Usage: hiroen [DIR]

  DIR            a folder in the repository to show (default: the current folder)
  -h, --help     print this help
  -V, --version  print the version

~/.config/hiroen/config.toml, or $XDG_CONFIG_HOME/hiroen/config.toml, can set the keys, the
colors, the number of commits on the first screen and the time between two refreshes.
";

enum Command {
    Show(PathBuf),
    Help,
    Version,
}

fn main() -> ExitCode {
    let result = match parse(env::args_os().skip(1)) {
        Ok(Command::Help) => io::stdout().write_all(HELP.as_bytes()).map_err(Into::into),
        Ok(Command::Version) => {
            writeln!(io::stdout(), "hiroen {}", env!("CARGO_PKG_VERSION")).map_err(Into::into)
        }
        Ok(Command::Show(directory)) => show(directory),
        Err(message) => {
            report(&format!("{message}\n\n{HELP}"));
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

/// Unlike eprintln, this does not panic when the terminal, and stderr with it, is gone. The
/// message can quote what git printed, so it is cleaned like everything else from git.
fn report(message: &str) {
    let lines: Vec<String> = message.lines().map(text::clean).collect();
    let _ = writeln!(io::stderr(), "hiroen: {}", lines.join("\n"));
}

fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Command, String> {
    let mut directory = None;
    for argument in arguments {
        match argument.to_str() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            Some(option) if option.starts_with('-') => {
                return Err(format!("unknown option: {option}"));
            }
            _ if directory.is_some() => {
                let extra = argument.to_string_lossy();
                return Err(format!("only one folder can be given: {extra}"));
            }
            _ => directory = Some(PathBuf::from(argument)),
        }
    }
    Ok(Command::Show(directory.unwrap_or_else(|| ".".into())))
}

fn show(directory: PathBuf) -> Result<(), Box<dyn Error>> {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err("start hiroen in a terminal".into());
    }
    let home = env::var_os("HOME").map(PathBuf::from);
    let mut config = match config::path(env::var_os("XDG_CONFIG_HOME"), home.as_deref()) {
        Some(path) => config::read(&path)?,
        None => Config::default(),
    };
    if no_color() {
        config.colors = Colors::default();
    }
    let repository = Repository::discover(&directory)?.with_recent_commits(config.recent_commits);
    let top_level = repository.top_level();
    let name = top_level.file_name().unwrap_or(top_level.as_os_str());
    let setup = Setup {
        repository: name.to_string_lossy().into_owned(),
        home,
        shows_rgb: shows_rgb(),
    };
    let tty = File::options().read(true).write(true).open("/dev/tty")?;
    let screen = Screen::enter(tty)?;
    screen.restore_on_panic()?;
    run_with(config, screen, setup, move |query| repository.answer(query))?;
    Ok(())
}

/// The terminal shows RGB, and crossterm will write it.
fn shows_rgb() -> bool {
    let depth = env::var("COLORTERM");
    matches!(depth.as_deref(), Ok("truecolor" | "24bit")) && !no_color()
}

/// crossterm writes no color then.
fn no_color() -> bool {
    env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty())
}
