//! 运行外部命令：一次性捕获输出，或在后台线程里流式读取输出。

use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// 输出行的种类，界面据此着色。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    /// 正在执行的命令。
    Cmd,
    /// 命令的标准输出。
    Out,
    /// 命令的标准错误。
    Err,
    /// 本工具自己的提示。
    Info,
}

#[derive(Debug)]
pub struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// stdout 与 stderr 合并后的文本。
    pub fn text(&self) -> String {
        let mut s = self.stdout.trim_end().to_string();
        let err = self.stderr.trim_end();
        if !err.is_empty() {
            if !s.is_empty() {
                s.push('\n');
            }
            s.push_str(err);
        }
        s
    }
}

/// 一个任务槽：正在运行的子进程，以及是否已被取消。
pub struct Running {
    child: Option<Child>,
    cancelled: bool,
}

/// 任务槽的共享句柄：后台任务把子进程放进来，取消时杀掉它。
pub type Slot = Arc<Mutex<Running>>;

pub fn new_slot() -> Slot {
    Arc::new(Mutex::new(Running {
        child: None,
        cancelled: false,
    }))
}

/// 取消任务：之后不再启动新命令，正在运行的子进程被杀掉。返回是否杀掉了进程。
pub fn cancel(slot: &Slot) -> bool {
    let mut guard = slot.lock().unwrap();
    guard.cancelled = true;
    match guard.child.take() {
        Some(mut child) => {
            let _ = child.kill();
            true
        }
        None => false,
    }
}

/// 任务是否已被取消。
pub fn is_cancelled(slot: &Slot) -> bool {
    slot.lock().unwrap().cancelled
}

fn command<S: AsRef<OsStr>>(exe: &str, args: &[S]) -> Command {
    let mut c = Command::new(exe);
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // 不弹出控制台窗口。
        c.creation_flags(0x0800_0000);
    }
    c
}

/// 运行命令并等待结束，捕获全部输出。
pub fn run<S: AsRef<OsStr>>(exe: &str, args: &[S], env: &[(&str, &str)]) -> Result<Output, String> {
    let mut c = command(exe, args);
    for (k, v) in env {
        c.env(k, v);
    }
    let out = c
        .output()
        .map_err(|e| format!("无法运行 {exe}：{e}"))?;
    Ok(Output {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

/// 运行成功时返回去掉首尾空白的 stdout。
pub fn output(exe: &str, args: &[&str]) -> Option<String> {
    let out = run(exe, args, &[]).ok()?;
    out.ok().then(|| out.stdout.trim().to_string())
}

/// 启动命令，输出逐行交给 `sink`；返回的线程结束后给出退出码。
/// 子进程放进 `slot`，调用方可以随时用 [`cancel`] 杀掉它。
pub fn spawn_job<S: AsRef<OsStr>>(
    exe: &str,
    args: &[S],
    env: &[(&str, &str)],
    cwd: Option<&Path>,
    slot: Slot,
    sink: impl Fn(LineKind, String) + Send + Sync + 'static,
) -> Result<JoinHandle<Result<i32, String>>, String> {
    let mut c = command(exe, args);
    for (k, v) in env {
        c.env(k, v);
    }
    if let Some(dir) = cwd {
        c.current_dir(dir);
    }
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c
        .spawn()
        .map_err(|e| format!("无法运行 {exe}：{e}"))?;
    let stdout = child.stdout.take().ok_or("无法读取标准输出")?;
    let stderr = child.stderr.take().ok_or("无法读取标准错误")?;
    {
        let mut guard = slot.lock().unwrap();
        if guard.cancelled {
            let _ = child.kill();
            return Err("任务已取消".to_string());
        }
        guard.child = Some(child);
    }

    let sink = Arc::new(sink);
    let out_sink = Arc::clone(&sink);
    let out_thread = thread::spawn(move || pump(stdout, LineKind::Out, out_sink));
    let err_thread = thread::spawn(move || pump(stderr, LineKind::Err, sink));

    Ok(thread::spawn(move || {
        let status = loop {
            {
                let mut guard = slot.lock().unwrap();
                match guard.child.as_mut() {
                    Some(child) => {
                        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                            break status;
                        }
                    }
                    None => return Err("任务已取消".to_string()),
                }
            }
            thread::sleep(Duration::from_millis(50));
        };
        slot.lock().unwrap().child = None;
        let _ = out_thread.join();
        let _ = err_thread.join();
        Ok(status.code().unwrap_or(-1))
    }))
}

fn pump<R: Read>(
    reader: R,
    kind: LineKind,
    sink: Arc<impl Fn(LineKind, String) + Send + Sync + 'static>,
) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    let mut last = String::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&buf);
        // 进度条用回车刷新同一行，按回车切开并去掉重复行。
        for part in text.split(['\n', '\r']) {
            let line = part.trim_end();
            if line.is_empty() || line == last {
                continue;
            }
            last = line.to_string();
            sink(kind, last.clone());
        }
    }
}

/// 在 PATH 里查找可执行文件。
pub fn which(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string());
    for dir in std::env::split_paths(&path) {
        for ext in exts.split(';').filter(|e| !e.is_empty()) {
            let candidate = dir.join(format!("{exe}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let plain = dir.join(exe);
        if plain.is_file() {
            return Some(plain);
        }
    }
    None
}

/// 用系统默认浏览器打开 URL。只在该帧里由用户点击触发。
pub fn open_url(url: &str) -> Result<(), String> {
    let mut c = Command::new("cmd");
    c.args(["/c", "start", "", url]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开浏览器：{e}"))
}

/// 打开配置文件所在目录。
///
/// 只传目录给资源管理器，不传文件本身：避免误触把配置文件当程序打开或改坏。
/// 文件还没创建时，退到最近一个存在的上级目录。
pub fn open_dir(file: &Path) -> Result<(), String> {
    let dir = nearest_existing_dir(file);
    let mut c = Command::new("explorer");
    c.arg(&dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开 {}：{e}", dir.display()))
}

/// 打开 Windows 的“环境变量”设置窗口（用户变量）。
///
/// 只打开系统自带的编辑窗口，不直接改注册表。
pub fn open_env_settings() -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut c = Command::new("rundll32.exe");
        c.arg("sysdm.cpl,EditEnvironmentVariables");
        c.spawn()
            .map(|_| ())
            .map_err(|e| format!("无法打开环境变量设置：{e}"))
    }
    #[cfg(not(windows))]
    {
        Err("当前系统不支持打开环境变量设置".to_string())
    }
}

fn nearest_existing_dir(path: &Path) -> PathBuf {
    let mut dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    while !dir.exists() {
        match dir.parent() {
            Some(parent) if parent != dir => dir = parent,
            _ => break,
        }
    }
    dir.to_path_buf()
}

/// 删除文件或目录；目录里的只读文件（Go 模块缓存会设只读）先去掉只读属性。
pub fn force_remove(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let meta = fs::metadata(path).map_err(|e| format!("{}：{e}", path.display()))?;
    if meta.is_dir() {
        make_writable(path);
        fs::remove_dir_all(path).map_err(|e| format!("{}：{e}", path.display()))
    } else {
        let mut perms = meta.permissions();
        perms.set_readonly(false);
        let _ = fs::set_permissions(path, perms);
        fs::remove_file(path).map_err(|e| format!("{}：{e}", path.display()))
    }
}

fn make_writable(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            make_writable(&path);
        } else {
            let mut perms = meta.permissions();
            perms.set_readonly(false);
            let _ = fs::set_permissions(&path, perms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_the_folder_instead_of_the_file() {
        let base = std::env::temp_dir().join(format!("local-dev-open-{}", std::process::id()));
        let file = base.join("config.toml");
        // 文件（连目录）都还不存在时，退到最近一个存在的上级目录。
        assert_eq!(nearest_existing_dir(&file), std::env::temp_dir());

        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(&file, "").unwrap();
        assert_eq!(nearest_existing_dir(&file), base);
        assert_eq!(nearest_existing_dir(&base), base);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
