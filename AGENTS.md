# AGENTS.md

## 项目概述

Tine 是一款运行在 Windows 平台、基于 Rust + GPUI 的轻量级中文 Git 图形客户端（对标 Fork），设计文档见 `DESIGN.md`。

- **UI 框架**：`gpui-kit` 1.1.0（统一封装官方 gpui 0.3.0 + gpui-component 1.1.0 + 内置图标资源）
- **Git 只读层**：`git2` 0.20（`default-features = false`，仅用于本地仓库读取）
- **Git 写操作 / 网络操作**：统一调用本机 `git.exe`（见 `src/git/cli.rs`）
- **文件监听**：`notify-debouncer-mini` 0.5（800ms 防抖）
- **配置**：`serde` + `toml` + `directories`，配置路径为 `ProjectDirs("io", "tine", "Tine")` 下的 `config.toml`
- **其他**：`anyhow`（错误处理）、`chrono`（时间格式化）

### 核心功能

- 多仓库标签页（顶部横向 / 左侧纵向可切换）
- 左侧导航栏：本地分支、远端分支、Tags（可折叠分组、搜索过滤、排序）
- 多分支 Commit Graph：拓扑排序、彩色泳道与贝塞尔连线、胶囊引用标签、虚拟滚动、搜索过滤
- 提交详情与 Diff 视图：Unified / Side-by-Side 切换、行号与增删高亮
- 本地更改：Staged / Unstaged 分组、暂存 / 取消暂存 / 丢弃、Commit、工作区文件 Diff 预览
- 常用 Git 操作：Fetch / Pull、Push 弹窗（分支与远端目标下拉、跟踪引用、推送所有标签、强制推送）、新建/切换/删除/重命名分支、合并/变基、创建/删除/推送 Tag、Cherry-pick / Revert / Reset
- 作者头像：Gravatar / GitHub 模板 + 本地磁盘缓存 + 首字母彩色回退
- 深色（默认）/ 浅色双主题，同步 Windows 原生标题栏深浅色

## 目录结构

```
src/
  main.rs              程序入口：加载配置、初始化 gpui_kit、创建窗口与 WorkspaceView
  config.rs            AppConfig 定义与 TOML 读写
  git/
    mod.rs
    types.rs           全部 Git 数据结构（CommitSummary、DiffFile、WorkingTreeStatus 等）
    reader.rs          基于 git2 的只读访问器 GitReader（后台线程使用）
    cli.rs             对本机 git.exe 的封装（暂存、提交、分支、Tag、远程等写/网络操作）
    watcher.rs         仓库文件变更防抖监听器 RepoWatcher
  graph/
    layout.rs          纯算法泳道布局（无 UI 依赖，含单元测试）
  state/
    mod.rs
    app_state.rs       全局状态：主题、标签位置、打开/最近仓库列表
    repo_state.rs      单仓库状态：数据加载、Git 操作、异步任务与反馈横幅、按键切换提交
  ui/
    mod.rs
    workspace.rs       根视图：布局分栏、快捷键、错误/反馈横幅、弹窗挂载
    toolbar.rs         顶部工具栏、左侧仓库标签栏、主题应用、打开仓库对话框
    sidebar.rs         左侧分支/标签导航栏
    commit_graph.rs    Commit Graph 列表与泳道绘制的 Canvas
    diff_view.rs       提交详情与 Unified / Side-by-Side Diff
    changes_view.rs    本地更改视图（暂存区、提交区、Diff 预览）
    context_menu.rs    右键菜单、输入弹窗、危险操作二次确认（UiOverlayState）
    push_dialog.rs     Push 弹窗状态推导与渲染
    avatar.rs          头像下载与缓存
    win_theme.rs       Windows 原生标题栏深浅色与窗口图标（直接调用 user32/dwmapi/kernel32）
build.rs               编译期调用 rc.exe 将 tine.rc / assets/tine.ico 嵌入 exe
tine.rc                图标资源脚本
assets/                tine.png、tine.ico
DESIGN.md              需求与架构方案
```

## 构建 / 运行命令

要求：Windows 平台、Rust 工具链（edition 2024，需 Rust 1.85+），以及本机已安装的 `git.exe`。

```bash
cargo check              # 快速类型检查
cargo build              # 调试构建
cargo run                # 调试运行
cargo build --release    # 发布构建（strip symbols + thin LTO），产物 target/release/tine.exe
cargo test               # 运行单元测试
```

- 单元测试内嵌在各模块的 `#[cfg(test)] mod tests` 中（如 `graph/layout.rs`、`git/reader.rs`、`git/cli.rs`、`ui/avatar.rs`、`ui/push_dialog.rs`、`config.rs`）。
- `build.rs` 会自动在 `PATH` 或 `C:\Program Files (x86)\Windows Kits\10\bin` 下查找 `rc.exe` 嵌入图标，无需手动加载 `vcvars64.bat`；找不到时仅输出 cargo warning 并跳过嵌入，不阻断构建。

## 代码规范

- **注释与文案**：注释、文档注释、UI 文案、错误提示一律使用简体中文；公共项与关键逻辑用 `///` 文档注释说明用途与约束。
- **模块分层**：
  - `git/` 只负责仓库访问，不依赖 UI 与状态；`reader.rs` 只读，`cli.rs` 只负责写/网络操作。
  - `graph/layout.rs` 保持纯算法、零 UI 依赖，输出 `GraphRow` 绘制指令，便于单测。
  - `state/` 持有 GPUI `Entity` 状态与异步任务；`ui/` 的函数为纯渲染，接收 `Entity<RepoState>` 与 `&App` / `&mut Context`。
- **错误处理**：统一使用 `anyhow`，带中文上下文（`.with_context(...)` / `bail!(...)`）；面向用户的报错直接写入 `RepoState::last_error` 或 `show_feedback(StatusBannerKind::Error, ...)`。
- **异步与线程**：任何 git 读写、网络下载、头像拉取都必须放到 `cx.background_executor().spawn(...)` 或 `cx.spawn(...)` 中执行，禁止阻塞 UI 渲染线程；每次 `select_commit` / `reload` 等异步回调需校验当前选中目标未变化后再写回状态。用 `_xxx_task` 字段持有 `Task` 以取消旧任务。
- **UI 风格**：
  - 通过 `cx.theme()` 取主题色，按 `theme.is_dark()` 分别给出深色 / 浅色配色；组件内硬编码配色时沿用现有 `rgba(0xAARRGGBB)` / `rgb(0xRRGGBB)` 风格。
  - 使用 `gpui_kit::component::{h_flex, v_flex, ActiveTheme, Sizable}` 及 `FluentBuilder` 链式构建界面。
  - 内部辅助渲染函数命名为 `render_xxx` / `render_xxx_tab`，私有的小工具命名为 `xxx_xxx`  snake_case；字符串常量与调色板为大写 `const`。
  - 为需要交互或状态的元素显式设置 `.id(...)`。
- **数据结构**：枚举与简单结构体尽量 `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]`，配置结构体实现 `Serialize / Deserialize` 并提供 `#[serde(default)]`。
- **命名**：模块与函数 snake_case，类型 UpperCamelCase，与 Rust 标准风格一致。
- **测试**：新增算法或数据解析逻辑时在各自模块内补充 `#[cfg(test)] mod tests`；测试使用临时目录（`std::env::temp_dir()`）并在结束时清理。
- **提交信息**：遵循 Conventional Commits，`<type>(<scope>): <中文描述>`，正文用中文说明做了什么与为什么，不添加任何 AI/助手署名。

## 注意事项

- **只读与写操作的分工**：读取仓库（分支、Tag、提交历史、Diff、工作区状态）走 `git2`（`GitReader`）；暂存、提交、分支、Tag、push/pull/fetch 等写操作与网络操作一律走 `git/cli.rs` 调用本机 `git.exe`。不要在 `git2` 上启用网络或写操作，也不要绕过 `cli.rs` 直接拼命令。
- **Windows 专有实现**：
  - `main.rs` 使用 `#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]` 隐藏控制台窗口。
  - `cli.rs` 调用 git 时附加 `CREATE_NO_WINDOW` 与 `-c core.quotepath=false`，并设置 `GIT_TERMINAL_PROMPT=0`，避免黑框闪烁、中文路径转义和挂起等待输入。
  - `win_theme.rs` 使用手写 `extern "system"` FFI，非 Windows 平台为空实现。
  - `build.rs` 仅在 Windows 上调用 `rc.exe`。
- **配置与缓存位置**：配置读写通过 `AppConfig::load()` / `save()`；头像缓存位于 `%LOCALAPPDATA%\tine\Tine\cache\avatars`。`AppState::persist_config` 采用「读旧配置合并写回」的方式，新增配置字段时注意同步。
- **性能上限**：提交加载上限为 `MAX_COMMITS_LIMIT = 20_000`；头像预取仅取最近 300 条提交。Commit Graph 列表使用 `UniformListScrollHandle` 虚拟滚动，避免全量渲染。
- **文件监听**：`watcher.rs` 忽略 `.git/objects`、`.git/logs`、`*.lock`、`target/`、`node_modules/`，但监听 `HEAD / refs / index` 等状态变化。刷新时会跳过 `is_busy` / `is_loading` 状态，避免冲突。
- **键盘快捷键**（`ui/workspace.rs`）：`F5` 或 `Ctrl+R` 刷新；`Ctrl+Shift+B` 新建分支；`Ctrl+Shift+G` 新建标签；`↑/↓` 切换选中提交（输入框聚焦时不触发）；`Esc` 关闭弹窗/菜单。
- **安全校验**：`GitReader::open` 通过 `Once` 关闭了 `git2` 的 owner 校验以兼容 Windows 本地仓库；不要移除该初始化，否则不同盘符或 ACL 下可能打不开仓库。
- **.harness 目录**：为运行环境产生的本地数据，不属于项目源码，不要修改或提交。
