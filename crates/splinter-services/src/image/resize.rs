//! Decoding, resizing and encoding: the part of the image cache that costs memory and time.
//!
//! **Blocking**, and meant for `spawn_blocking`. Everything that is not a decoder call or a file
//! write is a plain function with a test.
//!
//! # Memory
//!
//! A decoded 8K frame is large (7680 x 4320 is 33 million pixels: 133 MB as RGBA, 100 MB as RGB),
//! so the pipeline keeps one copy of the source and no more:
//!
//! - Decoder limits ([`MAX_SOURCE_PIXELS`], [`MAX_DECODE_BYTES`], [`MAX_SOURCE_SIDE`]) are checked
//!   from the header, before the pixel buffer is allocated. A decompression bomb is refused for
//!   what its header claims.
//! - The decoded buffer is handed to the resizer as it is, and alpha is premultiplied in place.
//! - `crop` does not scale to a cover size first (as zig did): the resizer is given a crop box
//!   over the source and writes the target size directly.
//!
//! The extra copies are only for the unusual inputs: a 16-bit or grey source is converted to 8-bit
//! RGB(A), and an EXIF orientation that turns the picture by 90 degrees rotates a copy.

use std::fs::File;
use std::io::{self, BufReader, Write};
use std::path::Path;

use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, MulDiv, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::metadata::Orientation;
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageError, ImageReader, Limits,
};

use super::key::FillMode;

/// Most pixels a source may have: 8192 x 8192, which covers 8K wallpapers.
pub const MAX_SOURCE_PIXELS: u64 = 64 * 1024 * 1024;

/// Most bytes the decoded source may take, as the decoder reports them (16-bit sources count
/// double). Two workers at this limit stay under 800 MB.
pub const MAX_DECODE_BYTES: u64 = 384 * 1024 * 1024;

/// Longest source side. Rejects a 1 x 60000 strip that [`MAX_SOURCE_PIXELS`] would let through.
pub const MAX_SOURCE_SIDE: u32 = 16384;

/// Longest target side, and most target pixels (8K).
pub const MAX_TARGET_SIDE: u32 = 8192;
pub const MAX_TARGET_PIXELS: u64 = 8192 * 4608;

#[derive(Debug)]
pub enum RenderError {
    Io(io::Error),
    /// A truncated, corrupt or unsupported file.
    Decode(ImageError),
    /// The header asks for more than the limits allow.
    TooLarge {
        width: u32,
        height: u32,
        bytes: u64,
    },
    /// The resizer refused its input. Not expected: sizes are checked before.
    Resize(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "reading the source: {e}"),
            Self::Decode(e) => write!(f, "decoding the source: {e}"),
            Self::TooLarge {
                width,
                height,
                bytes,
            } => write!(
                f,
                "the source is too large ({width}x{height}, {bytes} bytes)"
            ),
            Self::Resize(e) => write!(f, "resizing: {e}"),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<io::Error> for RenderError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<ImageError> for RenderError {
    fn from(e: ImageError) -> Self {
        Self::Decode(e)
    }
}

/// 8-bit pixels, RGB or RGBA, row by row with no padding.
#[derive(Debug, PartialEq, Eq)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub alpha: bool,
    pub pixels: Vec<u8>,
}

impl Raster {
    pub fn write_png(&self, out: impl Write) -> Result<(), ImageError> {
        let color = if self.alpha {
            ExtendedColorType::Rgba8
        } else {
            ExtendedColorType::Rgb8
        };
        // Fast: a wallpaper is read once per change and the file is a throwaway.
        PngEncoder::new_with_quality(out, CompressionType::Fast, PngFilter::Adaptive).write_image(
            &self.pixels,
            self.width,
            self.height,
            color,
        )
    }
}

/// Whether a target is one the cache accepts: at least 1 pixel, at most 8K.
pub fn target_ok(width: i64, height: i64) -> Option<(u32, u32)> {
    let w = u32::try_from(width)
        .ok()
        .filter(|w| (1..=MAX_TARGET_SIDE).contains(w))?;
    let h = u32::try_from(height)
        .ok()
        .filter(|h| (1..=MAX_TARGET_SIDE).contains(h))?;
    (u64::from(w) * u64::from(h) <= MAX_TARGET_PIXELS).then_some((w, h))
}

/// The size of the result, given the source and the target box. Both are at least 1 pixel.
///
/// `crop` and `stretch` fill the box. `fit` keeps the aspect ratio inside it, so one side can be
/// smaller, and never below 1 pixel however thin the source is. All three scale up as well as
/// down, as zig did.
pub fn output_size(src_w: u32, src_h: u32, w: u32, h: u32, mode: FillMode) -> (u32, u32) {
    match mode {
        FillMode::Crop | FillMode::Stretch => (w, h),
        FillMode::Fit => {
            let (sw, sh) = (u128::from(src_w), u128::from(src_h));
            let (bw, bh) = (u128::from(w), u128::from(h));
            // Same side limits as comparing the aspect ratios, without dividing.
            let scaled = |side: u128, num: u128, den: u128| {
                u32::try_from(((side * num + den / 2) / den).max(1)).unwrap_or(u32::MAX)
            };
            if sw * bh <= sh * bw {
                (scaled(sw, bh, sh).min(w), h)
            } else {
                (w, scaled(sh, bw, sw).min(h))
            }
        }
    }
}

/// Reads and decodes `path`, refusing what the limits forbid before the pixels are allocated.
/// The format comes from the content, not the extension. An animated file gives its first frame.
pub fn decode(path: &Path) -> Result<DynamicImage, RenderError> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);

    let mut reader = ImageReader::new(BufReader::new(File::open(path)?)).with_guessed_format()?;
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;

    let (width, height) = decoder.dimensions();
    let bytes = decoder.total_bytes();
    if u64::from(width) * u64::from(height) > MAX_SOURCE_PIXELS || bytes > MAX_DECODE_BYTES {
        return Err(RenderError::TooLarge {
            width,
            height,
            bytes,
        });
    }
    // An unreadable orientation is a picture that is not turned.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)?;
    if orientation != Orientation::NoTransforms {
        img.apply_orientation(orientation);
    }
    Ok(img)
}

/// Resizes `img` into a [`Raster`] of [`output_size`].
///
/// Alpha is premultiplied before the resize and divided out after. Without that, the colour of a
/// fully transparent pixel (often black, or whatever the editor left there) bleeds into its
/// opaque neighbours and gives edges a dark or tinted fringe.
pub fn resize(img: DynamicImage, w: u32, h: u32, mode: FillMode) -> Result<Raster, RenderError> {
    let alpha = img.has_alpha();
    let (src_w, src_h) = (img.width(), img.height());
    let (pixels, pixel_type) = if alpha {
        (img.into_rgba8().into_raw(), PixelType::U8x4)
    } else {
        (img.into_rgb8().into_raw(), PixelType::U8x3)
    };
    let (out_w, out_h) = output_size(src_w, src_h, w, h, mode);

    // The same size needs no resampling, and the premultiply round trip would cost colour in
    // translucent pixels. A crop to the same size has the same aspect ratio, so it is the whole
    // picture.
    if (out_w, out_h) == (src_w, src_h) {
        return Ok(Raster {
            width: src_w,
            height: src_h,
            alpha,
            pixels,
        });
    }

    let fail = |e: &dyn std::fmt::Display| RenderError::Resize(e.to_string());
    let mut src = Image::from_vec_u8(src_w, src_h, pixels, pixel_type).map_err(|e| fail(&e))?;
    let mul_div = MulDiv::new();
    if alpha {
        mul_div
            .multiply_alpha_inplace(&mut src)
            .map_err(|e| fail(&e))?;
    }

    let mut options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
        // Done above, in place, rather than in a second copy of the source.
        .use_alpha(false);
    if mode == FillMode::Crop {
        options = options.fit_into_destination(Some((0.5, 0.5)));
    }
    let mut dst = Image::new(out_w, out_h, pixel_type);
    Resizer::new()
        .resize(&src, &mut dst, &options)
        .map_err(|e| fail(&e))?;
    drop(src);
    if alpha {
        mul_div
            .divide_alpha_inplace(&mut dst)
            .map_err(|e| fail(&e))?;
    }
    Ok(Raster {
        width: out_w,
        height: out_h,
        alpha,
        pixels: dst.into_vec(),
    })
}

/// Decodes `path` and resizes it.
pub fn render(path: &Path, w: u32, h: u32, mode: FillMode) -> Result<Raster, RenderError> {
    resize(decode(path)?, w, h, mode)
}

#[cfg(test)]
mod tests {
    use image::{ImageBuffer, Rgb, Rgba};

    use super::*;

    fn rgb(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(ImageBuffer::from_fn(w, h, |x, y| Rgb(f(x, y))))
    }

    fn rgba(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> DynamicImage {
        DynamicImage::ImageRgba8(ImageBuffer::from_fn(w, h, |x, y| Rgba(f(x, y))))
    }

    fn at(r: &Raster, x: u32, y: u32) -> &[u8] {
        let n = if r.alpha { 4 } else { 3 };
        let i = (y as usize * r.width as usize + x as usize) * n;
        &r.pixels[i..i + n]
    }

    #[test]
    fn crop_fills_the_box_exactly_from_a_wider_or_taller_source() {
        for (sw, sh) in [(400, 100), (100, 400), (300, 300), (1000, 1), (1, 1000)] {
            let out = resize(rgb(sw, sh, |_, _| [9, 9, 9]), 64, 48, FillMode::Crop).unwrap();
            assert_eq!((out.width, out.height), (64, 48), "{sw}x{sh}");
            assert_eq!(out.pixels.len(), 64 * 48 * 3);
        }
    }

    #[test]
    fn crop_keeps_the_centre_and_cuts_the_sides() {
        // Left third red, middle green, right third blue; a square cut of a 3:1 strip is the
        // middle.
        let src = rgb(300, 100, |x, _| match x / 100 {
            0 => [255, 0, 0],
            1 => [0, 255, 0],
            _ => [0, 0, 255],
        });
        let out = resize(src, 50, 50, FillMode::Crop).unwrap();
        assert_eq!(at(&out, 25, 25), [0, 255, 0]);
        // The resampling filter reads a few pixels past the crop box, so the outermost columns
        // pick up a little of the neighbours. They are still the middle third's colour.
        for x in [0, 49] {
            let px = at(&out, x, 25);
            assert!(px[1] > 200 && px[0] < 40 && px[2] < 40, "x={x} {px:?}");
        }
    }

    #[test]
    fn fit_keeps_the_aspect_ratio_inside_the_box() {
        let out = resize(rgb(400, 100, |_, _| [1, 2, 3]), 100, 100, FillMode::Fit).unwrap();
        assert_eq!((out.width, out.height), (100, 25));
        let out = resize(rgb(100, 400, |_, _| [1, 2, 3]), 100, 100, FillMode::Fit).unwrap();
        assert_eq!((out.width, out.height), (25, 100));
        let out = resize(rgb(300, 200, |_, _| [1, 2, 3]), 90, 90, FillMode::Fit).unwrap();
        assert_eq!((out.width, out.height), (90, 60));
    }

    #[test]
    fn stretch_ignores_the_aspect_ratio() {
        let out = resize(rgb(400, 100, |_, _| [1, 2, 3]), 30, 70, FillMode::Stretch).unwrap();
        assert_eq!((out.width, out.height), (30, 70));
    }

    #[test]
    fn output_size_per_mode_including_extreme_ratios() {
        use FillMode::*;
        assert_eq!(output_size(1920, 1080, 100, 100, Crop), (100, 100));
        assert_eq!(output_size(1920, 1080, 100, 100, Stretch), (100, 100));
        assert_eq!(output_size(1920, 1080, 100, 100, Fit), (100, 56));
        // A hairline stays one pixel thick, never zero.
        assert_eq!(output_size(10_000, 1, 100, 100, Fit), (100, 1));
        assert_eq!(output_size(1, 10_000, 100, 100, Fit), (1, 100));
        assert_eq!(output_size(16384, 1, 1, 1, Fit), (1, 1));
        // Same ratio as the box fills it.
        assert_eq!(output_size(200, 100, 40, 20, Fit), (40, 20));
        // Rounds to the nearest pixel: a square into a 3 x 2 box is 2 x 2.
        assert_eq!(output_size(1, 1, 3, 2, Fit), (2, 2));
    }

    #[test]
    fn a_target_beyond_the_source_scales_up_in_every_mode() {
        let src = || rgb(10, 5, |x, y| [(x * 20) as u8, (y * 40) as u8, 0]);
        let out = resize(src(), 100, 100, FillMode::Crop).unwrap();
        assert_eq!((out.width, out.height), (100, 100));
        let out = resize(src(), 100, 100, FillMode::Fit).unwrap();
        assert_eq!((out.width, out.height), (100, 50));
        let out = resize(src(), 100, 100, FillMode::Stretch).unwrap();
        assert_eq!((out.width, out.height), (100, 100));
    }

    #[test]
    fn the_same_size_is_copied_not_resampled() {
        let src = rgba(7, 5, |x, y| [x as u8 * 30, y as u8 * 40, 99, 77]);
        let expected = src.to_rgba8().into_raw();
        for mode in [FillMode::Crop, FillMode::Fit, FillMode::Stretch] {
            let out = resize(src.clone(), 7, 5, mode).unwrap();
            assert_eq!(out.pixels, expected, "{mode:?}");
        }
    }

    #[test]
    fn targets_of_zero_negative_or_beyond_8k_are_refused() {
        assert_eq!(target_ok(1, 1), Some((1, 1)));
        assert_eq!(target_ok(1920, 1080), Some((1920, 1080)));
        assert_eq!(target_ok(7680, 4320), Some((7680, 4320)));
        assert_eq!(target_ok(0, 100), None);
        assert_eq!(target_ok(100, 0), None);
        assert_eq!(target_ok(-1, 100), None);
        assert_eq!(target_ok(100, -5), None);
        assert_eq!(target_ok(8193, 10), None);
        assert_eq!(target_ok(8192, 8192), None);
        assert_eq!(target_ok(i64::MAX, 1), None);
    }

    #[test]
    fn alpha_edges_keep_the_opaque_colour() {
        // Left half opaque red, right half fully transparent but blue underneath. Resampled
        // naively the blue leaks into the edge pixels.
        let src = rgba(64, 8, |x, _| {
            if x < 32 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 0]
            }
        });
        let out = resize(src, 16, 2, FillMode::Stretch).unwrap();
        assert!(out.alpha);
        let mut partial = 0;
        for x in 0..out.width {
            let px = at(&out, x, 0);
            if px[3] > 8 {
                // Where there is any coverage the colour is the red's, not a mix.
                assert!(px[0] >= 250 && px[2] <= 4, "x={x} {px:?}");
            }
            if px[3] > 8 && px[3] < 247 {
                partial += 1;
            }
        }
        assert!(
            partial >= 1,
            "no pixel was on the edge, the test checks nothing"
        );
        assert_eq!(at(&out, 0, 0), [255, 0, 0, 255]);
        assert_eq!(at(&out, 15, 0)[3], 0);
    }

    #[test]
    fn a_half_transparent_flat_colour_stays_that_colour() {
        let src = rgba(40, 40, |_, _| [200, 100, 50, 128]);
        let out = resize(src, 10, 10, FillMode::Stretch).unwrap();
        let px = at(&out, 5, 5);
        for (got, want) in px.iter().zip([200u8, 100, 50, 128]) {
            assert!(got.abs_diff(want) <= 2, "{px:?}");
        }
    }

    #[test]
    fn an_opaque_image_has_no_alpha_channel_in_the_result() {
        let out = resize(rgb(20, 20, |_, _| [5, 6, 7]), 10, 10, FillMode::Crop).unwrap();
        assert!(!out.alpha);
        assert_eq!(out.pixels.len(), 10 * 10 * 3);
    }

    #[test]
    fn a_png_comes_back_with_the_pixels_it_was_given() {
        let out = resize(
            rgba(8, 8, |x, _| [x as u8, 0, 0, 255]),
            4,
            4,
            FillMode::Stretch,
        )
        .unwrap();
        let mut bytes = Vec::new();
        out.write_png(&mut bytes).unwrap();
        let back = image::load_from_memory(&bytes).unwrap().into_rgba8();
        assert_eq!(back.dimensions(), (4, 4));
        assert_eq!(back.into_raw(), out.pixels);
    }
}
