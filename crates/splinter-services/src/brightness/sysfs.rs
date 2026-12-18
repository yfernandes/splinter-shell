//! Pure sysfs brightness device discovery, reading, and value conversion.

use std::fmt;
use std::path::{Path, PathBuf};

use splinter_ipc::schema::brightness::BrightnessState;

/// Kind of sysfs brightness device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    /// Display backlight under `backlight/`.
    Screen,
    /// Keyboard backlight under `leds/`.
    Keyboard,
}

/// Discovered sysfs brightness device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Kind of brightness device.
    pub kind: DeviceKind,
    /// Sysfs device directory name.
    pub name: String,
    /// Full path to the sysfs device directory.
    pub path: PathBuf,
}

/// Device selection overrides for sysfs discovery.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Preferred screen backlight device name, if configured.
    pub screen_device: Option<String>,
    /// Preferred keyboard backlight device name, if configured.
    pub keyboard_device: Option<String>,
}

/// Error returned when discovering or reading sysfs brightness devices.
#[derive(Debug)]
pub enum SysfsError {
    /// An I/O error occurred while accessing a sysfs path.
    Io {
        /// Path where the I/O error occurred.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// A sysfs brightness value was invalid or could not be normalized.
    InvalidBrightness {
        /// Path to the sysfs file, if applicable.
        path: Option<PathBuf>,
        /// Reason the brightness value is invalid.
        detail: String,
    },
}

impl SysfsError {
    fn with_path(self, path: PathBuf) -> Self {
        match self {
            Self::Io { source, .. } => Self::Io { path, source },
            Self::InvalidBrightness { detail, .. } => Self::InvalidBrightness {
                path: Some(path),
                detail,
            },
        }
    }
}

impl fmt::Display for SysfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "sysfs I/O error at {}: {source}", path.display())
            }
            Self::InvalidBrightness {
                path: Some(path),
                detail,
            } => {
                write!(f, "invalid brightness at {}: {detail}", path.display())
            }
            Self::InvalidBrightness { path: None, detail } => {
                write!(f, "invalid brightness: {detail}")
            }
        }
    }
}

impl std::error::Error for SysfsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::InvalidBrightness { .. } => None,
        }
    }
}

/// Discovers screen and keyboard brightness devices under `root`.
pub fn discover(root: &Path, options: &Options) -> Result<Vec<Device>, SysfsError> {
    let mut devices = Vec::new();
    discover_kind(
        &mut devices,
        root,
        "backlight",
        DeviceKind::Screen,
        options.screen_device.as_deref(),
    )?;
    discover_kind(
        &mut devices,
        root,
        "leds",
        DeviceKind::Keyboard,
        options.keyboard_device.as_deref(),
    )?;
    Ok(devices)
}

/// Reads the current and maximum brightness of `device` from sysfs.
///
/// A raw value above the maximum is clamped to it.
pub fn read_device(device: &Device) -> Result<BrightnessState, SysfsError> {
    let raw = read_uint_at(&device.path, "brightness")?;
    let max_path = device.path.join("max_brightness");
    let max = read_uint_path(&max_path)?;
    let value = normalized(raw, max).map_err(|err| err.with_path(max_path))?;
    Ok(BrightnessState {
        value,
        raw: raw.min(max),
        max,
        device: device.name.clone(),
    })
}

/// Parses an unsigned integer from sysfs text, trimming surrounding whitespace.
pub fn parse_uint(text: &str) -> Result<u32, SysfsError> {
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(SysfsError::InvalidBrightness {
            path: None,
            detail: "expected unsigned integer".to_owned(),
        });
    }
    trimmed
        .parse::<u32>()
        .map_err(|_| SysfsError::InvalidBrightness {
            path: None,
            detail: "integer out of range".to_owned(),
        })
}

/// Converts a raw brightness value to `[0.0, 1.0]`, clamping values above `max`.
pub fn normalized(raw: u32, max: u32) -> Result<f64, SysfsError> {
    if max == 0 {
        return Err(SysfsError::InvalidBrightness {
            path: None,
            detail: "max brightness is zero".to_owned(),
        });
    }
    if raw >= max {
        return Ok(1.0);
    }
    Ok(f64::from(raw) / f64::from(max))
}

/// Converts a normalized brightness value in `[0.0, 1.0]` to a raw integer in `[0, max]`.
pub fn normalized_to_raw(value: f64, max: u32) -> u32 {
    if max == 0 || value.is_nan() {
        return 0;
    }
    let clamped = value.clamp(0.0, 1.0);
    let scaled = (clamped * f64::from(max)).round();
    scaled as u32
}

fn discover_kind(
    devices: &mut Vec<Device>,
    root: &Path,
    class_name: &str,
    kind: DeviceKind,
    configured: Option<&str>,
) -> Result<(), SysfsError> {
    let class_path = root.join(class_name);
    let entries = match std::fs::read_dir(&class_path) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(SysfsError::Io {
                path: class_path,
                source,
            });
        }
    };

    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| SysfsError::Io {
            path: class_path.clone(),
            source,
        })?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if kind == DeviceKind::Keyboard && !name.contains("kbd_backlight") {
            continue;
        }
        // Devices are directories (symlinks to them in a real sysfs); skip stray files.
        if !entry.path().is_dir() {
            continue;
        }
        names.push(name.to_owned());
    }

    names.sort();

    for name in names {
        if let Some(want) = configured
            && name != want
        {
            continue;
        }

        let path = class_path.join(&name);
        devices.push(Device { kind, name, path });

        if configured.is_none() {
            break;
        }
    }

    Ok(())
}

fn read_uint_at(dir_path: &Path, file_name: &str) -> Result<u32, SysfsError> {
    let path = dir_path.join(file_name);
    read_uint_path(&path)
}

fn read_uint_path(path: &Path) -> Result<u32, SysfsError> {
    let contents = std::fs::read_to_string(path).map_err(|source| SysfsError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_uint(&contents).map_err(|err| err.with_path(path.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "splinter-brightness-sysfs-test-{}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write_file(&self, rel: &str, contents: &str) {
            let full = self.path.join(rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(full, contents).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn parse_uint_accepts_sysfs_whitespace() {
        assert_eq!(parse_uint("42\n").unwrap(), 42);
        assert_eq!(parse_uint(" 7 \t\n").unwrap(), 7);
        assert!(matches!(
            parse_uint("\n"),
            Err(SysfsError::InvalidBrightness { .. })
        ));
        assert!(matches!(
            parse_uint("nope\n"),
            Err(SysfsError::InvalidBrightness { .. })
        ));
    }

    #[test]
    fn normalization_clamps_values_and_rejects_zero_max() {
        assert!((normalized(50, 100).unwrap() - 0.5).abs() < 0.0001);
        assert!(matches!(
            normalized(1, 0),
            Err(SysfsError::InvalidBrightness { .. })
        ));
        assert!((normalized(11, 10).unwrap() - 1.0).abs() < 0.0001);

        assert_eq!(normalized_to_raw(-1.0, 100), 0);
        assert_eq!(normalized_to_raw(0.375, 100), 38);
        assert_eq!(normalized_to_raw(2.0, 100), 100);
        assert_eq!(normalized_to_raw(f64::NAN, 100), 0);
    }

    #[test]
    fn discover_finds_screen_and_keyboard_devices() {
        let tmp = TempDir::new();
        tmp.write_file("backlight/intel_backlight/brightness", "40\n");
        tmp.write_file("backlight/intel_backlight/max_brightness", "100\n");
        tmp.write_file("leds/asus::kbd_backlight/brightness", "1\n");
        tmp.write_file("leds/asus::kbd_backlight/max_brightness", "3\n");
        std::fs::create_dir_all(tmp.path().join("leds/input3::capslock")).unwrap();

        let devices = discover(tmp.path(), &Options::default()).unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].kind, DeviceKind::Screen);
        assert_eq!(devices[0].name, "intel_backlight");
        assert_eq!(devices[1].kind, DeviceKind::Keyboard);
        assert_eq!(devices[1].name, "asus::kbd_backlight");

        let screen = read_device(&devices[0]).unwrap();
        assert!((screen.value - 0.4).abs() < 0.0001);
        assert_eq!(
            screen,
            BrightnessState {
                value: screen.value,
                raw: 40,
                max: 100,
                device: "intel_backlight".to_owned(),
            }
        );
    }

    #[test]
    fn discover_skips_files_and_read_clamps_raw_to_max() {
        let tmp = TempDir::new();
        tmp.write_file("backlight/00-metadata", "not a device\n");
        tmp.write_file("backlight/intel_backlight/brightness", "11\n");
        tmp.write_file("backlight/intel_backlight/max_brightness", "10\n");

        let devices = discover(tmp.path(), &Options::default()).unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "intel_backlight");

        let screen = read_device(&devices[0]).unwrap();
        assert_eq!((screen.raw, screen.max), (10, 10));
        assert!((screen.value - 1.0).abs() < 0.0001);
    }

    #[test]
    fn discover_uses_configured_device_name() {
        let tmp = TempDir::new();
        tmp.write_file("backlight/acpi_video0/brightness", "5\n");
        tmp.write_file("backlight/intel_backlight/brightness", "50\n");

        let options = Options {
            screen_device: Some("intel_backlight".to_owned()),
            keyboard_device: None,
        };
        let devices = discover(tmp.path(), &options).unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].kind, DeviceKind::Screen);
        assert_eq!(devices[0].name, "intel_backlight");
    }

    #[test]
    fn discover_returns_no_device_when_configured_name_is_missing() {
        let tmp = TempDir::new();
        tmp.write_file("backlight/intel_backlight/brightness", "50\n");

        let options = Options {
            screen_device: Some("amdgpu_bl0".to_owned()),
            keyboard_device: None,
        };
        let devices = discover(tmp.path(), &options).unwrap();
        assert!(devices.is_empty());
    }

    #[test]
    fn discover_picks_first_name_in_sorted_order() {
        let tmp = TempDir::new();
        tmp.write_file("backlight/nvidia_0/brightness", "10\n");
        tmp.write_file("backlight/amdgpu_bl1/brightness", "20\n");
        tmp.write_file("backlight/intel_backlight/brightness", "30\n");

        let devices = discover(tmp.path(), &Options::default()).unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "amdgpu_bl1");
    }

    #[test]
    fn discover_ignores_missing_class_directory() {
        let tmp = TempDir::new();
        tmp.write_file("leds/tpacpi::kbd_backlight/brightness", "1\n");

        let devices = discover(tmp.path(), &Options::default()).unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].kind, DeviceKind::Keyboard);
        assert_eq!(devices[0].name, "tpacpi::kbd_backlight");
    }
}
