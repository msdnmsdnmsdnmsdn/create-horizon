//! 最小 SemVer 版本与版本范围（`*`、`= >= > <= < ^ ~`、逗号 AND）。

use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Debug)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
    pub build: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionError(pub String);

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid version: {}", self.0)
    }
}

impl std::error::Error for VersionError {}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        if let Some(build) = &self.build {
            write!(f, "+{build}")?;
        }
        Ok(())
    }
}

impl Version {
    pub fn parse(text: &str) -> Result<Self, VersionError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(VersionError("empty".into()));
        }
        let (core_and_pre, build) = match text.split_once('+') {
            Some((a, b)) => (a, Some(b.to_string())),
            None => (text, None),
        };
        let (core, pre) = match core_and_pre.split_once('-') {
            Some((a, b)) => (a, Some(b.to_string())),
            None => (core_and_pre, None),
        };
        // 允许简写 `1` / `1.2`（缺的补 0），和 npm/Forge 的版本写法一致
        let parts: Vec<&str> = core.split('.').collect();
        if parts.is_empty() || parts.len() > 3 {
            return Err(VersionError(format!(
                "expected major[.minor[.patch]], got {text}"
            )));
        }
        let num = |s: &str| -> Result<u64, VersionError> {
            s.parse::<u64>()
                .map_err(|_| VersionError(format!("not a number: {s}")))
        };
        let major = num(parts[0])?;
        let minor = if parts.len() > 1 { num(parts[1])? } else { 0 };
        let patch = if parts.len() > 2 { num(parts[2])? } else { 0 };
        Ok(Version {
            major,
            minor,
            patch,
            pre,
            build,
        })
    }

    fn cmp_pre(a: &Option<String>, b: &Option<String>) -> Ordering {
        match (a, b) {
            (None, None) => Ordering::Equal,
            // 无预发布标记的正式版高于预发布
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => {
                let xs: Vec<&str> = x.split('.').collect();
                let ys: Vec<&str> = y.split('.').collect();
                for (i, j) in xs.iter().zip(ys.iter()) {
                    let ord = match (i.parse::<u64>(), j.parse::<u64>()) {
                        (Ok(ni), Ok(nj)) => ni.cmp(&nj),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => i.cmp(j),
                    };
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                xs.len().cmp(&ys.len())
            }
        }
    }
}

impl PartialEq for Version {
    /// SemVer：build 元数据不参与优先级，也不参与相等判断。
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then(self.minor.cmp(&other.minor))
            .then(self.patch.cmp(&other.patch))
            .then(Self::cmp_pre(&self.pre, &other.pre))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Any,
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
    Caret,
    Tilde,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparator {
    pub op: Op,
    pub version: Option<Version>,
}

/// 依赖范围：`||` 分隔多个备选，每个备选内部是逗号分隔的 AND 条件。
/// 例：`>=1.0.0, <2.0.0 || ^3.1.0`、`*`、`^1.2.3`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReq {
    pub raw: String,
    pub alternatives: Vec<Vec<Comparator>>,
}

impl VersionReq {
    pub fn parse(text: &str) -> Result<Self, VersionError> {
        let raw = text.trim().to_string();
        if raw.is_empty() || raw == "*" {
            return Ok(VersionReq {
                raw,
                alternatives: vec![vec![Comparator {
                    op: Op::Any,
                    version: None,
                }]],
            });
        }
        let mut alternatives = Vec::new();
        for alt in raw.split("||") {
            let mut out = Vec::new();
            for part in alt.split(',') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                let (op, rest) = if let Some(r) = part.strip_prefix(">=") {
                    (Op::Ge, r)
                } else if let Some(r) = part.strip_prefix("<=") {
                    (Op::Le, r)
                } else if let Some(r) = part.strip_prefix('>') {
                    (Op::Gt, r)
                } else if let Some(r) = part.strip_prefix('<') {
                    (Op::Lt, r)
                } else if let Some(r) = part.strip_prefix('=') {
                    (Op::Eq, r)
                } else if let Some(r) = part.strip_prefix('^') {
                    (Op::Caret, r)
                } else if let Some(r) = part.strip_prefix('~') {
                    (Op::Tilde, r)
                } else if part == "*" {
                    (Op::Any, "")
                } else {
                    (Op::Eq, part)
                };
                let version = if op == Op::Any {
                    None
                } else {
                    Some(Version::parse(rest.trim())?)
                };
                out.push(Comparator { op, version });
            }
            if out.is_empty() {
                return Err(VersionError(format!(
                    "empty requirement alternative: {raw}"
                )));
            }
            alternatives.push(out);
        }
        Ok(VersionReq { raw, alternatives })
    }

    pub fn matches(&self, v: &Version) -> bool {
        self.alternatives
            .iter()
            .any(|alt| alt.iter().all(|c| Self::matches_one(c, v)))
    }

    fn matches_one(c: &Comparator, v: &Version) -> bool {
        let Some(base) = &c.version else {
            return true;
        };
        match c.op {
            Op::Any => true,
            Op::Eq => v == base,
            Op::Gt => v > base,
            Op::Ge => v >= base,
            Op::Lt => v < base,
            Op::Le => v <= base,
            Op::Caret => {
                let upper = if base.major > 0 {
                    Version {
                        major: base.major + 1,
                        minor: 0,
                        patch: 0,
                        pre: None,
                        build: None,
                    }
                } else if base.minor > 0 {
                    Version {
                        major: 0,
                        minor: base.minor + 1,
                        patch: 0,
                        pre: None,
                        build: None,
                    }
                } else {
                    Version {
                        major: 0,
                        minor: 0,
                        patch: base.patch + 1,
                        pre: None,
                        build: None,
                    }
                };
                v >= base && v < &upper
            }
            Op::Tilde => {
                let upper = Version {
                    major: base.major,
                    minor: base.minor + 1,
                    patch: 0,
                    pre: None,
                    build: None,
                };
                v >= base && v < &upper
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn parses_and_orders_versions() {
        assert!(v("1.2.3") < v("1.2.4"));
        assert!(v("1.2.3-alpha") < v("1.2.3"));
        assert!(v("2.0.0") > v("1.99.99"));
        assert_eq!(v("1.0.0+build.5"), v("1.0.0"));
        assert_eq!(v("1.2"), v("1.2.0"));
        assert!(Version::parse("").is_err());
        assert!(Version::parse("a.b.c").is_err());
    }

    #[test]
    fn requirement_matching() {
        assert!(VersionReq::parse("*").unwrap().matches(&v("9.9.9")));
        assert!(VersionReq::parse(">=1.0.0, <2.0.0")
            .unwrap()
            .matches(&v("1.5.0")));
        assert!(!VersionReq::parse(">=1.0.0, <2.0.0")
            .unwrap()
            .matches(&v("2.0.0")));
        assert!(VersionReq::parse("^1.2.3").unwrap().matches(&v("1.9.0")));
        assert!(!VersionReq::parse("^1.2.3").unwrap().matches(&v("2.0.0")));
        assert!(VersionReq::parse("~1.2.3").unwrap().matches(&v("1.2.9")));
        assert!(!VersionReq::parse("~1.2.3").unwrap().matches(&v("1.3.0")));
        assert!(VersionReq::parse("=1.0.0").unwrap().matches(&v("1.0.0")));
        assert!(VersionReq::parse("~1.0 || >=2.0.0")
            .unwrap()
            .matches(&v("1.0.5")));
        assert!(VersionReq::parse("~1.0 || >=2.0.0")
            .unwrap()
            .matches(&v("2.1.0")));
        assert!(!VersionReq::parse("~1.0 || >=2.0.0")
            .unwrap()
            .matches(&v("1.2.0")));
    }
}
