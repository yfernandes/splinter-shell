//! CPU utilization from two samples of the aggregate `/proc/stat` line.

use procfs::CpuTime;

/// Jiffies from the aggregate CPU line, reduced to what the percentage needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSample {
    pub total: u64,
    pub idle: u64,
}

impl From<&CpuTime> for CpuSample {
    /// `guest` and `guest_nice` are left out: the kernel already counts them in `user` and `nice`.
    fn from(time: &CpuTime) -> Self {
        let optional = |value: Option<u64>| value.unwrap_or(0);
        // Time doing nothing: idle and waiting for I/O.
        let idle = time.idle + optional(time.iowait);
        let total = time.user
            + time.nice
            + time.system
            + time.idle
            + optional(time.iowait)
            + optional(time.irq)
            + optional(time.softirq)
            + optional(time.steal);
        Self { total, idle }
    }
}

/// CPU usage from 0 to 100 between two samples.
///
/// Gives 0 when the counters didn't move forward, such as identical samples or a wrap.
pub fn percent(prev: CpuSample, curr: CpuSample) -> f64 {
    if curr.total <= prev.total {
        return 0.0;
    }
    let total = curr.total - prev.total;
    let idle = curr.idle.saturating_sub(prev.idle);
    if total <= idle {
        return 0.0;
    }
    (total - idle) as f64 / total as f64 * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn sample(total: u64, idle: u64) -> CpuSample {
        CpuSample { total, idle }
    }

    #[test]
    fn normal_delta() {
        // 100 jiffies passed, 70 of them idle.
        let got = percent(sample(1000, 800), sample(1100, 870));
        assert!((got - 30.0).abs() < 0.001, "{got}");
    }

    #[test]
    fn identical_samples() {
        let same = sample(1000, 800);
        assert!(percent(same, same).abs() < f64::EPSILON);
    }

    #[test]
    fn fully_busy() {
        let got = percent(sample(1000, 500), sample(1200, 500));
        assert!((got - 100.0).abs() < 0.001, "{got}");
    }

    #[test]
    fn a_counter_going_backwards_is_zero_not_a_panic() {
        assert!(percent(sample(1000, 800), sample(900, 900)).abs() < f64::EPSILON);
    }
}
