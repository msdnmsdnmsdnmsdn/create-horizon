//! 机械锯 `create:mechanical_saw`（ROADMAP P2 第五台加工机）。
//!
//! 行为（简化版，对照 Create `MechanicalSawBlockEntity`）：
//! - 方块模板 `minecraft:carved_pumpkin`（`facing` 属性），`kinetic.rs` 按朝向挂
//!   `shaft(axis).consuming(8)` 节点；
//! - `SawPart` 每 tick（有转速时）：
//!   1. 对 `facing` 正前方那一格 AABB 内的实体用
//!      `EntityRef::hurt(host, "minecraft:generic", 2.0, None, None)` 逐个造成伤害（原版受伤冷却做间隔）；
//!   2. **切割物品**：看 `facing` 正前方一格的 `ITEMS` 能力（置物台/工作盆等容器），
//!      找到第一条 `create:cutting` 配方能匹配的槽位，按 `processing_time` 累计进度（附件
//!      `create_horizon:saw_progress` 存 `{progress}`），到点后在同一个 `host.transaction` 里
//!      从那个槽 `extract` 1 个、把 `results` 用 `insert_any` 塞回同一个容器；
//! - 配方类型 `create:cutting` + 原始 JSON 序列化器，文件在 `data/create/recipe/cutting/*.json`
//!   （已导入原版的 2 条：安山合金 → 6 传动杆、竹木板 → 竹马赛克）；
//! - 原版 `minecraft:stonecutting`（切石机）配方也能在锯上切（Create 的 `allowStonecuttingOnSaw`
//!   默认开启），固定耗时 50 tick；
//! - 简化点：不处理「锯原木去树皮」（原版是 `create:cutting` 的木头变体，量很大）、
//!   不处理概率产物、无音效粒子、容器放不下时产物会丢失。

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityTickEvent, BlockPart, Compound, Host, HostTransaction, Identifier, ItemKey,
    ItemResource, ItemStack, Registrar, ServerHost, Tag, ITEMS, kinetic_speed_at,
};

/// 机械锯的方块 id（与 `kinetic.rs` 的声明一致）。
pub const MECHANICAL_SAW: &str = "create:mechanical_saw";

/// 切割配方类型 id（也是原始 JSON 序列化器 id）。
pub const CUTTING_RECIPE_TYPE: &str = "create:cutting";

/// 原版切石机配方类型 id（Create 的锯默认也能执行切石机配方）。
pub const STONECUTTING_RECIPE_TYPE: &str = "minecraft:stonecutting";

/// 切石机配方在锯上的耗时（tick）。
pub const STONECUTTING_TICKS: u32 = 50;

/// 每次伤害点数（Create 里机械锯基础伤害 2）。
pub const SAW_DAMAGE: f32 = 2.0;

/// 机械锯使用的伤害类型 id（原版通用伤害）。
pub const SAW_DAMAGE_TYPE: &str = "minecraft:generic";

/// 切割进度（随区块存档）。
#[derive(Clone, Copy, Debug, Default, mod_api::Wire)]
pub struct SawState {
    /// 当前这轮已锯 tick 数。
    pub progress: u32,
}

static SAW_STATE: AttachmentType<SawState> = AttachmentType {
    namespace: "create_horizon",
    name: "saw_progress",
    default: || SawState::default(),
    codec: Some(AttachmentCodec {
        encode: |state| Ok([("progress".into(), Tag::Int(state.progress as i32))].into()),
        decode: |data: &Compound| match data.get(&"progress".into()) {
            Some(Tag::Int(progress)) if *progress >= 0 => Ok(SawState {
                progress: *progress as u32,
            }),
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// 机械锯方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct SawPart;

#[mod_api::horizon_part]
impl BlockPart for SawPart {}

impl BlockEntityPartState for SawPart {
    type Data = SawState;
    const DATA: &'static AttachmentType<SawState> = &SAW_STATE;
}

/// `create:cutting` 的一条结果。
struct CutResult {
    item: ItemKey,
    count: u32,
}

/// 一条匹配到的切割配方。
struct CutRecipe {
    ticks: u32,
    results: Vec<CutResult>,
}

/// 在 `create:cutting` 的当前生效配方里找输入 `input` 能用的那一条（单输入）。
fn find_recipe(host: &dyn Host, input: ItemKey) -> Option<CutRecipe> {
    let recipes = host.recipes_of_type(CUTTING_RECIPE_TYPE);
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
            let Ok(Some(stack)) = host.recipe_result(&value.to_string()) else {
                continue;
            };
            results.push(CutResult {
                item: stack.item(),
                count: stack.count().clamp(1, 64),
            });
        }
        if results.is_empty() {
            continue;
        }

        let ticks = json
            .get("processing_time")
            .and_then(|v| v.as_u64())
            .unwrap_or(50)
            .clamp(1, 10_000) as u32;
        return Some(CutRecipe { ticks, results });
    }

    // 原版切石机配方也能在锯上切（Create 的 allowStonecuttingOnSaw 默认开启）。
    let stonecutting = host.recipes_of_type(STONECUTTING_RECIPE_TYPE);
    for recipe in stonecutting.iter() {
        let json = &recipe.json;
        let Some(ingredient) = json.get("ingredient") else {
            continue;
        };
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
        let Some(result_value) = json.get("result") else {
            continue;
        };
        let Ok(Some(stack)) = host.recipe_result(&result_value.to_string()) else {
            continue;
        };
        return Some(CutRecipe {
            ticks: STONECUTTING_TICKS,
            results: vec![CutResult {
                item: stack.item(),
                count: stack.count().clamp(1, 64),
            }],
        });
    }
    None
}

/// 最多伤害前方 1 格内的实体（原逻辑）。
fn hurt_entities(host: &mut dyn ServerHost, front: [i32; 3]) {
    let Some(level) = host.level(host.dimension()) else {
        return;
    };
    let Some(entities) = level.entities_in(
        host,
        [front[0] as f64, front[1] as f64, front[2] as f64],
        [front[0] as f64 + 1.0, front[1] as f64 + 1.0, front[2] as f64 + 1.0],
    ) else {
        return;
    };
    for entity in entities {
        let _ = entity.hurt(host, SAW_DAMAGE_TYPE, SAW_DAMAGE, None, None);
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for SawPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let powered = kinetic_speed_at(host, level, pos).abs() > 1e-3;
        if !powered {
            return;
        }

        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let dir = crate::kinetic::facing_of(host, state).normal();
        let front = [pos[0] + dir[0], pos[1] + dir[1], pos[2] + dir[2]];

        // 1) 锯伤正前方一格内的实体
        hurt_entities(host, front);

        // 2) 切割正前方容器里的物品
        let Some(entity) = host.block_entity_identity(level, pos) else {
            return;
        };
        let Some(container) = level.capability(host, &ITEMS, front, None) else {
            let _ = SawPart::edit_state(host, entity, |_, state| {
                state.progress = 0;
            });
            return;
        };

        // 找第一条能匹配的「物品 + 配方」
        let size = container.size(host);
        let mut target: Option<(usize, ItemResource, CutRecipe)> = None;
        for index in 0..size {
            let Some(resource) = container.resource(host, index) else {
                continue;
            };
            if container.amount(host, index) == 0 {
                continue;
            }
            if let Some(recipe) = find_recipe(host, resource.item()) {
                target = Some((index, resource, recipe));
                break;
            }
        }

        let Some((index, resource, recipe)) = target else {
            let _ = SawPart::edit_state(host, entity, |_, state| {
                state.progress = 0;
            });
            return;
        };

        let finished = SawPart::edit_state(host, entity, |_, state| -> bool {
            state.progress += 1;
            if state.progress >= recipe.ticks {
                state.progress = 0;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
        if !finished {
            return;
        }

        // 同一个事务里：从槽里取 1 个输入，把结果塞回同一个容器
        let results = recipe.results;
        let _ = host.transaction(|host, tx| -> Result<bool, ()> {
            let taken = container.extract(host, tx, index, &resource, 1);
            if taken == 0 {
                return Ok(false);
            }
            for result in &results {
                let stack = ItemStack::new(result.item, result.count)
                    .unwrap_or_else(|| ItemStack::of(result.item));
                let resource = ItemResource::of(&stack);
                let _ = container.insert_any(host, tx, &resource, result.count);
            }
            Ok(true)
        });
    }
}

/// 注册机械锯：切割配方类型 + 方块实体类型 + Part（带切割进度状态）。
pub fn register(r: &mut dyn Registrar) {
    r.register_recipe_type(CUTTING_RECIPE_TYPE);
    r.register_raw_recipe_serializer(CUTTING_RECIPE_TYPE, CUTTING_RECIPE_TYPE);

    let saw_type = r
        .block_entity_type("mechanical_saw")
        .blocks(&[MECHANICAL_SAW])
        .build();
    let _ = r.block_entity_part_with_state(&saw_type, SawPart);
}
