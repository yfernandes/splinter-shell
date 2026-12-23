//! Command-line parsing. Spec: `docs/sdk.md` → CLI.

use std::ffi::OsString;

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Run a shell: a directory with `shell.toml`, a manifest path, or an installed `app_id`.
    Run {
        shell: OsString,
    },
    /// Talk to a running shell. Not implemented yet; the arguments are kept for the error.
    Ctl {
        args: Vec<OsString>,
    },
    Help,
    Version,
}

pub const USAGE: &str = "\
usage: splinter-shell [SHELL]
       splinter-shell ctl [--app-id ID] get|sub|cmd|reload ...

SHELL is a directory with shell.toml, a manifest path, or an installed app_id.
It defaults to the current directory.";

/// Parses the arguments after the program name.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Ok(Command::Run { shell: ".".into() });
    };
    match first.to_str() {
        Some("-h" | "--help") => return Ok(Command::Help),
        Some("-V" | "--version") => return Ok(Command::Version),
        Some("ctl") => {
            return Ok(Command::Ctl {
                args: args.collect(),
            });
        }
        Some("--") => {
            let shell = args.next().unwrap_or_else(|| ".".into());
            return finish(shell, args);
        }
        Some(flag) if flag.starts_with('-') && flag != "-" => {
            return Err(format!("unknown option `{flag}`"));
        }
        _ => {}
    }
    finish(first, args)
}

fn finish(shell: OsString, mut rest: impl Iterator<Item = OsString>) -> Result<Command, String> {
    match rest.next() {
        None => Ok(Command::Run { shell }),
        Some(extra) => Err(format!(
            "unexpected argument `{}`: give one shell",
            extra.to_string_lossy()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(OsString::from))
    }

    fn run(shell: &str) -> Command {
        Command::Run {
            shell: shell.into(),
        }
    }

    #[test]
    fn no_argument_runs_the_current_directory() {
        assert_eq!(parse_strs(&[]), Ok(run(".")));
    }

    #[test]
    fn shell_argument_is_kept_as_given() {
        assert_eq!(parse_strs(&["caelestia"]), Ok(run("caelestia")));
        assert_eq!(parse_strs(&["./shells/a"]), Ok(run("./shells/a")));
    }

    #[test]
    fn double_dash_allows_a_shell_named_like_an_option() {
        assert_eq!(parse_strs(&["--", "-odd"]), Ok(run("-odd")));
        assert_eq!(parse_strs(&["--"]), Ok(run(".")));
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse_strs(&["--help"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["-h"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["--version"]), Ok(Command::Version));
    }

    #[test]
    fn ctl_keeps_its_arguments() {
        assert_eq!(
            parse_strs(&["ctl", "get", "system.cpu"]),
            Ok(Command::Ctl {
                args: vec!["get".into(), "system.cpu".into()]
            })
        );
    }

    #[test]
    fn rejects_unknown_options_and_extra_shells() {
        assert!(
            parse_strs(&["--verbose"])
                .unwrap_err()
                .contains("--verbose")
        );
        assert!(parse_strs(&["a", "b"]).unwrap_err().contains("`b`"));
    }
}
