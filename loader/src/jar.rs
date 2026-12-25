//! 极简 ZIP 读取器：Fabric 模组以 `.jar`（ZIP）分发，加载器需要不依赖外部解压工具就能读
//! `fabric.mod.json`、嵌套 jar（`META-INF/jars/*.jar`）、`assets/`、`data/` 与 mixin 配置。
//!
//! 支持：存储（method 0）与 deflate（method 8，经 `flate2`），UTF-8 文件名。
//! 不支持：加密条目、ZIP64、分卷、数据描述符的流式读取（大小取自中央目录，因此带 data descriptor 也能读）。

use flate2::read::DeflateDecoder;
use std::collections::BTreeMap;
use std::io::Read;

/// 单条目解压后大小上限（防止 zip 炸弹）。
const MAX_ENTRY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipError {
    Invalid(String),
    Unsupported(String),
    NotFound(String),
    TooLarge(String),
}

impl std::fmt::Display for ZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZipError::Invalid(m) => write!(f, "invalid zip: {m}"),
            ZipError::Unsupported(m) => write!(f, "unsupported zip feature: {m}"),
            ZipError::NotFound(n) => write!(f, "entry not found in zip: {n}"),
            ZipError::TooLarge(n) => write!(f, "zip entry too large: {n}"),
        }
    }
}

impl std::error::Error for ZipError {}

#[derive(Clone, Debug)]
struct EntryMeta {
    method: u16,
    flags: u16,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
}

/// 只读 ZIP 归档（整个文件驻留内存，模组 jar 量级足够）。
#[derive(Clone, Debug)]
pub struct ZipArchive {
    data: Vec<u8>,
    entries: BTreeMap<String, EntryMeta>,
}

fn u16_at(data: &[u8], off: usize) -> Result<u16, ZipError> {
    data.get(off..off + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| ZipError::Invalid("truncated u16".into()))
}

fn u32_at(data: &[u8], off: usize) -> Result<u32, ZipError> {
    data.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| ZipError::Invalid("truncated u32".into()))
}

impl ZipArchive {
    pub fn new(data: Vec<u8>) -> Result<Self, ZipError> {
        // 1) 从文件尾向前找 EOCD（0x06054b50），注释最长 65535 字节
        const SIG_EOCD: u32 = 0x0605_4b50;
        let len = data.len();
        if len < 22 {
            return Err(ZipError::Invalid("file shorter than EOCD".into()));
        }
        let min_pos = len.saturating_sub(22 + 0xFFFF);
        let mut eocd: Option<usize> = None;
        let mut pos = len - 22;
        loop {
            if u32_at(&data, pos).ok() == Some(SIG_EOCD) {
                let comment_len = u16_at(&data, pos + 20)? as usize;
                if pos + 22 + comment_len <= len {
                    eocd = Some(pos);
                    break;
                }
            }
            if pos == min_pos {
                break;
            }
            pos -= 1;
        }
        let eocd = eocd.ok_or_else(|| ZipError::Invalid("EOCD signature not found".into()))?;
        let total_entries = u16_at(&data, eocd + 10)? as usize;
        let cd_size = u32_at(&data, eocd + 12)? as usize;
        let cd_offset = u32_at(&data, eocd + 16)? as usize;
        if total_entries == 0xFFFF || cd_offset == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF {
            return Err(ZipError::Unsupported("zip64".into()));
        }
        if cd_offset + cd_size > len {
            return Err(ZipError::Invalid("central directory out of bounds".into()));
        }

        // 2) 遍历中央目录
        const SIG_CD: u32 = 0x0201_4b50;
        let mut entries = BTreeMap::new();
        let mut p = cd_offset;
        for _ in 0..total_entries {
            if p + 46 > len || u32_at(&data, p)? != SIG_CD {
                return Err(ZipError::Invalid(format!(
                    "bad central directory header at offset {p}"
                )));
            }
            let flags = u16_at(&data, p + 8)?;
            let method = u16_at(&data, p + 10)?;
            let comp_size = u32_at(&data, p + 20)? as u64;
            let uncomp_size = u32_at(&data, p + 24)? as u64;
            let name_len = u16_at(&data, p + 28)? as usize;
            let extra_len = u16_at(&data, p + 30)? as usize;
            let comment_len = u16_at(&data, p + 32)? as usize;
            let local_offset = u32_at(&data, p + 42)? as u64;
            if p + 46 + name_len > len {
                return Err(ZipError::Invalid(
                    "central directory name out of bounds".into(),
                ));
            }
            let name = String::from_utf8_lossy(&data[p + 46..p + 46 + name_len]).into_owned();
            entries.insert(
                name,
                EntryMeta {
                    method,
                    flags,
                    comp_size,
                    uncomp_size,
                    local_offset,
                },
            );
            p += 46 + name_len + extra_len + comment_len;
        }
        Ok(Self { data, entries })
    }

    /// 全部条目名（按字典序）。
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// 读取条目并解压；不存在返回 `Ok(None)`。
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, ZipError> {
        let Some(meta) = self.entries.get(name) else {
            return Ok(None);
        };
        if meta.flags & 0x1 != 0 {
            return Err(ZipError::Unsupported(format!("encrypted entry: {name}")));
        }
        if meta.uncomp_size > MAX_ENTRY_BYTES as u64 {
            return Err(ZipError::TooLarge(name.to_string()));
        }
        const SIG_LOCAL: u32 = 0x0403_4b50;
        let lo = meta.local_offset as usize;
        if lo + 30 > self.data.len() || u32_at(&self.data, lo)? != SIG_LOCAL {
            return Err(ZipError::Invalid(format!("bad local header for {name}")));
        }
        let name_len = u16_at(&self.data, lo + 26)? as usize;
        let extra_len = u16_at(&self.data, lo + 28)? as usize;
        let data_start = lo + 30 + name_len + extra_len;
        let data_end = data_start
            .checked_add(meta.comp_size as usize)
            .ok_or_else(|| ZipError::Invalid("size overflow".into()))?;
        let raw = self
            .data
            .get(data_start..data_end)
            .ok_or_else(|| ZipError::Invalid(format!("entry data out of bounds: {name}")))?;
        match meta.method {
            0 => Ok(Some(raw.to_vec())),
            8 => {
                let mut out = Vec::new();
                let decoder = DeflateDecoder::new(raw);
                decoder
                    .take(MAX_ENTRY_BYTES as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| ZipError::Invalid(format!("deflate error in {name}: {e}")))?;
                if out.len() > MAX_ENTRY_BYTES {
                    return Err(ZipError::TooLarge(name.to_string()));
                }
                Ok(Some(out))
            }
            other => Err(ZipError::Unsupported(format!(
                "compression method {other} for {name}"
            ))),
        }
    }

    pub fn read_str(&self, name: &str) -> Result<Option<String>, ZipError> {
        Ok(self
            .read(name)?
            .map(|b| String::from_utf8_lossy(&b).into_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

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
            // local header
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
            // central dir entry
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

    #[test]
    fn reads_stored_and_deflated_entries() {
        let zip = build_zip(&[
            ("fabric.mod.json", b"{\"id\":\"demo\"}", true),
            ("assets/demo/lang/en_us.json", b"{}", false),
        ]);
        let archive = ZipArchive::new(zip).unwrap();
        assert_eq!(archive.len(), 2);
        assert!(archive.contains("fabric.mod.json"));
        assert_eq!(
            archive.read_str("fabric.mod.json").unwrap().as_deref(),
            Some("{\"id\":\"demo\"}")
        );
        assert_eq!(
            archive
                .read("assets/demo/lang/en_us.json")
                .unwrap()
                .unwrap(),
            b"{}".to_vec()
        );
        assert!(archive.read("missing").unwrap().is_none());
    }

    #[test]
    fn rejects_non_zip() {
        assert!(ZipArchive::new(b"hello".to_vec()).is_err());
        assert!(ZipArchive::new(Vec::new()).is_err());
    }
}
