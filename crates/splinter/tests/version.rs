use std::fs;
use std::path::{Path, PathBuf};

fn check_versions<P: AsRef<Path>, S: AsRef<str>>(
    expected: &str,
    manifests: &[(P, S)],
) -> Vec<String> {
    let mut problems = Vec::new();

    for (path, raw) in manifests {
        let path_display = path.as_ref().display();
        let value: serde_json::Value = match serde_json::from_str(raw.as_ref()) {
            Ok(value) => value,
            Err(err) => {
                problems.push(format!("{path_display}: invalid JSON: {err}"));
                continue;
            }
        };

        let Some(actual) = value.get("version").and_then(serde_json::Value::as_str) else {
            problems.push(format!("{path_display}: missing string `version` field"));
            continue;
        };

        if actual != expected {
            problems.push(format!(
                "{path_display}: version {actual} does not match workspace version {expected}"
            ));
        }
    }

    problems
}

/// A package asks for another `@splinter-shell` package as a peer with `^<workspace version>`.
/// `npm pack` copies `workspace:*` into the tarball unchanged and npm can't install it, so the
/// manifest holds the real range; this keeps that range moving with the version.
fn check_peer_ranges<P: AsRef<Path>, S: AsRef<str>>(
    expected: &str,
    manifests: &[(P, S)],
) -> Vec<String> {
    let want = format!("^{expected}");
    let mut problems = Vec::new();

    for (path, raw) in manifests {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(raw.as_ref()) else {
            continue; // `check_versions` reports invalid JSON.
        };
        let Some(peers) = value
            .get("peerDependencies")
            .and_then(serde_json::Value::as_object)
        else {
            continue;
        };
        for (name, range) in peers {
            if !name.starts_with("@splinter-shell/") {
                continue;
            }
            let actual = range.as_str().unwrap_or("");
            if actual != want {
                problems.push(format!(
                    "{}: peerDependencies {name} is {actual:?}, expected {want:?}",
                    path.as_ref().display()
                ));
            }
        }
    }

    problems
}

#[test]
fn workspace_package_versions_match_crate() {
    let packages_dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packages"));
    let entries = fs::read_dir(packages_dir)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", packages_dir.display()));

    let mut manifests: Vec<(PathBuf, String)> = Vec::new();
    for entry in entries {
        let entry = entry.unwrap_or_else(|err| {
            panic!("failed to read entry in {}: {err}", packages_dir.display())
        });
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("package.json");
        if !manifest_path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&manifest_path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", manifest_path.display()));
        manifests.push((manifest_path, raw));
    }

    manifests.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        !manifests.is_empty(),
        "no package.json found under {}",
        packages_dir.display()
    );

    let mut problems = check_versions(env!("CARGO_PKG_VERSION"), &manifests);
    problems.extend(check_peer_ranges(env!("CARGO_PKG_VERSION"), &manifests));
    assert!(
        problems.is_empty(),
        "package version mismatch:\n{}",
        problems.join("\n")
    );
}

#[test]
fn check_versions_accepts_matching_version() {
    let problems = check_versions(
        "0.1.0",
        &[("packages/sdk/package.json", r#"{"version": "0.1.0"}"#)],
    );
    assert!(problems.is_empty(), "unexpected problems: {problems:?}");
}

#[test]
fn check_versions_reports_differing_version() {
    let problems = check_versions(
        "0.1.0",
        &[("packages/sdk/package.json", r#"{"version": "0.2.0"}"#)],
    );
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("packages/sdk/package.json"));
    assert!(problems[0].contains("0.2.0"));
    assert!(problems[0].contains("0.1.0"));
}

#[test]
fn check_versions_reports_missing_version() {
    let problems = check_versions(
        "0.1.0",
        &[(
            "packages/sdk/package.json",
            r#"{"name": "@splinter-shell/sdk"}"#,
        )],
    );
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("packages/sdk/package.json"));
}

#[test]
fn check_versions_reports_invalid_json() {
    let problems = check_versions("0.1.0", &[("packages/sdk/package.json", "{not json")]);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("packages/sdk/package.json"));
}

#[test]
fn check_peer_ranges_accepts_caret_of_the_version() {
    let problems = check_peer_ranges(
        "0.1.0",
        &[(
            "packages/svelte/package.json",
            r#"{"peerDependencies": {"@splinter-shell/sdk": "^0.1.0", "svelte": "^5.0.0"}}"#,
        )],
    );
    assert!(problems.is_empty(), "unexpected problems: {problems:?}");
}

#[test]
fn check_peer_ranges_reports_workspace_and_stale_ranges() {
    for range in ["workspace:*", "^0.0.9"] {
        let manifest = format!(r#"{{"peerDependencies": {{"@splinter-shell/sdk": "{range}"}}}}"#);
        let problems = check_peer_ranges("0.1.0", &[("packages/svelte/package.json", manifest)]);
        assert_eq!(problems.len(), 1, "{range}: {problems:?}");
        assert!(problems[0].contains("packages/svelte/package.json"));
        assert!(problems[0].contains(range));
    }
}
