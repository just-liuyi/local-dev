//! 界面状态与窗口入口。
//!
//! 每帧先收后台消息，再声明整个界面，最后统一处理这一帧里用户触发的请求。

mod frame;
mod views;
mod worker;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use cpui::{Appearance, Options};

use crate::lang::{self, Step};
use crate::model::{Action, Lang, LangState};
use crate::proc::{self, LineKind};

use worker::{Msg, Notifier, Task};

/// 输出抽屉最多保留的行数。
const LOG_LIMIT: usize = 3000;

/// 已安装 / 可安装 / 环境配置。
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Tab {
    #[default]
    Installed,
    Remote,
    Env,
}

/// 可安装列表里的一行：通道、系列标题，或某个版本。
#[derive(Clone, Debug)]
pub enum AvailRow {
    /// Rust 的 stable / beta / nightly 通道条目，对应 `LangState::remote` 的下标。
    Channel { index: usize },
    /// 一个版本系列，如 `24.18.x`。
    Series {
        key: String,
        count: usize,
        installed: usize,
        latest: String,
    },
    /// 某个可安装版本，对应 `LangState::remote` 的下标。
    Version { index: usize, latest: bool },
}

/// 一种环境的界面状态：标签页、筛选、展开的系列、行内确认。
pub struct LangView {
    pub tab: Tab,
    pub search: String,
    pub prerelease: bool,
    /// 展开的版本系列。
    pub series_open: BTreeSet<String>,
    /// 第一次拿到列表时把第一个系列展开。
    pub series_ready: bool,
    /// 正在行内确认卸载的已安装项（`LangState::installed` 的下标）。
    pub confirm: Option<usize>,
    /// 已安装列表里的行，对应 `LangState::installed` 的下标。
    pub installed_view: Vec<usize>,
    /// 可安装列表里的行。
    pub remote_view: Vec<AvailRow>,
}

impl Default for LangView {
    fn default() -> LangView {
        LangView {
            tab: Tab::Installed,
            search: String::new(),
            prerelease: false,
            series_open: BTreeSet::new(),
            series_ready: false,
            confirm: None,
            installed_view: Vec::new(),
            remote_view: Vec::new(),
        }
    }
}

/// 用户在界面上发起的一次请求。
pub enum Request {
    /// 执行一个操作。
    Run(Action),
    /// 重新探测本机状态（以及管理器的最新版本）。
    Recheck(Lang),
    /// 用浏览器打开链接。
    Open(String),
    /// 打开某个配置文件所在的目录（不会选中或执行文件本身）。
    OpenDir(PathBuf),
    /// 打开 Windows 的“环境变量”设置窗口。
    OpenEnv,
    /// 取消正在执行的任务。
    Cancel,
}

/// 正在执行的任务。
pub struct Job {
    pub title: String,
    pub slot: proc::Slot,
    pub started: Instant,
    /// 用户已点了取消，正在等任务退出。
    pub cancelled: bool,
}

pub struct App {
    langs: [LangState; 5],
    views: [LangView; 5],
    current: Lang,
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    notifier: Option<Notifier>,
    job: Option<Job>,
    log: Vec<(LineKind, String)>,
    log_open: bool,
    /// 输出抽屉头部显示的状态：空闲 / 任务名 / 完成 / 失败 / 已取消。
    drawer: String,
    appearance: Appearance,
    /// 每种环境最近一次探测的编号；编号对不上的结果是过期的，丢弃。
    gens: [u64; 5],
    /// 启动后是否自动探测；测试里关掉，自己喂数据。
    auto_start: bool,
    started: bool,
    /// 测试里用它把真实命令换成只读命令。
    #[cfg(test)]
    steps_override: Option<fn(&Action) -> Vec<Step>>,
    /// 测试里关掉操作后的重新探测，保留假数据。
    #[cfg(test)]
    redetect: bool,
    /// 测试里不真的启动探测/查询线程，结果由测试手动发消息。
    #[cfg(test)]
    spawn_detect: bool,
}

impl App {
    pub fn new() -> App {
        let (tx, rx) = mpsc::channel();
        App {
            langs: Lang::ALL.map(LangState::new),
            views: Default::default(),
            current: Lang::Rust,
            rx,
            tx,
            notifier: None,
            job: None,
            log: vec![(LineKind::Info, "[ready] local-dev 已启动".to_string())],
            log_open: false,
            drawer: "空闲".to_string(),
            appearance: Appearance::System,
            gens: [0; 5],
            auto_start: true,
            started: false,
            #[cfg(test)]
            steps_override: None,
            #[cfg(test)]
            redetect: true,
            #[cfg(test)]
            spawn_detect: true,
        }
    }

    /// 实际执行的步骤；测试里换成只读命令。
    fn steps_for(&self, action: &Action) -> Vec<Step> {
        #[cfg(test)]
        if let Some(steps) = self.steps_override {
            return steps(action);
        }
        lang::steps(action)
    }

    /// 重新探测本机状态。
    fn start_detect(&mut self, lang: Lang) {
        let Some(notifier) = self.notifier.clone() else {
            return;
        };
        self.gens[lang.index()] += 1;
        let ticket = self.gens[lang.index()];
        self.langs[lang.index()].detecting = true;
        #[cfg(test)]
        if !self.spawn_detect {
            return;
        }
        thread::spawn(move || worker::detect(notifier, lang, ticket));
    }

    /// 获取可安装版本；正在获取时不重复发起。
    fn start_remote(&mut self, lang: Lang) {
        let Some(notifier) = self.notifier.clone() else {
            return;
        };
        let st = &mut self.langs[lang.index()];
        if st.fetching {
            return;
        }
        st.fetching = true;
        thread::spawn(move || worker::remote(notifier, lang));
    }

    /// 查询版本管理器自身的最新版本。
    fn start_manager(&mut self, lang: Lang) {
        if !lang.fetches_manager() {
            return;
        }
        let Some(notifier) = self.notifier.clone() else {
            return;
        };
        let st = &mut self.langs[lang.index()];
        if st.manager_fetching {
            return;
        }
        st.manager_fetching = true;
        #[cfg(test)]
        if !self.spawn_detect {
            return;
        }
        thread::spawn(move || worker::manager(notifier, lang));
    }

    fn refresh(&mut self) {
        for lang in Lang::ALL {
            self.start_detect(lang);
        }
        for lang in Lang::ALL.into_iter().filter(|l| l.fetches_manager()) {
            self.start_manager(lang);
        }
        self.start_remote(self.current);
    }

    fn cancel_job(&mut self) {
        if let Some(job) = self.job.as_mut().filter(|job| !job.cancelled) {
            proc::cancel(&job.slot);
            job.cancelled = true;
            self.log.push((LineKind::Info, "正在取消…".to_string()));
        }
    }

    /// 启动一次操作；实际的命令在后台线程里跑。
    fn start_job(&mut self, action: Action) {
        let steps = self.steps_for(&action);
        if steps.is_empty() {
            self.drawer = "未执行".to_string();
            self.log_open = true;
            self.log.push((
                LineKind::Info,
                format!("「{}」在这个环境里没有可自动执行的命令", lang::describe(&action)),
            ));
            return;
        }
        let Some(notifier) = self.notifier.clone() else {
            return;
        };
        let title = lang::describe(&action);
        let follow_up = matches!(action, Action::InstallUse { .. });
        let slot = proc::new_slot();
        self.log.push((LineKind::Info, format!("—— {title} ——")));
        self.job = Some(Job {
            title: title.clone(),
            slot: slot.clone(),
            started: Instant::now(),
            cancelled: false,
        });
        self.log_open = true;
        self.drawer = title;
        let task = Task {
            action,
            steps,
            follow_up,
        };
        thread::spawn(move || worker::run(notifier, task, slot));
    }

    /// 处理后台线程发来的消息。
    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Detected(lang, ticket, mut state) => {
                    if ticket != self.gens[lang.index()] {
                        continue;
                    }
                    let old = &mut self.langs[lang.index()];
                    // 探测不带远程列表和管理器最新版本，保留已经拿到的。
                    state.remote = std::mem::take(&mut old.remote);
                    state.remote_loaded = old.remote_loaded;
                    state.remote_error = old.remote_error.clone();
                    state.fetching = old.fetching;
                    state.manager_latest = old.manager_latest.clone();
                    state.manager_date = old.manager_date.clone();
                    state.manager_error = old.manager_error.clone();
                    state.manager_fetching = old.manager_fetching;
                    state.detecting = false;
                    *old = state;
                    // 远程列表先到、探测后到时，也要补上发布日期。
                    old.backfill_dates();
                }
                Msg::Remote(lang, list, warning) => {
                    let st = &mut self.langs[lang.index()];
                    st.remote = list;
                    st.remote_loaded = true;
                    st.remote_error = warning;
                    st.fetching = false;
                    st.backfill_dates();
                }
                Msg::Manager(lang, result) => {
                    let st = &mut self.langs[lang.index()];
                    st.manager_fetching = false;
                    match result {
                        Ok(info) => {
                            if info.latest.is_some() {
                                st.manager_latest = info.latest;
                            }
                            if info.date.is_some() {
                                st.manager_date = info.date;
                            }
                            st.manager_error = None;
                        }
                        Err(e) => st.manager_error = Some(e),
                    }
                }
                Msg::Log(kind, line) => {
                    self.log.push((kind, line));
                    if self.log.len() > LOG_LIMIT {
                        let excess = self.log.len() - LOG_LIMIT;
                        self.log.drain(..excess);
                    }
                }
                Msg::Done(outcome) => {
                    self.job = None;
                    let lang = outcome.action.lang();
                    self.drawer = match &outcome.result {
                        Ok(()) => "完成".to_string(),
                        Err(e) if e == worker::CANCELLED => "已取消".to_string(),
                        Err(_) => "失败".to_string(),
                    };
                    // 成功、失败或取消之后都重新探测：失败的操作也可能已经改了一部分状态。
                    #[cfg(test)]
                    let redetect = self.redetect;
                    #[cfg(not(test))]
                    let redetect = true;
                    if redetect {
                        self.start_detect(lang);
                        self.start_manager(lang);
                    }
                }
            }
        }
    }
}

/// 概览卡片上的"更新"按钮：最新正式版还没装时给出。
fn update_action(st: &LangState) -> Option<(Action, String)> {
    match st.lang {
        Lang::Rust => {
            let latest = st.remote.iter().find(|r| r.key == "stable")?;
            let installed = st
                .installed
                .iter()
                .find(|i| i.key.split('-').next() == Some("stable"))?;
            (crate::version::parse(&latest.version) > crate::version::parse(&installed.version)).then(
                || {
                    (
                        Action::Update {
                            lang: Lang::Rust,
                            key: "stable".to_string(),
                            version: latest.version.clone(),
                        },
                        format!("更新到 {}", latest.version),
                    )
                },
            )
        }
        Lang::Go => {
            let latest = st.remote.iter().find(|r| !r.channel.is_prerelease())?;
            if st.find_installed(&latest.key, &latest.version).is_some() {
                return None;
            }
            Some((
                Action::InstallUse {
                    lang: Lang::Go,
                    key: latest.key.clone(),
                    version: latest.version.clone(),
                },
                format!("更新到 {}", latest.version),
            ))
        }
        Lang::Bun => {
            let latest = st.manager_latest.clone()?;
            st.manager_updatable().then(|| {
                (
                    Action::UpdateManager { lang: Lang::Bun },
                    format!("更新到 {latest}"),
                )
            })
        }
        // uv / nvm 的主卡片是管理器自身，更新按钮由 `manager_updatable` 决定。
        Lang::Uv | Lang::Nvm => None,
    }
}

/// 打开窗口。
pub fn run() -> Result<(), cpui::Error> {
    let mut options = Options::new("local-dev")
        .size(1180.0, 760.0)
        .min_size(980.0, 600.0)
        .centered()
        .app_id("local-dev");
    if let Ok(icon) = cpui::Bitmap::from_png(include_bytes!("../../assets/icon.png")) {
        options = options.icon(icon);
    }
    cpui::run(options, App::new())
}
