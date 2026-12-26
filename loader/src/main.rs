//! CLI：
//! - `horizon-loader check <mods-dir> [--engine <version>]`：打印发现的模组、依赖解析结果与加载顺序
//!   （不执行入口代码）；目录里有 `mods.list.json` 时被禁用的模组不参与解析。
//! - `horizon-loader modlist <mods-dir> list`：列出模组与启用/禁用状态。
//! - `horizon-loader modlist <mods-dir> enable <id>` / `disable <id>`：改写 `mods.list.json`。

use horizon_loader::bridge::RecordingHost;
use horizon_loader::config::set_path;
use horizon_loader::events::EventBus;
use horizon_loader::fabric::{run_fabric, FabricBuiltins, FabricEnvironment, NativeSupport};
use horizon_loader::install::{self, InstallRequest, VersionSummary};
use horizon_loader::window;
use horizon_loader::{discover, resolve, ConfigStore, ModList, Side, Version};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!("usage: horizon-loader check <mods-dir> [--engine <version>] [--side client|server]");
    eprintln!("       horizon-loader modlist <mods-dir> list");
    eprintln!("       horizon-loader modlist <mods-dir> enable|disable <id>");
    eprintln!("       horizon-loader config <mods-dir> list");
    eprintln!("       horizon-loader config <mods-dir> show <id>");
    eprintln!("       horizon-loader config <mods-dir> set <id> <key[.subkey]> <json-value>");
    eprintln!(
        "       horizon-loader fabric <dir-or-jar> [--minecraft <ver>] [--fabric-loader <ver>] [--java <ver>] [--fabric-api <ver|none>] [--fabric-api-modules none|all] [--fabric-api-module-version <ver>] [--side client|server] [--run]"
    );
    eprintln!("       horizon-loader versions <version-dir|versions-dir|minecraft-dir>");
    eprintln!(
        "       horizon-loader install <version-dir|versions-dir|minecraft-dir> [--version <id>] [--name <new-id>] [--loader-version <ver>] [--loader-jar <path>] [--no-profile] [--force] [--dry-run]"
    );
    eprintln!("       horizon-loader gui [<path>]");
    ExitCode::from(2)
}

fn cmd_check(args: &[String]) -> ExitCode {
    let Some(dir) = args.get(1) else {
        return usage();
    };
    let dir = PathBuf::from(dir);
    let engine = args
        .iter()
        .position(|a| a == "--engine")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| Version::parse(s).ok());

    let mods = match discover(&dir) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("discover error: {e}");
            return ExitCode::from(1);
        }
    };
    let list = match ModList::load(&dir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("modlist error: {e}");
            return ExitCode::from(1);
        }
    };
    println!("discovered {} mod(s) in {}", mods.len(), dir.display());
    for m in &mods {
        let state = if list.is_enabled(&m.manifest.id) {
            ""
        } else {
            " [disabled]"
        };
        println!(
            "  - {} {} ({}){state}",
            m.manifest.id,
            m.manifest.version,
            m.manifest_path.display()
        );
    }
    let side = args
        .iter()
        .position(|a| a == "--side")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str);
    let side = match side {
        None => None,
        Some(text) => match Side::parse(text) {
            Some(s) => Some(s),
            None => {
                eprintln!("unknown side: {text} (expected client or server)");
                return ExitCode::from(2);
            }
        },
    };
    let mods: Vec<_> = mods
        .into_iter()
        .filter(|m| list.is_enabled(&m.manifest.id))
        .filter(|m| side.map_or(true, |s| m.manifest.supports_side(s)))
        .collect();
    let sources: BTreeMap<String, String> = mods
        .iter()
        .map(|m| (m.manifest.id.clone(), m.manifest_path.display().to_string()))
        .collect();
    let manifests: Vec<_> = mods.iter().map(|m| m.manifest.clone()).collect();
    match resolve(&manifests, engine.as_ref(), &sources) {
        Ok(plan) => {
            for w in &plan.warnings {
                println!("warning: {w}");
            }
            println!("load order:");
            for (i, id) in plan.order.iter().enumerate() {
                println!("  {}. {id}", i + 1);
            }
            ExitCode::SUCCESS
        }
        Err(errors) => {
            for e in &errors {
                println!("error: {e}");
            }
            ExitCode::from(1)
        }
    }
}

fn cmd_modlist(args: &[String]) -> ExitCode {
    let Some(dir) = args.get(1) else {
        return usage();
    };
    let dir = Path::new(dir);
    let mut list = match ModList::load(dir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("modlist error: {e}");
            return ExitCode::from(1);
        }
    };
    match args.get(2).map(String::as_str) {
        Some("list") | None => {
            let mods = match discover(dir) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("discover error: {e}");
                    return ExitCode::from(1);
                }
            };
            for m in &mods {
                let state = if list.is_enabled(&m.manifest.id) {
                    "enabled"
                } else {
                    "disabled"
                };
                println!("{} {} {state}", m.manifest.id, m.manifest.version);
            }
            // 清单里提到但目录里没有的 id 也列出来，方便发现拼写错误
            for id in list.enabled.iter().chain(list.disabled.iter()) {
                if !mods.iter().any(|m| &m.manifest.id == id) {
                    println!("{id} ? missing");
                }
            }
            ExitCode::SUCCESS
        }
        Some(op @ ("enable" | "disable")) => {
            let Some(id) = args.get(3) else {
                return usage();
            };
            let mods = match discover(dir) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("discover error: {e}");
                    return ExitCode::from(1);
                }
            };
            if !mods.iter().any(|m| &m.manifest.id == id) {
                eprintln!("no such mod in {}: {id}", dir.display());
                return ExitCode::from(1);
            }
            list.set_enabled(id, op == "enable");
            if let Err(e) = list.save(dir) {
                eprintln!("save error: {e}");
                return ExitCode::from(1);
            }
            println!(
                "{id} {}",
                if op == "enable" {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown modlist command: {other}");
            usage()
        }
    }
}

fn cmd_config(args: &[String]) -> ExitCode {
    let Some(dir) = args.get(1) else {
        return usage();
    };
    let dir = Path::new(dir);
    let mut store = ConfigStore::new(dir);
    match args.get(2).map(String::as_str) {
        Some("list") | None => {
            let config_dir = store.dir().to_path_buf();
            let mut names: Vec<String> = Vec::new();
            if let Ok(entries) = std::fs::read_dir(&config_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|e| e == "json") {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            names.push(stem.to_string());
                        }
                    }
                }
            }
            names.sort();
            for name in names {
                println!("{name}");
            }
            ExitCode::SUCCESS
        }
        Some("show") => {
            let Some(id) = args.get(3) else {
                return usage();
            };
            match store.load(id) {
                Ok(Some(value)) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(value).unwrap_or_default()
                    );
                    ExitCode::SUCCESS
                }
                Ok(None) => {
                    eprintln!(
                        "no config for {id} ({} not found)",
                        store.path_for(id).display()
                    );
                    ExitCode::from(1)
                }
                Err(e) => {
                    eprintln!("config error: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Some("set") => {
            let (Some(id), Some(key), Some(raw)) = (args.get(3), args.get(4), args.get(5)) else {
                return usage();
            };
            let mods = match discover(dir) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("discover error: {e}");
                    return ExitCode::from(1);
                }
            };
            if !mods.iter().any(|m| &m.manifest.id == id) {
                eprintln!("no such mod in {}: {id}", dir.display());
                return ExitCode::from(1);
            }
            let value: serde_json::Value = match serde_json::from_str(raw) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("value is not valid JSON: {e}");
                    return ExitCode::from(1);
                }
            };
            let mut current = match store.load(id) {
                Ok(Some(v)) => v.clone(),
                Ok(None) => serde_json::Value::Object(serde_json::Map::new()),
                Err(e) => {
                    eprintln!("config error: {e}");
                    return ExitCode::from(1);
                }
            };
            if let Err(e) = set_path(&mut current, key, value) {
                eprintln!("set error: {e}");
                return ExitCode::from(1);
            }
            if let Err(e) = store.set(id, current) {
                eprintln!("save error: {e}");
                return ExitCode::from(1);
            }
            println!("{id}: {key} updated");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown config command: {other}");
            usage()
        }
    }
}

/// `fabric`：按 Fabric 规则扫描模组（`fabric.mod.json` / `.jar` / 嵌套 jar），打印每个模组是否可原生运行、
/// 依赖解析加载顺序与错误/警告。
fn cmd_fabric(args: &[String]) -> ExitCode {
    let Some(root) = args.get(1) else {
        return usage();
    };
    let flag = |name: &str| -> Option<String> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let mut builtins = FabricBuiltins::default();
    if let Some(v) = flag("--minecraft") {
        builtins.minecraft = v;
    }
    if let Some(v) = flag("--fabric-loader") {
        builtins.fabricloader = v;
    }
    if let Some(v) = flag("--java") {
        builtins.java = v;
    }
    if let Some(v) = flag("--fabric-api") {
        builtins.fabric_api = if v == "none" { None } else { Some(v) };
    }
    if flag("--fabric-api-modules").as_deref() == Some("none") {
        builtins.fabric_api_modules.clear();
    }
    if let Some(v) = flag("--fabric-api-module-version") {
        builtins.fabric_api_module_version = v;
    }
    let side = match flag("--side").as_deref() {
        None => Side::Client,
        Some(text) => match Side::parse(text) {
            Some(s) => s,
            None => {
                eprintln!("unknown side: {text} (expected client or server)");
                return ExitCode::from(2);
            }
        },
    };

    let root_path = Path::new(root);
    let env = match FabricEnvironment::discover(root_path, &builtins) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("fabric discover error: {e}");
            return ExitCode::from(1);
        }
    };
    println!("fabric environment: {}", root_path.display());
    println!(
        "builtins: minecraft={} fabricloader={} java={} fabric-api={} (modules={}, module-version={})",
        builtins.minecraft,
        builtins.fabricloader,
        builtins.java,
        builtins.fabric_api.as_deref().unwrap_or("<not provided>"),
        builtins.fabric_api_modules.len(),
        builtins.fabric_api_module_version
    );
    println!(
        "discovered {} mod(s) for side {}",
        env.mods.len(),
        if side == Side::Client {
            "client"
        } else {
            "server"
        }
    );
    let mut data_only = 0usize;
    let mut jvm_only = 0usize;
    let mut total_recipes = 0usize;
    for m in &env.mods {
        let support = m.native_support();
        match support {
            NativeSupport::DataOnly => data_only += 1,
            NativeSupport::RequiresJvm => jvm_only += 1,
        }
        let tag = match support {
            NativeSupport::DataOnly => "data-only (native)",
            NativeSupport::RequiresJvm => "requires-jvm",
        };
        let side_tag = if m.manifest.supports_side(side) {
            ""
        } else {
            " [other side]"
        };
        println!(
            "  - {} {} [{tag}]{side_tag} source: {}",
            m.manifest.id,
            m.metadata.version,
            m.source.describe()
        );
        println!(
            "      entrypoints: main={} client={} server={}  mixins={}  recipes={}  assets={}  data={}  nestedJars={}",
            m.entrypoints("main").len(),
            m.entrypoints("client").len(),
            m.entrypoints("server").len(),
            m.mixin_configs.len(),
            m.recipes.len(),
            m.asset_files.len(),
            m.data_files.len(),
            m.nested_jars.len()
        );
        if let Some(aw) = &m.access_widener {
            match &m.access_widener_info {
                Some(info) => println!(
                    "      accessWidener: {aw} ({2} {0} {1}, entries: class={3} method={4} field={5} interface={6} enum={7} transitive={8})",
                    info.version,
                    info.namespace,
                    info.header,
                    info.classes,
                    info.methods,
                    info.fields,
                    info.interfaces,
                    info.enum_constants,
                    info.transitive
                ),
                None => println!("      accessWidener: {aw} (unparsed / missing)"),
            }
        }
        if m.payload.total_data() + m.payload.total_assets() > 0 {
            let cats = |map: &std::collections::BTreeMap<String, usize>| {
                map.iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            println!(
                "      payload: data[{}] assets[{}] jsonChecked={} languages={:?} tags={} conditionalResources={}",
                cats(&m.payload.data_categories),
                cats(&m.payload.asset_categories),
                m.payload.json_checked,
                m.payload.languages,
                m.payload.tags.len(),
                m.payload.conditional_resources.len()
            );
        }
        for mc in &m.mixin_config_infos {
            println!(
                "      mixin config {}: {} mixin class(es) (common={} client={} server={}), injectors={}{}",
                mc.config,
                mc.class_count(),
                mc.mixins.len(),
                mc.client.len(),
                mc.server.len(),
                mc.injectors,
                if mc.required { ", required" } else { "" }
            );
        }
        if !m.missing_entrypoints.is_empty() {
            println!(
                "      missing entrypoint classes: {}",
                m.missing_entrypoints.join("; ")
            );
        }
        total_recipes += m.recipes.len();
    }
    for w in &env.warnings {
        println!("warning: {w}");
    }
    for e in &env.errors {
        println!("error: {e}");
    }
    println!("native summary: data-only={data_only} requires-jvm={jvm_only} data-recipes={total_recipes}");
    match env.resolve_for_side(side) {
        Ok(plan) => {
            for w in &plan.warnings {
                println!("warning: {w}");
            }
            println!("load order ({} mod(s)):", plan.order.len());
            for (i, id) in plan.order.iter().enumerate() {
                println!("  {}. {id}", i + 1);
            }
            match horizon_loader::fabric::TagIndex::merge(&env, side) {
                Ok(index) => {
                    for line in index.summary_lines() {
                        println!("{line}");
                    }
                }
                Err(_) => {}
            }
            if args.iter().any(|a| a == "--run") {
                // --run：用内存宿主 RecordingHost 跑一遍加载器生命周期（事件总线 + 注册计划）
                let mut host = RecordingHost::default();
                let bus = EventBus::new();
                match run_fabric(&env, side, &mut host, &bus) {
                    Ok(report) => {
                        println!("fabric runtime:");
                        for line in report.summary_lines() {
                            println!("  {line}");
                        }
                        println!(
                            "host registry: blocks={} items={} recipes={}",
                            host.blocks.len(),
                            host.items.len(),
                            host.recipes.len()
                        );
                        if !report.failed.is_empty() {
                            return ExitCode::from(1);
                        }
                    }
                    Err(errors) => {
                        for e in &errors {
                            println!("error: {e}");
                        }
                        return ExitCode::from(1);
                    }
                }
            }
        }
        Err(errors) => {
            for e in &errors {
                println!("error: {e}");
            }
            return ExitCode::from(1);
        }
    }
    if !env.errors.is_empty() {
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn print_version_summary(v: &VersionSummary) {
    let tags: Vec<String> = [
        v.has_jar.then(|| "jar".to_string()),
        v.inherits_from
            .as_ref()
            .map(|p| format!("inheritsFrom={p}")),
        v.main_class.as_ref().map(|m| format!("mainClass={m}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    println!("{}  ({})  {}", v.id, v.dir.display(), tags.join(" "));
}

/// `versions`：列出一个目录里可选的游戏版本（版本文件夹 / `versions/` / Minecraft 根目录都可以）。
fn cmd_versions(args: &[String]) -> ExitCode {
    let Some(path) = args.get(1) else {
        return usage();
    };
    let path = Path::new(path);
    if !path.exists() {
        eprintln!("path not found: {}", path.display());
        return ExitCode::from(1);
    }
    let versions_dir = if path.join("versions").is_dir() {
        path.join("versions")
    } else if install::version_json_in_dir(path).is_some() {
        // 直接选了一个版本文件夹：把它自己也列出来
        if let Some(sum) = install::summarize_version(path) {
            print_version_summary(&sum);
        }
        return ExitCode::SUCCESS;
    } else {
        path.to_path_buf()
    };
    let versions = install::list_versions(&versions_dir);
    if versions.is_empty() {
        println!("no versions found in {}", versions_dir.display());
        return ExitCode::SUCCESS;
    }
    println!("versions in {}:", versions_dir.display());
    for v in versions {
        if let Some(sum) = install::summarize_version(&versions_dir.join(&v)) {
            print_version_summary(&sum);
        }
    }
    ExitCode::SUCCESS
}

/// `install`：Fabric Installer 风格——选择版本文件夹 → 复制一份新版本 → 注入加载器。
fn cmd_install(args: &[String]) -> ExitCode {
    let Some(path) = args.get(1) else {
        return usage();
    };
    let flag = |name: &str| -> Option<String> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let has = |name: &str| args.iter().any(|a| a == name);
    let mut req = InstallRequest::new(path);
    req.version = flag("--version");
    req.new_id = flag("--name");
    if let Some(v) = flag("--loader-version") {
        req.loader_version = v;
    }
    req.loader_jar = flag("--loader-jar").map(PathBuf::from);
    req.profile = !has("--no-profile");
    req.force = has("--force");
    req.dry_run = has("--dry-run");

    let report = match install::install(&req) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("install error: {e}");
            return ExitCode::from(1);
        }
    };
    println!(
        "selected version: {} ({})",
        report.original_version,
        report.original_dir.display()
    );
    println!("new version id: {}", report.new_version_id);
    println!(
        "{} {} ({} file(s))",
        if report.dry_run {
            "would create"
        } else {
            "created"
        },
        report.new_dir.display(),
        report.copied_files.len()
    );
    for f in &report.copied_files {
        println!("  + {f}");
    }
    if let Some((from, to)) = &report.renamed_jar {
        println!("renamed jar: {from} -> {to}");
    }
    println!("injected: {}", report.injected.join(", "));
    if let Some(jar) = &report.library_jar {
        println!(
            "{} loader jar: {}",
            if report.dry_run {
                "would place"
            } else {
                "placed"
            },
            jar.display()
        );
    }
    if let Some(p) = &report.profile_updated {
        println!(
            "{} launcher profile '{}' in {}",
            if report.dry_run { "would add" } else { "added" },
            report.new_version_id,
            p.display()
        );
    }
    for w in &report.warnings {
        println!("warning: {w}");
    }
    if report.dry_run {
        println!("dry-run: no files were written");
    } else {
        println!("install ok");
    }
    ExitCode::SUCCESS
}

/// `gui`：启动原生窗口安装器（egui/eframe，真正的桌面窗口，不套 Web）。
fn cmd_gui(args: &[String]) -> ExitCode {
    let mut initial: Option<PathBuf> = None;
    for a in args.iter().skip(1) {
        if a.starts_with("--") {
            eprintln!("unknown option for gui: {a}");
            return usage();
        }
        initial = Some(PathBuf::from(a));
    }
    match window::run(initial, env!("CARGO_PKG_VERSION")) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gui error: {e}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => cmd_check(&args),
        Some("modlist") => cmd_modlist(&args),
        Some("config") => cmd_config(&args),
        Some("fabric") => cmd_fabric(&args),
        Some("versions") => cmd_versions(&args),
        Some("install") => cmd_install(&args),
        Some("gui") => cmd_gui(&args),
        _ => usage(),
    }
}
