//! 加工机（ROADMAP P2，对应 Create `content/processing`）。
//!
//! 当前进度：**机械压印机（mechanical_press）**，读数据驱动的压印配方：
//! - 方块 `create:mechanical_press`（`kinetic.rs` 里声明 + `horizon:kinetic` 节点，消耗 8 SU/RPM）；
//! - 容器（`r.block_container`）：槽 0 = 输入，槽 1 = 输出；自动化只能往槽 0 塞、从槽 1 抽；
//! - `BlockEntityPart` + `BlockEntityPartState`（`AttachmentType<u32>`，带 codec，随区块存档）：存加工进度；
//! - 配方：`Hooks::register` 里 `register_recipe_type("create:pressing")` +
//!   `register_raw_recipe_serializer("create:pressing", "create:pressing")`，
//!   配方文件在 `data/create/recipe/pressing/*.json`（Create 原版格式：
//!   `ingredients: [{"item": "..."}]`、`results: [{"id": "...", "count": 1}]`）；
//!   tick 里用 `host.recipes_of_type("create:pressing")` 取当前生效配方（支持数据包覆盖/`/reload`），
//!   再用 `host.recipe_ingredient` / `host.recipe_result` 解析：输入支持 `{"item": ...}` 与
//!   `{"tag": ...}`（tag 会展开成物品集合再匹配），输出支持 `{"id": ..., "count": n}`。
//! - `block_entity_tick`：`kinetic_speed_at(host, level, pos)` 转速非 0 且输入能匹配某条配方、
//!   输出槽放得下时，进度 +1；满 [`PRESS_TICKS`] 后消耗 1 个输入、产出配方的结果。
//!
//! 简化点（后续替换）：
//! - 只匹配单输入 / 单产出配方，不支持多输入或多结果；
//! - 槽位交互没有 GUI 菜单（`menu: None`），只能靠漏斗/管道进出；
//! - 没有动画/音效/粒子。

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityTickEvent, BlockKey, BlockPart, Compound, Host, Identifier, ItemKey, ItemStack,
    ModContainer, Registrar, ServerHost, Tag, kinetic_speed_at,
};

/// 压印一次需要的 tick 数。
pub const PRESS_TICKS: u32 = 100;

/// 压印配方类型 id（也是原始 JSON 序列化器 id）。
pub const PRESSING_RECIPE_TYPE: &str = "create:pressing";

/// 由压印机产出的物品（`Hooks::items` 里逐条声明；目前两条配方各产一种）。
pub const PRESS_ITEMS: [&str; 2] = ["create:iron_sheet", "create:golden_sheet"];

/// 方块实体状态：压印进度（tick）。
static PRESS_PROGRESS: AttachmentType<u32> = AttachmentType {
    namespace: "create_horizon",
    name: "press_progress",
    default: || 0,
    codec: Some(AttachmentCodec {
        encode: |progress| Ok([("progress".into(), Tag::Int(*progress as i32))].into()),
        decode: |data: &Compound| match data.get(&"progress".into()) {
            Some(Tag::Int(n)) if *n >= 0 => Ok(*n as u32),
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// 机械压印机的方块实体 Part：只有 tick。
#[derive(Debug, Default, Clone, Copy)]
pub struct MechanicalPressPart;

// BlockEntityPart 要求先实现 BlockPart；压印机的方块行为暂时都走默认。
#[mod_api::horizon_part]
impl BlockPart for MechanicalPressPart {}

impl BlockEntityPartState for MechanicalPressPart {
    type Data = u32;
    const DATA: &'static AttachmentType<u32> = &PRESS_PROGRESS;
}

/// 一条匹配到的压印配方：产出物品与数量。
struct PressRecipe {
    result: ItemKey,
    count: u32,
}

/// 在 `create:pressing` 的当前生效配方里找输入 `input` 能用的那一条。
///
/// 用 Horizon 的 `Host::recipe_ingredient` / `Host::recipe_result` 解析：
/// 输入支持 `{"item": "..."}`、`{"tag": "..."}`（展开成物品集合）和纯字符串；只取单输入配方的第一条 ingredient。
/// 输出支持 `{"id": "...", "count": n}` / 纯字符串（返回带数量的 `ItemStack`）。
fn find_recipe(host: &dyn Host, input: ItemKey) -> Option<PressRecipe> {
    let recipes = host.recipes_of_type(PRESSING_RECIPE_TYPE);
    for recipe in recipes.iter() {
        let json = &recipe.json;

        let Some(ingredients) = json.get("ingredients").and_then(|v| v.as_array()) else {
            continue;
        };
        // 压印机在 Create 里是单输入配方；多要素配方先跳过
        if ingredients.len() != 1 {
            continue;
        }
        let ingredient = &ingredients[0];
        // 把 Create 的 ingredient 对象转成 `Host::recipe_ingredient` 认识的文本：
        //   {"item": "a:b"} → "a:b"；{"tag": "a:b"} → "#a:b"；字符串原样
        let Some(id_text) = ingredient
            .as_str()
            .map(str::to_owned)
            .or_else(|| Some(format!("{}", ingredient.get("item")?.as_str()?)))
            .or_else(|| Some(format!("#{}", ingredient.get("tag")?.as_str()?)))
        else {
            continue;
        };
        let Ok(Some(parsed)) = host.recipe_ingredient(&format!("\"{id_text}\"")) else {
            continue;
        };
        // `Ingredient::items` 是物品 id 集合；当前 `dyn Host` 上拿不到 `item_key_id`（Metadata 访问），
        // 所以反过来把集合里的 id 解析成 `ItemKey` 与输入比较（集合很小）。
        let matched = parsed.items.iter().any(|id| {
            Identifier::parse(id)
                .ok()
                .and_then(|identifier| host.item_key(&identifier))
                == Some(input)
        });
        if !matched {
            continue;
        }

        let Some(result_value) = json
            .get("results")
            .and_then(|v| v.as_array())
            .and_then(|list| list.first())
        else {
            continue;
        };
        let Ok(Some(result_stack)) = host.recipe_result(&result_value.to_string()) else {
            continue;
        };
        return Some(PressRecipe {
            result: result_stack.item(),
            count: result_stack.count().clamp(1, 99),
        });
    }
    None
}

#[mod_api::horizon_part]
impl BlockEntityPart for MechanicalPressPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        if event.entity.items.len() < 2 {
            // 容器还没准备好（或存档里槽位数不对）：本轮不加工
            return;
        }
        // 当前 SDK 里 BlockEntityTickEvent::pos 已经是 [i32; 3]
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };

        // 只有转速非 0（网络有源、没冲突、没应力过载）时才工作
        let powered = kinetic_speed_at(host, level, pos).abs() > 1e-3;

        let recipe = event.entity.items[0]
            .as_ref()
            .and_then(|stack| find_recipe(host, stack.item()));

        let can_work = match &recipe {
            Some(recipe) => {
                powered
                    && match &event.entity.items[1] {
                        None => true,
                        Some(out) => {
                            out.item() == recipe.result
                                && out.count() + recipe.count <= max_stack(host, recipe.result)
                        }
                    }
            }
            None => false,
        };

        let Some(entity) = host.block_entity_identity(level, pos) else {
            return;
        };
        let finished = MechanicalPressPart::edit_state(host, entity, |_, progress| {
            if !can_work {
                *progress = 0;
                return false;
            }
            *progress += 1;
            if *progress >= PRESS_TICKS {
                *progress = 0;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);

        if !finished {
            return;
        }
        let Some(recipe) = recipe else {
            return;
        };

        // 完成一次压印：消耗 1 个输入
        if let Some(stack) = &mut event.entity.items[0] {
            let left = stack.count();
            if left <= 1 {
                event.entity.items[0] = None;
            } else {
                let _ = stack.set_count(left - 1);
            }
        }
        // 产出配方的结果（叠加到已有输出上）
        event.entity.items[1] = Some(match event.entity.items[1].take() {
            Some(mut out) => {
                let n = out.count() + recipe.count;
                let _ = out.set_count(n);
                out
            }
            None => ItemStack::new(recipe.result, recipe.count).unwrap_or_else(|| ItemStack::of(recipe.result)),
        });
    }
}

fn item_key(host: &dyn Host, id: &str) -> Option<ItemKey> {
    let identifier = Identifier::parse(id).ok()?;
    host.item_key(&identifier)
}

fn max_stack(host: &dyn Host, item: ItemKey) -> u32 {
    host.max_stack_size(item).unwrap_or(64)
}

/// 在 `Hooks::register` 里注册压印机的配方类型、容器与方块实体 Part。
pub fn register(r: &mut dyn Registrar) {
    // 自定义配方类型 + 原样保留 JSON 的序列化器：配方文件写 "type": "create:pressing"
    r.register_recipe_type(PRESSING_RECIPE_TYPE);
    r.register_raw_recipe_serializer(PRESSING_RECIPE_TYPE, PRESSING_RECIPE_TYPE);

    let press_block: BlockKey = r.block_key(crate::kinetic::MECHANICAL_PRESS);
    r.block_container(
        &press_block,
        ModContainer {
            slots: 2,
            // 六个面（下、上、北、南、西、东）都能看到两个槽
            faces: [vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1]],
            // 自动化只能往槽 0 塞、从槽 1 抽
            inputs: vec![0],
            outputs: vec![1],
            menu: None,
        },
    );

    let press_type = r
        .block_entity_type("mechanical_press")
        .blocks(&["create:mechanical_press"])
        .build();
    let _ = r.block_entity_part_with_state(&press_type, MechanicalPressPart);
}