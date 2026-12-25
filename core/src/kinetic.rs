//! 转速网络传播：Create `RotationPropagator` / `KineticNetwork` 的纯逻辑版本。
//!
//! 模型：
//! - 每个方块实体是一张图里的一个 [`RotationNode`]（节点）。
//! - 两个相邻、能传动的方块之间是一条 [`Edge`]，带**带符号**的传动比
//!   `ratio`：`speed_b = speed_a * ratio`。
//!   - 传动杆 ↔ 传动杆、齿轮 ↔ 同轴：`1.0`
//!   - 小齿轮 ↔ 大齿轮啮合：`-2.0`（反向，按半径比缩放；Create 的 `getRotationSpeedModifier` 返回负数表示反向）
//! - 节点可以挂一个转速源 [`RotationSource`] 或一个应力负载 [`StressImpact`]。
//! - 一张连通图（一个网络）里：
//!   1. 从转速源出发 BFS，按 `ratio` 推出每个节点的期望转速；
//!   2. 任何环/多源推出的转速与已赋值不一致 ⇒ 网络**冲突**，整体停转；
//!   3. 按实际转速算应力（容量 / 消耗），过载 ⇒ 整体停转（保留账本用于护目镜读数）。
//!
//! 这里不碰世界：调用方（`mod/` 里的 BlockEntityPart）负责把世界里的方块、朝向、连接关系
//! 组装成 [`KinematicGraph`]，跑完再把 `states[i].rpm` 写回对应方块实体。

use crate::stress::{StressBalance, StressCapacity, StressImpact};

/// 节点编号（`KinematicGraph::nodes` 的下标）。
pub type NodeId = usize;

/// 转速，单位 RPM；正负代表绕轴的两个方向（Create 的 `speed`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rpm(pub f32);

impl Rpm {
    pub const ZERO: Self = Self(0.0);

    pub fn abs(self) -> f32 {
        self.0.abs()
    }

    pub fn is_zero(self) -> bool {
        self.0.abs() < 1e-3
    }

    pub fn is_close(self, other: f32) -> bool {
        (self.0 - other).abs() < 1e-3
    }
}

/// 坐标轴方向，方便从方块状态（`axis=x|y|z`）映射。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// 六个朝向里的一个（轴向传动时用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl Dir {
    pub fn axis(self) -> Axis {
        match self {
            Dir::PosX | Dir::NegX => Axis::X,
            Dir::PosY | Dir::NegY => Axis::Y,
            Dir::PosZ | Dir::NegZ => Axis::Z,
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Dir::PosX => Dir::NegX,
            Dir::NegX => Dir::PosX,
            Dir::PosY => Dir::NegY,
            Dir::NegY => Dir::PosY,
            Dir::PosZ => Dir::NegZ,
            Dir::NegZ => Dir::PosZ,
        }
    }
}

/// 转速源类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// 创造马达：无限应力（不参与容量求和）。
    Creative,
    /// 水车、风车、手摇曲柄、蒸汽引擎等：有应力容量。
    Capacity,
}

/// 一个转速源。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotationSource {
    pub kind: SourceKind,
    /// 该源希望自己转到的 RPM。
    pub rpm: f32,
    /// 每 RPM 提供的应力容量（`Creative` 忽略）。
    pub capacity: StressCapacity,
}

impl RotationSource {
    pub fn creative(rpm: f32) -> Self {
        Self {
            kind: SourceKind::Creative,
            rpm,
            capacity: StressCapacity::ZERO,
        }
    }

    pub fn capacity(rpm: f32, capacity: StressCapacity) -> Self {
        Self {
            kind: SourceKind::Capacity,
            rpm,
            capacity,
        }
    }
}

/// 图里的一个节点（通常对应一格方块实体）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RotationNode {
    pub source: Option<RotationSource>,
    /// 该方块的应力影响系数（传动杆/齿轮为 0；机器非 0）。
    pub impact: StressImpact,
    /// 预留：调用方自己的标识（方块坐标、实体句柄的索引等）。
    pub tag: u32,
}

impl RotationNode {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_source(mut self, source: RotationSource) -> Self {
        self.source = Some(source);
        self
    }

    pub fn with_impact(mut self, impact: StressImpact) -> Self {
        self.impact = impact;
        self
    }

    pub fn with_tag(mut self, tag: u32) -> Self {
        self.tag = tag;
        self
    }
}

/// 一条传动边：`speed[b] = speed[a] * ratio`。同一个节点对的边无序。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub a: NodeId,
    pub b: NodeId,
    pub ratio: f32,
}

impl Edge {
    pub fn new(a: NodeId, b: NodeId, ratio: f32) -> Self {
        Self { a, b, ratio }
    }

    /// 同轴/直接传动。
    pub fn direct(a: NodeId, b: NodeId) -> Self {
        Self::new(a, b, 1.0)
    }

    /// 齿轮啮合：反向，按传动比缩放 `ratio`（如 0.5 表示从齿轮到对方转速乘 -0.5）。
    pub fn meshed(a: NodeId, b: NodeId, ratio: f32) -> Self {
        Self::new(a, b, -ratio)
    }
}

/// 节点在一次传播后的状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeState {
    /// 最终转速（停转时为 0）。
    pub rpm: Rpm,
    pub status: NodeStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeStatus {
    /// 正常转动。
    Running,
    /// 没有转速源。
    #[default]
    Idle,
    /// 传动环/多源给出矛盾转速，停转。
    Conflicted,
    /// 应力过载，停转。
    Overstressed,
}

/// 每个连通分量（一个动力网络）的汇总。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NetworkSummary {
    pub status: NodeStatus,
    pub stress: StressBalance,
    pub node_count: usize,
}

/// 一次传播的完整结果。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Propagation {
    pub states: Vec<NodeState>,
    pub networks: Vec<NetworkSummary>,
}

/// 转速网络图。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct KinematicGraph {
    pub nodes: Vec<RotationNode>,
    pub edges: Vec<Edge>,
}

impl KinematicGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, node: RotationNode) -> NodeId {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    pub fn add_edge(&mut self, edge: Edge) {
        self.edges.push(edge);
    }

    pub fn connect(&mut self, a: NodeId, b: NodeId, ratio: f32) {
        self.add_edge(Edge::new(a, b, ratio));
    }

    /// 计算所有网络的转速、冲突与应力，不改动 `self`。
    pub fn propagate(&self) -> Propagation {
        let n = self.nodes.len();
        let mut adj: Vec<Vec<(NodeId, f32)>> = vec![Vec::new(); n];
        for e in &self.edges {
            if e.a >= n || e.b >= n || e.a == e.b {
                continue;
            }
            adj[e.a].push((e.b, e.ratio));
            adj[e.b].push((e.a, 1.0 / e.ratio));
        }

        let mut states = vec![
            NodeState {
                rpm: Rpm::ZERO,
                status: NodeStatus::Idle,
            };
            n
        ];
        let mut visited = vec![false; n];
        let mut networks = Vec::new();

        for start in 0..n {
            if visited[start] {
                continue;
            }
            // BFS 收集连通分量，同时按第一条路给每个节点算相对转速。
            let mut component = Vec::new();
            let mut implied = vec![f32::NAN; n]; // 相对分量根的转速比例
            let mut queue = std::collections::VecDeque::new();
            visited[start] = true;
            implied[start] = 1.0;
            queue.push_back(start);
            let mut conflicted = false;

            while let Some(u) = queue.pop_front() {
                component.push(u);
                for &(v, ratio) in &adj[u] {
                    let expect = implied[u] * ratio;
                    if !visited[v] {
                        visited[v] = true;
                        implied[v] = expect;
                        queue.push_back(v);
                    } else if (implied[v] - expect).abs() > 1e-3 {
                        // 环上的传动比乘积 ≠ 1：Create 里这种网络会卡死
                        conflicted = true;
                    }
                }
            }

            // 选一个转速源作为基准；多源必须给出同一比例下的转速。
            let mut base: Option<(NodeId, f32)> = None; // (源节点, 该节点应有的转速)
            for &u in &component {
                let Some(src) = self.nodes[u].source else {
                    continue;
                };
                match base {
                    None => base = Some((u, src.rpm)),
                    Some((b, b_rpm)) => {
                        let expect_u = b_rpm * implied[u] / implied[b];
                        if (expect_u - src.rpm).abs() > 1e-2 {
                            conflicted = true;
                        }
                    }
                }
            }

            let mut summary = NetworkSummary {
                status: NodeStatus::Idle,
                stress: StressBalance::default(),
                node_count: component.len(),
            };

            let Some((b, b_rpm)) = base else {
                // 没有转速源：全部分量节点保持 0 转速
                networks.push(summary);
                continue;
            };

            if conflicted {
                summary.status = NodeStatus::Conflicted;
                for &u in &component {
                    states[u] = NodeState {
                        rpm: Rpm::ZERO,
                        status: NodeStatus::Conflicted,
                    };
                }
                networks.push(summary);
                continue;
            }

            // 按基准推出每个节点转速
            let mut speed = vec![0.0f32; n];
            for &u in &component {
                speed[u] = b_rpm * implied[u] / implied[b];
            }

            // 应力账本
            let mut capacity = 0.0;
            let mut impact = 0.0;
            let mut has_creative = false;
            for &u in &component {
                if let Some(src) = self.nodes[u].source {
                    match src.kind {
                        SourceKind::Creative => has_creative = true,
                        SourceKind::Capacity => capacity += src.capacity.at(speed[u]),
                    }
                }
                impact += self.nodes[u].impact.at(speed[u]);
            }
            let balance = StressBalance::new(capacity, impact);
            let overstressed = !has_creative && balance.overloaded();
            summary.stress = balance;

            if overstressed {
                summary.status = NodeStatus::Overstressed;
                for &u in &component {
                    states[u] = NodeState {
                        rpm: Rpm::ZERO,
                        status: NodeStatus::Overstressed,
                    };
                }
            } else {
                summary.status = NodeStatus::Running;
                for &u in &component {
                    states[u] = NodeState {
                        rpm: Rpm(speed[u]),
                        status: NodeStatus::Running,
                    };
                }
            }
            networks.push(summary);
        }

        Propagation { states, networks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speed(p: &Propagation, i: NodeId) -> f32 {
        p.states[i].rpm.0
    }

    #[test]
    fn shaft_chain_propagates_one_to_one() {
        let mut g = KinematicGraph::new();
        let a = g.add_node(RotationNode::new().with_source(RotationSource::creative(16.0)));
        let b = g.add_node(RotationNode::new());
        let c = g.add_node(RotationNode::new());
        g.connect(a, b, 1.0);
        g.connect(b, c, 1.0);

        let p = g.propagate();
        assert_eq!(speed(&p, a), 16.0);
        assert_eq!(speed(&p, b), 16.0);
        assert_eq!(speed(&p, c), 16.0);
        assert!(p.states.iter().all(|s| s.status == NodeStatus::Running));
        assert_eq!(p.networks.len(), 1);
        assert_eq!(p.networks[0].node_count, 3);
    }

    #[test]
    fn cogwheel_mesh_inverts_and_scales() {
        // 小齿轮 16 RPM → 大齿轮啮合 ratio -2.0 → -32 RPM（方向相反、转速 ×2）
        let mut g = KinematicGraph::new();
        let small = g.add_node(RotationNode::new().with_source(RotationSource::creative(16.0)));
        let large = g.add_node(RotationNode::new());
        g.add_edge(Edge::meshed(small, large, 2.0));

        let p = g.propagate();
        assert_eq!(speed(&p, small), 16.0);
        assert_eq!(speed(&p, large), -32.0);
    }

    #[test]
    fn conflicting_loop_stalls_whole_network() {
        // 三方环：a-b 1:1, b-c 1:1, c-a 1:2 → 乘起来不是 1，冲突
        let mut g = KinematicGraph::new();
        let a = g.add_node(RotationNode::new().with_source(RotationSource::creative(10.0)));
        let b = g.add_node(RotationNode::new());
        let c = g.add_node(RotationNode::new());
        g.connect(a, b, 1.0);
        g.connect(b, c, 1.0);
        g.connect(c, a, 0.5);

        let p = g.propagate();
        assert_eq!(speed(&p, a), 0.0);
        assert_eq!(speed(&p, b), 0.0);
        assert_eq!(speed(&p, c), 0.0);
        assert!(p.states.iter().all(|s| s.status == NodeStatus::Conflicted));
        assert_eq!(p.networks[0].status, NodeStatus::Conflicted);
    }

    #[test]
    fn disagreeing_sources_stall_network() {
        let mut g = KinematicGraph::new();
        let a = g.add_node(RotationNode::new().with_source(RotationSource::creative(16.0)));
        let b = g.add_node(RotationNode::new().with_source(RotationSource::creative(-16.0)));
        g.connect(a, b, 1.0);

        let p = g.propagate();
        assert_eq!(p.states[0].status, NodeStatus::Conflicted);
        assert_eq!(speed(&p, 0), 0.0);
    }

    #[test]
    fn agreeing_sources_are_fine() {
        let mut g = KinematicGraph::new();
        let a = g.add_node(RotationNode::new().with_source(RotationSource::creative(16.0)));
        let b = g.add_node(RotationNode::new().with_source(RotationSource::creative(32.0)));
        g.connect(a, b, 2.0);

        let p = g.propagate();
        assert_eq!(p.states[0].status, NodeStatus::Running);
        assert_eq!(speed(&p, 0), 16.0);
        assert_eq!(speed(&p, 1), 32.0);
    }

    #[test]
    fn overloaded_network_stops_but_keeps_balance() {
        // 水车 16 RPM × 容量 32 = 512；负载 8 × 16 = 128 正常。
        // 再加一个 100 影响负载：100×16=1600 > 512 → 停转 + Overstressed。
        let mut g = KinematicGraph::new();
        let water_wheel =
            g.add_node(RotationNode::new().with_source(RotationSource::capacity(16.0, StressCapacity(32.0))));
        let press = g.add_node(RotationNode::new().with_impact(StressImpact(8.0)));
        let crusher = g.add_node(RotationNode::new().with_impact(StressImpact(100.0)));
        g.connect(water_wheel, press, 1.0);
        g.connect(press, crusher, 1.0);
        // 注意：这里两个负载都在同一网络里，所以先算出来一定过载。
        let p = g.propagate();
        assert_eq!(p.states[0].status, NodeStatus::Overstressed);
        assert_eq!(speed(&p, 0), 0.0);
        assert_eq!(p.networks[0].stress.capacity, 512.0);
        assert_eq!(p.networks[0].stress.impact, 1728.0);
        assert!(p.networks[0].stress.overloaded());
    }

    #[test]
    fn within_capacity_keeps_running() {
        let mut g = KinematicGraph::new();
        let water_wheel =
            g.add_node(RotationNode::new().with_source(RotationSource::capacity(16.0, StressCapacity(32.0))));
        let press = g.add_node(RotationNode::new().with_impact(StressImpact(8.0)));
        g.connect(water_wheel, press, 1.0);

        let p = g.propagate();
        assert_eq!(p.states[0].status, NodeStatus::Running);
        assert_eq!(speed(&p, 1), 16.0);
        assert_eq!(p.networks[0].stress.percent(), 75.0);
    }

    #[test]
    fn disconnected_component_without_source_stays_idle() {
        let mut g = KinematicGraph::new();
        let a = g.add_node(RotationNode::new().with_source(RotationSource::creative(16.0)));
        let b = g.add_node(RotationNode::new());
        let idle = g.add_node(RotationNode::new());
        g.connect(a, b, 1.0);

        let p = g.propagate();
        assert_eq!(speed(&p, b), 16.0);
        assert_eq!(speed(&p, idle), 0.0);
        assert_eq!(p.states[idle].status, NodeStatus::Idle);
        assert_eq!(p.networks.len(), 2);
    }

    #[test]
    fn creative_source_never_overstresses() {
        let mut g = KinematicGraph::new();
        let motor = g.add_node(RotationNode::new().with_source(RotationSource::creative(64.0)));
        let big_load = g.add_node(RotationNode::new().with_impact(StressImpact(9999.0)));
        g.connect(motor, big_load, 1.0);

        let p = g.propagate();
        assert_eq!(p.states[1].status, NodeStatus::Running);
        assert_eq!(speed(&p, 1), 64.0);
    }

    #[test]
    fn direction_helpers() {
        assert_eq!(Dir::PosX.axis(), Axis::X);
        assert_eq!(Dir::PosY.opposite(), Dir::NegY);
    }
}