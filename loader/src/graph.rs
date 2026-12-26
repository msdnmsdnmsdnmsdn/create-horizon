//! 依赖图：缺失依赖 / 版本不符 / 循环依赖 / `breaks` 冲突检测 + 确定的拓扑加载顺序。

use crate::manifest::{Manifest, ENGINE_ID};
use crate::version::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    DuplicateModId {
        id: String,
        first: String,
        second: String,
    },
    MissingDependency {
        mod_id: String,
        dep: String,
        requirement: String,
    },
    VersionMismatch {
        mod_id: String,
        dep: String,
        requirement: String,
        found: String,
    },
    InvalidRequirement {
        mod_id: String,
        dep: String,
        requirement: String,
        error: String,
    },
    Cycle {
        chain: Vec<String>,
    },
    BreakViolation {
        mod_id: String,
        other: String,
        requirement: String,
        found: String,
    },
    /// `loadAfter` / `loadBefore` 互相矛盾形成的环（依赖本身无环）。
    OrderConflict {
        chain: Vec<String>,
    },
    /// 两个模组声明提供了同一个虚拟 id（或在 `provides` 里占了别的模组的真实 id）。
    DuplicateProvides {
        id: String,
        first: String,
        second: String,
    },
}

impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GraphError::DuplicateModId { id, first, second } => {
                write!(f, "duplicate mod id '{id}' ({first} and {second})")
            }
            GraphError::MissingDependency {
                mod_id,
                dep,
                requirement,
            } => {
                write!(
                    f,
                    "'{mod_id}' requires '{dep}' {requirement}, but it is not installed"
                )
            }
            GraphError::VersionMismatch {
                mod_id,
                dep,
                requirement,
                found,
            } => write!(
                f,
                "'{mod_id}' requires '{dep}' {requirement}, but version {found} is installed"
            ),
            GraphError::InvalidRequirement {
                mod_id,
                dep,
                requirement,
                error,
            } => write!(
                f,
                "'{mod_id}' has an invalid requirement for '{dep}' ({requirement}): {error}"
            ),
            GraphError::Cycle { chain } => write!(f, "dependency cycle: {}", chain.join(" -> ")),
            GraphError::BreakViolation {
                mod_id,
                other,
                requirement,
                found,
            } => write!(
                f,
                "'{mod_id}' breaks '{other}' {requirement}, but version {found} is installed"
            ),
            GraphError::OrderConflict { chain } => {
                write!(
                    f,
                    "conflicting load order constraints: {}",
                    chain.join(" -> ")
                )
            }
            GraphError::DuplicateProvides { id, first, second } => write!(
                f,
                "virtual mod id '{id}' is provided by both {first} and {second}"
            ),
        }
    }
}

impl std::error::Error for GraphError {}

#[derive(Clone, Debug, Default)]
pub struct LoadPlan {
    /// 拓扑序：被依赖的在前。
    pub order: Vec<String>,
    /// 非致命提示（例如可选依赖缺失、版本不满足）。
    pub warnings: Vec<String>,
}

/// 用 `mods` 和引擎版本 `engine_version` 解析加载顺序。`sources` 仅用于报错展示（id -> 路径/来源）。
pub fn resolve(
    mods: &[Manifest],
    engine_version: Option<&Version>,
    sources: &BTreeMap<String, String>,
) -> Result<LoadPlan, Vec<GraphError>> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    // 1. 重复 id
    let mut by_id: BTreeMap<String, &Manifest> = BTreeMap::new();
    for m in mods {
        if let Some(prev) = by_id.get(&m.id) {
            errors.push(GraphError::DuplicateModId {
                id: m.id.clone(),
                first: sources.get(&prev.id).cloned().unwrap_or_default(),
                second: sources.get(&m.id).cloned().unwrap_or_default(),
            });
        } else {
            by_id.insert(m.id.clone(), m);
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // 1.5 虚拟模组 id（`provides`）：dep -> 提供它的模组；不能和真实 id 或其他提供方撞车
    let mut providers: BTreeMap<String, &Manifest> = BTreeMap::new();
    for m in mods {
        for provided in &m.provides {
            if let Some(real) = by_id.get(provided) {
                errors.push(GraphError::DuplicateProvides {
                    id: provided.clone(),
                    first: real.id.clone(),
                    second: m.id.clone(),
                });
                continue;
            }
            if let Some(prev) = providers.get(provided) {
                errors.push(GraphError::DuplicateProvides {
                    id: provided.clone(),
                    first: prev.id.clone(),
                    second: m.id.clone(),
                });
                continue;
            }
            providers.insert(provided.clone(), m);
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    // 依赖/可选依赖/不兼容检查里，先找真实 id，再找 provides 的虚拟 id
    let lookup = |id: &str| -> Option<&&Manifest> { by_id.get(id).or_else(|| providers.get(id)) };

    // 2. 每个模组的依赖检查
    for m in mods {
        for (dep, req_text) in &m.depends {
            let req = match VersionReq::parse(req_text) {
                Ok(r) => r,
                Err(e) => {
                    errors.push(GraphError::InvalidRequirement {
                        mod_id: m.id.clone(),
                        dep: dep.clone(),
                        requirement: req_text.clone(),
                        error: e.0,
                    });
                    continue;
                }
            };
            if dep == ENGINE_ID {
                if let Some(engine) = engine_version {
                    if !req.matches(engine) {
                        errors.push(GraphError::VersionMismatch {
                            mod_id: m.id.clone(),
                            dep: dep.clone(),
                            requirement: req_text.clone(),
                            found: engine.to_string(),
                        });
                    }
                }
                continue;
            }
            match lookup(dep) {
                None => errors.push(GraphError::MissingDependency {
                    mod_id: m.id.clone(),
                    dep: dep.clone(),
                    requirement: req_text.clone(),
                }),
                Some(found) if !req.matches(&found.semver()) => {
                    errors.push(GraphError::VersionMismatch {
                        mod_id: m.id.clone(),
                        dep: dep.clone(),
                        requirement: req_text.clone(),
                        found: found.version.clone(),
                    })
                }
                Some(_) => {}
            }
        }
        for (dep, req_text) in &m.recommends {
            let Ok(req) = VersionReq::parse(req_text) else {
                warnings.push(format!(
                    "{}: invalid recommend requirement for {dep}: {req_text}",
                    m.id
                ));
                continue;
            };
            match lookup(dep) {
                None if dep != ENGINE_ID => warnings.push(format!(
                    "{}: optional dependency '{dep}' is not installed",
                    m.id
                )),
                Some(found) if !req.matches(&found.semver()) => warnings.push(format!(
                    "{}: optional dependency '{dep}' {} is outside {req_text}",
                    m.id, found.version
                )),
                _ => {}
            }
        }
        for (other, req_text) in &m.conflicts {
            let Ok(req) = VersionReq::parse(req_text) else {
                warnings.push(format!(
                    "{}: invalid conflict requirement for {other}: {req_text}",
                    m.id
                ));
                continue;
            };
            if let Some(found) = lookup(other) {
                if req.matches(&found.semver()) {
                    warnings.push(format!(
                        "{}: conflicts with '{other}' {} (installed version {})",
                        m.id, req_text, found.version
                    ));
                }
            }
        }
        for (other, req_text) in &m.breaks {
            let Ok(req) = VersionReq::parse(req_text) else {
                errors.push(GraphError::InvalidRequirement {
                    mod_id: m.id.clone(),
                    dep: other.clone(),
                    requirement: req_text.clone(),
                    error: "invalid version requirement".into(),
                });
                continue;
            };
            if let Some(found) = lookup(other) {
                if req.matches(&found.semver()) {
                    errors.push(GraphError::BreakViolation {
                        mod_id: m.id.clone(),
                        other: other.clone(),
                        requirement: req_text.clone(),
                        found: found.version.clone(),
                    });
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // 3. 加载顺序约束 `loadAfter` / `loadBefore`（对应 Forge 的 ordering.after/before）：
    //    只对已安装的模组生效，未安装的忽略并给 warning；自己指向自己直接报冲突。
    let mut order_edges: Vec<(&str, &str)> = Vec::new(); // (before, after)
    for m in mods {
        for other in &m.load_after {
            if other == &m.id {
                errors.push(GraphError::OrderConflict {
                    chain: vec![m.id.clone(), m.id.clone()],
                });
                continue;
            }
            if other == ENGINE_ID {
                continue;
            }
            if let Some(target) = lookup(other) {
                order_edges.push((target.id.as_str(), m.id.as_str()));
            } else {
                warnings.push(format!(
                    "{}: loadAfter references uninstalled mod '{other}' (ignored)",
                    m.id
                ));
            }
        }
        for other in &m.load_before {
            if other == &m.id {
                errors.push(GraphError::OrderConflict {
                    chain: vec![m.id.clone(), m.id.clone()],
                });
                continue;
            }
            if other == ENGINE_ID {
                continue;
            }
            if let Some(target) = lookup(other) {
                order_edges.push((m.id.as_str(), target.id.as_str()));
            } else {
                warnings.push(format!(
                    "{}: loadBefore references uninstalled mod '{other}' (ignored)",
                    m.id
                ));
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // 4. 拓扑排序（Kahn），就绪集合按字母序保证确定性；边 = 依赖边 + 顺序约束边
    //    依赖 id 先经 lookup 解析成提供方的真实模组 id（provides 的虚拟 id 也一样）。
    let dep_targets = |m: &Manifest| -> BTreeSet<&str> {
        m.depends
            .keys()
            .filter(|dep| dep.as_str() != ENGINE_ID)
            .filter_map(|dep| lookup(dep).map(|found| found.id.as_str()))
            .collect()
    };
    let mut indegree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for m in mods {
        let targets = dep_targets(m);
        for target in &targets {
            dependents.entry(*target).or_default().insert(m.id.as_str());
        }
        indegree.insert(m.id.as_str(), targets.len());
    }
    for (before, after) in &order_edges {
        if dependents.entry(*before).or_default().insert(*after) {
            *indegree.entry(*after).or_default() += 1;
        }
    }
    let mut ready: BTreeSet<&str> = indegree
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(&id, _)| id)
        .collect();
    let mut order: Vec<String> = Vec::new();
    while let Some(id) = ready.iter().next().copied() {
        ready.remove(id);
        order.push(id.to_string());
        if let Some(children) = dependents.get(id) {
            for child in children {
                if let Some(d) = indegree.get_mut(child) {
                    *d -= 1;
                    if *d == 0 {
                        ready.insert(child);
                    }
                }
            }
        }
    }
    if order.len() != mods.len() {
        // 找一条环链展示
        let remaining: Vec<&str> = indegree
            .iter()
            .filter(|(_, &d)| d > 0)
            .map(|(&id, _)| id)
            .collect();
        let mut chain = vec![remaining.first().copied().unwrap_or("?").to_string()];
        let mut cursor = remaining.first().copied().unwrap_or("?");
        for _ in 0..remaining.len() {
            let next = dependents
                .get(cursor)
                .and_then(|set| set.iter().find(|c| remaining.contains(c)).copied());
            match next {
                Some(n) if n == chain[0] => {
                    chain.push(n.to_string());
                    break;
                }
                Some(n) => {
                    chain.push(n.to_string());
                    cursor = n;
                }
                None => break,
            }
        }
        // 依赖边本身无环、加了顺序约束才有环 → 报 OrderConflict
        let dep_only_cycle = {
            let mut deg: BTreeMap<&str, usize> = BTreeMap::new();
            let mut won: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
            for m in mods {
                let targets = dep_targets(m);
                deg.insert(m.id.as_str(), targets.len());
                for target in &targets {
                    won.entry(*target).or_default().insert(m.id.as_str());
                }
            }
            let mut ready: BTreeSet<&str> = deg
                .iter()
                .filter(|(_, &d)| d == 0)
                .map(|(&id, _)| id)
                .collect();
            let mut seen = 0usize;
            while let Some(id) = ready.iter().next().copied() {
                ready.remove(id);
                seen += 1;
                if let Some(children) = won.get(id) {
                    for child in children {
                        if let Some(d) = deg.get_mut(child) {
                            *d -= 1;
                            if *d == 0 {
                                ready.insert(child);
                            }
                        }
                    }
                }
            }
            seen != mods.len()
        };
        if dep_only_cycle {
            errors.push(GraphError::Cycle { chain });
        } else {
            errors.push(GraphError::OrderConflict { chain });
        }
        return Err(errors);
    }

    Ok(LoadPlan { order, warnings })
}
