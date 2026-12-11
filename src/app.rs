//! 窗口入口。界面在 `ui` 模块里。

pub fn run() -> Result<(), cpui::Error> {
    crate::ui::run()
}
