//! The Lua thread: it makes the VMs, runs the scripts and drops the VMs again, so a VM never
//! leaves it. Everything else talks to it through [`Request`]s.
//!
//! This is the seam for `state.get`, `subscribe` and `command` (W2-07, W2-08): they add variants
//! to [`Request`] and globals next to `config` and `toml`, and the VMs they need are the ones
//! in [`Generations`].

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc;
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use mlua::Value;
use mlua::chunk::ChunkMode;

use super::config;
use super::sandbox::{Failure, Vm};
use crate::config::PartialConfig;
use crate::config::load::LoadError;
use crate::config::paths::LuaLayer;

/// The largest script it will read, in bytes.
const MAX_SCRIPT: u64 = 1 << 20;

/// What the thread is asked to do.
pub enum Request {
    /// Run these files, each in a VM of its own, and answer with what each gave the config. The
    /// new VMs wait for [`Request::Adopt`]; the running ones stay until then.
    Configure(Configure),
    /// The config the last `Configure` produced is the running one: its VMs replace the old ones,
    /// which are dropped here, on this thread.
    Adopt,
    /// The last `Configure` was not used (an error in another layer, or in the merged config).
    /// Its VMs are dropped and the running ones stay.
    Discard,
}

pub struct Configure {
    pub layers: Vec<LuaLayer>,
    /// How long all the scripts together may run.
    pub budget: Duration,
    /// Called on the Lua thread, once, with one result per layer in order.
    pub reply: Box<dyn FnOnce(Vec<LayerResult>) + Send>,
}

/// What a file gave the config, or why it gave nothing.
#[derive(Debug)]
pub struct LayerResult {
    pub layer: LuaLayer,
    /// The error is one line for the log, with the file and line where Lua knew them.
    pub outcome: Result<PartialConfig, String>,
}

/// The thread, as seen from outside.
pub struct Thread {
    pub requests: mpsc::Sender<Request>,
    handle: JoinHandle<()>,
}

impl Thread {
    pub fn spawn() -> io::Result<Self> {
        let (requests, inbox) = mpsc::channel();
        let handle = Builder::new()
            .name("lua".into())
            .spawn(move || run(&inbox))?;
        Ok(Self { requests, handle })
    }

    pub fn into_parts(self) -> (mpsc::Sender<Request>, JoinHandle<()>) {
        (self.requests, self.handle)
    }

    /// Whether the thread has returned.
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }
}

/// The VMs the thread holds.
#[derive(Default)]
pub(super) struct Generations {
    /// Behind the running config.
    pub(super) running: Vec<Vm>,
    /// Made by the last `Configure`, waiting for the answer to whether it is used.
    pub(super) candidate: Option<Vec<Vm>>,
}

impl Generations {
    /// The candidate becomes the running generation; the old one is dropped here.
    pub(super) fn adopt(&mut self) {
        if let Some(candidate) = self.candidate.take() {
            self.running = candidate;
        }
    }
}

fn run(inbox: &mpsc::Receiver<Request>) {
    block_shutdown_signals();
    let mut vms = Generations::default();
    // Ends when the host drops its sender; the VMs are dropped with `vms`, here.
    while let Ok(request) = inbox.recv() {
        match request {
            Request::Configure(Configure {
                layers,
                budget,
                reply,
            }) => {
                vms.candidate = None;
                let attempt = catch_unwind(AssertUnwindSafe(|| configure(&layers, budget)));
                let results = match attempt {
                    Ok((made, results)) => {
                        vms.candidate = Some(made);
                        results
                    }
                    Err(_) => layers
                        .into_iter()
                        .map(|layer| LayerResult {
                            outcome: Err(format!(
                                "{}: the Lua thread panicked",
                                layer.path.display()
                            )),
                            layer,
                        })
                        .collect(),
                };
                reply(results);
            }
            Request::Adopt => vms.adopt(),
            Request::Discard => vms.candidate = None,
        }
    }
}

/// SIGINT, SIGTERM and SIGHUP belong to the main thread's signalfd. A thread that doesn't block
/// them could take one and end the process on the spot.
fn block_shutdown_signals() {
    // SAFETY: `sigemptyset` initializes the set before `sigaddset` and `pthread_sigmask` read it.
    unsafe {
        let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(set.as_mut_ptr());
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::sigaddset(set.as_mut_ptr(), signal);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut());
    }
}

/// Runs each layer's file. The VMs of the ones that worked are returned for the caller to keep.
fn configure(layers: &[LuaLayer], budget: Duration) -> (Vec<Vm>, Vec<LayerResult>) {
    let deadline = Instant::now() + budget;
    let mut vms = Vec::new();
    let mut results = Vec::new();
    for layer in layers {
        let outcome = match evaluate(layer, deadline, budget) {
            Ok((vm, partial)) => {
                vms.push(vm);
                Ok(partial)
            }
            Err(message) => Err(message),
        };
        results.push(LayerResult {
            layer: layer.clone(),
            outcome,
        });
    }
    (vms, results)
}

/// A new VM that has run the layer's file, and what the file gave the config.
pub(super) fn evaluate(
    layer: &LuaLayer,
    deadline: Instant,
    budget: Duration,
) -> Result<(Vm, PartialConfig), String> {
    let path = &layer.path;
    let source = read_script(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let vm = Vm::new(layer).map_err(|err| format!("{}: {err}", path.display()))?;
    // Lua prints the chunk name in its messages, up to 59 bytes of it. The file name is short
    // and `qualify` puts the whole path back.
    let file = path.file_name().map_or_else(
        || "shell.lua".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );

    let ran = vm.with_deadline(deadline, |lua| {
        let function = lua
            .load(source)
            .set_name(format!("@{file}"))
            .set_mode(ChunkMode::Text)
            .into_function()?;
        let returned: Value = function.call(())?;
        Ok(config::collect(lua, &returned))
    });
    let produced = match ran {
        Ok(collected) => collected.map_err(|err| {
            LoadError::Parse {
                path: path.clone(),
                line: err.line,
                column: None,
                message: err.message,
            }
            .to_string()
        })?,
        Err(Failure::TimedOut) => {
            return Err(format!(
                "{}: the script did not finish within {budget:?} and was stopped",
                path.display()
            ));
        }
        Err(Failure::Error(message)) => return Err(qualify(&message, &file, path)),
    };
    let partial = config::into_layer(produced, layer).map_err(|err| err.to_string())?;
    Ok((vm, partial))
}

/// Puts the whole path where Lua put the file name: `shell.lua:12: boom` becomes
/// `/home/me/.config/app/shell.lua:12: boom`, like the errors of a TOML file.
fn qualify(message: &str, file: &str, path: &Path) -> String {
    match message.strip_prefix(file) {
        Some(rest) if rest.starts_with(':') => format!("{}{rest}", path.display()),
        _ => format!("{}: {message}", path.display()),
    }
}

fn read_script(path: &Path) -> io::Result<Vec<u8>> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    if meta.len() > MAX_SCRIPT {
        return Err(io::Error::other("the script is larger than 1 MiB"));
    }
    let mut source = std::fs::read(path)?;
    // `lua` skips a first line that starts with `#`; the loader doesn't. A comment keeps the line
    // numbers.
    if source.first() == Some(&b'#') {
        source[0] = b'-';
        source.insert(0, b'-');
    }
    Ok(source)
}
