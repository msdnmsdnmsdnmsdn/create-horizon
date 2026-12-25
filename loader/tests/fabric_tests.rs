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
        ">=0.2.0, <0.3.0"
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
