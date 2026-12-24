//! The binary's private PAM helper argument, as far as a test may go.
//!
//! These use the real `login` service if they get to PAM, so they never give the helper the socket it
//! needs. The conversations are tested in `splinter-services`, where that service isn't compiled in.

use std::process::{Command, Output, Stdio};

use splinter_services::auth::child::HELPER_ARG;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_splinter-shell"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn the_helper_started_by_hand_leaves_silently() {
    let output = run(&[HELPER_ARG]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

#[test]
fn it_takes_no_further_arguments_and_is_not_advertised() {
    let output = run(&[HELPER_ARG, "sudo"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown option"));
    let help = run(&["--help"]);
    assert!(!String::from_utf8_lossy(&help.stdout).contains("internal"));
}
