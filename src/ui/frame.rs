//! 一帧：收消息 → 声明界面 → 处理这一帧里用户触发的请求。

use std::time::Duration;

use cpui::{Key, Ui};

use crate::model::Lang;
use crate::proc::{self, LineKind};

use super::worker;
use super::{update_action, views, App, Request, Tab};

impl cpui::App for App {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.drain();
        if self.notifier.is_none() {
            self.notifier = Some(worker::Notifier::new(self.tx.clone(), ui.waker()));
        }
        if !self.started && self.auto_start {
            self.started = true;
            for lang in Lang::ALL {
                self.start_detect(lang);
            }
            for lang in Lang::ALL.into_iter().filter(|l| l.fetches_manager()) {
                self.start_manager(lang);
            }
        }
        // 第一次看到某种环境时才去取它的可安装版本。
        let current = self.current;
        if self.auto_start
            && !self.langs[current.index()].remote_loaded
            && !self.langs[current.index()].fetching
        {
            self.start_remote(current);
        }

        let refresh_key = ui.key_pressed(Key::F5) && self.job.is_none();
        let mut events = views::Events::new(self.appearance);
        let mut requests = Vec::new();

        let accent = self.current.accent();
        ui.with_theme(ui.theme().with_accent(accent), |ui| {
            let App {
                langs,
                views,
                current,
                job,
                log,
                log_open,
                drawer,
                ..
            } = &mut *self;
            let st = &langs[current.index()];
            let view = &mut views[current.index()];
            let busy = job.is_some();
            let update = update_action(st);

            ui.row().fill().children(|ui| {
                views::sidebar(ui, current, langs, &mut events);
                ui.column().fill().min_w(0.0).children(|ui| {
                    views::header(ui, st, job.as_ref(), &mut events);
                    views::hero(ui, st, update.as_ref(), busy, &mut requests);
                    views::content(ui, st, view, busy, &mut requests);
                    views::drawer(
                        ui,
                        log.as_slice(),
                        job.as_ref(),
                        log_open,
                        drawer.as_str(),
                        &mut requests,
                    );
                });
            });
        });

        // 侧边栏切换了环境：回到"已安装"页，清掉搜索和行内确认。
        if let Some(lang) = events.switch {
            self.current = lang;
            let view = &mut self.views[lang.index()];
            view.tab = Tab::Installed;
            view.search.clear();
            view.confirm = None;
        }
        if events.appearance != self.appearance {
            self.appearance = events.appearance;
            ui.set_appearance(self.appearance);
        }
        if events.refresh || refresh_key {
            self.refresh();
        }

        for request in requests {
            match request {
                Request::Run(action) => {
                    if self.job.is_none() {
                        self.start_job(action);
                    }
                }
                Request::Recheck(lang) => {
                    self.start_detect(lang);
                    if lang.fetches_manager() {
                        self.start_manager(lang);
                    }
                }
                Request::Open(url) => {
                    if let Err(e) = proc::open_url(&url) {
                        self.log.push((LineKind::Err, e));
                        self.log_open = true;
                    }
                }
                Request::OpenDir(path) => {
                    if let Err(e) = proc::open_dir(&path) {
                        self.log.push((LineKind::Err, e));
                        self.log_open = true;
                    }
                }
                Request::OpenEnv => {
                    if let Err(e) = proc::open_env_settings() {
                        self.log.push((LineKind::Err, e));
                        self.log_open = true;
                    }
                }
                Request::Cancel => self.cancel_job(),
            }
        }

        if self.job.is_some()
            || self
                .langs
                .iter()
                .any(|s| s.detecting || s.fetching || s.manager_fetching)
        {
            // 进度条和"已用 N 秒"需要持续重绘；后台消息也会唤醒窗口。
            ui.request_repaint_after(Duration::from_millis(80));
        }
    }
}
