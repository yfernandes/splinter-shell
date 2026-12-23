//! Command-line parsing. Spec: `docs/sdk.md` → CLI.

use std::ffi::OsString;

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Run a shell: a directory with `shell.toml`, a manifest path, or an installed `app_id`.
    Run {
        shell: OsString,
    },
    /// Talk to a running shell.
    Ctl(Ctl),
    Help,
    Version,
}

/// `splinter-shell ctl [--app-id ID] [--json] ACTION`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ctl {
    pub app_id: Option<String>,
    pub json: bool,
    pub action: CtlAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CtlAction {
    /// Print the current value of a channel.
    Get { channel: String },
    /// Print one line per event on a channel or `prefix.*` pattern.
    Sub { channel: String },
    /// Send a command and print the reply.
    Cmd {
        channel: String,
        payload: Option<String>,
    },
    /// Reload the shell's config (W0-26).
    Reload,
}

pub const USAGE: &str = "\
usage: splinter-shell [SHELL]
       splinter-shell ctl [--app-id ID] [--json] get CHANNEL
       splinter-shell ctl [--app-id ID] [--json] sub CHANNEL
       splinter-shell ctl [--app-id ID] [--json] cmd CHANNEL [JSON]
       splinter-shell ctl [--app-id ID] reload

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
            return parse_ctl(args).map(Command::Ctl);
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

fn parse_ctl(args: impl Iterator<Item = OsString>) -> Result<Ctl, String> {
    let mut app_id = None;
    let mut json = false;
    let mut words: Vec<String> = Vec::new();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        let arg = arg
            .into_string()
            .map_err(|arg| format!("argument {arg:?} is not valid UTF-8"))?;
        // Options go before the action; once it starts, `--json` and `--app-id` are still
        // accepted but anything after `cmd CHANNEL` is the payload.
        let in_payload = words.first().is_some_and(|w| w == "cmd") && words.len() >= 2;
        if !in_payload {
            match arg.as_str() {
                "--json" => {
                    json = true;
                    continue;
                }
                "--app-id" => {
                    let value = args.next().ok_or("--app-id needs a value")?;
                    app_id = Some(
                        value
                            .into_string()
                            .map_err(|v| format!("app id {v:?} is not valid UTF-8"))?,
                    );
                    continue;
                }
                _ => {
                    if let Some(value) = arg.strip_prefix("--app-id=") {
                        app_id = Some(value.to_owned());
                        continue;
                    }
                }
            }
            if arg.starts_with("--") {
                return Err(format!("unknown ctl option `{arg}`"));
            }
        }
        words.push(arg);
    }
    let mut words = words.into_iter();
    let action = match words.next().as_deref() {
        None => return Err("ctl needs get, sub, cmd or reload".into()),
        Some("get") => CtlAction::Get {
            channel: words.next().ok_or("ctl get needs a channel")?,
        },
        Some("sub") => CtlAction::Sub {
            channel: words.next().ok_or("ctl sub needs a channel")?,
        },
        Some("cmd") => CtlAction::Cmd {
            channel: words.next().ok_or("ctl cmd needs a channel")?,
            payload: words.next(),
        },
        Some("reload") => CtlAction::Reload,
        Some(other) => return Err(format!("unknown ctl action `{other}`")),
    };
    if let Some(extra) = words.next() {
        return Err(format!("unexpected argument `{extra}`"));
    }
    Ok(Ctl {
        app_id,
        json,
        action,
    })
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
        let ctl = |app_id: Option<&str>, json, action| {
            Ok(Command::Ctl(Ctl {
                app_id: app_id.map(str::to_owned),
                json,
                action,
            }))
        };
        let get = CtlAction::Get {
            channel: "system.cpu".into(),
        };
        assert_eq!(
            parse_strs(&["ctl", "get", "system.cpu"]),
            ctl(None, false, get.clone())
        );
        assert_eq!(
            parse_strs(&["ctl", "--app-id", "x", "--json", "get", "system.cpu"]),
            ctl(Some("x"), true, get.clone())
        );
        assert_eq!(
            parse_strs(&["ctl", "--app-id=x", "get", "system.cpu", "--json"]),
            ctl(Some("x"), true, get)
        );
        assert_eq!(
            parse_strs(&["ctl", "cmd", "a.b", r#"{"x":1}"#]),
            ctl(
                None,
                false,
                CtlAction::Cmd {
                    channel: "a.b".into(),
                    payload: Some(r#"{"x":1}"#.into())
                }
            )
        );
        assert_eq!(
            parse_strs(&["ctl", "reload"]),
            ctl(None, false, CtlAction::Reload)
        );
    }

    #[test]
    fn ctl_rejects_bad_usage() {
        assert!(parse_strs(&["ctl"]).is_err());
        assert!(parse_strs(&["ctl", "get"]).is_err());
        assert!(parse_strs(&["ctl", "get", "a", "b"]).is_err());
        assert!(parse_strs(&["ctl", "frob"]).is_err());
        assert!(parse_strs(&["ctl", "--app-id"]).is_err());
        assert!(parse_strs(&["ctl", "--nope", "get", "a"]).is_err());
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
