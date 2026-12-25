//! 研磨机（ROADMAP P2，`create:millstone`），读数据驱动的 `create:milling` 配方。
//!
//! 和压印机（`processing.rs`）同一套路：
//! - 方块 `create:millstone`（`kinetic.rs` 里声明 + `horizon:kinetic` 节点，消耗 8 SU/RPM）；
//! - 容器：槽 0 = 输入，槽 1 = 输出；
//! - `BlockEntityPartState` 附件 `create_horizon:mill_progress` 存 `{progress, cycles}`：
//!   `progress` 是本轮已磨 tick 数，`cycles` 是累计完成次数（顺手当随机种子）；
//! - 配方类型 `create:milling` + 原始 JSON 序列化器，文件在 `data/create/recipe/milling/*.json`；
//!   tick 里 `host.recipes_of_type("create:milling")` 取当前生效配方，
//!   `host.recipe_ingredient` 匹配输入（支持 `#tag`），`host.recipe_result` 解析每个结果，
//!   `processing_time` 决定耗时，`chance` 是额外产物的概率（< 1 时按确定性伪随机掷骰）。
//!
//! 简化点：
//! - 单输入配方；多结果按顺序塞进唯一输出槽，不同物品的额外产物可能被丢弃；
//! - 概率用 `pos` + `cycles` 做种子（xorshift32），不消耗世界随机源；
//! - 无 GUI（`menu: None`）、无动画/音效。

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityTickEvent, BlockKey, BlockPart, Compound, Host, Identifier, ItemKey, ItemStack,
    ModContainer, Registrar, ServerHost, Tag, kinetic_speed_at,
};

/// 研磨配方类型 id（也是原始 JSON 序列化器 id）。
pub const MILLING_RECIPE_TYPE: &str = "create:milling";

/// 研磨机产出的 Create 物品（`Hooks::items` 里逐条声明）。
pub const MILL_ITEMS: [&str; 1] = ["create:wheat_flour"];

/// 每轮研磨的进度与累计完成次数（随区块存档）。
#[derive(Clone, Copy, Debug, Default, mod_api::Wire)]
pub struct MillState {
    /// 本轮已磨 tick 数。
    pub progress: u32,
    /// 累计完成次数（兼随机种子）。
    pub cycles: u32,
}

static MILL_STATE: AttachmentType<MillState> = AttachmentType {
    namespace: "create_horizon",
    name: "mill_progress",
    default: || MillState::default(),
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
                Ok(MillState {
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

/// 研磨机的方块实体 Part：只有 tick。
#[derive(Debug, Default, Clone, Copy)]
pub struct MillstonePart;

// BlockEntityPart 要求先实现 BlockPart；方块行为暂时都走默认。
#[mod_api::horizon_part]
impl BlockPart for MillstonePart {}

impl BlockEntityPartState for MillstonePart {
    type Data = MillState;
    const DATA: &'static AttachmentType<MillState> = &MILL_STATE;
}

/// 一条结果：物品、数量、概率（Create 配方里 `chance` 缺省为 1.0）。
#[derive(Clone, Copy)]
struct MillResult {
    item: ItemKey,
    count: u32,
    chance: f32,
}

/// 一条匹配到的研磨配方：耗时 tick 与结果列表。
struct MillRecipe {
    ticks: u32,
    results: Vec<MillResult>,
}

/// 在 `create:milling` 的当前生效配方里找输入 `input` 能用的那一条。
fn find_recipe(host: &dyn Host, input: ItemKey) -> Option<MillRecipe> {
    let recipes = host.recipes_of_type(MILLING_RECIPE_TYPE);
    for recipe in recipes.iter() {
        let json = &recipe.json;

        let Some(ingredients) = json.get("ingredients").and_then(|v| v.as_array()) else {
            continue;
        };
        if ingredients.len() != 1 {
            continue;
        }
        let ingredient = &ingredients[0];
        // Create 的 ingredient 对象 → `Host::recipe_ingredient` 认识的文本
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
            let Ok(Some(stack)) = host.recipe_result(&value.to_string()) else {
                continue;
            };
            let count = stack.count().clamp(1, 64);
            let chance = value
                .get("chance")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0) as f32;
            results.push(MillResult {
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
            .unwrap_or(100)
            .clamp(1, 10_000) as u32;
        return Some(MillRecipe { ticks, results });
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

/// 输出槽最多能再放多少个 `item`；槽为空时返回该物品的堆叠上限。
fn room_for(host: &dyn Host, slot: &Option<ItemStack>, item: ItemKey) -> u32 {
    let cap = max_stack(host, item);
    match slot {
        None => cap,
        Some(stack) if stack.item() == item => cap.saturating_sub(stack.count()),
        Some(_) => 0,
    }
}

/// 输出槽是否放得下这一轮全部结果（按最坏情况把所有结果都算上，保守判断）。
fn can_accept(host: &dyn Host, slot: &Option<ItemStack>, recipe: &MillRecipe) -> bool {
    let base = &recipe.results[0];
    let mut total = 0u32;
    for result in &recipe.results {
        if result.item != base.item {
            // 不同物品没法叠进同一个槽：只有槽空且还没放东西时才可能容纳
            continue;
        }
        total = total.saturating_add(result.count);
    }
    room_for(host, slot, base.item) >= total
}

#[mod_api::horizon_part]
impl BlockEntityPart for MillstonePart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        if event.entity.items.len() < 2 {
            return;
        }
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let powered = kinetic_speed_at(host, level, pos).abs() > 1e-3;

        let recipe = event.entity.items[0]
            .as_ref()
            .and_then(|stack| find_recipe(host, stack.item()));

        let (can_work, ticks) = match &recipe {
            Some(recipe) => {
                (powered && can_accept(host, &event.entity.items[1], recipe), recipe.ticks)
            }
            None => (false, 0),
        };

        let Some(entity) = host.block_entity_identity(level, pos) else {
            return;
        };
        // 完成时返回累计完成次数（当随机种子用），否则 None
        let cycles = MillstonePart::edit_state(host, entity, |_, state| -> Option<u32> {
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

        // 消耗 1 个输入
        if let Some(stack) = &mut event.entity.items[0] {
            let left = stack.count();
            if left <= 1 {
                event.entity.items[0] = None;
            } else {
                let _ = stack.set_count(left - 1);
            }
        }

        // 掷骰：种子 = 坐标哈希 ^ 完成次数（再混一点，避免相邻坐标相同）
        let mut seed = (pos[0] as u32)
            .wrapping_mul(73_856_093)
            ^ (pos[1] as u32).wrapping_mul(19_349_663)
            ^ (pos[2] as u32).wrapping_mul(83_492_791)
            ^ cycles.wrapping_mul(2_654_435_761);
        if seed == 0 {
            seed = 0x9E37_79B9;
        }

        // 把本轮产出的结果叠进输出槽
        for result in &recipe.results {
            let produced = result.chance >= 1.0 || next_rand(&mut seed) < result.chance;
            if !produced {
                continue;
            }
            let room = room_for(host, &event.entity.items[1], result.item);
            if room == 0 {
                continue;
            }
            let add = result.count.min(room);
            event.entity.items[1] = Some(match event.entity.items[1].take() {
                Some(mut out) => {
                    let n = out.count() + add;
                    let _ = out.set_count(n);
                    out
                }
                None => ItemStack::new(result.item, add)
                    .unwrap_or_else(|| ItemStack::of(result.item)),
            });
        }
    }
}

fn max_stack(host: &dyn Host, item: ItemKey) -> u32 {
    host.max_stack_size(item).unwrap_or(64)
}

/// 在 `Hooks::register` 里注册研磨机的配方类型、容器与方块实体 Part。
pub fn register(r: &mut dyn Registrar) {
    r.register_recipe_type(MILLING_RECIPE_TYPE);
    r.register_raw_recipe_serializer(MILLING_RECIPE_TYPE, MILLING_RECIPE_TYPE);

    let mill_block: BlockKey = r.block_key(crate::kinetic::MILLSTONE);
    r.block_container(
        &mill_block,
        ModContainer {
            slots: 2,
            faces: [vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1]],
            inputs: vec![0],
            outputs: vec![1],
            menu: None,
        },
    );

    let mill_type = r
        .block_entity_type("millstone")
        .blocks(&["create:millstone"])
        .build();
    let _ = r.block_entity_part_with_state(&mill_type, MillstonePart);
}