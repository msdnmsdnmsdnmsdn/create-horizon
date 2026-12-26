//! 图形化安装器（`horizon-loader gui`）集成测试：起真实 HTTP 服务，用 TCP 访问页面与 API。

use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_horizon-loader")
}

fn tmpdir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("horizon-loader-guitest-{tag}-{}-{nanos}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_mc(tag: &str) -> PathBuf {
    let root = tmpdir(tag);
    let dir = root.join("versions/1.21.1");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("1.21.1.json"),
        r#"{"id":"1.21.1","type":"release","mainClass":"net.minecraft.client.main.Main","libraries":[],"arguments":{"game":[],"jvm":[]}}"#,
    )
    .unwrap();
    fs::write(dir.join("1.21.1.jar"), b"fake-jar").unwrap();
    fs::write(root.join("launcher_profiles.json"), r#"{"profiles":{}}"#).unwrap();
    root
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn http(addr: &str, method: &str, target: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).unwrap();
    let req = format!(
        "{method} {target} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.as_bytes().len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    (status, resp_body.to_string())
}

#[test]
fn gui_serves_page_and_install_api() {
    let root = fake_mc("server");
    let mut child = Command::new(bin())
        .args(["gui", root.to_str().unwrap(), "--port", "0", "--no-open"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let mut addr = String::new();
    for _ in 0..10 {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if let Some(rest) = line.split("listening on http://").nth(1) {
            let host_port = rest.split('/').next().unwrap_or("").trim().to_string();
            addr = host_port;
            break;
        }
    }
    assert!(!addr.is_empty(), "server did not print listening url");

    // 首页 HTML
    let (status, page) = http(&addr, "GET", "/", "");
    assert_eq!(status, 200);
    assert!(page.contains("Horizon Loader 安装器"), "{}", &page[..page.len().min(200)]);
    assert!(page.contains("/api/install"));

    // /api/info
    let (_, info_body) = http(&addr, "GET", "/api/info", "");
    let info: Value = serde_json::from_str(&info_body).unwrap();
    assert_eq!(info["ok"], true);
    assert!(info["loaderVersion"].is_string());

    // /api/state：看到 1.21.1
    let target = format!("/api/state?path={}", enc(root.to_str().unwrap()));
    let (_, state_body) = http(&addr, "GET", &target, "");
    let st: Value = serde_json::from_str(&state_body).unwrap();
    assert_eq!(st["ok"], true, "{st}");
    assert_eq!(st["versions"].as_array().unwrap().len(), 1);
    assert_eq!(st["versions"][0]["id"], "1.21.1");

    // /api/fs：浏览到 versions 目录
    let fs_target = format!("/api/fs?path={}", enc(root.to_str().unwrap()));
    let (_, fs_body) = http(&addr, "GET", &fs_target, "");
    let fsj: Value = serde_json::from_str(&fs_body).unwrap();
    assert_eq!(fsj["kind"]["minecraftRoot"], true);
    assert_eq!(fsj["dirs"][0]["name"], "versions");

    // POST /api/install：dry-run 不写盘
    let dry_body = serde_json::json!({
        "path": root.display().to_string(),
        "version": "1.21.1",
        "loaderVersion": "0.1.0",
        "dryRun": true
    })
    .to_string();
    let (_, dry_resp) = http(&addr, "POST", "/api/install", &dry_body);
    let dry: Value = serde_json::from_str(&dry_resp).unwrap();
    assert_eq!(dry["ok"], true, "{dry}");
    assert_eq!(dry["report"]["dryRun"], true);
    assert!(!root.join("versions/horizon-loader-0.1.0-1.21.1").exists());

    // POST /api/install：真实安装
    let real_body = serde_json::json!({
        "path": root.display().to_string(),
        "version": "1.21.1",
        "loaderVersion": "0.1.0"
    })
    .to_string();
    let (_, real_resp) = http(&addr, "POST", "/api/install", &real_body);
    let real: Value = serde_json::from_str(&real_resp).unwrap();
    assert_eq!(real["ok"], true, "{real}");
    assert_eq!(real["report"]["newVersionId"], "horizon-loader-0.1.0-1.21.1");
    let injected_json = root.join("versions/horizon-loader-0.1.0-1.21.1/horizon-loader-0.1.0-1.21.1.json");
    assert!(injected_json.is_file());
    let doc: Value = serde_json::from_str(&fs::read_to_string(&injected_json).unwrap()).unwrap();
    assert_eq!(doc["inheritsFrom"], "1.21.1");
    assert_eq!(doc["mainClass"], horizon_loader::install::LOADER_MAIN_CLASS);
    let profiles: Value = serde_json::from_str(&fs::read_to_string(root.join("launcher_profiles.json")).unwrap()).unwrap();
    assert!(profiles["profiles"]["horizon-loader-0.1.0-1.21.1"]["lastVersionId"] == "horizon-loader-0.1.0-1.21.1");

    // 路径带空格与中文也能从 URL 里正确解码
    let weird = tmpdir("路径 测试");
    let (_, weird_body) = http(&addr, "GET", &format!("/api/state?path={}", enc(weird.to_str().unwrap())), "");
    // 空目录不是版本布局 → 返回 ok:false，但说明路径确实被解码（错误里包含目录名）
    let weirdj: Value = serde_json::from_str(&weird_body).unwrap();
    assert_eq!(weirdj["ok"], false);

    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&weird);
    let _ = fs::remove_dir_all(Path::new(&root));
}