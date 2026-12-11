//! Node.js：nvm-windows 管理。
//!
//! - 管理器：`nvm version`、`nvm root`，以及 nvm.exe 的位置
//! - 本机：`nvm list`
//! - 可安装版本与发布日期：nodejs.org 的发布索引（失败时用 npmmirror 镜像）
//! - nvm-windows 自身的最新版本：GitHub Releases

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::http;
use crate::model::{Channel, Installed, Lang, LangState, ManagerRemote, Remote, SourceInfo};
use crate::proc;
use crate::version;

use super::Fetched;

const INDEX_URLS: [&str; 2] = [
    "https://nodejs.org/dist/index.json",
    "https://registry.npmmirror.com/-/binary/node/index.json",
];

/// nvm-windows 的仓库已经迁到 `nvm-windows/nvm`；旧地址会 301，留作后备。
const LATEST_URLS: [&str; 2] = [
    "https://api.github.com/repos/nvm-windows/nvm/releases/latest",
    "https://api.github.com/repos/coreybutler/nvm-windows/releases/latest",
];

fn is_version(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_digit)
        && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && s.matches('.').count() >= 2
}

pub fn detect() -> LangState {
    let mut st = LangState::new(Lang::Nvm);
    let Some(nvm) = proc::which("nvm") else {
        // 没装 nvm 时也把页面打开：管理器卡片会提示安装。
        return st;
    };
    st.manager_via = Some("nvm-windows".to_string());
    st.manager_update_note = Some("下载 nvm-setup.exe 覆盖安装".to_string());
    st.manager_path = Some(nvm.display().to_string());

    // nvm-windows 2.x 的 CLI 完全变了：优先用它的 JSON 输出，认不出时回退到 1.x。
    if detect_v2(&mut st, &nvm) {
        return st;
    }
    detect_v1(&mut st, &nvm);
    st
}

/// nvm-windows 2.x：`nvm env --json`、`nvm list installed --json`、`nvm config list`。
fn detect_v2(st: &mut LangState, nvm: &Path) -> bool {
    let Some(text) = proc::output("nvm", &["env", "--json"]) else {
        return false;
    };
    let Ok(env) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        return false;
    };
    let Some(version) = env["installation"]["version"].as_str() else {
        return false;
    };
    st.manager_version = Some(version.trim_start_matches('v').to_string());
    st.manager_via = Some("nvm-windows 2".to_string());

    let root = env["installation"]["path"]
        .as_str()
        .map(PathBuf::from)
        .or_else(|| nvm.parent().map(Path::to_path_buf));
    let version_root = env["operations"]["version_root"]
        .as_str()
        .map(PathBuf::from)
        .or_else(|| root.as_ref().map(|root| root.join("installs")));
    let active = env["operations"]["version_active"]
        .as_str()
        .map(|version| version.trim_start_matches('v').to_string());

    st.installed = parse_installed_v2(
        &proc::output("nvm", &["list", "installed", "--json"]).unwrap_or_default(),
        version_root.as_deref(),
    );
    // JSON 列表拿不到时，至少显示当前默认版本。
    if st.installed.is_empty()
        && let Some(active) = &active
    {
        st.installed.push(Installed {
            version: active.clone(),
            key: active.clone(),
            remove_key: Some(active.clone()),
            active: true,
            default: true,
            removable: false,
            path: version_root
                .as_ref()
                .map(|root| root.join(format!("v{active}")).display().to_string()),
            date: None,
            installed_at: None,
            note: None,
        });
    }
    st.installed
        .sort_by(|a, b| version::parse(&b.version).cmp(&version::parse(&a.version)));
    let active_item = st.installed.iter().find(|item| item.active);
    st.active = active_item.map(|item| item.version.clone()).or(active.clone());
    st.active_key = active_item.map(|item| item.key.clone()).or(active);
    st.setting = st.active.clone();
    st.setting_note = Some("nvm 2 的默认版本（nvm default）".to_string());

    let node_mirrors = json_strings(&env["operations"]["mirror_nodejs"]);
    let npm_mirrors = json_strings(&env["operations"]["mirror_npm"]);
    let config_text = proc::output("nvm", &["config", "list"]);
    st.source = Some(SourceInfo {
        summary: mirrors_summary(&node_mirrors, &npm_mirrors),
        // nvm 2 把配置放在注册表里，这里用安装目录作为“配置位置”。
        file: root
            .unwrap_or_else(|| nvm.parent().map(Path::to_path_buf).unwrap_or_default()),
        exists: true,
        content: config_text,
        error: None,
    });
    st.env = vec![
        super::env_var(
            "NVM_HOME",
            "nvm 2 使用自身安装目录（已加入 PATH）",
            "nvm 2 不再依赖 NVM_HOME",
        ),
        super::env_var(
            "NVM_SYMLINK",
            "<nvm 安装目录>\\.nodejs（默认）",
            "nvm 2 用 .nodejs 软链接指向当前版本",
        ),
    ];

    // PATH 里的 node 可能来自别的管理器（fnm、volta 等），不一致时提醒。
    if let (Some(current), Some(path_node)) = (&st.active, proc::output("node", &["--version"])) {
        let path_node = path_node.trim().trim_start_matches('v').to_string();
        if path_node != *current {
            st.note = Some(format!(
                "PATH 里的 node 是 v{path_node}，不是 nvm 当前版本；PATH 前面可能有其他版本管理器"
            ));
        }
    }
    true
}

fn parse_installed_v2(text: &str, version_root: Option<&Path>) -> Vec<Installed> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(version) = item["version"]
            .as_str()
            .map(|version| version.trim_start_matches('v').to_string())
        else {
            continue;
        };
        let default = item["default"].as_bool().unwrap_or(false);
        let path = version_root.map(|root| root.join(format!("v{version}")));
        let installed_at = path
            .as_ref()
            .and_then(|path| fs::metadata(path).ok())
            .and_then(|meta| meta.modified().ok())
            .map(version::date_of);
        out.push(Installed {
            version: version.clone(),
            key: version.clone(),
            remove_key: Some(version),
            active: default,
            default,
            removable: !default,
            path: path.map(|path| path.display().to_string()),
            date: item["date"]
                .as_str()
                .filter(|date| version::is_date(date))
                .map(str::to_string),
            installed_at,
            note: item["codename"].as_str().map(str::to_string),
        });
    }
    out.sort_by(|a, b| version::parse(&b.version).cmp(&version::parse(&a.version)));
    out
}

/// nvm-windows 1.x：`nvm root` + `nvm list` + `<root>\settings.txt`。
fn detect_v1(st: &mut LangState, nvm: &Path) {
    st.manager_version = proc::output("nvm", &["version"]);

    let root = proc::output("nvm", &["root"]).and_then(|s| {
        s.lines()
            .find_map(|line| line.trim().strip_prefix("Current Root:").map(|r| r.trim().to_string()))
    });
    st.source = Some(source_info(root.as_deref(), nvm));
    st.env = vec![
        super::env_var(
            "NVM_HOME",
            "nvm 安装时写入的用户环境变量",
            "nvm 的安装目录",
        ),
        super::env_var(
            "NVM_SYMLINK",
            "nvm 安装时写入的用户环境变量",
            "当前 Node.js 的软链接目录",
        ),
    ];

    let out = match proc::run("nvm", &["list"], &[]) {
        Ok(out) => out,
        Err(e) => {
            st.error = Some(e);
            return;
        }
    };
    for line in out.stdout.lines() {
        let trimmed = line.trim();
        let active = trimmed.starts_with('*');
        let Some(ver) = trimmed
            .trim_start_matches('*')
            .split_whitespace()
            .next()
            .filter(|v| is_version(v))
        else {
            continue;
        };
        let dir = root.as_ref().map(|r| PathBuf::from(r).join(format!("v{ver}")));
        let installed_at = dir
            .as_ref()
            .and_then(|d| fs::metadata(d).ok())
            .and_then(|meta| meta.modified().ok())
            .map(version::date_of);
        st.installed.push(Installed {
            version: ver.to_string(),
            key: ver.to_string(),
            remove_key: Some(ver.to_string()),
            active,
            default: active,
            removable: true,
            path: dir.map(|d| d.display().to_string()),
            date: None,
            installed_at,
            note: None,
        });
    }
    st.installed
        .sort_by(|a, b| version::parse(&b.version).cmp(&version::parse(&a.version)));

    let active = st.installed.iter().find(|i| i.active);
    st.active = active.map(|i| i.version.clone());
    st.active_key = active.map(|i| i.key.clone());

    // PATH 里的 node 可能来自别的管理器（fnm、volta 等），不一致时提醒。
    if let (Some(current), Some(path_node)) = (&st.active, proc::output("node", &["--version"])) {
        let path_node = path_node.trim().trim_start_matches('v').to_string();
        if path_node != *current {
            st.note = Some(format!(
                "PATH 里的 node 是 v{path_node}，不是 nvm 当前版本；PATH 前面可能有其他版本管理器"
            ));
        }
    }
    st.setting = std::env::var("NVM_SYMLINK").ok();
    st.setting_note = Some("nvm 没有单独的默认版本，当前版本由 NVM_SYMLINK 指向".to_string());
}

fn json_strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn mirrors_summary(node: &[String], npm: &[String]) -> String {
    let default_node = node.iter().all(|value| value == "https://nodejs.org/dist");
    let default_npm = npm.iter().all(|value| value == "https://registry.npmjs.org");
    if default_node && default_npm {
        return "nodejs.org / registry.npmjs.org（默认）".to_string();
    }
    match (node.is_empty(), npm.is_empty()) {
        (false, false) => format!("node_mirror={} · npm_mirror={}", node.join(" / "), npm.join(" / ")),
        (false, true) => format!("node_mirror={} · npm 官方源", node.join(" / ")),
        (true, false) => format!("node 官方源 · npm_mirror={}", npm.join(" / ")),
        (true, true) => "nodejs.org / registry.npmjs.org（默认）".to_string(),
    }
}

/// nvm-windows 的源配置在 `<nvm root>\settings.txt` 里（node_mirror / npm_mirror）。
fn source_info(root: Option<&str>, nvm: &Path) -> SourceInfo {
    let dir = root.map(PathBuf::from).unwrap_or_else(|| {
        nvm.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| super::home().join("AppData/Roaming/nvm"))
    });
    let file = dir.join("settings.txt");
    let text = fs::read_to_string(&file).ok();
    let (node, npm) = text.as_deref().map(parse_mirrors).unwrap_or((None, None));
    let summary = match (node, npm) {
        (Some(node), Some(npm)) => format!("node_mirror={node} · npm_mirror={npm}"),
        (Some(node), None) => format!("node_mirror={node} · npm 官方源"),
        (None, Some(npm)) => format!("node 官方源 · npm_mirror={npm}"),
        (None, None) => "nodejs.org / registry.npmjs.org（默认）".to_string(),
    };
    super::source_snapshot(file, summary)
}

fn parse_mirrors(text: &str) -> (Option<String>, Option<String>) {
    let mut node = None;
    let mut npm = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("node_mirror:") {
            node = non_empty(value);
        } else if let Some(value) = line.strip_prefix("npm_mirror:") {
            npm = non_empty(value);
        }
    }
    (node, npm)
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// nvm-windows 自身的最新版本。
pub fn manager_remote() -> Result<ManagerRemote, String> {
    let mut last = String::new();
    for url in LATEST_URLS {
        match http::get(url) {
            Ok(body) => match parse_release(&body) {
                Some(info) => return Ok(info),
                None => last = format!("{url}：返回里没有版本号"),
            },
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn parse_release(body: &str) -> Option<ManagerRemote> {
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

pub fn remote() -> Fetched {
    let mut last_error = String::new();
    for url in INDEX_URLS {
        match http::get(url) {
            Ok(body) => return (parse_index(&body), None),
            Err(e) => last_error = e,
        }
    }
    (Vec::new(), Some(last_error))
}

fn parse_index(body: &str) -> Vec<Remote> {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        let Some(ver) = entry["version"].as_str().map(|v| v.trim_start_matches('v').to_string())
        else {
            continue;
        };
        let files = entry["files"].as_array().map(|f| f.as_slice()).unwrap_or(&[]);
        let windows = files
            .iter()
            .any(|f| matches!(f.as_str(), Some("win-x64-zip") | Some("win-x64-exe")));
        if !windows {
            continue;
        }
        let lts = entry["lts"].as_str().map(str::to_string);
        let channel = if lts.is_some() {
            Channel::Lts
        } else if version::is_prerelease(&ver) {
            Channel::Prerelease
        } else {
            Channel::Stable
        };
        out.push(Remote {
            title: ver.clone(),
            key: ver.clone(),
            version: ver,
            date: entry["date"].as_str().map(str::to_string),
            channel,
            note: lts,
            security: entry["security"].as_bool().unwrap_or(false),
        });
    }
    out.sort_by(|a, b| version::parse(&b.version).cmp(&version::parse(&a.version)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_node_index() {
        let body = r#"[
          {"version":"v24.24.0","date":"2026-12-09","files":["win-x64-zip"],"lts":"Krypton","security":true},
          {"version":"v27.0.0-alpha.1","date":"2026-12-01","files":["win-x64-zip"],"lts":false,"security":false},
          {"version":"v0.1.14","date":"2011-08-26","files":["src"],"lts":false,"security":false}
        ]"#;
        let list = parse_index(body);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].version, "27.0.0-alpha.1");
        assert_eq!(list[0].channel, Channel::Prerelease);
        assert_eq!(list[1].version, "24.24.0");
        assert_eq!(list[1].title, "24.24.0");
        assert_eq!(list[1].channel, Channel::Lts);
        assert_eq!(list[1].note.as_deref(), Some("Krypton"));
        assert_eq!(list[1].date.as_deref(), Some("2026-12-09"));
        assert!(list[1].security);
    }

    #[test]
    fn recognises_version_tokens() {
        assert!(is_version("24.18.0"));
        assert!(!is_version("No"));
        assert!(!is_version("v24.18.0"));
        assert!(!is_version("24"));
    }

    #[test]
    fn parses_nvm2_installed_list() {
        let body = r#"[
          {"version":"24.18.0","date":"2026-06-23","npm":"11.16.0","lts":true,"codename":"Krypton","installed":true,"cached":false,"default":true},
          {"version":"22.20.0","date":"2025-09-24","npm":"10.9.3","lts":true,"codename":"Jod","installed":true,"cached":false,"default":false}
        ]"#;
        let list = parse_installed_v2(body, Some(Path::new("C:\\nvm\\installs")));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].version, "24.18.0");
        assert!(list[0].active);
        assert!(list[0].default);
        assert_eq!(list[0].date.as_deref(), Some("2026-06-23"));
        assert_eq!(list[0].note.as_deref(), Some("Krypton"));
        assert_eq!(
            list[0].path.as_deref(),
            Some("C:\\nvm\\installs\\v24.18.0")
        );
        assert!(!list[1].active);
        assert!(parse_installed_v2("not json", None).is_empty());
    }

    #[test]
    fn summarises_nvm2_mirrors() {
        assert_eq!(
            mirrors_summary(&[], &[]),
            "nodejs.org / registry.npmjs.org（默认）"
        );
        assert_eq!(
            mirrors_summary(
                &["https://nodejs.org/dist".to_string()],
                &["https://registry.npmjs.org".to_string()]
            ),
            "nodejs.org / registry.npmjs.org（默认）"
        );
        assert_eq!(
            mirrors_summary(
                &["https://npmmirror.com/mirrors/node/".to_string()],
                &["https://registry.npmmirror.com".to_string()]
            ),
            "node_mirror=https://npmmirror.com/mirrors/node/ · npm_mirror=https://registry.npmmirror.com"
        );
    }

    #[test]
    fn reads_mirrors_from_settings() {
        let text = "root: C:\\nvm\npath: C:\\nvm4w\\nodejs\nnode_mirror: https://npmmirror.com/mirrors/node/\nnpm_mirror: https://registry.npmmirror.com\n";
        let (node, npm) = parse_mirrors(text);
        assert_eq!(node.as_deref(), Some("https://npmmirror.com/mirrors/node/"));
        assert_eq!(npm.as_deref(), Some("https://registry.npmmirror.com"));
        assert_eq!(parse_mirrors("root: C:\\nvm\n"), (None, None));
    }

    #[test]
    fn reads_the_latest_nvm_release() {
        let body = r#"{"tag_name":"v2.0.1","published_at":"2026-12-01T08:00:00Z"}"#;
        let info = parse_release(body).unwrap();
        assert_eq!(info.latest.as_deref(), Some("2.0.1"));
        assert_eq!(info.date.as_deref(), Some("2026-12-01"));
        assert!(parse_release("{}").is_none());
    }
}
