# 侧边栏与标题栏用的语言 logo

| 文件 | 来源 | 说明 |
| --- | --- | --- |
| `rust.png` | https://github.com/rust-lang/rust-artwork `logo/rust-logo-rainbow-circle.png` | 官方 Rust 齿轮 + 彩虹圆 |
| `go.png` | https://go.dev/images/favicon-gopher.svg | 官方 Go gopher |
| `uv.png` | https://github.com/astral-sh/uv `docs/assets/logo-letter.svg` | 官方 uv 标志（渲染为 PNG） |
| `nvm.png` | https://github.com/nvm-windows/nvm `assets/nvm.ico` | nvm-windows 自带图标（转换为 PNG） |
| `bun.png` | https://github.com/oven-sh/bun `docs/logo/bun.png` | 官方 Bun 标志 |

这些标志的版权归各自项目所有，仅用于在本工具里标识对应环境。
SVG 用无头 Chrome 以透明背景渲染成 PNG，运行时由 cpui 解码显示，不做任何修改。

## 软件图标

- `icon.svg` / `icon.png`：自绘的 `</>` 标志（蓝紫渐变圆角方块），窗口标题栏和任务栏用它。
- `app.ico` + `app.rc`：同样的图标打包成多尺寸 ICO，由 `build.rs` 通过 Windows SDK 的 `rc.exe`（找不到时用 `windres`）编进 exe，资源管理器里看到的就是它。
