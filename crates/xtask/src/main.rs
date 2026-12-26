//! Development commands: `cargo xtask ipc-types` and `cargo xtask build-release`.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use splinter_ipc::types::{self, Change, DOMAIN_DIR, Files};

const OUTPUT_DIR: &str = "packages/sdk/src";
/// Pinned in `package.json`: another version may lay the files out differently.
const PRETTIER: &str = "node_modules/.bin/prettier";
const PRETTIER_CONFIG: &str = "packages/sdk/.prettierrc.json";

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(subcommand) = args.next() else {
        print_usage();
        return ExitCode::from(2);
    };
    if args.next().is_some() {
        print_usage();
        return ExitCode::from(2);
    }

    match subcommand.as_str() {
        "ipc-types" => match run_ipc_types() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        "build-release" => match run_build_release() {
            Ok(code) => code,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        _ => {
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn print_usage() {
    eprintln!("usage: cargo xtask <ipc-types|build-release>");
}

fn workspace_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            format!(
                "failed to resolve workspace root from CARGO_MANIFEST_DIR ({})",
                env!("CARGO_MANIFEST_DIR")
            )
        })
}

/// Reads the generated files on disk, and whatever else is in their folder.
fn read_ipc_types(src: &Path, generated: &Files) -> Result<Files, String> {
    let failed = |path: &Path, err| format!("failed to read {}: {err}", path.display());
    let mut paths: Vec<String> = generated.keys().cloned().collect();
    let dir = src.join(DOMAIN_DIR);
    match fs::read_dir(&dir) {
        Ok(entries) => {
            for entry in entries {
                let name = entry.map_err(|err| failed(&dir, err))?.file_name();
                if let Some(name) = name.to_str().filter(|name| name.ends_with(".ts")) {
                    paths.push(format!("{DOMAIN_DIR}/{name}"));
                }
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(failed(&dir, err)),
    }

    let mut files = Files::new();
    for relative in paths {
        let path = src.join(&relative);
        match fs::read_to_string(&path) {
            Ok(contents) => {
                files.insert(relative, contents);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(failed(&path, err)),
        }
    }
    Ok(files)
}

/// Formats `files` with Prettier, in a scratch folder so that only finished files reach the SDK.
fn format_ipc_types(root: &Path, files: &Files) -> Result<Files, String> {
    let prettier = root.join(PRETTIER);
    if !prettier.exists() {
        return Err(format!("{PRETTIER} is missing; run `bun install` first"));
    }
    let scratch = env::temp_dir().join(format!("splinter-ipc-types-{}", std::process::id()));
    let failed = |err: io::Error| format!("failed to format in {}: {err}", scratch.display());
    let format = || {
        fs::create_dir_all(scratch.join(DOMAIN_DIR)).map_err(failed)?;
        for (relative, contents) in files {
            fs::write(scratch.join(relative), contents).map_err(failed)?;
        }
        let output = Command::new(&prettier)
            .args(["--write", "--log-level", "warn", "--config"])
            .arg(root.join(PRETTIER_CONFIG))
            .arg(".")
            .current_dir(&scratch)
            .output()
            .map_err(|err| format!("failed to run {PRETTIER}: {err}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("prettier failed: {}", stderr.trim()));
        }
        files
            .keys()
            .map(|relative| {
                let contents = fs::read_to_string(scratch.join(relative)).map_err(failed)?;
                Ok((relative.clone(), contents))
            })
            .collect()
    };
    let formatted = format();
    // A leftover scratch folder does no harm.
    let _ = fs::remove_dir_all(&scratch);
    formatted
}

fn sync_ipc_types(root: &Path) -> Result<(), String> {
    let generated = types::typescript().map_err(|err| format!("type generation failed: {err}"))?;
    let generated = format_ipc_types(root, &generated)?;
    let src = root.join(OUTPUT_DIR);
    let changes = types::changes(&read_ipc_types(&src, &generated)?, &generated);
    if changes.is_empty() {
        println!("{OUTPUT_DIR}: ipc types unchanged");
        return Ok(());
    }

    let dir = src.join(DOMAIN_DIR);
    fs::create_dir_all(&dir).map_err(|err| format!("failed to create {}: {err}", dir.display()))?;
    for change in changes {
        match change {
            Change::Write(relative) => {
                fs::write(src.join(&relative), &generated[&relative])
                    .map_err(|err| format!("failed to write {relative}: {err}"))?;
                println!("{OUTPUT_DIR}/{relative} updated");
            }
            Change::Delete(relative) => {
                fs::remove_file(src.join(&relative))
                    .map_err(|err| format!("failed to delete {relative}: {err}"))?;
                println!("{OUTPUT_DIR}/{relative} deleted");
            }
        }
    }
    Ok(())
}

fn run_ipc_types() -> Result<(), String> {
    let root = workspace_root()?;
    sync_ipc_types(&root)
}

fn cargo_program() -> OsString {
    match env::var_os("CARGO") {
        Some(prog) if !prog.is_empty() => prog,
        _ => OsString::from("cargo"),
    }
}

fn run_build_release() -> Result<ExitCode, String> {
    let root = workspace_root()?;
    sync_ipc_types(&root)?;

    let status = Command::new(cargo_program())
        .args(["build", "--release"])
        .current_dir(&root)
        .status()
        .map_err(|err| format!("failed to invoke cargo build --release: {err}"))?;

    if status.success() {
        return Ok(ExitCode::SUCCESS);
    }

    let code = match status.code() {
        Some(raw) => match u8::try_from(raw) {
            Ok(0) | Err(_) => 1,
            Ok(code) => code,
        },
        None => 1,
    };
    Ok(ExitCode::from(code))
}
