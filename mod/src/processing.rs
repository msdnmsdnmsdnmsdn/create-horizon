//! 加工机（ROADMAP P2，对应 Create `content/processing`）。
//!
//! 当前进度：**机械压印机（mechanical_press）** 的第一版，最小闭环：
//! - 方块 `create:mechanical_press`（`kinetic.rs` 里声明 + `horizon:kinetic` 节点，消耗 8 SU/RPM）；
//! - 容器（`r.block_container`）：槽 0 = 输入（铁锭），槽 1 = 输出（铁板）；漏斗可从上面/侧面放进槽 0、从槽 1 抽出；
//! - `BlockEntityPart` + `BlockEntityPartState`（`AttachmentType<u32>`，带 codec，随区块存档）：存加工进度；
//! - `block_entity_tick`：当 `kinetic_speed_at(host, level, pos)` 转速非 0 且槽 0 是铁锭、槽 1 能放铁板时，
//!   进度 +1；满 [`PRESS_TICKS`] 后消耗 1 个铁锭、产出 1 个铁板（`create:iron_sheet`，在 `Hooks::items` 声明）。
//!
//! 简化点（后续替换）：
//! - 配方目前写死成「铁锭 → 铁板」，没有走 Horizon 的自定义配方类型；
//! - 槽位交互没有 GUI 菜单（`menu: None`），只能靠漏斗/管道进出；
//! - 没有动画/音效/粒子。

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityTickEvent, BlockKey, BlockPart, Compound, Host, Identifier, ItemKey, ItemStack,
    ModContainer, Registrar, ServerHost, Tag, kinetic_speed_at,
};

/// 压印一次需要的 tick 数。
pub const PRESS_TICKS: u32 = 100;

/// 输入物品 id（Create 压印配方里最典型的一条：铁锭 → 铁板）。
pub const INPUT_ITEM: &str = "minecraft:iron_ingot";
/// 输出物品 id。
pub const OUTPUT_ITEM: &str = "create:iron_sheet";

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

        let Some(input_key) = item_key(host, INPUT_ITEM) else {
            return;
        };
        let Some(output_key) = item_key(host, OUTPUT_ITEM) else {
            return;
        };

        let input_ok = event.entity.items[0]
            .as_ref()
            .is_some_and(|stack| stack.item() == input_key);
        let output_ok = match &event.entity.items[1] {
            None => true,
            Some(stack) => stack.item() == output_key && stack.count() < max_stack(host, output_key),
        };

        let can_work = powered && input_ok && output_ok;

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

        // 完成一次压印：消耗 1 个输入，产出 1 个输出
        if let Some(stack) = &mut event.entity.items[0] {
            let left = stack.count();
            if left <= 1 {
                event.entity.items[0] = None;
            } else {
                let _ = stack.set_count(left - 1);
            }
        }
        event.entity.items[1] = Some(match event.entity.items[1].take() {
            Some(mut out) => {
                let n = out.count();
                let _ = out.set_count(n + 1);
                out
            }
            None => ItemStack::of(output_key),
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

/// 在 `Hooks::register` 里注册压印机的容器与方块实体 Part。
///
/// 必须在 `kinetic::register` 之后调用也可以（两者互不依赖）；
/// 方块实体类型 `create_horizon:mechanical_press` 绑定方块 `create:mechanical_press`。
pub fn register(r: &mut dyn Registrar) {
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