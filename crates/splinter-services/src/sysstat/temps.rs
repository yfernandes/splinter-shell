//! `system.temps`: every hwmon temperature sensor, polled only while subscribed.
//!
//! Sensors are `<root>/class/hwmon/hwmonN/tempM_input` with the chip's `name` file, the optional
//! `tempM_label` and `tempM_crit`, and the kernel name of the parent device (the last part of the
//! `device` link), so two NVMe drives can be told apart. Values are rounded to one decimal.
//!
//! What is left out, and why:
//!
//! - A sensor whose read fails, or whose value is below -40 or above 200 degrees. Chips report
//!   -273 or 65261 for "no sensor", so a number outside that range is a broken sensor, not a
//!   measurement. The sensor is skipped and the rest are still published; the reason is logged
//!   once, and again only if it has worked in between. A bad `crit` value only drops the
//!   critical threshold.
//! - Every sensor of a chip whose parent device is runtime-suspended (see [`hwmon::awake`]),
//!   because reading it would wake the device. They return when the device wakes by itself. The
//!   list can therefore shrink and grow with a discrete GPU's power state.
//! - A hwmon directory without a `name`: the chip is a required field and `hwmonN` is not stable.
//!
//! A machine without sensors publishes an empty list once and nothing else.
//!
//! The directory listing is read at every sample; a changed listing (a device came or went, hwmon
//! numbers moved after a resume) or a vanished file triggers a rescan, so a steady machine costs
//! one listing plus the sensor reads. Some drives need milliseconds per read, so the whole sample
//! runs through a [`Probe`] off the services thread.
//!
//! Critical thresholds are read once per scan, as they don't change.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use splinter_ipc::schema::system::{SystemTemp, SystemTemps};

use super::hwmon::{self, Rescan};
use super::{Probe, run_polled};
use crate::ctx::ServiceResult;
use crate::runtime::Service;

const TEMPS: &str = "system.temps";

/// Between samples. Temperatures move slowly, and one rounded to a decimal rarely repeats at
/// 2 seconds, so this is calmer than CPU.
const INTERVAL: Duration = Duration::from_secs(5);

/// A drive that is asleep can take a while to answer. Past this it is waited for, not asked again.
const LIMIT: Duration = Duration::from_secs(3);

const SYSFS: &str = "/sys";

/// Declares the service. Unavailable is no sensors.
pub fn service() -> Service {
    Service::new("sysstat-temps", |ctx, _commands| run(ctx, SYSFS.into()))
        .event(TEMPS, &SystemTemps { sensors: vec![] })
}

async fn run(ctx: crate::ctx::ServiceCtx, root: PathBuf) -> ServiceResult {
    let scanner = Mutex::new(Scanner::new(root));
    let probe = Probe::new(
        Arc::new(move || {
            scanner
                .lock()
                .map_err(|_| "temperature scanner panicked".to_owned())?
                .sample()
        }),
        "hwmon",
        LIMIT,
    );
    run_polled(ctx, TEMPS, INTERVAL, probe).await
}

struct Sensor {
    index: u32,
    label: Option<String>,
    input: PathBuf,
    /// `None` until read, so a chip that was asleep at the scan gets it when it wakes.
    critical: Option<Option<f64>>,
    crit_path: PathBuf,
}

struct Chip {
    name: String,
    device: Option<String>,
    /// Where the power state lives: the parent device.
    parent: PathBuf,
    sensors: Vec<Sensor>,
}

struct Scanner {
    root: PathBuf,
    /// The `hwmonN` names at the last scan.
    listing: Vec<String>,
    chips: Vec<Chip>,
    rescan: Rescan,
    /// Sensors whose failure is already logged.
    failing: HashSet<PathBuf>,
    scanned: bool,
}

impl Scanner {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            listing: Vec::new(),
            chips: Vec::new(),
            rescan: Rescan::default(),
            failing: HashSet::new(),
            scanned: false,
        }
    }

    fn sample(&mut self) -> Result<SystemTemps, String> {
        let class = self.root.join("class/hwmon");
        let listing = hwmon::list(&class, |name| name.starts_with("hwmon"))
            .map_err(|err| format!("{}: {err}", class.display()))?;
        if self.rescan.due(listing != self.listing || !self.scanned) {
            self.chips = scan(&class, &listing);
            self.listing = listing;
            self.scanned = true;
        }
        let mut sensors = Vec::new();
        for chip in &mut self.chips {
            if !hwmon::awake(&chip.parent) {
                continue;
            }
            for sensor in &mut chip.sensors {
                // Read once per scan, and only while the device is awake.
                let critical = *sensor
                    .critical
                    .get_or_insert_with(|| hwmon::read_celsius(&sensor.crit_path).ok());
                match hwmon::read_celsius(&sensor.input) {
                    Ok(celsius) => {
                        if self.failing.remove(&sensor.input) {
                            tracing::info!("{}: reading works again", sensor.input.display());
                        }
                        sensors.push(SystemTemp {
                            chip: chip.name.clone(),
                            label: sensor.label.clone(),
                            device: chip.device.clone(),
                            index: sensor.index,
                            celsius,
                            critical_celsius: critical,
                        });
                    }
                    Err(err) => {
                        if err.gone {
                            self.rescan.request();
                        }
                        // Once per failure, not once per sample.
                        if self.failing.insert(sensor.input.clone()) {
                            tracing::warn!("{}: skipped: {}", sensor.input.display(), err.reason);
                        }
                    }
                }
            }
        }
        sensors.sort_by(|a, b| (&a.chip, &a.device, a.index).cmp(&(&b.chip, &b.device, b.index)));
        Ok(SystemTemps { sensors })
    }
}

/// Finds the chips and their sensors. Reads only names and labels, which never touch hardware.
fn scan(class: &Path, listing: &[String]) -> Vec<Chip> {
    listing
        .iter()
        .filter_map(|entry| scan_chip(&class.join(entry)))
        .collect()
}

fn scan_chip(dir: &Path) -> Option<Chip> {
    let name = hwmon::read_text(&dir.join("name")).ok()?;
    let inputs = hwmon::list(dir, |file| hwmon::temp_index(file).is_some()).ok()?;
    let sensors: Vec<Sensor> = inputs
        .iter()
        .filter_map(|file| {
            let index = hwmon::temp_index(file)?;
            Some(Sensor {
                index,
                label: hwmon::read_text(&dir.join(format!("temp{index}_label")))
                    .ok()
                    .filter(|label| !label.is_empty()),
                input: dir.join(file),
                critical: None,
                crit_path: dir.join(format!("temp{index}_crit")),
            })
        })
        .collect();
    if sensors.is_empty() {
        return None;
    }
    let parent = dir.join("device");
    Some(Chip {
        name,
        device: device_name(&parent),
        parent,
        sensors,
    })
}

/// The kernel name of the device behind a `device` link: `0000:04:00.0`, `nvme0`, `ADP1`.
pub(super) fn device_name(link: &Path) -> Option<String> {
    std::fs::canonicalize(link)
        .ok()?
        .file_name()?
        .to_str()
        .map(str::to_owned)
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    use super::super::hwmon::fake::{Inline, Sysfs};
    use super::*;
    use crate::runtime::testing::{self, Harness};

    /// A hwmon chip whose parent is `devices/<device>`.
    fn chip(tree: &Sysfs, hwmon: &str, name: &str, device: &str, temps: &[(u32, &str, &str)]) {
        tree.file(&format!("devices/{device}/.keep"), "");
        tree.link(
            &format!("class/hwmon/{hwmon}/device"),
            &format!("../../../devices/{device}"),
        );
        tree.file(&format!("class/hwmon/{hwmon}/name"), &format!("{name}\n"));
        for (index, label, millidegrees) in temps {
            tree.file(
                &format!("class/hwmon/{hwmon}/temp{index}_input"),
                &format!("{millidegrees}\n"),
            );
            if !label.is_empty() {
                tree.file(
                    &format!("class/hwmon/{hwmon}/temp{index}_label"),
                    &format!("{label}\n"),
                );
            }
        }
    }

    fn sample(scanner: &mut Scanner) -> Vec<SystemTemp> {
        scanner.sample().unwrap().sensors
    }

    #[test]
    fn reads_chip_label_device_index_critical_and_rounds_to_one_decimal() {
        let tree = Sysfs::new();
        chip(
            &tree,
            "hwmon3",
            "nvme",
            "pci0000:00/0000:03:00.0/nvme/nvme0",
            &[(1, "Composite", "38850"), (2, "Sensor 1", "38949")],
        );
        tree.file("class/hwmon/hwmon3/temp1_crit", "92850\n");
        chip(
            &tree,
            "hwmon5",
            "k10temp",
            "pci0000:00/0000:00:18.3",
            &[(1, "Tctl", "46625")],
        );
        let mut scanner = Scanner::new(tree.root().to_owned());
        let sensors = sample(&mut scanner);
        assert_eq!(
            sensors,
            [
                SystemTemp {
                    chip: "k10temp".into(),
                    label: Some("Tctl".into()),
                    device: Some("0000:00:18.3".into()),
                    index: 1,
                    celsius: 46.6,
                    critical_celsius: None,
                },
                SystemTemp {
                    chip: "nvme".into(),
                    label: Some("Composite".into()),
                    device: Some("nvme0".into()),
                    index: 1,
                    celsius: 38.9,
                    critical_celsius: Some(92.9),
                },
                SystemTemp {
                    chip: "nvme".into(),
                    label: Some("Sensor 1".into()),
                    device: Some("nvme0".into()),
                    index: 2,
                    celsius: 38.9,
                    critical_celsius: None,
                },
            ]
        );
    }

    #[test]
    fn a_chip_without_label_or_device_still_reports() {
        let tree = Sysfs::new();
        tree.file("class/hwmon/hwmon0/name", "acpitz\n");
        tree.file("class/hwmon/hwmon0/temp1_input", "50000\n");
        let mut scanner = Scanner::new(tree.root().to_owned());
        let sensors = sample(&mut scanner);
        assert_eq!(sensors.len(), 1);
        assert_eq!((&sensors[0].label, &sensors[0].device), (&None, &None));
    }

    #[test]
    fn sensors_are_ordered_by_chip_then_device_then_index() {
        let tree = Sysfs::new();
        chip(&tree, "hwmon0", "nvme", "pci/b/nvme1", &[(1, "", "30000")]);
        chip(
            &tree,
            "hwmon1",
            "nvme",
            "pci/a/nvme0",
            &[(2, "", "31000"), (1, "", "32000")],
        );
        chip(
            &tree,
            "hwmon2",
            "amdgpu",
            "pci/c/0000:04:00.0",
            &[(1, "", "40000")],
        );
        let mut scanner = Scanner::new(tree.root().to_owned());
        let order: Vec<_> = sample(&mut scanner)
            .into_iter()
            .map(|s| (s.chip, s.device.unwrap(), s.index))
            .collect();
        assert_eq!(
            order,
            [
                ("amdgpu".into(), "0000:04:00.0".into(), 1),
                ("nvme".into(), "nvme0".into(), 1),
                ("nvme".into(), "nvme0".into(), 2),
                ("nvme".into(), "nvme1".into(), 1),
            ]
        );
    }

    #[test]
    fn broken_sensors_are_skipped_and_the_rest_still_publish() {
        let tree = Sysfs::new();
        chip(
            &tree,
            "hwmon0",
            "bad",
            "pci/bad",
            &[
                (1, "", "-273150"),
                (2, "", "65261850"),
                (3, "", "garbage"),
                (4, "", ""),
                (5, "ok", "41000"),
            ],
        );
        // A name that can't be read at all.
        tree.file("class/hwmon/hwmon1/temp1_input", "42000\n");
        chip(&tree, "hwmon2", "good", "pci/good", &[(1, "", "43000")]);
        let mut scanner = Scanner::new(tree.root().to_owned());
        let sensors = sample(&mut scanner);
        let found: Vec<_> = sensors.iter().map(|s| (&*s.chip, s.index)).collect();
        assert_eq!(found, [("bad", 5), ("good", 1)]);
        // Sampling again doesn't log or change anything: one failure per sensor is remembered.
        assert_eq!(scanner.failing.len(), 4);
        assert_eq!(sample(&mut scanner), sensors);
        assert_eq!(scanner.failing.len(), 4);

        // A sensor that recovers is reported again.
        tree.file("class/hwmon/hwmon0/temp1_input", "20000\n");
        assert_eq!(sample(&mut scanner).len(), 3);
        assert_eq!(scanner.failing.len(), 3);
    }

    #[test]
    fn no_sensors_is_an_empty_list_not_a_failure() {
        let tree = Sysfs::new();
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert!(sample(&mut scanner).is_empty(), "no class/hwmon at all");
        // A chip that has no temperatures (a fan controller, a battery).
        tree.file("class/hwmon/hwmon0/name", "BAT0\n");
        tree.file("class/hwmon/hwmon0/in0_input", "12000\n");
        assert!(sample(&mut scanner).is_empty());
    }

    #[test]
    fn a_suspended_device_is_not_read_and_comes_back_when_awake() {
        let tree = Sysfs::new();
        chip(
            &tree,
            "hwmon0",
            "amdgpu",
            "pci/0000:01:00.0",
            &[(1, "edge", "45000")],
        );
        chip(
            &tree,
            "hwmon1",
            "k10temp",
            "pci/0000:00:18.3",
            &[(1, "Tctl", "50000")],
        );
        tree.file(
            "devices/pci/0000:01:00.0/power/runtime_status",
            "suspended\n",
        );
        tree.file("class/hwmon/hwmon0/temp1_crit", "100000\n");
        let mut scanner = Scanner::new(tree.root().to_owned());
        let sensors = sample(&mut scanner);
        assert_eq!(sensors.len(), 1);
        assert_eq!(sensors[0].chip, "k10temp");

        tree.file("devices/pci/0000:01:00.0/power/runtime_status", "active\n");
        let sensors = sample(&mut scanner);
        assert_eq!(sensors.len(), 2);
        // The critical threshold wasn't read at the scan, because the chip was asleep.
        assert_eq!(sensors[0].critical_celsius, Some(100.0));
    }

    #[test]
    fn devices_that_come_and_go_and_renumber_are_picked_up() {
        let tree = Sysfs::new();
        chip(
            &tree,
            "hwmon0",
            "k10temp",
            "pci/0000:00:18.3",
            &[(1, "Tctl", "50000")],
        );
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert_eq!(sample(&mut scanner).len(), 1);

        // A device appears.
        chip(
            &tree,
            "hwmon1",
            "amdgpu",
            "pci/0000:05:00.0",
            &[(1, "edge", "40000")],
        );
        assert_eq!(sample(&mut scanner).len(), 2);

        // After a resume the same chips come back under other numbers.
        tree.rename("class/hwmon/hwmon0", "class/hwmon/hwmon7");
        tree.rename("class/hwmon/hwmon1", "class/hwmon/hwmon0");
        let names: Vec<_> = sample(&mut scanner).into_iter().map(|s| s.chip).collect();
        assert_eq!(names, ["amdgpu", "k10temp"]);

        // A device goes.
        tree.remove("class/hwmon/hwmon0");
        let names: Vec<_> = sample(&mut scanner).into_iter().map(|s| s.chip).collect();
        assert_eq!(names, ["k10temp"]);
    }

    #[test]
    fn a_vanished_sensor_file_is_noticed_within_a_few_samples() {
        let tree = Sysfs::new();
        chip(
            &tree,
            "hwmon0",
            "chip",
            "pci/x",
            &[(1, "", "30000"), (2, "", "31000")],
        );
        let mut scanner = Scanner::new(tree.root().to_owned());
        assert_eq!(sample(&mut scanner).len(), 2);
        tree.remove("class/hwmon/hwmon0/temp2_input");
        // The listing of hwmon directories is unchanged, so only the failed read can tell.
        let mut samples = 1;
        while sample(&mut scanner).len() != 1 || scanner.chips[0].sensors.len() != 1 {
            samples += 1;
            assert!(samples < 20, "never rescanned");
        }
    }

    /// Temperatures only, as the service does: one `Inline` per run, over the same tree.
    pub(in crate::sysstat) fn scripted(root: &Path, reads: &Arc<AtomicU32>) -> Service {
        let (root, reads) = (root.to_owned(), Arc::clone(reads));
        Service::new("sysstat-temps", move |ctx, _commands| {
            let scanner = Mutex::new(Scanner::new(root.clone()));
            let source = Inline::new(Arc::clone(&reads), move || scanner.lock().unwrap().sample());
            run_polled(ctx, TEMPS, INTERVAL, source)
        })
        .event(TEMPS, &SystemTemps { sensors: vec![] })
    }

    fn celsius(h: &mut Harness) -> Vec<Vec<f64>> {
        h.received()
            .into_iter()
            .filter(|envelope| envelope.channel.as_deref() == Some(TEMPS))
            .map(|envelope| {
                envelope.payload["sensors"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|sensor| sensor["celsius"].as_f64().unwrap())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn samples_only_while_watched_and_publishes_only_changes() {
        testing::run(async |mut h: Harness| {
            let tree = Sysfs::new();
            chip(
                &tree,
                "hwmon0",
                "k10temp",
                "pci/0000:00:18.3",
                &[(1, "Tctl", "50000")],
            );
            let reads = Arc::new(AtomicU32::new(0));
            h.register(scripted(tree.root(), &reads));
            h.settle().await;
            h.advance(Duration::from_secs(3600)).await;
            assert_eq!(
                reads.load(Relaxed),
                0,
                "nothing reads before anyone watches"
            );

            h.subscribe(TEMPS);
            h.settle().await;
            assert_eq!(reads.load(Relaxed), 1, "the first sample is immediate");
            assert_eq!(celsius(&mut h), [[50.0]]);

            // The same readings again publish nothing; noise below a tenth doesn't either.
            h.advance(INTERVAL).await;
            tree.file("class/hwmon/hwmon0/temp1_input", "50020\n");
            h.advance(INTERVAL).await;
            assert_eq!(reads.load(Relaxed), 3);
            assert!(celsius(&mut h).is_empty());

            tree.file("class/hwmon/hwmon0/temp1_input", "51000\n");
            h.advance(INTERVAL).await;
            assert_eq!(celsius(&mut h), [[51.0]]);

            h.unsubscribe(TEMPS);
            h.settle().await;
            let stopped = reads.load(Relaxed);
            h.advance(Duration::from_secs(3600)).await;
            assert_eq!(reads.load(Relaxed), stopped, "no wake-ups once unwatched");
            assert!(h.stop(Duration::from_secs(1)).await.0);
        });
    }

    #[test]
    fn a_machine_without_sensors_publishes_one_empty_list() {
        testing::run(async |mut h: Harness| {
            let tree = Sysfs::new();
            let reads = Arc::new(AtomicU32::new(0));
            h.register(scripted(tree.root(), &reads));
            h.subscribe(TEMPS);
            h.settle().await;
            h.advance(INTERVAL * 5).await;
            let published: Vec<_> = h
                .received()
                .into_iter()
                .filter(|e| e.channel.as_deref() == Some(TEMPS))
                .collect();
            assert_eq!(published.len(), 1);
            assert_eq!(published[0].payload["sensors"], serde_json::json!([]));
            assert!(h.stop(Duration::from_secs(1)).await.0);
        });
    }

    #[test]
    fn the_real_sysfs_can_be_scanned_and_its_values_are_plausible() {
        let mut scanner = Scanner::new(SYSFS.into());
        // A CI container may have none; what it has must be sane.
        for sensor in scanner.sample().unwrap().sensors {
            assert!((-40.0..=200.0).contains(&sensor.celsius));
        }
    }
}
