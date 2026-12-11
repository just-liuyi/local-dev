//! Rust：rustup 管理。
//!
//! - 本机：`rustup toolchain list -v`，各工具链的 `multirust-channel-manifest.toml`
//! - 可安装版本与发布日期：官方 Release Notes；beta / nightly 通道取自各自的 channel 清单

use std::fs;
use std::path::{Path, PathBuf};

use crate::http;
use crate::model::{is_channel_key, Channel, Installed, Lang, LangState, Remote, SourceInfo};
use crate::proc;
use crate::version;

use super::Fetched;

const RELEASES_URL: &str = "https://doc.rust-lang.org/stable/releases.html";

pub fn detect() -> LangState {
    let mut st = LangState::new(Lang::Rust);
    st.source = Some(source_info());
    // cargo 的 crates.io 镜像和 rustup 的发行服务器是两套配置，分别显示。
    st.env = vec![
        super::env_var(
            "RUSTUP_DIST_SERVER",
            "https://static.rust-lang.org（官方）",
            "工具链下载源；国内可用 rsproxy.cn",
        ),
        super::env_var(
            "RUSTUP_UPDATE_ROOT",
            "https://static.rust-lang.org/rustup（官方）",
            "rustup 自更新源；国内可用 rsproxy.cn/rustup",
        ),
        super::env_var(
            "CARGO_HOME",
            "%USERPROFILE%\\.cargo（默认）",
            "cargo 配置与缓存的根目录",
        ),
        super::env_var(
            "RUSTUP_HOME",
            "%USERPROFILE%\\.rustup（默认）",
            "rustup 工具链的安装目录",
        ),
    ];
    let Some(rustup) = proc::which("rustup") else {
        st.error = Some("未找到 rustup（不在 PATH 中）".to_string());
        return st;
    };
    st.manager_path = Some(rustup.display().to_string());
    st.manager_version = proc::output("rustup", &["--version"])
        .and_then(|v| v.split_whitespace().nth(1).map(str::to_string));

    let out = match proc::run("rustup", &["toolchain", "list", "-v"], &[]) {
        Ok(out) => out,
        Err(e) => {
            st.error = Some(e);
            return st;
        }
    };
    if !out.ok() {
        st.error = Some(out.text());
        return st;
    }

    for line in out.stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        let flags = match (trimmed.find('('), trimmed.find(')')) {
            (Some(a), Some(b)) if b > a => &trimmed[a + 1..b],
            _ => "",
        };
        let active = flags.contains("active") || flags.contains("override");
        let default = flags.contains("default");
        let path = parts
            .last()
            .filter(|p| p.contains(':') || p.contains('\\') || p.contains('/'))
            .map(str::to_string);

        let (ver, date) = path
            .as_deref()
            .and_then(|p| manifest_of(Path::new(p)))
            .unwrap_or_else(|| {
                let ver = proc::output("rustup", &["run", name, "rustc", "--version"])
                    .and_then(|v| v.split_whitespace().nth(1).map(str::to_string));
                (ver, None)
            });

        let channel = ["stable", "beta", "nightly"]
            .into_iter()
            .find(|c| name == *c || name.starts_with(&format!("{c}-")));
        st.installed.push(Installed {
            version: ver.unwrap_or_else(|| name.to_string()),
            key: name.to_string(),
            remove_key: Some(name.to_string()),
            active,
            default,
            removable: !(active || default),
            path,
            date,
            installed_at: None,
            note: channel.map(|c| format!("{c} 通道")),
        });
    }
    st.installed.sort_by(|a, b| {
        version::parse(&b.version)
            .cmp(&version::parse(&a.version))
            .then_with(|| a.key.cmp(&b.key))
    });

    let active = st.installed.iter().find(|i| i.active);
    st.active = active.map(|i| i.version.clone());
    st.active_key = active.map(|i| i.key.clone());
    let default = st.installed.iter().find(|i| i.default);
    st.setting = default.map(|i| i.key.clone());
    st.setting_note = Some("rustup default（默认工具链）".to_string());
    if let (Some(active), Some(default)) = (active, default)
        && active.key != default.key
    {
        st.note = Some(format!(
            "当前使用的是 {}（被目录里的 rust-toolchain.toml 覆盖），默认工具链是 {}",
            active.key, default.key
        ));
    }
    st
}

/// 工具链清单里的版本号与发布日期。
fn manifest_of(toolchain: &Path) -> Option<(Option<String>, Option<String>)> {
    let text = fs::read_to_string(toolchain.join("lib/rustlib/multirust-channel-manifest.toml")).ok()?;
    Some(parse_manifest(&text))
}

/// 清单里顶层的 `date` 和 `[pkg.rust]` 下的 `version`。
fn parse_manifest(text: &str) -> (Option<String>, Option<String>) {
    let mut date = None;
    let mut ver = None;
    let mut in_rust = false;
    for line in text.lines() {
        if date.is_none()
            && let Some(value) = line.strip_prefix("date = ")
        {
            date = Some(value.trim().trim_matches('"').to_string());
        }
        if line.starts_with('[') {
            in_rust = line == "[pkg.rust]";
            continue;
        }
        if in_rust
            && ver.is_none()
            && let Some(value) = line.strip_prefix("version = ")
        {
            ver = value
                .trim()
                .trim_matches('"')
                .split_whitespace()
                .next()
                .map(str::to_string);
        }
    }
    (ver, date)
}

pub fn remote() -> Fetched {
    let mut out = Vec::new();
    let mut warnings = Vec::new();

    match http::get(RELEASES_URL) {
        Ok(html) => {
            for (ver, date) in parse_releases(&html) {
                out.push(Remote {
                    title: ver.clone(),
                    key: ver.clone(),
                    version: ver,
                    date: Some(date),
                    channel: Channel::Stable,
                    note: None,
                    security: false,
                });
            }
        }
        Err(e) => warnings.push(format!("版本列表获取失败：{e}")),
    }

    // stable 通道就是发布说明里的最新版，单独列一条方便"更新 stable"；
    // beta / nightly 没有固定的版本号，只能按通道安装。
    for (name, channel) in [
        ("stable", Channel::Stable),
        ("beta", Channel::Beta),
        ("nightly", Channel::Nightly),
    ] {
        match channel_manifest(name) {
            Ok((ver, date)) => out.push(Remote {
                title: name.to_string(),
                version: ver,
                key: name.to_string(),
                date: Some(date),
                channel,
                note: Some(match name {
                    "stable" => "更新到最新的稳定版".to_string(),
                    "nightly" => "nightly 通道（每日构建）".to_string(),
                    other => format!("{other} 通道"),
                }),
                security: false,
            }),
            Err(e) => warnings.push(format!("{name} 通道获取失败：{e}")),
        }
    }

    order(&mut out);
    let warning = (!warnings.is_empty()).then(|| warnings.join("；"));
    (out, warning)
}

/// 版本号从新到旧；同版本号时，正式版在前、通道条目在前。
fn order(list: &mut [Remote]) {
    list.sort_by(|a, b| {
        version::parse(&b.version)
            .cmp(&version::parse(&a.version))
            .then_with(|| a.channel.is_prerelease().cmp(&b.channel.is_prerelease()))
            // bool 的 cmp 是 false < true，所以反过来比才是"通道在前"。
            .then_with(|| is_channel_key(&b.key).cmp(&is_channel_key(&a.key)))
    });
}

/// 从 Release Notes 的标题里取出 `Version 1.100.1 (2026-11-27)`。
fn parse_releases(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut rest = html;
    while let Some(pos) = rest.find("Version ") {
        let tail = &rest[pos + 8..];
        let Some(open) = tail.find(" (") else {
            break;
        };
        let ver = &tail[..open];
        let date_part = &tail[open + 2..];
        if let Some(date) = date_part.get(..10)
            && version::is_date(date)
            && ver.as_bytes().first().is_some_and(u8::is_ascii_digit)
            && ver.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && ver.matches('.').count() == 2
            && seen.insert(ver.to_string())
        {
            out.push((ver.to_string(), date.to_string()));
        }
        rest = tail;
    }
    out
}

fn channel_manifest(name: &str) -> Result<(String, String), String> {
    let mut last_error = String::new();
    // static.rust-lang.org 在国内很慢，优先走镜像。
    for base in ["https://rsproxy.cn/dist", "https://static.rust-lang.org/dist"] {
        let url = format!("{base}/channel-rust-{name}.toml");
        match http::get(&url) {
            Ok(text) => {
                let (ver, date) = parse_manifest(&text);
                if let (Some(ver), Some(date)) = (ver, date) {
                    return Ok((ver, date));
                }
                last_error = format!("{url}：清单里没有版本号或日期");
            }
            Err(e) => last_error = e,
        }
    }
    Err(last_error)
}

/// cargo 的源配置：`~/.cargo/config.toml`（或 `config`）。
fn source_info() -> SourceInfo {
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| super::home().join(".cargo"));
    let file = [cargo_home.join("config.toml"), cargo_home.join("config")]
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| cargo_home.join("config.toml"));
    let summary = super::read_toml(&file)
        .map(|config| summarize(&config))
        .unwrap_or_else(|| "crates.io（默认）".to_string());
    super::source_snapshot(file, summary)
}

/// `[source.crates-io] replace-with = "rsproxy-sparse"` + 对应的 registry。
fn summarize(config: &toml::Value) -> String {
    let Some(source) = config.get("source") else {
        return "crates.io（默认）".to_string();
    };
    let Some(name) = source
        .get("crates-io")
        .and_then(|entry| entry.get("replace-with"))
        .and_then(toml::Value::as_str)
    else {
        return "crates.io（默认）".to_string();
    };
    let entry = source.get(name);
    let url = ["registry", "local-registry", "directory"]
        .iter()
        .find_map(|key| entry.and_then(|e| e.get(*key)).and_then(toml::Value::as_str));
    match url {
        Some(url) => format!("crates.io → {name}（{url}）"),
        None => format!("crates.io → {name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_headings() {
        let html = r#"<h1 id="version-11001-2026-11-27"><a class="doc-anchor">§</a>Version 1.100.1 (2026-11-27)</h1>
        <p>Version 1.101.0-beta.5 (2026-12-04)</p>
        <h1>Version 1.0.0-alpha.2 (2015-02-20)</h1>
        <h1>Version 0.12.0 (2014-10-09)</h1>"#;
        let list = parse_releases(html);
        assert_eq!(
            list,
            vec![
                ("1.100.1".to_string(), "2026-11-27".to_string()),
                ("0.12.0".to_string(), "2014-10-09".to_string()),
            ]
        );
    }

    #[test]
    fn orders_channels_before_matching_versions() {
        let remote = |title: &str, ver: &str, channel| Remote {
            title: title.to_string(),
            version: ver.to_string(),
            key: title.to_string(),
            date: None,
            channel,
            note: None,
            security: false,
        };
        let mut list = vec![
            remote("1.100.1", "1.100.1", Channel::Stable),
            remote("stable", "1.100.1", Channel::Stable),
            remote("beta", "1.101.0-beta.5", Channel::Beta),
            remote("1.99.1", "1.99.1", Channel::Stable),
            remote("nightly", "1.102.0-nightly", Channel::Nightly),
        ];
        order(&mut list);
        let titles: Vec<&str> = list.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["nightly", "beta", "stable", "1.100.1", "1.99.1"]);
    }

    #[test]
    fn summarises_the_cargo_source() {
        let config: toml::Value = r#"
[source.crates-io]
replace-with = 'rsproxy-sparse'
[source.rsproxy-sparse]
registry = "sparse+https://rsproxy.cn/index/"
"#
        .parse()
        .unwrap();
        assert_eq!(
            summarize(&config),
            "crates.io → rsproxy-sparse（sparse+https://rsproxy.cn/index/）"
        );

        let default: toml::Value = "[net]\ngit-fetch-with-cli = true\n".parse().unwrap();
        assert_eq!(summarize(&default), "crates.io（默认）");
    }

    #[test]
    fn reads_manifest() {
        let text = "manifest-version = \"2\"\ndate = \"2026-04-16\"\n\n[pkg.cargo]\nversion = \"0.96.0 (f2d3ce0bd 2026-03-21)\"\n\n[pkg.rust]\nversion = \"1.95.0 (59807616e 2026-04-14)\"\ngit_commit_hash = \"abc\"\n";
        let (ver, date) = parse_manifest(text);
        assert_eq!(date.as_deref(), Some("2026-04-16"));
        assert_eq!(ver.as_deref(), Some("1.95.0"));
    }
}
