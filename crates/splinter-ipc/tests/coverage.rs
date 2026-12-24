//! Keeps `docs/coverage.md` and the schema registry in step.
//!
//! The page classifies every Caelestia feature as core, shell, plugin, later or dropped. This test
//! reads its tables and fails when a row names a channel that doesn't exist, or when a channel
//! exists that no row mentions. It relies on the registry only, never on which services are built.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use splinter_ipc::schema;

const CLASSES: [&str; 5] = ["core", "shell", "plugin", "later", "dropped"];

/// One row of a table whose header starts with `Feature`.
#[derive(Debug)]
struct Row {
    /// 1-based line in the document, for messages.
    line: usize,
    feature: String,
    class: String,
    /// Raw text of the "Channels or tool" cell.
    channels: String,
    /// Raw text of the last cell.
    reason: String,
}

impl Row {
    fn label(&self) -> String {
        format!("row '{}' (coverage.md line {})", self.feature, self.line)
    }

    /// Every backticked token of the "Channels or tool" cell.
    fn tokens(&self) -> Vec<String> {
        backticked(&self.channels)
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(relative: &str) -> String {
    let path = root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("can't read {}: {err}", path.display()))
}

/// The text between each pair of backticks.
fn backticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// A dotted lower-case name such as `audio.set_volume` or `ui.*`. Tool names, URLs and file names
/// with other characters don't match.
fn looks_like_channel(token: &str) -> bool {
    let mut parts = token.split('.');
    let valid = |part: &str| {
        part == "*"
            || (part.starts_with(|c: char| c.is_ascii_lowercase())
                && part
                    .bytes()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_')))
    };
    let count = parts.clone().count();
    count >= 2 && parts.all(valid)
}

fn parse_rows(document: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut in_feature_table = false;
    for (index, text) in document.lines().enumerate() {
        let line = index + 1;
        if !text.starts_with('|') {
            in_feature_table = false;
            continue;
        }
        let cells: Vec<&str> = text
            .trim()
            .trim_start_matches('|')
            .trim_end_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if cells.first() == Some(&"Feature") {
            assert_eq!(
                cells.len(),
                5,
                "coverage.md line {line}: a Feature table needs 5 columns (Feature, Source, Class, Channels or tool, Reason or reach)"
            );
            in_feature_table = true;
            continue;
        }
        if !in_feature_table || cells.iter().all(|cell| cell.chars().all(|c| c == '-')) {
            continue;
        }
        assert_eq!(
            cells.len(),
            5,
            "coverage.md line {line}: expected 5 cells, found {} (a '|' inside a cell?): {text}",
            cells.len()
        );
        rows.push(Row {
            line,
            feature: cells[0].to_owned(),
            class: cells[2].to_owned(),
            channels: cells[3].to_owned(),
            reason: cells[4].to_owned(),
        });
    }
    rows
}

fn rows() -> Vec<Row> {
    let rows = parse_rows(&read("docs/coverage.md"));
    assert!(!rows.is_empty(), "coverage.md has no Feature table");
    rows
}

/// Every registered event and command name.
fn registry() -> BTreeSet<&'static str> {
    schema::events()
        .map(|spec| spec.channel)
        .chain(schema::commands().map(|spec| spec.channel))
        .collect()
}

#[test]
fn every_row_has_a_known_class() {
    for row in rows() {
        assert!(
            CLASSES.contains(&row.class.as_str()),
            "{} has class '{}', expected one of {CLASSES:?}",
            row.label(),
            row.class
        );
    }
}

#[test]
fn channels_of_core_and_shell_rows_are_registered() {
    let registry = registry();
    for row in rows()
        .iter()
        .filter(|row| row.class == "core" || row.class == "shell")
    {
        let tokens = row.tokens();
        if row.class == "core" {
            assert!(
                !tokens.is_empty(),
                "{} is core but names no channel in backticks",
                row.label()
            );
        }
        for token in tokens {
            assert!(
                registry.contains(token.as_str()),
                "{} names `{token}`, which is not in the registry. Fix the name, or change the class if the channel was never built",
                row.label()
            );
        }
    }
}

#[test]
fn every_registered_channel_is_in_a_core_row() {
    let named: BTreeSet<String> = rows()
        .iter()
        .filter(|row| row.class == "core")
        .flat_map(Row::tokens)
        .collect();
    let missing: Vec<&str> = registry()
        .into_iter()
        .filter(|channel| !named.contains(*channel))
        .collect();
    assert!(
        missing.is_empty(),
        "registered but not in the Channels cell of any core row of docs/coverage.md: {missing:?}. Add each to the row of the feature it serves"
    );
}

#[test]
fn later_and_dropped_rows_name_nothing_that_exists() {
    let registry = registry();
    for row in rows()
        .iter()
        .filter(|row| row.class == "later" || row.class == "dropped")
    {
        for token in row.tokens().into_iter().filter(|t| looks_like_channel(t)) {
            assert!(
                !registry.contains(token.as_str()),
                "{} is {} but `{token}` is registered now. Move the row to core",
                row.label(),
                row.class
            );
        }
    }
}

#[test]
fn plugin_rows_name_a_tool_and_say_whether_it_is_reachable() {
    for row in rows().iter().filter(|row| row.class == "plugin") {
        assert!(
            !row.tokens().is_empty(),
            "{} is a plugin but names no tool or API in backticks",
            row.label()
        );
        assert!(
            row.reason.contains("Reachable today") || row.reason.contains("Missing"),
            "{} must say 'Reachable today' or 'Missing' (what the plugin can reach)",
            row.label()
        );
    }
}

#[test]
fn every_zig_channel_is_mentioned() {
    let document = read("docs/coverage.md");
    let reference = read("docs/reference/zig-shell-ipc.md");
    let mut names: Vec<&str> = reference
        .lines()
        .filter_map(|line| line.strip_prefix("### `")?.strip_suffix('`'))
        .collect();
    assert!(
        names.len() > 50,
        "found only {} headings in zig-shell-ipc.md; did its format change?",
        names.len()
    );
    names.sort_unstable();
    names.dedup();
    let missing: Vec<&str> = names
        .into_iter()
        .filter(|name| !document.contains(&format!("`{name}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "in docs/reference/zig-shell-ipc.md but not in docs/coverage.md: {missing:?}"
    );
}

#[test]
fn parser_reads_a_table() {
    let text = "intro\n| Feature | Source | Class | Channels or tool | Reason or reach |\n| --- | --- | --- | --- | --- |\n| Volume | a | core | `audio.set_volume`, `ui.*` | why |\n\n| Other | table |\n| - | - |\n";
    let rows = parse_rows(text);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tokens(), ["audio.set_volume", "ui.*"]);
    assert_eq!(rows[0].line, 4);
    assert!(looks_like_channel("ui.*"));
    assert!(!looks_like_channel("hyprctl"));
    assert!(!looks_like_channel("api.open-meteo.com"));
}
