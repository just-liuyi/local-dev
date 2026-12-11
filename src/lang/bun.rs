//! Bun：它自己就是自己的版本管理器。
//!
//! - 本机：`bun --version`、bun.exe 的位置
//! - 最新版本：npm 的 `bun` 包（npmmirror 镜像优先）
//! - 可安装版本与发布日期：同一份 npm 元数据里的 `time` 字段
//!
//! Bun 没有"安装指定版本"的命令，`bun upgrade` 只能升到最新版；
//! 换成指定版本时由后台从 npmmirror 取 `@oven/bun-windows-x64` 的 bun.exe 替换。

use serde_json::Value;

use crate::http;
use crate::model::{Channel, Installed, Lang, LangState, ManagerRemote, Remote, SourceInfo};
use crate::proc;
use crate::version;

use super::Fetched;

const REGISTRY_URLS: [&str; 2] = [
    "https://registry.npmmirror.com/bun",
    "https://registry.npmjs.org/bun",
];
const LATEST_URLS: [&str; 2] = [
    "https://registry.npmmirror.com/bun/latest",
    "https://registry.npmjs.org/bun/latest",
];

pub fn detect() -> LangState {
    let mut st = LangState::new(Lang::Bun);
    st.source = Some(source_info());
    st.env = vec![
        super::env_var(
            "BUN_INSTALL",
            "%USERPROFILE%\\.bun（默认）",
            "Bun 的安装目录",
        ),
        super::env_var(
            "BUN_CONFIG_REGISTRY",
            "未设置时使用源配置里的 registry",
            "覆盖 bunfig.toml 里的包索引地址",
        ),
    ];
    let Some(bun) = proc::which("bun") else {
        return st;
    };
    st.manager_via = Some("独立安装器".to_string());
    st.manager_update = Some("bun upgrade".to_string());
    st.note = Some(
        "Bun 同一时间只保留一个版本：切换版本会直接替换当前的 bun.exe（bun upgrade）。".to_string(),
    );
    st.manager_path = Some(bun.display().to_string());
    st.manager_version = proc::output("bun", &["--version"])
        .map(|s| s.trim().trim_start_matches('v').to_string())
        .filter(|s| !s.is_empty());

    if let Some(ver) = &st.manager_version {
        let installed_at = std::fs::metadata(&bun)
            .and_then(|meta| meta.modified())
            .ok()
            .map(version::date_of);
        st.installed.push(Installed {
            version: ver.clone(),
            key: ver.clone(),
            remove_key: None,
            active: true,
            default: true,
            removable: false,
            path: bun.parent().map(|p| p.display().to_string()),
            date: None,
            installed_at,
            note: None,
        });
        st.active = Some(ver.clone());
        st.active_key = Some(ver.clone());
        st.setting = Some(bun.display().to_string());
    }
    st
}

/// Bun 的用户级源配置：`~/.bunfig.toml` 里的 `[install] registry`。
fn source_info() -> SourceInfo {
    let file = super::home().join(".bunfig.toml");
    let summary = super::read_toml(&file)
        .map(|config| summarize(&config))
        .unwrap_or_else(|| "registry.npmjs.org（默认）".to_string());
    super::source_snapshot(file, summary)
}

fn summarize(config: &toml::Value) -> String {
    config
        .get("install")
        .and_then(|install| install.get("registry"))
        .and_then(toml::Value::as_str)
        .map(|registry| format!("registry={registry}"))
        .unwrap_or_else(|| "registry.npmjs.org（默认）".to_string())
}

pub fn manager_remote() -> Result<ManagerRemote, String> {
    let mut last = String::new();
    for url in LATEST_URLS {
        match http::get(url) {
            Ok(body) => match parse_latest(&body) {
                Some(version) => {
                    return Ok(ManagerRemote {
                        latest: Some(version),
                        date: None,
                    });
                }
                None => last = format!("{url}：返回里没有版本号"),
            },
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn parse_latest(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let version = value["version"].as_str()?.trim_start_matches('v').to_string();
    (!version.is_empty()).then_some(version)
}

pub fn remote() -> Fetched {
    let mut last = String::new();
    for url in REGISTRY_URLS {
        match http::get(url) {
            Ok(body) => {
                let list = parse_registry(&body);
                if !list.is_empty() {
                    return (list, None);
                }
                last = format!("{url}：没有解析到稳定版本");
            }
            Err(e) => last = e,
        }
    }
    (Vec::new(), Some(last))
}

/// npm 元数据里稳定版（不含 canary）的版本号与发布时间。
fn parse_registry(body: &str) -> Vec<Remote> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(versions) = value["versions"].as_object() else {
        return Vec::new();
    };
    let time = value["time"].as_object();
    let mut out = Vec::new();
    for key in versions.keys() {
        if !is_stable_version(key) {
            continue;
        }
        let date = time
            .and_then(|t| t.get(key))
            .and_then(|d| d.as_str())
            .and_then(|s| s.get(..10))
            .filter(|s| version::is_date(s))
            .map(str::to_string);
        out.push(Remote {
            title: key.clone(),
            version: key.clone(),
            key: key.clone(),
            date,
            channel: Channel::Stable,
            note: None,
            security: false,
        });
    }
    out.sort_by(|a, b| version::parse(&b.version).cmp(&version::parse(&a.version)));
    // 列表只需要最近的一批；更老的版本没有实际切换价值。
    out.truncate(300);
    out
}

/// `1.4.5` 是稳定版；`1.4.5-canary.20261209.1` 不算。
fn is_stable_version(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_digit)
        && !s.contains('-')
        && s.matches('.').count() >= 2
        && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stable_versions_and_dates() {
        let body = r#"{
          "versions": {"1.4.5": {}, "1.4.4": {}, "1.4.6-canary.1": {}, "0.5.0": {}, "latest": {}},
          "time": {"1.4.5": "2026-12-03T10:00:00.000Z", "1.4.4": "2026-09-24T08:00:00.000Z", "1.4.6-canary.1": "2026-12-09T00:00:00Z"}
        }"#;
        let list = parse_registry(body);
        let versions: Vec<&str> = list.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, ["1.4.5", "1.4.4", "0.5.0"]);
        assert_eq!(list[0].date.as_deref(), Some("2026-12-03"));
        assert!(list.iter().all(|r| r.channel == Channel::Stable));
    }

    #[test]
    fn reads_the_latest_bun_version() {
        let body = r#"{"name":"bun","version":"1.4.5"}"#;
        assert_eq!(parse_latest(body).as_deref(), Some("1.4.5"));
        assert!(parse_latest("{}").is_none());
    }

    #[test]
    fn summarises_the_bun_registry() {
        let config: toml::Value = "[install]\nregistry = \"https://registry.npmmirror.com\"\n"
            .parse()
            .unwrap();
        assert_eq!(summarize(&config), "registry=https://registry.npmmirror.com");
        assert_eq!(
            summarize(&toml::Value::Table(Default::default())),
            "registry.npmjs.org（默认）"
        );
    }

    #[test]
    fn recognises_stable_versions() {
        assert!(is_stable_version("1.4.5"));
        assert!(!is_stable_version("1.4.6-canary.1"));
        assert!(!is_stable_version("latest"));
        assert!(!is_stable_version("1.4"));
    }
}
