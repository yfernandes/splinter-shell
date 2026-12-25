//! Parser for Hyprland socket2 event lines.

use std::fmt;

use super::types::{Event, id_from_name};

/// Error returned when parsing a Hyprland socket2 line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// The line did not contain the `>>` delimiter.
    MissingDelimiter,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDelimiter => f.write_str("missing '>>' delimiter in socket2 line"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Splits a socket2 line on `>>` after stripping trailing `\r` and `\n`.
pub fn split_line(line: &str) -> Result<(&str, &str), ParseError> {
    let stripped = line.trim_end_matches(['\r', '\n']);
    stripped
        .split_once(">>")
        .ok_or(ParseError::MissingDelimiter)
}

/// Splits `data` into `N` comma-separated fields; the last field absorbs any remaining commas.
pub fn split_args<const N: usize>(data: &str) -> [&str; N] {
    let mut rest = data;
    std::array::from_fn(|idx| {
        if idx + 1 == N {
            let tail = rest;
            rest = "";
            tail
        } else if let Some((head, tail)) = rest.split_once(',') {
            rest = tail;
            head
        } else {
            let head = rest;
            rest = "";
            head
        }
    })
}

/// Parses a raw socket2 line into a typed [`Event`].
pub fn parse_line(line: &str) -> Result<Event, ParseError> {
    let (name, data) = split_line(line)?;

    let event = match name {
        "workspace" => Event::Workspace {
            name: data.to_owned(),
        },
        "focusedmon" => {
            let [monitor, workspace] = split_args::<2>(data);
            Event::FocusedMon {
                monitor: monitor.to_owned(),
                workspace: workspace.to_owned(),
            }
        }
        "activewindow" => {
            let [class, title] = split_args::<2>(data);
            Event::ActiveWindow {
                class: class.to_owned(),
                title: title.to_owned(),
            }
        }
        "openwindow" => {
            let [address, workspace, class, title] = split_args::<4>(data);
            Event::OpenWindow {
                address: address.to_owned(),
                workspace: workspace.to_owned(),
                class: class.to_owned(),
                title: title.to_owned(),
            }
        }
        "closewindow" => Event::CloseWindow {
            address: data.to_owned(),
        },
        "createworkspace" => Event::CreateWorkspace {
            name: data.to_owned(),
        },
        "createworkspacev2" => {
            // `name,name` since 0.57, where a workspace without a number has its name as its id. A
            // name can contain commas, so compare the halves instead of splitting at the first.
            let (id, name) = match data.split_at_checked(data.len() / 2) {
                Some((id, rest)) if rest.strip_prefix(',') == Some(id) => (id, id),
                _ => data.split_once(',').unwrap_or((data, "")),
            };
            match id.parse() {
                Ok(id) => Event::CreateWorkspaceV2 {
                    id,
                    name: name.to_owned(),
                },
                Err(_) if id == name && !name.is_empty() => Event::CreateWorkspaceV2 {
                    id: id_from_name(name),
                    name: name.to_owned(),
                },
                Err(_) => Event::Unknown,
            }
        }
        "movewindow" => {
            let [address, workspace] = split_args::<2>(data);
            Event::MoveWindow {
                address: address.to_owned(),
                workspace: workspace.to_owned(),
            }
        }
        "destroyworkspace" => Event::DestroyWorkspace {
            name: data.to_owned(),
        },
        "monitoradded" => Event::MonitorAdded {
            name: data.to_owned(),
        },
        "monitoraddedv2" => {
            let [id, name, _description] = split_args::<3>(data);
            match id.parse() {
                Ok(id) => Event::MonitorAddedV2 {
                    id,
                    name: name.to_owned(),
                },
                Err(_) => Event::Unknown,
            }
        }
        "monitorremoved" => Event::MonitorRemoved {
            name: data.to_owned(),
        },
        _ => Event::Unknown,
    };

    Ok(event)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_created_workspace_without_a_number_gets_its_id_from_the_name() {
        for name in ["meeting", "special:magic", "a,b", "5,x"] {
            assert_eq!(
                parse_line(&format!("createworkspacev2>>{name},{name}")),
                Ok(Event::CreateWorkspaceV2 {
                    id: super::super::types::id_from_name(name),
                    name: name.to_owned(),
                })
            );
        }
        // A number, with its default name and with one from the config.
        for (data, id, name) in [("2,2", 2, "2"), ("3,web", 3, "web"), ("4,", 4, "")] {
            assert_eq!(
                parse_line(&format!("createworkspacev2>>{data}")),
                Ok(Event::CreateWorkspaceV2 {
                    id,
                    name: name.to_owned(),
                })
            );
        }
        assert_eq!(parse_line("createworkspacev2>>junk"), Ok(Event::Unknown));
    }

    #[test]
    fn split_line_splits_on_delimiter_and_strips_trailing_newline() {
        let (name, data) = split_line("workspace>>1\n").unwrap();
        assert_eq!(name, "workspace");
        assert_eq!(data, "1");
    }

    #[test]
    fn split_line_strips_crlf_line_endings() {
        let (_, data) = split_line("workspace>>main\r\n").unwrap();
        assert_eq!(data, "main");
    }

    #[test]
    fn split_line_returns_error_on_missing_delimiter() {
        assert_eq!(
            split_line("invalid line\n"),
            Err(ParseError::MissingDelimiter)
        );
    }

    #[test]
    fn split_args_last_field_absorbs_commas() {
        let args = split_args::<4>("abc123,main,kitty,tmux: my session, here");
        assert_eq!(args, ["abc123", "main", "kitty", "tmux: my session, here"]);
    }

    #[test]
    fn split_args_pads_with_empty_strings_when_data_has_fewer_fields_than_max() {
        let args = split_args::<4>("a,b");
        assert_eq!(args, ["a", "b", "", ""]);
    }

    #[test]
    fn parse_line_workspace() {
        assert_eq!(
            parse_line("workspace>>2\n"),
            Ok(Event::Workspace {
                name: "2".to_owned(),
            })
        );
    }

    #[test]
    fn parse_line_focusedmon() {
        assert_eq!(
            parse_line("focusedmon>>DP-1,2\n"),
            Ok(Event::FocusedMon {
                monitor: "DP-1".to_owned(),
                workspace: "2".to_owned(),
            })
        );
    }

    #[test]
    fn parse_line_activewindow_with_comma_in_title() {
        assert_eq!(
            parse_line("activewindow>>kitty,tmux: session, notes\n"),
            Ok(Event::ActiveWindow {
                class: "kitty".to_owned(),
                title: "tmux: session, notes".to_owned(),
            })
        );
    }

    #[test]
    fn parse_line_openwindow_with_comma_containing_title() {
        assert_eq!(
            parse_line("openwindow>>0xdeadbeef,main,firefox,GitHub: Issues, PRs\n"),
            Ok(Event::OpenWindow {
                address: "0xdeadbeef".to_owned(),
                workspace: "main".to_owned(),
                class: "firefox".to_owned(),
                title: "GitHub: Issues, PRs".to_owned(),
            })
        );
    }

    #[test]
    fn parse_line_closewindow() {
        assert_eq!(
            parse_line("closewindow>>0xdeadbeef\n"),
            Ok(Event::CloseWindow {
                address: "0xdeadbeef".to_owned(),
            })
        );
    }

    #[test]
    fn parse_line_createworkspace_and_destroyworkspace() {
        assert_eq!(
            parse_line("createworkspace>>3\n"),
            Ok(Event::CreateWorkspace {
                name: "3".to_owned(),
            })
        );
        assert_eq!(
            parse_line("destroyworkspace>>3\n"),
            Ok(Event::DestroyWorkspace {
                name: "3".to_owned(),
            })
        );
    }

    #[test]
    fn parse_line_monitoradded_and_monitorremoved() {
        assert_eq!(
            parse_line("monitoradded>>HDMI-A-1\n"),
            Ok(Event::MonitorAdded {
                name: "HDMI-A-1".to_owned(),
            })
        );
        assert_eq!(
            parse_line("monitorremoved>>HDMI-A-1\n"),
            Ok(Event::MonitorRemoved {
                name: "HDMI-A-1".to_owned(),
            })
        );
    }

    #[test]
    fn parse_line_unknown_events_return_unknown() {
        assert_eq!(parse_line("someunknownevent>>data\n"), Ok(Event::Unknown));
    }

    #[test]
    fn parses_v2_creation_events_and_window_moves() {
        assert_eq!(
            parse_line("createworkspacev2>>3,3\n").unwrap(),
            Event::CreateWorkspaceV2 {
                id: 3,
                name: "3".to_owned()
            }
        );
        assert_eq!(
            parse_line("monitoraddedv2>>2,DP-2,Dell, Inc. U2720Q\n").unwrap(),
            Event::MonitorAddedV2 {
                id: 2,
                name: "DP-2".to_owned()
            }
        );
        assert_eq!(
            parse_line("movewindow>>5678,web, mail\n").unwrap(),
            Event::MoveWindow {
                address: "5678".to_owned(),
                workspace: "web, mail".to_owned()
            }
        );
        assert_eq!(
            parse_line("createworkspacev2>>x,3\n").unwrap(),
            Event::Unknown
        );
    }
}
