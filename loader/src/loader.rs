//! 发现模组目录 → 解析依赖图 → 按序跑生命周期（PreInit / Init / PostInit），
//! 每个阶段在事件总线上广播 `loader.<phase>`，并让模组通过 `HorizonMod` 入口注册内容。

use crate::bridge::{LogLevel, ModHostBridge};
use crate::events::EventBus;
use crate::graph::{resolve, GraphError, LoadPlan};
use crate::manifest::{Manifest, ManifestError, Side, MANIFEST_FILE};
use crate::modlist::ModList;
use crate::registry::{RecipeDecl, RegistryPlan};
use crate::version::Version;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    PreInit,
    Init,
    PostInit,
}

impl Phase {
    pub fn event_name(self) -> &'static str {
        match self {
            Phase::PreInit => "loader.pre_init",
            Phase::Init => "loader.init",
            Phase::PostInit => "loader.post_init",
        }
    }
}

/// 阶段事件负载：`bus.on("loader.init", ...)` 能拿到它。
#[derive(Clone, Debug)]
pub struct PhaseEvent {
    pub mod_id: String,
    pub phase: Phase,
}

#[derive(Clone, Debug)]
pub struct DiscoveredMod {
    pub manifest: Manifest,
    /// 模组所在目录（单个 json 清单时为其父目录）
    pub dir: PathBuf,
    /// 清单文件路径
    pub manifest_path: PathBuf,
    /// 从 `<dir>/data/<ns>/recipe/**.json` 扫出来的配方文件（数据包式内容，加载时自动进暂存表）
    pub recipes: Vec<RecipeDecl>,
}

#[derive(Debug)]
pub enum DiscoverError {
    Io(PathBuf, String),
    BadManifest(PathBuf, ManifestError),
}

impl std::fmt::Display for DiscoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiscoverError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            DiscoverError::BadManifest(p, e) => write!(f, "{}: {e}", p.display()),
        }
    }
}

impl std::error::Error for DiscoverError {}

/// 递归收集 `dir` 下所有 `.json` 文件（相对 `root` 的路径，用 `/` 分隔）。
fn collect_json(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), DiscoverError> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(DiscoverError::Io(dir.to_path_buf(), e.to_string())),
    };
    for entry in entries {
        let entry = entry.map_err(|e| DiscoverError::Io(dir.to_path_buf(), e.to_string()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_json(root, &path, out)?;
        } else if path.extension().is_some_and(|e| e == "json") {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    Ok(())
}

/// 扫描模组目录里的数据包配方：`data/<namespace>/recipe/**.json`，
/// 暂存路径写成 `recipe/<...>`（与 Horizon 数据包相对路径一致），归 `owner` 所有。
fn scan_bundle_recipes(owner: &str, dir: &Path) -> Result<Vec<RecipeDecl>, DiscoverError> {
    let data_dir = dir.join("data");
    let mut out = Vec::new();
    if !data_dir.is_dir() {
        return Ok(out);
    }
    let mut rels = Vec::new();
    collect_json(&data_dir, &data_dir, &mut rels)?;
    rels.sort();
    for rel in rels {
        let (path, json) = {
            let full = data_dir.join(&rel);
            let json = fs::read_to_string(&full)
                .map_err(|e| DiscoverError::Io(full.clone(), e.to_string()))?;
            (rel, json)
        };
        // 只收 recipe/*.json（其他如 loot_table、advancement 由各自系统处理）
        if let Some((ns, rest)) = path.split_once('/') {
            if rest.starts_with("recipe/") {
                out.push(RecipeDecl {
                    path: format!("{ns}:{rest}"),
                    json,
                    owner: owner.to_string(),
                });
            }
        }
    }
    Ok(out)
}

/// 扫描 `dir`：支持 `<dir>/<mod>/horizon.mod.json` 与 `<dir>/<mod>.json` 两种布局。
pub fn discover(dir: &Path) -> Result<Vec<DiscoveredMod>, DiscoverError> {
    let mut out = Vec::new();
    let entries =
        fs::read_dir(dir).map_err(|e| DiscoverError::Io(dir.to_path_buf(), e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| DiscoverError::Io(dir.to_path_buf(), e.to_string()))?;
        let path = entry.path();
        if path.is_dir() {
            let manifest_path = path.join(MANIFEST_FILE);
            if manifest_path.is_file() {
                let manifest = Manifest::from_path(&manifest_path)
                    .map_err(|e| DiscoverError::BadManifest(manifest_path.clone(), e))?;
                let recipes = scan_bundle_recipes(&manifest.id, &path)?;
                out.push(DiscoveredMod {
                    manifest,
                    dir: path,
                    manifest_path,
                    recipes,
                });
            }
        } else if path.extension().is_some_and(|e| e == "json") {
            // 平铺清单 `<mod>.json`：解析失败的文件（比如同目录的 mods.list.json）静默跳过
            let Ok(manifest) = Manifest::from_path(&path) else {
                continue;
            };
            let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let recipes = scan_bundle_recipes(&manifest.id, &dir)?;
            out.push(DiscoveredMod {
                manifest,
                dir,
                manifest_path: path,
                recipes,
            });
        }
    }
    out.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    Ok(out)
}

/// 发现并按 `ModList` 过滤掉被禁用的模组。
pub fn discover_enabled(dir: &Path, list: &ModList) -> Result<Vec<DiscoveredMod>, DiscoverError> {
    let mut found = discover(dir)?;
    found.retain(|m| list.is_enabled(&m.manifest.id));
    Ok(found)
}

/// 发现 → 去掉被 `ModList` 禁用的 → 再按 `environment` 去掉不属于 `side` 的（对应 Fabric 的
/// `environment: "client"` / `"server"`：客户端专用模组不上服务端，反之亦然）。
pub fn discover_enabled_for_side(
    dir: &Path,
    list: &ModList,
    side: Side,
) -> Result<Vec<DiscoveredMod>, DiscoverError> {
    let mut found = discover_enabled(dir, list)?;
    found.retain(|m| m.manifest.supports_side(side));
    Ok(found)
}

/// 模组入口：对应 Fabric 的 `ModInitializer` / NeoForge 的 `@Mod` 类。
pub trait HorizonMod: Send + Sync {
    /// 注册方块/物品/配方（写进暂存表，或直接调上下文里的帮助方法）。
    fn on_register(&self, ctx: &mut ModContext<'_>) -> Result<(), String> {
        let _ = ctx;
        Ok(())
    }
    /// 生命周期回调：PreInit / Init / PostInit。
    fn on_phase(&self, phase: Phase, ctx: &mut ModContext<'_>) -> Result<(), String> {
        let _ = (phase, ctx);
        Ok(())
    }
}

pub struct ModContext<'a> {
    pub mod_id: &'a str,
    pub registry: &'a mut RegistryPlan,
}

impl ModContext<'_> {
    /// 方块/物品 id 必须落在本模组自己的命名空间里（同 Fabric/Forge 的「只能注册自己命名空间」）。
    fn check_namespace(&self, id: &str) -> Result<(), String> {
        match id.split_once(':') {
            Some((ns, _)) if ns == self.mod_id => Ok(()),
            Some((ns, _)) => Err(format!(
                "id '{id}' is in namespace '{ns}', but mod '{}' may only register '{}:*'",
                self.mod_id, self.mod_id
            )),
            None => Err(format!(
                "id '{id}' has no namespace (expected '{}:...')",
                self.mod_id
            )),
        }
    }
    pub fn block(&mut self, id: &str, template: &str) -> Result<(), String> {
        self.check_namespace(id)?;
        self.registry
            .add_block(id, template)
            .map_err(|e| e.to_string())
    }
    pub fn item(&mut self, id: &str, template: &str) -> Result<(), String> {
        self.check_namespace(id)?;
        self.registry
            .add_item(id, template)
            .map_err(|e| e.to_string())
    }
    pub fn recipe(&mut self, path: &str, json: &str) -> Result<(), String> {
        self.registry
            .add_recipe(self.mod_id, path, json)
            .map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug, Default)]
pub struct LoadReport {
    pub order: Vec<String>,
    pub loaded: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub warnings: Vec<String>,
    pub phases_run: usize,
    pub events_dispatched: usize,
}

/// 跑完整加载流程。单模组失败会被记录并跳过它后面的阶段，其余模组继续。
pub fn run(
    engine_version: Option<&Version>,
    mods: &[DiscoveredMod],
    catalog: &HashMap<String, Box<dyn HorizonMod>>,
    host: &mut dyn ModHostBridge,
    bus: &EventBus,
) -> Result<LoadReport, Vec<GraphError>> {
    let sources: BTreeMap<String, String> = mods
        .iter()
        .map(|m| (m.manifest.id.clone(), m.manifest_path.display().to_string()))
        .collect();
    let manifests: Vec<Manifest> = mods.iter().map(|m| m.manifest.clone()).collect();
    let plan: LoadPlan = resolve(&manifests, engine_version, &sources)?;
    let by_id: BTreeMap<&str, &DiscoveredMod> =
        mods.iter().map(|m| (m.manifest.id.as_str(), m)).collect();

    let mut report = LoadReport {
        order: plan.order.clone(),
        warnings: plan.warnings.clone(),
        ..Default::default()
    };
    let mut registry = RegistryPlan::new();

    for id in &plan.order {
        let Some(found) = by_id.get(id.as_str()) else {
            continue;
        };
        let entry = found
            .manifest
            .entrypoints
            .main
            .first()
            .or_else(|| found.manifest.entrypoints.server.first())
            .or_else(|| found.manifest.entrypoints.client.first());
        let Some(entry_name) = entry else {
            let msg =
                "no entrypoint declared (entrypoints.main/server/client all empty)".to_string();
            host.log(LogLevel::Error, &format!("loader: '{id}' failed: {msg}"));
            report.failed.push((id.clone(), msg));
            continue;
        };
        let Some(module) = catalog.get(entry_name) else {
            let msg = format!("entrypoint '{entry_name}' not found in catalog");
            host.log(LogLevel::Error, &format!("loader: '{id}' failed: {msg}"));
            report.failed.push((id.clone(), msg));
            continue;
        };

        let mut failure: Option<String> = None;
        {
            let mut ctx = ModContext {
                mod_id: id,
                registry: &mut registry,
            };
            if let Err(e) = module.on_register(&mut ctx) {
                failure = Some(format!("on_register: {e}"));
            }
            // 数据包里的配方（发现阶段扫出来的）自动进暂存表
            if failure.is_none() {
                for recipe in &found.recipes {
                    if let Err(e) = ctx.recipe(&recipe.path, &recipe.json) {
                        failure = Some(format!("recipe {}: {e}", recipe.path));
                        break;
                    }
                }
            }
            for phase in [Phase::PreInit, Phase::Init, Phase::PostInit] {
                if failure.is_some() {
                    break;
                }
                let mut payload = PhaseEvent {
                    mod_id: id.clone(),
                    phase,
                };
                report.events_dispatched += bus.emit(phase.event_name(), &mut payload);
                report.phases_run += 1;
                if let Err(e) = module.on_phase(phase, &mut ctx) {
                    failure = Some(format!("on_phase {phase:?}: {e}"));
                }
            }
        }
        match failure {
            None => {
                host.log(LogLevel::Info, &format!("loader: '{id}' initialized"));
                report.loaded.push(id.clone());
            }
            Some(reason) => {
                host.log(LogLevel::Error, &format!("loader: '{id}' failed: {reason}"));
                report.failed.push((id.clone(), reason));
            }
        }
    }

    // 失败传播：依赖了失败模组的模组（传递闭包）也标记失败，避免半残加载
    if !report.failed.is_empty() {
        let mut failed_ids: std::collections::BTreeSet<String> =
            report.failed.iter().map(|(id, _)| id.clone()).collect();
        loop {
            let mut newly = Vec::new();
            for m in mods {
                if failed_ids.contains(&m.manifest.id) {
                    continue;
                }
                if let Some(dep) = m.manifest.depends.keys().find(|d| failed_ids.contains(*d)) {
                    newly.push((m.manifest.id.clone(), dep.clone()));
                }
            }
            if newly.is_empty() {
                break;
            }
            for (id, dep) in newly {
                failed_ids.insert(id.clone());
                let reason = format!("depends on failed mod '{dep}'");
                host.log(
                    LogLevel::Error,
                    &format!("loader: '{id}' skipped: {reason}"),
                );
                report.loaded.retain(|x| x != &id);
                report.failed.push((id, reason));
            }
        }
    }

    // 把暂存注册表交给宿主
    if let Err(e) = host.apply_registry(&registry) {
        host.log(
            LogLevel::Error,
            &format!("loader: host rejected registry: {e}"),
        );
        report.warnings.push(format!("host rejected registry: {e}"));
    }
    Ok(report)
}
