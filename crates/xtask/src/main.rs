//! Development commands: `cargo xtask ipc-types` and `cargo xtask build-release`.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const RELATIVE_OUTPUT: &str = "packages/sdk/src/ipc-types.ts";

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

fn sync_ipc_types(root: &Path) -> Result<(), String> {
    let rendered = splinter_ipc::types::typescript()
        .map_err(|err| format!("type generation failed: {err}"))?;
    let path = root.join(RELATIVE_OUTPUT);

    let existing = match fs::read_to_string(&path) {
        Ok(contents) => Some(contents),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(format!("failed to read {}: {err}", path.display())),
    };

    if existing.as_deref() == Some(rendered.as_str()) {
        println!("{RELATIVE_OUTPUT} unchanged");
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create {}: {err}", parent.display()))?;
    }
    fs::write(&path, rendered)
        .map_err(|err| format!("failed to write {}: {err}", path.display()))?;
    println!("{RELATIVE_OUTPUT} updated");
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
