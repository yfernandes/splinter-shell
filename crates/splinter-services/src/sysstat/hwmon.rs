//! Sysfs reading shared by the GPU and temperature channels.
//!
//! Everything here takes paths, so a test can point it at a fake tree.

use std::io;
use std::path::Path;

use super::round;

/// Below this a reading is a broken sensor, not weather. Chips report -273 or -128 for "no
/// sensor" and 255 or 65261 for "no data".
const COLDEST: f64 = -40.0;
const HOTTEST: f64 = 200.0;

/// Samples between two rescans that were asked for by a failed read. A sensor that fails for good
/// (some wifi chips answer `ENODEV` while the interface is down) must not make every sample a
/// full scan.
const SAMPLES_BETWEEN_RESCANS: u32 = 10;

/// Why a reading was left out.
pub(super) struct Unreadable {
    /// The file or device is gone, which means the cached layout may be stale.
    pub gone: bool,
    pub reason: String,
}

/// One file, trimmed. Sysfs values end with a newline.
pub(super) fn read_text(path: &Path) -> io::Result<String> {
    Ok(std::fs::read_to_string(path)?.trim().to_owned())
}

/// A temperature file in millidegrees, as degrees with one decimal.
///
/// A value outside -40 to 200 degrees is refused: the kernel has no way to say "no sensor" except
/// by returning a number that doesn't make sense.
pub(super) fn read_celsius(path: &Path) -> Result<f64, Unreadable> {
    let text = read_text(path).map_err(|err| Unreadable {
        gone: err.kind() == io::ErrorKind::NotFound || err.raw_os_error() == Some(libc::ENODEV),
        reason: err.to_string(),
    })?;
    let millidegrees: i64 = text.parse().map_err(|_| Unreadable {
        gone: false,
        reason: format!("not a number: {text:?}"),
    })?;
    // Sysfs values fit an `i32` in practice, so the cast is exact.
    let degrees = millidegrees as f64 / 1000.0;
    if (COLDEST..=HOTTEST).contains(&degrees) {
        Ok(round(degrees))
    } else {
        Err(Unreadable {
            gone: false,
            reason: format!("{degrees} degrees is not plausible"),
        })
    }
}

/// Whether reading the device's attributes is free. A runtime-suspended device (a discrete GPU
/// the system powered down) is woken by most reads of its hwmon and usage files, which costs
/// power and, for a GPU, can take a second. So those are left alone until something else wakes
/// it.
///
/// `unsupported` means runtime power management is off and the device is always on. A device
/// without the file isn't power managed. Checking the file doesn't wake the device. The state can
/// change right after, so this lowers the chance of a wake-up rather than ruling it out.
pub(super) fn awake(device: &Path) -> bool {
    match read_text(&device.join("power/runtime_status")) {
        Ok(status) => matches!(status.as_str(), "active" | "unsupported"),
        Err(_) => true,
    }
}

/// Entry names of `dir` accepted by `keep`, sorted. A directory that doesn't exist is empty: the
/// machine has no such devices.
pub(super) fn list(dir: &Path, keep: impl Fn(&str) -> bool) -> io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut names = Vec::new();
    for entry in entries {
        // An entry that vanishes while listing is a device that went away.
        let Ok(entry) = entry else { continue };
        if let Some(name) = entry.file_name().to_str()
            && keep(name)
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// The `N` of `tempN_input`.
pub(super) fn temp_index(file: &str) -> Option<u32> {
    file.strip_prefix("temp")?
        .strip_suffix("_input")?
        .parse()
        .ok()
}

/// When to look at the device list again.
///
/// A scan costs a directory listing plus a few reads per device, so it runs when the listing
/// changed (a device came or went, or hwmon numbers shifted after a resume) and, rate limited,
/// when a cached path stopped existing.
#[derive(Default)]
pub(super) struct Rescan {
    requested: bool,
    samples: u32,
}

impl Rescan {
    /// Asks for a scan at the next opportunity.
    pub(super) fn request(&mut self) {
        self.requested = true;
    }

    #[cfg(test)]
    pub(super) fn is_requested(&self) -> bool {
        self.requested
    }

    /// Call once per sample. Returns whether to scan now.
    pub(super) fn due(&mut self, listing_changed: bool) -> bool {
        self.samples = self.samples.saturating_add(1);
        let due = listing_changed || (self.requested && self.samples >= SAMPLES_BETWEEN_RESCANS);
        if due {
            *self = Self::default();
        }
        due
    }
}

/// A fake sysfs tree in a temp dir for tests.
#[cfg(test)]
pub(super) mod fake {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

    use crate::sysstat::Reading;

    static NEXT: AtomicU64 = AtomicU64::new(0);

    pub(crate) struct Sysfs {
        root: PathBuf,
    }

    impl Sysfs {
        pub(crate) fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "splinter-sysstat-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        pub(crate) fn root(&self) -> &Path {
            &self.root
        }

        pub(crate) fn file(&self, rel: &str, contents: &str) {
            let full = self.root.join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, contents).unwrap();
        }

        /// A symlink with `target` verbatim, as sysfs has them (relative).
        pub(crate) fn link(&self, rel: &str, target: &str) {
            let full = self.root.join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(target, full).unwrap();
        }

        pub(crate) fn rename(&self, from: &str, to: &str) {
            std::fs::rename(self.root.join(from), self.root.join(to)).unwrap();
        }

        pub(crate) fn remove(&self, rel: &str) {
            let full = self.root.join(rel);
            if std::fs::symlink_metadata(&full).unwrap().is_dir() {
                std::fs::remove_dir_all(full).unwrap();
            } else {
                std::fs::remove_file(full).unwrap();
            }
        }
    }

    /// A source that reads inline, so paused time stays in charge, and counts its reads.
    pub(crate) struct Inline<T> {
        read: Box<dyn Fn() -> Result<T, String>>,
        pub(crate) reads: Arc<AtomicU32>,
    }

    impl<T> Inline<T> {
        pub(crate) fn new(
            reads: Arc<AtomicU32>,
            read: impl Fn() -> Result<T, String> + 'static,
        ) -> Self {
            Self {
                read: Box::new(read),
                reads,
            }
        }
    }

    impl<T> Reading<T> for Inline<T> {
        async fn sample(&self) -> Result<T, String> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            (self.read)()
        }
    }

    impl Drop for Sysfs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Sysfs;
    use super::*;

    #[test]
    fn temperatures_are_millidegrees_with_one_decimal() {
        let tree = Sysfs::new();
        tree.file("a", "45678\n");
        tree.file("b", "-5000\n");
        assert!((read_celsius(&tree.root().join("a")).ok().unwrap() - 45.7).abs() < 1e-9);
        assert!((read_celsius(&tree.root().join("b")).ok().unwrap() + 5.0).abs() < 1e-9);
    }

    #[test]
    fn absurd_and_broken_readings_are_refused_with_a_reason() {
        let tree = Sysfs::new();
        for (name, contents) in [
            ("cold", "-273150\n"),
            ("hot", "201000\n"),
            ("unset", "65261850\n"),
            ("text", "n/a\n"),
            ("empty", ""),
        ] {
            tree.file(name, contents);
            let err = read_celsius(&tree.root().join(name)).err().unwrap();
            assert!(!err.reason.is_empty() && !err.gone, "{name}");
        }
        // The limits themselves are fine.
        tree.file("edge", "200000\n");
        assert!(read_celsius(&tree.root().join("edge")).is_ok());
        let missing = read_celsius(&tree.root().join("missing")).err().unwrap();
        assert!(missing.gone);
    }

    #[test]
    fn only_an_active_or_unmanaged_device_is_read() {
        let tree = Sysfs::new();
        assert!(awake(tree.root()), "no power file: not power managed");
        for (status, expected) in [
            ("active", true),
            ("unsupported", true),
            ("suspended", false),
            ("suspending", false),
            ("resuming", false),
            ("error", false),
        ] {
            tree.file("power/runtime_status", &format!("{status}\n"));
            assert_eq!(awake(tree.root()), expected, "{status}");
        }
    }

    #[test]
    fn a_failed_read_asks_for_a_scan_but_not_on_every_sample() {
        let mut rescan = Rescan::default();
        assert!(!rescan.due(false));
        assert!(rescan.due(true), "a changed listing scans at once");
        rescan.request();
        let mut waited = 0;
        while !rescan.due(false) {
            waited += 1;
        }
        assert_eq!(waited, SAMPLES_BETWEEN_RESCANS - 1);
        assert!(!rescan.due(false), "the request was consumed");
    }

    #[test]
    fn temp_files_are_told_apart() {
        assert_eq!(temp_index("temp1_input"), Some(1));
        assert_eq!(temp_index("temp12_input"), Some(12));
        assert_eq!(temp_index("temp1_crit"), None);
        assert_eq!(temp_index("tempx_input"), None);
        assert_eq!(temp_index("fan1_input"), None);
    }
}
