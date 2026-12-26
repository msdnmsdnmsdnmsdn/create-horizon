use horizon_loader::bridge::{LogLevel, RecordingHost};
use horizon_loader::events::EventBus;
use horizon_loader::graph::GraphError;
use horizon_loader::loader::{discover, run, HorizonMod, ModContext, Phase, PhaseEvent};
use horizon_loader::manifest::Manifest;
use horizon_loader::version::Version;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

fn manifest(id: &str, version: &str, depends: &str, breaks: &str) -> Manifest {
    let text = format!(
        r#"{{"schemaVersion":1,"id":"{id}","version":"{version}","entrypoints":{{"main":["{id}::Mod"]}},"depends":{depends},"breaks":{breaks}}}"#
    );
    Manifest::parse(&text).expect("valid manifest")
}

fn tmpdir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("horizon-loader-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn discovers_nested_and_flat_manifests() {
    let dir = tmpdir("discover");
    fs::create_dir_all(dir.join("a")).unwrap();
    fs::write(
        dir.join("a/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"alpha","version":"1.0.0"}"#,
    )
    .unwrap();
    fs::write(
        dir.join("beta.json"),
        r#"{"schemaVersion":1,"id":"beta","version":"2.0.0"}"#,
    )
    .unwrap();
    fs::write(dir.join("junk.txt"), "ignored").unwrap();
    let found = discover(&dir).unwrap();
    let ids: Vec<_> = found.iter().map(|m| m.manifest.id.as_str()).collect();
    assert_eq!(ids, vec!["alpha", "beta"]);
}

#[test]
fn rejects_bad_manifests() {
    assert!(Manifest::parse(r#"{"schemaVersion":1,"id":"A","version":"1.0.0"}"#).is_err());
    assert!(Manifest::parse(r#"{"schemaVersion":1,"id":"ok","version":"x.y.z"}"#).is_err());
    assert!(Manifest::parse(r#"{"schemaVersion":9,"id":"ok","version":"1.0.0"}"#).is_err());
    assert!(Manifest::parse(
        r#"{"schemaVersion":1,"id":"ok","version":"1.0.0","environment":"both"}"#
    )
    .is_err());
}

#[test]
fn resolves_load_order_and_engine_version() {
    let mods = vec![
        manifest("addon", "1.0.0", r#"{"base":"^1.0.0"}"#, "{}"),
        manifest("base", "1.2.0", r#"{"horizon":">=26.3.0"}"#, "{}"),
        manifest("independent", "0.1.0", "{}", "{}"),
    ];
    let engine = Version::parse("26.3.0").unwrap();
    let plan = horizon_loader::resolve(&mods, Some(&engine), &Default::default()).unwrap();
    let pos = |id: &str| plan.order.iter().position(|x| x == id).unwrap();
    assert!(pos("base") < pos("addon"));
    assert_eq!(plan.order.len(), 3);

    let old_engine = Version::parse("26.2.0").unwrap();
    let errs = horizon_loader::resolve(&mods, Some(&old_engine), &Default::default()).unwrap_err();
    assert!(errs
        .iter()
        .any(|e| matches!(e, GraphError::VersionMismatch { dep, .. } if dep == "horizon")));
}

#[test]
fn reports_missing_cycle_and_breaks() {
    let missing = vec![manifest("moda", "1.0.0", r#"{"ghost":"*"}"#, "{}")];
    let errs = horizon_loader::resolve(&missing, None, &Default::default()).unwrap_err();
    assert!(matches!(errs[0], GraphError::MissingDependency { .. }));

    let cycle = vec![
        manifest("moda", "1.0.0", r#"{"modb":"*"}"#, "{}"),
        manifest("modb", "1.0.0", r#"{"moda":"*"}"#, "{}"),
    ];
    let errs = horizon_loader::resolve(&cycle, None, &Default::default()).unwrap_err();
    assert!(matches!(errs[0], GraphError::Cycle { .. }));

    let conflict = vec![
        manifest("moda", "1.0.0", "{}", r#"{"modb":"^1.0.0"}"#),
        manifest("modb", "1.5.0", "{}", "{}"),
    ];
    let errs = horizon_loader::resolve(&conflict, None, &Default::default()).unwrap_err();
    assert!(matches!(errs[0], GraphError::BreakViolation { .. }));
}

struct DemoMod {
    events: std::sync::Mutex<Vec<String>>,
}

impl HorizonMod for DemoMod {
    fn on_register(&self, ctx: &mut ModContext<'_>) -> Result<(), String> {
        ctx.block(&format!("{}:shaft", ctx.mod_id), "minecraft:oak_log")?;
        ctx.item(&format!("{}:sheet", ctx.mod_id), "minecraft:iron_ingot")?;
        ctx.recipe(
            "recipe/pressing/sheet.json",
            r#"{"type":"create:pressing"}"#,
        )?;
        Ok(())
    }
    fn on_phase(&self, phase: Phase, ctx: &mut ModContext<'_>) -> Result<(), String> {
        self.events
            .lock()
            .unwrap()
            .push(format!("{}:{phase:?}", ctx.mod_id));
        Ok(())
    }
}

#[test]
fn end_to_end_load_with_events_and_registry() {
    let dir = tmpdir("e2e");
    fs::create_dir_all(dir.join("base")).unwrap();
    fs::write(
        dir.join("base/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"base","version":"1.0.0","entrypoints":{"main":["base::Mod"]}}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("addon")).unwrap();
    fs::write(
        dir.join("addon/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"addon","version":"1.0.0","entrypoints":{"main":["addon::Mod"]},"depends":{"base":"^1.0.0"}}"#,
    )
    .unwrap();
    let mods = discover(&dir).unwrap();
    let mut catalog: HashMap<String, Box<dyn HorizonMod>> = HashMap::new();
    catalog.insert(
        "base::Mod".into(),
        Box::new(DemoMod {
            events: Default::default(),
        }),
    );
    catalog.insert(
        "addon::Mod".into(),
        Box::new(DemoMod {
            events: Default::default(),
        }),
    );

    let bus = EventBus::new();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen_clone = seen.clone();
    bus.on("loader.init", 10, move |payload: &mut dyn std::any::Any| {
        if let Some(ev) = payload.downcast_ref::<PhaseEvent>() {
            seen_clone.lock().unwrap().push(ev.mod_id.clone());
        }
    });
    let mut host = RecordingHost::default();
    let report = run(None, &mods, &catalog, &mut host, &bus).unwrap();

    assert_eq!(report.order, vec!["base".to_string(), "addon".to_string()]);
    assert_eq!(report.loaded, vec!["base".to_string(), "addon".to_string()]);
    assert!(report.failed.is_empty());
    assert_eq!(report.phases_run, 6);
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["base".to_string(), "addon".to_string()]
    );
    assert_eq!(host.blocks.len(), 2);
    assert!(host.blocks.contains_key("base:shaft"));
    assert_eq!(host.items.len(), 2);
    assert_eq!(host.recipes.len(), 2);
    assert!(host.logs.iter().any(|(l, _)| *l == LogLevel::Info));
}

#[test]
fn missing_entrypoint_is_reported_and_others_continue() {
    let dir = tmpdir("missing-entry");
    fs::create_dir_all(dir.join("ok")).unwrap();
    fs::write(
        dir.join("ok/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"okmod","version":"1.0.0","entrypoints":{"main":["ok::Mod"]}}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("bad")).unwrap();
    fs::write(
        dir.join("bad/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"badmod","version":"1.0.0","entrypoints":{"main":["bad::Mod"]}}"#,
    )
    .unwrap();
    let mods = discover(&dir).unwrap();
    let mut catalog: HashMap<String, Box<dyn HorizonMod>> = HashMap::new();
    catalog.insert(
        "ok::Mod".into(),
        Box::new(DemoMod {
            events: Default::default(),
        }),
    );
    let bus = EventBus::new();
    let mut host = RecordingHost::default();
    let report = run(None, &mods, &catalog, &mut host, &bus).unwrap();
    assert_eq!(report.loaded, vec!["okmod".to_string()]);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].0, "badmod");
    assert!(report.failed[0].1.contains("not found in catalog"));
}

#[test]
fn event_bus_orders_by_priority_then_registration() {
    let bus = EventBus::new();
    let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
    let o1 = order.clone();
    bus.on("tick", 0, move |_: &mut dyn std::any::Any| {
        o1.lock().unwrap().push("low")
    });
    let o2 = order.clone();
    bus.on("tick", 5, move |_: &mut dyn std::any::Any| {
        o2.lock().unwrap().push("high")
    });
    let o3 = order.clone();
    bus.on("tick", 0, move |_: &mut dyn std::any::Any| {
        o3.lock().unwrap().push("low2")
    });
    let mut payload = 1u32;
    assert_eq!(bus.emit("tick", &mut payload), 3);
    assert_eq!(*order.lock().unwrap(), vec!["high", "low", "low2"]);
    assert_eq!(bus.listener_count("tick"), 3);
}

#[test]
fn registry_rejects_duplicates_and_bad_ids() {
    let mut plan = horizon_loader::RegistryPlan::new();
    assert!(plan.add_block("create:shaft", "minecraft:oak_log").is_ok());
    assert!(plan.add_block("create:shaft", "minecraft:stone").is_err());
    assert!(plan.add_block("BadId", "minecraft:stone").is_err());
    assert!(plan
        .add_item("create:sheet", "minecraft:iron_ingot")
        .is_ok());
    assert!(plan.add_recipe("create", "../escape.json", "{}").is_err());
    assert!(plan.add_recipe("create", "recipe/a.json", "{}").is_ok());
    assert!(plan.add_recipe("create", "recipe/a.json", "{}").is_err());
    assert!(plan.add_recipe("other", "recipe/a.json", "{}").is_ok());
}

#[test]
fn bundle_recipes_are_scanned_and_staged() {
    let dir = tmpdir("bundle");
    fs::create_dir_all(dir.join("mymod/data/mymod/recipe/pressing")).unwrap();
    fs::write(
        dir.join("mymod/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"mymod","version":"1.0.0","entrypoints":{"main":["mymod::Mod"]}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("mymod/data/mymod/recipe/pressing/sheet.json"),
        r#"{"type":"create:pressing"}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("mymod/data/mymod/loot_table/blocks")).unwrap();
    fs::write(
        dir.join("mymod/data/mymod/loot_table/blocks/x.json"),
        r#"{}"#,
    )
    .unwrap();
    let found = discover(&dir).unwrap();
    assert_eq!(found[0].recipes.len(), 1);
    assert_eq!(found[0].recipes[0].path, "mymod:recipe/pressing/sheet.json");

    let mut catalog: HashMap<String, Box<dyn HorizonMod>> = HashMap::new();
    catalog.insert(
        "mymod::Mod".into(),
        Box::new(DemoMod {
            events: Default::default(),
        }),
    );
    let bus = EventBus::new();
    let mut host = RecordingHost::default();
    let report = run(None, &found, &catalog, &mut host, &bus).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert!(host
        .recipes
        .contains_key("mymod:mymod:recipe/pressing/sheet.json"));
}

#[test]
fn failure_propagates_to_dependents() {
    let dir = tmpdir("propagate");
    fs::create_dir_all(dir.join("root")).unwrap();
    fs::write(
        dir.join("root/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"rootmod","version":"1.0.0","entrypoints":{"main":["root::Mod"]}}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("leaf")).unwrap();
    fs::write(
        dir.join("leaf/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"leafmod","version":"1.0.0","entrypoints":{"main":["leaf::Mod"]},"depends":{"rootmod":"*"}}"#,
    )
    .unwrap();
    let found = discover(&dir).unwrap();
    let mut catalog: HashMap<String, Box<dyn HorizonMod>> = HashMap::new();
    // root 没放进 catalog -> 失败；leaf 即使有入口也应被跳过
    catalog.insert(
        "leaf::Mod".into(),
        Box::new(DemoMod {
            events: Default::default(),
        }),
    );
    let bus = EventBus::new();
    let mut host = RecordingHost::default();
    let report = run(None, &found, &catalog, &mut host, &bus).unwrap();
    assert!(report.loaded.is_empty());
    assert_eq!(report.failed.len(), 2);
    let leaf = report
        .failed
        .iter()
        .find(|(id, _)| id == "leafmod")
        .unwrap();
    assert!(leaf.1.contains("depends on failed mod 'rootmod'"));
}

#[test]
fn modlist_filters_disabled_mods_and_persists() {
    let dir = tmpdir("modlist");
    let mut list = horizon_loader::ModList::default();
    assert!(list.is_enabled("create"));
    list.set_enabled("create", false);
    assert!(!list.is_enabled("create"));
    list.save(&dir).unwrap();
    let loaded = horizon_loader::ModList::load(&dir).unwrap();
    assert!(!loaded.is_enabled("create"));
    assert!(loaded.is_enabled("other"));

    fs::create_dir_all(dir.join("a")).unwrap();
    fs::write(
        dir.join("a/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"aaa","version":"1.0.0"}"#,
    )
    .unwrap();
    let mut l2 = horizon_loader::ModList::default();
    l2.set_enabled("aaa", false);
    assert!(horizon_loader::discover_enabled(&dir, &l2)
        .unwrap()
        .is_empty());
}

#[test]
fn load_order_constraints_override_alphabetical_order() {
    // 三个互不依赖的模组：名字顺序是 aaa < mmm < zzz；
    // 约束：aaa 必须在 zzz 之前（默认就满足），mmm 必须在 zzz 之后，zzz 必须在 aaa 之后 → aaa, zzz, mmm
    let a: Manifest =
        Manifest::parse(r#"{"schemaVersion":1,"id":"aaa","version":"1.0.0","loadBefore":["zzz"]}"#)
            .unwrap();
    let m: Manifest =
        Manifest::parse(r#"{"schemaVersion":1,"id":"mmm","version":"1.0.0","loadAfter":["zzz"]}"#)
            .unwrap();
    let z: Manifest =
        Manifest::parse(r#"{"schemaVersion":1,"id":"zzz","version":"1.0.0","loadAfter":["aaa"]}"#)
            .unwrap();
    let plan = horizon_loader::resolve(&[z, m, a], None, &Default::default()).unwrap();
    assert_eq!(plan.order, vec!["aaa", "zzz", "mmm"]);
    // 未安装的约束目标只给 warning，不影响加载
    let w: Manifest = Manifest::parse(
        r#"{"schemaVersion":1,"id":"www","version":"1.0.0","loadAfter":["ghost"]}"#,
    )
    .unwrap();
    let plan = horizon_loader::resolve(&[w], None, &Default::default()).unwrap();
    assert_eq!(plan.order, vec!["www"]);
    assert!(plan.warnings.iter().any(|x| x.contains("ghost")));
}

#[test]
fn conflicting_load_order_constraints_are_reported() {
    let x =
        Manifest::parse(r#"{"schemaVersion":1,"id":"xxx","version":"1.0.0","loadAfter":["yyy"]}"#)
            .unwrap();
    let y =
        Manifest::parse(r#"{"schemaVersion":1,"id":"yyy","version":"1.0.0","loadAfter":["xxx"]}"#)
            .unwrap();
    let errs = horizon_loader::resolve(&[x, y], None, &Default::default()).unwrap_err();
    assert!(
        matches!(errs[0], GraphError::OrderConflict { .. }),
        "errs: {errs:?}"
    );

    // 自引用同样是冲突
    let s = Manifest::parse(
        r#"{"schemaVersion":1,"id":"self","version":"1.0.0","loadBefore":["self"]}"#,
    )
    .unwrap();
    let errs = horizon_loader::resolve(&[s], None, &Default::default()).unwrap_err();
    assert!(
        matches!(errs[0], GraphError::OrderConflict { .. }),
        "errs: {errs:?}"
    );
}

#[test]
fn dependency_cycle_still_reported_as_cycle() {
    let x = Manifest::parse(
        r#"{"schemaVersion":1,"id":"xxx","version":"1.0.0","depends":{"yyy":"*"}}"#,
    )
    .unwrap();
    let y = Manifest::parse(
        r#"{"schemaVersion":1,"id":"yyy","version":"1.0.0","depends":{"xxx":"*"}}"#,
    )
    .unwrap();
    let errs = horizon_loader::resolve(&[x, y], None, &Default::default()).unwrap_err();
    assert!(
        matches!(errs[0], GraphError::Cycle { .. }),
        "errs: {errs:?}"
    );
}

#[test]
fn provides_satisfies_dependency_and_respects_version() {
    let base = Manifest::parse(
        r#"{"schemaVersion":1,"id":"base-mod","version":"1.3.0","provides":["create-api"]}"#,
    )
    .unwrap();
    let user = Manifest::parse(
        r#"{"schemaVersion":1,"id":"addon","version":"1.0.0","depends":{"create-api":"^1.0.0"}}"#,
    )
    .unwrap();
    let plan = horizon_loader::resolve(&[user, base], None, &Default::default()).unwrap();
    assert_eq!(plan.order, vec!["base-mod", "addon"]);

    // 版本不满足 -> VersionMismatch（版本按提供方模组的版本算）
    let old = Manifest::parse(
        r#"{"schemaVersion":1,"id":"old-mod","version":"0.9.0","provides":["create-api"]}"#,
    )
    .unwrap();
    let user = Manifest::parse(
        r#"{"schemaVersion":1,"id":"addon","version":"1.0.0","depends":{"create-api":"^1.0.0"}}"#,
    )
    .unwrap();
    let errs = horizon_loader::resolve(&[old, user], None, &Default::default()).unwrap_err();
    assert!(
        matches!(errs[0], GraphError::VersionMismatch { .. }),
        "errs: {errs:?}"
    );

    // 非法 provides / provides 自己的 id 在清单校验阶段就拒绝
    assert!(Manifest::parse(
        r#"{"schemaVersion":1,"id":"ok","version":"1.0.0","provides":["Bad"]}"#
    )
    .is_err());
    assert!(Manifest::parse(
        r#"{"schemaVersion":1,"id":"ok","version":"1.0.0","provides":["ok"]}"#
    )
    .is_err());
}

#[test]
fn duplicate_provides_are_rejected() {
    let a = Manifest::parse(
        r#"{"schemaVersion":1,"id":"aaa","version":"1.0.0","provides":["create-api"]}"#,
    )
    .unwrap();
    let b = Manifest::parse(
        r#"{"schemaVersion":1,"id":"bbb","version":"1.0.0","provides":["create-api"]}"#,
    )
    .unwrap();
    let errs = horizon_loader::resolve(&[a, b], None, &Default::default()).unwrap_err();
    assert!(
        matches!(errs[0], GraphError::DuplicateProvides { .. }),
        "errs: {errs:?}"
    );

    // provides 占了别的模组的真实 id 也算冲突
    let real =
        Manifest::parse(r#"{"schemaVersion":1,"id":"create-api","version":"1.0.0"}"#).unwrap();
    let thief = Manifest::parse(
        r#"{"schemaVersion":1,"id":"thief","version":"1.0.0","provides":["create-api"]}"#,
    )
    .unwrap();
    let errs = horizon_loader::resolve(&[real, thief], None, &Default::default()).unwrap_err();
    assert!(
        matches!(errs[0], GraphError::DuplicateProvides { .. }),
        "errs: {errs:?}"
    );
}

#[test]
fn registering_in_foreign_namespace_fails_the_mod() {
    struct RogueMod;
    impl HorizonMod for RogueMod {
        fn on_register(&self, ctx: &mut ModContext<'_>) -> Result<(), String> {
            ctx.block("minecraft:stolen_block", "minecraft:stone")
        }
    }
    let dir = tmpdir("rogue-ns");
    fs::create_dir_all(dir.join("rogue")).unwrap();
    fs::write(
        dir.join("rogue/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"rogue","version":"1.0.0","entrypoints":{"main":["rogue::Mod"]}}"#,
    )
    .unwrap();
    let found = discover(&dir).unwrap();
    let mut catalog: HashMap<String, Box<dyn HorizonMod>> = HashMap::new();
    catalog.insert("rogue::Mod".into(), Box::new(RogueMod));
    let bus = EventBus::new();
    let mut host = RecordingHost::default();
    let report = run(None, &found, &catalog, &mut host, &bus).unwrap();
    assert!(report.loaded.is_empty());
    assert_eq!(report.failed.len(), 1);
    let reason = &report.failed[0].1;
    assert!(reason.contains("namespace"), "reason: {reason}");
    assert!(
        host.blocks.is_empty(),
        "nothing may be staged: {:?}",
        host.blocks
    );
}

#[test]
fn environment_filters_mods_by_side() {
    use horizon_loader::{discover_enabled_for_side, ModList, Side};
    let dir = tmpdir("side");
    fs::create_dir_all(dir.join("c")).unwrap();
    fs::write(
        dir.join("c/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"client-only","version":"1.0.0","environment":"client"}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("s")).unwrap();
    fs::write(
        dir.join("s/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"server-only","version":"1.0.0","environment":"server"}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("b")).unwrap();
    fs::write(
        dir.join("b/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"both-sides","version":"1.0.0"}"#,
    )
    .unwrap();
    let list = ModList::default();
    let ids = |side: Side| -> Vec<String> {
        discover_enabled_for_side(&dir, &list, side)
            .unwrap()
            .into_iter()
            .map(|m| m.manifest.id)
            .collect()
    };
    assert_eq!(ids(Side::Client), vec!["both-sides", "client-only"]);
    assert_eq!(ids(Side::Server), vec!["both-sides", "server-only"]);
}

#[test]
fn config_store_creates_merges_and_persists() {
    use horizon_loader::config::set_path;
    use horizon_loader::ConfigStore;
    use serde_json::json;

    let dir = tmpdir("config");
    let mut store = ConfigStore::new(&dir);
    let defaults = json!({"enabled": true, "speed": {"max": 64, "min": 1}});
    let first = store
        .load_or_init("create", defaults.clone())
        .unwrap()
        .clone();
    assert_eq!(first, defaults);
    assert!(dir.join("config/create.json").is_file());

    // 玩家改了一个键并删掉一个嵌套键：再加载时保留改动、补齐缺失默认键
    let edited = json!({"enabled": false, "speed": {"max": 128}});
    store.set("create", edited).unwrap();
    let mut store2 = ConfigStore::new(&dir);
    let merged = store2
        .load_or_init("create", defaults.clone())
        .unwrap()
        .clone();
    assert_eq!(
        merged,
        json!({"enabled": false, "speed": {"max": 128, "min": 1}})
    );
    // 回写后的文件也是合并结果
    let on_disk: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("config/create.json")).unwrap()).unwrap();
    assert_eq!(on_disk, merged);

    // 类型不符时保留玩家值
    let mut store3 = ConfigStore::new(&dir);
    store3.set("weird", json!({"speed": "fast"})).unwrap();
    let merged = store3
        .load_or_init("weird", json!({"speed": 10}))
        .unwrap()
        .clone();
    assert_eq!(merged, json!({"speed": "fast"}));

    // 非对象默认值/配置值直接拒绝
    let mut store4 = ConfigStore::new(&dir);
    assert!(store4.load_or_init("bad", json!(42)).is_err());
    assert!(store4.set("bad", json!([1, 2])).is_err());

    // set_path 建嵌套键
    let mut v = json!({});
    set_path(&mut v, "a.b.c", json!(3)).unwrap();
    assert_eq!(v, json!({"a": {"b": {"c": 3}}}));
}

#[test]
fn registry_validates_templates() {
    use horizon_loader::registry::RegistryPlan;
    let mut plan = RegistryPlan::new();
    assert!(plan.add_block("demo:ok", "minecraft:oak_log").is_ok());
    assert!(plan.add_block("demo:bad", "oak_log").is_err());
    assert!(plan
        .add_item("demo:ok_item", "minecraft:iron_ingot")
        .is_ok());
    assert!(plan.add_item("demo:bad_item", "minecraft:").is_err());
    // 校验失败不能污染暂存表
    assert_eq!(plan.blocks().len(), 1);
    assert_eq!(plan.items().len(), 1);
}
