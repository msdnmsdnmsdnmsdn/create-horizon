//! 版本安装（Fabric Installer 风格）集成测试：选择版本文件夹 → 复制一份 → 注入加载器。

use horizon_loader::install::{
    install, InstallError, InstallRequest, EMULATE_MAIN_ARG, LOADER_MAIN_CLASS,
};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_horizon-loader")
}

fn tmpdir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "horizon-loader-install-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn mc_version_json(id: &str, extra: &str) -> String {
    format!(
        r#"{{
  "id": "{id}",
  "type": "release",
  "mainClass": "net.minecraft.client.main.Main",
  "libraries": [{{"name": "com.mojang:brigadier:1.0.18"}}],
  "arguments": {{"game": ["--username", "${{auth_player_name}}"], "jvm": ["-Xmx2G"]}}
  {extra}
}}"#
    )
}

/// 造一个假的 .minecraft：versions/1.21.1 与 versions/1.20.1 + launcher_profiles.json
fn fake_minecraft(tag: &str) -> PathBuf {
    let root = tmpdir(tag);
    for (id, extra) in [
        ("1.21.1", ""),
        ("1.20.1", ",\n  \"inheritsFrom\": \"1.19.4\"\n"),
    ] {
        let dir = root.join("versions").join(id);
        fs::create_dir_all(dir.join("natives")).unwrap();
        fs::write(dir.join(format!("{id}.json")), mc_version_json(id, extra)).unwrap();
        fs::write(dir.join(format!("{id}.jar")), format!("PK-fake-{id}")).unwrap();
        fs::write(dir.join("natives").join("liblwjgl.so"), b"native").unwrap();
    }
    fs::write(
        root.join("launcher_profiles.json"),
        r#"{"profiles":{"1.21.1":{"name":"Latest release","type":"latest-release","lastVersionId":"1.21.1"}},"selectedProfile":"1.21.1"}"#,
    )
    .unwrap();
    root
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn install_from_version_folder_copies_and_injects() {
    let root = fake_minecraft("direct");
    let version_dir = root.join("versions/1.21.1");
    let original_json_before = fs::read_to_string(version_dir.join("1.21.1.json")).unwrap();

    let mut req = InstallRequest::new(&version_dir);
    req.loader_version = "0.1.0".into();
    let report = install(&req).unwrap();

    assert_eq!(report.original_version, "1.21.1");
    assert_eq!(report.new_version_id, "horizon-loader-0.1.0-1.21.1");
    assert_eq!(
        report.new_dir,
        root.join("versions/horizon-loader-0.1.0-1.21.1")
    );
    assert!(report.renamed_jar.is_some());
    assert_eq!(
        report.renamed_jar.as_ref().unwrap(),
        &(
            "1.21.1.jar".to_string(),
            "horizon-loader-0.1.0-1.21.1.jar".to_string()
        )
    );

    // 新文件夹：注入后的 json + 重命名的 jar + 复制的 natives；不含原 json
    let new_dir = &report.new_dir;
    assert!(new_dir.join("horizon-loader-0.1.0-1.21.1.json").is_file());
    assert!(new_dir.join("horizon-loader-0.1.0-1.21.1.jar").is_file());
    assert_eq!(
        fs::read(new_dir.join("horizon-loader-0.1.0-1.21.1.jar")).unwrap(),
        b"PK-fake-1.21.1".to_vec()
    );
    assert!(new_dir.join("natives/liblwjgl.so").is_file());
    assert!(!new_dir.join("1.21.1.json").exists());
    assert!(!new_dir.join("1.21.1.jar").exists());

    // 注入字段（Fabric installer 风格）
    let doc = read_json(&new_dir.join("horizon-loader-0.1.0-1.21.1.json"));
    assert_eq!(doc["id"], "horizon-loader-0.1.0-1.21.1");
    assert_eq!(doc["inheritsFrom"], "1.21.1");
    assert_eq!(doc["mainClass"], LOADER_MAIN_CLASS);
    assert_eq!(doc["libraries"].as_array().unwrap().len(), 1);
    assert_eq!(
        doc["libraries"][0]["name"],
        "org.horizon:horizon-loader:0.1.0"
    );
    let jvm = doc["arguments"]["jvm"].as_array().unwrap();
    assert!(jvm.iter().any(|v| v == "-Xmx2G"), "{jvm:?}");
    assert!(
        jvm.iter().any(|v| v == "-Dhorizon.loader.version=0.1.0"),
        "{jvm:?}"
    );
    assert!(jvm.iter().any(|v| v == EMULATE_MAIN_ARG), "{jvm:?}");
    assert_eq!(doc["arguments"]["game"].as_array().unwrap().len(), 2);
    assert_eq!(doc["horizonLoader"]["loaderVersion"], "0.1.0");
    assert_eq!(
        doc["horizonLoader"]["originalMainClass"],
        "net.minecraft.client.main.Main"
    );
    assert!(doc["time"].as_str().unwrap().ends_with('Z'));
    assert_eq!(doc["type"], "release");

    // 原版本文件夹不动
    assert_eq!(
        fs::read_to_string(version_dir.join("1.21.1.json")).unwrap(),
        original_json_before
    );
    assert!(version_dir.join("1.21.1.jar").is_file());

    // launcher_profiles.json 新增启动配置，保留原配置与 selectedProfile
    let profiles = read_json(&root.join("launcher_profiles.json"));
    assert_eq!(profiles["selectedProfile"], "1.21.1");
    assert_eq!(profiles["profiles"]["1.21.1"]["name"], "Latest release");
    let entry = &profiles["profiles"]["horizon-loader-0.1.0-1.21.1"];
    assert_eq!(entry["name"], "horizon-loader-0.1.0-1.21.1");
    assert_eq!(entry["type"], "custom");
    assert_eq!(entry["lastVersionId"], "horizon-loader-0.1.0-1.21.1");
    assert_eq!(entry["horizonLoaderVersion"], "0.1.0");
    assert!(entry["created"].as_str().unwrap().ends_with('Z'));
    assert!(entry["lastUsed"].as_str().unwrap().ends_with('Z'));
    assert_eq!(
        report.profile_updated.as_deref(),
        Some(root.join("launcher_profiles.json").as_path())
    );
}

#[test]
fn install_from_minecraft_root_needs_version_and_reports_available() {
    let root = fake_minecraft("root");
    // 没选版本 → 返回可选列表
    let err = install(&InstallRequest::new(&root)).unwrap_err();
    match &err {
        InstallError::VersionNotSelected { available, .. } => {
            assert!(available.contains(&"1.21.1".to_string()), "{available:?}");
            assert!(available.contains(&"1.20.1".to_string()), "{available:?}");
        }
        other => panic!("unexpected error: {other}"),
    }
    // 选不存在的版本 → VersionNotFound + 可选列表
    let mut req = InstallRequest::new(&root);
    req.version = Some("1.99".into());
    match install(&req).unwrap_err() {
        InstallError::VersionNotFound { available, .. } => {
            assert!(available.contains(&"1.21.1".to_string()));
        }
        other => panic!("unexpected error: {other}"),
    }
    // 选中 1.20.1（原 json 自带 inheritsFrom 1.19.4）→ 新 json 的 inheritsFrom 指向 1.20.1
    let mut req = InstallRequest::new(&root);
    req.version = Some("1.20.1".into());
    req.loader_version = "0.1.0".into();
    req.new_id = Some("my-custom-name".into());
    let report = install(&req).unwrap();
    assert_eq!(report.new_version_id, "my-custom-name");
    let doc = read_json(&report.new_dir.join("my-custom-name.json"));
    assert_eq!(doc["inheritsFrom"], "1.20.1");
    assert_eq!(doc["horizonLoader"]["inheritsFrom"], "1.20.1");
    assert_eq!(
        doc["horizonLoader"]["originalMainClass"],
        "net.minecraft.client.main.Main"
    );
    assert!(report.new_dir.join("my-custom-name.jar").is_file());
}

#[test]
fn target_exists_force_dry_run_and_profile_toggle() {
    let root = fake_minecraft("force");
    let mut req = InstallRequest::new(&root);
    req.version = Some("1.21.1".into());
    req.loader_version = "0.1.0".into();
    let report = install(&req).unwrap();
    let marker = report.new_dir.join("broken-marker.txt");
    fs::write(&marker, "leftover").unwrap();

    // 再次安装 → 目标已存在
    let err = install(&req).unwrap_err();
    assert!(matches!(err, InstallError::TargetExists(_)), "{err}");

    // dry-run：不会清理/写入
    let mut dry = req.clone();
    dry.force = true;
    dry.dry_run = true;
    let dry_report = install(&dry).unwrap();
    assert!(dry_report.dry_run);
    assert!(marker.exists(), "dry-run must not touch target");
    assert!(dry_report.copied_files.iter().any(|f| f.ends_with(".json")));

    // force：覆盖掉旧目录内容
    let mut forced = req.clone();
    forced.force = true;
    install(&forced).unwrap();
    assert!(!marker.exists(), "force should replace target folder");
    assert!(report
        .new_dir
        .join("horizon-loader-0.1.0-1.21.1.json")
        .is_file());
}

#[test]
fn loader_jar_is_placed_in_libraries_and_profile_can_be_disabled() {
    let root = fake_minecraft("libjar");
    let loader_jar = root.join("horizon-loader.jar");
    fs::write(&loader_jar, b"LOADER-BYTES").unwrap();
    let profiles_before = fs::read_to_string(root.join("launcher_profiles.json")).unwrap();

    let mut req = InstallRequest::new(&root);
    req.version = Some("1.21.1".into());
    req.loader_version = "0.1.0".into();
    req.loader_jar = Some(loader_jar);
    req.profile = false;
    let report = install(&req).unwrap();

    let expected = root.join("libraries/org/horizon/horizon-loader/0.1.0/horizon-loader-0.1.0.jar");
    assert_eq!(report.library_jar.as_deref(), Some(expected.as_path()));
    assert_eq!(fs::read(&expected).unwrap(), b"LOADER-BYTES".to_vec());
    assert!(report.profile_updated.is_none());
    assert_eq!(
        fs::read_to_string(root.join("launcher_profiles.json")).unwrap(),
        profiles_before
    );

    // loader jar 不存在 → 报错且不落盘
    let mut bad = InstallRequest::new(&root);
    bad.version = Some("1.21.1".into());
    bad.new_id = Some("should-not-exist".into());
    bad.loader_jar = Some(root.join("nope.jar"));
    assert!(matches!(
        install(&bad).unwrap_err(),
        InstallError::LoaderJarMissing(_)
    ));
    assert!(!root.join("versions/should-not-exist").exists());
}

#[test]
fn cli_versions_and_install_commands() {
    let root = fake_minecraft("cli");
    let out = Command::new(bin())
        .args(["versions", root.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{text}");
    assert!(text.contains("1.21.1"), "{text}");
    assert!(text.contains("1.20.1"), "{text}");

    let out = Command::new(bin())
        .args([
            "install",
            root.to_str().unwrap(),
            "--version",
            "1.21.1",
            "--loader-version",
            "0.1.0",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "stdout: {text} stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("selected version: 1.21.1"), "{text}");
    assert!(
        text.contains("new version id: horizon-loader-0.1.0-1.21.1"),
        "{text}"
    );
    assert!(
        text.contains("renamed jar: 1.21.1.jar -> horizon-loader-0.1.0-1.21.1.jar"),
        "{text}"
    );
    assert!(text.contains("injected: "), "{text}");
    assert!(text.contains("install ok"), "{text}");
    assert!(root
        .join("versions/horizon-loader-0.1.0-1.21.1/horizon-loader-0.1.0-1.21.1.json")
        .is_file());

    // 重复安装不带 --force → 失败
    let out = Command::new(bin())
        .args([
            "install",
            root.to_str().unwrap(),
            "--version",
            "1.21.1",
            "--loader-version",
            "0.1.0",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(stderr.contains("already exists"), "{stderr}");
}
