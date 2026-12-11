//! 界面层的离屏测试：不开窗口，喂假数据，模拟点击。
//!
//! 测试里的操作被换成只读命令（`cmd /c echo …`），不会改动本机的任何工具链。

use std::time::{Duration, Instant};

use cpui::{Context, Offscreen, Theme};

use crate::lang::{Cmd, Step};
use crate::model::{Action, Channel, EnvVar, Installed, Lang, LangState, Remote, SourceInfo};

use super::{worker, App};

const W: f32 = 1180.0;
const H: f32 = 760.0;

struct Rig {
    target: Offscreen,
    ctx: Context,
    app: App,
}

fn rig() -> Rig {
    let mut app = App::new();
    app.auto_start = false;
    app.redetect = false;
    app.steps_override = Some(fake_steps);
    app.spawn_detect = false;
    app.current = Lang::Nvm;
    let mut target = Offscreen::new(W, H, 1.0).expect("离屏渲染目标");
    let mut ctx = Context::new(Theme::light());
    // 不自动探测、不自动取远程列表：数据由测试喂。
    let _ = ctx.frame(&mut target, &mut app);
    Rig { target, ctx, app }
}

impl Rig {
    fn frame(&mut self) {
        self.ctx.frame(&mut self.target, &mut self.app);
    }

    /// 找到标签为 `label` 的按钮的中心。
    fn center(&self, label: &str) -> (f32, f32) {
        let tree = self.ctx.accessibility();
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap_or_else(|| {
                let names: Vec<&str> = tree.nodes.iter().filter_map(|(_, n)| n.label()).collect();
                panic!("找不到「{label}」，现有：{names:?}");
            });
        let b = node.bounds().expect("按钮有位置");
        (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    }

    /// 界面上是否有这段文字（按钮、标签页的名字，或表格、文本里的内容）。
    fn has(&self, text: &str) -> bool {
        self.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
    }

    fn click(&mut self, label: &str) {
        self.frame();
        let at = self.center(label);
        self.ctx.input.pointer = Some(at);
        self.ctx.input.pressed = true;
        self.frame();
        self.ctx.input.pointer = Some(at);
        self.ctx.input.released = true;
        self.frame();
        self.frame();
    }
}

fn fake_steps(action: &Action) -> Vec<Step> {
    // 切换用一条慢命令，保证"任务执行期间按钮禁用"的测试不会因为回显太快而失败。
    if matches!(action, Action::Use { .. }) {
        return vec![Step::Run(Cmd::new(
            "cmd",
            &["/c", "ping", "-n", "3", "127.0.0.1"],
        ))];
    }
    let text = match action {
        Action::Uninstall { .. } => "uninstall",
        Action::Install { .. } | Action::InstallUse { .. } => "install",
        Action::Update { .. } => "update",
        Action::Use { .. } => "use",
        Action::Restore { .. } => "restore",
        Action::UpdateManager { .. } => "update-manager",
        Action::InstallManager { .. } => "install-manager",
    };
    vec![Step::Run(Cmd::new("cmd", &["/c", "echo", text]))]
}

fn installed(version: &str, active: bool) -> Installed {
    Installed {
        version: version.to_string(),
        key: version.to_string(),
        remove_key: Some(version.to_string()),
        active,
        default: active,
        removable: true,
        path: Some(format!("C:\\fake\\{version}")),
        date: Some("2026-01-01".to_string()),
        installed_at: Some("2026-02-02".to_string()),
        note: None,
    }
}

fn remote(version: &str, date: &str, channel: Channel) -> Remote {
    Remote {
        title: version.to_string(),
        version: version.to_string(),
        key: version.to_string(),
        date: Some(date.to_string()),
        channel,
        note: None,
        security: false,
    }
}

fn nvm_state() -> LangState {
    let mut st = LangState::new(Lang::Nvm);
    st.manager_version = Some("1.2.2".to_string());
    st.manager_latest = Some("2.0.1".to_string());
    st.manager_path = Some("C:\\Users\\Administrator\\AppData\\Local\\nvm\\nvm.exe".to_string());
    st.manager_via = Some("nvm-windows".to_string());
    st.manager_update_note = Some("下载 nvm-setup.exe 覆盖安装".to_string());
    st.installed = vec![installed("24.18.0", true), installed("22.20.0", false)];
    st.active = Some("24.18.0".to_string());
    st.active_key = Some("24.18.0".to_string());
    st.setting = Some("C:\\nvm4w\\nodejs".to_string());
    st.setting_note = Some("NVM_SYMLINK".to_string());
    st
}

fn uv_state() -> LangState {
    let mut st = LangState::new(Lang::Uv);
    st.manager_version = Some("0.13.13".to_string());
    st.manager_latest = Some("0.13.14".to_string());
    st.manager_path = Some("C:\\Users\\Administrator\\.local\\bin\\uv.exe".to_string());
    st.manager_via = Some("独立安装器".to_string());
    st.manager_update = Some("uv self update".to_string());
    let mut py = installed("3.13.7", true);
    py.key = "C:\\Users\\Administrator\\AppData\\Roaming\\uv\\python\\cpython-3.13.7-windows-x86_64-none\\python.exe".to_string();
    py.remove_key = Some("cpython-3.13.7-windows-x86_64-none".to_string());
    py.path = Some(py.key.clone());
    st.installed = vec![py, installed("3.12.11", false)];
    st.active = Some("3.13.7".to_string());
    st.active_key = Some(st.installed[0].key.clone());
    st.setting = Some("cpython-3.13.7-windows-x86_64-none".to_string());
    st
}

/// 等到后台任务结束（任务结束后界面上的"取消"按钮消失）。
fn wait_idle(rig: &mut Rig) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while rig.app.job.is_some() {
        assert!(Instant::now() < deadline, "任务没有在 20 秒内结束");
        rig.frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    rig.frame();
}

#[test]
fn manager_hero_shows_version_path_and_update() {
    let mut rig = rig();
    rig.app.current = Lang::Uv;
    rig.app.langs[Lang::Uv.index()] = uv_state();
    rig.frame();
    assert!(rig.has("uv 版本"));
    assert!(rig.has("0.13.13"));
    assert!(rig.has("C:\\Users\\Administrator\\.local\\bin\\uv.exe"));
    assert!(rig.has(
        "默认 Python：cpython-3.13.7-windows-x86_64-none"
    ));
    assert!(rig.has("更新方式：uv self update"));
    assert!(rig.has("更新 uv 到 0.13.14"));

    rig.click("更新 uv 到 0.13.14");
    assert!(rig.app.job.is_some(), "更新管理器应该直接开始");
    wait_idle(&mut rig);
    assert!(
        rig.app
            .log
            .iter()
            .any(|(_, line)| line.contains("update-manager"))
    );
}

#[test]
fn switching_runs_without_a_confirm_dialog() {
    let mut rig = rig();
    rig.app.langs[Lang::Nvm.index()] = nvm_state();
    rig.click("切换");
    assert!(rig.app.job.is_some(), "切换应该直接开始");
    assert!(!rig.has("确认"), "新设计不再弹确认框");

    wait_idle(&mut rig);
    assert!(
        rig.app
            .log
            .iter()
            .any(|(_, line)| line == "完成：切换到 22.20.0")
    );
}

#[test]
fn uninstall_is_confirmed_inline() {
    let mut rig = rig();
    rig.app.langs[Lang::Nvm.index()] = nvm_state();
    rig.click("卸载");
    assert!(rig.app.job.is_none());
    assert!(rig.has("确定卸载 22.20.0？此操作会删除工具链目录。"));

    rig.click("取消");
    assert!(!rig.has("确定卸载 22.20.0？此操作会删除工具链目录。"));

    rig.click("卸载");
    assert!(rig.has("确定卸载 22.20.0？此操作会删除工具链目录。"));
    // 确认行里的"卸载"是唯一的卸载按钮。
    rig.click("卸载");
    assert!(rig.app.job.is_some());
    wait_idle(&mut rig);
    assert!(rig.app.log.iter().any(|(_, line)| line == "uninstall"));
}

#[test]
fn remote_series_expand_on_click() {
    let mut rig = rig();
    let mut st = nvm_state();
    // 系列按 major.minor 分组：24.18.0 和 24.18.1 同属 24.18。
    st.remote = vec![
        remote("24.18.1", "2026-11-28", Channel::Lts),
        remote("24.18.0", "2026-11-20", Channel::Lts),
        remote("22.20.0", "2026-08-27", Channel::Lts),
    ];
    st.remote_loaded = true;
    rig.app.langs[Lang::Nvm.index()] = st;
    rig.click("可安装 Node.js 3");

    // 第一个系列默认展开，后面的折叠。
    assert!(rig.has("24.18.1"));
    assert!(rig.has("24.18.0"));
    assert!(!rig.has("22.20.0"));
    assert!(rig.has("22.20.x"));

    rig.click("22.20.x");
    assert!(rig.has("22.20.0"));
}

#[test]
fn prerelease_versions_hidden_until_checked() {
    let mut rig = rig();
    let mut st = nvm_state();
    st.remote = vec![
        remote("25.0.0", "2026-11-25", Channel::Stable),
        remote("26.0.0-alpha.1", "2026-12-01", Channel::Prerelease),
    ];
    st.remote_loaded = true;
    rig.app.langs[Lang::Nvm.index()] = st;
    rig.click("可安装 Node.js 2");

    assert!(rig.has("25.0.0"));
    assert!(!rig.has("26.0.0-alpha.1"));

    rig.click("预发布");
    assert!(rig.has("26.0.x"));
    rig.click("26.0.x");
    assert!(rig.has("26.0.0-alpha.1"));
}

#[test]
fn manager_missing_offers_install() {
    let mut rig = rig();
    let mut st = uv_state();
    st.manager_version = None;
    st.manager_latest = None;
    st.manager_path = None;
    st.manager_via = None;
    rig.app.current = Lang::Uv;
    rig.app.langs[Lang::Uv.index()] = st;
    rig.frame();

    assert!(rig.has("未安装"));
    assert!(rig.has("未在 PATH 中找到 uv"));
    assert!(rig.has("安装 uv 后才能管理 Python 版本。"));
    rig.click("安装 uv");
    assert!(rig.app.job.is_some());
    wait_idle(&mut rig);
    assert!(
        rig.app
            .log
            .iter()
            .any(|(_, line)| line.contains("install-manager"))
    );
}

#[test]
fn uv_python_versions_are_display_only() {
    let mut rig = rig();
    let mut st = uv_state();
    st.remote = vec![
        remote("3.13.8", "2026-11-30", Channel::Stable),
        remote("3.12.12", "2026-11-10", Channel::Stable),
    ];
    st.remote_loaded = true;
    rig.app.current = Lang::Uv;
    rig.app.langs[Lang::Uv.index()] = st;
    rig.frame();

    assert!(rig.has(
        "uv 按项目目录创建虚拟环境：这里的 Python 版本仅供查看，不提供切换、卸载或安装操作。"
    ));
    assert!(!rig.has("切换"));
    assert!(!rig.has("卸载"));

    // 可安装页也只展示，没有安装类按钮。
    rig.click("可安装 Python 2");
    assert!(!rig.has("仅安装"));
    assert!(!rig.has("安装并使用"));
    assert!(!rig.has("切换"));
}

#[test]
fn source_config_lives_in_the_env_tab() {
    let mut rig = rig();
    let mut st = nvm_state();
    st.source = Some(SourceInfo {
        summary: "node_mirror=https://npmmirror.com/mirrors/node/".to_string(),
        file: std::path::PathBuf::from("C:\\nvm\\settings.txt"),
        exists: true,
        content: Some(
            "root: C:\\nvm\nnode_mirror: https://npmmirror.com/mirrors/node/\n"
                .to_string(),
        ),
        error: None,
    });
    rig.app.langs[Lang::Nvm.index()] = st;
    rig.frame();

    // 源配置已经移到「环境配置」页，不再显示在主卡片下方。
    assert!(!rig.has("打开源目录"));
    assert!(!rig.has("node_mirror=https://npmmirror.com/mirrors/node/"));

    rig.click("环境配置");
    assert!(rig.has("源配置"));
    assert!(rig.has("只读"));
    assert!(rig.has("配置文件原文"));
    assert!(rig.has("复制内容"));
    assert!(rig.has("当前生效"));
    assert!(rig.has("配置文件"));
    assert!(rig.has("复制路径"));
    assert!(rig.has("node_mirror=https://npmmirror.com/mirrors/node/"));
    assert!(rig.has("C:\\nvm\\settings.txt"));
    // 文件原文按行展示，而不是只显示摘要。
    assert!(rig.has("root: C:\\nvm"));
    assert!(rig.has("node_mirror: https://npmmirror.com/mirrors/node/"));
    assert!(rig.has("打开源目录"));
    assert!(rig.has("只读展示；如需调整，打开源目录编辑后点「刷新」重新读取。"));
}

#[test]
fn source_card_explains_a_missing_file() {
    let mut rig = rig();
    let mut st = nvm_state();
    st.source = Some(SourceInfo {
        summary: "nodejs.org / registry.npmjs.org（默认）".to_string(),
        file: std::path::PathBuf::from("C:\\nvm\\settings.txt"),
        exists: false,
        content: None,
        error: None,
    });
    rig.app.langs[Lang::Nvm.index()] = st;
    rig.click("环境配置");

    assert!(rig.has("文件未创建"));
    assert!(rig.has("文件尚未创建，暂时没有内容可显示。"));
    assert!(rig.has("复制内容"));
}

#[test]
fn env_tab_lists_environment_variables() {
    let mut rig = rig();
    let mut st = nvm_state();
    st.env = vec![
        EnvVar {
            name: "NVM_HOME".to_string(),
            value: Some("C:\\nvm".to_string()),
            from_env: true,
            default: "nvm 安装时写入".to_string(),
            note: "nvm 的安装目录".to_string(),
        },
        EnvVar {
            name: "RUSTUP_DIST_SERVER".to_string(),
            value: None,
            from_env: false,
            default: "https://static.rust-lang.org（官方）".to_string(),
            note: "rustup 下载工具链的服务器".to_string(),
        },
        EnvVar {
            name: "GOPROXY".to_string(),
            value: Some("https://goproxy.cn".to_string()),
            from_env: false,
            default: String::new(),
            note: "Go 模块代理".to_string(),
        },
    ];
    rig.app.langs[Lang::Nvm.index()] = st;
    rig.click("环境配置");

    assert!(rig.has("环境变量配置"));
    assert!(rig.has("打开环境变量设置"));
    assert!(rig.has("NVM_HOME"));
    assert!(rig.has("C:\\nvm"));
    assert!(rig.has("已设置"));
    assert!(rig.has("RUSTUP_DIST_SERVER"));
    assert!(rig.has("https://static.rust-lang.org（官方）"));
    assert!(rig.has("未设置"));
    // go env 读出来的生效值不是环境变量本身。
    assert!(rig.has("GOPROXY"));
    assert!(rig.has("https://goproxy.cn"));
    assert!(rig.has("生效值"));
    assert!(rig.has("这里不读取 .bashrc / .zshrc；修改后需要重新启动本软件才会生效。"));
}

#[test]
fn stale_detection_results_are_dropped() {
    let mut rig = rig();
    // 第一次探测（编号 1）还没回来，又发起了第二次（编号 2）。
    rig.app.start_detect(Lang::Nvm);
    rig.app.start_detect(Lang::Nvm);
    let first = rig.app.gens[Lang::Nvm.index()] - 1;

    let mut old = nvm_state();
    old.active = Some("0.0.1".to_string());
    rig.app
        .tx
        .send(worker::Msg::Detected(Lang::Nvm, first, old))
        .unwrap();
    rig.frame();
    assert!(rig.app.langs[Lang::Nvm.index()].detecting);

    let mut new = nvm_state();
    new.active = Some("24.18.0".to_string());
    rig.app
        .tx
        .send(worker::Msg::Detected(Lang::Nvm, first + 1, new))
        .unwrap();
    rig.frame();
    assert_eq!(
        rig.app.langs[Lang::Nvm.index()].active.as_deref(),
        Some("24.18.0")
    );
    assert!(!rig.app.langs[Lang::Nvm.index()].detecting);
}

#[test]
fn a_second_action_waits_for_the_first_to_finish() {
    let mut rig = rig();
    rig.app.langs[Lang::Nvm.index()] = nvm_state();
    rig.click("切换");
    assert!(rig.app.job.is_some());

    // 任务执行期间按钮是禁用的：不会进入卸载确认，也不会排第二个任务。
    rig.click("卸载");
    assert!(rig.app.job.is_some());
    assert!(rig.app.views[Lang::Nvm.index()].confirm.is_none());

    wait_idle(&mut rig);
    // 第一个任务结束后才接受新的请求。
    rig.click("卸载");
    assert!(rig.app.views[Lang::Nvm.index()].confirm.is_some());
}

#[test]
fn bun_versions_offer_replace() {
    let mut rig = rig();
    let mut st = LangState::new(Lang::Bun);
    st.manager_version = Some("1.4.2".to_string());
    st.manager_latest = Some("1.4.5".to_string());
    st.manager_path = Some("C:\\Users\\Administrator\\.bun\\bin\\bun.exe".to_string());
    st.manager_via = Some("独立安装器".to_string());
    st.manager_update = Some("bun upgrade".to_string());
    st.installed = vec![installed("1.4.2", true)];
    st.active = Some("1.4.2".to_string());
    st.active_key = Some("1.4.2".to_string());
    st.remote = vec![
        remote("1.4.5", "2026-12-03", Channel::Stable),
        remote("1.4.2", "2026-11-18", Channel::Stable),
        remote("1.4.1", "2026-11-02", Channel::Stable),
    ];
    st.remote_loaded = true;
    rig.app.current = Lang::Bun;
    rig.app.langs[Lang::Bun.index()] = st;
    rig.click("可安装 Bun 3");

    // 当前版本只显示"使用中"，其他版本可以换。
    assert_eq!(
        rig.ctx
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, n)| n.label() == Some("换成此版本"))
            .count(),
        2
    );
    rig.click("换成此版本");
    assert!(rig.app.job.is_some());
    wait_idle(&mut rig);
    assert!(
        rig.app
            .log
            .iter()
            .any(|(_, line)| line == "完成：换成 Bun 1.4.5")
    );
}

/// 用本机真实状态渲染截图，写到 `target/shots/`（或 `LOCAL_DEV_SHOT` 指定的目录）。
/// 只读，不执行任何操作；默认不跑：
/// `cargo test --config 'http.proxy=""' -- --ignored shot`
#[test]
#[ignore = "需要本机工具链和网络，产物是截图"]
fn shot() {
    let dir = std::env::var_os("LOCAL_DEV_SHOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/shots"));
    std::fs::create_dir_all(&dir).unwrap();

    let mut app = App::new();
    let mut target = Offscreen::new(W, H, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let deadline = Instant::now() + Duration::from_secs(240);

    let wait = |ctx: &mut Context, target: &mut Offscreen, app: &mut App, lang: Lang| {
        loop {
            ctx.frame(target, app);
            let st = &app.langs[lang.index()];
            let ready = !st.detecting
                && (st.remote_loaded || st.remote_error.is_some())
                && (!lang.fetches_manager()
                    || (!st.manager_fetching
                        && (st.manager_latest.is_some() || st.manager_error.is_some())));
            assert!(
                Instant::now() < deadline,
                "{} 的探测或版本列表获取超时",
                lang.name()
            );
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        for _ in 0..3 {
            ctx.frame(target, app);
        }
    };

    for lang in Lang::ALL {
        app.current = lang;
        // 切到这种环境后才会去取它的列表。
        ctx.frame(&mut target, &mut app);
        wait(&mut ctx, &mut target, &mut app, lang);
        for (tab, name) in [
            (super::Tab::Installed, "installed"),
            (super::Tab::Remote, "remote"),
            (super::Tab::Env, "env"),
        ] {
            app.views[lang.index()].tab = tab;
            for _ in 0..3 {
                ctx.frame(&mut target, &mut app);
            }
            let snap = target.snapshot();
            let mut rgba = Vec::with_capacity(snap.pixels.len() * 4);
            for &p in &snap.pixels {
                rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
            }
            let png = cpui_render::png::encode(snap.width, snap.height, &rgba);
            let file = dir.join(format!("{}-{name}.png", lang.slug()));
            std::fs::write(&file, png).unwrap();
            println!("{}", file.display());
        }
    }
}
