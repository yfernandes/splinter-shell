//! Where each animation's frame time goes. A run is a stretch of
//! back-to-back frames; its summary is for logging when the surface goes idle.

use std::time::Duration;

/// One frame's cost per phase.
#[derive(Debug, Clone, Copy, Default)]
pub struct Frame {
    /// Time since the previous frame callback.
    pub interval: Duration,
    /// QuickJS: `requestAnimationFrame` callbacks and the updates they make.
    pub js: Duration,
    /// Blitz: style, layout and transforms.
    pub resolve: Duration,
    /// Blitz paint plus the renderer, including the present.
    pub paint: Duration,
}

#[derive(Default)]
pub struct FrameStats {
    frames: Vec<Frame>,
}

impl FrameStats {
    pub fn push(&mut self, frame: Frame) {
        self.frames.push(frame);
    }

    /// Summarise and clear the run. `None` if it was too short to be an animation.
    pub fn finish(&mut self) -> Option<String> {
        let frames = std::mem::take(&mut self.frames);
        if frames.len() < 10 {
            return None;
        }
        let column = |name: &str, pick: fn(&Frame) -> Duration| {
            let mut ms: Vec<f64> = frames
                .iter()
                .map(|f| pick(f).as_secs_f64() * 1000.0)
                .collect();
            ms.sort_by(f64::total_cmp);
            let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
            format!("{name} {:.2}/{:.2}/{:.2}", at(0.5), at(0.95), at(1.0))
        };
        // A gap over 1.5 periods of a 60 Hz output missed at least one vblank.
        let late = frames
            .iter()
            .filter(|f| f.interval.as_secs_f64() * 1000.0 > 1.5 * 1000.0 / 60.0)
            .count();
        Some(format!(
            "{} frames, {late} late (>25 ms), p50/p95/max ms: {}, {}, {}, {}, {}",
            frames.len(),
            column("interval", |f| f.interval),
            column("js", |f| f.js),
            column("resolve", |f| f.resolve),
            column("paint", |f| f.paint),
            column("work", |f| f.js + f.resolve + f.paint),
        ))
    }
}
