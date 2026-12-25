//! 鼓风机 `create:encased_fan`（P1/P2 传动件，把旋转变成推力）。
//!
//! 行为（简化版，对照 Create `EncasedFanBlockEntity` + `AirCurrent`）：
//! - 方块模板 `minecraft:carved_pumpkin`（`facing` 水平四向），`kinetic.rs` 按朝向挂
//!   `shaft(axis).consuming(8)` 节点（转轴沿 `facing` 方向，与 Create 一致）；
//! - `FanPart` 每 tick：`kinetic_speed_at` 有转速时，取 `facing` 正前方 3 格（1 格宽）的
//!   包围盒，用 `LevelRef::entities_in(host, min, max)` 找出框内实体（含掉落物实体），
//!   再对每个实体 `EntityRef::push(host, delta)` 沿 `facing` 加一个速度脉冲；
//! - 推力随转速略增：`0.10 + |rpm| / 64 * 0.08`（64 RPM 创造马达约 0.18 格/tick）；
//! - **批量处理**：若气流路径（facing 正前方 1..=FAN_RANGE 格的中心线）上任一格是「催化剂」
//!   方块，气流框内的掉落物实体每个每 tick 按对应配方消耗 1 个输入并产出结果：
//!   - 水（`minecraft:water` / `flowing_water`）→ **批量洗涤** `create:splashing`
//!     （`ingredients` / `results`，`chance` 缺省 1.0）；
//!   - 灵魂火（`soul_fire` / `soul_campfire`）→ **幽匿** `create:haunting`（同样 schema）；
//!   - 岩浆（`lava` / `flowing_lava`）→ **批量吹炼** 原版 `minecraft:blasting` 配方；
//!   - 火（`fire` / `campfire`）→ **批量烟熏** 原版 `minecraft:smoking` 配方；
//!   - 每个概率结果都调用 `LevelRef::with_random` 抽 `[0,1)` 随机数判定，
//!     命中的产物用 `LevelRef::spawn_item` 掉在原地（吹炼/烟熏只有单个必中产物）；
//! - 简化点：不做空气流（AirCurrent）跨多方块传播、不检查物料是否真的穿过催化剂（气流路径上
//!   有催化剂即生效）、不处理带流体输入的配方、无音效。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockMetadata, BlockPart, EntityRef, Host,
    HostBlockStates, Identifier, ItemKey, ItemStack, RandomSource, Registrar, ServerHost,
    kinetic_speed_at,
};

/// 鼓风机的方块 id（与 `kinetic.rs` 的声明一致）。
pub const ENCASED_FAN: &str = "create:encased_fan";

/// 气流够得着的距离（格）。Create 满转速约 8 格，这里先取 3 格。
pub const FAN_RANGE: i32 = 3;

/// 基础推力（格 / tick）。
pub const FAN_PUSH: f64 = 0.10;

/// 满 64 RPM 时额外加的推力。
pub const FAN_SPEED_BONUS: f64 = 0.08;

/// 批量洗涤配方类型 id（也是原始 JSON 序列化器 id）。
pub const SPLASHING_RECIPE_TYPE: &str = "create:splashing";

/// 幽匿（批量缠魂）配方类型 id（也是原始 JSON 序列化器 id）。
pub const HAUNTING_RECIPE_TYPE: &str = "create:haunting";

/// 原版吹炼配方类型 id（鼓风机 + 岩浆）。
pub const BLASTING_RECIPE_TYPE: &str = "minecraft:blasting";

/// 原版烟熏配方类型 id（鼓风机 + 火）。
pub const SMOKING_RECIPE_TYPE: &str = "minecraft:smoking";

/// 鼓风机气流遇到的催化剂类型，决定按哪类配方处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BulkKind {
    /// 水 → `create:splashing`
    Washing,
    /// 岩浆 → `minecraft:blasting`
    Blasting,
    /// 火 → `minecraft:smoking`
    Smoking,
    /// 灵魂火 → `create:haunting`
    Haunting,
}

impl BulkKind {
    /// 从方块 id 判断是不是催化剂；不是返回 `None`。
    fn from_catalyst(name: &str) -> Option<Self> {
        match name {
            "minecraft:water" | "minecraft:flowing_water" => Some(Self::Washing),
            "minecraft:lava" | "minecraft:flowing_lava" => Some(Self::Blasting),
            "minecraft:fire" | "minecraft:campfire" => Some(Self::Smoking),
            "minecraft:soul_fire" | "minecraft:soul_campfire" => Some(Self::Haunting),
            _ => None,
        }
    }
}

/// 鼓风机方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct FanPart;

#[mod_api::horizon_part]
impl BlockPart for FanPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for FanPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let rpm = kinetic_speed_at(host, level, pos);
        if rpm.abs() <= 1e-3 {
            return;
        }
        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let dir = crate::kinetic::facing_of(host, state).normal();

        // 正前方 1..=FAN_RANGE 格的包围盒（单格宽，沿着 facing 方向拉长）
        let near = [
            pos[0] + dir[0],
            pos[1] + dir[1],
            pos[2] + dir[2],
        ];
        let far = [
            pos[0] + dir[0] * FAN_RANGE,
            pos[1] + dir[1] * FAN_RANGE,
            pos[2] + dir[2] * FAN_RANGE,
        ];
        let mut min = [0.0f64; 3];
        let mut max = [0.0f64; 3];
        for i in 0..3 {
            let a = near[i] as f64;
            let b = far[i] as f64 + 1.0;
            min[i] = a.min(b);
            max[i] = a.max(b);
        }
        let Some(entities) = level.entities_in(host, min, max) else {
            return;
        };

        let strength = FAN_PUSH + (rpm.abs() as f64 / 64.0) * FAN_SPEED_BONUS;
        let delta = [
            dir[0] as f64 * strength,
            dir[1] as f64 * strength,
            dir[2] as f64 * strength,
        ];
        for entity in entities.iter() {
            let _ = entity.push(host, delta);
        }

        // 气流路径上最近的催化剂决定批量处理的类型
        let mut kind = None;
        for step in 1..=FAN_RANGE {
            let cell = [
                pos[0] + dir[0] * step,
                pos[1] + dir[1] * step,
                pos[2] + dir[2] * step,
            ];
            let name = level
                .block_state(host, cell)
                .and_then(|state| {
                    host.block_states()
                        .name(state.block())
                        .ok()
                        .map(|name| name.to_owned())
                });
            if let Some(name) = name {
                if let Some(found) = BulkKind::from_catalyst(&name) {
                    kind = Some(found);
                    break;
                }
            }
        }
        let Some(kind) = kind else {
            return;
        };
        for entity in entities.iter() {
            process_item_entity(host, &level, *entity, kind);
        }
    }
}

/// 一条批量处理结果：产物、数量、概率（0..=1）。
pub(crate) struct BulkResult {
    pub(crate) item: ItemKey,
    pub(crate) count: u32,
    pub(crate) chance: f64,
}

/// 在 `create:splashing` / `create:haunting` 这类「`ingredients` + `results`」schema 的
/// 当前生效配方里，找输入 `input` 能用的那一条（单输入）。
pub(crate) fn find_create_results_recipe(
    host: &dyn Host,
    recipe_type: &str,
    input: ItemKey,
) -> Option<Vec<BulkResult>> {
    let recipes = host.recipes_of_type(recipe_type);
    for recipe in recipes.iter() {
        let json = &recipe.json;
        let Some(ingredients) = json.get("ingredients").and_then(|v| v.as_array()) else {
            continue;
        };
        if ingredients.len() != 1 {
            continue;
        }
        let ingredient = &ingredients[0];
        let id_text = if let Some(id) = ingredient.as_str() {
            id.to_owned()
        } else if let Some(id) = ingredient.get("item").and_then(|v| v.as_str()) {
            id.to_owned()
        } else if let Some(tag) = ingredient.get("tag").and_then(|v| v.as_str()) {
            format!("#{tag}")
        } else {
            continue;
        };
        let Ok(Some(parsed)) = host.recipe_ingredient(&format!("\"{id_text}\"")) else {
            continue;
        };
        let matched = parsed.items.iter().any(|id| {
            Identifier::parse(id)
                .ok()
                .and_then(|identifier| host.item_key(&identifier))
                == Some(input)
        });
        if !matched {
            continue;
        }

        let Some(result_values) = json.get("results").and_then(|v| v.as_array()) else {
            continue;
        };
        let mut results = Vec::new();
        for value in result_values {
            let Some(id) = value.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(item) = Identifier::parse(id)
                .ok()
                .and_then(|identifier| host.item_key(&identifier))
            else {
                continue;
            };
            let count = value
                .get("count")
                .and_then(|v| v.as_u64())
                .unwrap_or(1)
                .clamp(1, 64) as u32;
            let chance = value
                .get("chance")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            results.push(BulkResult {
                item,
                count,
                chance,
            });
        }
        if results.is_empty() {
            continue;
        }
        return Some(results);
    }
    None
}

/// 在原版烹饪类配方（`minecraft:blasting` / `minecraft:smoking`）的当前生效配方里，
/// 用宿主解析好的类型化字段（`ingredients` / `results`）找输入 `input` 能用的那一条。
fn find_cooking_recipe(host: &dyn Host, recipe_type: &str, input: ItemKey) -> Option<Vec<BulkResult>> {
    let recipes = host.recipes_of_type(recipe_type);
    for recipe in recipes.iter() {
        let matched = recipe.ingredients.iter().any(|ingredient| {
            ingredient.items.iter().any(|id| {
                Identifier::parse(id)
                    .ok()
                    .and_then(|identifier| host.item_key(&identifier))
                    == Some(input)
            })
        });
        if !matched {
            continue;
        }
        let mut results = Vec::new();
        for stack in recipe.results.iter() {
            results.push(BulkResult {
                item: stack.item(),
                count: stack.count().clamp(1, 64),
                chance: 1.0,
            });
        }
        if results.is_empty() {
            continue;
        }
        return Some(results);
    }
    None
}

/// 按催化剂类型找输入 `input` 能用的批量处理配方。
fn find_bulk_recipe(host: &dyn Host, kind: BulkKind, input: ItemKey) -> Option<Vec<BulkResult>> {
    match kind {
        BulkKind::Washing => find_create_results_recipe(host, SPLASHING_RECIPE_TYPE, input),
        BulkKind::Haunting => find_create_results_recipe(host, HAUNTING_RECIPE_TYPE, input),
        BulkKind::Blasting => find_cooking_recipe(host, BLASTING_RECIPE_TYPE, input),
        BulkKind::Smoking => find_cooking_recipe(host, SMOKING_RECIPE_TYPE, input),
    }
}

/// 处理一个掉落物实体：命中配方就消耗 1 个输入，按概率掉出产物。
fn process_item_entity(
    host: &mut dyn ServerHost,
    level: &mod_api::LevelRef,
    entity: EntityRef,
    kind: BulkKind,
) {
    let Some(item_entity) = host.item_entity(entity) else {
        return;
    };
    let Some(stack) = item_entity.stack(host) else {
        return;
    };
    let count = stack.count();
    if count == 0 {
        return;
    }
    let input = stack.item();
    let Some(results) = find_bulk_recipe(host, kind, input) else {
        return;
    };
    let Some(position) = entity.position(host) else {
        return;
    };
    for result in &results {
        let roll = level
            .with_random(host, |random| random.next_double())
            .unwrap_or(0.0);
        if roll >= result.chance {
            continue;
        }
        let Some(output) = ItemStack::new(result.item, result.count) else {
            continue;
        };
        let _ = level.spawn_item(host, position[0], position[1], position[2], output, 10);
    }
    // 无论副产物是否命中，输入都消耗 1 个（与 Create 批量处理一致）
    if count > 1 {
        if let Some(rest) = ItemStack::new(input, count - 1) {
            let _ = item_entity.set_stack(host, rest);
        }
    } else {
        let _ = entity.discard(host);
    }
}

/// 注册鼓风机：方块实体类型 + Part + 配方类型与原始序列化器。
pub fn register(r: &mut dyn Registrar) {
    let fan_type = r
        .block_entity_type("encased_fan")
        .blocks(&[ENCASED_FAN])
        .build();
    let _ = r.block_entity_part(&fan_type, FanPart);
    r.register_recipe_type(SPLASHING_RECIPE_TYPE);
    r.register_raw_recipe_serializer(SPLASHING_RECIPE_TYPE, SPLASHING_RECIPE_TYPE);
    r.register_recipe_type(HAUNTING_RECIPE_TYPE);
    r.register_raw_recipe_serializer(HAUNTING_RECIPE_TYPE, HAUNTING_RECIPE_TYPE);
}
