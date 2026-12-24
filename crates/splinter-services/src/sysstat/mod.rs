//! CPU, memory and disk use, polled only while someone is subscribed.
//!
//! Channels: `system.cpu`, `system.memory`, `system.disk`. The service runs while any of them is
//! watched and samples all three, as one wake-up is cheaper than three. When nobody watches it has
//! no timer and does nothing.
//!
//! - **CPU and memory** are read from `/proc` through `procfs`, inline: those reads don't block.
//!   Memory is read at once, CPU needs a second sample, so the first value comes [`WARMUP`] after
//!   the first subscriber, then every [`INTERVAL`]. The baseline is taken afresh at each start,
//!   so a percentage never covers the time nobody was watching.
//! - **Disk** is `statvfs` on `/` every [`DISK_INTERVAL`]. That call can hang on a dead network
//!   mount, so it runs through `spawn_blocking` with a timeout, in its own branch so CPU and
//!   memory carry on. A call that hasn't returned is waited for, never started a second time.
//! - A snapshot is published only when it differs from the last one published, and a value that
//!   can't be read is skipped, so the last good one stays. The failure is logged once, and again
//!   only after a read has worked in between.
//!
//! A subscriber that arrives after a pause first gets the last cached snapshots, which can be old.
//! Memory and disk are refreshed at once, CPU after [`WARMUP`].
//!
//! `system.gpu`, `system.temps` and `system.net_usage` are services of their own ([`gpu`],
//! [`temps`], [`net`]): a service watches all its channels together, and a shell that only wants
//! temperatures must not pay for CPU sampling. They share [`Probe`] and [`Metric`] with this one,
//! and the first two [`run_polled`]. `net` has its own loop because its first read is only a
//! baseline, which `run_polled` can't express.
//!
//! Only the mountpoint `/` is reported. The payload carries one disk, so more mountpoints need a
//! schema change first.

use std::cell::RefCell;
use std::future::{self, Future};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use procfs::{Current, CurrentSI};
use serde::Serialize;
use splinter_ipc::schema::system::{SystemCpu, SystemDisk, SystemMemory};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use crate::ctx::{ServiceCtx, ServiceResult};
use crate::runtime::Service;

pub mod cpu;
pub mod gpu;
mod hwmon;
pub mod net;
pub mod temps;

use cpu::CpuSample;

const CPU: &str = "system.cpu";
const MEMORY: &str = "system.memory";
const DISK: &str = "system.disk";

/// Between the CPU baseline and the first percentage. Long enough for a meaningful delta
/// (50 jiffies per core at 100 Hz), short enough that a new subscriber isn't left waiting.
const WARMUP: Duration = Duration::from_millis(500);

/// Between CPU and memory samples.
const INTERVAL: Duration = Duration::from_secs(2);

/// Between disk samples. Capacity changes slowly, so it wakes up less than the rest.
const DISK_INTERVAL: Duration = Duration::from_secs(10);

/// How long one `statvfs` gets before the disk counts as not answering.
const DISK_TIMEOUT: Duration = Duration::from_secs(2);

const MOUNTPOINT: &str = "/";

/// Declares the service: three state channels, polled while watched.
///
/// Unavailable is all zeros. A failed read is not unavailable, it keeps the last value.
pub fn service() -> Service {
    Service::new("sysstat", |ctx, _commands| run(ctx, Procfs::new()))
        .event(CPU, &SystemCpu { percent: 0.0 })
        .event(MEMORY, &unavailable_memory())
        .event(DISK, &unavailable_disk())
}

fn unavailable_memory() -> SystemMemory {
    SystemMemory {
        total_kb: 0,
        available_kb: 0,
        used_kb: 0,
        percent: 0.0,
    }
}

fn unavailable_disk() -> SystemDisk {
    SystemDisk {
        mountpoint: String::new(),
        total_bytes: 0,
        free_bytes: 0,
        used_bytes: 0,
        percent: 0.0,
    }
}

/// Where the numbers come from, so tests can script them.
trait Sources {
    /// Blocks only for a `/proc` read.
    fn cpu(&self) -> Result<CpuSample, String>;
    fn memory(&self) -> Result<SystemMemory, String>;
    /// Must never block the caller, and must return in bounded time.
    async fn disk(&self) -> Result<SystemDisk, String>;
}

async fn run<S: Sources>(ctx: ServiceCtx, sources: S) -> ServiceResult {
    // Kept across pauses: what was published last, and whether a read was already reported.
    let mut state = State::default();
    loop {
        ctx.on_first_subscriber().await?;
        tokio::select! {
            biased; // Don't sample once more after the last unsubscribe.
            unwatched = ctx.on_last_unsubscriber() => unwatched?,
            () = poll_cpu_and_memory(&ctx, &sources, &mut state.cpu, &mut state.memory) => {}
            () = poll_disk(&ctx, &sources, &mut state.disk) => {}
        }
    }
}

#[derive(Default)]
struct State {
    cpu: Metric<SystemCpu>,
    memory: Metric<SystemMemory>,
    disk: Metric<SystemDisk>,
}

async fn poll_cpu_and_memory<S: Sources>(
    ctx: &ServiceCtx,
    sources: &S,
    cpu: &mut Metric<SystemCpu>,
    memory: &mut Metric<SystemMemory>,
) {
    // A new baseline every time the service starts.
    let mut previous = None;
    sample_cpu(ctx, sources, &mut previous, cpu);
    memory.update(ctx, MEMORY, sources.memory().map(Some));
    let mut wait = WARMUP;
    loop {
        sleep(wait).await;
        sample_cpu(ctx, sources, &mut previous, cpu);
        memory.update(ctx, MEMORY, sources.memory().map(Some));
        wait = INTERVAL;
    }
}

fn sample_cpu<S: Sources>(
    ctx: &ServiceCtx,
    sources: &S,
    previous: &mut Option<CpuSample>,
    metric: &mut Metric<SystemCpu>,
) {
    let snapshot = sources.cpu().map(|now| {
        // Nothing to compare with yet on the first sample.
        previous.replace(now).map(|before| SystemCpu {
            percent: round(cpu::percent(before, now)),
        })
    });
    metric.update(ctx, CPU, snapshot);
}

async fn poll_disk<S: Sources>(ctx: &ServiceCtx, sources: &S, metric: &mut Metric<SystemDisk>) {
    loop {
        metric.update(ctx, DISK, sources.disk().await.map(Some));
        sleep(DISK_INTERVAL).await;
    }
}

/// The last snapshot published on a channel, and whether its failure was already logged.
struct Metric<T> {
    last: Option<T>,
    failing: bool,
}

impl<T> Default for Metric<T> {
    fn default() -> Self {
        Self {
            last: None,
            failing: false,
        }
    }
}

impl<T: Serialize + PartialEq> Metric<T> {
    /// Publishes `snapshot` if it differs from the last one. `Ok(None)` means there is nothing to
    /// say yet, which is not a failure.
    fn update(&mut self, ctx: &ServiceCtx, channel: &str, snapshot: Result<Option<T>, String>) {
        match snapshot {
            Ok(snapshot) => {
                if self.worked() {
                    tracing::info!("{channel}: reading works again");
                }
                if let Some(snapshot) = snapshot
                    && self.last.as_ref() != Some(&snapshot)
                {
                    ctx.publish(channel, &snapshot);
                    self.last = Some(snapshot);
                }
            }
            Err(error) => {
                if self.failed() {
                    tracing::warn!("{channel}: {error}; keeping the last value");
                }
            }
        }
    }

    /// Notes a failed read. Returns whether it is the first since one worked, so worth logging.
    fn failed(&mut self) -> bool {
        !std::mem::replace(&mut self.failing, true)
    }

    /// Notes a good read. Returns whether it ends a failure.
    fn worked(&mut self) -> bool {
        std::mem::take(&mut self.failing)
    }
}

/// One decimal, so a percentage that wobbles in the noise doesn't publish on every tick.
fn round(percent: f64) -> f64 {
    (percent * 10.0).round() / 10.0
}

fn memory_snapshot(total_kb: u64, available_kb: u64) -> SystemMemory {
    let available_kb = available_kb.min(total_kb);
    let used_kb = total_kb - available_kb;
    SystemMemory {
        total_kb: saturate(total_kb),
        available_kb: saturate(available_kb),
        used_kb: saturate(used_kb),
        percent: percent_of(used_kb, total_kb),
    }
}

/// `free` is what an ordinary user can still use, as `df` shows it, so `used` includes the blocks
/// reserved for root.
fn disk_snapshot(mountpoint: &str, total_bytes: u64, free_bytes: u64) -> SystemDisk {
    let free_bytes = free_bytes.min(total_bytes);
    let used_bytes = total_bytes - free_bytes;
    SystemDisk {
        mountpoint: mountpoint.to_owned(),
        total_bytes: saturate(total_bytes),
        free_bytes: saturate(free_bytes),
        used_bytes: saturate(used_bytes),
        percent: percent_of(used_bytes, total_bytes),
    }
}

fn percent_of(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        round(part as f64 / whole as f64 * 100.0)
    }
}

/// The payloads use `i64`, which holds 8 EiB.
fn saturate(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Something a polling service reads one snapshot from, so tests can script it.
trait Reading<T> {
    /// Must never block the caller, and must return in bounded time.
    async fn sample(&self) -> Result<T, String>;
}

type Read<T> = Arc<dyn Fn() -> Result<T, String> + Send + Sync>;

/// Runs a blocking read without blocking the caller or piling up threads behind a hang.
///
/// For reads that can stall on dead hardware: a network mount, a drive in a deep sleep state.
struct Probe<T> {
    read: Read<T>,
    /// What is being read, for the message when it doesn't answer.
    what: String,
    /// How long one read gets before the source counts as not answering.
    limit: Duration,
    /// A read that hasn't returned yet. Kept between calls, and when a call is cancelled.
    pending: RefCell<Option<JoinHandle<Result<T, String>>>>,
}

impl<T: Send + 'static> Probe<T> {
    fn new(read: Read<T>, what: &str, limit: Duration) -> Self {
        Self {
            read,
            what: what.to_owned(),
            limit,
            pending: RefCell::new(None),
        }
    }

    async fn read(&self) -> Result<T, String> {
        if self.pending.borrow().is_none() {
            let read = Arc::clone(&self.read);
            *self.pending.borrow_mut() = Some(tokio::task::spawn_blocking(move || read()));
        }
        // Polls the stored handle without holding the borrow across a wait. A timeout drops this
        // future, not the read.
        let finished = future::poll_fn(|cx| {
            let mut pending = self.pending.borrow_mut();
            let handle = pending.as_mut().expect("set above");
            Pin::new(handle).poll(cx)
        });
        match timeout(self.limit, finished).await {
            Ok(joined) => {
                *self.pending.borrow_mut() = None;
                joined.map_err(|err| format!("{} read failed: {err}", self.what))?
            }
            Err(_) => Err(format!(
                "{} did not answer within {}s",
                self.what,
                self.limit.as_secs()
            )),
        }
    }
}

impl<T: Send + 'static> Reading<T> for Probe<T> {
    async fn sample(&self) -> Result<T, String> {
        self.read().await
    }
}

/// Runs one channel of its own service: a sample at once when it gets a subscriber, then one
/// every `interval`, and nothing at all while it has none.
///
/// A service watches all of its channels together, so a channel that must not wake the others
/// (or be woken by them) is a service by itself, as `gpu` and `temps` are.
async fn run_polled<T, R>(
    ctx: ServiceCtx,
    channel: &str,
    interval: Duration,
    source: R,
) -> ServiceResult
where
    T: Serialize + PartialEq,
    R: Reading<T>,
{
    // Kept across pauses, so a resubscribe doesn't republish what is already cached.
    let mut metric = Metric::<T>::default();
    loop {
        ctx.on_first_subscriber().await?;
        tokio::select! {
            biased; // Don't sample once more after the last unsubscribe.
            unwatched = ctx.on_last_unsubscriber() => unwatched?,
            () = poll(&ctx, channel, interval, &source, &mut metric) => {}
        }
    }
}

async fn poll<T, R>(
    ctx: &ServiceCtx,
    channel: &str,
    interval: Duration,
    source: &R,
    metric: &mut Metric<T>,
) where
    T: Serialize + PartialEq,
    R: Reading<T>,
{
    loop {
        metric.update(ctx, channel, source.sample().await.map(Some));
        sleep(interval).await;
    }
}

fn read_disk(mountpoint: &str) -> Result<SystemDisk, String> {
    let stat = rustix::fs::statvfs(mountpoint).map_err(|err| format!("statvfs: {err}"))?;
    // Some filesystems leave the fragment size at 0.
    let unit = if stat.f_frsize == 0 {
        stat.f_bsize
    } else {
        stat.f_frsize
    };
    Ok(disk_snapshot(
        mountpoint,
        stat.f_blocks.saturating_mul(unit),
        stat.f_bavail.saturating_mul(unit),
    ))
}

struct Procfs {
    disk: Probe<SystemDisk>,
}

impl Procfs {
    fn new() -> Self {
        Self {
            disk: Probe::new(Arc::new(|| read_disk(MOUNTPOINT)), MOUNTPOINT, DISK_TIMEOUT),
        }
    }
}

impl Sources for Procfs {
    fn cpu(&self) -> Result<CpuSample, String> {
        procfs::KernelStats::current()
            .map(|stats| CpuSample::from(&stats.total))
            .map_err(|err| format!("/proc/stat: {err}"))
    }

    fn memory(&self) -> Result<SystemMemory, String> {
        let info = procfs::Meminfo::current().map_err(|err| format!("/proc/meminfo: {err}"))?;
        // procfs reports bytes. Kernels before 3.14 have no MemAvailable.
        let available = info
            .mem_available
            .unwrap_or(info.mem_free + info.buffers + info.cached);
        Ok(memory_snapshot(info.mem_total / 1024, available / 1024))
    }

    async fn disk(&self) -> Result<SystemDisk, String> {
        self.disk.read().await
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
    use std::sync::mpsc;

    use serde_json::Value;

    use super::*;
    use crate::runtime::testing::{self, Harness};

    /// Scripted sources. Each CPU read moves the counters on by one step.
    #[derive(Default)]
    struct Script {
        cpu_total: AtomicU64,
        cpu_idle: AtomicU64,
        cpu_busy_step: AtomicU64,
        cpu_idle_step: AtomicU64,
        cpu_fails: AtomicBool,
        cpu_reads: AtomicU32,
        available_kb: AtomicU64,
        memory_reads: AtomicU32,
        disk_free: AtomicU64,
        disk_reads: AtomicU32,
    }

    impl Script {
        /// 25% busy, 8 GiB of 16 GiB memory available, 250 of 500 GB free.
        fn new() -> Arc<Self> {
            let script = Self::default();
            script.cpu_busy_step.store(25, Relaxed);
            script.cpu_idle_step.store(75, Relaxed);
            script.available_kb.store(8 << 20, Relaxed);
            script.disk_free.store(250_000_000_000, Relaxed);
            Arc::new(script)
        }

        fn reads(&self) -> [u32; 3] {
            [
                self.cpu_reads.load(Relaxed),
                self.memory_reads.load(Relaxed),
                self.disk_reads.load(Relaxed),
            ]
        }
    }

    impl Sources for Arc<Script> {
        fn cpu(&self) -> Result<CpuSample, String> {
            self.cpu_reads.fetch_add(1, Relaxed);
            if self.cpu_fails.load(Relaxed) {
                return Err("no /proc/stat".to_owned());
            }
            let busy = self.cpu_busy_step.load(Relaxed);
            let idle = self.cpu_idle_step.load(Relaxed);
            Ok(CpuSample {
                total: self.cpu_total.fetch_add(busy + idle, Relaxed) + busy + idle,
                idle: self.cpu_idle.fetch_add(idle, Relaxed) + idle,
            })
        }

        fn memory(&self) -> Result<SystemMemory, String> {
            self.memory_reads.fetch_add(1, Relaxed);
            Ok(memory_snapshot(16 << 20, self.available_kb.load(Relaxed)))
        }

        async fn disk(&self) -> Result<SystemDisk, String> {
            self.disk_reads.fetch_add(1, Relaxed);
            Ok(disk_snapshot(
                MOUNTPOINT,
                500_000_000_000,
                self.disk_free.load(Relaxed),
            ))
        }
    }

    fn scripted(script: &Arc<Script>) -> Service {
        let script = Arc::clone(script);
        Service::new("sysstat", move |ctx, _commands| {
            run(ctx, Arc::clone(&script))
        })
        .event(CPU, &SystemCpu { percent: 0.0 })
        .event(MEMORY, &unavailable_memory())
        .event(DISK, &unavailable_disk())
    }

    /// The payloads received on `channel` since the last call, for every channel kept in `rest`.
    fn events(h: &mut Harness, channel: &str, rest: &mut Vec<(String, Value)>) -> Vec<Value> {
        rest.extend(h.received().into_iter().map(|envelope| {
            (
                envelope.channel.clone().unwrap_or_default(),
                envelope.payload,
            )
        }));
        let (mine, others) = std::mem::take(rest)
            .into_iter()
            .partition(|(name, _)| name == channel);
        *rest = others;
        mine.into_iter().map(|(_, payload)| payload).collect()
    }

    fn percents(values: &[Value]) -> Vec<f64> {
        values
            .iter()
            .map(|value| value["percent"].as_f64().unwrap())
            .collect()
    }

    const GRACE: Duration = Duration::from_secs(1);

    #[test]
    fn runs_only_while_watched_and_stops_with_the_last_subscriber() {
        testing::run(async |mut h: Harness| {
            let script = Script::new();
            h.register(scripted(&script));
            h.settle().await;
            h.advance(Duration::from_secs(3600)).await;
            assert_eq!(
                script.reads(),
                [0, 0, 0],
                "nothing reads before anyone watches"
            );

            h.subscribe(CPU);
            h.subscribe(DISK);
            h.settle().await;
            // The baseline, memory and disk at once.
            assert_eq!(script.reads(), [1, 1, 1]);
            h.advance(WARMUP).await;
            assert_eq!(script.reads(), [2, 2, 1]);
            h.advance(INTERVAL).await;
            assert_eq!(script.reads(), [3, 3, 1]);
            h.advance(DISK_INTERVAL).await;
            assert_eq!(script.reads()[2], 2);

            // One of two still watching: carries on.
            h.unsubscribe(CPU);
            let before = script.reads();
            h.advance(INTERVAL).await;
            assert!(script.reads()[0] > before[0]);

            h.unsubscribe(DISK);
            h.settle().await;
            let stopped = script.reads();
            h.advance(Duration::from_secs(3600)).await;
            assert_eq!(script.reads(), stopped, "no wake-ups once unwatched");
            assert!(h.stop(GRACE).await.0);
        });
    }

    #[test]
    fn publishes_whole_snapshots_and_only_when_they_change() {
        testing::run(async |mut h: Harness| {
            let script = Script::new();
            let mut rest = Vec::new();
            h.register(scripted(&script));
            h.subscribe(CPU);
            h.subscribe(MEMORY);
            h.subscribe(DISK);
            h.settle().await;

            // Memory and disk at once, CPU once it has two samples.
            let memory = events(&mut h, MEMORY, &mut rest);
            assert_eq!(
                memory,
                [serde_json::json!({
                    "total_kb": 16_777_216, "available_kb": 8_388_608,
                    "used_kb": 8_388_608, "percent": 50.0
                })]
            );
            assert_eq!(events(&mut h, DISK, &mut rest).len(), 1);
            assert!(events(&mut h, CPU, &mut rest).is_empty());
            h.advance(WARMUP).await;
            assert_eq!(percents(&events(&mut h, CPU, &mut rest)), [25.0]);

            // A minute of identical readings publishes nothing.
            h.advance(Duration::from_secs(60)).await;
            assert!(script.reads().iter().all(|&reads| reads > 1));
            assert!(events(&mut h, CPU, &mut rest).is_empty());
            assert!(events(&mut h, MEMORY, &mut rest).is_empty());
            assert!(events(&mut h, DISK, &mut rest).is_empty());

            // A change does.
            script.available_kb.store(4 << 20, Relaxed);
            script.cpu_busy_step.store(50, Relaxed);
            script.cpu_idle_step.store(50, Relaxed);
            h.advance(INTERVAL).await;
            assert_eq!(percents(&events(&mut h, MEMORY, &mut rest)), [75.0]);
            assert_eq!(percents(&events(&mut h, CPU, &mut rest)), [50.0]);
            assert!(events(&mut h, DISK, &mut rest).is_empty());
            assert!(h.stop(GRACE).await.0);
        });
    }

    #[test]
    fn a_new_subscriber_after_a_pause_gets_a_percentage_of_now_not_of_the_pause() {
        testing::run(async |mut h: Harness| {
            let script = Script::new();
            let mut rest = Vec::new();
            h.register(scripted(&script));
            h.subscribe(CPU);
            h.settle().await;
            h.advance(WARMUP).await;
            assert_eq!(percents(&events(&mut h, CPU, &mut rest)), [25.0]);
            h.unsubscribe(CPU);
            h.settle().await;

            // While nobody watched, the machine was 100% busy for a long time.
            script.cpu_total.fetch_add(10_000_000, Relaxed);
            h.advance(Duration::from_secs(600)).await;
            // Back to the normal 25% when somebody looks again.
            script.cpu_busy_step.store(10, Relaxed);
            script.cpu_idle_step.store(90, Relaxed);

            h.subscribe(CPU);
            h.settle().await;
            // What the subscriber gets at once is the cached value from before the pause.
            assert_eq!(percents(&events(&mut h, CPU, &mut rest)), [25.0]);
            h.advance(WARMUP).await;
            assert_eq!(percents(&events(&mut h, CPU, &mut rest)), [10.0]);
            assert!(h.stop(GRACE).await.0);
        });
    }

    #[test]
    fn one_failing_metric_does_not_take_down_the_others() {
        testing::run(async |mut h: Harness| {
            let script = Script::new();
            let mut rest = Vec::new();
            script.cpu_fails.store(true, Relaxed);
            h.register(scripted(&script));
            h.subscribe(CPU);
            h.subscribe(MEMORY);
            h.subscribe(DISK);
            h.settle().await;
            h.advance(Duration::from_secs(30)).await;
            assert!(events(&mut h, CPU, &mut rest).is_empty());
            assert_eq!(events(&mut h, MEMORY, &mut rest).len(), 1);
            assert_eq!(events(&mut h, DISK, &mut rest).len(), 1);

            // It recovers by itself. The first sample after it is a baseline.
            script.cpu_fails.store(false, Relaxed);
            h.advance(INTERVAL).await;
            assert!(events(&mut h, CPU, &mut rest).is_empty());
            h.advance(INTERVAL).await;
            assert_eq!(percents(&events(&mut h, CPU, &mut rest)), [25.0]);
            assert!(h.stop(GRACE).await.0);
        });
    }

    #[test]
    fn a_failure_is_logged_once_until_a_read_works_again() {
        let mut metric = Metric::<SystemCpu>::default();
        assert!(metric.failed());
        assert!(!metric.failed());
        assert!(!metric.failed());
        assert!(metric.worked());
        assert!(!metric.worked());
        assert!(metric.failed());
    }

    /// Waits in real time, up to 10 seconds, for something a blocking thread does.
    fn wait_real(done: impl Fn() -> bool) {
        let give_up = std::time::Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(
                std::time::Instant::now() < give_up,
                "the thread never got there"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_disk_that_does_not_answer_is_waited_for_not_asked_again() {
        testing::run(async |h: Harness| {
            let (release, blocked) = mpsc::channel::<()>();
            let blocked = std::sync::Mutex::new(blocked);
            let started = Arc::new(AtomicU32::new(0));
            let probe = Rc::new(Probe::new(
                {
                    let started = Arc::clone(&started);
                    Arc::new(move || {
                        started.fetch_add(1, Relaxed);
                        blocked
                            .lock()
                            .unwrap()
                            .recv()
                            .map_err(|err| err.to_string())?;
                        Ok(disk_snapshot("/", 100, 40))
                    })
                },
                "/",
                DISK_TIMEOUT,
            ));

            let first = tokio::task::spawn_local({
                let probe = Rc::clone(&probe);
                async move { probe.read().await }
            });
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
            tokio::time::advance(DISK_TIMEOUT + Duration::from_millis(1)).await;
            assert!(first.await.unwrap().unwrap_err().contains("did not answer"));

            // The next ask joins the same read.
            let second = tokio::task::spawn_local({
                let probe = Rc::clone(&probe);
                async move { probe.read().await }
            });
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
            tokio::time::advance(DISK_TIMEOUT + Duration::from_millis(1)).await;
            assert!(second.await.unwrap().is_err());
            // The blocking thread runs in real time, outside the paused clock, so on a loaded
            // machine it may not have started yet. Wait for it instead of assuming.
            wait_real(|| started.load(Relaxed) == 1);
            assert_eq!(started.load(Relaxed), 1);

            release.send(()).unwrap();
            // Same for finishing: a paused clock jumps ahead whenever the runtime is idle, which
            // it is while the thread works, so a read started now could time out at once.
            wait_real(|| {
                probe
                    .pending
                    .borrow()
                    .as_ref()
                    .is_some_and(|handle| handle.is_finished())
            });
            let third = probe.read().await.unwrap();
            assert_eq!((third.used_bytes, third.free_bytes), (60, 40));
            assert_eq!(started.load(Relaxed), 1);
            drop(h);
        });
    }

    #[test]
    fn memory_and_disk_maths() {
        let memory = memory_snapshot(16_000, 4_000);
        assert_eq!(
            (memory.used_kb, memory.available_kb, memory.percent),
            (12_000, 4_000, 75.0)
        );
        // Available can't exceed the total.
        assert_eq!(memory_snapshot(100, 200).used_kb, 0);
        assert!(memory_snapshot(0, 0).percent.abs() < f64::EPSILON);

        let disk = disk_snapshot("/", 1000, 250);
        assert_eq!(
            (disk.used_bytes, disk.free_bytes, disk.percent),
            (750, 250, 75.0)
        );
        assert!(disk_snapshot("/", 0, 0).percent.abs() < f64::EPSILON);
        assert_eq!(saturate(u64::MAX), i64::MAX);
    }

    #[test]
    fn the_real_sources_read_this_machine() {
        let procfs = Procfs::new();
        let first = procfs.cpu().unwrap();
        assert!(first.total >= first.idle && first.total > 0);
        let memory = procfs.memory().unwrap();
        assert!(memory.total_kb > 0 && memory.used_kb <= memory.total_kb);
        let disk = read_disk("/").unwrap();
        assert!(disk.total_bytes > 0 && disk.used_bytes + disk.free_bytes == disk.total_bytes);
        assert!(read_disk("/nonexistent-mountpoint").is_err());
    }
}
