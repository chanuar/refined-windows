use crate::usage::Percent;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemUsage {
    pub cpu: Option<Percent>,
    pub memory: Option<Memory>,
    pub gpu: Option<Gpu>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub used_bytes: u64,
    pub total_bytes: u64,
}

impl Memory {
    pub const fn from_total_and_available(total_bytes: u64, available_bytes: u64) -> Self {
        Self {
            used_bytes: total_bytes.saturating_sub(available_bytes),
            total_bytes,
        }
    }

    pub fn used_percent(self) -> Option<Percent> {
        ratio_percent(self.used_bytes, self.total_bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Gpu {
    pub name: Option<String>,
    pub temperature_celsius: Option<u32>,
    pub usage: Option<Percent>,
    pub memory_used_bytes: Option<u64>,
    pub memory_total_bytes: Option<u64>,
}

/// Cumulative processor times in 100 ns ticks, as `GetSystemTimes` reports them:
/// `kernel` already includes `idle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

impl CpuTimes {
    pub fn busy_percent_since(self, earlier: Self) -> Option<Percent> {
        let idle = self.idle.checked_sub(earlier.idle)?;
        let kernel = self.kernel.checked_sub(earlier.kernel)?;
        let user = self.user.checked_sub(earlier.user)?;
        let total = kernel.checked_add(user)?;
        let busy = total.checked_sub(idle)?;
        ratio_percent(busy, total)
    }
}

const HUNDREDTHS_PER_WHOLE: u128 = 10_000;

fn ratio_percent(part: u64, whole: u64) -> Option<Percent> {
    if whole == 0 || part > whole {
        return None;
    }
    let hundredths = u128::from(part) * HUNDREDTHS_PER_WHOLE / u128::from(whole);
    let hundredths = u32::try_from(hundredths).ok()?;
    Percent::new(f64::from(hundredths) / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICKS_PER_SECOND: u64 = 10_000_000;

    fn times(idle: u64, kernel: u64, user: u64) -> CpuTimes {
        CpuTimes { idle, kernel, user }
    }

    fn percent(value: f64) -> Percent {
        Percent::new(value).expect("finite test value")
    }

    #[test]
    fn cpu_is_busy_for_the_share_of_time_not_idle() {
        let earlier = times(0, 0, 0);
        let later = times(
            6 * TICKS_PER_SECOND,
            8 * TICKS_PER_SECOND,
            2 * TICKS_PER_SECOND,
        );
        assert_eq!(later.busy_percent_since(earlier), Some(percent(40.0)));
    }

    #[test]
    fn cpu_counts_kernel_time_that_is_not_idle_as_busy() {
        let earlier = times(100, 200, 300);
        let later = times(100, 300, 300);
        assert_eq!(later.busy_percent_since(earlier), Some(percent(100.0)));
    }

    #[test]
    fn cpu_fully_idle_is_zero() {
        let earlier = times(1_000, 1_000, 500);
        let later = times(3_000, 3_000, 500);
        assert_eq!(later.busy_percent_since(earlier), Some(Percent::ZERO));
    }

    #[test]
    fn cpu_keeps_two_decimals() {
        let earlier = times(0, 0, 0);
        let later = times(2, 3, 0);
        assert_eq!(later.busy_percent_since(earlier), Some(percent(33.33)));
    }

    #[test]
    fn cpu_without_elapsed_time_has_no_value() {
        let same = times(10, 20, 30);
        assert_eq!(same.busy_percent_since(same), None);
    }

    #[test]
    fn cpu_counters_going_backwards_have_no_value() {
        let earlier = times(10, 20, 30);
        let later = times(5, 25, 35);
        assert_eq!(later.busy_percent_since(earlier), None);
    }

    #[test]
    fn cpu_idle_above_total_has_no_value() {
        let earlier = times(0, 0, 0);
        let later = times(10, 5, 2);
        assert_eq!(later.busy_percent_since(earlier), None);
    }

    #[test]
    fn cpu_survives_counters_near_the_top_of_u64() {
        let earlier = times(u64::MAX - 10, u64::MAX - 10, 0);
        let later = times(u64::MAX - 5, u64::MAX, 0);
        assert_eq!(later.busy_percent_since(earlier), Some(percent(50.0)));
    }

    #[test]
    fn memory_used_is_total_minus_available() {
        let memory = Memory::from_total_and_available(16_000, 4_000);
        assert_eq!(
            memory,
            Memory {
                used_bytes: 12_000,
                total_bytes: 16_000,
            }
        );
        assert_eq!(memory.used_percent(), Some(percent(75.0)));
    }

    #[test]
    fn memory_available_above_total_is_none_used() {
        let memory = Memory::from_total_and_available(1_000, 2_000);
        assert_eq!(memory.used_bytes, 0);
        assert_eq!(memory.used_percent(), Some(Percent::ZERO));
    }

    #[test]
    fn memory_without_total_has_no_percent() {
        assert_eq!(Memory::from_total_and_available(0, 0).used_percent(), None);
    }

    #[test]
    fn memory_percent_handles_large_machines() {
        let total = 2 * 1024 * 1024 * 1024 * 1024;
        let memory = Memory::from_total_and_available(total, total / 4);
        assert_eq!(memory.used_percent(), Some(percent(75.0)));
    }
}
