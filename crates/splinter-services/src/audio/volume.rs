//! Perceptual and linear PipeWire volume conversions.

/// Convert a linear PipeWire volume to a perceptual value.
///
/// The linear value is clamped to `0.0..=1.5`, the range [`linear_volume`] produces, so a
/// bogus infinite reading can't reach the bus, where JSON would write it as `null`.
pub fn perceptual_volume(linear: f32) -> f64 {
    if linear.is_nan() || linear <= 0.0 {
        return 0.0;
    }
    f64::from(linear.min(1.5)).cbrt()
}

/// Convert a perceptual UI volume to a linear PipeWire volume clamped to `0.0..=1.5`.
pub fn linear_volume(perceptual: f64) -> f32 {
    if perceptual.is_nan() {
        return 0.0;
    }
    let linear = perceptual * perceptual * perceptual;
    linear.clamp(0.0, 1.5) as f32
}

#[cfg(test)]
mod tests {
    use super::{linear_volume, perceptual_volume};

    #[test]
    fn perceptual_volume_round_trips() {
        for linear in [0.0_f32, 0.125, 0.5, 1.0] {
            let visual = perceptual_volume(linear);
            let back = linear_volume(visual);
            assert!(
                (linear - back).abs() < 1e-6,
                "expected {linear}, got {back}"
            );
        }
    }

    #[test]
    fn perceptual_volume_stays_finite() {
        assert!(perceptual_volume(f32::INFINITY).is_finite());
        assert!((perceptual_volume(f32::INFINITY) - perceptual_volume(1.5)).abs() < 1e-9);
    }

    #[test]
    fn perceptual_volume_boundary_values() {
        assert!((perceptual_volume(0.0) - 0.0).abs() < 1e-9);
        assert!((perceptual_volume(1.0) - 1.0).abs() < 1e-9);
        assert!((perceptual_volume(0.5) - 0.793_700_525_984_099_7).abs() < 1e-9);
        assert_eq!(perceptual_volume(f32::NAN), 0.0);
        assert_eq!(perceptual_volume(-0.5), 0.0);
    }

    #[test]
    fn linear_volume_clamps_to_ceiling() {
        assert_eq!(linear_volume(2.0), 1.5);
        assert_eq!(linear_volume(-1.0), 0.0);
        assert_eq!(linear_volume(f64::NAN), 0.0);
    }
}
