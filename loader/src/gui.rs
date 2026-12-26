//! 图形化安装器（本地 Web GUI）：
//! `horizon-loader gui [<path>]` 启动一个只监听本机的 HTTP 服务，浏览器打开后可以
//! 像 Fabric Installer 一样：浏览/选择版本文件夹 → 查看版本列表 → 设置新版本名/选项 →
//! 预览或执行「复制新版本 + 注入加载器」。
//!
//! 后端复用 `install` 模块；前端是内嵌的单文件 HTML（`gui.html`，无外部依赖，可离线使用）。

use crate::install::{self, InstallRequest, InspectedPath, VersionSummary};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

const INDEX_HTML: &str = include_str!("gui.html");
const MAX_DIRS: usize = 300;

#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub content_type: String,
    pub body: String,
}

impl HttpResponse {
    fn text(status: u16, content_type: &str, body: impl Into<String>) -> Self {
        Self {
            status,
            content_type: content_type.to_string(),
            body: body.into(),
        }
    }

    fn html(body: impl Into<String>) -> Self {
        Self::text(200, "text/html; charset=utf-8", body)
    }

    fn json(body: &Value) -> Self {
        Self::text(200, "application/json; charset=utf-8", body.to_string())
    }

    fn not_found() -> Self {
        Self::json(&json!({ "ok": false, "error": "not found" }))
    }

    fn reason(&self) -> &'static str {
        match self.status {
            200 => "OK",
            400 => "Bad Request",
            404 => "Not Found",
            405 => "Method Not Allowed",
            500 => "Internal Server Error",
            _ => "OK",
        }
    }
}

/// 请求路由器（与网络解耦，便于单元测试）。
#[derive(Clone, Debug)]
pub struct Router {
    pub loader_version: String,
}

impl Router {
    pub fn new(loader_version: impl Into<String>) -> Self {
        Self {
            loader_version: loader_version.into(),
        }
    }

    pub fn handle(&self, method: &str, target: &str, body: &str) -> HttpResponse {
        let (path, query) = split_target(target);
        match (method, path.as_str()) {
            ("GET", "/") | ("GET", "/index.html") => HttpResponse::html(INDEX_HTML),
            ("GET", "/api/info") => HttpResponse::json(&json!({
                "ok": true,
                "loaderVersion": self.loader_version,
                "mainClass": install::LOADER_MAIN_CLASS,
                "libraryName": format!("{}:{}:{}", install::LOADER_GROUP_ID, install::LOADER_ARTIFACT, self.loader_version),
            })),
            ("GET", "/api/state") => {
                let Some(p) = query.get("path").map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    return HttpResponse::json(&json!({
                        "ok": true,
                        "loaderVersion": self.loader_version,
                        "path": Value::Null,
                        "versions": [],
                    }));
                };
                self.api_state(Path::new(p))
            }
            ("GET", "/api/fs") => self.api_fs(query.get("path").map(|s| s.as_str())),
            ("POST", "/api/install") => self.api_install(body),
            _ => HttpResponse::not_found(),
        }
    }

    fn api_state(&self, path: &Path) -> HttpResponse {
        match install::inspect_path(path) {
            Ok(info) => HttpResponse::json(&state_json(&info, &self.loader_version)),
            Err(e) => HttpResponse::json(&json!({ "ok": false, "error": e.to_string() })),
        }
    }

    fn api_fs(&self, raw_path: Option<&str>) -> HttpResponse {
        let path = match raw_path.map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => PathBuf::from(p),
            None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        };
        if !path.is_dir() {
            return HttpResponse::json(&json!({ "ok": false, "error": format!("目录不存在: {}", path.display()) }));
        }
        let mut dirs: Vec<(String, PathBuf, bool)> = Vec::new();
        match fs::read_dir(&path) {
            Ok(rd) => {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        let is_version = install::version_json_in_dir(&p).is_some();
                        dirs.push((name, p, is_version));
                    }
                }
            }
            Err(e) => {
                return HttpResponse::json(&json!({ "ok": false, "error": format!("无法读取 {}: {e}", path.display()) }));
            }
        }
        dirs.sort_by(|a, b| a.0.cmp(&b.0));
        let total = dirs.len();
        let truncated = total > MAX_DIRS;
        dirs.truncate(MAX_DIRS);
        let versions_dir_like = dirs.iter().any(|(_, _, v)| *v);
        let kind = json!({
            "minecraftRoot": path.join("versions").is_dir(),
            "versionFolder": install::version_json_in_dir(&path).is_some(),
            "versionsDir": versions_dir_like,
        });
        let parent = path.parent().and_then(|p| p.to_str()).map(str::to_string);
        let items: Vec<Value> = dirs
            .iter()
            .map(|(name, p, is_version)| json!({ "name": name, "path": p.display().to_string(), "isVersion": is_version }))
            .collect();
        HttpResponse::json(&json!({
            "ok": true,
            "path": path.display().to_string(),
            "parent": parent,
            "totalDirs": total,
            "truncated": truncated,
            "kind": kind,
            "dirs": items,
        }))
    }

    fn api_install(&self, body: &str) -> HttpResponse {
        let doc: Value = match serde_json::from_str(body) {
            Ok(v) => v,
            Err(e) => {
                return HttpResponse::json(&json!({ "ok": false, "error": format!("请求不是合法 JSON: {e}") }));
            }
        };
        let Some(path) = doc.get("path").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
            return HttpResponse::json(&json!({ "ok": false, "error": "缺少 path（游戏目录或版本文件夹）" }));
        };
        let mut req = InstallRequest::new(path.trim());
        req.version = doc.get("version").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty());
        req.new_id = doc.get("newId").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty());
        if let Some(v) = doc.get("loaderVersion").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
            req.loader_version = v.trim().to_string();
        } else {
            req.loader_version = self.loader_version.clone();
        }
        req.loader_jar = doc
            .get("loaderJar")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        req.profile = doc.get("profile").and_then(Value::as_bool).unwrap_or(true);
        req.force = doc.get("force").and_then(Value::as_bool).unwrap_or(false);
        req.dry_run = doc.get("dryRun").and_then(Value::as_bool).unwrap_or(false);

        match install::install(&req) {
            Ok(report) => HttpResponse::json(&json!({ "ok": true, "report": report_json(&report) })),
            Err(e) => HttpResponse::json(&json!({ "ok": false, "error": e.to_string() })),
        }
    }
}

fn version_json(v: &VersionSummary) -> Value {
    json!({
        "id": v.id,
        "dir": v.dir.display().to_string(),
        "jsonPath": v.json_path.display().to_string(),
        "mainClass": v.main_class,
        "hasJar": v.has_jar,
        "inheritsFrom": v.inherits_from,
        "injected": v.is_loader_injected(),
    })
}

fn state_json(info: &InspectedPath, loader_version: &str) -> Value {
    json!({
        "ok": true,
        "loaderVersion": loader_version,
        "path": info.path.display().to_string(),
        "versionsDir": info.versions_dir.display().to_string(),
        "minecraftRoot": info.minecraft_root.as_ref().map(|p| p.display().to_string()),
        "directVersion": info.direct_version.as_ref().map(version_json),
        "versions": info.versions.iter().map(version_json).collect::<Vec<_>>(),
    })
}

fn report_json(r: &install::InstallReport) -> Value {
    json!({
        "originalVersion": r.original_version,
        "originalDir": r.original_dir.display().to_string(),
        "newVersionId": r.new_version_id,
        "newDir": r.new_dir.display().to_string(),
        "copiedFiles": r.copied_files,
        "renamedJar": r.renamed_jar.as_ref().map(|(a, b)| json!([a, b])),
        "injected": r.injected,
        "libraryJar": r.library_jar.as_ref().map(|p| p.display().to_string()),
        "profileUpdated": r.profile_updated.as_ref().map(|p| p.display().to_string()),
        "warnings": r.warnings,
        "dryRun": r.dry_run,
    })
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// URL 百分号解码（query 里的 `+` 视作空格）。
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push(h * 16 + l);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn split_target(target: &str) -> (String, HashMap<String, String>) {
    let (path, query_str) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    let mut query = HashMap::new();
    for pair in query_str.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        query.insert(percent_decode(k), percent_decode(v));
    }
    (percent_decode(path), query)
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<(String, String, String)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if find_subsequence(&buf, b"\r\n\r\n").is_some() || buf.len() > 128 * 1024 {
            break;
        }
    }
    let header_end = find_subsequence(&buf, b"\r\n\r\n").map(|i| i + 4).unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }
    content_len = content_len.min(8 * 1024 * 1024);
    let mut body = buf[header_end.min(buf.len())..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    if body.len() > content_len {
        body.truncate(content_len);
    }
    Ok((method, target, String::from_utf8_lossy(&body).into_owned()))
}

fn handle_connection(mut stream: TcpStream, router: Router) {
    let (method, target, body) = match read_request(&mut stream) {
        Ok(v) => v,
        Err(_) => return,
    };
    let resp = router.handle(&method, &target, &body);
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        resp.status,
        resp.reason(),
        resp.content_type,
        resp.body.as_bytes().len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(resp.body.as_bytes());
    let _ = stream.flush();
}

#[derive(Clone, Debug)]
pub struct ServeOptions {
    /// 监听地址，默认 `127.0.0.1`（只允许本机访问）。
    pub host: String,
    /// 端口，`0` 表示自动挑一个空闲端口。
    pub port: u16,
    pub loader_version: String,
    /// 启动后默认打开这个路径（仅用于预填提示，不影响服务端状态）。
    pub initial_path: Option<PathBuf>,
    /// 是否尝试自动打开系统浏览器（失败忽略）。
    pub open_browser: bool,
}

impl ServeOptions {
    pub fn new(loader_version: impl Into<String>) -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 7878,
            loader_version: loader_version.into(),
            initial_path: None,
            open_browser: true,
        }
    }
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// 启动本地 GUI 服务（阻塞）。返回监听 URL 之前会往 stdout 打印一行 `listening on http://host:port`。
pub fn serve(opts: ServeOptions) -> Result<(), String> {
    let listener = TcpListener::bind((opts.host.as_str(), opts.port))
        .map_err(|e| format!("无法监听 {}:{}: {e}", opts.host, opts.port))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let display_host = if opts.host == "0.0.0.0" || opts.host == "::" { "127.0.0.1" } else { opts.host.as_str() };
    let mut url = format!("http://{display_host}:{}", addr.port());
    if let Some(p) = &opts.initial_path {
        url.push_str("/?path=");
        // 只做最小转义
        for b in p.display().to_string().bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => url.push(b as char),
                other => url.push_str(&format!("%{other:02X}")),
            }
        }
    }
    println!("horizon-loader GUI listening on {url}");
    let _ = std::io::stdout().flush();
    if opts.open_browser {
        open_in_browser(&url);
    }
    let router = Arc::new(Router::new(opts.loader_version));
    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let router = router.clone();
                thread::spawn(move || handle_connection(stream, (*router).clone()));
            }
            Err(e) => eprintln!("connection error: {e}"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmpdir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("horizon-loader-gui-{tag}-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_mc(tag: &str) -> PathBuf {
        let root = tmpdir(tag);
        let dir = root.join("versions/1.21.1");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("1.21.1.json"), r#"{"id":"1.21.1","mainClass":"net.minecraft.client.main.Main","libraries":[]}"#).unwrap();
        fs::write(dir.join("1.21.1.jar"), b"jar").unwrap();
        fs::write(root.join("launcher_profiles.json"), r#"{"profiles":{},"selectedProfile":""}"#).unwrap();
        root
    }

    #[test]
    fn percent_decoding_and_split() {
        assert_eq!(percent_decode("a%20b%2Fc+d"), "a b/c d");
        let (p, q) = split_target("/api/state?path=%2Fhome%2Fme%20x&x=1");
        assert_eq!(p, "/api/state");
        assert_eq!(q.get("path").unwrap(), "/home/me x");
    }

    #[test]
    fn router_serves_index_info_state_and_fs() {
        let root = fake_mc("routes");
        let r = Router::new("0.1.0");

        let idx = r.handle("GET", "/", "");
        assert_eq!(idx.status, 200);
        assert!(idx.body.contains("Horizon"));
        assert!(idx.body.contains("安装"));

        let info: Value = serde_json::from_str(&r.handle("GET", "/api/info", "").body).unwrap();
        assert_eq!(info["loaderVersion"], "0.1.0");
        assert_eq!(info["mainClass"], install::LOADER_MAIN_CLASS);

        // path 未给 → 空结果
        let empty: Value = serde_json::from_str(&r.handle("GET", "/api/state", "").body).unwrap();
        assert_eq!(empty["ok"], true);
        assert_eq!(empty["versions"].as_array().unwrap().len(), 0);

        let state_url = format!("/api/state?path={}", root.display());
        let st: Value = serde_json::from_str(&r.handle("GET", &state_url, "").body).unwrap();
        assert_eq!(st["ok"], true, "{st}");
        assert_eq!(st["versions"].as_array().unwrap().len(), 1);
        assert_eq!(st["versions"][0]["id"], "1.21.1");
        assert_eq!(st["versions"][0]["injected"], false);
        assert_eq!(st["minecraftRoot"], root.display().to_string());

        let fs_url = format!("/api/fs?path={}", root.display());
        let fsj: Value = serde_json::from_str(&r.handle("GET", &fs_url, "").body).unwrap();
        assert_eq!(fsj["ok"], true);
        assert_eq!(fsj["kind"]["minecraftRoot"], true);
        assert_eq!(fsj["dirs"][0]["name"], "versions");
        assert_eq!(fsj["dirs"][0]["isVersion"], false);

        let ver_dir = root.join("versions/1.21.1");
        let fs_url2 = format!("/api/fs?path={}", ver_dir.display());
        let fsj2: Value = serde_json::from_str(&r.handle("GET", &fs_url2, "").body).unwrap();
        assert_eq!(fsj2["kind"]["versionFolder"], true);
    }

    #[test]
    fn router_install_preview_and_execute() {
        let root = fake_mc("install");
        let r = Router::new("0.1.0");

        let body = json!({ "path": root.display().to_string(), "version": "1.21.1", "dryRun": true }).to_string();
        let preview: Value = serde_json::from_str(&r.handle("POST", "/api/install", &body).body).unwrap();
        assert_eq!(preview["ok"], true, "{preview}");
        assert_eq!(preview["report"]["dryRun"], true);
        assert_eq!(preview["report"]["newVersionId"], "horizon-loader-0.1.0-1.21.1");
        assert!(!root.join("versions/horizon-loader-0.1.0-1.21.1").exists(), "dry-run must not write");

        let body = json!({ "path": root.display().to_string(), "version": "1.21.1" }).to_string();
        let done: Value = serde_json::from_str(&r.handle("POST", "/api/install", &body).body).unwrap();
        assert_eq!(done["ok"], true, "{done}");
        assert_eq!(done["report"]["renamedJar"][0], "1.21.1.jar");
        assert!(root.join("versions/horizon-loader-0.1.0-1.21.1/horizon-loader-0.1.0-1.21.1.json").is_file());

        // 状态里应能看到已注入标记
        let state_url = format!("/api/state?path={}", root.display());
        let st: Value = serde_json::from_str(&r.handle("GET", &state_url, "").body).unwrap();
        assert_eq!(st["versions"].as_array().unwrap().len(), 2);
        let injected: Vec<&str> = st["versions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["injected"] == true)
            .map(|v| v["id"].as_str().unwrap())
            .collect();
        assert_eq!(injected, vec!["horizon-loader-0.1.0-1.21.1"]);

        // 错误请求返回 ok:false + 可读错误
        let bad: Value = serde_json::from_str(&r.handle("POST", "/api/install", "not json").body).unwrap();
        assert_eq!(bad["ok"], false);

        // 重复安装（无 force）→ 可读错误
        let dup: Value = serde_json::from_str(&r.handle("POST", "/api/install", &body).body).unwrap();
        assert_eq!(dup["ok"], false);
        assert!(dup["error"].as_str().unwrap().contains("already exists"), "{dup}");
    }
}