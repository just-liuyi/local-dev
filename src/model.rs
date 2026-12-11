//! 数据模型：语言（及其版本管理器）、已安装版本、可安装版本、用户操作。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use cpui::{Bitmap, Color};

/// 本工具管理的五套环境。uv 管 Python、nvm 管 Node.js，Bun 自己管自己。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lang {
    Rust,
    Go,
    Uv,
    Nvm,
    Bun,
}

impl Lang {
    pub const ALL: [Lang; 5] = [Lang::Rust, Lang::Go, Lang::Uv, Lang::Nvm, Lang::Bun];

    pub fn index(self) -> usize {
        match self {
            Lang::Rust => 0,
            Lang::Go => 1,
            Lang::Uv => 2,
            Lang::Nvm => 3,
            Lang::Bun => 4,
        }
    }

    /// 侧边栏和标题里的名字。uv / nvm 展示的是管理器本身，不是它管的运行时。
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::Go => "Go",
            Lang::Uv => "uv",
            Lang::Nvm => "nvm",
            Lang::Bun => "Bun",
        }
    }

    /// 被管理的运行时名字，用在"已安装 Python"这类文案里。
    pub fn lang_name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::Go => "Go",
            Lang::Uv => "Python",
            Lang::Nvm => "Node.js",
            Lang::Bun => "Bun",
        }
    }

    /// 版本管理器名。
    pub fn manager(self) -> &'static str {
        match self {
            Lang::Rust => "rustup",
            Lang::Go => "go",
            Lang::Uv => "uv",
            Lang::Nvm => "nvm",
            Lang::Bun => "bun",
        }
    }

    #[cfg(test)]
    pub fn slug(self) -> &'static str {
        match self {
            Lang::Rust => "rust",
            Lang::Go => "go",
            Lang::Uv => "uv",
            Lang::Nvm => "nvm",
            Lang::Bun => "bun",
        }
    }

    /// 官方标志，侧边栏和标题栏用。第一次用到时解码，之后复用。
    pub fn logo(self) -> Option<&'static Bitmap> {
        static LOGOS: OnceLock<[Option<Bitmap>; 5]> = OnceLock::new();
        LOGOS
            .get_or_init(|| Lang::ALL.map(|lang| Bitmap::from_png(lang.logo_png()).ok()))
            .get(self.index())?
            .as_ref()
    }

    fn logo_png(self) -> &'static [u8] {
        match self {
            Lang::Rust => include_bytes!("../assets/rust.png"),
            Lang::Go => include_bytes!("../assets/go.png"),
            Lang::Uv => include_bytes!("../assets/uv.png"),
            Lang::Nvm => include_bytes!("../assets/nvm.png"),
            Lang::Bun => include_bytes!("../assets/bun.png"),
        }
    }

    /// 每种语言的主色，取自设计稿。
    pub fn accent(self) -> Color {
        Color::hex(match self {
            Lang::Rust => 0xb7410e,
            Lang::Go => 0x00809e,
            Lang::Uv => 0x3a6fb0,
            Lang::Nvm => 0x3c873a,
            Lang::Bun => 0xb0487a,
        })
    }

    /// uv / nvm 的主卡片展示管理器自身的版本、路径和更新方式。
    pub fn manager_centric(self) -> bool {
        matches!(self, Lang::Uv | Lang::Nvm)
    }

    /// 是否需要去网上查管理器自身的最新版本。
    pub fn fetches_manager(self) -> bool {
        matches!(self, Lang::Uv | Lang::Nvm | Lang::Bun)
    }

    pub fn from_slug(s: &str) -> Option<Lang> {
        match s.to_ascii_lowercase().as_str() {
            "rust" | "rs" | "rustup" => Some(Lang::Rust),
            "go" | "golang" => Some(Lang::Go),
            "uv" | "python" | "py" => Some(Lang::Uv),
            "nvm" | "node" | "nodejs" | "js" => Some(Lang::Nvm),
            "bun" => Some(Lang::Bun),
            _ => None,
        }
    }
}

/// 管理器自身可升级到的最新版本。
#[derive(Clone, Debug, Default)]
pub struct ManagerRemote {
    pub latest: Option<String>,
    pub date: Option<String>,
}

/// `key` 是 rustup 的通道名（stable / beta / nightly）而不是具体版本号。
pub fn is_channel_key(key: &str) -> bool {
    matches!(key, "stable" | "beta" | "nightly")
}

/// 某个环境当前的软件源（镜像），以及对应的配置文件。
#[derive(Clone, Debug)]
pub struct SourceInfo {
    /// 当前生效的源，如 `GOPROXY=https://…`。
    pub summary: String,
    /// 读取这个源的配置文件（即使文件还没创建）。
    pub file: PathBuf,
    pub exists: bool,
    /// 配置文件原文，仅供界面只读展示和复制。
    pub content: Option<String>,
    /// 文件存在但读取失败时的原因。
    pub error: Option<String>,
}

/// 一条与这种环境相关的环境变量。
#[derive(Clone, Debug)]
pub struct EnvVar {
    pub name: String,
    /// 当前生效的值；`None` 表示没有设置。
    pub value: Option<String>,
    /// 值是否直接来自环境变量。为 `false` 时是工具自己读出的生效值（如 `go env`）。
    pub from_env: bool,
    /// 没有设置时的默认值或默认行为。
    pub default: String,
    /// 这个变量的用途。
    pub note: String,
}

/// 一个已安装的版本。
#[derive(Clone, Debug)]
pub struct Installed {
    /// 显示用版本号，如 `3.13.7`、`24.18.0`、`1.95.0`、`go1.27.0`。
    pub version: String,
    /// 管理器命令使用的标识（uv 解释器路径、nvm 版本号、rustup 工具链名、Go 工具链名）。
    pub key: String,
    /// 卸载命令使用的标识；`None` 表示不能由管理器卸载。
    pub remove_key: Option<String>,
    /// 当前正在使用。
    pub active: bool,
    /// 是管理器的默认项（rustup default、Go 的系统自带等）。
    pub default: bool,
    /// 能否由管理器卸载。
    pub removable: bool,
    pub path: Option<String>,
    /// 发布日期 `YYYY-MM-DD`，已知时。
    pub date: Option<String>,
    /// 安装日期 `YYYY-MM-DD`，已知时。
    pub installed_at: Option<String>,
    pub note: Option<String>,
}

/// 一个可安装的版本。
#[derive(Clone, Debug)]
pub struct Remote {
    /// 显示名；通常等于 `version`，通道条目则是通道名（stable / beta / nightly）。
    pub title: String,
    pub version: String,
    /// 安装命令使用的标识。
    pub key: String,
    /// 发布日期 `YYYY-MM-DD`。
    pub date: Option<String>,
    pub channel: Channel,
    pub note: Option<String>,
    pub security: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
    Stable,
    Lts,
    Prerelease,
    Beta,
    Nightly,
}

impl Channel {
    /// 是否属于"预发布"，默认不在列表里显示。
    pub fn is_prerelease(self) -> bool {
        matches!(self, Channel::Prerelease | Channel::Beta | Channel::Nightly)
    }
}

/// 一种环境的本机状态与远程列表。
#[derive(Clone, Debug)]
pub struct LangState {
    pub lang: Lang,
    /// 管理器自身版本。
    pub manager_version: Option<String>,
    pub manager_path: Option<String>,
    /// 管理器最新版本与发布日期（在线查询）。
    pub manager_latest: Option<String>,
    pub manager_date: Option<String>,
    /// 管理器的安装方式，如"独立安装器"。
    pub manager_via: Option<String>,
    /// 能自动执行时的更新命令，如 `uv self update`。
    pub manager_update: Option<String>,
    /// 不能自动执行时的更新说明，如"下载 nvm-setup.exe 覆盖安装"。
    pub manager_update_note: Option<String>,
    pub manager_error: Option<String>,
    pub manager_fetching: bool,
    /// 当前使用的版本（显示用）。
    pub active: Option<String>,
    /// 当前使用版本的标识。
    pub active_key: Option<String>,
    /// 默认设置的原值：Python 的全局 pin、Go 的 GOTOOLCHAIN、rustup 的默认工具链。
    pub setting: Option<String>,
    /// 默认设置的文字说明。
    pub setting_note: Option<String>,
    /// 补充说明。
    pub note: Option<String>,
    /// 当前的软件源与它的配置文件。
    pub source: Option<SourceInfo>,
    /// 与这种环境相关的环境变量（当前生效值及默认行为）。
    pub env: Vec<EnvVar>,
    /// 探测失败的原因。
    pub error: Option<String>,
    pub installed: Vec<Installed>,
    pub remote: Vec<Remote>,
    pub remote_loaded: bool,
    pub remote_error: Option<String>,
    pub detecting: bool,
    pub fetching: bool,
}

impl LangState {
    pub fn new(lang: Lang) -> LangState {
        LangState {
            lang,
            manager_version: None,
            manager_path: None,
            manager_latest: None,
            manager_date: None,
            manager_via: None,
            manager_update: None,
            manager_update_note: None,
            manager_error: None,
            manager_fetching: false,
            active: None,
            active_key: None,
            setting: None,
            setting_note: None,
            note: None,
            source: None,
            env: Vec::new(),
            error: None,
            installed: Vec::new(),
            remote: Vec::new(),
            remote_loaded: false,
            remote_error: None,
            detecting: false,
            fetching: false,
        }
    }

    /// 管理器是否在本机找到。
    pub fn manager_found(&self) -> bool {
        self.manager_path.is_some() || self.manager_version.is_some()
    }

    /// 管理器自身是否有新版本可用。
    pub fn manager_updatable(&self) -> bool {
        match (&self.manager_version, &self.manager_latest) {
            (Some(now), Some(latest)) => crate::version::parse(latest) > crate::version::parse(now),
            _ => false,
        }
    }

    /// 管理器更新方式的文字。
    pub fn manager_update_text(&self) -> Option<&str> {
        self.manager_update
            .as_deref()
            .or(self.manager_update_note.as_deref())
    }

    /// 主卡片上"默认 / 当前"那一行的标题。
    pub fn default_label(&self) -> &'static str {
        match self.lang {
            Lang::Rust => "rustup 默认工具链",
            Lang::Go => "GOTOOLCHAIN",
            Lang::Uv => "默认 Python",
            Lang::Nvm => "当前 Node.js",
            Lang::Bun => "可执行文件",
        }
    }

    /// 主卡片上"默认 / 当前"那一行的值。
    pub fn default_value(&self) -> Option<String> {
        match self.lang {
            Lang::Uv => self
                .installed
                .iter()
                .find(|i| i.active)
                .and_then(|i| i.path.as_deref())
                .map(python_dir_name)
                .or_else(|| self.active.clone()),
            Lang::Nvm => self.active.clone(),
            Lang::Bun => self
                .manager_path
                .as_deref()
                .map(|p| {
                    Path::new(p)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.to_string())
                })
                .or_else(|| Some("bun.exe".to_string())),
            Lang::Rust => self.setting.clone().or_else(|| self.active.clone()),
            Lang::Go => self.setting.clone(),
        }
    }

    /// 普通主卡片里展示的路径。
    pub fn hero_path(&self) -> Option<&str> {
        match self.lang {
            Lang::Rust => self
                .installed
                .iter()
                .find(|i| i.active)
                .or_else(|| self.installed.iter().find(|i| i.default))
                .and_then(|i| i.path.as_deref()),
            Lang::Go => self
                .installed
                .iter()
                .find(|i| i.key == "local")
                .and_then(|i| i.path.as_deref()),
            Lang::Bun => self.manager_path.as_deref(),
            Lang::Uv | Lang::Nvm => self.manager_path.as_deref(),
        }
    }

    /// 这个已安装版本能否切换为当前使用。
    pub fn can_use(&self, item: &Installed) -> bool {
        match self.lang {
            Lang::Uv | Lang::Nvm => !item.active,
            Lang::Rust => !item.default,
            // Bun 同一时间只有一个版本，换成别的版本走"替换"。
            Lang::Bun => false,
            // auto / local 下用的就是系统自带的 Go（local），没有可切换的。
            Lang::Go => match self.setting.as_deref() {
                Some("auto") | Some("local") | None => item.key != "local",
                Some(setting) => setting != item.key,
            },
        }
    }

    /// 可安装列表到手后，补上已安装版本缺失的发布日期。
    /// 本机探测通常拿不到发布日期（Node、Python），发布日期只在远程列表里有。
    pub fn backfill_dates(&mut self) {
        if self.remote.is_empty() {
            return;
        }
        for item in &mut self.installed {
            if item.date.is_none()
                && let Some(r) = self.remote.iter().find(|r| r.version == item.version)
            {
                item.date = r.date.clone();
            }
        }
    }

    /// 这个已安装版本能否卸载。
    pub fn can_uninstall(&self, item: &Installed) -> bool {
        match self.lang {
            // 正在使用的版本不能卸载；nvm 至少留一个。
            Lang::Uv => item.removable && !item.active,
            Lang::Nvm => item.removable && !item.active && self.installed.len() > 1,
            Lang::Rust => item.removable,
            Lang::Bun => false,
            Lang::Go => item.removable && self.setting.as_deref() != Some(item.key.as_str()),
        }
    }

    /// 远程条目是否已安装，返回对应的已安装项。
    pub fn find_installed(&self, key: &str, version: &str) -> Option<&Installed> {
        let exact = self
            .installed
            .iter()
            .find(|i| i.key == key || i.remove_key.as_deref() == Some(key));
        if exact.is_some() {
            return exact;
        }
        // stable / beta / nightly：按通道匹配，如 `stable-x86_64-…` 属于 stable。
        if is_channel_key(key) {
            return self.installed.iter().find(|i| i.key.split('-').next() == Some(key));
        }
        // 版本号相同的也算已安装：Rust 的 `1.100.1` 对应 `1.100.1-x86_64-…`，
        // uv 的 `cpython-3.13.7-…` 和系统解释器也能对上。
        let plain = key.starts_with(|c: char| c.is_ascii_digit()) || key.starts_with("cpython-");
        plain
            .then(|| self.installed.iter().find(|i| i.version == version))
            .flatten()
            // Go 的系统自带工具链（local）就是同版本的那个。
            .or_else(|| self.installed.iter().find(|i| i.key == "local" && i.version == version))
    }
}

/// `…\cpython-3.13.7-windows-x86_64-none\python.exe` → `cpython-3.13.7-windows-x86_64-none`。
fn python_dir_name(path: &str) -> String {
    let p = Path::new(path);
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or(path);
    if name.eq_ignore_ascii_case("python.exe") {
        if let Some(dir) = p.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str()) {
            return dir.to_string();
        }
    }
    name.to_string()
}

/// 用户可以发起的操作。`key` 是管理器命令使用的标识。
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// 只安装，不改变当前使用。
    Install { lang: Lang, key: String, version: String },
    /// 安装并切换为当前使用。
    InstallUse { lang: Lang, key: String, version: String },
    /// 切换到已安装的版本。
    Use { lang: Lang, key: String, version: String },
    /// 更新通道工具链（rustup update）。
    Update { lang: Lang, key: String, version: String },
    /// 卸载。
    Uninstall { lang: Lang, key: String, version: String },
    /// 恢复默认（取消 uv 全局 pin、GOTOOLCHAIN=auto）。
    Restore { lang: Lang },
    /// 更新版本管理器自身（`uv self update` / `bun upgrade`）。
    UpdateManager { lang: Lang },
    /// 安装版本管理器自身（官方安装脚本）。
    InstallManager { lang: Lang },
}

impl Action {
    pub fn lang(&self) -> Lang {
        match self {
            Action::Install { lang, .. }
            | Action::InstallUse { lang, .. }
            | Action::Use { lang, .. }
            | Action::Update { lang, .. }
            | Action::Uninstall { lang, .. }
            | Action::Restore { lang }
            | Action::UpdateManager { lang }
            | Action::InstallManager { lang } => *lang,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, version: &str) -> Installed {
        Installed {
            version: version.to_string(),
            key: key.to_string(),
            remove_key: Some(key.to_string()),
            active: false,
            default: false,
            removable: true,
            path: None,
            date: None,
            installed_at: None,
            note: None,
        }
    }

    fn remote(version: &str, date: &str) -> Remote {
        Remote {
            title: version.to_string(),
            version: version.to_string(),
            key: version.to_string(),
            date: Some(date.to_string()),
            channel: Channel::Stable,
            note: None,
            security: false,
        }
    }

    #[test]
    fn go_local_is_in_use_under_auto_and_local() {
        let mut st = LangState::new(Lang::Go);
        st.installed = vec![item("local", "go1.27.0"), item("go1.26.3", "go1.26.3")];
        for setting in ["auto", "local"] {
            st.setting = Some(setting.to_string());
            assert!(!st.can_use(&st.installed[0].clone()), "{setting}: local");
            assert!(st.can_use(&st.installed[1].clone()), "{setting}: go1.26.3");
        }
        // 正在用 go1.26.3 时，系统自带的那个可以切回去（写成 GOTOOLCHAIN=local）。
        st.setting = Some("go1.26.3".to_string());
        assert!(st.can_use(&st.installed[0].clone()));
        assert!(!st.can_use(&st.installed[1].clone()));
    }

    #[test]
    fn release_dates_are_filled_in_from_the_remote_list() {
        let mut st = LangState::new(Lang::Nvm);
        st.installed = vec![item("24.18.0", "24.18.0"), item("22.20.0", "22.20.0")];
        st.remote = vec![remote("24.18.0", "2026-07-15")];
        st.backfill_dates();
        assert_eq!(st.installed[0].date.as_deref(), Some("2026-07-15"));
        // 远程列表里没有的版本仍然是空的。
        assert_eq!(st.installed[1].date, None);
        // 探测已经拿到的日期不被覆盖。
        st.installed[1].date = Some("2024-01-01".to_string());
        st.remote.push(remote("22.20.0", "2025-01-01"));
        st.backfill_dates();
        assert_eq!(st.installed[1].date.as_deref(), Some("2024-01-01"));
    }

    #[test]
    fn finds_installed_by_key_channel_or_version() {
        let mut st = LangState::new(Lang::Rust);
        let stable = ["stable", "x86_64-pc-windows-msvc"].join("-");
        st.installed = vec![item(&stable, "1.99.0"), item("1.97.1", "1.97.1")];
        assert!(st.find_installed("stable", "1.100.1").is_some());
        assert!(st.find_installed("1.97.1", "1.97.1").is_some());
        // 版本号相同但标识指向特定工具链的，不能只凭版本号认定。
        assert!(st.find_installed("go1.99.0", "1.99.0").is_none());
        assert!(st.find_installed("1.95.0", "1.95.0").is_none());
    }

    #[test]
    fn manager_updates_only_when_the_remote_is_newer() {
        let mut st = LangState::new(Lang::Uv);
        st.manager_version = Some("0.13.13".to_string());
        st.manager_latest = Some("0.13.14".to_string());
        assert!(st.manager_updatable());
        st.manager_latest = Some("0.13.13".to_string());
        assert!(!st.manager_updatable());
        st.manager_latest = Some("0.9.0".to_string());
        assert!(!st.manager_updatable());
    }

    #[test]
    fn uv_python_directory_is_shown_instead_of_the_exe() {
        let mut st = LangState::new(Lang::Uv);
        let mut py = item(
            "C:\\Users\\x\\AppData\\Roaming\\uv\\python\\cpython-3.13.7-windows-x86_64-none\\python.exe",
            "3.13.7",
        );
        py.active = true;
        py.path = Some(py.key.clone());
        st.installed = vec![py];
        assert_eq!(
            st.default_value().as_deref(),
            Some("cpython-3.13.7-windows-x86_64-none")
        );
    }
}
