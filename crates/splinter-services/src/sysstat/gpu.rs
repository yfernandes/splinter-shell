//! `system.gpu`: graphics devices from sysfs, polled only while subscribed.
//!
//! A device is a DRM card, `<root>/class/drm/cardN`. Connectors (`card1-eDP-1`) and render nodes
//! (`renderD128`) are other entries of the same directory and are ignored. For each card:
//!
//! - `device`: the kernel name of the parent device, from the `device` link (a PCI address).
//! - `vendor`: the PCI vendor id in `device/vendor`.
//! - `driver`: the name of the `device/driver` link.
//! - `percent`, `vram_*`: `gpu_busy_percent` and `mem_info_vram_{total,used}` in the device
//!   directory. Only amdgpu has them. Everything else (Intel, nouveau, the proprietary NVIDIA
//!   driver) has `null`s: there is no `nvidia-smi` or NVML here, on purpose, so an NVIDIA card is
//!   listed with its identity and nothing else. A machine where the NVIDIA driver has no DRM
//!   node (`nvidia-drm.modeset=0`) doesn't list it at all.
//! - `celsius`: the card's own hwmon, `device/hwmon/hwmonN`: the sensor labelled `edge`, else the
//!   lowest numbered one. It also appears on `system.temps`.
//! - `name`: `device/product_name`, which only some amdgpu cards have. Sysfs otherwise has only
//!   PCI ids, and a lookup table of them is not shipped, so `null` is the usual value.
//! - `primary`: as the schema says: `boot_vga`, else the first card whose driver has a usage
//!   file (amdgpu), else the first. Cards are ordered by their number, so `card2` comes before
//!   `card10`.
//!
//! **A runtime-suspended device is not read** (see [`hwmon::awake`]): reading its busy, memory
//! or temperature files wakes it. It is still listed, with `percent`, `vram_*` and `celsius`
//! all `null`, and its numbers come back when something else wakes it. The same applies to
//! `product_name`, which is read at a scan only if the device is awake then.
//!
//! No card means an empty list, published once. The `drm` directory listing is read at every
//! sample; a changed listing or a vanished file (an eGPU plugged or removed, hwmon numbers
//! shifting after a resume) triggers a rescan. Readings run through a [`Probe`] off the services
//! thread.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use splinter_ipc::schema::system::{SystemGpu, SystemGpuVendor, SystemGpus};

use super::hwmon::{self, Rescan, Unreadable};
use super::temps::device_name;
use super::{Probe, round, run_polled};
use crate::ctx::{ServiceCtx, ServiceResult};
use crate::runtime::Service;

const GPU: &str = "system.gpu";

/// Between samples. Load is the figure that moves, so this matches CPU.
const INTERVAL: Duration = Duration::from_secs(2);

/// Reads of an awake GPU are fast; this is for one that is busy waking.
const LIMIT: Duration = Duration::from_secs(3);

const SYSFS: &str = "/sys";

/// Declares the service. Unavailable is no GPU.
pub fn service() -> Service {
    Service::new("sysstat-gpu", |ctx, _commands| run(ctx, SYSFS.into()))
        .event(GPU, &SystemGpus { gpus: vec![] })
}

async fn run(ctx: ServiceCtx, root: PathBuf) -> ServiceResult {
    let scanner = Mutex::new(Scanner::new(root));
    let probe = Probe::new(
        Arc::new(move || {
            scanner
                .lock()
                .map_err(|_| "GPU scanner panicked".to_owned())?
                .sample()
        }),
        "drm",
        LIMIT,
    );
    run_polled(ctx, GPU, INTERVAL, probe).await
}

struct Card {
    id: String,
    number: u32,
    /// The parent device, where the files and the power state are.
    dir: PathBuf,
    device: Option<String>,
    driver: String,
    vendor: SystemGpuVendor,
    name: Option<String>,
    boot_vga: bool,
    /// The driver exposes a usage figure, whether or not it can be read now.
    has_usage: bool,
    /// Both `mem_info_vram_*` files exist.
    has_vram: bool,
    /// The sensor input file, found at the scan.
    temp: Option<PathBuf>,
}

struct Scanner {
    root: PathBuf,
    listing: Vec<String>,
    cards: Vec<Card>,
    rescan: Rescan,
    scanned: bool,
    /// Failures already logged: the card's number, and usage (0), total memory (1), temperature (2) or
    /// used memory (3).
    failing: HashSet<(u32, u8)>,
}

impl Scanner {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            listing: Vec::new(),
            cards: Vec::new(),
            rescan: Rescan::default(),
            scanned: false,
            failing: HashSet::new(),
        }
    }

    #[cfg(test)]
    fn rescan_requested(&self) -> bool {
        self.rescan.is_requested()
    }

    fn sample(&mut self) -> Result<SystemGpus, String> {
        let class = self.root.join("class/drm");
        let listing = hwmon::list(&class, |name| card_number(name).is_some())
            .map_err(|err| format!("{}: {err}", class.display()))?;
        if self.rescan.due(listing != self.listing || !self.scanned) {
            self.cards = scan(&class, &listing);
            self.listing = listing;
            self.scanned = true;
        }
        let Self {
            cards,
            failing,
            rescan,
            ..
        } = self;
        let primary = primary(cards);
        let mut gpus = Vec::with_capacity(cards.len());
        for (position, card) in cards.iter().enumerate() {
            let readings = if hwmon::awake(&card.dir) {
                let (readings, gone) = read(card, failing);
                if gone {
                    rescan.request();
                }
                readings
            } else {
                Readings::default()
            };
            gpus.push(SystemGpu {
                id: card.id.clone(),
                device: card.device.clone(),
                driver: card.driver.clone(),
                vendor: card.vendor,
                name: card.name.clone(),
                primary: Some(position) == primary,
                percent: readings.percent,
                vram_total_bytes: readings.vram_total,
                vram_used_bytes: readings.vram_used,
                celsius: readings.celsius,
            });
        }
        Ok(SystemGpus { gpus })
    }
}

/// Reads the figures of an awake card, and whether a file it had at the scan is gone. Only files
/// that existed at the scan are read, so a driver without a figure never counts as a failure.
fn read(card: &Card, failing: &mut HashSet<(u32, u8)>) -> (Readings, bool) {
    let mut gone = false;
    let mut note = |kind: u8, result: Result<f64, Unreadable>| match result {
        Ok(value) => {
            failing.remove(&(card.number, kind));
            Some(value)
        }
        Err(err) => {
            gone |= err.gone;
            // Once per failure, not once per sample.
            if !err.gone && failing.insert((card.number, kind)) {
                tracing::warn!("{}: skipped: {}", card.id, err.reason);
            }
            None
        }
    };
    let bytes = |value: f64| i64::try_from(value as u64).ok();
    let readings = Readings {
        percent: card
            .has_usage
            .then(|| note(0, read_number(&card.dir.join("gpu_busy_percent"))))
            .flatten()
            .map(|percent| round(percent.clamp(0.0, 100.0))),
        vram_total: card
            .has_vram
            .then(|| note(1, read_number(&card.dir.join("mem_info_vram_total"))))
            .flatten()
            .and_then(bytes),
        vram_used: card
            .has_vram
            .then(|| note(3, read_number(&card.dir.join("mem_info_vram_used"))))
            .flatten()
            .and_then(bytes),
        celsius: card
            .temp
            .as_ref()
            .and_then(|input| note(2, hwmon::read_celsius(input))),
    };
    (readings, gone)
}

#[derive(Default)]
struct Readings {
    percent: Option<f64>,
    vram_total: Option<i64>,
    vram_used: Option<i64>,
    celsius: Option<f64>,
}

/// `card1` gives 1; `card1-eDP-1` and `renderD128` give nothing.
fn card_number(entry: &str) -> Option<u32> {
    entry.strip_prefix("card")?.parse().ok()
}

fn read_number(path: &Path) -> Result<f64, Unreadable> {
    let text = hwmon::read_text(path).map_err(|err| Unreadable {
        gone: err.kind() == std::io::ErrorKind::NotFound
            || err.raw_os_error() == Some(libc::ENODEV),
        reason: err.to_string(),
    })?;
    text.parse::<u64>()
        .map(|n| n as f64)
        .map_err(|_| Unreadable {
            gone: false,
            reason: format!("not a number: {text:?}"),
        })
}

/// The index of the card a single-GPU display should show.
fn primary(cards: &[Card]) -> Option<usize> {
    cards
        .iter()
        .position(|card| card.boot_vga)
        .or_else(|| cards.iter().position(|card| card.has_usage))
        .or(if cards.is_empty() { None } else { Some(0) })
}

fn scan(class: &Path, listing: &[String]) -> Vec<Card> {
    let mut cards: Vec<Card> = listing
        .iter()
        .filter_map(|entry| scan_card(&class.join(entry), entry))
        .collect();
    cards.sort_by_key(|card| card.number);
    cards
}

fn scan_card(card: &Path, id: &str) -> Option<Card> {
    let dir = card.join("device");
    // A card that has no device is a virtual one (vkms, a leftover): nothing to say about it.
    let vendor_id = hwmon::read_text(&dir.join("vendor")).ok()?;
    let awake = hwmon::awake(&dir);
    Some(Card {
        id: id.to_owned(),
        number: card_number(id)?,
        device: device_name(&dir),
        driver: std::fs::read_link(dir.join("driver"))
            .ok()
            .and_then(|target| Some(target.file_name()?.to_str()?.to_owned()))
            .unwrap_or_else(|| "unknown".to_owned()),
        vendor: vendor(&vendor_id),
        name: if awake {
            hwmon::read_text(&dir.join("product_name"))
                .ok()
                .filter(|name| !name.is_empty())
        } else {
            None
        },
        boot_vga: hwmon::read_text(&dir.join("boot_vga")).is_ok_and(|value| value == "1"),
        has_usage: dir.join("gpu_busy_percent").exists(),
        has_vram: dir.join("mem_info_vram_total").exists()
            && dir.join("mem_info_vram_used").exists(),
        temp: temperature_input(&dir.join("hwmon")),
        dir,
    })
}

fn vendor(id: &str) -> SystemGpuVendor {
    match id.to_ascii_lowercase().as_str() {
        "0x1002" => SystemGpuVendor::Amd,
        "0x10de" => SystemGpuVendor::Nvidia,
        "0x8086" => SystemGpuVendor::Intel,
        _ => SystemGpuVendor::Other,
    }
}

/// The card's temperature input: the one labelled `edge`, else the lowest numbered.
fn temperature_input(hwmon_dir: &Path) -> Option<PathBuf> {
    let chips = hwmon::list(hwmon_dir, |name| name.starts_with("hwmon")).ok()?;
    let mut best: Option<(bool, u32, PathBuf)> = None;
    for chip in chips {
        let dir = hwmon_dir.join(chip);
        for file in hwmon::list(&dir, |file| hwmon::temp_index(file).is_some()).ok()? {
            let index = hwmon::temp_index(&file)?;
            let edge = hwmon::read_text(&dir.join(format!("temp{index}_label")))
                .is_ok_and(|label| label == "edge");
            // `edge` first, then the lowest index.
            if best.as_ref().is_none_or(|(was_edge, was, _)| {
                (edge, std::cmp::Reverse(index)) > (*was_edge, std::cmp::Reverse(*was))
            }) {
                best = Some((edge, index, dir.join(file)));
            }
        }
    }
    best.map(|(_, _, path)| path)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    use super::super::hwmon::fake::{Inline, Sysfs};
    use super::*;
    use crate::runtime::testing::{self, Harness};

    /// A DRM card with its parent PCI device, as sysfs lays them out: `class/drm/cardN` is a link
    /// to `devices/.../<pci>/drm/cardN`, whose `device` link goes back up to the PCI device.
    fn card(tree: &Sysfs, number: u32, pci: &str, vendor: &str, driver: &str) {
        let device = format!("devices/pci0000:00/{pci}");
        tree.file(&format!("{device}/vendor"), &format!("{vendor}\n"));
        tree.link(
            &format!("{device}/driver"),
            &format!("../../../bus/pci/drivers/{driver}"),
        );
        tree.file(&format!("{device}/drm/card{number}/.keep"), "");
        tree.link(&format!("{device}/drm/card{number}/device"), "../..");
        tree.link(
            &format!("class/drm/card{number}"),
            &format!("../../{device}/drm/card{number}"),
        );
    }

    fn device(pci: &str, file: &str) -> String {
        format!("devices/pci0000:00/{pci}/{file}")
    }

    /// What amdgpu has beyond the basics.
    fn amd_files(tree: &Sysfs, pci: &str, busy: &str, vram_used: &str) {
        tree.file(&device(pci, "gpu_busy_percent"), &format!("{busy}\n"));
        tree.file(&device(pci, "mem_info_vram_total"), "1073741824\n");
        tree.file(
            &device(pci, "mem_info_vram_used"),
            &format!("{vram_used}\n"),
        );
        tree.file(&device(pci, "hwmon/hwmon4/temp1_input"), "45000\n");
        tree.file(&device(pci, "hwmon/hwmon4/temp1_label"), "edge\n");
    }

    fn gpus(scanner: &mut Scanner) -> Vec<SystemGpu> {
        scanner.sample().unwrap().gpus
    }

    #[test]
    fn amdgpu_is_read_from_the_card_directory() {
        let tree = Sysfs::new();
        card(&tree, 1, "0000:04:00.0", "0x1002", "amdgpu");
        amd_files(&tree, "0000:04:00.0", "37", "268435456");
        tree.file(&device("0000:04:00.0", "boot_vga"), "1\n");
        tree.file(&device("0000:04:00.0", "product_name"), "Radeon Test\n");
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert_eq!(
            gpus(&mut scanner),
            [SystemGpu {
                id: "card1".into(),
                device: Some("0000:04:00.0".into()),
                driver: "amdgpu".into(),
                vendor: SystemGpuVendor::Amd,
                name: Some("Radeon Test".into()),
                primary: true,
                percent: Some(37.0),
                vram_total_bytes: Some(1_073_741_824),
                vram_used_bytes: Some(268_435_456),
                celsius: Some(45.0),
            }]
        );
    }

    #[test]
    fn the_temperature_is_the_edge_sensor_else_the_lowest_index() {
        let tree = Sysfs::new();
        card(&tree, 0, "0000:04:00.0", "0x1002", "amdgpu");
        let dir = device("0000:04:00.0", "hwmon/hwmon2");
        tree.file(&format!("{dir}/temp1_input"), "70000\n");
        tree.file(&format!("{dir}/temp1_label"), "junction\n");
        tree.file(&format!("{dir}/temp2_input"), "60000\n");
        tree.file(&format!("{dir}/temp2_label"), "edge\n");
        tree.file(&format!("{dir}/temp3_input"), "65000\n");
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert_eq!(gpus(&mut scanner)[0].celsius, Some(60.0));

        tree.remove(&format!("{dir}/temp2_label"));
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert_eq!(gpus(&mut scanner)[0].celsius, Some(70.0));
    }

    #[test]
    fn only_cards_are_listed_not_connectors_or_render_nodes() {
        let tree = Sysfs::new();
        card(&tree, 1, "0000:04:00.0", "0x1002", "amdgpu");
        for entry in ["card1-eDP-1", "card1-DP-1", "renderD128", "version"] {
            tree.link(
                &format!("class/drm/{entry}"),
                "../../devices/pci0000:00/0000:04:00.0/drm/card1",
            );
        }
        let mut scanner = Scanner::new(tree.root().to_owned());
        let ids: Vec<_> = gpus(&mut scanner).into_iter().map(|gpu| gpu.id).collect();
        assert_eq!(ids, ["card1"]);
    }

    #[test]
    fn drivers_without_figures_have_nulls_and_the_vendor_comes_from_the_pci_id() {
        let tree = Sysfs::new();
        card(&tree, 0, "0000:00:02.0", "0x8086", "i915");
        card(&tree, 1, "0000:01:00.0", "0x10de", "nvidia");
        card(&tree, 2, "0000:02:00.0", "0x1234", "bochs-drm");
        card(&tree, 3, "0000:03:00.0", "0x10DE", "nouveau");
        let mut scanner = Scanner::new(tree.root().to_owned());
        let found = gpus(&mut scanner);
        let identity: Vec<_> = found
            .iter()
            .map(|gpu| (gpu.vendor, gpu.driver.as_str()))
            .collect();
        assert_eq!(
            identity,
            [
                (SystemGpuVendor::Intel, "i915"),
                (SystemGpuVendor::Nvidia, "nvidia"),
                (SystemGpuVendor::Other, "bochs-drm"),
                (SystemGpuVendor::Nvidia, "nouveau"),
            ]
        );
        for gpu in &found {
            assert_eq!(
                (
                    gpu.percent,
                    gpu.vram_total_bytes,
                    gpu.vram_used_bytes,
                    gpu.celsius,
                    &gpu.name
                ),
                (None, None, None, None, &None)
            );
        }
    }

    #[test]
    fn the_primary_gpu_follows_the_documented_rule() {
        let primaries = |tree: &Sysfs| {
            let mut scanner = Scanner::new(tree.root().to_owned());
            gpus(&mut scanner)
                .into_iter()
                .filter(|gpu| gpu.primary)
                .map(|gpu| gpu.id)
                .collect::<Vec<_>>()
        };
        let tree = Sysfs::new();
        card(&tree, 0, "0000:00:02.0", "0x8086", "i915");
        card(&tree, 1, "0000:04:00.0", "0x1002", "amdgpu");
        amd_files(&tree, "0000:04:00.0", "10", "1");
        // Neither booted the firmware: the first driver with a usage figure.
        assert_eq!(primaries(&tree), ["card1"]);
        // The one the firmware booted with wins over usage.
        tree.file(&device("0000:00:02.0", "boot_vga"), "1\n");
        assert_eq!(primaries(&tree), ["card0"]);
        tree.file(&device("0000:00:02.0", "boot_vga"), "0\n");
        tree.file(&device("0000:04:00.0", "boot_vga"), "1\n");
        assert_eq!(primaries(&tree), ["card1"]);

        // No boot_vga and no usage anywhere: the first by number, and `card2` comes before
        // `card10`.
        let tree = Sysfs::new();
        card(&tree, 10, "0000:0a:00.0", "0x10de", "nvidia");
        card(&tree, 2, "0000:02:00.0", "0x8086", "i915");
        assert_eq!(primaries(&tree), ["card2"]);
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert_eq!(gpus(&mut scanner)[0].id, "card2");
    }

    #[test]
    fn a_usage_driver_counts_as_primary_even_when_it_is_asleep() {
        let tree = Sysfs::new();
        card(&tree, 0, "0000:00:02.0", "0x8086", "i915");
        card(&tree, 1, "0000:04:00.0", "0x1002", "amdgpu");
        amd_files(&tree, "0000:04:00.0", "10", "1");
        tree.file(
            &device("0000:04:00.0", "power/runtime_status"),
            "suspended\n",
        );
        let mut scanner = Scanner::new(tree.root().to_owned());
        let found = gpus(&mut scanner);
        assert_eq!(
            found.iter().map(|gpu| gpu.primary).collect::<Vec<_>>(),
            [false, true]
        );
    }

    #[test]
    fn a_suspended_gpu_is_listed_with_nulls_and_not_read() {
        let tree = Sysfs::new();
        card(&tree, 1, "0000:04:00.0", "0x1002", "amdgpu");
        amd_files(&tree, "0000:04:00.0", "55", "512");
        tree.file(&device("0000:04:00.0", "product_name"), "Radeon Test\n");
        tree.file(
            &device("0000:04:00.0", "power/runtime_status"),
            "suspended\n",
        );
        let mut scanner = Scanner::new(tree.root().to_owned());
        let asleep = gpus(&mut scanner);
        // Valid figures are in the files, and none of them is used.
        assert_eq!(asleep.len(), 1);
        assert_eq!(
            (
                asleep[0].percent,
                asleep[0].vram_total_bytes,
                asleep[0].vram_used_bytes,
                asleep[0].celsius
            ),
            (None, None, None, None)
        );
        assert_eq!(asleep[0].driver, "amdgpu");
        assert_eq!(
            asleep[0].name, None,
            "product_name is read only while awake"
        );

        tree.file(&device("0000:04:00.0", "power/runtime_status"), "active\n");
        let awake = gpus(&mut scanner);
        assert_eq!(
            (awake[0].percent, awake[0].celsius),
            (Some(55.0), Some(45.0))
        );
    }

    #[test]
    fn no_gpu_is_an_empty_list() {
        let tree = Sysfs::new();
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert!(gpus(&mut scanner).is_empty(), "no class/drm");
        // Only connectors, or a card with no device behind it.
        tree.file("class/drm/card0-Virtual-1/x", "");
        tree.file("class/drm/card0/uevent", "");
        assert!(gpus(&mut scanner).is_empty());
    }

    #[test]
    fn a_gpu_that_appears_later_or_renumbers_its_hwmon_is_followed() {
        let tree = Sysfs::new();
        card(&tree, 0, "0000:00:02.0", "0x8086", "i915");
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert_eq!(gpus(&mut scanner).len(), 1);

        // An eGPU is plugged in.
        card(&tree, 1, "0000:04:00.0", "0x1002", "amdgpu");
        amd_files(&tree, "0000:04:00.0", "10", "1");
        let found = gpus(&mut scanner);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].celsius, Some(45.0));

        // After a resume its hwmon has another number. The old path stops working, which is
        // noticed within a few samples.
        tree.rename(
            &device("0000:04:00.0", "hwmon/hwmon4"),
            &device("0000:04:00.0", "hwmon/hwmon9"),
        );
        let mut samples = 0;
        while gpus(&mut scanner)[1].celsius.is_none() || samples == 0 {
            samples += 1;
            assert!(samples < 20, "never found the renamed hwmon");
        }

        // And it is unplugged.
        tree.remove("class/drm/card1");
        assert_eq!(gpus(&mut scanner).len(), 1);
    }

    #[test]
    fn a_driver_without_a_figure_never_causes_rescans() {
        let tree = Sysfs::new();
        card(&tree, 0, "0000:00:02.0", "0x8086", "i915");
        let mut scanner = Scanner::new(tree.root().to_owned());
        for _ in 0..30 {
            gpus(&mut scanner);
            assert!(!scanner.rescan_requested());
        }
    }

    fn scripted(root: &Path, reads: &Arc<AtomicU32>) -> Service {
        let (root, reads) = (root.to_owned(), Arc::clone(reads));
        Service::new("sysstat-gpu", move |ctx, _commands| {
            let scanner = Mutex::new(Scanner::new(root.clone()));
            let source = Inline::new(Arc::clone(&reads), move || scanner.lock().unwrap().sample());
            run_polled(ctx, GPU, INTERVAL, source)
        })
        .event(GPU, &SystemGpus { gpus: vec![] })
    }

    fn percents(h: &mut Harness) -> Vec<Option<f64>> {
        h.received()
            .into_iter()
            .filter(|envelope| envelope.channel.as_deref() == Some(GPU))
            .map(|envelope| envelope.payload["gpus"][0]["percent"].as_f64())
            .collect()
    }

    #[test]
    fn samples_only_while_watched_and_publishes_only_changes() {
        testing::run(async |mut h: Harness| {
            let tree = Sysfs::new();
            card(&tree, 1, "0000:04:00.0", "0x1002", "amdgpu");
            amd_files(&tree, "0000:04:00.0", "20", "1");
            let reads = Arc::new(AtomicU32::new(0));
            h.register(scripted(tree.root(), &reads));
            h.settle().await;
            h.advance(Duration::from_secs(3600)).await;
            assert_eq!(
                reads.load(Relaxed),
                0,
                "nothing reads before anyone watches"
            );

            h.subscribe(GPU);
            h.settle().await;
            assert_eq!(reads.load(Relaxed), 1, "the first sample is immediate");
            assert_eq!(percents(&mut h), [Some(20.0)]);

            h.advance(INTERVAL * 3).await;
            assert!(percents(&mut h).is_empty(), "same readings publish nothing");
            tree.file(&device("0000:04:00.0", "gpu_busy_percent"), "21\n");
            h.advance(INTERVAL).await;
            assert_eq!(percents(&mut h), [Some(21.0)]);

            h.unsubscribe(GPU);
            h.settle().await;
            let stopped = reads.load(Relaxed);
            h.advance(Duration::from_secs(3600)).await;
            assert_eq!(reads.load(Relaxed), stopped, "no wake-ups once unwatched");
            assert!(h.stop(Duration::from_secs(1)).await.0);
        });
    }

    #[test]
    fn gpu_and_temperatures_do_not_wake_each_other() {
        testing::run(async |mut h: Harness| {
            let tree = Sysfs::new();
            card(&tree, 1, "0000:04:00.0", "0x1002", "amdgpu");
            amd_files(&tree, "0000:04:00.0", "20", "1");
            let gpu_reads = Arc::new(AtomicU32::new(0));
            let temp_reads = Arc::new(AtomicU32::new(0));
            h.register(scripted(tree.root(), &gpu_reads));
            h.register(super::super::temps::tests::scripted(
                tree.root(),
                &temp_reads,
            ));

            h.subscribe("system.temps");
            h.settle().await;
            h.advance(INTERVAL * 3).await;
            assert_eq!(gpu_reads.load(Relaxed), 0);
            assert!(temp_reads.load(Relaxed) > 0);

            h.unsubscribe("system.temps");
            h.subscribe(GPU);
            h.settle().await;
            let temps_stopped = temp_reads.load(Relaxed);
            h.advance(INTERVAL * 3).await;
            assert_eq!(temp_reads.load(Relaxed), temps_stopped);
            assert!(gpu_reads.load(Relaxed) > 0);
            assert!(h.stop(Duration::from_secs(1)).await.0);
        });
    }

    #[test]
    fn the_real_sysfs_can_be_scanned() {
        let mut scanner = Scanner::new(SYSFS.into());
        let found = scanner.sample().unwrap().gpus;
        assert!(found.is_empty() || found.iter().filter(|gpu| gpu.primary).count() == 1);
    }
}
