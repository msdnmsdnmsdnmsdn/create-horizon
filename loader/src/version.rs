//! 版本与版本范围（`*`、`= >= > <= < ^ ~`、逗号 AND）。
//!
//! 按 Fabric 的扩展 SemVer：支持任意数量的数字段（`1.2.3.4`），比较时右侧补 0；
//! 也支持「纯字符串版本」：不符合扩展 SemVer 的版本号（如 `alpha`）按字典序比较，
//! 只能做 `=` / `*` 匹配（范围操作符不适用）。

use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Debug)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// 第 4 段及之后的数字段（Fabric 扩展 SemVer：任意数量组件）。
    pub extra: Vec<u64>,
    pub pre: Option<String>,
    pub build: Option<String>,
    /// 非 SemVer 的纯字符串版本（`Some` 时忽略数值字段，按原始字符串字典序比较）。
    plain: Option<String>,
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
        if let Some(plain) = &self.plain {
            return write!(f, "{plain}");
        }
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for n in &self.extra {
            write!(f, ".{n}")?;
        }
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
    /// 构造 `major.minor.patch` 版本（无预发布/构建元数据）。
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Version {
            major,
            minor,
            patch,
            extra: Vec::new(),
            pre: None,
            build: None,
            plain: None,
        }
    }

    /// 构造上界用的「预发布下限」版本（`x.y.z-`，小于该版本的所有预发布，也小于正式版）。
    pub fn prerelease_floor(major: u64, minor: u64, patch: u64) -> Self {
        let mut v = Self::new(major, minor, patch);
        v.pre = Some(String::new());
        v
    }

    /// 构造纯字符串版本（Fabric：不符合扩展 SemVer 的版本号按字符串比较）。
    pub fn plain(text: &str) -> Self {
        Version {
            major: 0,
            minor: 0,
            patch: 0,
            extra: Vec::new(),
            pre: None,
            build: None,
            plain: Some(text.trim().to_string()),
        }
    }

    pub fn is_plain(&self) -> bool {
        self.plain.is_some()
    }

    /// 严格解析扩展 SemVer（任意数量数字段，如 `1.2.3.4`）；不符合返回错误。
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
        // 允许简写 `1` / `1.2`（缺的补 0），也允许任意多段 `1.2.3.4`（Fabric 扩展 SemVer）
        let parts: Vec<&str> = core.split('.').collect();
        if parts.is_empty() || parts.len() > 64 {
            return Err(VersionError(format!(
                "expected major[.minor[.patch[.extra...]]], got {text}"
            )));
        }
        let num = |s: &str| -> Result<u64, VersionError> {
            if s.is_empty() {
                return Err(VersionError(format!("empty component in: {text}")));
            }
            s.parse::<u64>()
                .map_err(|_| VersionError(format!("not a number: {s}")))
        };
        let mut nums = Vec::with_capacity(parts.len());
        for p in &parts {
            nums.push(num(p)?);
        }
        let major = nums[0];
        let minor = nums.get(1).copied().unwrap_or(0);
        let patch = nums.get(2).copied().unwrap_or(0);
        let extra = if nums.len() > 3 {
            nums[3..].to_vec()
        } else {
            Vec::new()
        };
        Ok(Version {
            major,
            minor,
            patch,
            extra,
            pre,
            build,
            plain: None,
        })
    }

    /// Fabric 规则：能按扩展 SemVer 解析就用 SemVer，否则当作纯字符串版本（空串仍报错）。
    pub fn parse_fabric(text: &str) -> Result<Self, VersionError> {
        match Self::parse(text) {
            Ok(v) => Ok(v),
            Err(e) => {
                let t = text.trim();
                if t.is_empty() {
                    Err(e)
                } else {
                    Ok(Self::plain(t))
                }
            }
        }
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
        // 纯字符串版本：按字典序比较；与 SemVer 混用时退化为字符串比较
        if self.plain.is_some() || other.plain.is_some() {
            return match (&self.plain, &other.plain) {
                (Some(a), Some(b)) => a.cmp(b),
                _ => self.to_string().cmp(&other.to_string()),
            };
        }
        let mut ord = self
            .major
            .cmp(&other.major)
            .then(self.minor.cmp(&other.minor))
            .then(self.patch.cmp(&other.patch));
        // 第 4 段及之后：右补 0 后逐段比较（`1.2` == `1.2.0.0`）
        let n = self.extra.len().max(other.extra.len());
        for i in 0..n {
            let a = self.extra.get(i).copied().unwrap_or(0);
            let b = other.extra.get(i).copied().unwrap_or(0);
            ord = ord.then(a.cmp(&b));
            if ord != Ordering::Equal {
                return ord;
            }
        }
        ord.then(Self::cmp_pre(&self.pre, &other.pre))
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
                    match Version::parse(rest.trim()) {
                        Ok(v) => Some(v),
                        // 纯字符串版本只以 `=<字符串>` 的形式出现在规范化需求里
                        Err(_) if op == Op::Eq => Some(Version::parse_fabric(rest.trim())?),
                        Err(e) => return Err(e),
                    }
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
                    Version::prerelease_floor(base.major + 1, 0, 0)
                } else if base.minor > 0 {
                    Version::prerelease_floor(0, base.minor + 1, 0)
                } else {
                    Version::prerelease_floor(0, 0, base.patch + 1)
                };
                v >= base && v < &upper
            }
            Op::Tilde => {
                let upper = Version::prerelease_floor(base.major, base.minor + 1, 0);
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

    #[test]
    fn arbitrary_component_versions() {
        // Fabric 扩展 SemVer：任意数量组件，右侧补 0 比较
        let a = Version::parse("1.2.3.4").unwrap();
        let b = Version::parse("1.2.3.10").unwrap();
        assert!(a < b);
        assert_eq!(
            Version::parse("1.2").unwrap(),
            Version::parse("1.2.0.0").unwrap()
        );
        assert!(Version::parse("1.2.3.4").unwrap() > Version::parse("1.2.3").unwrap());
        assert_eq!(a.to_string(), "1.2.3.4");
        assert!(VersionReq::parse(">=1.2.3.4, <1.2.3.10")
            .unwrap()
            .matches(&Version::parse("1.2.3.5").unwrap()));
        assert!(!VersionReq::parse(">=1.2.3.4, <1.2.3.10")
            .unwrap()
            .matches(&b));
    }

    #[test]
    fn plain_string_versions() {
        assert!(Version::parse("alpha").is_err());
        let alpha = Version::parse_fabric("alpha").unwrap();
        assert!(alpha.is_plain());
        assert_eq!(alpha.to_string(), "alpha");
        // 字典序：alpha < alpha4 < beta < theta
        assert!(Version::parse_fabric("alpha").unwrap() < Version::parse_fabric("alpha4").unwrap());
        assert!(Version::parse_fabric("alpha4").unwrap() < Version::parse_fabric("beta").unwrap());
        assert!(Version::parse_fabric("beta").unwrap() < Version::parse_fabric("theta").unwrap());
        // 规范化后的 `=alpha` 可以被 VersionReq 解析并匹配纯字符串版本
        let req = VersionReq::parse("=alpha").unwrap();
        assert!(req.matches(&alpha));
        assert!(!req.matches(&Version::parse_fabric("beta").unwrap()));
        assert!(VersionReq::parse("*").unwrap().matches(&alpha));
        // 纯字符串不支持大小比较的需求
        assert!(VersionReq::parse(">alpha").is_err());
        assert!(Version::parse_fabric("").is_err());
    }

    #[test]
    fn tilde_and_caret_exclude_next_boundary_prerelease() {
        // Fabric：~1.2.3 == >=1.2.3 <1.3.0-；^1.2.3 == >=1.2.3 <2.0.0-
        let tilde = VersionReq::parse("~1.2.3").unwrap();
        assert!(tilde.matches(&Version::parse("1.2.9").unwrap()));
        assert!(!tilde.matches(&Version::parse("1.3.0-rc.1").unwrap()));
        assert!(!tilde.matches(&Version::parse("1.3.0").unwrap()));
        let caret = VersionReq::parse("^1.2.3").unwrap();
        assert!(caret.matches(&Version::parse("1.9.0").unwrap()));
        assert!(!caret.matches(&Version::parse("2.0.0-rc.1").unwrap()));
    }
}
