//! 依赖图：缺失依赖 / 版本不符 / 循环依赖 / `breaks` 冲突检测 + 确定的拓扑加载顺序。

use crate::manifest::{Manifest, ENGINE_ID};
use crate::version::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    DuplicateModId { id: String, first: String, second: String },
    MissingDependency { mod_id: String, dep: String, requirement: String },
    VersionMismatch { mod_id: String, dep: String, requirement: String, found: String },
    InvalidRequirement { mod_id: String, dep: String, requirement: String, error: String },
    Cycle { chain: Vec<String> },
    BreakViolation { mod_id: String, other: String, requirement: String, found: String },
}

impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GraphError::DuplicateModId { id, first, second } => {
                write!(f, "duplicate mod id '{id}' ({first} and {second})")
            }
            GraphError::MissingDependency { mod_id, dep, requirement } => {
                write!(f, "'{mod_id}' requires '{dep}' {requirement}, but it is not installed")
            }
            GraphError::VersionMismatch { mod_id, dep, requirement, found } => write!(
                f,
                "'{mod_id}' requires '{dep}' {requirement}, but version {found} is installed"
            ),
            GraphError::InvalidRequirement { mod_id, dep, requirement, error } => write!(
                f,
                "'{mod_id}' has an invalid requirement for '{dep}' ({requirement}): {error}"
            ),
            GraphError::Cycle { chain } => write!(f, "dependency cycle: {}", chain.join(" -> ")),
            GraphError::BreakViolation { mod_id, other, requirement, found } => write!(
                f,
                "'{mod_id}' breaks '{other}' {requirement}, but version {found} is installed"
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
            match by_id.get(dep) {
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
                warnings.push(format!("{}: invalid recommend requirement for {dep}: {req_text}", m.id));
                continue;
            };
            match by_id.get(dep) {
                None if dep != ENGINE_ID => {
                    warnings.push(format!("{}: optional dependency '{dep}' is not installed", m.id))
                }
                Some(found) if !req.matches(&found.semver()) => warnings.push(format!(
                    "{}: optional dependency '{dep}' {} is outside {req_text}",
                    m.id, found.version
                )),
                _ => {}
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
            if let Some(found) = by_id.get(other) {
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

    // 3. 拓扑排序（Kahn），就绪集合按字母序保证确定性
    let mut indegree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for m in mods {
        let mut count = 0;
        for dep in m.depends.keys() {
            if dep == ENGINE_ID {
                continue;
            }
            count += 1;
            dependents.entry(dep.as_str()).or_default().insert(m.id.as_str());
        }
        indegree.insert(m.id.as_str(), count);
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
        errors.push(GraphError::Cycle { chain });
        return Err(errors);
    }

    Ok(LoadPlan { order, warnings })
}
