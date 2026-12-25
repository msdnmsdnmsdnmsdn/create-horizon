//! 应力：转速源提供容量，负载方块消耗影响。
//!
//! 对应 Create：
//! - `StressCapacity`：转速源每 RPM 提供的应力容量（`getStressCapacity()`）
//! - `StressImpact`：负载每 RPM 消耗的应力（`getStressImpact()`）
//! - 网络总消耗 > 总容量时整张网络停转（`RotationPropagator.handleRemoved` / `KineticNetwork.calculateStress`）

/// 应力影响（负载）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StressImpact(pub f32);

impl StressImpact {
    pub const ZERO: Self = Self(0.0);

    /// 在给定转速下实际消耗的应力：`impact * |rpm|`。
    pub fn at(self, rpm: f32) -> f32 {
        self.0 * rpm.abs()
    }
}

/// 应力容量（转速源）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StressCapacity(pub f32);

impl StressCapacity {
    pub const ZERO: Self = Self(0.0);

    /// 在给定转速下提供的容量：`capacity * |rpm|`。
    pub fn at(self, rpm: f32) -> f32 {
        self.0 * rpm.abs()
    }
}

/// 一张动力网络的应力账本。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StressBalance {
    pub capacity: f32,
    pub impact: f32,
}

impl StressBalance {
    pub fn new(capacity: f32, impact: f32) -> Self {
        Self { capacity, impact }
    }

    /// 把每个转速源 / 负载按其转速换算后累加。
    ///
    /// `sources`: (容量系数, 该源转速)；`loads`: (影响系数, 该负载转速)。
    pub fn from_rpm<'a>(
        sources: impl IntoIterator<Item = (StressCapacity, f32)>,
        loads: impl IntoIterator<Item = (StressImpact, f32)>,
    ) -> Self {
        let capacity = sources.into_iter().map(|(c, rpm)| c.at(rpm)).sum();
        let impact = loads.into_iter().map(|(i, rpm)| i.at(rpm)).sum();
        Self { capacity, impact }
    }

    /// 剩余应力百分比；100 = 刚好满负荷，负数为过载。
    pub fn percent(&self) -> f32 {
        if self.capacity <= 0.0 {
            return 0.0;
        }
        (1.0 - self.impact / self.capacity) * 100.0
    }

    pub fn overloaded(&self) -> bool {
        self.impact > self.capacity
    }

    /// 过载后整张网络停转（转速清零）。
    pub fn is_stalled(&self) -> bool {
        self.overloaded()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stress_scales_with_rpm() {
        // 16 RPM 的 32 容量水车：512 容量；压印机 8 影响 @ 16 RPM：128 消耗
        let b = StressBalance::from_rpm([(StressCapacity(32.0), 16.0)], [(StressImpact(8.0), 16.0)]);
        assert_eq!(b.capacity, 512.0);
        assert_eq!(b.impact, 128.0);
        assert!(!b.overloaded());
        assert_eq!(b.percent(), 75.0);
    }

    #[test]
    fn overloaded_network_stalls() {
        let b = StressBalance::new(100.0, 150.0);
        assert!(b.overloaded());
        assert!(b.is_stalled());
        assert_eq!(b.percent(), -50.0);
    }

    #[test]
    fn no_capacity_reads_zero_percent() {
        assert_eq!(StressBalance::new(0.0, 10.0).percent(), 0.0);
    }
}