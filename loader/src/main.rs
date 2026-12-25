//! CLI：
//! - `horizon-loader check <mods-dir> [--engine <version>]`：打印发现的模组、依赖解析结果与加载顺序
//!   （不执行入口代码）；目录里有 `mods.list.json` 时被禁用的模组不参与解析。
//! - `horizon-loader modlist <mods-dir> list`：列出模组与启用/禁用状态。
//! - `horizon-loader modlist <mods-dir> enable <id>` / `disable <id>`：改写 `mods.list.json`。

use horizon_loader::config::set_path;
use horizon_loader::{discover, resolve, ConfigStore, ModList, Side, Version};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!("usage: horizon-loader check <mods-dir> [--engine <version>] [--side client|server]");
    eprintln!("       horizon-loader modlist <mods-dir> list");
    eprintln!("       horizon-loader modlist <mods-dir> enable|disable <id>");
    eprintln!("       horizon-loader config <mods-dir> list");
    eprintln!("       horizon-loader config <mods-dir> show <id>");
    eprintln!("       horizon-loader config <mods-dir> set <id> <key[.subkey]> <json-value>");
    ExitCode::from(2)
}

fn cmd_check(args: &[String]) -> ExitCode {
    let Some(dir) = args.get(1) else {
        return usage();
    };
    let dir = PathBuf::from(dir);
    let engine = args
        .iter()
        .position(|a| a == "--engine")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| Version::parse(s).ok());

    let mods = match discover(&dir) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("discover error: {e}");
            return ExitCode::from(1);
        }
    };
    let list = match ModList::load(&dir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("modlist error: {e}");
            return ExitCode::from(1);
        }
    };
    println!("discovered {} mod(s) in {}", mods.len(), dir.display());
    for m in &mods {
        let state = if list.is_enabled(&m.manifest.id) {
            ""
        } else {
            " [disabled]"
        };
        println!(
            "  - {} {} ({}){state}",
            m.manifest.id,
            m.manifest.version,
            m.manifest_path.display()
        );
    }
    let side = args
        .iter()
        .position(|a| a == "--side")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str);
    let side = match side {
        None => None,
        Some(text) => match Side::parse(text) {
            Some(s) => Some(s),
            None => {
                eprintln!("unknown side: {text} (expected client or server)");
                return ExitCode::from(2);
            }
        },
    };
    let mods: Vec<_> = mods
        .into_iter()
        .filter(|m| list.is_enabled(&m.manifest.id))
        .filter(|m| side.map_or(true, |s| m.manifest.supports_side(s)))
        .collect();
    let sources: BTreeMap<String, String> = mods
        .iter()
        .map(|m| (m.manifest.id.clone(), m.manifest_path.display().to_string()))
        .collect();
    let manifests: Vec<_> = mods.iter().map(|m| m.manifest.clone()).collect();
    match resolve(&manifests, engine.as_ref(), &sources) {
        Ok(plan) => {
            for w in &plan.warnings {
                println!("warning: {w}");
            }
            println!("load order:");
            for (i, id) in plan.order.iter().enumerate() {
                println!("  {}. {id}", i + 1);
            }
            ExitCode::SUCCESS
        }
        Err(errors) => {
            for e in &errors {
                println!("error: {e}");
            }
            ExitCode::from(1)
        }
    }
}

fn cmd_modlist(args: &[String]) -> ExitCode {
    let Some(dir) = args.get(1) else {
        return usage();
    };
    let dir = Path::new(dir);
    let mut list = match ModList::load(dir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("modlist error: {e}");
            return ExitCode::from(1);
        }
    };
    match args.get(2).map(String::as_str) {
        Some("list") | None => {
            let mods = match discover(dir) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("discover error: {e}");
                    return ExitCode::from(1);
                }
            };
            for m in &mods {
                let state = if list.is_enabled(&m.manifest.id) {
                    "enabled"
                } else {
                    "disabled"
                };
                println!("{} {} {state}", m.manifest.id, m.manifest.version);
            }
            // 清单里提到但目录里没有的 id 也列出来，方便发现拼写错误
            for id in list.enabled.iter().chain(list.disabled.iter()) {
                if !mods.iter().any(|m| &m.manifest.id == id) {
                    println!("{id} ? missing");
                }
            }
            ExitCode::SUCCESS
        }
        Some(op @ ("enable" | "disable")) => {
            let Some(id) = args.get(3) else {
                return usage();
            };
            let mods = match discover(dir) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("discover error: {e}");
                    return ExitCode::from(1);
                }
            };
            if !mods.iter().any(|m| &m.manifest.id == id) {
                eprintln!("no such mod in {}: {id}", dir.display());
                return ExitCode::from(1);
            }
            list.set_enabled(id, op == "enable");
            if let Err(e) = list.save(dir) {
                eprintln!("save error: {e}");
                return ExitCode::from(1);
            }
            println!("{id} {}", if op == "enable" { "enabled" } else { "disabled" });
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown modlist command: {other}");
            usage()
        }
    }
}

fn cmd_config(args: &[String]) -> ExitCode {
    let Some(dir) = args.get(1) else {
        return usage();
    };
    let dir = Path::new(dir);
    let mut store = ConfigStore::new(dir);
    match args.get(2).map(String::as_str) {
        Some("list") | None => {
            let config_dir = store.dir().to_path_buf();
            let mut names: Vec<String> = Vec::new();
            if let Ok(entries) = std::fs::read_dir(&config_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|e| e == "json") {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            names.push(stem.to_string());
                        }
                    }
                }
            }
            names.sort();
            for name in names {
                println!("{name}");
            }
            ExitCode::SUCCESS
        }
        Some("show") => {
            let Some(id) = args.get(3) else {
                return usage();
            };
            match store.load(id) {
                Ok(Some(value)) => {
                    println!("{}", serde_json::to_string_pretty(value).unwrap_or_default());
                    ExitCode::SUCCESS
                }
                Ok(None) => {
                    eprintln!("no config for {id} ({} not found)", store.path_for(id).display());
                    ExitCode::from(1)
                }
                Err(e) => {
                    eprintln!("config error: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Some("set") => {
            let (Some(id), Some(key), Some(raw)) = (args.get(3), args.get(4), args.get(5)) else {
                return usage();
            };
            let mods = match discover(dir) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("discover error: {e}");
                    return ExitCode::from(1);
                }
            };
            if !mods.iter().any(|m| &m.manifest.id == id) {
                eprintln!("no such mod in {}: {id}", dir.display());
                return ExitCode::from(1);
            }
            let value: serde_json::Value = match serde_json::from_str(raw) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("value is not valid JSON: {e}");
                    return ExitCode::from(1);
                }
            };
            let mut current = match store.load(id) {
                Ok(Some(v)) => v.clone(),
                Ok(None) => serde_json::Value::Object(serde_json::Map::new()),
                Err(e) => {
                    eprintln!("config error: {e}");
                    return ExitCode::from(1);
                }
            };
            if let Err(e) = set_path(&mut current, key, value) {
                eprintln!("set error: {e}");
                return ExitCode::from(1);
            }
            if let Err(e) = store.set(id, current) {
                eprintln!("save error: {e}");
                return ExitCode::from(1);
            }
            println!("{id}: {key} updated");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown config command: {other}");
            usage()
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => cmd_check(&args),
        Some("modlist") => cmd_modlist(&args),
        Some("config") => cmd_config(&args),
        _ => usage(),
    }
}