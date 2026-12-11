//! local-dev：本机编程语言环境管理。
//!
//! 命令行：
//! - `local-dev`：打开图形界面
//! - `local-dev probe`：不开窗口，把本机探测结果打印出来
//! - `local-dev remote [rust|go|uv|nvm|bun]`：打印可安装版本及发布日期

// 图形界面是 GUI 程序：从资源管理器或桌面启动时不要弹出一个终端窗口。
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod http;
#[cfg(windows)]
mod instance;
mod lang;
mod model;
mod proc;
mod ui;
mod version;

use std::io::Write;

use model::Lang;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        // 命令行模式被 cmd / PowerShell 启动时，把输出接回它的终端。
        #[cfg(windows)]
        instance::attach_console();
    }
    match args.first().map(String::as_str) {
        Some("probe") => probe(),
        Some("remote") => remote(args.get(1).map(String::as_str)),
        Some("--help") | Some("-h") | Some("help") => usage(),
        Some(other) => {
            eprintln!("未知参数：{other}");
            usage();
            std::process::exit(2);
        }
        None => {
            // 同一时间只允许一个界面实例；再启动就只把已有的窗口提到前面。
            #[cfg(windows)]
            if !instance::acquire("local-dev") {
                return;
            }
            if let Err(e) = app::run() {
                eprintln!("local-dev：{e}");
                std::process::exit(1);
            }
        }
    }
}

fn usage() {
    println!("local-dev —— 本机编程语言环境管理（uv / nvm / rustup / go / bun）");
    println!();
    println!("用法：");
    println!("  local-dev                 打开图形界面");
    println!("  local-dev probe           不开窗口，打印本机探测结果");
    println!("  local-dev remote [环境]   打印可安装版本及发布日期（rust|go|uv|nvm|bun）");
}

fn probe() {
    let mut stdout = std::io::stdout();
    let handles: Vec<_> = Lang::ALL
        .into_iter()
        .map(|l| std::thread::spawn(move || (l, lang::detect(l))))
        .collect();
    for handle in handles {
        let (l, st) = handle.join().expect("探测线程异常退出");
        let _ = writeln!(stdout, "== {}（{}）==", l.name(), l.manager());
        if let Some(e) = &st.error {
            let _ = writeln!(stdout, "  错误：{e}");
            continue;
        }
        if !st.manager_found() {
            let _ = writeln!(stdout, "  管理器：未安装（不在 PATH 中）");
        } else {
            let _ = writeln!(
                stdout,
                "  管理器：{}  {}{}",
                st.manager_version.as_deref().unwrap_or("-"),
                st.manager_path.as_deref().unwrap_or(""),
                st.manager_via
                    .as_deref()
                    .map(|v| format!("  [{v}]"))
                    .unwrap_or_default()
            );
        }
        if let Some(cmd) = st.manager_update_text() {
            let _ = writeln!(stdout, "  更新方式：{cmd}");
        }
        let _ = writeln!(
            stdout,
            "  当前：{}  {}：{}",
            st.active.as_deref().unwrap_or("-"),
            st.default_label(),
            st.default_value().as_deref().unwrap_or("-")
        );
        if let Some(note) = &st.note {
            let _ = writeln!(stdout, "  备注：{note}");
        }
        for i in &st.installed {
            let _ = writeln!(
                stdout,
                "  {} {:<12} 发布 {}  安装 {}  {}{}",
                if i.active { "*" } else { " " },
                i.version,
                i.date.as_deref().unwrap_or("-"),
                i.installed_at.as_deref().unwrap_or("-"),
                i.key,
                i.note
                    .as_deref()
                    .map(|n| format!("  [{n}]"))
                    .unwrap_or_default()
            );
        }
    }
}

fn remote(which: Option<&str>) {
    let langs: Vec<Lang> = match which {
        None => Lang::ALL.to_vec(),
        Some(name) => match Lang::from_slug(name) {
            Some(l) => vec![l],
            None => {
                eprintln!("未知环境：{name}");
                std::process::exit(2);
            }
        },
    };
    let handles: Vec<_> = langs
        .into_iter()
        .map(|l| std::thread::spawn(move || (l, lang::remote(l))))
        .collect();
    for handle in handles {
        let (l, (list, warning)) = handle.join().expect("获取线程异常退出");
        println!("== {}：{} 个可安装版本 ==", l.name(), list.len());
        if let Some(w) = &warning {
            println!("  警告：{w}");
        }
        for r in list.iter().take(12) {
            println!(
                "  {:<22} {:<12} {}{}{}",
                r.title,
                r.date.as_deref().unwrap_or("-"),
                if r.channel.is_prerelease() { "[预发布] " } else { "" },
                r.note.as_deref().unwrap_or(""),
                if r.security { "  [安全更新]" } else { "" }
            );
        }
        if list.len() > 12 {
            println!("  …… 另有 {} 个", list.len() - 12);
        }
    }
}
