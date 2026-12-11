<p align="center">
  <img src="assets/icon.png" width="96" height="96" alt="local-dev icon">
</p>

<h1 align="center">local-dev</h1>

<p align="center">
  Windows 本机编程语言环境管理器：探测、安装、切换、回退，并显示版本号与发布日期。
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6.svg" alt="Platform: Windows 10/11">
  <img src="https://img.shields.io/badge/Rust-edition%202024-orange.svg" alt="Rust edition 2024">
</p>

> A Windows desktop app for detecting, installing, switching, and rolling back local programming-language environments (Rust, Go, uv, nvm-windows, Bun), with release and install dates.

## 界面预览

| 已安装版本与日期 | 环境配置与源配置 |
| --- | --- |
| ![已安装版本](docs/screenshots/uv-installed.png) | ![环境配置](docs/screenshots/uv-env.png) |

## 功能

- **五种环境**：Rust（rustup）、Go、Python（uv）、Node.js（nvm-windows）、Bun。
- **版本管理**：检测已安装版本，安装、切换、回退、卸载；可安装版本按系列折叠，支持预发布开关和安全更新标记。
- **版本与日期**：显示管理器版本、当前版本、每个版本的发布日期和安装日期，以及“距今”时间。
- **环境配置**：只读展示源配置文件原文、当前生效的源和配置路径；支持复制内容/路径、打开源目录。nvm 2 的配置来自 `nvm config`，显示为只读内容。
- **环境变量**：显示相关环境变量、生效值或默认值，并可打开 Windows 环境变量设置。
- **桌面体验**：GUI 程序，不弹终端窗口；单实例；内嵌应用图标。
- **只读优先**：源配置页只展示，不直接修改工具链配置文件；所有操作通过各工具自己的命令执行。

## 支持的环境

| 环境 | 管理器 | 能做什么 | 版本日期来源 |
| --- | --- | --- | --- |
| Rust | rustup | 安装、切换默认工具链、更新通道、卸载 | Rust Release Notes / channel manifest |
| Go | Go toolchain（GOTOOLCHAIN） | 安装/下载、切换、清理模块缓存中的工具链 | Go 发布页 |
| Python | uv | 查看已安装/可安装 Python；安装/更新 uv 本身 | Python 发布列表 |
| Node.js | nvm-windows 1.x / 2.x | 安装、切换、卸载 Node.js | Node.js 发布索引 |
| Bun | Bun | 换到指定版本（替换 `bun.exe`）、更新 Bun | npm registry 的发布时间 |

> uv 按项目目录创建虚拟环境，因此 Python 版本页只做展示，不提供切换、卸载或安装按钮；这和应用内提示一致。

> Bun 同一时间只保留一个版本，切换版本会替换当前 `bun.exe`。

## 系统要求

- Windows 10 / 11（x64）。
- 已安装 Rust stable（edition 2024；建议使用最新稳定版）。
- 构建图标资源时需要 Windows SDK 的 `rc.exe`，或 MinGW 的 `windres`；两者都没有时会给出警告，exe 仍可构建，只是没有图标。
- 需要管理的工具应已安装并在 `PATH` 中：
  - Rust：`rustup`
  - Go：`go`
  - Python：`uv`
  - Node.js：`nvm`（nvm-windows）
  - Bun：`bun`

## 构建

```powershell
git clone https://github.com/just-liuyi/local-dev.git
cd local-dev
cargo build --release
```

产物：`target\release\local-dev.exe`。

开发构建与测试：

```powershell
cargo build
cargo test
```

生成界面截图（需要本机工具链和网络，只读，不会修改工具链）：

```powershell
cargo test -- --ignored shot
```

截图输出到 `target/shots/`。

## 使用

```text
local-dev                 打开图形界面
local-dev probe           不开窗口，打印本机探测结果
local-dev remote          打印全部环境的可安装版本与发布日期
local-dev remote nvm      只打印某一个环境（rust|go|uv|nvm|bun）
local-dev --help          查看帮助
```

图形界面中：

1. 左侧选择环境。
2. 「已安装」查看本机版本、发布日期、安装日期和路径，执行切换/卸载等操作。
3. 「可安装」按系列浏览上游版本，展开后安装或切换。
4. 「环境配置」查看环境变量和源配置；源配置是只读展示，可复制原文/路径或打开所在目录。

## 配置与数据来源

应用不会主动修改工具链的源配置；它读取并展示当前配置，具体修改仍由各工具自己的命令完成。

| 环境 | 源配置位置 | 说明 |
| --- | --- | --- |
| Rust | `%USERPROFILE%\.cargo\config.toml` | crates.io 镜像；rustup 镜像通过 `RUSTUP_DIST_SERVER` / `RUSTUP_UPDATE_ROOT` 环境变量 |
| Go | `go env` / `GOENV` | `GOPROXY` 等由 `go env -w` 写入 |
| Python (uv) | `%APPDATA%\uv\uv.toml` | PyPI index 配置 |
| Node.js (nvm) | nvm 自己的配置 | nvm 2 使用 `nvm config`（注册表）；nvm 1 使用 `settings.txt` |
| Bun | `%USERPROFILE%\.bunfig.toml` | `[install] registry` |

版本列表来自官方索引或国内可访问的镜像（如 rsproxy、Aliyun、npmmirror）。应用会在「源配置」中显示实际读取到的内容，不会强行覆盖用户配置。

环境变量在进程启动时继承；修改用户/系统环境变量后，需要完全退出并重新打开应用。只点「刷新」不会刷新 `PATH` 等进程环境。

## 项目结构

```text
src/
  main.rs          入口：GUI、probe、remote 子命令
  app.rs           应用状态与主循环
  model.rs         数据模型与操作定义
  lang/            各环境的探测、版本列表和操作步骤
  ui/              cpui 界面、后台 worker、离屏测试
  proc.rs          进程调用、PATH 查找、打开目录/环境变量设置
  http.rs          HTTP 获取与代理支持
  version.rs       版本比较与日期处理
assets/            图标、语言 logo、Windows 资源脚本
build.rs           把 ico 编进 exe
```

## 已知限制

- 仅支持 Windows；依赖 nvm-windows、Windows 注册表和 `.exe`。
- uv 的 Python 版本只读展示；uv 本身支持安装/更新。
- Bun 同一时间只保留一个版本。
- nvm 2 的配置在注册表里，没有 `settings.txt`；应用会调用 `nvm config list` 展示内容。
- 更新 uv/Bun 自身时，`uv self update` / `bun upgrade` 仍由对应工具自己的升级渠道下载；源配置页只负责展示配置，不改变工具自身的升级渠道。
- 应用只管理 `PATH` 中能找到的工具；如果工具换了安装目录，需要重启应用重新继承 `PATH`。

## 贡献

欢迎提交 Issue 和 Pull Request。提交前请：

- 运行 `cargo test`；
- 保持现有代码风格和中文界面文案；
- 如果修改了界面，附上 `target/shots/` 中对应的截图。

## 许可证

本项目使用 [MIT License](LICENSE)。

界面中使用的 Rust、Go、uv、nvm-windows、Bun 标志版权归各自项目所有，仅用于标识对应环境；来源见 [`assets/README.md`](assets/README.md)。

本项目与上述工具及其官方组织没有隶属关系。
