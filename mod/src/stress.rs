//! 应力（ROADMAP P1，对应 Create `StressImpact` / `StressCapacity`）。
//!
//! Create 的每台机器在转动时消耗应力（stress impact），转速源提供应力容量；
//! 网络总消耗 > 总容量时整张网络停转。这是一个只跟「网络内方块集合」有关的纯计算，
//! 很适合先写纯 Rust 单测，再接进方块实体 tick。

/// 应力影响（RPM 为 1 时的 base value，实际消耗 = base × |rpm|）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StressImpact(pub f32);

/// 转速源提供的应力容量（与转速成正比，Create 里用 `getStressCapacity`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StressCapacity(pub f32);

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

    /// 剩余应力（百分比，100 = 刚好满负荷；<0 为过载）。
    pub fn percent(&self) -> f32 {
        if self.capacity <= 0.0 {
            return 0.0;
        }
        (1.0 - self.impact / self.capacity) * 100.0
    }

    pub fn overloaded(&self) -> bool {
        self.impact > self.capacity
    }
}