//! 各环境的探测、远程版本列表、操作命令。
//!
//! 每个子模块只负责一种环境：
//! - `detect()`：只读地探测本机状态（含版本管理器自身）；
//! - `remote()`：获取可安装版本及发布日期；
//! - `manager_remote()`：获取版本管理器自身的最新版本；
//! - `steps()`：把用户操作翻译成要执行的命令。

pub mod bun;
pub mod go;
pub mod nvm;
pub mod rust;
pub mod uv;

use std::path::{Path, PathBuf};

use crate::model::{Action, EnvVar, Lang, LangState, ManagerRemote, Remote, SourceInfo};

/// 一条要执行的外部命令。
pub struct Cmd {
    pub exe: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
}

impl Cmd {
    pub fn new(exe: &str, args: &[&str]) -> Cmd {
        Cmd {
            exe: exe.to_string(),
            args: args.iter().map(|s| s.to_string()).collect(),
            env: Vec::new(),
            cwd: None,
        }
    }

    pub fn env(mut self, key: &str, value: impl Into<String>) -> Cmd {
        self.env.push((key.to_string(), value.into()));
        self
    }

    /// 在用户主目录下运行，避开项目目录里的版本覆盖（go.mod、rust-toolchain.toml 等）。
    pub fn at_home(self) -> Cmd {
        Cmd {
            cwd: Some(home()),
            ..self
        }
    }

    /// 供界面显示的命令行。
    pub fn display(&self) -> String {
        let mut line = self.exe.clone();
        for arg in &self.args {
            line.push(' ');
            if arg.contains(' ') {
                line.push_str(&format!("\"{arg}\""));
            } else {
                line.push_str(arg);
            }
        }
        for (key, value) in &self.env {
            if !value.is_empty() {
                line = format!("{key}={value} {line}");
            }
        }
        line
    }
}

/// 一个执行步骤：运行命令、删除文件，或替换 bun.exe。
pub enum Step {
    Run(Cmd),
    Remove(Vec<PathBuf>),
    /// Bun 没有"安装指定版本"的命令：从 npm 镜像取对应版本的 bun.exe 替换当前文件。
    BunReplace { version: String },
}

#[cfg(test)]
impl Step {
    pub fn display(&self) -> String {
        match self {
            Step::Run(cmd) => cmd.display(),
            Step::Remove(paths) => paths
                .iter()
                .map(|p| format!("删除 {}", p.display()))
                .collect::<Vec<_>>()
                .join("\n"),
            Step::BunReplace { version } => format!("下载并替换 bun {version} 的可执行文件"),
        }
    }
}

/// 读取 TOML 配置；文件不存在或格式不对时返回 `None`。
pub fn read_toml(path: &Path) -> Option<toml::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    text.parse().ok()
}

/// 源配置文件最多展示这么多字节。
const SOURCE_PREVIEW_LIMIT: usize = 64 * 1024;

/// 生成源配置快照：摘要、文件路径，以及文件原文（界面只读展示用）。
pub fn source_snapshot(file: PathBuf, summary: String) -> SourceInfo {
    let exists = file.is_file();
    let (content, error) = if exists {
        match std::fs::read(&file) {
            Ok(bytes) => {
                let mut text = String::from_utf8_lossy(&bytes).into_owned();
                if text.len() > SOURCE_PREVIEW_LIMIT {
                    let mut cut = SOURCE_PREVIEW_LIMIT;
                    while cut > 0 && !text.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    text.truncate(cut);
                    text.push_str("\n…（文件过大，只显示前 64 KB）");
                }
                (Some(text), None)
            }
            Err(e) => (None, Some(format!("读取失败：{e}"))),
        }
    } else {
        (None, None)
    };
    SourceInfo {
        summary,
        file,
        exists,
        content,
        error,
    }
}

/// 远程列表，以及获取过程中的警告（部分数据源失败时）。
pub type Fetched = (Vec<Remote>, Option<String>);

/// 用户主目录。
pub fn home() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(profile);
    }
    if let (Some(drive), Some(path)) = (std::env::var_os("HOMEDRIVE"), std::env::var_os("HOMEPATH"))
    {
        return PathBuf::from(drive).join(path);
    }
    std::env::temp_dir()
}

/// 读取一个环境变量；空值按未设置处理。
pub fn env_var(name: &str, default: &str, note: &str) -> EnvVar {
    let value = std::env::var(name).ok().filter(|value| !value.is_empty());
    EnvVar {
        from_env: value.is_some(),
        name: name.to_string(),
        value,
        default: default.to_string(),
        note: note.to_string(),
    }
}

/// 同上；环境变量没有设置时，用工具自己读出的生效值（如 `go env`）补上。
pub fn env_fallback(name: &str, fallback: Option<String>, default: &str, note: &str) -> EnvVar {
    let mut var = env_var(name, default, note);
    if var.value.is_none() {
        var.value = fallback.filter(|value| !value.is_empty());
        var.from_env = false;
    }
    var
}

/// 探测本机状态。只读，不改动任何东西。
pub fn detect(lang: Lang) -> LangState {
    match lang {
        Lang::Rust => rust::detect(),
        Lang::Go => go::detect(),
        Lang::Uv => uv::detect(),
        Lang::Nvm => nvm::detect(),
        Lang::Bun => bun::detect(),
    }
}

/// 获取可安装的版本及发布日期。
pub fn remote(lang: Lang) -> Fetched {
    match lang {
        Lang::Rust => rust::remote(),
        Lang::Go => go::remote(),
        Lang::Uv => uv::remote(),
        Lang::Nvm => nvm::remote(),
        Lang::Bun => bun::remote(),
    }
}

/// 获取版本管理器自身的最新版本。
pub fn manager_remote(lang: Lang) -> Result<ManagerRemote, String> {
    match lang {
        Lang::Uv => uv::manager_remote(),
        Lang::Nvm => nvm::manager_remote(),
        Lang::Bun => bun::manager_remote(),
        Lang::Rust | Lang::Go => Err("这个环境没有单独的版本管理器升级".to_string()),
    }
}

/// 官方安装脚本（仅在没找到管理器时才会执行）。
fn install_script(url: &str) -> Cmd {
    Cmd::new(
        "powershell",
        &[
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &format!("irm {url} | iex"),
        ],
    )
}

/// 把用户操作翻译成执行步骤。
pub fn steps(action: &Action) -> Vec<Step> {
    let run = |cmd: Cmd| vec![Step::Run(cmd.at_home())];
    match action {
        Action::Install { lang, key, .. } => match lang {
            Lang::Uv => run(Cmd::new("uv", &["python", "install", key])),
            Lang::Nvm => run(Cmd::new("nvm", &["install", key])),
            Lang::Rust => run(Cmd::new("rustup", &["toolchain", "install", key])),
            Lang::Go => run(Cmd::new("go", &["version"]).env("GOTOOLCHAIN", key.clone())),
            // Bun 只有一个版本，安装就是替换，走 InstallUse。
            Lang::Bun => Vec::new(),
        },
        Action::InstallUse { lang, key, version } => match lang {
            Lang::Uv => run(Cmd::new("uv", &["python", "install", key])),
            Lang::Nvm => run(Cmd::new("nvm", &["install", key])),
            Lang::Rust => run(Cmd::new("rustup", &["toolchain", "install", key])),
            Lang::Go => run(Cmd::new("go", &["version"]).env("GOTOOLCHAIN", key.clone())),
            Lang::Bun => vec![Step::BunReplace {
                version: version.clone(),
            }],
        },
        Action::Use { lang, key, .. } => match lang {
            // Python 用解释器的实际路径来固定，避免同版本号下选错安装。
            Lang::Uv => run(Cmd::new(
                "uv",
                &["python", "pin", "--global", "--no-project", "--resolved", key],
            )),
            Lang::Nvm => run(Cmd::new("nvm", &["use", key])),
            Lang::Rust => run(Cmd::new("rustup", &["default", key])),
            Lang::Go => run(Cmd::new("go", &["env", "-w", &format!("GOTOOLCHAIN={key}")])),
            Lang::Bun => Vec::new(),
        },
        Action::Update { lang, key, .. } => match lang {
            Lang::Rust => run(Cmd::new("rustup", &["update", key])),
            _ => Vec::new(),
        },
        Action::Uninstall { lang, key, .. } => match lang {
            Lang::Uv => run(Cmd::new("uv", &["python", "uninstall", key])),
            Lang::Nvm => run(Cmd::new("nvm", &["uninstall", key])),
            Lang::Rust => run(Cmd::new("rustup", &["toolchain", "uninstall", key])),
            Lang::Go => go::remove_steps(key),
            Lang::Bun => Vec::new(),
        },
        Action::Restore { lang } => match lang {
            Lang::Uv => run(Cmd::new("uv", &["python", "pin", "--global", "--rm"])),
            Lang::Rust => run(Cmd::new("rustup", &["default", "stable"])),
            Lang::Go => run(Cmd::new("go", &["env", "-w", "GOTOOLCHAIN=auto"])),
            Lang::Nvm | Lang::Bun => Vec::new(),
        },
        Action::UpdateManager { lang } => match lang {
            Lang::Uv => run(Cmd::new("uv", &["self", "update"])),
            Lang::Bun => run(Cmd::new("bun", &["upgrade"])),
            // nvm-windows 只能重新运行安装程序；界面里给下载链接。
            Lang::Nvm | Lang::Rust | Lang::Go => Vec::new(),
        },
        Action::InstallManager { lang } => match lang {
            Lang::Uv => run(install_script("https://astral.sh/uv/install.ps1")),
            Lang::Bun => run(install_script("https://bun.sh/install.ps1")),
            Lang::Nvm | Lang::Rust | Lang::Go => Vec::new(),
        },
    }
}

/// "安装并切换"成功后要接着执行的切换操作。
/// uv 需要先重新探测，才能拿到新安装解释器的路径。
pub fn follow_up(action: &Action) -> Option<Action> {
    let Action::InstallUse { lang, key, version } = action else {
        return None;
    };
    match lang {
        Lang::Uv => {
            let state = uv::detect();
            let found = state
                .installed
                .iter()
                .find(|i| i.remove_key.as_deref() == Some(key.as_str()))
                .or_else(|| state.installed.iter().find(|i| i.version == *version))?;
            Some(Action::Use {
                lang: *lang,
                key: found.key.clone(),
                version: found.version.clone(),
            })
        }
        Lang::Bun => None,
        _ => Some(Action::Use {
            lang: *lang,
            key: key.clone(),
            version: version.clone(),
        }),
    }
}

/// 操作的中文说明，用于日志和输出抽屉的标题。
pub fn describe(action: &Action) -> String {
    match action {
        Action::Install { version, .. } => format!("安装 {version}（不切换）"),
        Action::InstallUse { lang, version, .. } => match lang {
            Lang::Bun => format!("换成 Bun {version}"),
            _ => format!("安装并切换到 {version}"),
        },
        Action::Use { version, .. } => format!("切换到 {version}"),
        Action::Update { key, .. } => format!("更新 {key} 通道"),
        Action::Uninstall { version, .. } => format!("卸载 {version}"),
        Action::Restore { lang } => match lang {
            Lang::Uv => "取消全局 pin（恢复 uv 自动解析）".to_string(),
            Lang::Rust => "把默认工具链恢复为 stable".to_string(),
            Lang::Go => "把 GOTOOLCHAIN 恢复为 auto".to_string(),
            Lang::Nvm | Lang::Bun => "恢复默认".to_string(),
        },
        Action::UpdateManager { lang } => format!("更新 {}", lang.manager()),
        Action::InstallManager { lang } => format!("安装 {}", lang.manager()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd_text(action: &Action) -> String {
        steps(action)
            .iter()
            .map(|s| s.display())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn manager_updates_use_their_own_commands() {
        assert_eq!(
            cmd_text(&Action::UpdateManager { lang: Lang::Uv }),
            "uv self update"
        );
        assert_eq!(
            cmd_text(&Action::UpdateManager { lang: Lang::Bun }),
            "bun upgrade"
        );
        // nvm-windows 不能自更新，只给出下载说明。
        assert!(steps(&Action::UpdateManager { lang: Lang::Nvm }).is_empty());
    }

    #[test]
    fn bun_version_switches_replace_the_executable() {
        let action = Action::InstallUse {
            lang: Lang::Bun,
            key: "1.4.5".to_string(),
            version: "1.4.5".to_string(),
        };
        let steps = steps(&action);
        assert_eq!(steps.len(), 1);
        assert!(matches!(&steps[0], Step::BunReplace { version } if version == "1.4.5"));
        assert!(follow_up(&action).is_none());
    }

    #[test]
    fn installing_a_missing_manager_uses_the_official_script() {
        let text = cmd_text(&Action::InstallManager { lang: Lang::Uv });
        assert!(text.contains("https://astral.sh/uv/install.ps1"), "{text}");
        let text = cmd_text(&Action::InstallManager { lang: Lang::Bun });
        assert!(text.contains("https://bun.sh/install.ps1"), "{text}");
        assert!(steps(&Action::InstallManager { lang: Lang::Nvm }).is_empty());
    }

    #[test]
    fn uv_install_and_pin_use_the_uv_keys() {
        let action = Action::InstallUse {
            lang: Lang::Uv,
            key: "3.13.7".to_string(),
            version: "3.13.7".to_string(),
        };
        assert_eq!(cmd_text(&action), "uv python install 3.13.7");
        let action = Action::Use {
            lang: Lang::Uv,
            key: "C:\\uv\\python\\python.exe".to_string(),
            version: "3.13.7".to_string(),
        };
        assert_eq!(
            cmd_text(&action),
            "uv python pin --global --no-project --resolved C:\\uv\\python\\python.exe"
        );
    }
}
