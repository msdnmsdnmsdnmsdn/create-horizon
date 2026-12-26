//! Fabric 兼容层集成测试：目录模组、`.jar`、嵌套 jar、依赖解析、按侧加载、纯数据模组原生注册。

use flate2::write::DeflateEncoder;
use flate2::Compression;
use horizon_loader::fabric::{FabricBuiltins, FabricEnvironment, FabricModJson, NativeSupport};
use horizon_loader::manifest::Side;
use horizon_loader::registry::RegistryPlan;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_horizon-loader")
}

fn tmpdir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "horizon-loader-fabric-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_mod_dir(root: &Path, name: &str, mod_json: &str, extra: &[(&str, &str)]) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("fabric.mod.json"), mod_json).unwrap();
    for (rel, content) in extra {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    dir
}

/// 构造 ZIP（支持存储 / deflate），与 `jar.rs` 的测试构造器同构。
fn build_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for (name, payload, deflate) in entries {
        let local_off = out.len() as u32;
        let (method, comp): (u16, Vec<u8>) = if *deflate {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(payload).unwrap();
            (8, enc.finish().unwrap())
        } else {
            (0, payload.to_vec())
        };
        let name_b = name.as_bytes();
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_b);
        out.extend_from_slice(&comp);

        cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&local_off.to_le_bytes());
        cd.extend_from_slice(name_b);
    }
    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

const RECIPE_JSON: &str = r#"{"type":"minecraft:crafting_shapeless","ingredients":[{"item":"minecraft:dirt"}],"result":{"id":"minecraft:diamond","count":1}}"#;

#[test]
fn data_only_dir_mod_is_discovered_and_registers_recipes() {
    let root = tmpdir("dataonly");
    write_mod_dir(
        &root,
        "recipes",
        r#"{"schemaVersion":1,"id":"datamod","version":"1.0.0","name":"Data Mod","depends":{"minecraft":"1.21.x"}}"#,
        &[("data/datamod/recipe/diamond_from_dirt.json", RECIPE_JSON)],
    );
    let env = FabricEnvironment::discover(&root, &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    assert_eq!(env.mods.len(), 1);
    let m = &env.mods[0];
    assert_eq!(m.manifest.id, "datamod");
    assert_eq!(m.native_support(), NativeSupport::DataOnly);
    assert_eq!(m.recipes.len(), 1);
    assert_eq!(m.recipes[0].path, "datamod:recipe/diamond_from_dirt.json");

    let mut plan = RegistryPlan::new();
    let report = env.register_data_only(Side::Client, &mut plan).unwrap();
    assert_eq!(report.registered_mods, vec!["datamod".to_string()]);
    assert_eq!(report.recipes, 1);
    assert!(report.skipped_jvm.is_empty());
    assert_eq!(plan.recipes().len(), 1);
    assert_eq!(plan.recipes()[0].owner, "datamod");

    // 依赖图：minecraft 已由内置消解，没有外部依赖
    let load = env.resolve_for_side(Side::Server).unwrap();
    assert_eq!(load.order, vec!["datamod".to_string()]);
}

#[test]
fn jar_with_entrypoints_mixins_and_nested_jar() {
    let root = tmpdir("jar");
    // 嵌套 jar：纯数据模组，自带配方
    let nested = build_zip(&[
        (
            "fabric.mod.json",
            br#"{"schemaVersion":1,"id":"nestedlib","version":"0.2.0","environment":"*"}"#,
            true,
        ),
        (
            "data/nestedlib/recipe/from_nested.json",
            RECIPE_JSON.as_bytes(),
            true,
        ),
    ]);
    let outer = build_zip(&[
        (
            "fabric.mod.json",
            br#"{
                "schemaVersion": 1,
                "id": "outermod",
                "version": "2.1.0+mc1.21.1",
                "environment": "client",
                "entrypoints": {"main": ["com.example.OuterMod"], "client": [{"adapter": "kotlin", "value": "com.example.Kt::init"}]},
                "mixins": ["outermod.mixins.json", {"config": "outermod.client.mixins.json", "environment": "client"}],
                "accessWidener": "outermod.accesswidener",
                "depends": {"fabricloader": ">=0.15", "fabric-api": "*", "minecraft": "~1.21", "java": ">=17", "nestedlib": "^0.2.0"},
                "jars": ["META-INF/jars/nestedlib.jar"]
            }"#,
            true,
        ),
        ("outermod.mixins.json", br#"{"required":true,"package":"com.example.mixin","mixins":[]}"#, true),
        ("outermod.client.mixins.json", b"{}", true),
        ("outermod.accesswidener", b"accessWidener v2 named", false),
        ("com/example/OuterMod.class", b"\xCA\xFE\xBA\xBE", false),
        ("assets/outermod/lang/en_us.json", b"{}", true),
        ("META-INF/jars/nestedlib.jar", &nested, false),
    ]);
    let jar_path = root.join("outermod-2.1.0.jar");
    fs::write(&jar_path, outer).unwrap();

    let env = FabricEnvironment::discover(&jar_path, &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    assert!(env.warnings.is_empty(), "{:?}", env.warnings);
    assert_eq!(env.mods.len(), 2);
    let ids: Vec<&str> = env.mods.iter().map(|m| m.manifest.id.as_str()).collect();
    assert!(
        ids.contains(&"nestedlib") && ids.contains(&"outermod"),
        "{ids:?}"
    );

    let outer = env
        .mods
        .iter()
        .find(|m| m.manifest.id == "outermod")
        .unwrap();
    assert_eq!(outer.native_support(), NativeSupport::RequiresJvm);
    assert_eq!(outer.metadata.environment(), "client");
    assert_eq!(outer.entrypoints("main").len(), 1);
    assert_eq!(outer.entrypoints("main")[0].value(), "com.example.OuterMod");
    assert_eq!(outer.entrypoints("client")[0].adapter(), Some("kotlin"));
    assert_eq!(outer.mixin_configs.len(), 2);
    assert_eq!(
        outer.access_widener.as_deref(),
        Some("outermod.accesswidener")
    );
    assert_eq!(
        outer.nested_jars,
        vec!["META-INF/jars/nestedlib.jar".to_string()]
    );
    assert!(outer
        .asset_files
        .iter()
        .any(|f| f == "assets/outermod/lang/en_us.json"));
    // 外部依赖里只剩 nestedlib（内置依赖已消解）
    assert_eq!(outer.manifest.depends.len(), 1);
    assert_eq!(
        outer.manifest.depends.get("nestedlib").unwrap(),
        ">=0.2.0, <0.3.0-"
    );

    let nested_mod = env
        .mods
        .iter()
        .find(|m| m.manifest.id == "nestedlib")
        .unwrap();
    assert_eq!(nested_mod.native_support(), NativeSupport::DataOnly);
    assert_eq!(nested_mod.recipes.len(), 1);
    assert_eq!(
        nested_mod
            .source
            .describe()
            .contains("!/META-INF/jars/nestedlib.jar"),
        true
    );

    // 客户端侧依赖解析：nestedlib 先于 outermod
    let plan = env.resolve_for_side(Side::Client).unwrap();
    assert_eq!(
        plan.order,
        vec!["nestedlib".to_string(), "outermod".to_string()]
    );
    // 服务端侧：outermod 是 client-only，被过滤；nestedlib 仍在
    let server = env.resolve_for_side(Side::Server).unwrap();
    assert_eq!(server.order, vec!["nestedlib".to_string()]);

    // 数据注册（客户端侧）：outermod 需要 JVM 被跳过，nestedlib 的配方被注册
    let mut reg = RegistryPlan::new();
    let report = env.register_data_only(Side::Client, &mut reg).unwrap();
    assert_eq!(report.registered_mods, vec!["nestedlib".to_string()]);
    assert_eq!(report.skipped_jvm, vec!["outermod".to_string()]);
    assert_eq!(reg.recipes().len(), 1);
    // 服务端侧：outermod 不参与，因此也没有 skipped_jvm
    let mut reg_server = RegistryPlan::new();
    let report_server = env
        .register_data_only(Side::Server, &mut reg_server)
        .unwrap();
    assert_eq!(report_server.registered_mods, vec!["nestedlib".to_string()]);
    assert!(report_server.skipped_jvm.is_empty());
}

#[test]
fn dependency_order_and_version_errors() {
    let root = tmpdir("deps");
    write_mod_dir(
        &root,
        "app",
        r#"{"schemaVersion":1,"id":"appmod","version":"1.0.0","depends":{"libmod":["1.2.x",">=1.4.0 <1.5.0"]}}"#,
        &[],
    );
    write_mod_dir(
        &root,
        "lib",
        r#"{"schemaVersion":1,"id":"libmod","version":"1.2.7","provides":["lib-api"]}"#,
        &[],
    );
    let env = FabricEnvironment::discover(&root, &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    let plan = env.resolve_for_side(Side::Client).unwrap();
    assert_eq!(plan.order, vec!["libmod".to_string(), "appmod".to_string()]);

    // 版本不满足 → VersionMismatch
    write_mod_dir(
        &root,
        "lib",
        r#"{"schemaVersion":1,"id":"libmod","version":"0.9.0"}"#,
        &[],
    );
    let env = FabricEnvironment::discover(&root, &FabricBuiltins::default()).unwrap();
    let errs = env.resolve_for_side(Side::Client).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| matches!(e, horizon_loader::GraphError::VersionMismatch { .. })),
        "{errs:?}"
    );
}

#[test]
fn bad_metadata_is_isolated_and_missing_jarsreported() {
    let root = tmpdir("bad");
    // 正常模组
    write_mod_dir(
        &root,
        "ok",
        r#"{"schemaVersion":1,"id":"okmod","version":"1.0.0"}"#,
        &[],
    );
    // id 非法
    write_mod_dir(
        &root,
        "bad_id",
        r#"{"schemaVersion":1,"id":"Bad Mod","version":"1.0.0"}"#,
        &[],
    );
    // 依赖内置版本不满足
    write_mod_dir(
        &root,
        "bad_mc",
        r#"{"schemaVersion":1,"id":"badmc","version":"1.0.0","depends":{"minecraft":">=1.22"}}"#,
        &[],
    );
    // 普通 jar（不是 Fabric 模组）→ 只记 warning
    fs::write(
        root.join("plain.jar"),
        build_zip(&[("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0", false)]),
    )
    .unwrap();
    // 按 fabric-api 关闭时的报错
    write_mod_dir(
        &root,
        "needs_api",
        r#"{"schemaVersion":1,"id":"needsapi","version":"1.0.0","depends":{"fabric-api":"*"}}"#,
        &[],
    );

    let env = FabricEnvironment::discover(&root, &FabricBuiltins::default()).unwrap();
    let ids: Vec<&str> = env.mods.iter().map(|m| m.manifest.id.as_str()).collect();
    assert!(ids.contains(&"okmod"));
    assert!(ids.contains(&"needsapi"));
    assert_eq!(env.errors.len(), 2, "{:?}", env.errors);
    assert!(
        env.warnings.iter().any(|w| w.contains("plain.jar")),
        "{:?}",
        env.warnings
    );

    // 把 fabric-api 设为不提供 → needsapi 的依赖变成普通依赖，解析时报缺失
    let mut no_api = FabricBuiltins::default();
    no_api.fabric_api = None;
    let env = FabricEnvironment::discover(&root, &no_api).unwrap();
    assert_eq!(env.errors.len(), 2, "{:?}", env.errors);
    let errs = env.resolve_for_side(Side::Client).unwrap_err();
    assert!(
        errs.iter().any(|e| matches!(
            e,
            horizon_loader::GraphError::MissingDependency { dep, .. } if dep == "fabric-api"
        )),
        "{errs:?}"
    );
}

#[test]
fn missing_nested_and_missing_mixin_warn() {
    let root = tmpdir("nestedmissing");
    let jar = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"brokenmod","version":"1.0.0","mixins":["brokenmod.mixins.json"],"jars":["META-INF/jars/gone.jar"]}"#,
        true,
    )]);
    let jar_path = root.join("broken.jar");
    fs::write(&jar_path, jar).unwrap();
    let env = FabricEnvironment::discover(&jar_path, &FabricBuiltins::default()).unwrap();
    assert!(
        env.errors
            .iter()
            .any(|e| e.to_string().contains("gone.jar")),
        "{:?}",
        env.errors
    );
    assert!(
        env.warnings
            .iter()
            .any(|w| w.contains("brokenmod.mixins.json")),
        "{:?}",
        env.warnings
    );
}

#[test]
fn metadata_requires_jvm_for_java_only() {
    let plain = r#"{"schemaVersion":1,"id":"xmod","version":"1.0"}"#;
    let meta = FabricModJson::parse(plain).unwrap();
    assert!(!meta.requires_jvm());

    let with_entry =
        r#"{"schemaVersion":1,"id":"xmod","version":"1.0","entrypoints":{"main":["a.B"]}}"#;
    assert!(FabricModJson::parse(with_entry).unwrap().requires_jvm());

    let with_mixin =
        r#"{"schemaVersion":1,"id":"xmod","version":"1.0","mixins":["x.mixins.json"]}"#;
    assert!(FabricModJson::parse(with_mixin).unwrap().requires_jvm());
}

#[test]
fn cli_fabric_subcommand_prints_summary_and_load_order() {
    let root = tmpdir("cli");
    write_mod_dir(
        &root,
        "data",
        r#"{"schemaVersion":1,"id":"datamod","version":"1.0.0"}"#,
        &[("data/datamod/recipe/r.json", RECIPE_JSON)],
    );
    write_mod_dir(
        &root,
        "code",
        r#"{"schemaVersion":1,"id":"codemod","version":"1.2.0","depends":{"datamod":"*"},"entrypoints":{"main":["a.B"]},"mixins":["codemod.mixins.json"]}"#,
        &[("codemod.mixins.json", "{}")],
    );
    let out = Command::new(bin())
        .args(["fabric", root.to_str().unwrap(), "--side", "server"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "stdout: {text} stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("discovered 2 mod(s)"), "{text}");
    assert!(text.contains("data-only (native)"), "{text}");
    assert!(text.contains("requires-jvm"), "{text}");
    assert!(
        text.contains("native summary: data-only=1 requires-jvm=1 data-recipes=1"),
        "{text}"
    );
    let first = text.find("1. datamod").unwrap();
    let second = text.find("2. codemod").unwrap();
    assert!(first < second, "{text}");
}

// ---------------------------------------------------------------------------
// Fabric API 虚拟模块 / 静态校验 / 生命周期运行
// ---------------------------------------------------------------------------

#[test]
fn fabric_api_modules_satisfy_module_deps() {
    let root = tmpdir("api-modules");
    let mod_dir = write_mod_dir(
        &root,
        "itemmod",
        r#"{
            "schemaVersion": 1,
            "id": "itemmod",
            "version": "1.0.0",
            "depends": {
                "fabricloader": ">=0.15",
                "minecraft": "~1.21",
                "java": ">=17",
                "fabric-api": "*",
                "fabric-item-api-v1": ">=1.0.0",
                "fabric-lifecycle-events-v1": "*"
            }
        }"#,
        &[],
    );
    let builtins = FabricBuiltins::default();
    assert!(builtins.version_of("fabric-item-api-v1").is_some());
    let env = FabricEnvironment::discover(&mod_dir, &builtins).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    let m = &env.mods[0];
    // 内置消解后不应残留任何 depends
    assert!(m.manifest.depends.is_empty(), "{:?}", m.manifest.depends);
    assert!(env.resolve_for_side(Side::Client).is_ok());

    // 关掉 Fabric API 模块（只保留 fabric-api 本体）→ 模块依赖无法满足
    let mut no_modules = builtins.clone();
    no_modules.fabric_api_modules.clear();
    let env2 = FabricEnvironment::discover(&mod_dir, &no_modules).unwrap();
    assert!(env2.resolve_for_side(Side::Client).is_err());

    // without_fabric_api：fabric-api 与模块都不提供
    let none = builtins.without_fabric_api();
    assert!(none.version_of("fabric-api").is_none());
    assert!(none.version_of("fabric-item-api-v1").is_none());
    let env3 = FabricEnvironment::discover(&mod_dir, &none).unwrap();
    // fabric-api / 模块没提供 → 变成普通外部依赖，依赖解析时报缺失
    assert!(env3.resolve_for_side(Side::Client).is_err());
}

#[test]
fn entrypoint_class_check_warns_when_class_missing() {
    let root = tmpdir("entrypoint-class");
    let jar = build_zip(&[
        (
            "fabric.mod.json",
            br#"{"schemaVersion":1,"id":"noclass","version":"1.0.0","entrypoints":{"main":["com.example.Missing"],"client":[{"adapter":"kotlin","value":"com.example.Kt::init"}]}}"#,
            true,
        ),
    ]);
    let jar_path = root.join("noclass.jar");
    fs::write(&jar_path, jar).unwrap();
    let env = FabricEnvironment::discover(&jar_path, &FabricBuiltins::default()).unwrap();
    assert_eq!(env.mods.len(), 1);
    let m = &env.mods[0];
    // 默认适配器入口点找不到 class → 记入 missing_entrypoints 并给 warning；
    // 非默认适配器（kotlin）不做 class 路径检查
    assert_eq!(m.missing_entrypoints.len(), 1);
    assert!(m.missing_entrypoints[0].contains("com.example.Missing"));
    assert!(env
        .warnings
        .iter()
        .any(|w| w.contains("entrypoint class not found") && w.contains("com.example.Missing")));

    // 把 class 放进 jar 后不再报缺失
    let jar2 = build_zip(&[
        (
            "fabric.mod.json",
            br#"{"schemaVersion":1,"id":"withclass","version":"1.0.0","entrypoints":{"main":["com.example.Present"]}}"#,
            true,
        ),
        ("com/example/Present.class", b"\xCA\xFE\xBA\xBE", false),
    ]);
    let jar2_path = root.join("withclass.jar");
    fs::write(&jar2_path, jar2).unwrap();
    let env2 = FabricEnvironment::discover(&jar2_path, &FabricBuiltins::default()).unwrap();
    assert!(env2.warnings.is_empty(), "{:?}", env2.warnings);
    assert!(env2.mods[0].missing_entrypoints.is_empty());
}

#[test]
fn mixin_configs_and_access_widener_are_parsed() {
    let root = tmpdir("mixin-aw");
    let dir = write_mod_dir(
        &root,
        "mixmod",
        r#"{
            "schemaVersion": 1,
            "id": "mixmod",
            "version": "1.0.0",
            "entrypoints": {"main": ["com.example.MixMod"]},
            "mixins": ["mixmod.mixins.json", "mixmod.broken.mixins.json"],
            "accessWidener": "mixmod.accesswidener"
        }"#,
        &[
            ("com/example/MixMod.class", "CAFEBABE"),
            (
                "mixmod.mixins.json",
                r#"{"required":true,"package":"com.example.mixin","mixins":["A"],"client":["B","C"],"injectors":{"defaultRequire":1}}"#,
            ),
            ("mixmod.broken.mixins.json", "{ not json"),
            (
                "mixmod.accesswidener",
                "classTweaker v2 named\naccessible class a/B\nmutable field a/B f I\ntransitive-inject-interface a/C a/Iface\n",
            ),
        ],
    );
    let env = FabricEnvironment::discover(&dir, &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    let m = &env.mods[0];
    assert_eq!(m.mixin_config_infos.len(), 1);
    assert_eq!(m.mixin_config_infos[0].class_count(), 3);
    assert_eq!(m.mixin_config_infos[0].injectors, 1);
    assert_eq!(
        m.mixin_config_infos[0].full_class_names()[0],
        "com.example.mixin.A".to_string()
    );
    assert!(env
        .warnings
        .iter()
        .any(|w| w.contains("mixmod.broken.mixins.json") && w.contains("invalid mixin config")));
    let aw = m
        .access_widener_info
        .as_ref()
        .expect("accessWidener parsed");
    assert_eq!(
        (
            aw.header.as_str(),
            aw.version.as_str(),
            aw.namespace.as_str()
        ),
        ("classTweaker", "v2", "named")
    );
    assert_eq!((aw.classes, aw.methods, aw.fields), (1, 0, 1));
    assert_eq!(aw.interfaces, 1);
    assert_eq!(aw.transitive, 1);
    assert!(m.missing_entrypoints.is_empty());
}

#[test]
fn run_fabric_initializes_data_mods_and_skips_jvm_mods() {
    use horizon_loader::bridge::RecordingHost;
    use horizon_loader::events::EventBus;
    use horizon_loader::fabric::run_fabric;
    use horizon_loader::loader::{Phase, PhaseEvent};

    let root = tmpdir("run-fabric");
    write_mod_dir(
        &root,
        "base_data",
        r#"{"schemaVersion":1,"id":"base_data","version":"1.0.0","environment":"*"}"#,
        &[("data/base_data/recipe/r1.json", RECIPE_JSON)],
    );
    write_mod_dir(
        &root,
        "child_data",
        r#"{"schemaVersion":1,"id":"child_data","version":"1.0.0","environment":"*","depends":{"base_data":">=1.0.0"}}"#,
        &[("data/child_data/recipe/r2.json", RECIPE_JSON)],
    );
    write_mod_dir(
        &root,
        "code_mod",
        r#"{"schemaVersion":1,"id":"code_mod","version":"1.0.0","environment":"*","entrypoints":{"main":["com.example.CodeMod"]}}"#,
        &[("com/example/CodeMod.class", "CAFEBABE")],
    );
    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);

    let bus = EventBus::new();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    for phase in [Phase::PreInit, Phase::Init, Phase::PostInit] {
        let seen = seen.clone();
        bus.on(phase.event_name(), 0, move |payload| {
            let ev = payload.downcast_ref::<PhaseEvent>().unwrap();
            seen.lock()
                .unwrap()
                .push(format!("{}@{}", ev.mod_id, phase.event_name()));
        });
    }
    let mut host = RecordingHost::default();
    let report = run_fabric(&env, Side::Client, &mut host, &bus).unwrap();

    // 拓扑序：base_data 先于 child_data
    let pos = |id: &str| report.order.iter().position(|x| x == id).unwrap();
    assert!(pos("base_data") < pos("child_data"));
    assert_eq!(
        report.loaded_data_only,
        vec!["base_data".to_string(), "child_data".to_string()]
    );
    assert_eq!(report.skipped_jvm, vec!["code_mod".to_string()]);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.recipes_registered, 2);
    assert_eq!(report.phases_run, 6);
    assert_eq!(report.events_dispatched, 6);
    let events = seen.lock().unwrap().clone();
    assert_eq!(events.len(), 6);
    assert!(events.contains(&"base_data@loader.init".to_string()));
    assert!(events.contains(&"child_data@loader.post_init".to_string()));
    assert!(!events.iter().any(|e| e.starts_with("code_mod@")));
    // 宿主收到 2 条配方，JVM 模组被警告跳过
    assert_eq!(host.recipes.len(), 2);
    assert!(host
        .logs
        .iter()
        .any(|(lvl, msg)| *lvl == horizon_loader::LogLevel::Warn && msg.contains("code_mod")));

    // CLI --run 也能跑通并打印汇总
    let out = Command::new(bin())
        .args(["fabric", root.to_str().unwrap(), "--run"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("fabric runtime:"), "{stdout}");
    assert!(
        stdout.contains("native/data-only initialized: 2"),
        "{stdout}"
    );
    assert!(stdout.contains("skipped (requires JVM): 1"), "{stdout}");
    assert!(stdout.contains("recipes registered: 2"), "{stdout}");
}

#[test]
fn payload_scan_classifies_lang_tags_and_merges_tags_across_mods() {
    use horizon_loader::fabric::TagIndex;

    let root = tmpdir("payload");
    write_mod_dir(
        &root,
        "mod_a",
        r#"{"schemaVersion":1,"id":"mod_a","version":"1.0.0","environment":"*"}"#,
        &[
            (
                "data/minecraft/tags/block/mineable/pickaxe.json",
                r#"{"replace":false,"values":["mod_a:oak"]}"#,
            ),
            (
                "data/minecraft/tags/item/gems.json",
                r#"{"values":["mod_a:ruby",{"id":"mod_a:jade","required":false}]}"#,
            ),
            (
                "data/mod_a/loot_table/chests/a.json",
                r#"{"type":"minecraft:chest"}"#,
            ),
            ("data/mod_a/advancement/start.json", r#"{"display":{}}"#),
            (
                "assets/mod_a/lang/en_us.json",
                r#"{"block.mod_a.oak":"Oak","item.mod_a.ruby":"Ruby"}"#,
            ),
            (
                "assets/mod_a/lang/zh_cn.json",
                r#"{"block.mod_a.oak":"橡木"}"#,
            ),
            (
                "assets/mod_a/models/item/ruby.json",
                r#"{"parent":"minecraft:item/generated"}"#,
            ),
        ],
    );
    write_mod_dir(
        &root,
        "mod_b",
        r#"{"schemaVersion":1,"id":"mod_b","version":"1.0.0","environment":"*","depends":{"mod_a":"*"}}"#,
        &[
            // replace=true 清掉前面模组对该标签的条目
            (
                "data/minecraft/tags/block/mineable/pickaxe.json",
                r#"{"replace":true,"values":["mod_b:stone"]}"#,
            ),
            // 默认追加：合并 mod_a 的 ruby/jade
            (
                "data/minecraft/tags/item/gems.json",
                r#"{"values":["mod_b:diamond"]}"#,
            ),
            // 坏 JSON：记 warning 但不影响发现
            ("data/mod_b/loot_table/chests/broken.json", "{ not json"),
        ],
    );

    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    let a = env.mods.iter().find(|m| m.manifest.id == "mod_a").unwrap();
    let b = env.mods.iter().find(|m| m.manifest.id == "mod_b").unwrap();

    assert_eq!(a.payload.data_categories.get("tags"), Some(&2));
    assert_eq!(a.payload.data_categories.get("loot_table"), Some(&1));
    assert_eq!(a.payload.data_categories.get("advancement"), Some(&1));
    assert_eq!(a.payload.asset_categories.get("lang"), Some(&2));
    assert_eq!(a.payload.asset_categories.get("model"), Some(&1));
    assert_eq!(a.payload.languages.get("en_us"), Some(&2));
    assert_eq!(a.payload.languages.get("zh_cn"), Some(&1));
    assert_eq!(a.payload.tags.len(), 2);

    assert_eq!(b.payload.tags.len(), 2);
    assert_eq!(b.payload.invalid_json.len(), 1);
    assert!(env.warnings.iter().any(|w| w.contains("mod_b")
        && w.contains("loot_table/chests/broken.json")
        && w.contains("invalid JSON")));

    // 标签按加载顺序合并：mod_a 先、mod_b 后
    let idx = TagIndex::merge(&env, Side::Client).unwrap();
    let pick = idx.tags.get("minecraft:mineable/pickaxe").unwrap();
    assert_eq!(pick.entries, vec!["mod_b:stone".to_string()]);
    assert_eq!(pick.replaced_by, vec!["mod_b".to_string()]);
    assert_eq!(
        pick.contributors,
        vec!["mod_a".to_string(), "mod_b".to_string()]
    );
    let gems = idx.tags.get("minecraft:gems").unwrap();
    assert_eq!(
        gems.entries,
        vec![
            "mod_a:ruby".to_string(),
            "mod_a:jade".to_string(),
            "mod_b:diamond".to_string()
        ]
    );
    assert!(gems.replaced_by.is_empty());

    // CLI 输出包含 payload 与标签索引摘要
    let out = Command::new(bin())
        .args(["fabric", root.to_str().unwrap(), "--side", "client"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("payload: data["), "{stdout}");
    assert!(stdout.contains("tags: 2 tag(s)"), "{stdout}");
    assert!(stdout.contains("#minecraft:mineable/pickaxe"), "{stdout}");
}

// ---------------------------------------------------------------------------
// 按 FabricMC 官方文档（fabricmc-docs）对齐的行为
// ---------------------------------------------------------------------------

#[test]
fn mod_json_spec_alignment() {
    use horizon_loader::graph::GraphError;
    use horizon_loader::manifest::Side;

    let root = tmpdir("spec");

    // 1) jars 用规范里的对象写法 [{"file": "..."}]，嵌套 jar 正常加载
    let nested = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"nestedlib","version":"0.3.0","environment":"*"}"#,
        true,
    )]);
    let outer = build_zip(&[
        (
            "fabric.mod.json",
            br#"{
                "schemaVersion": 1,
                "id": "specmod",
                "version": "1.0.0",
                "icon": "assets/specmod/icon.png",
                "contributors": ["Helper", {"name": "Other"}],
                "languageAdapters": {"kotlin": "com.example.KotlinAdapter"},
                "depends": {"nestedlib": ">=0.3.0"},
                "jars": [{"file": "META-INF/jars/nestedlib.jar"}]
            }"#,
            true,
        ),
        ("assets/specmod/icon.png", b"PNG", false),
        ("META-INF/jars/nestedlib.jar", &nested, false),
    ]);
    let jar_path = root.join("specmod.jar");
    fs::write(&jar_path, outer).unwrap();
    let env = FabricEnvironment::discover(&jar_path, &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    assert!(env.warnings.is_empty(), "{:?}", env.warnings);
    assert_eq!(env.mods.len(), 2);
    let spec = env
        .mods
        .iter()
        .find(|m| m.manifest.id == "specmod")
        .unwrap();
    assert_eq!(
        spec.manifest.depends.get("nestedlib").map(String::as_str),
        Some(">=0.3.0")
    );
    let nested = env
        .mods
        .iter()
        .find(|m| m.manifest.id == "nestedlib")
        .expect("nested jar mod loaded");
    assert!(nested.source.describe().contains("nestedlib.jar"));
    assert_eq!(
        spec.metadata.contributor_names(),
        vec!["Helper".to_string(), "Other".to_string()]
    );
    assert_eq!(
        spec.metadata
            .language_adapters()
            .get("kotlin")
            .map(String::as_str),
        Some("com.example.KotlinAdapter")
    );

    // 2) icon 缺失 → warning
    let noicon = root.join("noicon");
    fs::create_dir_all(&noicon).unwrap();
    fs::write(
        noicon.join("fabric.mod.json"),
        r#"{"schemaVersion":1,"id":"noicon","version":"1.0.0","icon":"assets/noicon/icon.png"}"#,
    )
    .unwrap();
    let env_icon = FabricEnvironment::discover(&noicon, &FabricBuiltins::default()).unwrap();
    assert!(
        env_icon
            .warnings
            .iter()
            .any(|w| w.contains("icon file not found")),
        "{:?}",
        env_icon.warnings
    );

    // 3) schemaVersion 不是第一个字段 → warning；值不是 1 → 错误
    let notfirst = root.join("notfirst");
    fs::create_dir_all(&notfirst).unwrap();
    fs::write(
        notfirst.join("fabric.mod.json"),
        r#"{"id":"notfirst","schemaVersion":1,"version":"1.0.0"}"#,
    )
    .unwrap();
    let env_nf = FabricEnvironment::discover(&notfirst, &FabricBuiltins::default()).unwrap();
    assert!(env_nf.mods.len() == 1);
    assert!(
        env_nf
            .warnings
            .iter()
            .any(|w| w.contains("schemaVersion should be the first entry")),
        "{:?}",
        env_nf.warnings
    );

    for (tag, schema) in [("v0", 0), ("v2", 2)] {
        let dir = root.join(tag);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("fabric.mod.json"),
            format!(r#"{{"schemaVersion":{schema},"id":"badschema","version":"1.0.0"}}"#),
        )
        .unwrap();
        let env_bad = FabricEnvironment::discover(&dir, &FabricBuiltins::default()).unwrap();
        assert_eq!(
            env_bad.mods.len(),
            0,
            "schemaVersion {schema} should be rejected"
        );
        assert_eq!(env_bad.errors.len(), 1);
    }

    // 4) id 必须以字母开头
    let badid = root.join("badid");
    fs::create_dir_all(&badid).unwrap();
    fs::write(
        badid.join("fabric.mod.json"),
        r#"{"schemaVersion":1,"id":"1bad","version":"1.0.0"}"#,
    )
    .unwrap();
    let env_badid = FabricEnvironment::discover(&badid, &FabricBuiltins::default()).unwrap();
    assert!(env_badid.mods.is_empty());
    assert!(env_badid.errors.len() == 1);

    // 5) conflicts 只是 warning，breaks 仍然报错
    let croot = tmpdir("conflicts");
    write_mod_dir(
        &croot,
        "moda",
        r#"{"schemaVersion":1,"id":"moda","version":"1.0.0","environment":"*","conflicts":{"modb":"*"}}"#,
        &[],
    );
    write_mod_dir(
        &croot,
        "modb",
        r#"{"schemaVersion":1,"id":"modb","version":"1.0.0","environment":"*"}"#,
        &[],
    );
    let env_c = FabricEnvironment::discover(croot.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env_c.errors.is_empty(), "{:?}", env_c.errors);
    let plan = env_c
        .resolve_for_side(Side::Client)
        .expect("conflicts must not fail resolve");
    let a = env_c.mods.iter().find(|m| m.manifest.id == "moda").unwrap();
    assert!(
        a.manifest.conflicts.contains_key("modb"),
        "conflicts={:?} breaks={:?}",
        a.manifest.conflicts,
        a.manifest.breaks
    );
    assert!(!a.manifest.breaks.contains_key("modb"));
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.contains("conflicts with 'modb'")),
        "warnings={:?}",
        plan.warnings
    );

    let broot = tmpdir("breaks");
    write_mod_dir(
        &broot,
        "moda",
        r#"{"schemaVersion":1,"id":"moda","version":"1.0.0","environment":"*","breaks":{"modb":"*"}}"#,
        &[],
    );
    write_mod_dir(
        &broot,
        "modb",
        r#"{"schemaVersion":1,"id":"modb","version":"1.0.0","environment":"*"}"#,
        &[],
    );
    let env_b = FabricEnvironment::discover(broot.as_path(), &FabricBuiltins::default()).unwrap();
    let errs = env_b.resolve_for_side(Side::Client).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| matches!(e, GraphError::BreakViolation { .. })),
        "{errs:?}"
    );
}

#[test]
fn resource_conditions_filter_recipes() {
    use horizon_loader::bridge::RecordingHost;
    use horizon_loader::events::EventBus;
    use horizon_loader::fabric::{run_fabric, ConditionContext};

    let root = tmpdir("conditions");
    write_mod_dir(
        &root,
        "condmod",
        r#"{"schemaVersion":1,"id":"condmod","version":"1.0.0","environment":"*"}"#,
        &[
            // 无条件 → 加载
            (
                "data/condmod/recipe/plain.json",
                r#"{"type":"minecraft:crafting_shapeless"}"#,
            ),
            // fabric:true → 加载
            (
                "data/condmod/recipe/always.json",
                r#"{"fabric:load_conditions":[{"condition":"fabric:true"}],"type":"minecraft:crafting_shapeless"}"#,
            ),
            // fabric:false → 跳过
            (
                "data/condmod/recipe/never.json",
                r#"{"fabric:load_conditions":[{"condition":"fabric:false"}],"type":"minecraft:crafting_shapeless"}"#,
            ),
            // 需要未安装的模组 → 跳过
            (
                "data/condmod/recipe/missing_mod.json",
                r#"{"fabric:load_conditions":[{"condition":"fabric:all_mods_loaded","values":["condmod","not_installed"]}],"type":"minecraft:crafting_shapeless"}"#,
            ),
            // 依赖标签 populated（标签由本模组提供且非空）→ 加载
            (
                "data/condmod/recipe/tag_ok.json",
                r#"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"minecraft:item","values":["condmod:gems"]}],"type":"minecraft:crafting_shapeless"}"#,
            ),
            // 未知自定义条件 → 跳过（并 warning）
            (
                "data/condmod/recipe/custom.json",
                r#"{"fabric:load_conditions":[{"condition":"condmod:april_fools"}],"type":"minecraft:crafting_shapeless"}"#,
            ),
        ],
    );
    write_mod_dir(
        &root,
        "tagmod",
        r#"{"schemaVersion":1,"id":"tagmod","version":"1.0.0","environment":"*"}"#,
        &[(
            "data/condmod/tags/item/gems.json",
            r#"{"values":["minecraft:diamond"]}"#,
        )],
    );

    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);

    // 1) register_data_only：默认上下文（tags 已合并、loaded_mods 含本侧所有模组 + 内置）
    let mut plan = RegistryPlan::new();
    let report = env.register_data_only(Side::Client, &mut plan).unwrap();
    assert_eq!(
        report.recipes, 3,
        "plain + always + tag_ok; skipped={:?}",
        report.skipped_conditions
    );
    assert_eq!(
        report.skipped_conditions.len(),
        3,
        "{:?}",
        report.skipped_conditions
    );
    let skipped_paths: Vec<&str> = report
        .skipped_conditions
        .iter()
        .map(|(p, _)| p.as_str())
        .collect();
    assert!(skipped_paths.contains(&"condmod:recipe/never.json"));
    assert!(skipped_paths.contains(&"condmod:recipe/missing_mod.json"));
    assert!(skipped_paths.contains(&"condmod:recipe/custom.json"));
    assert_eq!(plan.recipes().len(), 3);

    // 2) 自定义上下文：额外打开 feature / 添加注册表 id 后条件可以通过
    let mut ctx = ConditionContext::for_env(&env, Side::Client);
    ctx.add_feature("minecraft:bundles")
        .add_registry_ids(["minecraft:bedrock"]);
    assert!(ctx.features.contains("minecraft:bundles"));
    let mut plan2 = RegistryPlan::new();
    let report2 = env
        .register_data_only_with_context(Side::Client, &mut plan2, &ctx)
        .unwrap();
    assert_eq!(report2.recipes, 3);

    // 3) run_fabric 也会按条件跳过，并在报告里体现
    let mut host = RecordingHost::default();
    let bus = EventBus::new();
    let run = run_fabric(&env, Side::Client, &mut host, &bus).unwrap();
    assert_eq!(run.recipes_registered, 3, "{:?}", run.skipped_conditions);
    assert_eq!(run.skipped_conditions.len(), 3);
    assert!(run
        .skipped_conditions
        .iter()
        .any(|l| l.contains("never.json")));
    // custom 条件的 warning 进报告
    assert!(
        run.warnings
            .iter()
            .any(|w| w.contains("unknown resource condition")),
        "{:?}",
        run.warnings
    );
    assert!(run
        .summary_lines()
        .iter()
        .any(|l| l.starts_with("skipped by resource conditions: 3")));

    // 4) CLI --run 输出里也能看到
    let out = Command::new(bin())
        .args(["fabric", root.to_str().unwrap(), "--run"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("recipes registered: 3"), "{stdout}");
    assert!(
        stdout.contains("skipped by resource conditions: 3"),
        "{stdout}"
    );
}

#[test]
fn duplicate_versions_select_best_and_plain_strings_sort_lexicographically() {
    let root = tmpdir("dedupe");
    let j1 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"1.2.0","environment":"*"}"#,
        true,
    )]);
    let j2 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"2.0.0","environment":"*"}"#,
        true,
    )]);
    fs::write(root.join("libmod-1.2.0.jar"), j1).unwrap();
    fs::write(root.join("libmod-2.0.0.jar"), j2).unwrap();

    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    assert_eq!(env.mods.len(), 1, "only one version of a mod may be loaded");
    assert_eq!(env.mods[0].metadata.version, "2.0.0");
    assert!(env
        .warnings
        .iter()
        .any(|w| w.contains("multiple versions found") && w.contains("selected 2.0.0")));
    // 去重后依赖解析不再报 DuplicateModId
    assert!(env.resolve_for_side(Side::Client).is_ok());

    // 非 SemVer（纯字符串）版本：按官方文档字符串字典序，选 beta 而不是 alpha
    let root2 = tmpdir("dedupe-plain");
    let p1 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"plainmod","version":"alpha","environment":"*"}"#,
        true,
    )]);
    let p2 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"plainmod","version":"beta","environment":"*"}"#,
        true,
    )]);
    fs::write(root2.join("plain-a.jar"), p1).unwrap();
    fs::write(root2.join("plain-b.jar"), p2).unwrap();
    let env2 = FabricEnvironment::discover(root2.as_path(), &FabricBuiltins::default()).unwrap();
    assert_eq!(env2.mods.len(), 1);
    assert_eq!(env2.mods[0].metadata.version, "beta");
}

#[test]
fn version_predicate_prerelease_trailing_dash_follows_docs() {
    use horizon_loader::fabric::VersionPredicate;
    use horizon_loader::Version;

    // docs 示例：>26.2- <26.2 匹配 26.2 的所有预发布，不匹配 26.2 正式版
    let pred = VersionPredicate::parse(">26.2- <26.2").unwrap();
    assert!(pred.matches(&Version::parse("26.2-rc.1").unwrap()));
    assert!(pred.matches(&Version::parse("26.2-pre-1").unwrap()));
    assert!(!pred.matches(&Version::parse("26.2").unwrap()));
    assert!(!pred.matches(&Version::parse("26.1").unwrap()));

    // ~26.1-rc.2 = >=26.1-rc.2 <26.2-
    let tilde = VersionPredicate::parse("~26.1-rc.2").unwrap();
    assert!(tilde.matches(&Version::parse("26.1-rc.2").unwrap()));
    assert!(tilde.matches(&Version::parse("26.1.2").unwrap()));
    assert!(
        tilde.matches(&Version::parse("26.1-snapshot-5").unwrap())
            || tilde.matches(&Version::parse("26.1-beta.1").unwrap())
    );
    assert!(!tilde.matches(&Version::parse("26.1-rc.1").unwrap()));
    assert!(!tilde.matches(&Version::parse("26.2").unwrap()));

    // ^26.2 = >=26.2 <27-
    let caret = VersionPredicate::parse("^26.2").unwrap();
    assert!(caret.matches(&Version::parse("26.2").unwrap()));
    assert!(caret.matches(&Version::parse("26.9.1").unwrap()));
    assert!(!caret.matches(&Version::parse("26.1").unwrap()));
    assert!(!caret.matches(&Version::parse("27.0.0").unwrap()));
}

#[test]
fn extended_and_plain_versions_resolve_in_dependency_graph() {
    use horizon_loader::graph::GraphError;

    // 四段版本：1.2.3.4 ~ 1.2.3.10 正常满足；版本号不被截断成 1.2.3+...
    let root = tmpdir("versions-ext");
    write_mod_dir(
        &root,
        "fourlib",
        r#"{"schemaVersion":1,"id":"fourlib","version":"1.2.3.10","environment":"*"}"#,
        &[],
    );
    write_mod_dir(
        &root,
        "fouruser",
        r#"{"schemaVersion":1,"id":"fouruser","version":"1.0.0","environment":"*","depends":{"fourlib":">=1.2.3.4 <1.2.3.11"}}"#,
        &[],
    );
    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    let lib = env
        .mods
        .iter()
        .find(|m| m.manifest.id == "fourlib")
        .unwrap();
    assert_eq!(lib.manifest.version, "1.2.3.10");
    let plan = env
        .resolve_for_side(Side::Client)
        .expect("4-component range should match");
    let pos = |id: &str| plan.order.iter().position(|x| x == id).unwrap();
    assert!(pos("fourlib") < pos("fouruser"));

    // 不满足：要求 >=1.2.3.11
    let root_bad = tmpdir("versions-ext-bad");
    write_mod_dir(
        &root_bad,
        "fourlib",
        r#"{"schemaVersion":1,"id":"fourlib","version":"1.2.3.10","environment":"*"}"#,
        &[],
    );
    write_mod_dir(
        &root_bad,
        "fouruser",
        r#"{"schemaVersion":1,"id":"fouruser","version":"1.0.0","environment":"*","depends":{"fourlib":">=1.2.3.11"}}"#,
        &[],
    );
    let env_bad =
        FabricEnvironment::discover(root_bad.as_path(), &FabricBuiltins::default()).unwrap();
    let errs = env_bad.resolve_for_side(Side::Client).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| matches!(e, GraphError::VersionMismatch { .. })),
        "{errs:?}"
    );

    // 纯字符串版本：`~alpha` 等价 `=alpha`，原样保留版本号；beta 不满足
    let root_plain = tmpdir("versions-plain");
    write_mod_dir(
        &root_plain,
        "plainlib",
        r#"{"schemaVersion":1,"id":"plainlib","version":"alpha","environment":"*"}"#,
        &[],
    );
    write_mod_dir(
        &root_plain,
        "plainuser",
        r#"{"schemaVersion":1,"id":"plainuser","version":"1.0.0","environment":"*","depends":{"plainlib":"~alpha"}}"#,
        &[],
    );
    let env_plain =
        FabricEnvironment::discover(root_plain.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env_plain.errors.is_empty(), "{:?}", env_plain.errors);
    let plainlib = env_plain
        .mods
        .iter()
        .find(|m| m.manifest.id == "plainlib")
        .unwrap();
    assert_eq!(plainlib.manifest.version, "alpha");
    assert!(plainlib.manifest.semver().is_plain());
    assert!(env_plain.resolve_for_side(Side::Client).is_ok());

    let root_plain_bad = tmpdir("versions-plain-bad");
    write_mod_dir(
        &root_plain_bad,
        "plainlib",
        r#"{"schemaVersion":1,"id":"plainlib","version":"beta","environment":"*"}"#,
        &[],
    );
    write_mod_dir(
        &root_plain_bad,
        "plainuser",
        r#"{"schemaVersion":1,"id":"plainuser","version":"1.0.0","environment":"*","depends":{"plainlib":"~alpha"}}"#,
        &[],
    );
    let env_pb =
        FabricEnvironment::discover(root_plain_bad.as_path(), &FabricBuiltins::default()).unwrap();
    let errs_pb = env_pb.resolve_for_side(Side::Client).unwrap_err();
    assert!(
        errs_pb
            .iter()
            .any(|e| matches!(e, GraphError::VersionMismatch { .. })),
        "{errs_pb:?}"
    );
}

#[test]
fn duplicate_version_selection_respects_dependency_constraints() {
    use horizon_loader::graph::GraphError;

    // 有 1.0.0 和 2.0.0 两个版本；依赖方要求 <2.0.0 → 选 1.0.0
    let root = tmpdir("dedupe-constraint");
    let j1 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"1.0.0","environment":"*"}"#,
        true,
    )]);
    let j2 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"2.0.0","environment":"*"}"#,
        true,
    )]);
    fs::write(root.join("libmod-1.0.0.jar"), j1).unwrap();
    fs::write(root.join("libmod-2.0.0.jar"), j2).unwrap();
    write_mod_dir(
        &root,
        "user",
        r#"{"schemaVersion":1,"id":"user","version":"1.0.0","environment":"*","depends":{"libmod":"<2.0.0"}}"#,
        &[],
    );
    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    assert_eq!(env.mods.len(), 2);
    let lib = env.mods.iter().find(|m| m.manifest.id == "libmod").unwrap();
    assert_eq!(
        lib.manifest.version, "1.0.0",
        "constraint <2.0.0 must pick 1.0.0"
    );
    assert!(env
        .warnings
        .iter()
        .any(|w| w.contains("multiple versions found") && w.contains("selected 1.0.0")));
    assert!(env.resolve_for_side(Side::Client).is_ok());

    // breaks 约束：依赖方 breaks libmod >=2.0.0 → 选 1.0.0
    let root_break = tmpdir("dedupe-breaks");
    let j1 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"1.0.0","environment":"*"}"#,
        true,
    )]);
    let j2 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"2.0.0","environment":"*"}"#,
        true,
    )]);
    fs::write(root_break.join("libmod-1.0.0.jar"), j1).unwrap();
    fs::write(root_break.join("libmod-2.0.0.jar"), j2).unwrap();
    write_mod_dir(
        &root_break,
        "user",
        r#"{"schemaVersion":1,"id":"user","version":"1.0.0","environment":"*","breaks":{"libmod":">=2.0.0"}}"#,
        &[],
    );
    let env_b =
        FabricEnvironment::discover(root_break.as_path(), &FabricBuiltins::default()).unwrap();
    let lib_b = env_b
        .mods
        .iter()
        .find(|m| m.manifest.id == "libmod")
        .unwrap();
    assert_eq!(lib_b.manifest.version, "1.0.0");
    assert!(env_b.resolve_for_side(Side::Client).is_ok());

    // 通过 provides 别名约束：libmod provides "libalias"，依赖方要求 libalias =1.0.0 → 选 1.0.0
    let root_alias = tmpdir("dedupe-alias");
    let j1 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"1.0.0","environment":"*","provides":["libalias"]}"#,
        true,
    )]);
    let j2 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"2.0.0","environment":"*","provides":["libalias"]}"#,
        true,
    )]);
    fs::write(root_alias.join("libmod-1.0.0.jar"), j1).unwrap();
    fs::write(root_alias.join("libmod-2.0.0.jar"), j2).unwrap();
    write_mod_dir(
        &root_alias,
        "user",
        r#"{"schemaVersion":1,"id":"user","version":"1.0.0","environment":"*","depends":{"libalias":"=1.0.0"}}"#,
        &[],
    );
    let env_a =
        FabricEnvironment::discover(root_alias.as_path(), &FabricBuiltins::default()).unwrap();
    let lib_a = env_a
        .mods
        .iter()
        .find(|m| m.manifest.id == "libmod")
        .unwrap();
    assert_eq!(lib_a.manifest.version, "1.0.0");
    assert!(env_a.resolve_for_side(Side::Client).is_ok());

    // 没有任何版本满足约束：仍选最高的 2.0.0，给 warning，依赖解析如实报 VersionMismatch
    let root_none = tmpdir("dedupe-none");
    let j1 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"1.0.0","environment":"*"}"#,
        true,
    )]);
    let j2 = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"libmod","version":"2.0.0","environment":"*"}"#,
        true,
    )]);
    fs::write(root_none.join("libmod-1.0.0.jar"), j1).unwrap();
    fs::write(root_none.join("libmod-2.0.0.jar"), j2).unwrap();
    write_mod_dir(
        &root_none,
        "user",
        r#"{"schemaVersion":1,"id":"user","version":"1.0.0","environment":"*","depends":{"libmod":">=3.0.0"}}"#,
        &[],
    );
    let env_n =
        FabricEnvironment::discover(root_none.as_path(), &FabricBuiltins::default()).unwrap();
    let lib_n = env_n
        .mods
        .iter()
        .find(|m| m.manifest.id == "libmod")
        .unwrap();
    assert_eq!(lib_n.manifest.version, "2.0.0");
    assert!(
        env_n
            .warnings
            .iter()
            .any(|w| w.contains("no candidate version satisfies all dependency constraints")),
        "{:?}",
        env_n.warnings
    );
    let errs = env_n.resolve_for_side(Side::Client).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| matches!(e, GraphError::VersionMismatch { .. })),
        "{errs:?}"
    );
}

#[test]
fn mixin_class_existence_is_checked() {
    let root = tmpdir("mixin-classes");
    write_mod_dir(
        &root,
        "mixcheck",
        r#"{"schemaVersion":1,"id":"mixcheck","version":"1.0.0","environment":"*","mixins":["mixcheck.mixins.json"]}"#,
        &[
            (
                "mixcheck.mixins.json",
                r#"{"required":true,"package":"com.example.mixin","mixins":["PresentMixin","MissingMixin"],"client":["ClientMissing"]}"#,
            ),
            ("com/example/mixin/PresentMixin.class", "cafebabe"),
        ],
    );
    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    assert!(
        env.warnings
            .iter()
            .any(|w| w.contains("mixin class not found in mod: com.example.mixin.MissingMixin")),
        "{:?}",
        env.warnings
    );
    assert!(
        env.warnings
            .iter()
            .any(|w| w.contains("mixin class not found in mod: com.example.mixin.ClientMissing")),
        "{:?}",
        env.warnings
    );
    assert!(
        !env.warnings
            .iter()
            .any(|w| w.contains("com.example.mixin.PresentMixin")),
        "existing mixin class should not warn: {:?}",
        env.warnings
    );
}

#[test]
fn conditional_resources_are_tracked_only_for_supported_data_types() {
    let cond = r#"{"fabric:load_conditions":[{"condition":"fabric:true"}]}"#;
    let root = tmpdir("cond-types");
    write_mod_dir(
        &root,
        "condmod",
        r#"{"schemaVersion":1,"id":"condmod","version":"1.0.0","environment":"*"}"#,
        &[
            (
                "data/condmod/recipe/r.json",
                r#"{"fabric:load_conditions":[{"condition":"fabric:true"}],"type":"minecraft:crafting_shapeless"}"#,
            ),
            ("data/condmod/advancement/start.json", cond),
            ("data/condmod/loot_table/chest.json", cond),
            ("data/condmod/predicate/p.json", cond),
            ("data/condmod/item_modifier/m.json", cond),
            // 不支持的分类：Fabric API 默认只对 5 类资源生效，这里给 warning
            ("data/condmod/structure/s.json", cond),
        ],
    );
    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    assert!(env.errors.is_empty(), "{:?}", env.errors);
    let m = env
        .mods
        .iter()
        .find(|m| m.manifest.id == "condmod")
        .unwrap();
    assert_eq!(
        m.payload.conditional_resources.len(),
        5,
        "{:?}",
        m.payload.conditional_resources
    );
    let cats: Vec<&str> = m
        .payload
        .conditional_resources
        .iter()
        .map(|(c, _)| c.as_str())
        .collect();
    for expected in [
        "recipe",
        "advancement",
        "loot_table",
        "predicate",
        "item_modifier",
    ] {
        assert!(cats.contains(&expected), "missing {expected}: {cats:?}");
    }
    assert!(
        m.payload
            .conditional_resources
            .iter()
            .any(|(_, p)| p == "condmod:advancement/start.json"),
        "{:?}",
        m.payload.conditional_resources
    );
    assert_eq!(
        m.payload.unsupported_conditions.len(),
        1,
        "{:?}",
        m.payload.unsupported_conditions
    );
    assert!(
        env.warnings
            .iter()
            .any(|w| w.contains("fabric:load_conditions is not supported in 'structure'")),
        "{:?}",
        env.warnings
    );

    // CLI 输出里能看 conditionalResources 计数
    let out = Command::new(bin())
        .args(["fabric", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("conditionalResources=5"), "{stdout}");
}

#[test]
fn nested_jar_paths_must_be_relative_to_jar_root() {
    let root = tmpdir("nested-evil");
    write_mod_dir(
        &root,
        "evilmod",
        r#"{"schemaVersion":1,"id":"evilmod","version":"1.0.0","environment":"*","jars":["../outside.jar","/abs/x.jar","C:/x.jar","nested/ok.jar"]}"#,
        &[("nested/ok.jar", "not a zip")],
    );
    let env = FabricEnvironment::discover(root.as_path(), &FabricBuiltins::default()).unwrap();
    // 模组本身仍加载，但三个非法嵌套路径各报一条错误；合法的 nested/ok.jar 走正常加载流程
    assert!(env.mods.iter().any(|m| m.manifest.id == "evilmod"));
    let invalid: Vec<&str> = env
        .errors
        .iter()
        .filter(|e| {
            e.to_string()
                .contains("nested jar path must be relative to the jar root")
        })
        .map(|e| Box::leak(e.to_string().into_boxed_str()) as &str)
        .collect();
    assert_eq!(invalid.len(), 3, "{:?}", invalid);
    assert!(
        invalid.iter().any(|m| m.contains("../outside.jar")),
        "{invalid:?}"
    );
    assert!(
        invalid.iter().any(|m| m.contains("/abs/x.jar")),
        "{invalid:?}"
    );
    assert!(
        invalid.iter().any(|m| m.contains("C:/x.jar")),
        "{invalid:?}"
    );
    let m = env
        .mods
        .iter()
        .find(|m| m.manifest.id == "evilmod")
        .unwrap();
    assert_eq!(m.nested_jars, vec!["nested/ok.jar".to_string()]);
}
