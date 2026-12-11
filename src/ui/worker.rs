//! 后台线程：探测本机、获取版本列表、查询管理器版本、执行操作。
//!
//! 线程只往界面发消息，不直接碰界面状态；每条消息都会唤醒窗口重绘。

use std::fs;
use std::io::Read;
use std::sync::mpsc::Sender;

use cpui::Waker;
use flate2::read::GzDecoder;
use tar::Archive;

use crate::http;
use crate::lang::{self, Step};
use crate::model::{Action, Lang, LangState, ManagerRemote, Remote};
use crate::proc::{self, LineKind};

/// 取消任务时统一使用的失败原因。
pub const CANCELLED: &str = "任务已取消";

/// 后台线程发给界面的消息。
pub enum Msg {
    /// 一次本机探测的结果。
    Detected(Lang, u64, LangState),
    /// 可安装版本列表，以及数据源不完整时的警告。
    Remote(Lang, Vec<Remote>, Option<String>),
    /// 版本管理器自身的最新版本。
    Manager(Lang, Result<ManagerRemote, String>),
    /// 操作输出的一行。
    Log(LineKind, String),
    /// 操作结束：成功，或失败原因。
    Done(Outcome),
}

/// 一次操作的结果。
pub struct Outcome {
    pub action: Action,
    pub result: Result<(), String>,
}

/// 往界面发消息并唤醒它重绘。
#[derive(Clone)]
pub struct Notifier {
    tx: Sender<Msg>,
    waker: Waker,
}

impl Notifier {
    pub fn new(tx: Sender<Msg>, waker: Waker) -> Notifier {
        Notifier { tx, waker }
    }

    pub fn send(&self, msg: Msg) {
        if self.tx.send(msg).is_ok() {
            self.waker.wake();
        }
    }

    fn log(&self, kind: LineKind, line: impl Into<String>) {
        self.send(Msg::Log(kind, line.into()));
    }
}

/// 探测本机状态（只读）。`ticket` 是这次探测的编号，界面用它丢弃过期的结果。
pub fn detect(n: Notifier, lang: Lang, ticket: u64) {
    n.send(Msg::Detected(lang, ticket, lang::detect(lang)));
}

/// 获取可安装版本及发布日期。
pub fn remote(n: Notifier, lang: Lang) {
    let (list, warning) = lang::remote(lang);
    n.send(Msg::Remote(lang, list, warning));
}

/// 查询版本管理器自身的最新版本。
pub fn manager(n: Notifier, lang: Lang) {
    n.send(Msg::Manager(lang, lang::manager_remote(lang)));
}

/// 一次要执行的操作。
pub struct Task {
    pub action: Action,
    pub steps: Vec<Step>,
    /// 安装成功后是否接着切换（"安装并使用"）。
    pub follow_up: bool,
}

/// 执行操作，结束后把结果发回界面。本机状态由界面在收到结果后重新探测。
pub fn run(n: Notifier, task: Task, slot: proc::Slot) {
    let mut result = execute(&n, &task.steps, &slot);
    if result.is_ok() && task.follow_up {
        result = match lang::follow_up(&task.action) {
            Some(next) => {
                n.log(LineKind::Info, format!("接着执行：{}", lang::describe(&next)));
                execute(&n, &lang::steps(&next), &slot)
            }
            // Bun 的"换成此版本"本身就是替换并切换，没有后续步骤。
            None if task.action.lang() == Lang::Bun => Ok(()),
            None => Err("操作完成，但后续切换没有可执行的动作".to_string()),
        };
    }
    match &result {
        Ok(()) => n.log(LineKind::Info, format!("完成：{}", lang::describe(&task.action))),
        Err(e) => n.log(LineKind::Err, format!("失败：{e}")),
    }
    n.send(Msg::Done(Outcome {
        action: task.action,
        result,
    }));
}

pub(super) fn execute(n: &Notifier, steps: &[Step], slot: &proc::Slot) -> Result<(), String> {
    for step in steps {
        if proc::is_cancelled(slot) {
            return Err(CANCELLED.to_string());
        }
        match step {
            Step::Run(cmd) => {
                n.log(LineKind::Cmd, format!("$ {}", cmd.display()));
                let env: Vec<(&str, &str)> = cmd
                    .env
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.as_str()))
                    .collect();
                let sink = n.clone();
                let handle = proc::spawn_job(
                    &cmd.exe,
                    &cmd.args,
                    &env,
                    cmd.cwd.as_deref(),
                    slot.clone(),
                    move |kind, line| sink.log(kind, line),
                )?;
                let code = handle
                    .join()
                    .map_err(|_| "任务线程异常退出".to_string())??;
                if proc::is_cancelled(slot) {
                    return Err(CANCELLED.to_string());
                }
                if code != 0 {
                    return Err(format!("命令退出码 {code}"));
                }
            }
            Step::Remove(paths) => {
                for path in paths {
                    n.log(LineKind::Cmd, format!("删除 {}", path.display()));
                    proc::force_remove(path)?;
                }
            }
            Step::BunReplace { version } => {
                if proc::is_cancelled(slot) {
                    return Err(CANCELLED.to_string());
                }
                bun_replace(n, version)?;
            }
        }
    }
    Ok(())
}

/// 用 npm 镜像里对应版本的 bun.exe 替换本机的 bun.exe。
///
/// npm 平台包 `@oven/bun-windows-x64` 里就是官方二进制，镜像比 GitHub Releases 快得多。
fn bun_replace(n: &Notifier, version: &str) -> Result<(), String> {
    let url = format!(
        "https://registry.npmmirror.com/@oven/bun-windows-x64/-/bun-windows-x64-{version}.tgz"
    );
    n.log(LineKind::Cmd, format!("下载 {url}"));
    let bytes = http::get_bytes(&url)?;
    n.log(
        LineKind::Info,
        format!("下载完成：{:.1} MB", bytes.len() as f64 / 1_048_576.0),
    );
    let data = extract_bun_exe(&bytes)?;

    let Some(bun) = proc::which("bun") else {
        return Err("未找到 bun，请先安装".to_string());
    };
    let dir = bun
        .parent()
        .ok_or_else(|| format!("无法确定 {} 所在目录", bun.display()))?;
    let target = dir.join("bun.exe");
    let tmp = dir.join("bun.exe.new");
    fs::write(&tmp, &data).map_err(|e| format!("写入 {}：{e}", tmp.display()))?;

    // 保留一份旧文件，出问题时可以手动换回来。
    let backup = dir.join("bun.exe.outdated");
    if target.exists() {
        let _ = fs::remove_file(&backup);
        fs::rename(&target, &backup).map_err(|e| {
            format!("无法替换 {}（文件可能正在使用）：{e}", target.display())
        })?;
    }
    if let Err(e) = fs::rename(&tmp, &target) {
        if backup.exists() {
            let _ = fs::rename(&backup, &target);
        }
        return Err(format!("无法写入 {}：{e}", target.display()));
    }

    // bunx.exe 和 bun.exe 是同一个二进制的副本，一并更新。
    let bunx = dir.join("bunx.exe");
    if let Err(e) = fs::copy(&target, &bunx) {
        n.log(
            LineKind::Err,
            format!("bunx.exe 没有更新（不影响 bun）：{e}"),
        );
    }

    let shown = proc::output(&target.display().to_string(), &["--version"])
        .unwrap_or_else(|| version.to_string());
    n.log(
        LineKind::Info,
        format!("已替换 {}（bun --version：{shown}）", target.display()),
    );
    Ok(())
}

/// 从 npm 平台包的 .tgz 里取出 `package/bin/bun.exe`。
fn extract_bun_exe(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut archive = Archive::new(GzDecoder::new(bytes));
    let entries = archive
        .entries()
        .map_err(|e| format!("无法读取安装包：{e}"))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| format!("无法读取安装包：{e}"))?;
        let path = entry
            .path()
            .map_err(|e| format!("无法读取安装包：{e}"))?
            .to_string_lossy()
            .replace('\\', "/");
        if path.ends_with("bin/bun.exe") || path == "bun.exe" {
            let mut data = Vec::new();
            entry
                .read_to_end(&mut data)
                .map_err(|e| format!("无法读取 bun.exe：{e}"))?;
            if data.len() < 1_000_000 {
                return Err("安装包里的 bun.exe 不完整".to_string());
            }
            return Ok(data);
        }
    }
    Err("安装包里没有找到 bun.exe".to_string())
}
