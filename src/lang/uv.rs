//! Python：uv 管理。
//!
//! - 管理器：`uv --version`、`uv self update --dry-run`，以及 uv 的安装路径
//! - 本机：`uv python list --output-format json`
//! - 全局 pin：`%APPDATA%\uv\.python-version`
//! - 可安装版本：`uv python list --all-versions --only-downloads`
//! - 发布日期：python.org 的 FTP 目录时间

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::http;
use crate::model::{Channel, Installed, Lang, LangState, ManagerRemote, Remote, SourceInfo};
use crate::proc;
use crate::version;

use super::Fetched;

/// python.org 上有、但 uv 还没收录的版本：列出来，但装不了。
pub const NOT_IN_UV: &str = "uv 尚未收录，需先升级 uv";

const LATEST_URL: &str = "https://api.github.com/repos/astral-sh/uv/releases/latest";

/// 路径统一成小写、正斜杠，便于比较。
fn norm(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

fn uv_json(args: &[&str]) -> Result<Vec<Value>, String> {
    let out = proc::run("uv", args, &[])?;
    if !out.ok() {
        return Err(out.text());
    }
    serde_json::from_str(&out.stdout).map_err(|e| format!("无法解析 uv 的输出：{e}"))
}

fn pin_file() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|dir| dir.join("uv").join(".python-version"))
}

/// uv 的用户级源配置：`%APPDATA%\uv\uv.toml`（或 `UV_CONFIG_FILE` 指定的文件）。
fn source_info() -> SourceInfo {
    let file = std::env::var_os("UV_CONFIG_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let dir = std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| super::home().join(".config"));
            dir.join("uv").join("uv.toml")
        });
    let mut summary = super::read_toml(&file)
        .map(|config| summarize(&config))
        .unwrap_or_else(|| default_source());
    // 环境变量优先于配置文件。
    if let Some(value) = std::env::var("UV_DEFAULT_INDEX")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var("UV_INDEX_URL").ok().filter(|value| !value.is_empty()))
    {
        summary = format!("默认索引 {value}（环境变量）");
    }
    super::source_snapshot(file, summary)
}

fn summarize(config: &toml::Value) -> String {
    if let Some(url) = config
        .get("default-index")
        .and_then(toml::Value::as_str)
        .or_else(|| config.get("index-url").and_then(toml::Value::as_str))
    {
        return format!("默认索引 {url}");
    }
    let Some(indexes) = config.get("index").and_then(toml::Value::as_array) else {
        return default_source();
    };
    let default = indexes
        .iter()
        .find(|index| index.get("default").and_then(toml::Value::as_bool) == Some(true))
        .or_else(|| indexes.first());
    let Some(url) = default
        .and_then(|index| index.get("url"))
        .and_then(toml::Value::as_str)
    else {
        return default_source();
    };
    let extra = indexes.len().saturating_sub(1);
    if extra > 0 {
        format!("默认索引 {url}（另有 {extra} 个附加索引）")
    } else {
        format!("默认索引 {url}")
    }
}

fn default_source() -> String {
    "PyPI（https://pypi.org/simple，默认）".to_string()
}

/// 从 uv 的安装路径推断安装方式，显示在管理器卡片上。
fn uv_via(path: &str) -> &'static str {
    let path = norm(path);
    if path.contains("/.local/bin/") {
        "独立安装器"
    } else if path.contains("/pipx/") {
        "pipx"
    } else if path.contains("/scripts/") || path.contains("/site-packages/") {
        "pip"
    } else {
        "PATH"
    }
}

pub fn detect() -> LangState {
    let mut st = LangState::new(Lang::Uv);
    st.source = Some(source_info());
    st.env = vec![
        super::env_var(
            "UV_DEFAULT_INDEX",
            "https://pypi.org/simple（默认）",
            "默认 Python 包索引，优先于配置文件",
        ),
        super::env_var(
            "UV_INDEX_URL",
            "旧版变量，UV_DEFAULT_INDEX 优先",
            "旧版默认索引变量",
        ),
        super::env_var(
            "UV_CONFIG_FILE",
            "%APPDATA%\\uv\\uv.toml（默认）",
            "uv 用户级配置文件的位置",
        ),
    ];
    let Some(uv) = proc::which("uv") else {
        // 没装 uv 时也把页面打开：管理器卡片会提示安装。
        return st;
    };
    st.manager_via = Some(uv_via(&uv.display().to_string()).to_string());
    st.manager_update = Some("uv self update".to_string());
    st.manager_path = Some(uv.display().to_string());
    st.manager_version = proc::output("uv", &["--version"])
        .and_then(|v| v.split_whitespace().nth(1).map(str::to_string));

    let install_dir = proc::output("uv", &["python", "dir"]).map(|s| norm(&s));
    let bin_dir = proc::output("uv", &["python", "dir", "--bin"]).map(|s| norm(&s));

    let entries = match uv_json(&["python", "list", "--output-format", "json"]) {
        Ok(entries) => entries,
        Err(e) => {
            st.error = Some(e);
            return st;
        }
    };

    // 同一个 uv key 可能出现两次：真实安装目录和 bin 目录里的启动器。
    struct Found {
        uv_key: String,
        version: String,
        real: Option<String>,
        shim: Option<String>,
    }
    let mut found: Vec<Found> = Vec::new();
    for entry in &entries {
        let Some(path) = entry["path"].as_str() else {
            continue;
        };
        let uv_key = entry["key"].as_str().unwrap_or_default().to_string();
        let ver = entry["version"].as_str().unwrap_or_default().to_string();
        let is_shim = bin_dir.as_deref().is_some_and(|b| norm(path).starts_with(b));
        match found.iter_mut().find(|f| f.uv_key == uv_key) {
            Some(slot) => {
                if is_shim {
                    slot.shim = Some(path.to_string());
                } else {
                    slot.real = Some(path.to_string());
                }
            }
            None => found.push(Found {
                uv_key,
                version: ver,
                real: (!is_shim).then(|| path.to_string()),
                shim: is_shim.then(|| path.to_string()),
            }),
        }
    }

    for item in &found {
        let Some(path) = item.real.clone().or_else(|| item.shim.clone()) else {
            continue;
        };
        let managed = install_dir
            .as_deref()
            .is_some_and(|dir| norm(&path).starts_with(dir));
        let installed_at = item
            .real
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .and_then(|dir| fs::metadata(dir).ok())
            .and_then(|meta| meta.modified().ok())
            .map(version::date_of);
        let mut notes = Vec::new();
        if !managed {
            notes.push("系统安装");
        }
        if managed && item.shim.is_some() {
            notes.push("带 bin 启动器");
        }
        st.installed.push(Installed {
            version: item.version.clone(),
            key: path.clone(),
            remove_key: managed.then(|| item.uv_key.clone()),
            active: false,
            default: false,
            removable: managed,
            path: Some(path),
            date: None,
            installed_at,
            note: (!notes.is_empty()).then(|| notes.join("，")),
        });
    }
    st.installed
        .sort_by(|a, b| version::parse(&b.version).cmp(&version::parse(&a.version)));

    // 当前使用：优先看全局 pin；没有 pin 时看 uv 自己会选哪个解释器。
    let pin = pin_file()
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let by_path = |wanted: &str| {
        let wanted = norm(wanted);
        found.iter().position(|f| {
            f.real.as_deref().is_some_and(|p| norm(p) == wanted)
                || f.shim.as_deref().is_some_and(|p| norm(p) == wanted)
        })
    };
    let active = match &pin {
        Some(pin) if pin.contains(':') || pin.contains('\\') || pin.contains('/') => by_path(pin),
        Some(pin) if pin.as_bytes()[0].is_ascii_digit() => {
            found.iter().position(|f| f.version == *pin)
        }
        Some(pin) => found
            .iter()
            .position(|f| f.uv_key == *pin)
            .or_else(|| {
                // key 形如 cpython-3.12.11-windows-x86_64-none，取出其中的版本号。
                let ver = pin.split('-').nth(1).unwrap_or_default();
                found.iter().position(|f| f.version == ver)
            }),
        None => proc::output("uv", &["python", "find", "--no-project"]).and_then(|p| by_path(&p)),
    };

    match (&pin, active) {
        (Some(pin), Some(i)) => {
            st.installed[i].active = true;
            st.installed[i].default = true;
            st.setting = Some(pin.clone());
            st.setting_note = Some("全局 pin（%APPDATA%\\uv\\.python-version）".to_string());
        }
        (Some(pin), None) => {
            st.setting = Some(pin.clone());
            st.setting_note = Some("全局 pin 指向的版本未安装".to_string());
        }
        (None, Some(i)) => {
            st.installed[i].active = true;
            st.setting_note = Some("未固定，uv 自动解析".to_string());
        }
        (None, None) => {
            st.setting_note = Some("未固定".to_string());
        }
    }
    st.active = active.and_then(|i| st.installed.get(i)).map(|i| i.version.clone());
    st.active_key = active.and_then(|i| st.installed.get(i)).map(|i| i.key.clone());
    st
}

/// 查询 uv 自身的最新版本。GitHub 失败时退回 `uv self update --dry-run`（只读）。
pub fn manager_remote() -> Result<ManagerRemote, String> {
    let last = match http::get(LATEST_URL) {
        Ok(body) => match parse_latest_release(&body) {
            Some(info) => return Ok(info),
            None => "GitHub 返回里没有版本号".to_string(),
        },
        Err(e) => e,
    };
    match proc::run("uv", &["self", "update", "--dry-run"], &[]) {
        Ok(out) => {
            let text = out.text();
            if let Some(latest) = parse_dry_run(&text) {
                return Ok(ManagerRemote {
                    latest: Some(latest),
                    date: None,
                });
            }
            if text.to_ascii_lowercase().contains("up to date") {
                let current = proc::output("uv", &["--version"])
                    .and_then(|v| v.split_whitespace().nth(1).map(str::to_string));
                return Ok(ManagerRemote {
                    latest: current,
                    date: None,
                });
            }
            Err(format!("{last}；{text}"))
        }
        Err(e) => Err(format!("{last}；{e}")),
    }
}

fn parse_latest_release(body: &str) -> Option<ManagerRemote> {
    let value: Value = serde_json::from_str(body).ok()?;
    let latest = value["tag_name"]
        .as_str()?
        .trim_start_matches('v')
        .to_string();
    if latest.is_empty() {
        return None;
    }
    let date = value["published_at"]
        .as_str()
        .and_then(|s| s.get(..10))
        .filter(|s| version::is_date(s))
        .map(str::to_string);
    Some(ManagerRemote {
        latest: Some(latest),
        date,
    })
}

/// `Would update uv from v0.13.13 to v0.13.14` → `0.13.14`。
fn parse_dry_run(text: &str) -> Option<String> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (i, token) in tokens.iter().enumerate() {
        if *token == "to" {
            let version = tokens.get(i + 1)?.trim_start_matches('v');
            if version.starts_with(|c: char| c.is_ascii_digit()) {
                return Some(version.to_string());
            }
        }
    }
    None
}

pub fn remote() -> Fetched {
    let entries = match uv_json(&[
        "python",
        "list",
        "--all-versions",
        "--only-downloads",
        "--output-format",
        "json",
    ]) {
        Ok(entries) => entries,
        Err(e) => return (Vec::new(), Some(e)),
    };

    let (dates, warning) = match python_org_dates() {
        Ok(dates) => (dates, None),
        Err(e) => (HashMap::new(), Some(format!("发布日期获取失败：{e}"))),
    };

    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for entry in &entries {
        if entry["path"].as_str().is_some() {
            continue;
        }
        if entry["variant"].as_str().unwrap_or("default") != "default" {
            continue;
        }
        let implementation = entry["implementation"].as_str().unwrap_or("cpython");
        let ver = entry["version"].as_str().unwrap_or_default().to_string();
        let key = entry["key"].as_str().unwrap_or(&ver).to_string();
        let identity = if implementation == "cpython" {
            ver.clone()
        } else {
            format!("{implementation}-{ver}")
        };
        if !seen.insert(identity) {
            continue;
        }
        out.push(Remote {
            title: ver.clone(),
            date: dates.get(&ver).cloned(),
            channel: if version::is_prerelease(&ver) {
                Channel::Prerelease
            } else {
                Channel::Stable
            },
            note: (implementation != "cpython").then(|| match implementation {
                "pypy" => "PyPy".to_string(),
                "graalpy" => "GraalPy".to_string(),
                other => other.to_string(),
            }),
            version: ver,
            key,
            security: false,
        });
    }

    // python.org 上比 uv 收录的更新的正式版：列出但标注需要先升级 uv。
    // 只看每个次版本系列里比 uv 已知的最新补丁更新的目录；uv 故意不收录的旧补丁不算。
    let mut uv_max: HashMap<(u32, u32), u32> = HashMap::new();
    for r in &out {
        if r.note.is_none() && !version::is_prerelease(&r.version) {
            let nums = version::parse(&r.version).nums;
            let slot = uv_max.entry((nums[0], nums[1])).or_insert(0);
            *slot = (*slot).max(nums[2]);
        }
    }
    let mut newer: Vec<(String, String)> = Vec::new();
    for (ver, date) in &dates {
        if seen.contains(ver) || version::is_prerelease(ver) {
            continue;
        }
        let nums = version::parse(ver).nums;
        if nums[0] != 3 || nums[1] < 8 {
            continue;
        }
        if uv_max.get(&(nums[0], nums[1])).is_some_and(|&max| nums[2] <= max) {
            continue;
        }
        newer.push((ver.clone(), date.clone()));
    }
    // 目录名是正式版、但里面只有预发布包的（如 3.16.0）要排除。
    let has_final: Vec<bool> = std::thread::scope(|scope| {
        let handles: Vec<_> = newer
            .iter()
            .map(|(ver, _)| scope.spawn(move || has_final_release(ver)))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or(true)).collect()
    });
    for ((ver, date), ok) in newer.into_iter().zip(has_final) {
        if !ok {
            continue;
        }
        out.push(Remote {
            title: ver.clone(),
            version: ver.clone(),
            key: ver.clone(),
            date: Some(date),
            channel: Channel::Stable,
            note: Some(NOT_IN_UV.to_string()),
            security: false,
        });
    }

    out.sort_by(|a, b| version::parse(&b.version).cmp(&version::parse(&a.version)));
    (out, warning)
}

/// python.org FTP 目录里每个版本目录的日期。
/// 目录名里带预发布标记的（`3.16.0a2`）不收。
fn python_org_dates() -> Result<HashMap<String, String>, String> {
    let html = http::get("https://www.python.org/ftp/python/")?;
    let mut map = HashMap::new();
    for line in html.lines() {
        let Some(start) = line.find("href=\"") else {
            continue;
        };
        let rest = &line[start + 6..];
        let Some(end) = rest.find('"') else {
            continue;
        };
        let Some(ver) = rest[..end].strip_suffix('/') else {
            continue;
        };
        let Some(first) = ver.as_bytes().first() else {
            continue;
        };
        if !first.is_ascii_digit() || version::is_prerelease(ver) {
            continue;
        }
        if let Some(date) = rest[end..].split_whitespace().find_map(version::parse_dmy) {
            map.insert(ver.to_string(), date);
        }
    }
    if map.is_empty() {
        return Err("python.org 返回的目录里没有解析到版本".to_string());
    }
    Ok(map)
}

/// 版本目录里是否有正式版的源码包 `Python-X.Y.Z.tar.xz`。
fn has_final_release(ver: &str) -> bool {
    let url = format!("https://www.python.org/ftp/python/{ver}/");
    let needle = format!("Python-{ver}.tar.xz");
    match http::get(&url) {
        Ok(html) => html.contains(&needle),
        // 查不到时保守处理：仍然列出，避免漏掉真实的新版本。
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarises_the_uv_index() {
        let config: toml::Value = r#"
[[index]]
url = "https://mirrors.aliyun.com/pypi/simple/"
default = true

[[index]]
url = "https://pypi.org/simple"
"#
        .parse()
        .unwrap();
        assert_eq!(
            summarize(&config),
            "默认索引 https://mirrors.aliyun.com/pypi/simple/（另有 1 个附加索引）"
        );

        let single: toml::Value = "default-index = \"https://pypi.tuna.tsinghua.edu.cn/simple\"\n"
            .parse()
            .unwrap();
        assert_eq!(
            summarize(&single),
            "默认索引 https://pypi.tuna.tsinghua.edu.cn/simple"
        );
        assert_eq!(summarize(&toml::Value::Table(Default::default())), default_source());
    }

    #[test]
    fn parses_python_org_listing() {
        let line = "<a href=\"3.13.7/\">3.13.7/</a>     14-Aug-2025 18:16   -";
        let start = line.find("href=\"").unwrap() + 6;
        let rest = &line[start..];
        let end = rest.find('"').unwrap();
        assert_eq!(rest[..end].strip_suffix('/'), Some("3.13.7"));
        let date = rest[end..].split_whitespace().find_map(version::parse_dmy);
        assert_eq!(date.as_deref(), Some("2025-08-14"));
    }

    #[test]
    fn skips_prerelease_directories() {
        assert!(version::is_prerelease("3.16.0a2"));
        assert!(!version::is_prerelease("3.15.2"));
    }

    #[test]
    fn reads_the_latest_release_from_github() {
        let body = r#"{"tag_name":"0.13.14","published_at":"2026-12-10T12:00:00Z"}"#;
        let info = parse_latest_release(body).unwrap();
        assert_eq!(info.latest.as_deref(), Some("0.13.14"));
        assert_eq!(info.date.as_deref(), Some("2026-12-10"));
        assert!(parse_latest_release("{}").is_none());
    }

    #[test]
    fn parses_the_dry_run_output() {
        let text = "info: Checking for updates...\nWould update uv from v0.13.13 to v0.13.14\n";
        assert_eq!(parse_dry_run(text).as_deref(), Some("0.13.14"));
        assert_eq!(parse_dry_run("uv is up to date"), None);
    }
}
