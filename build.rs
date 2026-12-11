//! 把 `assets/app.ico` 编进 exe：资源管理器、任务栏和 Alt+Tab 里看到的就是它。

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let assets = manifest.join("assets");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));

    // 优先用 Windows SDK 的 rc.exe（MSVC 工具链的标准选择）；没有再用 MinGW 的 windres。
    if let Some(rc) = find_rc() {
        let res = out.join("app.res");
        let ok = Command::new(rc)
            .current_dir(&assets)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res)
            .arg("app.rc")
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg={}", res.display());
            return;
        }
    }

    let obj = out.join("app_res.o");
    let ok = Command::new("windres")
        .current_dir(&assets)
        .args(["-O", "coff", "-i", "app.rc", "-o"])
        .arg(&obj)
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-arg={}", obj.display());
    } else {
        println!("cargo:warning=没找到 rc.exe 或 windres，exe 将没有图标");
    }
}

/// 在 Windows Kits 里找最新版本的 x64 rc.exe。
fn find_rc() -> Option<PathBuf> {
    if let Ok(rc) = std::env::var("RC") {
        return Some(PathBuf::from(rc));
    }
    let kits = Path::new(&std::env::var("ProgramFiles(x86)").ok()?).join("Windows Kits/10/bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(kits)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    versions.sort();
    versions.reverse();
    for version in versions {
        for arch in ["x64", "x86"] {
            let rc = version.join(arch).join("rc.exe");
            if rc.is_file() {
                return Some(rc);
            }
        }
    }
    None
}
