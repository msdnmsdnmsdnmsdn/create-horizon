//! Ponder 游戏内图解（ROADMAP P6）。
//!
//! 对应 Create：`assets/create/ponder/*.json`（178 个场景）+ `foundation/ponder` 里的 63 个 Java 类。
//! Horizon 侧可用：`screens`、`model-drawing`、`hud-drawing`、`living-scenes`、`input`（见
//! `docs/modding/src/how-to/client/`）。需要自己实现：
//! 1. 场景文件格式（Create 的 ponder JSON：文字、分镜、指令序列）→ 可先降级为「静态图 + 文本」；
//! 2. 分镜播放器：在界面里画一个局部方块/模型，按时间线改状态、播粒子/音效；
//! 3. 触发入口：物品 tooltip 按键、Ponder 索引页。
//!
//! 建议等 P1/P2 的方块与机制稳定后再做，否则场景内容会改来改去。

/// 一个可播放的图解条目（先占位）。
#[derive(Debug, Clone, Default)]
pub struct PonderEntry {
    pub id: String,
    pub title_key: String,
    pub scenes: Vec<String>,
}