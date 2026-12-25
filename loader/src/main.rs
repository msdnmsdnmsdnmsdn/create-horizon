//! CLI：`horizon-loader check <mods-dir> [--engine <version>]`
//! 打印发现的模组、依赖解析结果与加载顺序（不执行入口代码）。

use horizon_loader::{discover, resolve, Version};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] != "check" {
        eprintln!("usage: horizon-loader check <mods-dir> [--engine <version>]");
        return ExitCode::from(2);
    }
    let dir = PathBuf::from(&args[1]);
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
    println!("discovered {} mod(s) in {}", mods.len(), dir.display());
    for m in &mods {
        println!(
            "  - {} {} ({})",
            m.manifest.id,
            m.manifest.version,
            m.manifest_path.display()
        );
    }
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
