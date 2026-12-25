//! Fabric 版本谓词语义（与 Fabric Loader 的 `VersionPredicateParser` 对齐）：
//! - 单个谓词：`*`、`1.2.3`（精确）、`>= <= > < =`、`~`（波浪号）、`^`（插入号）、通配符 `1.19.x` / `1.x` / `x`
//! - 空白（或逗号）分隔的多个项是 AND；`||` 分隔的是 OR
//! - `fabric.mod.json` 里依赖值可以是字符串（一个谓词）或字符串数组（任意一个谓词满足即可，OR）
//!
//! `normalize()` 把谓词展开成只含 `>= < <= > =` 的字符串，交给 `version::VersionReq` 走依赖图。

use crate::version::{Version, VersionError, VersionReq};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionTerm {
    Any,
    Eq(Version),
    Gt(Version),
    Ge(Version),
    Lt(Version),
    Le(Version),
}

impl VersionTerm {
    pub fn matches(&self, v: &Version) -> bool {
        match self {
            VersionTerm::Any => true,
            VersionTerm::Eq(base) => v == base,
            VersionTerm::Gt(base) => v > base,
            VersionTerm::Ge(base) => v >= base,
            VersionTerm::Lt(base) => v < base,
            VersionTerm::Le(base) => v <= base,
        }
    }

    pub fn render(&self) -> String {
        match self {
            VersionTerm::Any => "*".into(),
            VersionTerm::Eq(v) => format!("={v}"),
            VersionTerm::Gt(v) => format!(">{v}"),
            VersionTerm::Ge(v) => format!(">={v}"),
            VersionTerm::Lt(v) => format!("<{v}"),
            VersionTerm::Le(v) => format!("<={v}"),
        }
    }
}

/// 一个 Fabric 依赖版本谓词（OR of ANDs）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionPredicate {
    pub raw: String,
    pub alternatives: Vec<Vec<VersionTerm>>,
}

fn mk(major: u64, minor: u64, patch: u64) -> Version {
    Version {
        major,
        minor,
        patch,
        pre: None,
        build: None,
    }
}

/// 拆出核心版本（去掉 `-pre` / `+build`）与预发布/构建后缀。
fn split_suffix(part: &str) -> (&str, Option<String>, Option<String>) {
    let (no_build, build) = match part.split_once('+') {
        Some((a, b)) => (a, Some(b.to_string())),
        None => (part, None),
    };
    let (core, pre) = match no_build.split_once('-') {
        Some((a, b)) => (a, Some(b.to_string())),
        None => (no_build, None),
    };
    (core, pre, build)
}

fn is_wildcard(s: &str) -> bool {
    matches!(s, "x" | "X" | "*")
}

/// 展开通配符版本（`1.21.x` → `>=1.21.0 <1.22.0`）。返回 `None` 表示不含通配符。
fn expand_wildcard(part: &str) -> Result<Option<(Version, Version)>, VersionError> {
    let (core, pre, build) = split_suffix(part);
    if pre.is_some() || build.is_some() {
        return Ok(None);
    }
    let comps: Vec<&str> = core.split('.').collect();
    if comps.is_empty() || comps.len() > 3 {
        return Ok(None);
    }
    if !comps.iter().any(|c| is_wildcard(c)) {
        return Ok(None);
    }
    let mut nums = Vec::new();
    let mut seen_wild = false;
    for c in &comps {
        if is_wildcard(c) {
            seen_wild = true;
            break;
        }
        let n: u64 = c
            .parse()
            .map_err(|_| VersionError(format!("not a number in version: {part}")))?;
        nums.push(n);
    }
    if seen_wild && comps[nums.len()..].iter().any(|c| !is_wildcard(c)) {
        return Err(VersionError(format!("wildcard must be trailing: {part}")));
    }
    match nums.len() {
        0 => Err(VersionError(format!(
            "bare wildcard should be handled earlier: {part}"
        ))),
        1 => Ok(Some((mk(nums[0], 0, 0), mk(nums[0] + 1, 0, 0)))),
        _ => Ok(Some((mk(nums[0], nums[1], 0), mk(nums[0], nums[1] + 1, 0)))),
    }
}

/// 解析单个项（不含空白/逗号/`||`）。
fn parse_term(part: &str) -> Result<Vec<VersionTerm>, VersionError> {
    let part = part.trim();
    if part.is_empty() || part == "*" || is_wildcard(part) {
        return Ok(vec![VersionTerm::Any]);
    }
    let (op, rest) = if let Some(r) = part.strip_prefix(">=") {
        ("ge", r)
    } else if let Some(r) = part.strip_prefix("<=") {
        ("le", r)
    } else if let Some(r) = part.strip_prefix('>') {
        ("gt", r)
    } else if let Some(r) = part.strip_prefix('<') {
        ("lt", r)
    } else if let Some(r) = part.strip_prefix('=') {
        ("eq", r)
    } else if let Some(r) = part.strip_prefix('~') {
        ("tilde", r)
    } else if let Some(r) = part.strip_prefix('^') {
        ("caret", r)
    } else {
        ("eq", part)
    };
    let rest = rest.trim();
    if rest.is_empty() || is_wildcard(rest) {
        return match op {
            "eq" => Ok(vec![VersionTerm::Any]),
            _ => Err(VersionError(format!(
                "operator '{op}' needs a version: {part}"
            ))),
        };
    }

    // 通配符：只允许无操作符 / `=` 的写法
    if let Some((lo, hi)) = expand_wildcard(rest)? {
        return match op {
            "eq" => Ok(vec![VersionTerm::Ge(lo), VersionTerm::Lt(hi)]),
            _ => Err(VersionError(format!(
                "wildcard version cannot be combined with operator '{op}': {part}"
            ))),
        };
    }

    let base = Version::parse(rest)?;
    match op {
        "eq" => Ok(vec![VersionTerm::Eq(base)]),
        "gt" => Ok(vec![VersionTerm::Gt(base)]),
        "ge" => Ok(vec![VersionTerm::Ge(base)]),
        "lt" => Ok(vec![VersionTerm::Lt(base)]),
        "le" => Ok(vec![VersionTerm::Le(base)]),
        "tilde" => {
            // ~1.2.3 → >=1.2.3 <1.3.0；~1.2 → >=1.2.0 <1.3.0；~1 → >=1.0.0 <2.0.0
            let given = rest
                .split(['-', '+'])
                .next()
                .unwrap_or(rest)
                .split('.')
                .count();
            let upper = if given >= 2 {
                mk(base.major, base.minor + 1, 0)
            } else {
                mk(base.major + 1, 0, 0)
            };
            Ok(vec![VersionTerm::Ge(base), VersionTerm::Lt(upper)])
        }
        "caret" => {
            // npm/Fabric 语义：
            // ^1.2.3 → <2.0.0；^0.2.3 → <0.3.0；^0.0.3 → <0.0.4
            // ^1.2 → <2.0.0；^0.2 → <0.3.0；^0.0 → <0.1.0；^1 → <2.0.0；^0 → <1.0.0
            let given = rest
                .split(['-', '+'])
                .next()
                .unwrap_or(rest)
                .split('.')
                .count();
            let upper = match given {
                1 => mk(base.major + 1, 0, 0),
                2 if base.major > 0 => mk(base.major + 1, 0, 0),
                2 => mk(0, base.minor + 1, 0),
                _ if base.major > 0 => mk(base.major + 1, 0, 0),
                _ if base.minor > 0 => mk(0, base.minor + 1, 0),
                _ => mk(0, 0, base.patch + 1),
            };
            Ok(vec![VersionTerm::Ge(base), VersionTerm::Lt(upper)])
        }
        _ => Err(VersionError(format!("unknown operator '{op}': {part}"))),
    }
}

impl VersionPredicate {
    /// 解析单个谓词字符串：`||` OR，空白/逗号 AND。
    pub fn parse(text: &str) -> Result<Self, VersionError> {
        let raw = text.trim().to_string();
        if raw.is_empty() {
            return Err(VersionError("empty version predicate".into()));
        }
        let mut alternatives = Vec::new();
        for alt in raw.split("||") {
            let alt = alt.trim();
            if alt.is_empty() {
                return Err(VersionError(format!(
                    "empty alternative in predicate: {raw}"
                )));
            }
            let tokens: Vec<&str> = alt
                .split(|c: char| c.is_whitespace() || c == ',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect();
            let mut terms = Vec::new();
            let mut i = 0;
            while i < tokens.len() {
                let tok = tokens[i];
                // 允许操作符与版本之间留空格：`>= 0.14.9` == `>=0.14.9`
                if matches!(tok, ">=" | "<=" | ">" | "<" | "=" | "~" | "^") {
                    let Some(next) = tokens.get(i + 1) else {
                        return Err(VersionError(format!(
                            "operator '{tok}' needs a version: {raw}"
                        )));
                    };
                    terms.extend(parse_term(&format!("{tok}{next}"))?);
                    i += 2;
                    continue;
                }
                terms.extend(parse_term(tok)?);
                i += 1;
            }
            if terms.is_empty() {
                return Err(VersionError(format!(
                    "empty alternative in predicate: {raw}"
                )));
            }
            alternatives.push(terms);
        }
        Ok(VersionPredicate { raw, alternatives })
    }

    /// 解析 `fabric.mod.json` 的依赖值：字符串 → 一个谓词；数组 → 任意一个满足（OR）。
    pub fn parse_all(parts: &[String]) -> Result<Self, VersionError> {
        if parts.is_empty() {
            return Err(VersionError("empty version predicate list".into()));
        }
        let raw = parts.join(" || ");
        let mut alternatives = Vec::new();
        for p in parts {
            let pred = VersionPredicate::parse(p)?;
            alternatives.extend(pred.alternatives);
        }
        Ok(VersionPredicate { raw, alternatives })
    }

    pub fn matches(&self, v: &Version) -> bool {
        self.alternatives
            .iter()
            .any(|alt| alt.iter().all(|t| t.matches(v)))
    }

    /// 展开为 `VersionReq` 可解析的规范化字符串（只含比较符，`||` OR，`,` AND）。
    pub fn normalize(&self) -> String {
        let mut alts = Vec::new();
        for alt in &self.alternatives {
            if alt.iter().any(|t| matches!(t, VersionTerm::Any)) {
                return "*".to_string();
            }
            alts.push(
                alt.iter()
                    .map(VersionTerm::render)
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        alts.join(" || ")
    }

    /// 转成加载器依赖图使用的 `VersionReq`。
    pub fn to_req(&self) -> Result<VersionReq, VersionError> {
        VersionReq::parse(&self.normalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn m(pred: &str, ver: &str) -> bool {
        VersionPredicate::parse(pred).unwrap().matches(&v(ver))
    }

    #[test]
    fn exact_and_ranges() {
        assert!(m("1.21.1", "1.21.1"));
        assert!(!m("1.21.1", "1.21.2"));
        assert!(m(">=1.16 <1.17", "1.16.5"));
        assert!(!m(">=1.16 <1.17", "1.17.0"));
        assert!(m(">=17", "21"));
        assert!(m(">= 0.14.9", "0.16.10"));
    }

    #[test]
    fn wildcards_and_tilde_caret() {
        assert!(m("1.19.x", "1.19.4"));
        assert!(!m("1.19.x", "1.20.0"));
        assert!(m("1.x", "1.99.1"));
        assert!(m("1.21.*", "1.21.1"));
        assert!(m("*", "0.0.1"));
        assert!(m("~1.2.3", "1.2.9"));
        assert!(!m("~1.2.3", "1.3.0"));
        assert!(m("~1.2", "1.2.0"));
        assert!(m("~1", "1.9.9"));
        assert!(!m("~1", "2.0.0"));
        assert!(m("^1.2.3", "1.9.0"));
        assert!(!m("^1.2.3", "2.0.0"));
        assert!(m("^0.2.3", "0.2.9"));
        assert!(!m("^0.2.3", "0.3.0"));
        assert!(m("^0.0.3", "0.0.3"));
        assert!(!m("^0.0.3", "0.0.4"));
        assert!(m("^0.0", "0.0.5"));
        assert!(!m("^0.0", "0.1.0"));
    }

    #[test]
    fn arrays_are_or_and_norm_parses_as_version_req() {
        let p = VersionPredicate::parse_all(&["1.20.x".into(), ">=1.21 <1.22".into()]).unwrap();
        assert!(p.matches(&v("1.20.4")));
        assert!(p.matches(&v("1.21.1")));
        assert!(!p.matches(&v("1.19.2")));
        let norm = p.normalize();
        let req = VersionReq::parse(&norm).unwrap();
        assert!(req.matches(&v("1.21.1")));
        assert!(!req.matches(&v("1.22.0")));
    }

    #[test]
    fn rejects_bad_predicates() {
        assert!(VersionPredicate::parse("").is_err());
        assert!(VersionPredicate::parse(">>1.0").is_err());
        assert!(VersionPredicate::parse(">=1.x").is_err());
        assert!(VersionPredicate::parse("1.x.2").is_err());
    }
}
