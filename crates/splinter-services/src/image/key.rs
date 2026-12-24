//! Which file in the cache a request maps to.
//!
//! The name covers everything that changes the output: the source path, the source's modification
//! time (nanoseconds) and size, the target size and the fill mode. A source that is edited, or
//! replaced by another file at the same path, therefore has a new name, and the old entry is simply
//! never asked for again. (zig keyed on path, size and mode only, so an edited wallpaper kept its
//! stale thumbnail.)
//!
//! Pure: no file system access except [`Stamp::of`], which only reads metadata.

use std::collections::hash_map::DefaultHasher;
use std::fs::Metadata;
use std::hash::{Hash, Hasher};
use std::time::UNIX_EPOCH;

/// How the source is made to fit the target box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FillMode {
    /// Scale to cover the box, then cut the centre. The output is exactly the box.
    Crop,
    /// Scale to fit inside the box and keep the aspect ratio. The output is smaller than the box
    /// on one side, not padded.
    Fit,
    /// Scale to exactly the box and ignore the aspect ratio.
    Stretch,
}

impl FillMode {
    /// Reads the mode a shell sent.
    ///
    /// zig's names are `crop`, `fit` and `stretch`; the schema's examples say `cover` and
    /// `contain`, so those are accepted as the same modes. Anything else is `crop`, as in zig, so
    /// a shell written for it keeps working.
    pub fn parse(name: &str) -> Self {
        match name {
            "fit" | "contain" => Self::Fit,
            "stretch" => Self::Stretch,
            _ => Self::Crop,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Crop => "crop",
            Self::Fit => "fit",
            Self::Stretch => "stretch",
        }
    }
}

/// The parts of a source file that say whether it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stamp {
    /// Nanoseconds since the Unix epoch, negative before it.
    pub mtime_ns: i128,
    pub size: u64,
}

impl Stamp {
    /// `None` when the file system has no modification time. Such a source can't be told apart
    /// from an edited one, so it isn't cached.
    pub fn of(meta: &Metadata) -> Option<Self> {
        let mtime_ns = match meta.modified().ok()?.duration_since(UNIX_EPOCH) {
            Ok(after) => i128::try_from(after.as_nanos()).ok()?,
            Err(before) => -i128::try_from(before.duration().as_nanos()).ok()?,
        };
        Some(Self {
            mtime_ns,
            size: meta.len(),
        })
    }
}

/// The cache file name for a request: `<32 hex>-<w>x<h>-<mode>.png`.
///
/// The hash is 128 bits from two SipHash runs with different salts. Not cryptographic: it only
/// has to keep unrelated requests apart, and a collision serves a wrong thumbnail, not anything
/// worse. `DefaultHasher::new()` has fixed keys, so names are stable across restarts of the same
/// build; a toolchain upgrade that changes SipHash only turns every entry into a miss.
pub fn file_name(path: &str, stamp: Stamp, width: u32, height: u32, mode: FillMode) -> String {
    let run = |salt: u8| {
        let mut h = DefaultHasher::new();
        salt.hash(&mut h);
        path.hash(&mut h);
        stamp.hash(&mut h);
        width.hash(&mut h);
        height.hash(&mut h);
        mode.hash(&mut h);
        h.finish()
    };
    format!(
        "{:016x}{:016x}-{width}x{height}-{}.png",
        run(1),
        run(2),
        mode.name()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMP: Stamp = Stamp {
        mtime_ns: 1_700_000_000_123_456_789,
        size: 4096,
    };

    fn name(path: &str, stamp: Stamp, w: u32, h: u32, mode: FillMode) -> String {
        file_name(path, stamp, w, h, mode)
    }

    #[test]
    fn the_same_request_has_the_same_name() {
        assert_eq!(
            name(
                "/home/user/wallpaper.jpg",
                STAMP,
                1920,
                1080,
                FillMode::Crop
            ),
            name(
                "/home/user/wallpaper.jpg",
                STAMP,
                1920,
                1080,
                FillMode::Crop
            )
        );
    }

    #[test]
    fn a_name_is_a_hash_the_size_and_the_mode() {
        let n = name("/img.png", STAMP, 1920, 1080, FillMode::Fit);
        assert!(n.ends_with("-1920x1080-fit.png"), "{n}");
        assert_eq!(n.find('-'), Some(32));
        assert!(n[..32].bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn different_fill_modes_differ() {
        let crop = name("/img.png", STAMP, 100, 100, FillMode::Crop);
        let fit = name("/img.png", STAMP, 100, 100, FillMode::Fit);
        let stretch = name("/img.png", STAMP, 100, 100, FillMode::Stretch);
        assert_ne!(crop[..32], fit[..32]);
        assert_ne!(crop[..32], stretch[..32]);
        assert_ne!(fit[..32], stretch[..32]);
    }

    #[test]
    fn different_sizes_differ() {
        let a = name("/img.png", STAMP, 100, 100, FillMode::Stretch);
        assert_ne!(a, name("/img.png", STAMP, 200, 100, FillMode::Stretch));
        assert_ne!(a, name("/img.png", STAMP, 100, 200, FillMode::Stretch));
        // 12 x 3 and 1 x 23 must not run together.
        assert_ne!(
            name("/a", STAMP, 12, 3, FillMode::Crop),
            name("/a", STAMP, 1, 23, FillMode::Crop)
        );
    }

    #[test]
    fn a_source_changed_on_disk_gets_a_new_name() {
        let before = name("/img.png", STAMP, 64, 64, FillMode::Crop);
        let touched = Stamp {
            mtime_ns: STAMP.mtime_ns + 1,
            ..STAMP
        };
        let grown = Stamp {
            size: STAMP.size + 1,
            ..STAMP
        };
        assert_ne!(
            before[..32],
            name("/img.png", touched, 64, 64, FillMode::Crop)[..32]
        );
        assert_ne!(
            before[..32],
            name("/img.png", grown, 64, 64, FillMode::Crop)[..32]
        );
        assert_ne!(
            before[..32],
            name("/other.png", STAMP, 64, 64, FillMode::Crop)[..32]
        );
    }

    #[test]
    fn fill_mode_names_and_aliases() {
        assert_eq!(FillMode::parse("fit"), FillMode::Fit);
        assert_eq!(FillMode::parse("contain"), FillMode::Fit);
        assert_eq!(FillMode::parse("stretch"), FillMode::Stretch);
        assert_eq!(FillMode::parse("crop"), FillMode::Crop);
        assert_eq!(FillMode::parse("cover"), FillMode::Crop);
        // Unknown means crop, as in zig.
        assert_eq!(FillMode::parse("unknown"), FillMode::Crop);
        assert_eq!(FillMode::parse(""), FillMode::Crop);
    }

    #[test]
    fn a_stamp_comes_from_the_file_metadata() {
        let dir = std::env::temp_dir().join(format!("splinter-image-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.bin");
        std::fs::write(&file, b"12345").unwrap();
        let stamp = Stamp::of(&std::fs::metadata(&file).unwrap()).unwrap();
        assert_eq!(stamp.size, 5);
        assert!(stamp.mtime_ns > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
