//! 搅拌锅与机械搅拌器（ROADMAP P2，「搅拌器按配方出料」），读数据驱动的 `create:mixing` 配方。
//!
//! - 方块：
//!   - `create:basin`（工作盆）：容器，18 槽 = 0..9 输入 + 9..18 输出（对应 Create 的
//!     `inputInventory` 9 槽 + `outputInventory` 9 槽；自动化只能往输入槽塞、从输出槽抽）；
//!     模板 `minecraft:stone`。
//!   - `create:mechanical_mixer`（机械搅拌器）：`kinetic.rs` 里声明 + `horizon:kinetic` 节点，
//!     消耗 8 SU/RPM；模板 `minecraft:oak_log`（带 `axis`）。
//! - 工作盆 Part（`BasinPart`）：
//!   - 附件 `create_horizon:basin_progress` 存 `{progress, cycles}`（随区块存档）；
//!   - `block_entity_tick`：检查正上方一格是不是 `create:mechanical_mixer` 且转速非 0，
//!     并且 9 个输入槽里的物品能凑齐某条 `create:mixing` 配方（支持多成分、`#tag`、`count`，
//!     含 `chance` 结果），输出槽放得下时进度 +1；到 `processing_time`（缺省 100）后消耗输入、
//!     产出一份结果。
//!
//! 简化点：
//! - 只支持物品成分（忽略流体成分的配方，整条跳过）；不检查热量需求（heated/superheated）；
//! - 加工逻辑放在工作盆 Part 里读上方方块状态，搅拌器本身只是动力消耗节点；
//! - 无 GUI（`menu: None`）、无动画/音效、无催化剂/残留物（crafting remainder）。

use std::collections::HashSet;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityTickEvent, BlockKey, BlockMetadata, BlockPart, Compound, Host, HostBlockStates,
    Identifier, ItemKey, ItemStack, ModContainer, Registrar, ServerHost, Tag, kinetic_speed_at,
};

/// 混合配方类型 id（也是原始 JSON 序列化器 id）。
pub const MIXING_RECIPE_TYPE: &str = "create:mixing";

/// 工作盆里输入槽的数量（0..9）。
pub const BASIN_INPUT_SLOTS: usize = 9;
/// 工作盆里输出槽的数量（9..18）。
pub const BASIN_OUTPUT_SLOTS: usize = 9;
/// 工作盆容器总槽数。
pub const BASIN_SLOTS: usize = BASIN_INPUT_SLOTS + BASIN_OUTPUT_SLOTS;

/// 默认加工时间（tick）；配方没写 `processing_time` 时用它。
pub const DEFAULT_MIX_TICKS: u32 = 100;

/// 每轮混合的进度与累计完成次数（随区块存档）。
#[derive(Clone, Copy, Debug, Default, mod_api::Wire)]
pub struct BasinState {
    /// 本轮已混合 tick 数。
    pub progress: u32,
    /// 累计完成次数（兼随机种子）。
    pub cycles: u32,
}

static BASIN_STATE: AttachmentType<BasinState> = AttachmentType {
    namespace: "create_horizon",
    name: "basin_progress",
    default: || BasinState::default(),
    codec: Some(AttachmentCodec {
        encode: |state| {
            Ok([
                ("progress".into(), Tag::Int(state.progress as i32)),
                ("cycles".into(), Tag::Int(state.cycles as i32)),
            ]
            .into())
        },
        decode: |data: &Compound| match (
            data.get(&"progress".into()),
            data.get(&"cycles".into()),
        ) {
            (Some(Tag::Int(progress)), Some(Tag::Int(cycles)))
                if *progress >= 0 && *cycles >= 0 =>
            {
                Ok(BasinState {
                    progress: *progress as u32,
                    cycles: *cycles as u32,
                })
            }
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// 工作盆的方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct BasinPart;

// BlockEntityPart 要求先实现 BlockPart；方块行为暂时都走默认。
#[mod_api::horizon_part]
impl BlockPart for BasinPart {}

impl BlockEntityPartState for BasinPart {
    type Data = BasinState;
    const DATA: &'static AttachmentType<BasinState> = &BASIN_STATE;
}

/// 一条成分：满足其一的候选物品集合 + 需要的数量。
struct MixIngredient {
    candidates: HashSet<ItemKey>,
    need: u32,
}

/// 一条结果：物品、数量、概率。
#[derive(Clone, Copy)]
struct MixResult {
    item: ItemKey,
    count: u32,
    chance: f32,
}

/// 一条匹配到的混合配方。
struct MixRecipe {
    ticks: u32,
    /// 完成后要从输入槽扣掉的物品与数量。
    consume: Vec<(ItemKey, u32)>,
    results: Vec<MixResult>,
}

/// 在 `create:mixing` 的当前生效配方里找能用输入槽物品凑出来的那一条。
///
/// `inputs` 是输入槽按物品聚合后的 `(物品, 数量)`；只接受纯物品/`#tag` 成分的配方。
fn find_recipe(host: &dyn Host, inputs: &[(ItemKey, u32)]) -> Option<MixRecipe> {
    if inputs.is_empty() {
        return None;
    }
    let recipes = host.recipes_of_type(MIXING_RECIPE_TYPE);
    'recipes: for recipe in recipes.iter() {
        let json = &recipe.json;
        let Some(ing_values) = json.get("ingredients").and_then(|v| v.as_array()) else {
            continue;
        };
        if ing_values.is_empty() {
            continue;
        }

        // 解析成分；遇到流体等非物品成分就整条跳过
        let mut ingredients: Vec<MixIngredient> = Vec::new();
        for iv in ing_values {
            let id_text = if let Some(id) = iv.as_str() {
                id.to_owned()
            } else if let Some(id) = iv.get("item").and_then(|v| v.as_str()) {
                id.to_owned()
            } else if let Some(tag) = iv.get("tag").and_then(|v| v.as_str()) {
                format!("#{tag}")
            } else {
                continue 'recipes;
            };
            let Ok(Some(parsed)) = host.recipe_ingredient(&format!("\"{id_text}\"")) else {
                continue 'recipes;
            };
            let mut candidates = HashSet::new();
            for id in parsed.items.iter() {
                if let Some(key) = Identifier::parse(id)
                    .ok()
                    .and_then(|identifier| host.item_key(&identifier))
                {
                    candidates.insert(key);
                }
            }
            if candidates.is_empty() {
                continue 'recipes;
            }
            let need = iv
                .get("count")
                .and_then(|v| v.as_u64())
                .unwrap_or(1)
                .clamp(1, 9_999) as u32;
            ingredients.push(MixIngredient { candidates, need });
        }

        // 在输入副本上逐个成分扣数量；扣不齐就换下一条配方
        let mut pool: Vec<u32> = inputs.iter().map(|(_, count)| *count).collect();
        for ingredient in &ingredients {
            let mut left = ingredient.need;
            for (i, (item, _)) in inputs.iter().enumerate() {
                if pool[i] == 0 || !ingredient.candidates.contains(item) {
                    continue;
                }
                let take = pool[i].min(left);
                pool[i] -= take;
                left -= take;
                if left == 0 {
                    break;
                }
            }
            if left > 0 {
                continue 'recipes;
            }
        }
        let consume: Vec<(ItemKey, u32)> = inputs
            .iter()
            .zip(pool.iter())
            .filter_map(|((item, total), left)| {
                let used = total.saturating_sub(*left);
                (used > 0).then_some((*item, used))
            })
            .collect();

        // 解析结果（跳过写不出物品的结果；全空则跳过配方）
        let Some(result_values) = json.get("results").and_then(|v| v.as_array()) else {
            continue;
        };
        let mut results = Vec::new();
        for rv in result_values {
            let Ok(Some(stack)) = host.recipe_result(&rv.to_string()) else {
                continue;
            };
            let count = stack.count().clamp(1, 64);
            let chance = rv
                .get("chance")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0) as f32;
            results.push(MixResult {
                item: stack.item(),
                count,
                chance,
            });
        }
        if results.is_empty() {
            continue;
        }

        let ticks = json
            .get("processing_time")
            .and_then(|v| v.as_u64())
            .unwrap_or(DEFAULT_MIX_TICKS as u64)
            .clamp(1, 10_000) as u32;
        return Some(MixRecipe {
            ticks,
            consume,
            results,
        });
    }
    None
}

/// xorshift32：返回 [0, 1) 的确定性伪随机数并推进种子。
fn next_rand(seed: &mut u32) -> f32 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *seed = x;
    (x >> 8) as f32 / 16_777_216.0
}

fn max_stack(host: &dyn Host, item: ItemKey) -> u32 {
    host.max_stack_size(item).unwrap_or(64)
}

/// 输出槽（9..18）里还能放下多少个 `item`。
fn output_room(host: &dyn Host, items: &[Option<ItemStack>], item: ItemKey) -> u32 {
    let cap = max_stack(host, item);
    let mut room = 0u32;
    for slot in items.iter().skip(BASIN_INPUT_SLOTS) {
        match slot {
            None => room = room.saturating_add(cap),
            Some(stack) if stack.item() == item => {
                room = room.saturating_add(cap.saturating_sub(stack.count()))
            }
            Some(_) => {}
        }
    }
    room
}

/// 输出槽放不放得下这一轮必定产出的结果（概率结果不算，保守按必定结果算）。
fn can_accept(host: &dyn Host, items: &[Option<ItemStack>], recipe: &MixRecipe) -> bool {
    // 同种物品的必定产出累加后一起检查（最多 9 种结果，直接两两聚合）
    let mut totals: Vec<(ItemKey, u32)> = Vec::new();
    for result in &recipe.results {
        if result.chance < 1.0 {
            continue;
        }
        if let Some(entry) = totals.iter_mut().find(|(item, _)| *item == result.item) {
            entry.1 = entry.1.saturating_add(result.count);
        } else {
            totals.push((result.item, result.count));
        }
    }
    totals
        .iter()
        .all(|(item, need)| output_room(host, items, *item) >= *need)
}

/// 把产出塞进输出槽（9..18）：先叠已有同物品，再找空槽；放不下的丢掉。
fn store_output(host: &dyn Host, items: &mut [Option<ItemStack>], item: ItemKey, mut count: u32) {
    let cap = max_stack(host, item);
    // 先叠已有堆
    for slot in items.iter_mut().skip(BASIN_INPUT_SLOTS) {
        if count == 0 {
            return;
        }
        if let Some(stack) = slot.as_mut() {
            if stack.item() == item && stack.count() < cap {
                let add = (cap - stack.count()).min(count);
                let _ = stack.set_count(stack.count() + add);
                count -= add;
            }
        }
    }
    // 再开空槽
    for slot in items.iter_mut().skip(BASIN_INPUT_SLOTS) {
        if count == 0 {
            return;
        }
        if slot.is_none() {
            let add = cap.min(count);
            *slot = Some(
                ItemStack::new(item, add).unwrap_or_else(|| ItemStack::of(item)),
            );
            count -= add;
        }
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for BasinPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        if event.entity.items.len() < BASIN_SLOTS {
            return;
        }
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };

        // 上方一格必须是机械搅拌器，并且它所在动力网络转速非 0
        let above = [pos[0], pos[1] + 1, pos[2]];
        let mixer_above = level
            .block_state(host, above)
            .and_then(|state| {
                host.block_states()
                    .name(state.block())
                    .ok()
                    .map(|name| name == crate::kinetic::MECHANICAL_MIXER)
            })
            .unwrap_or(false);
        let powered = mixer_above && kinetic_speed_at(host, level, above).abs() > 1e-3;

        // 把输入槽（0..9）按物品聚合
        let mut inputs: Vec<(ItemKey, u32)> = Vec::new();
        for slot in event.entity.items.iter().take(BASIN_INPUT_SLOTS) {
            if let Some(stack) = slot {
                if let Some(entry) = inputs.iter_mut().find(|(item, _)| *item == stack.item()) {
                    entry.1 = entry.1.saturating_add(stack.count());
                } else {
                    inputs.push((stack.item(), stack.count()));
                }
            }
        }

        let recipe = find_recipe(host, &inputs);
        let (can_work, ticks) = match &recipe {
            Some(recipe) => (
                powered && can_accept(host, &event.entity.items, recipe),
                recipe.ticks,
            ),
            None => (false, 0),
        };

        let Some(entity) = host.block_entity_identity(level, pos) else {
            return;
        };
        // 完成时返回累计完成次数（当随机种子），否则 None
        let cycles = BasinPart::edit_state(host, entity, |_, state| -> Option<u32> {
            if !can_work {
                state.progress = 0;
                return None;
            }
            state.progress += 1;
            if state.progress >= ticks {
                state.progress = 0;
                state.cycles = state.cycles.wrapping_add(1);
                Some(state.cycles)
            } else {
                None
            }
        })
        .unwrap_or(None);

        let Some(cycles) = cycles else {
            return;
        };
        let Some(recipe) = recipe else {
            return;
        };

        // 扣输入：按配方记录的 (物品, 数量) 从输入槽里依次扣
        let mut need = recipe.consume.clone();
        for slot in event.entity.items.iter_mut().take(BASIN_INPUT_SLOTS) {
            let Some(stack) = slot.as_mut() else {
                continue;
            };
            let item = stack.item();
            let Some(entry) = need.iter_mut().find(|(key, left)| *key == item && *left > 0) else {
                continue;
            };
            let take = entry.1.min(stack.count());
            entry.1 -= take;
            let left = stack.count() - take;
            if left == 0 {
                *slot = None;
            } else {
                let _ = stack.set_count(left);
            }
        }

        // 掷骰：种子 = 坐标哈希 ^ 完成次数
        let mut seed = (pos[0] as u32)
            .wrapping_mul(73_856_093)
            ^ (pos[1] as u32).wrapping_mul(19_349_663)
            ^ (pos[2] as u32).wrapping_mul(83_492_791)
            ^ cycles.wrapping_mul(2_654_435_761);
        if seed == 0 {
            seed = 0x9E37_79B9;
        }

        // 产出结果
        for result in &recipe.results {
            let produced = result.chance >= 1.0 || next_rand(&mut seed) < result.chance;
            if produced {
                store_output(host, &mut event.entity.items, result.item, result.count);
            }
        }
    }
}

/// 在 `Hooks::register` 里注册混合配方类型、工作盆容器与方块实体 Part。
pub fn register(r: &mut dyn Registrar) {
    r.register_recipe_type(MIXING_RECIPE_TYPE);
    r.register_raw_recipe_serializer(MIXING_RECIPE_TYPE, MIXING_RECIPE_TYPE);

    let basin_block: BlockKey = r.block_key(crate::kinetic::BASIN);
    r.block_container(
        &basin_block,
        ModContainer {
            slots: BASIN_SLOTS,
            // 六个面都能看到全部 18 个槽（下、上、北、南、西、东）
            faces: [
                (0..BASIN_SLOTS).collect(),
                (0..BASIN_SLOTS).collect(),
                (0..BASIN_SLOTS).collect(),
                (0..BASIN_SLOTS).collect(),
                (0..BASIN_SLOTS).collect(),
                (0..BASIN_SLOTS).collect(),
            ],
            // 自动化只能往输入槽（0..9）塞、从输出槽（9..18）抽
            inputs: vec![0, 1, 2, 3, 4, 5, 6, 7, 8],
            outputs: vec![9, 10, 11, 12, 13, 14, 15, 16, 17],
            menu: None,
        },
    );

    let basin_type = r.block_entity_type("basin").blocks(&["create:basin"]).build();
    let _ = r.block_entity_part_with_state(&basin_type, BasinPart);
}