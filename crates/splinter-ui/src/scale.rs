//! Output scale: how many buffer pixels a surface draws per logical pixel.
//!
//! With `wp_fractional_scale_v1` and `wp_viewporter` the compositor sends the preferred scale in
//! 120ths; the buffer is drawn at the physical size and the viewport maps it back onto the
//! logical size. Without them the scale is the integer `wl_surface` buffer scale. Either way the
//! UI sees logical pixels: layout, pointer positions and input regions are all surface-local
//! logical coordinates, and only the buffer and the painter work in physical pixels.

/// The denominator `wp_fractional_scale_v1.preferred_scale` uses.
pub const DENOMINATOR: u32 = 120;

/// A scale factor, stored as 120ths so it compares exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scale(u32);

impl Default for Scale {
    fn default() -> Self {
        Self::ONE
    }
}

impl Scale {
    pub const ONE: Scale = Scale(DENOMINATOR);

    /// From `wp_fractional_scale_v1.preferred_scale`. Zero, which no compositor should send, is 1.
    pub fn from_120ths(numerator: u32) -> Self {
        if numerator == 0 {
            Self::ONE
        } else {
            Self(numerator)
        }
    }

    /// From the integer `wl_surface.preferred_buffer_scale` or `wl_output.scale`. Below 1 is 1.
    pub fn from_integer(factor: i32) -> Self {
        Self(
            u32::try_from(factor.max(1))
                .unwrap_or(1)
                .saturating_mul(DENOMINATOR),
        )
    }

    pub fn factor(self) -> f64 {
        f64::from(self.0) / f64::from(DENOMINATOR)
    }

    /// The buffer size for a surface of `logical` size. The protocol rounds half away from zero.
    pub fn buffer_size(self, logical: (u32, u32)) -> (u32, u32) {
        (self.to_physical(logical.0), self.to_physical(logical.1))
    }

    /// One logical length in physical pixels, rounded half away from zero.
    pub fn to_physical(self, logical: u32) -> u32 {
        let scaled = u64::from(logical) * u64::from(self.0);
        let rounded = (scaled + u64::from(DENOMINATOR / 2)) / u64::from(DENOMINATOR);
        u32::try_from(rounded).unwrap_or(u32::MAX)
    }

    /// A physical position in logical pixels. Nothing needs it at runtime yet: `wl_pointer` and
    /// Blitz's hit testing already work in logical pixels.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn to_logical(self, physical: f64) -> f64 {
        physical / self.factor()
    }
}

/// How a surface tells the compositor about its scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `wp_viewporter` destination at the logical size, buffer scale 1.
    Viewport,
    /// `wl_surface.set_buffer_scale`, whole numbers only.
    BufferScale,
}

impl Mode {
    pub fn new(fractional: bool) -> Self {
        if fractional {
            Mode::Viewport
        } else {
            Mode::BufferScale
        }
    }

    /// The scale actually drawn at: buffer scale can only express whole numbers, so a fraction
    /// rounds up (sharper, then downscaled by the compositor) in that mode.
    pub fn effective(self, scale: Scale) -> Scale {
        match self {
            Mode::Viewport => scale,
            Mode::BufferScale => Scale(scale.0.div_ceil(DENOMINATOR) * DENOMINATOR),
        }
    }

    /// The `wl_surface.set_buffer_scale` value.
    pub fn buffer_scale(self, scale: Scale) -> i32 {
        match self {
            Mode::Viewport => 1,
            Mode::BufferScale => (self.effective(scale).0 / DENOMINATOR) as i32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractions_come_in_120ths() {
        assert_eq!(Scale::from_120ths(180).factor(), 1.5);
        assert_eq!(Scale::from_120ths(150).factor(), 1.25);
        assert_eq!(Scale::from_120ths(0), Scale::ONE);
        assert_eq!(Scale::from_integer(2), Scale::from_120ths(240));
        assert_eq!(Scale::from_integer(0), Scale::ONE);
        assert_eq!(Scale::from_integer(-3), Scale::ONE);
    }

    #[test]
    fn buffer_size_rounds_half_away_from_zero() {
        let s15 = Scale::from_120ths(180);
        assert_eq!(s15.buffer_size((1920, 40)), (2880, 60));
        // 33 * 1.5 = 49.5 -> 50.
        assert_eq!(s15.to_physical(33), 50);
        // 1.25: 41 * 1.25 = 51.25 -> 51; 42 * 1.25 = 52.5 -> 53.
        let s125 = Scale::from_120ths(150);
        assert_eq!(s125.to_physical(41), 51);
        assert_eq!(s125.to_physical(42), 53);
        assert_eq!(Scale::ONE.buffer_size((48, 1200)), (48, 1200));
        assert_eq!(Scale::from_integer(2).buffer_size((48, 1200)), (96, 2400));
        // An odd 120th, as some compositors send.
        assert_eq!(Scale::from_120ths(121).to_physical(1200), 1210);
    }

    #[test]
    fn huge_sizes_saturate() {
        assert_eq!(Scale::from_120ths(u32::MAX).to_physical(u32::MAX), u32::MAX);
    }

    #[test]
    fn physical_positions_map_back_to_logical() {
        assert_eq!(Scale::from_120ths(180).to_logical(75.0), 50.0);
        assert_eq!(Scale::from_integer(2).to_logical(10.0), 5.0);
        assert_eq!(Scale::ONE.to_logical(7.5), 7.5);
    }

    #[test]
    fn buffer_scale_mode_rounds_fractions_up() {
        let mode = Mode::new(false);
        assert_eq!(mode, Mode::BufferScale);
        assert_eq!(
            mode.effective(Scale::from_120ths(150)),
            Scale::from_integer(2)
        );
        assert_eq!(mode.buffer_scale(Scale::from_120ths(180)), 2);
        assert_eq!(mode.buffer_scale(Scale::from_integer(3)), 3);
        assert_eq!(mode.buffer_scale(Scale::ONE), 1);
    }

    #[test]
    fn viewport_mode_keeps_the_fraction_at_buffer_scale_1() {
        let mode = Mode::new(true);
        let s = Scale::from_120ths(150);
        assert_eq!(mode.effective(s), s);
        assert_eq!(mode.buffer_scale(s), 1);
    }
}
