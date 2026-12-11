//! Go：Go 官方的工具链切换（GOTOOLCHAIN）。
//!
//! - 本机：`go env`（固定 GOTOOLCHAIN=local，避免被 go.mod 带着走）、GOROOT 的 VERSION、
//!   GOENV 里的 GOTOOLCHAIN、模块缓存里已下载的工具链
//! - 可安装版本与发布日期：Go 官方发布说明页

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::http;
use crate::model::{Channel, Installed, Lang, LangState, Remote};
use crate::proc;
use crate::version;

use super::{Fetched, Step};

/// go.dev 的 TLS 握手在部分网络下会被中断，官方镜像站的内容完全一致。
const RELEASES_URLS: [&str; 2] = [
    "https://golang.google.cn/doc/devel/release",
    "https://go.dev/doc/devel/release",
];

/// 工具链模块列表（`golang.org/toolchain`），用来确认某个版本真的能切换。
const TOOLCHAIN_LIST_URLS: [&str; 3] = [
    "https://mirrors.aliyun.com/goproxy/golang.org/toolchain/@v/list",
    "https://goproxy.cn/golang.org/toolchain/@v/list",
    "https://proxy.golang.org/golang.org/toolchain/@v/list",
];

/// 始终用系统自带的 Go 读取配置，不触发工具链切换。
fn go_env(keys: &[&str]) -> Option<Vec<String>> {
    let mut args = vec!["env"];
    args.extend_from_slice(keys);
    let out = proc::run("go", &args, &[("GOTOOLCHAIN", "local")]).ok()?;
    out.ok()
        .then(|| out.stdout.lines().map(|l| l.trim().to_string()).collect())
}

/// GOENV 文件里的某个变量。
fn goenv_value(path: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    text.lines().find_map(|line| {
        let line = line.trim();
        let value = line.strip_prefix(key)?.strip_prefix('=')?;
        Some(value.trim().to_string())
    })
}

/// VERSION 文件的第一行（`go1.27.0`）和第二行的时间。
fn version_file(dir: &Path) -> (Option<String>, Option<String>) {
    let Ok(text) = fs::read_to_string(dir.join("VERSION")) else {
        return (None, None);
    };
    let mut lines = text.lines();
    let ver = lines.next().map(|l| l.trim().to_string());
    let date = lines
        .next()
        .and_then(|l| l.trim().strip_prefix("time "))
        .map(|t| t.get(..10).unwrap_or(t).to_string());
    (ver, date)
}

/// 模块缓存里已解压的工具链目录名 → 版本号，如
/// `toolchain@v0.0.1-go1.26.3.windows-amd64` → `go1.26.3`。
fn cache_version(dir_name: &str) -> Option<String> {
    let rest = dir_name.strip_prefix("toolchain@v0.0.1-go")?;
    let cut = [".windows-", ".linux-", ".darwin-", ".freebsd-"]
        .iter()
        .filter_map(|p| rest.find(p))
        .min()?;
    Some(format!("go{}", &rest[..cut]))
}

pub fn detect() -> LangState {
    let mut st = LangState::new(Lang::Go);
    let Some(go) = proc::which("go") else {
        st.error = Some("未找到 go（不在 PATH 中）".to_string());
        return st;
    };
    st.manager_path = Some(go.display().to_string());

    let env = go_env(&[
        "GOROOT", "GOMODCACHE", "GOENV", "GOOS", "GOARCH", "GOPROXY",
    ])
    .unwrap_or_default();
    let goroot = env.first().cloned().unwrap_or_default();
    let modcache = env.get(1).cloned().unwrap_or_default();
    let goenv = env.get(2).cloned().unwrap_or_default();
    let platform = match (env.get(3), env.get(4)) {
        (Some(os), Some(arch)) => format!("{os}-{arch}"),
        _ => "windows-amd64".to_string(),
    };

    // 源：GOPROXY（GOENV 文件里，或环境变量）。
    let proxy = env.get(5).cloned().unwrap_or_default();
    let source_file = if goenv.is_empty() {
        super::home().join("AppData/Roaming/go/env")
    } else {
        PathBuf::from(&goenv)
    };
    let summary = match std::env::var("GOPROXY").ok().filter(|s| !s.is_empty()) {
        Some(value) => format!("GOPROXY={value}（环境变量）"),
        None if proxy.is_empty() => {
            "GOPROXY=https://proxy.golang.org,direct（默认）".to_string()
        }
        None => format!("GOPROXY={proxy}"),
    };
    st.source = Some(super::source_snapshot(source_file, summary));
    st.env = vec![
        super::env_fallback(
            "GOPROXY",
            Some(proxy.clone()),
            "https://proxy.golang.org,direct（默认）",
            "模块代理；go env -w 写入 GOENV",
        ),
        super::env_fallback(
            "GOROOT",
            Some(goroot.clone()),
            "由 go 安装确定",
            "Go 安装目录（通常不需要手动设置）",
        ),
        super::env_fallback(
            "GOMODCACHE",
            Some(modcache.clone()),
            "由 go 安装确定",
            "模块缓存目录",
        ),
        super::env_fallback(
            "GOENV",
            Some(goenv.clone()),
            "%APPDATA%\\go\\env（默认）",
            "go env -w 写入的配置文件",
        ),
    ];

    // 系统自带的 Go。
    let (base_ver, base_date) = version_file(Path::new(&goroot));
    let base_ver = base_ver.or_else(|| {
        proc::run("go", &["version"], &[("GOTOOLCHAIN", "local")])
            .ok()
            .and_then(|o| o.stdout.split_whitespace().nth(2).map(str::to_string))
    });
    st.manager_version = base_ver.clone();
    if let Some(ver) = &base_ver {
        st.installed.push(Installed {
            version: ver.clone(),
            key: "local".to_string(),
            remove_key: None,
            active: false,
            default: true,
            removable: false,
            path: Some(goroot.clone()),
            date: base_date,
            installed_at: None,
            note: Some("系统安装（GOROOT）".to_string()),
        });
    }

    // 模块缓存里已下载的工具链。
    let cache_root = PathBuf::from(&modcache).join("golang.org");
    if let Ok(entries) = fs::read_dir(&cache_root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(ver) = cache_version(&name) else {
                continue;
            };
            let (file_ver, date) = version_file(&entry.path());
            st.installed.push(Installed {
                version: file_ver.unwrap_or_else(|| ver.clone()),
                key: ver.clone(),
                remove_key: Some(entry.path().display().to_string()),
                active: false,
                default: false,
                removable: true,
                path: Some(entry.path().display().to_string()),
                date,
                installed_at: None,
                note: Some("已下载的工具链（模块缓存）".to_string()),
            });
        }
    }
    st.installed.sort_by(|a, b| {
        version::parse(&b.version)
            .cmp(&version::parse(&a.version))
            .then_with(|| a.key.cmp(&b.key))
    });

    let setting =
        goenv_value(Path::new(&goenv), "GOTOOLCHAIN").unwrap_or_else(|| "auto".to_string());
    st.setting = Some(setting.clone());
    st.setting_note = Some("GOTOOLCHAIN（go env -w 写入 GOENV 文件）".to_string());

    let active = if setting == "auto" || setting == "local" {
        st.installed.iter().position(|i| i.key == "local")
    } else {
        st.installed.iter().position(|i| i.key == setting)
    };
    if let Some(i) = active {
        st.installed[i].active = true;
    }
    st.active = active.and_then(|i| st.installed.get(i)).map(|i| i.version.clone());
    st.active_key = active.and_then(|i| st.installed.get(i)).map(|i| i.key.clone());

    match setting.as_str() {
        "auto" => {
            st.note = Some(
                "auto：默认使用系统安装的 Go，遇到 go.mod 要求更高版本时自动下载并切换".to_string(),
            );
        }
        "local" => st.note = Some("local：始终使用系统安装的 Go，不自动切换".to_string()),
        other if other.starts_with("go") => {
            if active.is_none() {
                st.note = Some(format!("GOTOOLCHAIN={other} 尚未下载，下次运行 go 时会自动下载"));
            }
        }
        other => st.note = Some(format!("GOTOOLCHAIN={other}")),
    }
    // 备用：平台信息目前只用于提示，工具链模块列表按 windows-amd64 查询。
    let _ = platform;
    st
}

pub fn remote() -> Fetched {
    let mut warnings = Vec::new();

    let mut html = None;
    let mut last_error = String::new();
    for url in RELEASES_URLS {
        match http::get(url) {
            Ok(text) => {
                html = Some(text);
                break;
            }
            Err(e) => last_error = e,
        }
    }
    let Some(html) = html else {
        return (Vec::new(), Some(last_error));
    };

    let mut out: Vec<Remote> = parse_releases(&html)
        .into_iter()
        .map(|(ver, date)| {
            let pre = version::is_prerelease(&ver);
            Remote {
                title: format!("go{ver}"),
                key: format!("go{ver}"),
                version: format!("go{ver}"),
                date: Some(date),
                channel: if pre { Channel::Prerelease } else { Channel::Stable },
                note: None,
                security: false,
            }
        })
        .collect();
    if out.is_empty() {
        return (out, Some("Go 发布页里没有解析到版本".to_string()));
    }

    // 发布页上列了、但官方没有发布工具链模块的版本（go1.0.1 ~ go1.2.1）切不过去，去掉。
    match toolchain_versions() {
        Ok(available) => {
            let before = out.len();
            out.retain(|r| available.contains(r.version.trim_start_matches("go")));
            if out.len() < before {
                warnings.push(format!(
                    "有 {} 个早期版本（go1 ~ go1.2.1）官方没有提供工具链，无法切换，已隐藏",
                    before - out.len()
                ));
            }
        }
        Err(e) => warnings.push(format!("工具链列表获取失败，无法排除不可切换的早期版本：{e}")),
    }

    out.sort_by(|a, b| version::parse(&b.version).cmp(&version::parse(&a.version)));
    (out, (!warnings.is_empty()).then(|| warnings.join("；")))
}

/// 官方工具链模块里实际有哪些稳定版（windows-amd64）。
fn toolchain_versions() -> Result<HashSet<String>, String> {
    let mut last_error = String::new();
    for url in TOOLCHAIN_LIST_URLS {
        match http::get(url) {
            Ok(text) => {
                let mut set = HashSet::new();
                for line in text.lines() {
                    let line = line.trim();
                    let Some(rest) = line.strip_prefix("v0.0.1-go") else {
                        continue;
                    };
                    let Some(cut) = rest.find(".windows-amd64") else {
                        continue;
                    };
                    if rest[..cut].bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                        set.insert(rest[..cut].to_string());
                    }
                }
                if !set.is_empty() {
                    return Ok(set);
                }
                last_error = format!("{url}：列表为空");
            }
            Err(e) => last_error = e,
        }
    }
    Err(last_error)
}

/// 发布说明页里 `<p id="go1.27.5"> go1.27.5 (released 2026-12-08)` 这样的条目。
fn parse_releases(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut rest = html;
    while let Some(pos) = rest.find("id=\"go") {
        // 跳过 `id="go`，后面就是版本号，直到下一个引号。
        let tail = &rest[pos + 6..];
        let Some(quote) = tail.find('"') else {
            break;
        };
        let ver = &tail[..quote];
        // 只在这个条目的范围内找日期，避免配到下一个条目的日期上。
        let next = tail[quote..]
            .find("id=\"go")
            .map_or(tail.len(), |p| quote + p);
        let window = &tail[quote..next];
        // 只认纯数字版本号（1、1.21、1.27.5）；`go1.27.minor` 这类小节标题不是版本。
        if ver.as_bytes().first().is_some_and(u8::is_ascii_digit)
            && ver.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && let Some(at) = window.find("(released ")
        {
            let date = &window[at + 10..];
            if let Some(date) = date.get(..10)
                && version::is_date(date)
                && seen.insert(ver.to_string())
            {
                out.push((ver.to_string(), date.to_string()));
            }
        }
        rest = tail;
    }
    out
}

/// 删除模块缓存里的一个工具链：解压目录和下载缓存里的对应文件。
pub fn remove_steps(dir: &str) -> Vec<Step> {
    let mut paths = vec![PathBuf::from(dir)];
    if let Some(name) = Path::new(dir).file_name().and_then(|n| n.to_str())
        && let Some(parent) = Path::new(dir).parent().and_then(|p| p.parent())
    {
        let downloads = parent
            .join("cache")
            .join("download")
            .join("golang.org")
            .join("toolchain")
            .join("@v");
        if let Ok(entries) = fs::read_dir(&downloads) {
            for entry in entries.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                if file.starts_with(name) {
                    paths.push(entry.path());
                }
            }
        }
    }
    vec![Step::Remove(paths)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_go_release_page() {
        let html = "<p id=\"go1.27.5\">\n go1.27.5\n (released 2026-12-08)\n includes\n</p>\n<a href=\"#go1.27.4\">go1.27.4</a>\n<p id=\"go1.21.0\">go1.21.0 (released 2023-08-08)</p>\n<p id=\"go1.20.14\">go1.20.14</p>\n<p id=\"go1.19\">go1.19 (released 2022-02-01)</p>";
        let list = parse_releases(html);
        assert_eq!(
            list,
            vec![
                ("1.27.5".to_string(), "2026-12-08".to_string()),
                ("1.21.0".to_string(), "2023-08-08".to_string()),
                ("1.19".to_string(), "2022-02-01".to_string()),
            ]
        );
    }

    #[test]
    fn skips_section_headings() {
        let html = "<h3 id=\"go1.27.minor\">Minor revisions</h3>\n<p id=\"go1.27.5\"> go1.27.5 (released 2026-12-08)</p>\n<h3 id=\"go1.minor\">Minor revisions</h3>\n<p id=\"go1.21.0\">go1.21.0 (released 2023-08-08)</p>";
        assert_eq!(
            parse_releases(html),
            vec![
                ("1.27.5".to_string(), "2026-12-08".to_string()),
                ("1.21.0".to_string(), "2023-08-08".to_string()),
            ]
        );
    }

    #[test]
    fn reads_goenv_file() {
        let dir = std::env::temp_dir().join(format!("local-dev-goenv-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("env");
        fs::write(&file, "GO111MODULE=on\n# comment\nGOTOOLCHAIN=go1.26.3\n").unwrap();
        assert_eq!(goenv_value(&file, "GOTOOLCHAIN").as_deref(), Some("go1.26.3"));
        assert_eq!(goenv_value(&file, "GOPROXY"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_toolchain_cache_names() {
        assert_eq!(
            cache_version("toolchain@v0.0.1-go1.26.3.windows-amd64").as_deref(),
            Some("go1.26.3")
        );
        assert_eq!(
            cache_version("toolchain@v0.0.1-go1.24.0.linux-amd64").as_deref(),
            Some("go1.24.0")
        );
        assert_eq!(cache_version("x"), None);
    }
}
