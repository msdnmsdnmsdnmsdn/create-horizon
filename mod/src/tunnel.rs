//! 安山隧道 `create:andesite_tunnel`（P3 物流：把背后的容器搬到前面的容器里，通电反向）。
//!
//! 行为（简化版，对照 Create `TunnelBlockEntity` / `FunnelBlockEntity` 的隧道形态）：
//! - 方块模板 `minecraft:carved_pumpkin`（`facing` 水平四向），不接动力、自己不带物品槽；
//! - 每 tick：`facing` 指向输出端（前方），背后是输入端；
//!   - 用 `level.capability(host, &ITEMS, 背后, Some(facing))` 找背后容器，
//!     `level.capability(host, &ITEMS, 前方, Some(facing.opposite()))` 找前方容器；
//!   - 在 `host.transaction` 里调用 `mod_api::move_resources(host, &from, &to, |_| true, 8, tx)`
//!     一次性最多搬 8 个物品（`move_resources` 按槽位从 0 开始全有或全无地搬）；
//! - 红石信号（`level.best_neighbor_signal` > 0）时反向：从前方抽、往背后送（同 Create）；
//! - 简化点：无过滤槽（黄铜隧道）、不分面选择、无音效。

use mod_api::{
    move_resources, BlockEntityPart, BlockEntityTickEvent, BlockPart, HostTransaction, Registrar,
    ServerHost, ITEMS,
};

/// 安山隧道的方块 id（与 `kinetic.rs` 的声明一致）。
pub const ANDESITE_TUNNEL: &str = "create:andesite_tunnel";

/// 每 tick 最多搬多少个物品。
pub const TUNNEL_RATE: u32 = 8;

/// 安山隧道方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct TunnelPart;

#[mod_api::horizon_part]
impl BlockPart for TunnelPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for TunnelPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let facing = crate::kinetic::facing_of(host, state);
        let dir = facing.normal();
        let front = [pos[0] + dir[0], pos[1] + dir[1], pos[2] + dir[2]];
        let back = [pos[0] - dir[0], pos[1] - dir[1], pos[2] - dir[2]];

        // 未通电：背后 -> 前方；通电：前方 -> 背后
        let powered = level.best_neighbor_signal(host, pos).unwrap_or(0) > 0;
        let (src_pos, src_side, dst_pos, dst_side) = if powered {
            (front, facing.opposite(), back, facing)
        } else {
            (back, facing, front, facing.opposite())
        };

        let Some(from) = level.capability(host, &ITEMS, src_pos, Some(src_side)) else {
            return;
        };
        let Some(to) = level.capability(host, &ITEMS, dst_pos, Some(dst_side)) else {
            return;
        };
        let _ = host.transaction(|host, tx| {
            move_resources(host, &from, &to, |_| true, TUNNEL_RATE, tx).map_err(|_| ())
        });
    }
}

/// 注册安山隧道：方块实体类型 + Part（没有物品槽，不需要 `block_container`）。
pub fn register(r: &mut dyn Registrar) {
    let tunnel_type = r
        .block_entity_type("andesite_tunnel")
        .blocks(&[ANDESITE_TUNNEL])
        .build();
    let _ = r.block_entity_part(&tunnel_type, TunnelPart);
}