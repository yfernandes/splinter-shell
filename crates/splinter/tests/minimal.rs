//! `examples/minimal` end to end without a compositor: its manifest resolves, its bundle runs in
//! an offscreen page, and the bar shows what the broker publishes on `shell.monitors`.
//!
//! `cargo test` reads the committed `dist/`. After changing the example, the SDK or the Svelte
//! package, run `cd examples/minimal && bun run build`; a stale bundle fails the test below.

use std::path::{Path, PathBuf};

use serde_json::json;
use splinter_ipc::broker::Broker;
use splinter_ipc::ui_state::UiState;
use splinter_ui::{Bundle, Headless};

// The binary has no library target, so the config module is compiled into this test as well.
#[allow(dead_code, unused_imports)]
#[path = "../src/config/mod.rs"]
mod config;

/// Folders and files `dist/app.js` is built from, relative to the repository root. Same lists as
/// in `examples/minimal/build.ts`.
const SOURCE_DIRS: [&str; 3] = [
    "packages/sdk/src",
    "packages/svelte/src",
    "examples/minimal/src",
];
const SOURCE_FILES: [&str; 1] = ["examples/minimal/vite.config.ts"];

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/minimal")
}

fn load() -> config::Config {
    let manifest = config::load::load_manifest(&example().join("shell.toml")).expect("manifest");
    manifest.resolve().expect("a valid manifest")
}

fn bundle(config: &config::Config) -> Bundle {
    let read = |path: &str| {
        std::fs::read_to_string(path).unwrap_or_else(|err| {
            panic!("{path}: {err} (run `cd examples/minimal && bun run build`)")
        })
    };
    Bundle {
        js: read(&config.ui),
        css: config.css.iter().map(|path| read(path)).collect(),
    }
}

#[test]
fn the_manifest_loads_with_one_bar() {
    let config = load();
    assert_eq!(config.app_id, "splinter-minimal");
    let names: Vec<_> = config.surfaces.keys().collect();
    assert_eq!(names, ["bar"]);
    assert!(config.surfaces["bar"].enabled);
    assert!(Path::new(&config.ui).is_file(), "{} is missing", config.ui);
}

#[test]
fn the_bar_shows_the_monitors_it_is_published() {
    let config = load();
    let mut broker = Broker::new();
    let mut ui_state = UiState::register(&mut broker).unwrap();
    // Published before the page exists: the store gets the last value on subscribing.
    let monitor = |id: u32, connector: &str, width: u32| json!({ "id": id, "connector": connector, "x": 0, "y": 0, "width": width, "height": 1080, "scale": 1.0 });
    broker
        .publish(
            "shell.monitors",
            json!({ "monitors": [monitor(1, "DP-1", 1920)] }),
        )
        .unwrap();

    let mut page = Headless::new(&bundle(&config), "bar", None, 800, 32).expect("mount");
    let mut settle = |broker: &mut Broker| ui_state.run(broker);
    assert_eq!(page.texts(".title"), ["Splinter"]);
    page.pump(&mut broker, &mut settle);
    assert_eq!(page.texts(".monitor"), ["DP-1 1920x1080"]);

    // A new snapshot replaces the list.
    broker
        .publish(
            "shell.monitors",
            json!({ "monitors": [monitor(1, "DP-1", 1920), monitor(2, "HDMI-A-1", 2560)] }),
        )
        .unwrap();
    page.pump(&mut broker, &mut settle);
    assert_eq!(
        page.texts(".monitor"),
        ["DP-1 1920x1080", "HDMI-A-1 2560x1080"]
    );
}

/// `cargo test` reads the committed `dist/app.js`. Fail loudly instead of testing old sources.
#[test]
fn the_bundle_matches_its_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths: Vec<String> = SOURCE_FILES.iter().map(|path| path.to_string()).collect();
    for dir in SOURCE_DIRS {
        walk(&root.join(dir), dir, &mut paths);
    }
    paths.sort();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for path in &paths {
        for byte in std::fs::read(root.join(path)).unwrap() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    let js = std::fs::read_to_string(example().join("dist/app.js"))
        .expect("dist/app.js (run `cd examples/minimal && bun run build`)");
    assert!(
        js.lines()
            .next()
            .unwrap()
            .ends_with(&format!(" {hash:016x}")),
        "examples/minimal/dist is stale: run `cd examples/minimal && bun run build`"
    );
}

/// Every `.ts` and `.svelte` file under `dir`, as `prefix/…` paths.
fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let path = format!("{prefix}/{name}");
        if entry.file_type().unwrap().is_dir() {
            walk(&entry.path(), &path, out);
        } else if name.ends_with(".ts") || name.ends_with(".svelte") {
            out.push(path);
        }
    }
}
