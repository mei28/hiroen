//! The program from outside, as far as it gets without a terminal.

use std::process::{Command, Output};

fn hiroen(arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hiroen"));
    command.args(arguments).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn help_names_the_argument_and_the_options() {
    for option in ["--help", "-h"] {
        let output = hiroen(&[option]);
        assert!(output.status.success());
        let help = text(&output.stdout);
        for word in ["hiroen [DIR]", "--help", "--version"] {
            assert!(help.contains(word), "no {word} in {help}");
        }
    }
}

#[test]
fn help_names_the_configuration_file() {
    let help = text(&hiroen(&["--help"]).stdout);
    assert!(help.contains("~/.config/hiroen/config.toml"), "{help}");
}

#[test]
fn help_says_what_the_configuration_sets() {
    let help = text(&hiroen(&["--help"]).stdout);
    let (_, configuration) = help.split_once("--version").unwrap();
    for word in ["keys", "colors", "commits", "refreshes"] {
        assert!(configuration.contains(word), "no {word} in {help}");
    }
}

#[test]
fn version_is_the_one_of_the_crate() {
    let output = hiroen(&["--version"]);
    assert!(output.status.success());
    let version = concat!("hiroen ", env!("CARGO_PKG_VERSION"), "\n");
    assert_eq!(text(&output.stdout), version);
}

#[test]
fn an_argument_it_does_not_know_ends_it_with_the_usage() {
    for arguments in [&["--colour"][..], &["one", "two"]] {
        let output = hiroen(arguments);
        assert_eq!(output.status.code(), Some(2));
        assert!(text(&output.stdout).is_empty());
        let message = text(&output.stderr);
        assert!(
            message.contains(arguments[arguments.len() - 1]),
            "{message}"
        );
        assert!(message.contains("hiroen [DIR]"), "{message}");
    }
}

#[test]
fn without_a_terminal_it_says_so_and_writes_no_sequences() {
    let output = hiroen(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stdout).is_empty());
    let message = text(&output.stderr);
    assert!(message.contains("in a terminal"), "{message}");
    assert!(!message.contains('\x1b'));
}
