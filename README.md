<div align="center">
  <img src="assets/tine.png" width="120" alt="GitLoom 图标" />
  <h1>GitLoom</h1>
  <p>基于 Rust + GPUI 的轻量级中文 Git 图形客户端（Windows）</p>
</div>

GitLoom 是一款运行在 Windows 平台、体验对标 Fork 的原生 Git 桌面客户端：无弹窗、无订阅、简体中文界面、启动快，万级提交滚动依然丝滑。

## 功能特性

### 仓库与导航

- 多仓库标签页：顶部横向 / 左侧纵向两种布局，支持拖拽排序、最近打开列表
- 左侧导航栏：本地更改（带计数徽标）、本地分支（HEAD 与 ahead/behind）、远端分支、标签、储藏、子模块
- 分组可折叠，支持搜索过滤与排序，点击条目快速定位到对应提交

### Commit Graph 与 Diff

- 多分支提交图：拓扑排序、彩色泳道与贝塞尔连线、胶囊形引用标签
- 虚拟滚动（最高加载 20,000 条提交），实时搜索过滤
- 提交详情：元信息、文件树（懒加载目录、Blob 预览）、Unified / Side-by-Side 两种 Diff 模式，行号与增删高亮
- 作者头像：Gravatar / GitHub 模板，本地磁盘缓存，离线回退为彩色首字母头像

### 本地更改与提交

- Staged / Unstaged 分组展示，工作区文件 Diff 预览
- 支持按文件、按块（Hunk）、按行暂存 / 取消暂存 / 丢弃更改
- 提交支持 Amend，`Ctrl+Enter` 快速提交；右键可将文件加入 `.gitignore`、在资源管理器中显示或在终端中打开

### 分支、标签与同步

- 新建 / 切换 / 删除 / 重命名分支，合并、变基、Cherry-pick、Revert、Reset、检出提交
- 创建 / 删除 / 推送标签
- Fetch 弹窗：单个远端或全部远端
- Pull 弹窗：选择远端、远端分支、合并或变基、自动暂存
- Push 弹窗：选择远端与目标分支、设置上游跟踪、推送所有标签、强制推送
- 远程仓库管理：新增 / 编辑 / 删除远端，连接测试，HTTPS 与 SSH 地址一键互转

### 高级操作

- **交互式变基**：调整提交顺序并选择 Pick / Reword / Squash / Fixup / Drop，支持继续、跳过、中止
- **三方合并冲突编辑器**：查看 Base / Ours / Theirs 三方内容，按冲突块选择当前、传入、保留双方、共同祖先、清空或自定义，并可切换其他冲突文件
- **储藏（Stash）**：保存（可包含未跟踪文件）、查看详情、重命名、应用、弹出、删除、清空
- **子模块**：查看子模块状态，支持更新、同步与添加
- 冲突状态下提供继续 / 跳过 / 中止等操作入口

### 体验

- 深色（默认）/ 浅色双主题，同步 Windows 原生标题栏深浅色
- 内置文件监听（800ms 防抖），仓库状态变化自动刷新
- 快捷键速查面板（`F1` / `Ctrl+/`），危险操作二次确认

## 技术栈

| 类别 | 选型 |
| --- | --- |
| 语言 | Rust（edition 2024，需 Rust 1.85+） |
| UI 框架 | `gpui-kit` 1.1.0（封装 gpui 0.3.0 + gpui-component 1.1.0 + 内置图标） |
| Git 只读层 | `git2` 0.20（`default-features = false`，仅本地读取） |
| Git 写 / 网络操作 | 本机 `git.exe`（统一封装于 `src/git/cli.rs`） |
| 文件监听 | `notify-debouncer-mini` 0.5 |
| 配置 | `serde` + `toml` + `directories` |
| 其他 | `anyhow`、`chrono` |

设计原则：

- 只读操作（分支、标签、提交历史、Diff、工作区状态）走 `git2`；暂存、提交、分支、标签、push / pull / fetch 等写操作与网络操作统一调用 `git.exe`
- 所有 Git 读写、网络请求与头像下载均在后台执行，不阻塞 UI 渲染线程

## 环境要求

- Windows 10 / 11（x64）
- Rust 1.85 及以上
- 本机 `PATH` 中可用的 `git.exe`

## 构建与运行

```bash
git clone https://github.com/yaoyanchen/Tine.git
cd Tine

cargo run                # 调试运行
cargo build --release    # 发布构建，产物 target/release/gitloom.exe
cargo test               # 运行单元测试
```

发布构建已开启 `strip = "symbols"` 与 `lto = "thin"`。

`build.rs` 会在 `PATH` 与 `C:\Program Files (x86)\Windows Kits\10\bin` 下查找 `rc.exe` 以嵌入应用图标；找不到时只输出 warning 并跳过，不影响构建。

## 快捷键

| 快捷键 | 作用 |
| --- | --- |
| `Ctrl + 1 / 2 / 3` | 切换「全部提交 / 本地更改 / 储藏」视图 |
| `Ctrl + F` | 聚焦提交历史搜索框 |
| `Ctrl + K / Ctrl + P` | 打开 / 关闭命令面板 |
| `Enter / Shift + Enter`（Diff 查找框） | 在 Diff 查找命中项间跳转下一处 / 上一处 |
| `Ctrl + Tab / Shift+Tab` | 切换下一个 / 上一个仓库标签页 |
| `Ctrl + O` | 打开本地 Git 仓库 |
| `Ctrl + W` | 关闭当前仓库标签页 |
| `Ctrl + Shift + T` | 重新打开最近关闭的仓库标签页 |
| `↑ / ↓` | 在提交历史或本地更改中上下切换条目 |
| `PageUp / PageDown` | 在提交历史或本地更改中快速翻页切换 |
| `Home / End / Ctrl + Home / End` | 跳转到提交历史或本地更改列表首条 / 末条 |
| `F5 / Ctrl + R` | 刷新当前仓库状态 |
| `Ctrl + Shift + F` | 打开抓取（Fetch）弹窗 |
| `Ctrl + Shift + L` | 打开拉取（Pull）弹窗 |
| `Ctrl + Shift + P` | 打开推送（Push）弹窗 |
| `Ctrl + Shift + S` | 打开储藏（Stash）弹窗 |
| `Ctrl + B` | 快速切换分支（模糊搜索检出） |
| `Ctrl + Shift + B` | 新建分支 |
| `Ctrl + Shift + G` | 新建标签 |
| `Ctrl + Enter` | 在提交输入框中快速提交 |
| `F1 / Ctrl + /` | 打开或关闭快捷键速查（支持关键词搜索过滤） |
| `Esc` | 关闭当前弹窗 / 菜单，或清空聚焦中的搜索框 |

## 配置与缓存

- 配置文件：`ProjectDirs("io", "gitloom", "GitLoom")` 下的 `config.toml`，Windows 下位于 `%APPDATA%\gitloom\GitLoom\config\config.toml`（首次启动自动兼容迁移旧版 `Tine` 配置）
- 头像缓存：`%LOCALAPPDATA%\gitloom\GitLoom\cache\avatars`

配置项示例：

```toml
theme = "dark"             # dark | light
tab_position = "left"      # top | left
recent_paths = []
window_width = 1280.0
window_height = 820.0
# 头像模板占位符：{md5}（Gravatar）、{id}（GitHub 数字 ID）、{user}（GitHub 用户名）
avatar_gravatar_template = "https://gravatar.com/avatar/{md5}?s=64&d=404"
avatar_github_id_template = "https://avatars.githubusercontent.com/u/{id}?s=64&v=4"
```

## 项目结构

```
src/
  main.rs              程序入口：加载配置、初始化 gpui_kit、创建窗口与 WorkspaceView
  config.rs            AppConfig 定义与 TOML 读写
  git/
    types.rs           全部 Git 数据结构
    reader.rs          基于 git2 的只读访问器 GitReader
    cli.rs             本机 git.exe 封装（写操作与网络操作）
    patch.rs           按行 / 按块暂存与丢弃的补丁构造
    merge.rs           三方合并冲突解析与解决引擎
    merge_lab.rs       三方合并冲突编辑器手工测试仓库生成器
    watcher.rs         仓库文件变更防抖监听器
  graph/
    layout.rs          纯算法泳道布局（无 UI 依赖，含单元测试）
  state/
    app_state.rs       全局状态：主题、标签位置、最近仓库
    repo_state.rs      单仓库状态：数据加载、Git 操作、异步任务
  ui/
    workspace.rs       根视图：布局分栏、快捷键、弹窗挂载
    toolbar.rs         顶部工具栏与仓库标签栏
    sidebar.rs         左侧分支 / 标签 / 储藏 / 子模块导航
    commit_graph.rs    Commit Graph 列表与泳道绘制
    diff_view.rs       提交详情与 Unified / Side-by-Side Diff
    changes_view.rs    本地更改视图
    stash_view.rs      储藏视图
    context_menu.rs    右键菜单、输入弹窗与二次确认
    push_dialog.rs     Push 弹窗
    fetch_dialog.rs    Fetch 弹窗
    pull_dialog.rs     Pull 弹窗
    rebase_dialog.rs   交互式变基弹窗
    merge_editor.rs    三方合并冲突编辑器
    remote_dialog.rs   远程仓库管理弹窗
    shortcuts_dialog.rs 快捷键速查弹窗
    avatar.rs          头像下载与缓存
    win_theme.rs       Windows 原生标题栏与窗口图标
build.rs               嵌入图标资源（tine.rc / assets/tine.ico）
assets/                tine.png、tine.ico
```

更多设计细节见 [DESIGN.md](DESIGN.md)，开发规范见 [AGENTS.md](AGENTS.md)。
