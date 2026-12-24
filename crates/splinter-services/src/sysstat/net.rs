//! `system.net_usage`: download and upload rates and totals of the physical network interfaces,
//! polled only while subscribed.
//!
//! Counters come from `/proc/net/dev` through `procfs`. A rate is the difference between two
//! reads divided by the time between them, so the first read after a subscription only sets the
//! baseline and publishes nothing; the first snapshot comes with the second read, as the payload
//! documents. The baseline is dropped whenever the last subscriber leaves, so a rate never
//! covers time nobody was watching and an old read is never compared with a new one.
//!
//! A subscriber that arrives after a pause first gets the last cached snapshot, which can be old
//! (its rates are from before the pause); the first fresh one follows two samples later.
//!
//! # Which interfaces count
//!
//! An interface is listed when `/sys/class/net/<name>/device` exists: the kernel gives that link
//! to interfaces backed by hardware (PCI, USB, SDIO, virtio) and not to the ones the kernel makes
//! in software (`lo`, bridges, bonds, VLANs, `veth`, `tun`/`tap`, `wireguard`, `docker0`). That
//! is decided by the kernel, so there is no list of names to keep up to date, and a VPN or a
//! container network is not counted on top of the real traffic that carries it. Consequences:
//!
//! - USB tethering and USB Ethernet dongles are physical (a USB device is behind them): counted.
//! - A bond or team is virtual, its slaves are physical: the traffic is counted once, per slave.
//! - Wi-Fi P2P and other virtual interfaces made on top of a radio are only counted if the
//!   kernel gives them a `device` link, so traffic that goes through one may be missing.
//! - A VM's `virtio` NIC is physical, a host-side `tap` is not.
//!
//! The check is made at every sample, so an interface that is re-created as another kind is
//! followed. A machine with none gets an empty list and zero totals, without any log line.
//!
//! # Clock
//!
//! Reads are timestamped with `CLOCK_BOOTTIME`, which keeps counting while the machine is
//! suspended, unlike `Instant`. The counters keep the traffic of the whole interval too (a
//! wake-up packet, the burst on resume), so time and bytes agree and a resume can't show a
//! spike. The cost is that a read right after a resume averages over the sleep, giving a rate
//! near zero for one window.
//!
//! # Resets
//!
//! A counter that went backwards (driver reload, interface re-created under the same name) or an
//! interface that wasn't in the previous read has rate 0 for that window, never a negative or a
//! huge one. Its total is whatever the kernel reports now.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use procfs::FromRead;
use procfs::net::InterfaceDeviceStatus;
use splinter_ipc::schema::system::{SystemNetInterface, SystemNetUsage};
use tokio::time::sleep;

use super::{Metric, Probe, Reading, saturate};
use crate::ctx::{ServiceCtx, ServiceResult};
use crate::runtime::Service;

const NET_USAGE: &str = "system.net_usage";

/// Between samples. A rate over less than a second is mostly noise from packet bursts.
const INTERVAL: Duration = Duration::from_secs(2);

/// Reading `/proc/net/dev` is fast. This only guards against a stuck kernel call.
const LIMIT: Duration = Duration::from_secs(3);

/// Declares the service. Unavailable is no interfaces.
pub fn service() -> Service {
    Service::new("sysstat-net", |ctx, _commands| {
        let reader = Arc::new(Reader::new("/".into(), Arc::new(boottime)));
        run(ctx, move || {
            // A fresh probe per subscription, so a read left over from before a pause can't
            // become the baseline.
            let reader = Arc::clone(&reader);
            Probe::new(Arc::new(move || reader.read()), "/proc/net/dev", LIMIT)
        })
    })
    .event(NET_USAGE, &empty())
}

fn empty() -> SystemNetUsage {
    usage(&Counters::default(), &Counters::default())
}

/// Time since boot including suspend.
fn boottime() -> Result<Duration, String> {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a valid, writable `timespec` that outlives the call.
    let status = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    if status != 0 {
        return Err(format!(
            "clock_gettime: {}",
            std::io::Error::last_os_error()
        ));
    }
    match (u64::try_from(now.tv_sec), u32::try_from(now.tv_nsec)) {
        (Ok(secs), Ok(nanos)) => Ok(Duration::new(secs, nanos)),
        _ => Err("clock_gettime returned a negative time".to_owned()),
    }
}

async fn run<R: Reading<Counters>>(ctx: ServiceCtx, new_source: impl Fn() -> R) -> ServiceResult {
    // Kept across pauses, so a resubscribe doesn't republish what is already cached.
    let mut metric = Metric::<SystemNetUsage>::default();
    loop {
        ctx.on_first_subscriber().await?;
        let source = new_source();
        tokio::select! {
            biased; // Don't sample once more after the last unsubscribe.
            unwatched = ctx.on_last_unsubscriber() => unwatched?,
            () = poll(&ctx, &source, &mut metric) => {}
        }
    }
}

async fn poll<R: Reading<Counters>>(
    ctx: &ServiceCtx,
    source: &R,
    metric: &mut Metric<SystemNetUsage>,
) {
    // A new baseline every time the service starts.
    let mut previous: Option<Counters> = None;
    loop {
        let snapshot = source.sample().await.map(|now| {
            let snapshot = previous.as_ref().map(|before| usage(before, &now));
            previous = Some(now);
            snapshot
        });
        // A failed read leaves the older baseline in place: the next rate spans both the
        // counters and the clock of the two reads it uses, so it is still right.
        metric.update(ctx, NET_USAGE, snapshot);
        sleep(INTERVAL).await;
    }
}

/// Byte counters of the listed interfaces at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
struct Counters {
    /// Boot clock at the read.
    at: Duration,
    /// Name to (received, sent), ordered by name.
    interfaces: BTreeMap<String, (u64, u64)>,
}

struct Reader {
    /// `/`, or a fake tree with `proc/net/dev` and `sys/class/net`.
    root: PathBuf,
    clock: Arc<dyn Fn() -> Result<Duration, String> + Send + Sync>,
}

impl Reader {
    fn new(root: PathBuf, clock: Arc<dyn Fn() -> Result<Duration, String> + Send + Sync>) -> Self {
        Self { root, clock }
    }

    fn read(&self) -> Result<Counters, String> {
        let path = self.root.join("proc/net/dev");
        let status = InterfaceDeviceStatus::from_file(&path)
            .map_err(|err| format!("{}: {err}", path.display()))?;
        // After the read, so the time is not earlier than the counters it goes with.
        let at = (self.clock)()?;
        let class = self.root.join("sys/class/net");
        let interfaces = status
            .0
            .into_values()
            .filter(|device| is_physical(&class, &device.name))
            .map(|device| (device.name, (device.recv_bytes, device.sent_bytes)))
            .collect();
        Ok(Counters { at, interfaces })
    }
}

/// Whether the kernel backs the interface with a device. See the module docs for what that
/// includes and leaves out.
fn is_physical(class: &Path, name: &str) -> bool {
    // Names come from the kernel and can't hold a slash, but a path is built from it.
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return false;
    }
    std::fs::symlink_metadata(class.join(name).join("device")).is_ok()
}

/// The snapshot for the window between two reads. Pure: the clock is in the reads.
fn usage(before: &Counters, now: &Counters) -> SystemNetUsage {
    // Zero when the clock didn't move forward, which can't happen with the boot clock but
    // must not divide by zero.
    let elapsed = now
        .at
        .checked_sub(before.at)
        .unwrap_or_default()
        .as_secs_f64();
    let mut interfaces = Vec::with_capacity(now.interfaces.len());
    let (mut rx_rate, mut tx_rate) = (0.0, 0.0);
    let (mut rx_total, mut tx_total) = (0u128, 0u128);
    for (name, &(rx, tx)) in &now.interfaces {
        // Either counter going back means the interface was reset or re-created, so neither
        // direction is trusted for this window.
        let rates = match before.interfaces.get(name) {
            Some(&(rx_before, tx_before))
                if elapsed > 0.0 && rx >= rx_before && tx >= tx_before =>
            {
                (
                    round_rate((rx - rx_before) as f64 / elapsed),
                    round_rate((tx - tx_before) as f64 / elapsed),
                )
            }
            _ => (0.0, 0.0),
        };
        rx_rate += rates.0;
        tx_rate += rates.1;
        rx_total += u128::from(rx);
        tx_total += u128::from(tx);
        interfaces.push(SystemNetInterface {
            name: name.clone(),
            rx_bytes_per_sec: rates.0,
            tx_bytes_per_sec: rates.1,
            rx_total_bytes: saturate(rx),
            tx_total_bytes: saturate(tx),
        });
    }
    SystemNetUsage {
        rx_bytes_per_sec: rx_rate,
        tx_bytes_per_sec: tx_rate,
        rx_total_bytes: saturate_sum(rx_total),
        tx_total_bytes: saturate_sum(tx_total),
        interfaces,
    }
}

/// Whole bytes per second: a fraction of a byte is noise that would make every sample differ.
fn round_rate(rate: f64) -> f64 {
    rate.round()
}

/// A sum of `u64` counters can pass `u64` itself, and the payload holds `i64`.
fn saturate_sum(sum: u128) -> i64 {
    i64::try_from(sum).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    use super::super::hwmon::fake::{Inline, Sysfs};
    use super::*;
    use crate::runtime::testing::{self, Harness};

    fn counters(secs: u64, interfaces: &[(&str, u64, u64)]) -> Counters {
        Counters {
            at: Duration::from_secs(secs),
            interfaces: interfaces
                .iter()
                .map(|&(name, rx, tx)| (name.to_owned(), (rx, tx)))
                .collect(),
        }
    }

    fn rates(snapshot: &SystemNetUsage) -> Vec<(&str, f64, f64)> {
        snapshot
            .interfaces
            .iter()
            .map(|i| (&*i.name, i.rx_bytes_per_sec, i.tx_bytes_per_sec))
            .collect()
    }

    #[test]
    fn rates_are_the_counter_difference_over_the_elapsed_time() {
        let before = counters(10, &[("a", 1_000, 500), ("b", 0, 0)]);
        let now = counters(14, &[("a", 5_000, 700), ("b", 0, 2)]);
        let snapshot = usage(&before, &now);
        assert_eq!(rates(&snapshot), [("a", 1000.0, 50.0), ("b", 0.0, 1.0)]);
        assert_eq!(
            (snapshot.rx_bytes_per_sec, snapshot.tx_bytes_per_sec),
            (1000.0, 51.0)
        );
        assert_eq!(
            (snapshot.rx_total_bytes, snapshot.tx_total_bytes),
            (5_000, 702)
        );
        assert_eq!(snapshot.interfaces[0].rx_total_bytes, 5_000);
    }

    #[test]
    fn rates_are_whole_bytes() {
        let snapshot = usage(&counters(0, &[("a", 0, 0)]), &counters(3, &[("a", 10, 4)]));
        assert_eq!(rates(&snapshot), [("a", 3.0, 1.0)]);
    }

    #[test]
    fn a_counter_that_went_backwards_has_rate_zero_not_a_spike() {
        let before = counters(
            0,
            &[
                ("rx", 9_000_000_000, 5),
                ("tx", 5, 9_000_000_000),
                ("ok", 0, 0),
            ],
        );
        let now = counters(2, &[("rx", 100, 10), ("tx", 10, 100), ("ok", 200, 400)]);
        let snapshot = usage(&before, &now);
        assert_eq!(
            rates(&snapshot),
            [("ok", 100.0, 200.0), ("rx", 0.0, 0.0), ("tx", 0.0, 0.0)]
        );
        // The totals are what the kernel says now.
        assert_eq!(snapshot.interfaces[1].rx_total_bytes, 100);
        // And the window after a reset is normal again.
        let next = usage(
            &now,
            &counters(4, &[("rx", 300, 10), ("tx", 10, 100), ("ok", 200, 400)]),
        );
        assert_eq!(next.interfaces[1].rx_bytes_per_sec, 100.0);
    }

    #[test]
    fn a_new_interface_starts_at_zero() {
        let snapshot = usage(
            &counters(0, &[("old", 0, 0)]),
            &counters(1, &[("new", 1_000_000, 1_000_000), ("old", 10, 10)]),
        );
        assert_eq!(rates(&snapshot), [("new", 0.0, 0.0), ("old", 10.0, 10.0)]);
        assert_eq!(snapshot.rx_total_bytes, 1_000_010);
    }

    #[test]
    fn an_interface_that_left_drops_out_of_the_totals() {
        let snapshot = usage(
            &counters(0, &[("a", 100, 100), ("b", 100, 100)]),
            &counters(1, &[("a", 150, 100)]),
        );
        assert_eq!(snapshot.interfaces.len(), 1);
        assert_eq!(
            (snapshot.rx_bytes_per_sec, snapshot.rx_total_bytes),
            (50.0, 150)
        );
    }

    #[test]
    fn a_clock_that_did_not_advance_gives_zero_not_infinity() {
        let before = counters(5, &[("a", 0, 0)]);
        for at in [5, 4] {
            let snapshot = usage(&before, &counters(at, &[("a", 1000, 1000)]));
            assert_eq!(rates(&snapshot), [("a", 0.0, 0.0)], "at {at}");
        }
    }

    #[test]
    fn totals_of_huge_counters_saturate_instead_of_overflowing() {
        let snapshot = usage(
            &counters(0, &[]),
            &counters(1, &[("a", u64::MAX, u64::MAX), ("b", u64::MAX, 1)]),
        );
        assert_eq!(snapshot.rx_total_bytes, i64::MAX);
        assert_eq!(snapshot.tx_total_bytes, i64::MAX);
        assert_eq!(snapshot.interfaces[0].rx_total_bytes, i64::MAX);
        // Two large but representable counters add up exactly.
        let half = u64::try_from(i64::MAX / 2).unwrap();
        let snapshot = usage(
            &counters(0, &[]),
            &counters(1, &[("a", half, 0), ("b", half, 0)]),
        );
        assert_eq!(snapshot.rx_total_bytes, i64::try_from(half * 2).unwrap());
    }

    #[test]
    fn no_interfaces_is_zero_everything() {
        let snapshot = usage(&counters(0, &[]), &counters(2, &[]));
        assert_eq!(snapshot, empty());
        assert!(snapshot.interfaces.is_empty());
        assert_eq!(
            (snapshot.rx_total_bytes, snapshot.tx_bytes_per_sec),
            (0, 0.0)
        );
    }

    const HEADER: &str = "Inter-|   Receive                                                |  Transmit\n \
face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n";

    fn dev_line(name: &str, rx: u64, tx: u64) -> String {
        format!("{name:>6}: {rx} 1 0 0 0 0 0 0 {tx} 1 0 0 0 0 0 0\n")
    }

    fn write_dev(tree: &Sysfs, interfaces: &[(&str, u64, u64)]) {
        let body: String = interfaces
            .iter()
            .map(|&(name, rx, tx)| dev_line(name, rx, tx))
            .collect();
        tree.file("proc/net/dev", &format!("{HEADER}{body}"));
    }

    /// An interface the kernel backs with a device, as sysfs links it.
    fn physical(tree: &Sysfs, name: &str) {
        tree.file(&format!("sys/devices/pci0000:00/{name}-dev/.keep"), "");
        tree.link(
            &format!("sys/class/net/{name}/device"),
            &format!("../../../devices/pci0000:00/{name}-dev"),
        );
    }

    /// An interface the kernel made in software: no `device` link.
    fn software(tree: &Sysfs, name: &str) {
        tree.file(
            &format!("sys/class/net/{name}/address"),
            "00:00:00:00:00:00\n",
        );
    }

    fn reader(tree: &Sysfs) -> Reader {
        Reader::new(
            tree.root().to_owned(),
            Arc::new(|| Ok(Duration::from_secs(1))),
        )
    }

    #[test]
    fn only_interfaces_with_a_device_are_listed() {
        let tree = Sysfs::new();
        write_dev(
            &tree,
            &[
                ("lo", 9, 9),
                ("eth0", 100, 50),
                ("wlan0", 200, 20),
                ("docker0", 1, 1),
                ("veth1a", 1, 1),
                ("wg0", 5, 5),
                ("br0", 1, 1),
                ("bond0", 300, 70),
                ("gone", 1, 1),
            ],
        );
        for name in ["eth0", "wlan0"] {
            physical(&tree, name);
        }
        for name in ["lo", "docker0", "veth1a", "wg0", "br0", "bond0"] {
            software(&tree, name);
        }
        // In /proc/net/dev but not in sysfs at all (it went away between the reads).
        let counters = reader(&tree).read().unwrap();
        let names: Vec<_> = counters.interfaces.keys().map(String::as_str).collect();
        assert_eq!(names, ["eth0", "wlan0"]);
        assert_eq!(counters.interfaces["wlan0"], (200, 20));
    }

    #[test]
    fn a_machine_without_physical_interfaces_reads_as_empty() {
        let tree = Sysfs::new();
        write_dev(&tree, &[("lo", 9, 9)]);
        software(&tree, "lo");
        let counters = reader(&tree).read().unwrap();
        assert!(counters.interfaces.is_empty());
        assert_eq!(usage(&counters, &counters), empty());
    }

    #[test]
    fn interface_kind_is_checked_at_every_read() {
        let tree = Sysfs::new();
        write_dev(&tree, &[("usb0", 1, 1)]);
        software(&tree, "usb0");
        let reader = reader(&tree);
        assert!(reader.read().unwrap().interfaces.is_empty());
        tree.remove("sys/class/net/usb0");
        physical(&tree, "usb0");
        assert_eq!(reader.read().unwrap().interfaces.len(), 1);
    }

    #[test]
    fn names_that_could_escape_the_directory_are_refused() {
        let tree = Sysfs::new();
        let class = tree.root().join("sys/class/net");
        for name in ["", ".", "..", "a/b", "../x"] {
            assert!(!is_physical(&class, name), "{name:?}");
        }
    }

    #[test]
    fn an_unreadable_proc_file_is_an_error_with_the_path() {
        let tree = Sysfs::new();
        let err = reader(&tree).read().unwrap_err();
        assert!(err.contains("proc/net/dev"), "{err}");
    }

    #[test]
    fn the_real_system_can_be_read_and_the_boot_clock_moves_forward() {
        let first = boottime().unwrap();
        let counters = Reader::new("/".into(), Arc::new(boottime)).read().unwrap();
        assert!(counters.at >= first);
        // `lo` has no device link, wherever the test runs.
        assert!(!counters.interfaces.contains_key("lo"));
    }

    /// The service with scripted counters on a clock that follows paused time. `reads` counts
    /// samples, `script` holds the counters the next sample returns.
    fn scripted(script: &Arc<Mutex<(u64, u64)>>, reads: &Arc<AtomicU32>) -> Service {
        let (script, reads) = (Arc::clone(script), Arc::clone(reads));
        Service::new("sysstat-net", move |ctx, _commands| {
            let origin = tokio::time::Instant::now();
            let (script, reads) = (Arc::clone(&script), Arc::clone(&reads));
            run(ctx, move || {
                let script = Arc::clone(&script);
                Inline::new(Arc::clone(&reads), move || {
                    let (rx, tx) = *script.lock().unwrap();
                    Ok(Counters {
                        at: origin.elapsed(),
                        interfaces: BTreeMap::from([("eth0".to_owned(), (rx, tx))]),
                    })
                })
            })
        })
        .event(NET_USAGE, &empty())
    }

    /// The `(rx rate, tx rate, rx total)` of each snapshot published since the last call.
    fn published(h: &mut Harness) -> Vec<(f64, f64, i64)> {
        h.received()
            .into_iter()
            .filter(|e| e.channel.as_deref() == Some(NET_USAGE))
            .map(|e| {
                (
                    e.payload["rx_bytes_per_sec"].as_f64().unwrap(),
                    e.payload["tx_bytes_per_sec"].as_f64().unwrap(),
                    e.payload["rx_total_bytes"].as_i64().unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn samples_only_while_watched_and_the_first_snapshot_comes_with_the_second_sample() {
        testing::run(async |mut h: Harness| {
            let script = Arc::new(Mutex::new((1_000, 0)));
            let reads = Arc::new(AtomicU32::new(0));
            h.register(scripted(&script, &reads));
            h.settle().await;
            h.advance(Duration::from_secs(3600)).await;
            assert_eq!(
                reads.load(Relaxed),
                0,
                "nothing reads before anyone watches"
            );

            h.subscribe(NET_USAGE);
            h.settle().await;
            assert_eq!(reads.load(Relaxed), 1);
            assert!(
                published(&mut h).is_empty(),
                "one sample is only a baseline"
            );

            *script.lock().unwrap() = (1_000 + 4_000, 200);
            h.advance(INTERVAL).await;
            assert_eq!(published(&mut h), [(2_000.0, 100.0, 5_000)]);

            // The same counters again: rate drops to 0 and is published, then it is stable.
            h.advance(INTERVAL).await;
            assert_eq!(published(&mut h), [(0.0, 0.0, 5_000)]);
            h.advance(INTERVAL * 3).await;
            assert!(
                published(&mut h).is_empty(),
                "unchanged snapshots are not repeated"
            );

            h.unsubscribe(NET_USAGE);
            h.settle().await;
            let stopped = reads.load(Relaxed);
            h.advance(Duration::from_secs(3600)).await;
            assert_eq!(reads.load(Relaxed), stopped, "no wake-ups once unwatched");
            assert!(h.stop(Duration::from_secs(1)).await.0);
        });
    }

    #[test]
    fn a_pause_is_not_averaged_in_and_the_old_sample_is_no_baseline() {
        testing::run(async |mut h: Harness| {
            let script = Arc::new(Mutex::new((0, 0)));
            let reads = Arc::new(AtomicU32::new(0));
            h.register(scripted(&script, &reads));
            h.subscribe(NET_USAGE);
            h.settle().await;
            *script.lock().unwrap() = (2_000, 0);
            h.advance(INTERVAL).await;
            assert_eq!(published(&mut h), [(1_000.0, 0.0, 2_000)]);
            h.unsubscribe(NET_USAGE);
            h.settle().await;

            // An hour passes with a lot of traffic nobody watched.
            *script.lock().unwrap() = (50_000_000_000, 0);
            h.advance(Duration::from_secs(3600)).await;

            h.subscribe(NET_USAGE);
            h.settle().await;
            // The cached snapshot is still there for the new subscriber, not a rate over the
            // hour, and the sample just taken is a new baseline.
            let first = published(&mut h);
            assert!(
                first.iter().all(|&(rx, _, _)| rx == 1_000.0),
                "only the cached value, got {first:?}"
            );
            *script.lock().unwrap() = (50_000_006_000, 0);
            h.advance(INTERVAL).await;
            assert_eq!(published(&mut h), [(3_000.0, 0.0, 50_000_006_000)]);
            assert!(h.stop(Duration::from_secs(1)).await.0);
        });
    }

    #[test]
    fn a_failing_read_keeps_the_last_snapshot_and_the_next_rate_spans_both_reads() {
        testing::run(async |mut h: Harness| {
            let script = Arc::new(Mutex::new((0, 0)));
            let reads = Arc::new(AtomicU32::new(0));
            let source = Arc::clone(&script);
            let fail = Arc::new(Mutex::new(false));
            let failing = Arc::clone(&fail);
            let counted = Arc::clone(&reads);
            h.register(
                Service::new("sysstat-net", move |ctx, _commands| {
                    let origin = tokio::time::Instant::now();
                    let (script, failing, counted) = (
                        Arc::clone(&source),
                        Arc::clone(&failing),
                        Arc::clone(&counted),
                    );
                    run(ctx, move || {
                        let (script, failing) = (Arc::clone(&script), Arc::clone(&failing));
                        Inline::new(Arc::clone(&counted), move || {
                            if *failing.lock().unwrap() {
                                return Err("no /proc/net/dev".to_owned());
                            }
                            let (rx, tx) = *script.lock().unwrap();
                            Ok(Counters {
                                at: origin.elapsed(),
                                interfaces: BTreeMap::from([("eth0".to_owned(), (rx, tx))]),
                            })
                        })
                    })
                })
                .event(NET_USAGE, &empty()),
            );
            h.subscribe(NET_USAGE);
            h.settle().await;
            *script.lock().unwrap() = (2_000, 0);
            h.advance(INTERVAL).await;
            assert_eq!(published(&mut h), [(1_000.0, 0.0, 2_000)]);

            *fail.lock().unwrap() = true;
            h.advance(INTERVAL).await;
            assert!(published(&mut h).is_empty());

            *fail.lock().unwrap() = false;
            *script.lock().unwrap() = (8_000, 0);
            h.advance(INTERVAL).await;
            // 6000 bytes over the 4 seconds between the two good reads.
            assert_eq!(published(&mut h), [(1_500.0, 0.0, 8_000)]);
            assert!(h.stop(Duration::from_secs(1)).await.0);
        });
    }
}
