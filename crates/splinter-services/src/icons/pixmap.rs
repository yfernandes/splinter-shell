//! Raw pixmaps to PNG files in the cache directory.
//!
//! Two inputs, one output:
//!
//! - [`write_argb32`] / [`write_best_argb32`]: StatusNotifierItem `IconPixmap`, big-endian ARGB32
//!   (bytes `A R G B`), a list of sizes.
//! - [`write_image_data`]: the notification `image-data` hint, RGB or RGBA bytes with a row stride.
//!
//! Both end in a PNG at `<cache_dir>/pixmaps/<hash>.png`, where the hash covers the decoded
//! pixels, so the same image from either source is one file, and a file that exists is not
//! rewritten. Files are written to a temp name and renamed, so a reader never sees half a file.
//!
//! **Blocking**: decoding, encoding and file system calls. Use `spawn_blocking`.
//!
//! The data comes from arbitrary apps, so nothing is trusted: dimensions are capped at
//! [`MAX_DIMENSION`], and every length is computed with checked arithmetic and compared with the
//! data actually received before a pixel is read.
//!
//! # Bounding the cache
//!
//! Apps can send a new image for every notification, so the directory is pruned after each new
//! file: the oldest files go until at most [`MAX_FILES`] files and [`MAX_BYTES`] bytes remain.
//! Age is the modification time, which a cache hit refreshes (at most hourly), so images still in
//! use survive. Only `*.png` files in `pixmaps/` are ever deleted, plus leftover temp files older
//! than [`STALE_TEMP`]. A path already handed to the UI can disappear after enough newer images;
//! callers should publish the path and not rely on the file living forever.

use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use image::ExtendedColorType;
use image::ImageEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};

/// Largest accepted width or height. Notification and tray icons are at most a few hundred
/// pixels; 1024 squared RGBA is 4 MiB.
pub const MAX_DIMENSION: u32 = 1024;

/// Most files kept in the cache directory.
pub const MAX_FILES: usize = 512;

/// Most bytes kept in the cache directory.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Age after which a leftover temp file (a crash mid-write) is removed.
pub const STALE_TEMP: Duration = Duration::from_secs(3600);

/// How old a cache hit's mtime must be before it is refreshed.
const TOUCH_AFTER: Duration = Duration::from_secs(3600);

const SUBDIR: &str = "pixmaps";

#[derive(Debug)]
pub enum PixmapError {
    /// Zero, negative or over [`MAX_DIMENSION`].
    BadDimensions {
        width: i32,
        height: i32,
    },
    /// Not 8 bits per sample, or channels not 3 or 4, or `has_alpha` disagrees with `channels`.
    BadFormat,
    /// Stride smaller than a row, or arithmetic overflowed.
    BadStride,
    /// Fewer bytes than the dimensions need.
    ShortData {
        need: usize,
        have: usize,
    },
    /// No usable entry in a pixmap list.
    Empty,
    Io(io::Error),
    Encode(image::ImageError),
}

impl fmt::Display for PixmapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadDimensions { width, height } => write!(f, "bad pixmap size {width}x{height}"),
            Self::BadFormat => f.write_str("unsupported pixel format"),
            Self::BadStride => f.write_str("bad row stride"),
            Self::ShortData { need, have } => write!(f, "pixmap data too short: {have} < {need}"),
            Self::Empty => f.write_str("no usable pixmap"),
            Self::Io(e) => write!(f, "pixmap file: {e}"),
            Self::Encode(e) => write!(f, "pixmap encode: {e}"),
        }
    }
}

impl std::error::Error for PixmapError {}

impl From<io::Error> for PixmapError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The notification `image-data` hint, `(iiibiiay)`.
#[derive(Debug, Clone, Copy)]
pub struct ImageData<'a> {
    pub width: i32,
    pub height: i32,
    /// Bytes from the start of one row to the next.
    pub rowstride: i32,
    pub has_alpha: bool,
    pub bits_per_sample: i32,
    pub channels: i32,
    /// RGB or RGBA bytes, in that order.
    pub data: &'a [u8],
}

/// Decoded pixels, always 8-bit RGBA.
struct Rgba {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

fn dimensions(width: i32, height: i32) -> Result<(u32, u32), PixmapError> {
    let bad = PixmapError::BadDimensions { width, height };
    let (w, h) = match (u32::try_from(width), u32::try_from(height)) {
        (Ok(w), Ok(h)) => (w, h),
        _ => return Err(bad),
    };
    if w == 0 || h == 0 || w > MAX_DIMENSION || h > MAX_DIMENSION {
        return Err(bad);
    }
    Ok((w, h))
}

/// Big-endian ARGB32, tightly packed (`A R G B` per pixel).
fn decode_argb32(width: i32, height: i32, data: &[u8]) -> Result<Rgba, PixmapError> {
    let (w, h) = dimensions(width, height)?;
    let need = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(PixmapError::BadStride)?;
    if data.len() < need {
        return Err(PixmapError::ShortData {
            need,
            have: data.len(),
        });
    }
    let mut pixels = Vec::with_capacity(need);
    for px in data[..need].as_chunks::<4>().0 {
        pixels.extend_from_slice(&[px[1], px[2], px[3], px[0]]);
    }
    Ok(Rgba {
        width: w,
        height: h,
        pixels,
    })
}

fn decode_image_data(img: &ImageData<'_>) -> Result<Rgba, PixmapError> {
    let (w, h) = dimensions(img.width, img.height)?;
    let channels = match (img.channels, img.has_alpha) {
        (3, false) => 3usize,
        (4, true) => 4usize,
        _ => return Err(PixmapError::BadFormat),
    };
    if img.bits_per_sample != 8 {
        return Err(PixmapError::BadFormat);
    }
    let row = (w as usize)
        .checked_mul(channels)
        .ok_or(PixmapError::BadStride)?;
    let stride = usize::try_from(img.rowstride).map_err(|_| PixmapError::BadStride)?;
    if stride < row {
        return Err(PixmapError::BadStride);
    }
    // The last row has no padding in practice, so it only needs `row` bytes.
    let need = (h as usize - 1)
        .checked_mul(stride)
        .and_then(|n| n.checked_add(row))
        .ok_or(PixmapError::BadStride)?;
    if img.data.len() < need {
        return Err(PixmapError::ShortData {
            need,
            have: img.data.len(),
        });
    }
    let mut pixels = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h as usize {
        let line = &img.data[y * stride..y * stride + row];
        if channels == 4 {
            pixels.extend_from_slice(line);
        } else {
            for px in line.as_chunks::<3>().0 {
                pixels.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
    }
    Ok(Rgba {
        width: w,
        height: h,
        pixels,
    })
}

/// Writes a single tray pixmap (big-endian ARGB32) and returns the PNG path. Blocking.
pub fn write_argb32(
    cache_dir: &Path,
    width: i32,
    height: i32,
    data: &[u8],
) -> Result<PathBuf, PixmapError> {
    store(cache_dir, &decode_argb32(width, height, data)?)
}

/// Picks the best of several tray pixmaps for `target` pixels and writes it. Blocking.
///
/// Entries are `(width, height, data)`. The smallest one at least `target` on both sides wins,
/// else the largest. An entry that fails validation is skipped in favour of the next best, so one
/// bad size doesn't lose the icon.
pub fn write_best_argb32(
    cache_dir: &Path,
    entries: &[(i32, i32, &[u8])],
    target: u32,
) -> Result<PathBuf, PixmapError> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    // Big enough ones first, smallest first; then the too-small ones, largest first.
    order.sort_by_key(|&i| {
        let (w, h, _) = entries[i];
        let side = i64::from(w.min(h));
        if side >= i64::from(target) {
            (0, side)
        } else {
            (1, -side)
        }
    });
    let mut last = PixmapError::Empty;
    for i in order {
        let (w, h, data) = entries[i];
        match write_argb32(cache_dir, w, h, data) {
            Ok(path) => return Ok(path),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Writes a notification `image-data` hint and returns the PNG path. Blocking.
pub fn write_image_data(cache_dir: &Path, img: &ImageData<'_>) -> Result<PathBuf, PixmapError> {
    store(cache_dir, &decode_image_data(img)?)
}

/// 128 bits from two SipHash runs with different prefixes. Not cryptographic: it only has to keep
/// unrelated images apart, and `DefaultHasher::new()` is fixed-key, so names are stable across
/// restarts of the same build.
fn content_hash(img: &Rgba) -> String {
    let run = |salt: u8| {
        let mut h = DefaultHasher::new();
        salt.hash(&mut h);
        img.width.hash(&mut h);
        img.height.hash(&mut h);
        img.pixels.hash(&mut h);
        h.finish()
    };
    format!("{:016x}{:016x}", run(1), run(2))
}

fn store(cache_dir: &Path, img: &Rgba) -> Result<PathBuf, PixmapError> {
    let dir = cache_dir.join(SUBDIR);
    let name = format!("{}.png", content_hash(img));
    let path = dir.join(&name);

    if let Ok(meta) = fs::metadata(&path)
        && meta.is_file()
        && meta.len() > 0
    {
        refresh_mtime(&path, &meta);
        return Ok(path);
    }

    fs::create_dir_all(&dir)?;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let written = write_png(&tmp, img).and_then(|()| fs::rename(&tmp, &path).map_err(Into::into));
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    prune(&dir, MAX_FILES, MAX_BYTES, SystemTime::now(), &path);
    Ok(path)
}

fn write_png(path: &Path, img: &Rgba) -> Result<(), PixmapError> {
    let file = File::create(path)?;
    let mut out = BufWriter::new(file);
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)
        .write_image(&img.pixels, img.width, img.height, ExtendedColorType::Rgba8)
        .map_err(PixmapError::Encode)?;
    let file = out
        .into_inner()
        .map_err(|e| PixmapError::Io(e.into_error()))?;
    file.sync_all()?;
    Ok(())
}

/// Marks a file recently used so pruning keeps it. Best effort.
fn refresh_mtime(path: &Path, meta: &fs::Metadata) {
    let old = meta
        .modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age > TOUCH_AFTER);
    if old && let Ok(file) = File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// Deletes the oldest `*.png` files until at most `max_files` and `max_bytes` remain, and temp
/// files older than [`STALE_TEMP`]. `keep` is never deleted, whatever its timestamp. Errors are
/// ignored: pruning is housekeeping.
fn prune(dir: &Path, max_files: usize, max_bytes: u64, now: SystemTime, keep: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".tmp") {
            if now.duration_since(mtime).is_ok_and(|age| age > STALE_TEMP) {
                let _ = fs::remove_file(&path);
            }
        } else if name.ends_with(".png") && path != keep {
            files.push((mtime, meta.len(), path));
        }
    }
    files.sort_by_key(|(mtime, _, _)| *mtime);
    // `keep` still counts toward the bounds, it just can't be chosen for deletion.
    let mut count = files.len() + 1;
    let kept_len = fs::metadata(keep).map_or(0, |m| m.len());
    let mut bytes: u64 = files.iter().map(|(_, len, _)| len).sum::<u64>() + kept_len;
    for (_, len, path) in files {
        if count <= max_files && bytes <= max_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            count -= 1;
            bytes = bytes.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::TempDir;
    use super::*;

    fn decode_png(path: &Path) -> (u32, u32, Vec<u8>) {
        let img = image::open(path).expect("valid png").into_rgba8();
        (img.width(), img.height(), img.into_raw())
    }

    /// Ported from zig-shell `notifications/types.zig`: bytes `11 22 33 44` are one big-endian
    /// ARGB32 pixel, A=0x11 R=0x22 G=0x33 B=0x44.
    #[test]
    fn big_endian_argb32_byte_order() {
        let dir = TempDir::new("argb");
        let path = write_argb32(dir.path(), 1, 1, &[0x11, 0x22, 0x33, 0x44]).unwrap();
        assert_eq!(decode_png(&path), (1, 1, vec![0x22, 0x33, 0x44, 0x11]));
    }

    #[test]
    fn argb32_ignores_trailing_bytes_and_rejects_short_data() {
        let dir = TempDir::new("argb-len");
        let ok = write_argb32(dir.path(), 1, 1, &[1, 2, 3, 4, 9, 9]).unwrap();
        assert_eq!(decode_png(&ok).2, vec![2, 3, 4, 1]);
        assert!(matches!(
            write_argb32(dir.path(), 2, 2, &[0; 15]),
            Err(PixmapError::ShortData { need: 16, have: 15 })
        ));
    }

    #[test]
    fn rejects_bad_dimensions() {
        let dir = TempDir::new("dims");
        for (w, h) in [
            (0, 1),
            (1, 0),
            (-1, 1),
            (1, -5),
            (1025, 1),
            (1, 1025),
            (i32::MAX, i32::MAX),
        ] {
            assert!(
                matches!(
                    write_argb32(dir.path(), w, h, &[0; 16]),
                    Err(PixmapError::BadDimensions { .. })
                ),
                "{w}x{h}"
            );
        }
        assert!(
            !dir.path().join("pixmaps").exists(),
            "nothing written for bad input"
        );
    }

    fn rgb(width: i32, height: i32, rowstride: i32, data: &[u8]) -> ImageData<'_> {
        ImageData {
            width,
            height,
            rowstride,
            has_alpha: false,
            bits_per_sample: 8,
            channels: 3,
            data,
        }
    }

    #[test]
    fn image_data_rgb_with_row_padding() {
        let dir = TempDir::new("rgb");
        // 2x2, stride 8 (2 padding bytes per row), last row unpadded.
        let data = [1, 2, 3, 4, 5, 6, 0xEE, 0xEE, 7, 8, 9, 10, 11, 12];
        let path = write_image_data(dir.path(), &rgb(2, 2, 8, &data)).unwrap();
        let (_, _, px) = decode_png(&path);
        assert_eq!(
            px,
            vec![1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
    }

    #[test]
    fn image_data_rgba_keeps_byte_order() {
        let dir = TempDir::new("rgba");
        let img = ImageData {
            width: 1,
            height: 1,
            rowstride: 4,
            has_alpha: true,
            bits_per_sample: 8,
            channels: 4,
            data: &[0x22, 0x33, 0x44, 0x11],
        };
        let path = write_image_data(dir.path(), &img).unwrap();
        assert_eq!(decode_png(&path).2, vec![0x22, 0x33, 0x44, 0x11]);
    }

    #[test]
    fn image_data_validation() {
        let dir = TempDir::new("val");
        let d = dir.path();
        let data = [0u8; 64];
        assert!(matches!(
            write_image_data(d, &rgb(2, 2, 5, &data)),
            Err(PixmapError::BadStride)
        ));
        assert!(matches!(
            write_image_data(d, &rgb(2, 2, -6, &data)),
            Err(PixmapError::BadStride)
        ));
        assert!(matches!(
            write_image_data(d, &rgb(2, 2, 6, &data[..11])),
            Err(PixmapError::ShortData { need: 12, have: 11 })
        ));
        // Overflowing stride must not wrap into a small `need`.
        assert!(matches!(
            write_image_data(d, &rgb(1000, 1000, i32::MAX, &data)),
            Err(PixmapError::ShortData { .. } | PixmapError::BadStride)
        ));
        let mut bad = rgb(1, 1, 3, &data);
        bad.bits_per_sample = 16;
        assert!(matches!(
            write_image_data(d, &bad),
            Err(PixmapError::BadFormat)
        ));
        let mut bad = rgb(1, 1, 3, &data);
        bad.has_alpha = true; // 3 channels with alpha flag
        assert!(matches!(
            write_image_data(d, &bad),
            Err(PixmapError::BadFormat)
        ));
        let mut bad = rgb(1, 1, 3, &data);
        bad.channels = 2;
        assert!(matches!(
            write_image_data(d, &bad),
            Err(PixmapError::BadFormat)
        ));
    }

    #[test]
    fn same_content_same_file_and_no_rewrite() {
        let dir = TempDir::new("dedupe");
        let a = write_argb32(dir.path(), 1, 1, &[0xFF, 1, 2, 3]).unwrap();
        let before = fs::metadata(&a).unwrap().modified().unwrap();
        // The same pixels through the other layout hash to the same name.
        let img = ImageData {
            width: 1,
            height: 1,
            rowstride: 4,
            has_alpha: true,
            bits_per_sample: 8,
            channels: 4,
            data: &[1, 2, 3, 0xFF],
        };
        let b = write_image_data(dir.path(), &img).unwrap();
        assert_eq!(a, b);
        assert_eq!(fs::metadata(&b).unwrap().modified().unwrap(), before);
        let c = write_argb32(dir.path(), 1, 1, &[0xFF, 1, 2, 4]).unwrap();
        assert_ne!(a, c);
        let names: Vec<_> = fs::read_dir(dir.path().join("pixmaps"))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(names.len(), 2, "no temp files left behind");
    }

    #[test]
    fn best_pixmap_prefers_smallest_big_enough_then_largest() {
        let dir = TempDir::new("best");
        let px = |n: usize| vec![0x80u8; n * n * 4];
        let (p16, p32, p64) = (px(16), px(32), px(64));
        let entries: [(i32, i32, &[u8]); 3] = [(16, 16, &p16), (64, 64, &p64), (32, 32, &p32)];
        let size_of = |path: &Path| decode_png(path).0;
        assert_eq!(
            size_of(&write_best_argb32(dir.path(), &entries, 24).unwrap()),
            32
        );
        assert_eq!(
            size_of(&write_best_argb32(dir.path(), &entries, 100).unwrap()),
            64
        );
        assert_eq!(
            size_of(&write_best_argb32(dir.path(), &entries, 1).unwrap()),
            16
        );
        assert!(matches!(
            write_best_argb32(dir.path(), &[], 24),
            Err(PixmapError::Empty)
        ));
    }

    #[test]
    fn best_pixmap_skips_invalid_entries() {
        let dir = TempDir::new("best-bad");
        let good = vec![0u8; 16 * 16 * 4];
        let entries: [(i32, i32, &[u8]); 2] = [(32, 32, &[0; 4]), (16, 16, &good)];
        let path = write_best_argb32(dir.path(), &entries, 32).unwrap();
        assert_eq!(decode_png(&path).0, 16);
    }

    #[test]
    fn prune_removes_oldest_beyond_bounds_and_only_pngs() {
        let dir = TempDir::new("prune");
        let now = SystemTime::now();
        let make = |name: &str, age_secs: u64, len: usize| {
            let path = dir.path().join(name);
            fs::write(&path, vec![0u8; len]).unwrap();
            let f = File::options().write(true).open(&path).unwrap();
            f.set_modified(now - Duration::from_secs(age_secs)).unwrap();
            path
        };
        let oldest = make("a.png", 400, 10);
        let middle = make("b.png", 300, 10);
        let newest = make("c.png", 100, 10);
        let other = make("keep.txt", 9999, 10);
        let stale_tmp = make(".x.tmp", 7200, 1);
        let fresh_tmp = make(".y.tmp", 10, 1);

        prune(dir.path(), 2, u64::MAX, now, &newest);
        assert!(!oldest.exists() && middle.exists() && newest.exists());
        assert!(other.exists() && fresh_tmp.exists() && !stale_tmp.exists());

        prune(dir.path(), usize::MAX, 10, now, &newest);
        assert!(
            !middle.exists() && newest.exists(),
            "byte bound keeps the newest"
        );
        prune(dir.path(), usize::MAX, u64::MAX, now, &newest);
        assert!(newest.exists());
    }

    #[test]
    fn writing_prunes_the_directory() {
        let dir = TempDir::new("bound");
        let sub = dir.path().join("pixmaps");
        fs::create_dir_all(&sub).unwrap();
        for i in 0..MAX_FILES + 10 {
            fs::write(sub.join(format!("{i:040}.png")), b"x").unwrap();
        }
        let path = write_argb32(dir.path(), 1, 1, &[1, 2, 3, 4]).unwrap();
        assert!(path.exists(), "the new file survives its own prune");
        let count = fs::read_dir(&sub).unwrap().count();
        assert!(count <= MAX_FILES, "{count}");
    }
}
