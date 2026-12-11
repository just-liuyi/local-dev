//! 各个面板：侧边栏、标题栏、主卡片、已安装 / 可安装列表、输出抽屉。
//!
//! 面板只负责画界面和收集用户请求；真正改状态由 [`super::App`] 在一帧的末尾统一处理。
//! 视觉上参照设计稿：每个环境一个主色，管理器居中的页面突出管理器自身。

use cpui::{Appearance, IconName, Style, Ui};

use crate::lang::uv::NOT_IN_UV;
use crate::model::{is_channel_key, Action, EnvVar, Lang, LangState, Remote};
use crate::proc::LineKind;
use crate::version;

use super::{AvailRow, Job, LangView, Request, Tab};

const SIDEBAR_W: f32 = 220.0;
const VERSION_W: f32 = 230.0;
const DATE_W: f32 = 110.0;
const AGO_W: f32 = 84.0;
const ACTIONS_W: f32 = 210.0;
const ROW_H: f32 = 34.0;
const NVM_DOWNLOAD: &str = "https://github.com/nvm-windows/nvm/releases/latest";

/// 侧边栏和标题栏上发生的事。
pub struct Events {
    pub refresh: bool,
    /// 侧边栏里选中的外观。
    pub appearance: Appearance,
    /// 用户切换到了另一种环境。
    pub switch: Option<Lang>,
}

impl Events {
    pub fn new(appearance: Appearance) -> Events {
        Events {
            refresh: false,
            appearance,
            switch: None,
        }
    }
}

// ---------- 侧边栏 ----------

pub fn sidebar(ui: &mut Ui<'_>, current: &mut Lang, langs: &[LangState; 5], events: &mut Events) {
    let t = ui.theme();
    ui.container(
        Style::default()
            .w(SIDEBAR_W)
            .h_fill()
            .p(10.0)
            .gap(2.0)
            .bg(t.muted.alpha(0.5))
            .border(1.0, t.border),
    )
    .children(|ui| {
        ui.row().w_fill().px(8.0).py(8.0).gap(8.0).items_center().children(|ui| {
            ui.icon(IconName::Terminal).size(18.0).text_color(t.accent);
            ui.text("local-dev").font_bold();
        });
        ui.container(Style::default().h(8.0)).children(|_| {});
        for lang in Lang::ALL {
            let st = &langs[lang.index()];
            let selected = *current == lang;
            let version = nav_version(st);
            let update = nav_update(st);
            let mut clicked = false;

            let mut style = Style::default()
                .w_fill()
                .p(7.0)
                .rounded(6.0)
                .gap(6.0);
            if selected {
                style = style.bg(t.surface);
            }
            let mut item = ui.container(style);
            if !selected {
                item = item.hover(move |s| s.bg(t.muted));
            }
            let ((), resp) = item.children_with_response(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if let Some(logo) = lang.logo() {
                        ui.image(logo).size(18, 18);
                    } else {
                        // 图片解码失败时退回主色块，界面不至于空一块。
                        ui.container(
                            Style::default()
                                .w(18.0)
                                .h(18.0)
                                .rounded(4.0)
                                .bg(lang.accent()),
                        )
                        .children(|_| {});
                    }
                    if ui.button(lang.name()).small().ghost().clicked() {
                        clicked = true;
                    }
                    ui.spacer();
                    match &version {
                        Some(v) => {
                            let text = ui.text(v.as_str()).mono().text_sm();
                            if update.is_some() {
                                text.text_color(t.accent).font_bold();
                                ui.text("↑").text_color(t.accent).font_bold();
                            } else {
                                text.muted();
                            }
                        }
                        None => {
                            ui.text(if st.detecting { "…" } else { "未安装" })
                                .mono()
                                .text_sm()
                                .muted();
                        }
                    }
                });
            });
            if resp.clicked() {
                clicked = true;
            }
            if clicked {
                *current = lang;
                events.switch = Some(lang);
            }
            if let Some(latest) = update {
                ui.tooltip(&resp, format!("有新版本 {latest}"));
            }
        }
        ui.spacer();
        ui.separator();
        ui.row().w_fill().px(8.0).py(4.0).gap(8.0).items_center().children(|ui| {
            ui.text("外观").muted().text_sm();
            ui.spacer();
            let options = [
                (Appearance::System, "跟随系统"),
                (Appearance::Light, "浅色"),
                (Appearance::Dark, "深色"),
            ];
            ui.select(&mut events.appearance, &options).small();
        });
    });
}

/// 侧边栏上显示的版本：uv / nvm / Bun 显示管理器自身的版本。
fn nav_version(st: &LangState) -> Option<String> {
    match st.lang {
        Lang::Uv | Lang::Nvm | Lang::Bun => st.manager_version.clone(),
        _ => st.active.clone(),
    }
}

/// 侧边栏上的"可升级"目标。
fn nav_update(st: &LangState) -> Option<String> {
    match st.lang {
        Lang::Uv | Lang::Nvm | Lang::Bun => {
            st.manager_updatable().then(|| st.manager_latest.clone()).flatten()
        }
        _ => {
            let latest = st
                .remote
                .iter()
                .find(|r| !r.channel.is_prerelease() && !is_channel_key(&r.key))?;
            let active = st.active.as_deref()?;
            (version::parse(&latest.version) > version::parse(active))
                .then(|| latest.version.clone())
        }
    }
}

// ---------- 标题栏 ----------

pub fn header(ui: &mut Ui<'_>, st: &LangState, job: Option<&Job>, events: &mut Events) {
    ui.row().w_fill().px(20.0).pt(16.0).pb(8.0).gap(10.0).items_center().children(|ui| {
        if let Some(logo) = st.lang.logo() {
            ui.image(logo).size(22, 22);
        }
        ui.title(st.lang.name());
        let tool = match st.lang {
            Lang::Uv | Lang::Nvm => format!("管理 {} 版本", st.lang.lang_name()),
            Lang::Bun => "bun upgrade".to_string(),
            Lang::Rust => st
                .manager_version
                .as_ref()
                .map(|v| format!("rustup {v}"))
                .unwrap_or_else(|| "rustup".to_string()),
            Lang::Go => st.manager_version.clone().unwrap_or_else(|| "go".to_string()),
        };
        ui.text(tool).mono().muted().text_sm();
        if st.detecting {
            ui.spinner().size(14.0);
        }
        if let Some(job) = job {
            ui.spinner().size(14.0);
            ui.text(format!(
                "{} · 已用 {} 秒",
                job.title,
                job.started.elapsed().as_secs()
            ))
            .muted()
            .text_sm();
        }
        ui.spacer();
        if ui
            .button("刷新")
            .small()
            .outline()
            .icon(IconName::Refresh)
            .disabled(job.is_some())
            .clicked()
        {
            events.refresh = true;
        }
    });
}

// ---------- 主卡片 ----------

pub fn hero(
    ui: &mut Ui<'_>,
    st: &LangState,
    update: Option<&(Action, String)>,
    busy: bool,
    out: &mut Vec<Request>,
) {
    if let Some(error) = &st.error {
        ui.container(Style::default().w_fill().mx(20.0).mt(4.0)).children(|ui| {
            ui.alert(error)
                .title(format!("无法探测 {}", st.lang.name()))
                .danger();
        });
    } else if st.lang.manager_centric() {
        manager_hero(ui, st, busy, out);
    } else {
        normal_hero(ui, st, update, busy, out);
    }

    if let Some(note) = &st.note {
        let t = ui.theme();
        ui.container(
            Style::default()
                .w_fill()
                .mx(20.0)
                .mt(8.0)
                .p(8.0)
                .rounded(6.0)
                .bg(t.warning.alpha(0.12)),
        )
        .children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(note.as_str())
                    .text_color(t.warning)
                    .text_sm()
                    .w_fill();
                if let Some((action, label)) = note_action(st) {
                    if ui.button(label).small().ghost().disabled(busy).clicked() {
                        out.push(Request::Run(action));
                    }
                }
            });
        });
    }
    if let Some(error) = &st.manager_error
        && st.lang.fetches_manager()
        && st.manager_found()
    {
        ui.container(Style::default().w_fill().mx(20.0).mt(6.0)).children(|ui| {
            ui.text(format!("最新版本获取失败：{error}"))
                .muted()
                .text_sm()
                .truncate();
        });
    }
}

// ---------- 环境配置 ----------

/// 环境配置页：环境变量 + 源（镜像）配置。
fn env_panel(ui: &mut Ui<'_>, st: &LangState, out: &mut Vec<Request>) {
    ui.scroll().fill().gap(12.0).children(|ui| {
        ui.card().children(|ui| {
            let t = ui.theme();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.icon(IconName::Settings)
                    .size(16.0)
                    .text_color(t.accent);
                ui.text("环境变量配置").font_semibold();
                ui.text("本软件启动时继承的 Windows 用户/系统环境变量")
                    .muted()
                    .text_sm();
                ui.spacer();
                if ui
                    .button("打开环境变量设置")
                    .small()
                    .outline()
                    .icon(IconName::Settings)
                    .clicked()
                {
                    out.push(Request::OpenEnv);
                }
            });
            if st.env.is_empty() {
                ui.text("没有需要显示的环境变量。").muted().text_sm();
            } else {
                for var in &st.env {
                    env_var_row(ui, var);
                }
            }
            ui.text("这里不读取 .bashrc / .zshrc；修改后需要重新启动本软件才会生效。")
                .muted()
                .text_sm();
        });

        source_card(ui, st, out);
    });
}

fn env_var_row(ui: &mut Ui<'_>, var: &EnvVar) {
    let t = ui.theme();
    ui.container(
        Style::default()
            .w_fill()
            .p(8.0)
            .rounded(6.0)
            .bg(t.muted.alpha(0.3)),
    )
    .children(|ui| {
        ui.row().w_fill().gap(12.0).items_center().children(|ui| {
            ui.column().gap(1.0).w(330.0).min_w(0.0).children(|ui| {
                ui.text(var.name.as_str()).mono().font_semibold();
                ui.text(var.note.as_str()).muted().text_sm().truncate();
            });
            ui.column().w_fill().min_w(0.0).children(|ui| match &var.value {
                Some(value) => {
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                        ui.badge(if var.from_env { "已设置" } else { "生效值" })
                            .success();
                        ui.text(value.as_str()).mono().text_sm().truncate();
                        if ui.button("复制").small().ghost().clicked() {
                            ui.copy_text(value.as_str());
                        }
                    });
                }
                None => {
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                        ui.badge("未设置");
                        ui.text(var.default.as_str())
                            .muted()
                            .text_sm()
                            .truncate();
                    });
                }
            });
        });
    });
}

/// 源（镜像）配置：显示当前源、配置文件路径和文件原文。
/// 内容是只读展示，复制按钮只复制文本；按钮只打开所在目录，不碰文件本身。
fn source_card(ui: &mut Ui<'_>, st: &LangState, out: &mut Vec<Request>) {
    ui.card().children(|ui| {
        let t = ui.theme();
        let Some(src) = &st.source else {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.icon(IconName::FileCode)
                    .size(16.0)
                    .text_color(t.accent);
                ui.text("源配置").font_semibold();
                ui.text("没有读取到源配置。").muted().text_sm();
            });
            return;
        };
        let path_text = src.file.display().to_string();
        let source_is_dir = src.file.is_dir();

        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.icon(IconName::FileCode)
                .size(16.0)
                .text_color(t.accent);
            ui.text("源配置").font_semibold();
            ui.badge("只读").primary();
            ui.text(if source_is_dir {
                "配置内容（只读）"
            } else {
                "配置文件原文"
            })
            .muted()
            .text_sm();
            if !src.exists {
                ui.badge("文件未创建").warning();
            }
            ui.spacer();
            if ui
                .button("复制内容")
                .small()
                .outline()
                .icon(IconName::Copy)
                .disabled(src.content.is_none())
                .clicked()
                && let Some(content) = &src.content
            {
                ui.copy_text(content);
            }
            if ui
                .button("打开源目录")
                .small()
                .outline()
                .icon(IconName::FolderOpen)
                .clicked()
            {
                out.push(Request::OpenDir(src.file.clone()));
            }
        });

        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text("当前生效").muted().text_sm().w(64.0);
            ui.text(src.summary.as_str()).mono().text_sm().truncate();
        });
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text(if source_is_dir { "配置位置" } else { "配置文件" })
                .muted()
                .text_sm()
                .w(64.0);
            ui.text(path_text.as_str())
                .mono()
                .text_sm()
                .muted()
                .truncate();
            if ui.button("复制路径").small().ghost().clicked() {
                ui.copy_text(path_text.as_str());
            }
        });

        if src.exists {
            if let Some(error) = &src.error {
                ui.alert(error).title("读取源配置失败").warning();
            } else if let Some(content) = &src.content {
                let lines: Vec<&str> = content.lines().collect();
                ui.scroll()
                    .w_fill()
                    .max_h(220.0)
                    .p(10.0)
                    .rounded(6.0)
                    .bg(t.muted.alpha(0.25))
                    .border(1.0, t.border)
                    .children(|ui| {
                        if lines.is_empty() {
                            ui.text("（空文件）").muted().text_sm();
                        }
                        for (i, line) in lines.iter().enumerate() {
                            ui.row().w_fill().gap(10.0).children(|ui| {
                                ui.text(format!("{:>3}", i + 1))
                                    .mono()
                                    .text_sm()
                                    .muted()
                                    .w(32.0);
                                ui.text(*line)
                                    .mono()
                                    .text_sm()
                                    .selectable()
                                    .w_fill()
                                    .truncate();
                            });
                        }
                    });
            }
        } else {
            ui.container(
                Style::default()
                    .w_fill()
                    .p(10.0)
                    .rounded(6.0)
                    .bg(t.muted.alpha(0.2)),
            )
            .children(|ui| {
                ui.text("文件尚未创建，暂时没有内容可显示。")
                    .muted()
                    .text_sm();
            });
        }

        ui.text(if source_is_dir {
            "只读展示；nvm 2 的配置通过 `nvm config` 管理，修改后点「刷新」重新读取。"
        } else {
            "只读展示；如需调整，打开源目录编辑后点「刷新」重新读取。"
        })
        .muted()
        .text_sm();
    });
}

/// 普通卡片：当前运行时版本、默认设置、路径、更新按钮。
fn normal_hero(
    ui: &mut Ui<'_>,
    st: &LangState,
    update: Option<&(Action, String)>,
    busy: bool,
    out: &mut Vec<Request>,
) {
    let latest = latest_info(st);
    ui.card().mx(20.0).mt(4.0).children(|ui| {
        ui.row().w_fill().gap(20.0).items_center().children(|ui| {
            ui.column().gap(2.0).min_w(160.0).children(|ui| {
                ui.text("当前使用").muted().text_sm();
                ui.text(st.active.clone().unwrap_or_else(|| "—".to_string()))
                    .mono()
                    .font_bold()
                    .text_size(30.0)
                    .selectable();
            });
            ui.vertical_separator();
            ui.column().gap(3.0).w_fill().min_w(0.0).children(|ui| {
                ui.text(st.default_label()).muted().text_sm();
                ui.text(st.default_value().unwrap_or_else(|| "—".to_string()))
                    .mono()
                    .truncate();
                let path = st.hero_path();
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text(path.unwrap_or("—")).muted().text_sm().truncate();
                    if let Some(path) = path
                        && ui.button("复制").small().ghost().clicked()
                    {
                        ui.copy_text(path);
                    }
                });
            });
            ui.column().items_end().gap(4.0).children(|ui| {
                let mut updated = false;
                if let Some((action, label)) = update {
                    if ui
                        .button(label.as_str())
                        .small()
                        .primary()
                        .icon(IconName::Download)
                        .disabled(busy)
                        .clicked()
                    {
                        out.push(Request::Run(action.clone()));
                    }
                    updated = true;
                } else if let Some((latest, _)) = &latest
                    && st
                        .active
                        .as_deref()
                        .is_some_and(|now| version::parse(latest) <= version::parse(now))
                {
                    ui.badge("已是最新").success();
                    updated = true;
                }
                if !updated && (st.fetching || st.detecting) {
                    ui.spinner().size(14.0);
                }
                if let Some((latest, date)) = &latest {
                    let age = date
                        .as_deref()
                        .map(version::age_text)
                        .filter(|s| !s.is_empty());
                    let text = match age {
                        Some(age) => format!("最新 {latest} · {age}发布"),
                        None => format!("最新 {latest}"),
                    };
                    ui.text(text).muted().text_sm();
                }
            });
        });
    });
}

/// 管理器卡片：uv / nvm 自身的版本、安装路径、更新方式。
fn manager_hero(ui: &mut Ui<'_>, st: &LangState, busy: bool, out: &mut Vec<Request>) {
    let m = st.lang.manager();
    ui.card().mx(20.0).mt(4.0).children(|ui| {
        if !st.manager_found() {
            ui.row().w_fill().gap(20.0).items_center().children(|ui| {
                ui.column().gap(2.0).min_w(160.0).children(|ui| {
                    ui.text(format!("{m} 版本")).muted().text_sm();
                    ui.text("未安装").font_bold().text_size(30.0);
                });
                ui.vertical_separator();
                ui.column().gap(3.0).w_fill().min_w(0.0).children(|ui| {
                    ui.text(format!("未在 PATH 中找到 {m}")).font_semibold();
                    ui.text(format!("安装 {m} 后才能管理 {} 版本。", st.lang.lang_name()))
                        .muted()
                        .text_sm();
                    if st.lang == Lang::Nvm {
                        ui.text("下载并运行 nvm-setup.exe，完成后点「重新检测」。")
                            .muted()
                            .text_sm();
                    }
                });
                ui.column().items_end().gap(6.0).children(|ui| {
                    if ui
                        .button(format!("安装 {m}"))
                        .small()
                        .primary()
                        .disabled(busy)
                        .clicked()
                    {
                        match st.lang {
                            Lang::Nvm => out.push(Request::Open(NVM_DOWNLOAD.to_string())),
                            _ => out.push(Request::Run(Action::InstallManager { lang: st.lang })),
                        }
                    }
                    if ui.button("重新检测").small().ghost().clicked() {
                        out.push(Request::Recheck(st.lang));
                    }
                });
            });
            return;
        }

        ui.row().w_fill().gap(20.0).items_center().children(|ui| {
            ui.column().gap(2.0).min_w(160.0).children(|ui| {
                ui.text(format!("{m} 版本")).muted().text_sm();
                ui.text(st.manager_version.clone().unwrap_or_else(|| "—".to_string()))
                    .mono()
                    .font_bold()
                    .text_size(30.0)
                    .selectable();
            });
            ui.vertical_separator();
            ui.column().gap(3.0).w_fill().min_w(0.0).children(|ui| {
                ui.row().gap(6.0).items_center().children(|ui| {
                    ui.text("安装路径").muted().text_sm();
                    if let Some(via) = &st.manager_via {
                        ui.badge(via.as_str());
                    }
                });
                let path = st.manager_path.clone().unwrap_or_default();
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text(path.as_str()).mono().text_sm().truncate();
                    if !path.is_empty() && ui.button("复制").small().ghost().clicked() {
                        ui.copy_text(path.as_str());
                    }
                });
                ui.text(format!(
                    "{}：{}",
                    st.default_label(),
                    st.default_value().unwrap_or_else(|| "—".to_string())
                ))
                .muted()
                .text_sm()
                .truncate();
            });
            ui.column().items_end().gap(5.0).children(|ui| {
                if st.manager_updatable() {
                    let latest = st.manager_latest.clone().unwrap_or_default();
                    if ui
                        .button(format!("更新 {m} 到 {latest}"))
                        .small()
                        .primary()
                        .disabled(busy)
                        .clicked()
                    {
                        match st.lang {
                            Lang::Nvm => out.push(Request::Open(NVM_DOWNLOAD.to_string())),
                            _ => out.push(Request::Run(Action::UpdateManager { lang: st.lang })),
                        }
                    }
                } else if st.manager_latest.is_some() {
                    ui.badge("已是最新").success();
                } else if st.manager_fetching {
                    ui.spinner().size(14.0);
                }
                if let Some(cmd) = st.manager_update_text() {
                    ui.text(format!("更新方式：{cmd}")).muted().text_sm();
                }
                if ui.button("重新检测").small().ghost().clicked() {
                    out.push(Request::Recheck(st.lang));
                }
            });
        });
    });
}

/// Go 的说明行上可以"恢复 auto"。
fn note_action(st: &LangState) -> Option<(Action, &'static str)> {
    (st.lang == Lang::Go && st.setting.as_deref() != Some("auto")).then(|| {
        (
            Action::Restore { lang: Lang::Go },
            "恢复 GOTOOLCHAIN=auto",
        )
    })
}

/// 卡片上"最新版本 + 发布日期"。
fn latest_info(st: &LangState) -> Option<(String, Option<String>)> {
    match st.lang {
        Lang::Rust => st
            .remote
            .iter()
            .find(|r| r.key == "stable")
            .map(|r| (r.version.clone(), r.date.clone())),
        Lang::Go => st
            .remote
            .iter()
            .find(|r| !r.channel.is_prerelease())
            .map(|r| (r.version.clone(), r.date.clone())),
        Lang::Bun => st.manager_latest.clone().map(|latest| {
            let date = st
                .remote
                .iter()
                .find(|r| r.version == latest)
                .and_then(|r| r.date.clone())
                .or_else(|| st.manager_date.clone());
            (latest, date)
        }),
        Lang::Uv | Lang::Nvm => None,
    }
}

// ---------- 标签页与列表 ----------

pub fn content(
    ui: &mut Ui<'_>,
    st: &LangState,
    view: &mut LangView,
    busy: bool,
    out: &mut Vec<Request>,
) {
    // 两个列表都先算好：标签页上的数量要准，不管当前停在哪一页。
    build_installed_view(st, view);
    build_remote_view(st, view);
    let label = st.lang.lang_name();
    let tabs = [
        (Tab::Installed, format!("已安装 {label} {}", st.installed.len())),
        (Tab::Remote, format!("可安装 {label} {}", st.remote.len())),
        (Tab::Env, "环境配置".to_string()),
    ];
    ui.row().w_fill().px(20.0).py(8.0).gap(12.0).items_center().children(|ui| {
        ui.tabs(&mut view.tab, &tabs).line();
        ui.spacer();
        if view.tab == Tab::Remote {
            ui.text_input(&mut view.search)
                .placeholder("搜索版本号")
                .small()
                .w(190.0)
                .clearable()
                .icon(IconName::Search);
            ui.checkbox(&mut view.prerelease, "预发布");
        }
    });
    if st.lang == Lang::Uv && view.tab != Tab::Env {
        ui.row().w_fill().px(20.0).pb(4.0).children(|ui| {
            ui.text("uv 按项目目录创建虚拟环境：这里的 Python 版本仅供查看，不提供切换、卸载或安装操作。")
                .muted()
                .text_sm();
        });
    }
    ui.column().fill().min_h(0.0).px(20.0).pb(12.0).children(|ui| match view.tab {
        Tab::Installed => installed_list(ui, st, view, busy, out),
        Tab::Remote => remote_list(ui, st, view, busy, out),
        Tab::Env => env_panel(ui, st, out),
    });
}

fn build_installed_view(st: &LangState, view: &mut LangView) {
    view.installed_view.clear();
    view.installed_view.extend(0..st.installed.len());
}

fn build_remote_view(st: &LangState, view: &mut LangView) {
    view.remote_view.clear();
    let query = view.search.trim().to_ascii_lowercase();
    let query = query.strip_prefix("go").unwrap_or(&query).to_string();

    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, r) in st.remote.iter().enumerate() {
        // Rust 的通道条目单独画在列表顶部。
        if st.lang == Lang::Rust && is_channel_key(&r.key) {
            continue;
        }
        if !view.prerelease && r.channel.is_prerelease() {
            continue;
        }
        if !query.is_empty() {
            let version = r.version.to_ascii_lowercase();
            let version = version.strip_prefix("go").unwrap_or(&version);
            if !version.starts_with(&query)
                && !r.title.to_ascii_lowercase().contains(&query)
                && !contains_ignore_case(r.note.as_deref().unwrap_or(""), query.as_bytes())
            {
                continue;
            }
        }
        let series = series_of(&r.version);
        match groups.iter_mut().find(|(key, _)| *key == series) {
            Some((_, rows)) => rows.push(i),
            None => groups.push((series, vec![i])),
        }
    }

    if st.lang == Lang::Rust {
        for key in ["stable", "beta", "nightly"] {
            if key != "stable" && !view.prerelease {
                continue;
            }
            if let Some(index) = st.remote.iter().position(|r| r.key == key) {
                view.remote_view.push(AvailRow::Channel { index });
            }
        }
    }

    let search_open = !query.is_empty();
    if !view.series_ready && let Some((first, _)) = groups.first() {
        view.series_open.insert(first.clone());
        view.series_ready = true;
    }
    if !groups.is_empty() {
        view.series_ready = true;
    }

    for (key, mut rows) in groups {
        rows.sort_by(|&a, &b| {
            version::parse(&st.remote[b].version).cmp(&version::parse(&st.remote[a].version))
        });
        let count = rows.len();
        let installed = rows
            .iter()
            .filter(|&&i| {
                let r = &st.remote[i];
                st.find_installed(&r.key, &r.version).is_some()
            })
            .count();
        let latest = st.remote[rows[0]].version.clone();
        let open = search_open || view.series_open.contains(&key);
        view.remote_view.push(AvailRow::Series {
            key: key.clone(),
            count,
            installed,
            latest,
        });
        if open {
            for (pos, &index) in rows.iter().enumerate() {
                view.remote_view.push(AvailRow::Version {
                    index,
                    latest: pos == 0,
                });
            }
        }
    }
}

/// 版本系列：`1.99.0` → `1.99`，`go1.27.5` → `go1.27`，`24.18.0` → `24.18`。
fn series_of(version: &str) -> String {
    let nums = version::parse(version).nums;
    let prefix = if version.starts_with("go") { "go" } else { "" };
    format!("{prefix}{}.{}", nums[0], nums[1])
}

fn contains_ignore_case(haystack: &str, needle: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn table_header(ui: &mut Ui<'_>, labels: [&str; 5]) {
    let t = ui.theme();
    ui.container(
        Style::default()
            .w_fill()
            .h(28.0)
            .px(10.0)
            .bg(t.muted.alpha(0.55)),
    )
    .children(|ui| {
        ui.row().w_fill().h_fill().items_center().children(|ui| {
            ui.text(labels[0]).w(VERSION_W).muted().text_sm();
            ui.text(labels[1]).w(DATE_W).muted().text_sm();
            ui.text(labels[2]).w(AGO_W).muted().text_sm();
            ui.text(labels[3]).w_fill().muted().text_sm();
            ui.text(labels[4]).w(ACTIONS_W).muted().text_sm();
        });
    });
}

fn installed_list(
    ui: &mut Ui<'_>,
    st: &LangState,
    view: &mut LangView,
    busy: bool,
    out: &mut Vec<Request>,
) {
    if st.installed.is_empty() {
        let title = if st.detecting {
            "正在探测本机环境…"
        } else {
            "没有已安装的版本"
        };
        ui.empty(title).icon(IconName::Package);
        return;
    }
    let t = ui.theme();
    table_header(ui, ["版本", "发布日期", "距今", "位置", ""]);
    let count = view.installed_view.len();
    let hover_bg = t.muted.alpha(0.12);
    ui.list(count).row_height(ROW_H).fill().show(|ui, i| {
        let index = view.installed_view[i];
        let item = &st.installed[index];

        if view.confirm == Some(index) {
            ui.container(
                Style::default()
                    .w_fill()
                    .h(ROW_H)
                    .px(10.0)
                    .bg(t.danger.alpha(0.12)),
            )
            .children(|ui| {
                ui.row().w_fill().h_fill().gap(8.0).items_center().children(|ui| {
                    ui.text(item.version.as_str())
                        .mono()
                        .font_bold()
                        .text_color(t.danger);
                    ui.text(format!(
                        "确定卸载 {}？此操作会删除工具链目录。",
                        item.version
                    ))
                    .text_color(t.danger)
                    .text_sm();
                    ui.spacer();
                    if ui.button("取消").small().outline().clicked() {
                        view.confirm = None;
                    }
                    if ui.button("卸载").small().danger().disabled(busy).clicked() {
                        view.confirm = None;
                        out.push(Request::Run(Action::Uninstall {
                            lang: st.lang,
                            key: item.remove_key.clone().unwrap_or_else(|| item.key.clone()),
                            version: item.version.clone(),
                        }));
                    }
                });
            });
            return;
        }

        ui.container(Style::default().w_fill().h(ROW_H).px(10.0))
            .hover(move |s| s.bg(hover_bg))
            .children(|ui| {
            ui.row().w_fill().h_fill().items_center().children(|ui| {
                ui.row().w(VERSION_W).gap(4.0).items_center().children(|ui| {
                    ui.text(item.version.as_str()).mono().font_bold();
                    if item.active {
                        ui.badge("使用中").success();
                    }
                    if st.lang == Lang::Rust
                        && let Some(channel) = channel_of(&item.key)
                    {
                        ui.badge(channel).primary();
                    }
                    if item.key == "local" || (st.lang == Lang::Uv && !item.removable) {
                        ui.badge("系统");
                    }
                });
                ui.text(item.date.as_deref().unwrap_or("—"))
                    .w(DATE_W)
                    .muted()
                    .tabular_nums(true);
                let age = version::age_text(item.date.as_deref().unwrap_or(""));
                ui.text(if age.is_empty() { "—".to_string() } else { age })
                    .w(AGO_W)
                    .muted();
                ui.text(item.path.as_deref().unwrap_or("—"))
                    .w_fill()
                    .muted()
                    .text_sm()
                    .truncate();
                ui.row().w(ACTIONS_W).gap(6.0).justify_end().children(|ui| {
                    if st.lang == Lang::Uv {
                        // uv 按项目目录创建虚拟环境，这里的 Python 版本只展示。
                        return;
                    }
                    if st.can_use(item)
                        && ui
                            .button("切换")
                            .small()
                            .primary()
                            .disabled(busy)
                            .clicked()
                    {
                        out.push(Request::Run(Action::Use {
                            lang: st.lang,
                            key: item.key.clone(),
                            version: item.version.clone(),
                        }));
                    }
                    if st.can_uninstall(item)
                        && ui
                            .button("卸载")
                            .small()
                            .ghost()
                            .danger()
                            .disabled(busy)
                            .clicked()
                    {
                        view.confirm = Some(index);
                    }
                });
            });
        });
    });
}

fn channel_of(key: &str) -> Option<&'static str> {
    ["stable", "beta", "nightly"].into_iter().find(|channel| {
        key == *channel || key.starts_with(&format!("{channel}-"))
    })
}

fn remote_list(
    ui: &mut Ui<'_>,
    st: &LangState,
    view: &mut LangView,
    busy: bool,
    out: &mut Vec<Request>,
) {
    if st.fetching && !st.remote_loaded {
        ui.empty("正在获取可安装版本…").icon(IconName::Cloud);
        return;
    }
    if let Some(note) = &st.remote_error {
        ui.alert(note).title("版本列表说明").warning();
    }
    if !st.remote_loaded {
        ui.empty("还没有获取版本列表")
            .icon(IconName::Cloud)
            .description("点击右上角的「刷新」获取");
        return;
    }
    if view.remote_view.is_empty() {
        ui.empty("没有匹配的版本")
            .icon(IconName::Search)
            .description("换个关键词，或勾选「预发布」");
        return;
    }
    let t = ui.theme();
    table_header(ui, ["版本", "发布日期", "距今", "状态", ""]);
    let rows = view.remote_view.clone();
    let hover_bg = t.muted.alpha(0.12);
    ui.list(rows.len()).row_height(ROW_H).fill().show(|ui, i| {
        match &rows[i] {
            AvailRow::Channel { index } => channel_row(ui, st, *index, busy, out),
            AvailRow::Series {
                key,
                count,
                installed,
                latest,
            } => series_row(ui, view, key, *count, *installed, latest),
            AvailRow::Version { index, latest } => {
                version_row(ui, st, *index, *latest, busy, out, hover_bg)
            }
        }
    });
}

fn series_row(
    ui: &mut Ui<'_>,
    view: &mut LangView,
    key: &str,
    count: usize,
    installed: usize,
    latest: &str,
) {
    let t = ui.theme();
    let open = !view.search.trim().is_empty() || view.series_open.contains(key);
    ui.container(
        Style::default()
            .w_fill()
            .h(ROW_H)
            .px(10.0)
            .bg(t.muted.alpha(0.45)),
    )
    .children(|ui| {
        ui.row().w_fill().h_fill().items_center().gap(6.0).children(|ui| {
            let icon = if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            if ui
                .button(format!("{key}.x"))
                .small()
                .ghost()
                .icon(icon)
                .clicked()
            {
                if open {
                    view.series_open.remove(key);
                } else {
                    view.series_open.insert(key.to_string());
                }
            }
            ui.badge(format!("{count} 个版本"));
            if installed > 0 {
                ui.badge(format!("已装 {installed}")).success();
            }
            ui.spacer();
            ui.text(format!("最新 {latest}")).muted().text_sm();
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn version_row(
    ui: &mut Ui<'_>,
    st: &LangState,
    index: usize,
    latest: bool,
    busy: bool,
    out: &mut Vec<Request>,
    hover_bg: cpui::Color,
) {
    let r: &Remote = &st.remote[index];
    let installed = st.find_installed(&r.key, &r.version);
    let using = installed.is_some_and(|i| i.active);
    let blocked = r.note.as_deref() == Some(NOT_IN_UV);

    let ((), resp) = ui
        .container(Style::default().w_fill().h(ROW_H).px(10.0))
        .hover(move |s| s.bg(hover_bg))
        .children_with_response(|ui| {
            ui.row().w_fill().h_fill().items_center().children(|ui| {
                ui.row().w(VERSION_W).gap(4.0).items_center().children(|ui| {
                    ui.text(r.version.as_str()).mono().font_bold();
                    if latest {
                        ui.badge("该系列最新").primary();
                    }
                    if blocked {
                        ui.badge("需升级 uv").warning();
                    }
                });
                ui.text(r.date.as_deref().unwrap_or("—"))
                    .w(DATE_W)
                    .muted()
                    .tabular_nums(true);
                let age = version::age_text(r.date.as_deref().unwrap_or(""));
                ui.text(if age.is_empty() { "—".to_string() } else { age })
                    .w(AGO_W)
                    .muted();
                ui.row().w_fill().items_center().children(|ui| {
                    if using {
                        ui.badge("使用中").success();
                    } else if installed.is_some() {
                        ui.badge("已安装").success();
                    }
                });
                ui.row().w(ACTIONS_W).gap(6.0).justify_end().children(|ui| {
                    if st.lang == Lang::Uv {
                        // uv 按项目目录创建虚拟环境，这里的 Python 版本只展示。
                        return;
                    }
                    if using {
                        // 当前版本没有操作。
                    } else if st.lang == Lang::Bun {
                        if ui
                            .button("换成此版本")
                            .small()
                            .primary()
                            .disabled(busy)
                            .clicked()
                        {
                            out.push(Request::Run(Action::InstallUse {
                                lang: Lang::Bun,
                                key: r.key.clone(),
                                version: r.version.clone(),
                            }));
                        }
                    } else if let Some(item) = installed {
                        if st.can_use(item)
                            && ui
                                .button("切换")
                                .small()
                                .primary()
                                .disabled(busy)
                                .clicked()
                        {
                            out.push(Request::Run(Action::Use {
                                lang: st.lang,
                                key: item.key.clone(),
                                version: item.version.clone(),
                            }));
                        }
                    } else {
                        if ui
                            .button("仅安装")
                            .small()
                            .outline()
                            .disabled(busy || blocked)
                            .clicked()
                        {
                            out.push(Request::Run(Action::Install {
                                lang: st.lang,
                                key: r.key.clone(),
                                version: r.version.clone(),
                            }));
                        }
                        if ui
                            .button("安装并使用")
                            .small()
                            .primary()
                            .disabled(busy || blocked)
                            .clicked()
                        {
                            out.push(Request::Run(Action::InstallUse {
                                lang: st.lang,
                                key: r.key.clone(),
                                version: r.version.clone(),
                            }));
                        }
                    }
                });
            });
        });
    if let Some(note) = &r.note {
        ui.tooltip(&resp, note);
    }
}

fn channel_row(ui: &mut Ui<'_>, st: &LangState, index: usize, busy: bool, out: &mut Vec<Request>) {
    let r = &st.remote[index];
    let installed = st.find_installed(&r.key, &r.version);
    let t = ui.theme();
    let updatable = installed.is_none_or(|i| version::parse(&r.version) > version::parse(&i.version));
    ui.container(
        Style::default()
            .w_fill()
            .h(ROW_H)
            .px(10.0)
            .bg(t.muted.alpha(0.2)),
    )
    .children(|ui| {
        ui.row().w_fill().h_fill().items_center().children(|ui| {
            ui.row().w(280.0).gap(4.0).items_center().children(|ui| {
                ui.text(r.key.as_str()).mono().font_bold();
                ui.text(format!("→ {}", r.version)).mono().muted().text_sm();
            });
            let description = match r.key.as_str() {
                "stable" if updatable => {
                    format!("通道，跟随最新稳定版（可更新到 {}）", r.version)
                }
                "stable" => "通道，跟随最新稳定版（已是最新）".to_string(),
                "beta" => "beta 通道（预发布）".to_string(),
                _ => "nightly 通道（每日构建）".to_string(),
            };
            ui.text(description)
                .w_fill()
                .muted()
                .text_sm()
                .truncate();
            ui.row().w(ACTIONS_W).gap(6.0).justify_end().children(|ui| {
                if r.key == "stable" {
                    if updatable {
                        if ui
                            .button("更新通道")
                            .small()
                            .primary()
                            .disabled(busy)
                            .clicked()
                        {
                            out.push(Request::Run(Action::Update {
                                lang: Lang::Rust,
                                key: r.key.clone(),
                                version: r.version.clone(),
                            }));
                        }
                    } else {
                        ui.badge("已是最新").success();
                    }
                } else if let Some(item) = installed {
                    if st.can_use(item)
                        && ui
                            .button("切换")
                            .small()
                            .primary()
                            .disabled(busy)
                            .clicked()
                    {
                        out.push(Request::Run(Action::Use {
                            lang: Lang::Rust,
                            key: item.key.clone(),
                            version: item.version.clone(),
                        }));
                    } else {
                        ui.badge("使用中").success();
                    }
                } else if ui
                    .button("安装并使用")
                    .small()
                    .primary()
                    .disabled(busy)
                    .clicked()
                {
                    out.push(Request::Run(Action::InstallUse {
                        lang: Lang::Rust,
                        key: r.key.clone(),
                        version: r.version.clone(),
                    }));
                }
            });
        });
    });
}

// ---------- 输出抽屉 ----------

pub fn drawer(
    ui: &mut Ui<'_>,
    log: &[(LineKind, String)],
    job: Option<&Job>,
    log_open: &mut bool,
    state: &str,
    out: &mut Vec<Request>,
) {
    let t = ui.theme();
    ui.separator();
    let ((), head) = ui
        .container(Style::default().w_fill().h(36.0).px(16.0))
        .children_with_response(|ui| {
            ui.row().w_fill().h_fill().items_center().gap(10.0).children(|ui| {
                ui.icon(IconName::Terminal)
                    .size(14.0)
                    .text_color(t.muted_foreground);
                if ui.button("输出").small().ghost().clicked() {
                    *log_open = !*log_open;
                }
                ui.text(state).muted().text_sm();
                // 进度不可知时用一条来回移动的细条表示"正在执行"。
                ui.container(
                    Style::default()
                        .w(160.0)
                        .h(4.0)
                        .rounded(2.0)
                        .bg(t.muted)
                        .overflow_hidden(),
                )
                .children(|ui| {
                    let width = match job {
                        Some(job) => {
                            let frac = (job.started.elapsed().as_millis() % 1200) as f32 / 1200.0;
                            40.0 + frac * 80.0
                        }
                        None => 0.0,
                    };
                    if width > 0.0 {
                        ui.container(
                            Style::default()
                                .w(width)
                                .h(4.0)
                                .rounded(2.0)
                                .bg(t.accent),
                        )
                        .children(|_| {});
                    }
                });
                ui.spacer();
                if job.is_some() {
                    ui.spinner().size(14.0);
                }
                ui.text(format!("{} 行", log.len())).muted().text_sm();
                if job.is_some() && ui.button("取消").small().danger().clicked() {
                    out.push(Request::Cancel);
                }
                let toggle = if *log_open { "收起" } else { "展开" };
                if ui.button(toggle).small().ghost().clicked() {
                    *log_open = !*log_open;
                }
            });
        });
    if head.clicked() {
        *log_open = !*log_open;
    }
    if *log_open {
        ui.separator();
        ui.list(log.len()).row_height(20.0).h(180.0).stick_to_end().show(|ui, i| {
            let (kind, line) = &log[i];
            let color = match kind {
                LineKind::Cmd => t.accent,
                LineKind::Err => t.danger,
                LineKind::Info => t.muted_foreground,
                LineKind::Out => t.foreground,
            };
            ui.row().w_fill().px(16.0).children(|ui| {
                ui.text(line.as_str())
                    .mono()
                    .text_sm()
                    .text_color(color)
                    .truncate();
            });
        });
    }
}
