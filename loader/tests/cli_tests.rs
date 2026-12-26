//! CLI 集成测试：直接跑 `horizon-loader` 二进制，验证 check / modlist 子命令与 mods.list.json 生效。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_horizon-loader")
}

fn tmpdir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("horizon-loader-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn setup_two_mods(name: &str) -> PathBuf {
    let dir = tmpdir(name);
    fs::create_dir_all(dir.join("a")).unwrap();
    fs::write(
        dir.join("a/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"alpha","version":"1.0.0","depends":{"beta":"^1.0.0"}}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("b")).unwrap();
    fs::write(
        dir.join("b/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"beta","version":"1.2.0"}"#,
    )
    .unwrap();
    dir
}

#[test]
fn check_prints_load_order_and_engine_errors() {
    let dir = setup_two_mods("check");
    let out = Command::new(bin())
        .args(["check", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "stdout: {text}");
    assert!(text.contains("discovered 2 mod(s)"), "stdout: {text}");
    let beta = text.find("1. beta").unwrap();
    let alpha = text.find("2. alpha").unwrap();
    assert!(beta < alpha, "beta must load before alpha: {text}");

    let out = Command::new(bin())
        .args(["check", dir.to_str().unwrap(), "--engine", "26.3.0"])
        .output()
        .unwrap();
    assert!(out.status.success());
}

#[test]
fn modlist_disable_excludes_mod_from_check() {
    let dir = setup_two_mods("modlist");
    let out = Command::new(bin())
        .args(["modlist", dir.to_str().unwrap(), "list"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success());
    assert!(text.contains("alpha 1.0.0 enabled"), "stdout: {text}");
    assert!(text.contains("beta 1.2.0 enabled"), "stdout: {text}");

    let out = Command::new(bin())
        .args(["modlist", dir.to_str().unwrap(), "disable", "beta"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let list = fs::read_to_string(dir.join("mods.list.json")).unwrap();
    assert!(list.contains("beta"), "mods.list.json: {list}");

    // beta 被禁用 -> alpha 的依赖缺失，check 应失败并点名 beta
    let out = Command::new(bin())
        .args(["check", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(!out.status.success(), "stdout: {text}");
    assert!(text.contains("alpha"), "stdout: {text}");
    assert!(text.contains("beta"), "stdout: {text}");
    assert!(text.contains("[disabled]"), "stdout: {text}");

    // 再启用回来 -> 恢复正常
    let out = Command::new(bin())
        .args(["modlist", dir.to_str().unwrap(), "enable", "beta"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let out = Command::new(bin())
        .args(["check", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());

    // 未知 id 必须报错且不写文件
    let out = Command::new(bin())
        .args(["modlist", dir.to_str().unwrap(), "disable", "nope"])
        .output()
        .unwrap();
    assert!(!out.status.success());
}
#[test]
fn config_cli_show_and_set() {
    let dir = tmpdir("configcli");
    fs::create_dir_all(dir.join("m")).unwrap();
    fs::write(
        dir.join("m/horizon.mod.json"),
        r#"{"schemaVersion":1,"id":"mymod","version":"1.0.0"}"#,
    )
    .unwrap();
    fs::write(dir.join("m/mods.list.json"), "not a manifest - ignored").unwrap();
    // 手动写一份配置再 set 嵌套键
    fs::create_dir_all(dir.join("config")).unwrap();
    fs::write(dir.join("config/mymod.json"), "{\"speed\": 32}\n").unwrap();

    let out = Command::new(bin())
        .args([
            "config",
            dir.to_str().unwrap(),
            "set",
            "mymod",
            "client.fov",
            "90",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = Command::new(bin())
        .args(["config", dir.to_str().unwrap(), "show", "mymod"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success());
    assert!(text.contains("\"speed\": 32"), "stdout: {text}");
    assert!(text.contains("\"fov\": 90"), "stdout: {text}");

    // 不存在的模组 / 非法 JSON 值都要报错
    let out = Command::new(bin())
        .args(["config", dir.to_str().unwrap(), "set", "ghost", "a", "1"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let out = Command::new(bin())
        .args([
            "config",
            dir.to_str().unwrap(),
            "set",
            "mymod",
            "a",
            "{not json",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());

    let out = Command::new(bin())
        .args(["config", dir.to_str().unwrap(), "list"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("mymod"));
}
