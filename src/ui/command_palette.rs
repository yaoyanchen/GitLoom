use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::{AppConfig, AppThemeMode};
use crate::git::cli::{open_dir_in_explorer, open_url_in_browser, preferred_remote_web_url};
use crate::git::merge_lab::create_merge_conflict_lab;
use crate::git::types::{DiffViewMode, MainViewMode};
use crate::state::app_state::AppState;
use crate::state::repo_state::StatusBannerKind;
use crate::ui::context_menu::{InputModalKind, UiOverlayState};
use crate::ui::fetch_dialog::FetchDialogState;
use crate::ui::pull_dialog::PullDialogState;
use crate::ui::push_dialog::PushDialogState;
use crate::ui::toolbar::{
    apply_tine_theme, trigger_init_repo_dialog, trigger_open_repo_dialog,
};

/// 命令面板状态
#[derive(Clone, Debug, Default)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected_index: usize,
}

#[derive(Clone, Debug)]
pub enum PaletteAction {
    Fetch,
    Pull,
    Push,
    Stash,
    PopLatestStash,
    SwitchBranch,
    NewBranch,
    NewTag,
    PruneWorktrees,
    RefreshRepo,
    ViewHistory,
    ViewChanges,
    ViewStash,
    ViewReflog,
    ToggleDiffMode,
    ToggleDiffWrap,
    ToggleIgnoreWhitespace,
    CycleContextLines,
    ToggleAutoSplitHunks,
    OpenTerminal,
    OpenExplorer,
    OpenRemoteInBrowser(String),
    OpenConfigDir,
    OpenRepo,
    CloneRepo,
    InitRepo,
    CreateMergeLab,
    ReopenClosedRepo,
    SwitchRepo(usize),
    ToggleTheme,
    ToggleTabPosition,
    CycleAutoFetch,
    ToggleActivityLog,
    OpenSettings,
    ShowShortcuts,
}

impl PaletteAction {
    /// 生成稳定的命令标识符，用于持久化「最近使用」置顶排序
    pub fn command_id(&self) -> String {
        match self {
            Self::Fetch => "fetch".to_string(),
            Self::Pull => "pull".to_string(),
            Self::Push => "push".to_string(),
            Self::Stash => "stash".to_string(),
            Self::PopLatestStash => "pop_latest_stash".to_string(),
            Self::SwitchBranch => "switch_branch".to_string(),
            Self::NewBranch => "new_branch".to_string(),
            Self::NewTag => "new_tag".to_string(),
            Self::PruneWorktrees => "prune_worktrees".to_string(),
            Self::RefreshRepo => "refresh_repo".to_string(),
            Self::ViewHistory => "view_history".to_string(),
            Self::ViewChanges => "view_changes".to_string(),
            Self::ViewStash => "view_stash".to_string(),
            Self::ViewReflog => "view_reflog".to_string(),
            Self::ToggleDiffMode => "toggle_diff_mode".to_string(),
            Self::ToggleDiffWrap => "toggle_diff_wrap".to_string(),
            Self::ToggleIgnoreWhitespace => "toggle_ignore_whitespace".to_string(),
            Self::CycleContextLines => "cycle_context_lines".to_string(),
            Self::ToggleAutoSplitHunks => "toggle_auto_split_hunks".to_string(),
            Self::OpenTerminal => "open_terminal".to_string(),
            Self::OpenExplorer => "open_explorer".to_string(),
            Self::OpenRemoteInBrowser(_) => "open_remote_in_browser".to_string(),
            Self::OpenConfigDir => "open_config_dir".to_string(),
            Self::OpenRepo => "open_repo".to_string(),
            Self::CloneRepo => "clone_repo".to_string(),
            Self::InitRepo => "init_repo".to_string(),
            Self::CreateMergeLab => "create_merge_lab".to_string(),
            Self::ReopenClosedRepo => "reopen_closed_repo".to_string(),
            Self::SwitchRepo(idx) => format!("switch_repo:{idx}"),
            Self::ToggleTheme => "toggle_theme".to_string(),
            Self::ToggleTabPosition => "toggle_tab_position".to_string(),
            Self::CycleAutoFetch => "cycle_auto_fetch".to_string(),
            Self::ToggleActivityLog => "toggle_activity_log".to_string(),
            Self::OpenSettings => "open_settings".to_string(),
            Self::ShowShortcuts => "show_shortcuts".to_string(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub title: String,
    pub category: &'static str,
    pub keywords: String,
    pub shortcut: Option<&'static str>,
    pub action: PaletteAction,
}

/// 模糊匹配（支持连续子串优先与子序列匹配，大小写不敏感）
pub fn fuzzy_match_score(haystack: &str, needle: &str) -> Option<usize> {
    let q = needle.trim().to_lowercase();
    if q.is_empty() {
        return Some(100);
    }
    let h = haystack.to_lowercase();
    if let Some(pos) = h.find(&q) {
        return Some(1000usize.saturating_sub(pos));
    }
    // 子序列匹配
    let mut h_chars = h.chars();
    let mut matched = 0usize;
    for qc in q.chars() {
        if qc.is_whitespace() {
            continue;
        }
        if h_chars.by_ref().any(|hc| hc == qc) {
            matched += 1;
        } else {
            return None;
        }
    }
    if matched > 0 {
        Some(100 + matched)
    } else {
        None
    }
}

/// 上下文行数展示标签（与 Diff 工具条的 3 行 / 10 行 / 全部档位保持一致）
fn context_lines_label(ctx_lines: u32) -> String {
    match ctx_lines {
        0..=5 => "3 行".to_string(),
        6..=50 => "10 行".to_string(),
        _ => "全部".to_string(),
    }
}

fn merge_lab_palette_item() -> PaletteItem {
    PaletteItem {
        title: "生成三方合并冲突测试仓库".to_string(),
        category: "测试",
        keywords: "merge lab conflict 三方合并 冲突 编辑器 测试 演示".to_string(),
        shortcut: None,
        action: PaletteAction::CreateMergeLab,
    }
}

/// 根据当前应用与仓库状态动态构建可执行命令列表
pub fn build_palette_items(app_state: &Entity<AppState>, cx: &App) -> Vec<PaletteItem> {
    let app = app_state.read(cx);
    let active_repo = app.active_repo();
    let has_recently_closed = !app.recently_closed_repos.is_empty();
    let theme_label = match app.theme {
        AppThemeMode::Dark => "切换到浅色外观",
        AppThemeMode::Light => "切换到深色外观",
    };
    let af_label = match app.auto_fetch_interval_minutes {
        0 => "开启后台定时自动抓取（当前：关闭）".to_string(),
        m => format!("切换后台定时自动抓取间隔（当前：每 {m} 分钟）"),
    };

    let mut items = Vec::new();
    if let Some(repo) = active_repo {
        let (diff_wrap, ignore_ws, ctx_lines, stash_count, remote_web_url) = {
            let r = repo.read(cx);
            (
                r.diff_wrap_lines,
                r.diff_options.ignore_whitespace,
                r.diff_options.context_lines,
                r.stashes.len(),
                preferred_remote_web_url(&r.remote_urls),
            )
        };
        let ctx_label = context_lines_label(ctx_lines);
        items.extend([
            PaletteItem {
                title: "抓取远端更新 (Fetch)".to_string(),
                category: "Git",
                keywords: "fetch 抓取 同步 远端".to_string(),
                shortcut: Some("Ctrl+Shift+F"),
                action: PaletteAction::Fetch,
            },
            PaletteItem {
                title: "拉取远端更新 (Pull)".to_string(),
                category: "Git",
                keywords: "pull 拉取 合并 变基".to_string(),
                shortcut: Some("Ctrl+Shift+L"),
                action: PaletteAction::Pull,
            },
            PaletteItem {
                title: "推送本地提交 (Push)".to_string(),
                category: "Git",
                keywords: "push 推送 上传".to_string(),
                shortcut: Some("Ctrl+Shift+P"),
                action: PaletteAction::Push,
            },
            PaletteItem {
                title: "快速切换分支 (Switch Branch)".to_string(),
                category: "Git",
                keywords: "switch checkout branch 切换分支 检出分支".to_string(),
                shortcut: Some("Ctrl+B"),
                action: PaletteAction::SwitchBranch,
            },
            PaletteItem {
                title: "新建分支 (New Branch)".to_string(),
                category: "Git",
                keywords: "branch 新建分支 checkout".to_string(),
                shortcut: Some("Ctrl+Shift+B"),
                action: PaletteAction::NewBranch,
            },
            PaletteItem {
                title: "新建标签 (New Tag)".to_string(),
                category: "Git",
                keywords: "tag 新建标签 release".to_string(),
                shortcut: Some("Ctrl+Shift+G"),
                action: PaletteAction::NewTag,
            },
            PaletteItem {
                title: "储藏当前更改 (Stash)".to_string(),
                category: "Git",
                keywords: "stash 储藏 暂存工作区".to_string(),
                shortcut: Some("Ctrl+Shift+S"),
                action: PaletteAction::Stash,
            },
            PaletteItem {
                title: "刷新当前仓库状态".to_string(),
                category: "Git",
                keywords: "refresh reload 刷新".to_string(),
                shortcut: Some("F5"),
                action: PaletteAction::RefreshRepo,
            },
            PaletteItem {
                title: "切换到「全部提交」视图".to_string(),
                category: "视图",
                keywords: "history commits 全部提交 历史".to_string(),
                shortcut: Some("Ctrl+1"),
                action: PaletteAction::ViewHistory,
            },
            PaletteItem {
                title: "切换到「本地更改」视图".to_string(),
                category: "视图",
                keywords: "changes status diff 本地更改 提交".to_string(),
                shortcut: Some("Ctrl+2"),
                action: PaletteAction::ViewChanges,
            },
            PaletteItem {
                title: "切换到「储藏列表」视图".to_string(),
                category: "视图",
                keywords: "stash list 储藏列表".to_string(),
                shortcut: Some("Ctrl+3"),
                action: PaletteAction::ViewStash,
            },
            PaletteItem {
                title: "切换到「Reflog 救援记录」视图".to_string(),
                category: "视图",
                keywords: "reflog 救援 恢复 误操作".to_string(),
                shortcut: None,
                action: PaletteAction::ViewReflog,
            },
            PaletteItem {
                title: "切换 Diff 合并 / 分栏视图".to_string(),
                category: "视图",
                keywords: "diff split unified 合并 分栏".to_string(),
                shortcut: None,
                action: PaletteAction::ToggleDiffMode,
            },
            PaletteItem {
                title: "切换 Diff 自动分块（Fork 风格子块拆分）".to_string(),
                category: "视图",
                keywords: "diff split hunk auto 自动分块 子块".to_string(),
                shortcut: None,
                action: PaletteAction::ToggleAutoSplitHunks,
            },
            PaletteItem {
                title: if diff_wrap {
                    "关闭 Diff 自动换行"
                } else {
                    "开启 Diff 自动换行"
                }
                .to_string(),
                category: "视图",
                keywords: "diff wrap 换行 自动换行 折行".to_string(),
                shortcut: None,
                action: PaletteAction::ToggleDiffWrap,
            },
            PaletteItem {
                title: if ignore_ws {
                    "Diff 显示空白差异（当前：忽略空白）"
                } else {
                    "Diff 忽略空白差异"
                }
                .to_string(),
                category: "视图",
                keywords: "diff whitespace 空白 缩进 忽略空白".to_string(),
                shortcut: None,
                action: PaletteAction::ToggleIgnoreWhitespace,
            },
            PaletteItem {
                title: format!("切换 Diff 上下文行数（当前：{ctx_label}）"),
                category: "视图",
                keywords: "diff context 上下文 行数 展开".to_string(),
                shortcut: None,
                action: PaletteAction::CycleContextLines,
            },
            PaletteItem {
                title: "在终端中打开当前仓库".to_string(),
                category: "工具",
                keywords: "terminal console powershell 终端".to_string(),
                shortcut: None,
                action: PaletteAction::OpenTerminal,
            },
            PaletteItem {
                title: "在资源管理器中打开当前仓库目录".to_string(),
                category: "工具",
                keywords: "explorer folder 目录 文件管理器".to_string(),
                shortcut: None,
                action: PaletteAction::OpenExplorer,
            },
        ]);
        if stash_count > 0 {
            items.push(PaletteItem {
                title: format!("弹出最新一条储藏 (Pop stash@{{0}}，共 {stash_count} 条)"),
                category: "Git",
                keywords: "stash pop 弹出 恢复 最新储藏".to_string(),
                shortcut: None,
                action: PaletteAction::PopLatestStash,
            });
        }
        if let Some(url) = remote_web_url {
            items.push(PaletteItem {
                title: "在浏览器中打开远程仓库".to_string(),
                category: "工具",
                keywords: "remote browser web open 远端 浏览器 打开 仓库主页".to_string(),
                shortcut: None,
                action: PaletteAction::OpenRemoteInBrowser(url),
            });
        }
        items.push(PaletteItem {
            title: "清理无效工作树记录 (git worktree prune)".to_string(),
            category: "Git",
            keywords: "worktree prune 清理 工作树 无效".to_string(),
            shortcut: None,
            action: PaletteAction::PruneWorktrees,
        });
    }

    items.extend([
        PaletteItem {
            title: "打开本地 Git 仓库…".to_string(),
            category: "仓库",
            keywords: "open repo 打开仓库".to_string(),
            shortcut: Some("Ctrl+O"),
            action: PaletteAction::OpenRepo,
        },
        PaletteItem {
            title: "克隆远程仓库 (git clone)…".to_string(),
            category: "仓库",
            keywords: "clone 克隆 远程仓库".to_string(),
            shortcut: None,
            action: PaletteAction::CloneRepo,
        },
        PaletteItem {
            title: "初始化新的 Git 仓库 (git init)…".to_string(),
            category: "仓库",
            keywords: "init 初始化 新建仓库".to_string(),
            shortcut: None,
            action: PaletteAction::InitRepo,
        },
    ]);
    items.push(merge_lab_palette_item());
    if has_recently_closed {
        items.push(PaletteItem {
            title: "重新打开最近关闭的仓库".to_string(),
            category: "仓库",
            keywords: "reopen closed tab repo 重新打开 最近关闭 标签页".to_string(),
            shortcut: Some("Ctrl+Shift+T"),
            action: PaletteAction::ReopenClosedRepo,
        });
    }

    // 为已打开的仓库生成快速切换条目
    for (idx, repo_ent) in app.open_repos.iter().enumerate() {
        let r = repo_ent.read(cx);
        let name = r.display_name();
        let branch = r.current_branch_name().unwrap_or("HEAD");
        let is_cur = idx == app.active_repo_index;
        items.push(PaletteItem {
            title: if is_cur {
                format!("切换仓库：{name} ({branch}) [当前]")
            } else {
                format!("切换仓库：{name} ({branch})")
            },
            category: "仓库",
            keywords: format!("switch repo 切换仓库 {name} {branch}"),
            shortcut: None,
            action: PaletteAction::SwitchRepo(idx),
        });
    }

    items.extend([
        PaletteItem {
            title: theme_label.to_string(),
            category: "设置",
            keywords: "theme dark light 外观 主题 深色 浅色".to_string(),
            shortcut: None,
            action: PaletteAction::ToggleTheme,
        },
        PaletteItem {
            title: "切换工作区标签位置（左侧 / 顶部）".to_string(),
            category: "设置",
            keywords: "tab position sidebar layout 工作区 标签 左侧 顶部".to_string(),
            shortcut: None,
            action: PaletteAction::ToggleTabPosition,
        },
        PaletteItem {
            title: af_label,
            category: "设置",
            keywords: "auto fetch 定时 自动抓取 间隔".to_string(),
            shortcut: None,
            action: PaletteAction::CycleAutoFetch,
        },
        PaletteItem {
            title: "打开 / 收起 Git 命令活动日志".to_string(),
            category: "工具",
            keywords: "activity log console output 活动日志 命令记录 输出".to_string(),
            shortcut: None,
            action: PaletteAction::ToggleActivityLog,
        },
        PaletteItem {
            title: "打开偏好设置".to_string(),
            category: "设置",
            keywords: "settings preferences config 偏好设置 配置".to_string(),
            shortcut: Some("Ctrl+,"),
            action: PaletteAction::OpenSettings,
        },
        PaletteItem {
            title: "打开 Tine 配置目录".to_string(),
            category: "设置",
            keywords: "config dir folder toml 配置 目录 设置".to_string(),
            shortcut: None,
            action: PaletteAction::OpenConfigDir,
        },
        PaletteItem {
            title: "查看键盘快捷键速查表".to_string(),
            category: "帮助",
            keywords: "shortcuts keybindings help 快捷键 帮助".to_string(),
            shortcut: Some("F1"),
            action: PaletteAction::ShowShortcuts,
        },
    ]);

    items
}

/// 按当前输入过滤并排序命令条目（支持将最近使用过的命令置顶）
pub fn filter_palette_items(
    items: Vec<PaletteItem>,
    query: &str,
    recent_ids: &[String],
) -> Vec<PaletteItem> {
    let is_empty_query = query.trim().is_empty();
    let mut scored: Vec<(usize, Option<usize>, usize, PaletteItem)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(orig_idx, item)| {
            let text = format!("{} {} {}", item.title, item.category, item.keywords);
            // 仓库切换条目的 ID 是位置索引（switch_repo:N），不纳入位置无关的最近使用置顶
            let recent_rank = if matches!(&item.action, PaletteAction::SwitchRepo(_)) {
                None
            } else {
                recent_ids
                    .iter()
                    .position(|id| id == &item.action.command_id())
            };
            fuzzy_match_score(&text, query).map(|score| (score, recent_rank, orig_idx, item))
        })
        .collect();
    if is_empty_query {
        // 空查询时将最近使用过的命令按 MRU 顺序置顶，其余保持默认分组顺序
        scored.sort_by(|a, b| {
            let a_key = a.1.map(|r| (0usize, r)).unwrap_or((1usize, a.2));
            let b_key = b.1.map(|r| (0usize, r)).unwrap_or((1usize, b.2));
            a_key.cmp(&b_key)
        });
    } else {
        // 有关键词时按匹配分降序，同分优先最近使用的命令
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| {
                    a.1.unwrap_or(usize::MAX)
                        .cmp(&b.1.unwrap_or(usize::MAX))
                })
                .then_with(|| a.2.cmp(&b.2))
        });
    }
    scored.into_iter().map(|(_, _, _, item)| item).collect()
}

/// 执行选中的命令面板动作
#[allow(clippy::too_many_arguments)]
pub fn execute_palette_action(
    action: PaletteAction,
    app_state: &Entity<AppState>,
    overlay: &Entity<UiOverlayState>,
    modal_input: &Entity<InputState>,
    stash_msg_input: &Entity<InputState>,
    clone_url_input: &Entity<InputState>,
    clone_name_input: &Entity<InputState>,
    branch_switcher_input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) {
    overlay.update(cx, |o, cx| o.close_command_palette(cx));
    if !matches!(&action, PaletteAction::SwitchRepo(_)) {
        app_state.update(cx, |s, _| s.record_palette_command(&action.command_id()));
    }
    let active_repo = app_state.read(cx).active_repo();

    match action {
        PaletteAction::Fetch => {
            if let Some(repo) = active_repo {
                let (branches, remotes) = {
                    let r = repo.read(cx);
                    (r.branches.clone(), r.remotes.clone())
                };
                overlay.update(cx, |o, cx| {
                    o.open_fetch_dialog(FetchDialogState::new(branches, remotes, None), cx);
                });
            }
        }
        PaletteAction::Pull => {
            if let Some(repo) = active_repo {
                let (branches, remotes) = {
                    let r = repo.read(cx);
                    (r.branches.clone(), r.remotes.clone())
                };
                overlay.update(cx, |o, cx| {
                    o.open_pull_dialog(PullDialogState::new(branches, remotes, None, None), cx);
                });
            }
        }
        PaletteAction::Push => {
            if let Some(repo) = active_repo {
                let (branches, remotes) = {
                    let r = repo.read(cx);
                    (r.branches.clone(), r.remotes.clone())
                };
                overlay.update(cx, |o, cx| {
                    o.open_push_dialog(PushDialogState::new(branches, remotes, None, None), cx);
                });
            }
        }
        PaletteAction::Stash => {
            if active_repo.is_some() {
                overlay.update(cx, |o, cx| {
                    o.open_stash_dialog(stash_msg_input, window, cx);
                });
            }
        }
        PaletteAction::SwitchBranch => {
            if active_repo.is_some() {
                overlay.update(cx, |o, cx| {
                    o.open_branch_switcher(branch_switcher_input, window, cx);
                });
            }
        }
        PaletteAction::NewBranch => {
            if let Some(repo) = active_repo {
                let cur = repo
                    .read(cx)
                    .current_branch_name()
                    .unwrap_or("HEAD")
                    .to_string();
                overlay.update(cx, |o, cx| {
                    o.open_modal(
                        InputModalKind::NewBranch {
                            start_point: None,
                            base_label: format!("基于当前分支 {cur} 创建新分支"),
                        },
                        "",
                        modal_input,
                        window,
                        cx,
                    );
                });
            }
        }
        PaletteAction::NewTag => {
            if let Some(repo) = active_repo {
                let cur = repo
                    .read(cx)
                    .current_branch_name()
                    .unwrap_or("HEAD")
                    .to_string();
                overlay.update(cx, |o, cx| {
                    o.open_modal(
                        InputModalKind::NewTag {
                            target: None,
                            base_label: format!("在当前分支 {cur} 最新提交上创建标签"),
                        },
                        "",
                        modal_input,
                        window,
                        cx,
                    );
                });
            }
        }
        PaletteAction::RefreshRepo => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| {
                    r.show_feedback(StatusBannerKind::Info, "正在刷新仓库状态...", cx);
                    r.reload(cx);
                });
            }
        }
        PaletteAction::ViewHistory => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.set_active_view(MainViewMode::History, cx));
            }
        }
        PaletteAction::ViewChanges => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.set_active_view(MainViewMode::Changes, cx));
            }
        }
        PaletteAction::ViewStash => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.set_active_view(MainViewMode::Stash, cx));
            }
        }
        PaletteAction::ViewReflog => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.set_active_view(MainViewMode::Reflog, cx));
            }
        }
        PaletteAction::ToggleDiffMode => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| {
                    let next = match r.diff_mode {
                        DiffViewMode::Unified => DiffViewMode::SideBySide,
                        DiffViewMode::SideBySide => DiffViewMode::Unified,
                    };
                    r.set_diff_mode(next, cx);
                });
            }
        }
        PaletteAction::ToggleAutoSplitHunks => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.toggle_auto_split_hunks(cx));
            }
        }
        PaletteAction::OpenTerminal => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.run_open_in_terminal(cx));
            }
        }
        PaletteAction::OpenExplorer => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.run_reveal_in_explorer(String::new(), cx));
            }
        }
        PaletteAction::PruneWorktrees => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.run_worktree_prune(cx));
            }
        }
        PaletteAction::OpenRepo => {
            trigger_open_repo_dialog(app_state.clone(), cx);
        }
        PaletteAction::CloneRepo => {
            let default_parent = active_repo
                .as_ref()
                .and_then(|r| r.read(cx).repo_path.parent().map(|p| p.to_path_buf()));
            overlay.update(cx, |o, cx| {
                o.open_clone_dialog(default_parent, clone_url_input, clone_name_input, window, cx);
            });
        }
        PaletteAction::InitRepo => {
            trigger_init_repo_dialog(app_state.clone(), cx);
        }
        PaletteAction::CreateMergeLab => {
            if let Some(repo) = &active_repo {
                repo.update(cx, |r, cx| {
                    r.show_feedback(
                        StatusBannerKind::Info,
                        "正在生成三方合并冲突测试仓库（不会影响当前仓库）...",
                        cx,
                    );
                });
            }
            let app_state_lab = app_state.clone();
            let bg = cx.background_executor().clone();
            cx.spawn(async move |cx| {
                let result = bg.spawn(async move { create_merge_conflict_lab() }).await;
                app_state_lab.update(cx, |state, cx| match result {
                    Ok(path) => {
                        if let Err(err) = state.open_repo(path, cx) {
                            state.last_error = Some(format!("打开冲突测试仓库失败：{err:#}"));
                            cx.notify();
                            return;
                        }
                        if let Some(repo) = state.active_repo() {
                            repo.update(cx, |r, cx| {
                                r.set_active_view(MainViewMode::Changes, cx);
                                r.reload(cx);
                                r.show_feedback(
                                    StatusBannerKind::Info,
                                    "测试仓库已就绪：点击上方红色横幅「打开冲突编辑器」，或双击任意冲突文件开始测试",
                                    cx,
                                );
                            });
                        }
                    }
                    Err(err) => {
                        state.last_error = Some(format!("生成冲突测试仓库失败：{err:#}"));
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        PaletteAction::SwitchRepo(idx) => {
            app_state.update(cx, |s, cx| s.set_active_repo(idx, cx));
        }
        PaletteAction::ToggleTheme => {
            let next = app_state.update(cx, |s, cx| s.toggle_theme(cx));
            apply_tine_theme(next, Some(window), cx);
        }
        PaletteAction::ToggleTabPosition => {
            app_state.update(cx, |s, cx| {
                s.toggle_tab_position(cx);
            });
        }
        PaletteAction::CycleAutoFetch => {
            let next = app_state.update(cx, |s, cx| s.cycle_auto_fetch_interval(cx));
            if let Some(repo) = active_repo {
                let msg = if next == 0 {
                    "已关闭后台定时自动抓取".to_string()
                } else {
                    format!("✓ 后台定时自动抓取已设为每 {next} 分钟")
                };
                repo.update(cx, |r, cx| {
                    r.show_feedback(StatusBannerKind::Info, msg, cx);
                });
            }
        }
        PaletteAction::ToggleDiffWrap => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.toggle_diff_wrap(cx));
            }
        }
        PaletteAction::ToggleIgnoreWhitespace => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.toggle_ignore_whitespace(cx));
            }
        }
        PaletteAction::CycleContextLines => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| r.cycle_context_lines(cx));
            }
        }
        PaletteAction::PopLatestStash => {
            if let Some(repo) = active_repo {
                repo.update(cx, |r, cx| {
                    if r.stashes.is_empty() {
                        r.show_feedback(StatusBannerKind::Info, "当前仓库没有可弹出的储藏", cx);
                    } else {
                        r.run_stash_pop(0, cx);
                    }
                });
            }
        }
        PaletteAction::OpenRemoteInBrowser(url) => {
            let res = open_url_in_browser(&url);
            if let Some(repo) = active_repo {
                match res {
                    Ok(msg) => {
                        repo.update(cx, |r, cx| {
                            r.show_feedback(StatusBannerKind::Info, msg, cx);
                        });
                    }
                    Err(err) => {
                        repo.update(cx, |r, cx| {
                            r.show_feedback(StatusBannerKind::Error, err.to_string(), cx);
                        });
                    }
                }
            }
        }
        PaletteAction::OpenConfigDir => {
            let res = match AppConfig::config_dir() {
                Some(dir) => open_dir_in_explorer(&dir, true),
                None => Err(anyhow::anyhow!("无法定位 Tine 配置目录")),
            };
            if let Some(repo) = active_repo {
                match res {
                    Ok(msg) => {
                        repo.update(cx, |r, cx| {
                            r.show_feedback(StatusBannerKind::Info, msg, cx);
                        });
                    }
                    Err(err) => {
                        repo.update(cx, |r, cx| {
                            r.show_feedback(StatusBannerKind::Error, err.to_string(), cx);
                        });
                    }
                }
            } else if let Err(err) = res {
                app_state.update(cx, |s, cx| {
                    s.last_error = Some(format!("打开配置目录失败：{err:#}"));
                    cx.notify();
                });
            }
        }
        PaletteAction::ReopenClosedRepo => {
            app_state.update(cx, |s, cx| {
                s.reopen_last_closed_repo(cx);
            });
        }
        PaletteAction::ToggleActivityLog => {
            overlay.update(cx, |o, cx| o.toggle_activity_log(cx));
        }
        PaletteAction::OpenSettings => {
            overlay.update(cx, |o, cx| o.open_settings(cx));
        }
        PaletteAction::ShowShortcuts => {
            overlay.update(cx, |o, cx| o.toggle_shortcuts(cx));
        }
    }
}

/// 渲染命令面板弹窗（Ctrl+K / Ctrl+P）
#[allow(clippy::too_many_arguments)]
pub fn render_command_palette_overlay(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    palette_input: &Entity<InputState>,
    modal_input: &Entity<InputState>,
    stash_msg_input: &Entity<InputState>,
    clone_url_input: &Entity<InputState>,
    clone_name_input: &Entity<InputState>,
    branch_switcher_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let state = overlay.read(cx).command_palette.clone()?;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let all_items = build_palette_items(app_state, cx);
    let recent_ids = app_state.read(cx).recent_palette_commands.clone();
    let filtered = filter_palette_items(all_items, &state.query, &recent_ids);
    let selected_idx = if filtered.is_empty() {
        0
    } else {
        state.selected_index.min(filtered.len() - 1)
    };

    let overlay_bg = overlay.clone();
    let selected_bg: Hsla = if is_dark {
        rgba(0x1E3A8A66).into()
    } else {
        rgba(0xDBEAFEFF).into()
    };
    let recent_badge_bg: Hsla = if is_dark {
        rgba(0x78350F66).into()
    } else {
        rgba(0xFEF3C7FF).into()
    };
    let recent_badge_fg: Hsla = if is_dark {
        rgb(0xFBBF24).into()
    } else {
        rgb(0xB45309).into()
    };

    Some(
        div()
            .id("tine-command-palette-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000055))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(72.0))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                overlay_bg.update(cx, |o, cx| o.close_command_palette(cx));
            })
            .child(
                v_flex()
                    .id("tine-command-palette-card")
                    .w(px(540.0))
                    .max_h(px(460.0))
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .gap(px(8.0))
                            .items_center()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(div().flex_1().child(Input::new(palette_input).small()))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.muted_foreground)
                                    .child("↑↓ 选择 · Enter 执行 · Esc 关闭"),
                            ),
                    )
                    .child(if filtered.is_empty() {
                        div()
                            .w_full()
                            .py(px(28.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.5))
                            .text_color(theme.muted_foreground)
                            .child("未找到匹配的命令")
                            .into_any_element()
                    } else {
                        v_flex()
                            .id("command-palette-list")
                            .flex_1()
                            .max_h(px(390.0))
                            .overflow_y_scroll()
                            .p(px(6.0))
                            .gap(px(2.0))
                            .children(filtered.into_iter().enumerate().map(|(idx, item)| {
                                let is_sel = idx == selected_idx;
                                let is_recent = !matches!(
                                    &item.action,
                                    PaletteAction::SwitchRepo(_)
                                ) && recent_ids
                                    .iter()
                                    .any(|id| id == &item.action.command_id());
                                let action = item.action.clone();
                                let app_c = app_state.clone();
                                let overlay_c = overlay.clone();
                                let modal_c = modal_input.clone();
                                let stash_c = stash_msg_input.clone();
                                let clone_url_c = clone_url_input.clone();
                                let clone_name_c = clone_name_input.clone();
                                let branch_sw_c = branch_switcher_input.clone();
                                h_flex()
                                    .id(("palette-item", idx))
                                    .w_full()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .gap(px(8.0))
                                    .rounded(px(6.0))
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .when(is_sel, |row| row.bg(selected_bg))
                                    .when(!is_sel, |row| row.hover(|h| h.bg(theme.secondary)))
                                    .on_click(move |_, window, cx| {
                                        execute_palette_action(
                                            action.clone(),
                                            &app_c,
                                            &overlay_c,
                                            &modal_c,
                                            &stash_c,
                                            &clone_url_c,
                                            &clone_name_c,
                                            &branch_sw_c,
                                            window,
                                            cx,
                                        );
                                    })
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(8.0))
                                            .items_center()
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.secondary)
                                                    .text_size(px(10.5))
                                                    .text_color(theme.muted_foreground)
                                                    .child(item.category),
                                            )
                                            .when(is_recent, |row| {
                                                row.child(
                                                    div()
                                                        .px(px(4.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(recent_badge_bg)
                                                        .text_size(px(10.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(recent_badge_fg)
                                                        .child("最近"),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(12.5))
                                                    .text_color(theme.foreground)
                                                    .child(item.title),
                                            ),
                                    )
                                    .when_some(item.shortcut, |row, sc| {
                                        row.child(
                                            div()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(theme.sidebar)
                                                .border_1()
                                                .border_color(theme.border)
                                                .font_family(theme.mono_font_family.clone())
                                                .text_size(px(10.5))
                                                .text_color(theme.muted_foreground)
                                                .child(sc),
                                        )
                                    })
                            }))
                            .into_any_element()
                    }),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        PaletteAction, PaletteItem, context_lines_label, filter_palette_items, fuzzy_match_score,
        merge_lab_palette_item,
    };

    #[core::prelude::v1::test]
    fn test_merge_lab_palette_item_is_searchable() {
        let item = merge_lab_palette_item();
        assert_eq!(item.category, "测试");
        assert_eq!(item.action.command_id(), "create_merge_lab");

        let ordered = filter_palette_items(
            vec![
                PaletteItem {
                    title: "初始化新的 Git 仓库 (git init)…".to_string(),
                    category: "仓库",
                    keywords: "init 初始化".to_string(),
                    shortcut: None,
                    action: PaletteAction::InitRepo,
                },
                item,
            ],
            "三方合并",
            &[],
        );
        assert_eq!(ordered.len(), 1);
        assert_eq!(ordered[0].action.command_id(), "create_merge_lab");

        let by_keyword = filter_palette_items(vec![merge_lab_palette_item()], "merge lab", &[]);
        assert_eq!(by_keyword.len(), 1);
    }

    #[core::prelude::v1::test]
    fn test_fuzzy_match_score_substring_and_subsequence() {
        assert!(fuzzy_match_score("抓取远端更新 (Fetch)", "fetch").is_some());
        assert!(fuzzy_match_score("克隆远程仓库 (git clone)", "clone").is_some());
        assert!(fuzzy_match_score("切换到「Reflog 救援记录」", "rfg").is_some());
        assert!(fuzzy_match_score("打开本地仓库", "xyz").is_none());
    }

    #[core::prelude::v1::test]
    fn test_context_lines_label_matches_cycle_values() {
        assert_eq!(context_lines_label(3), "3 行");
        assert_eq!(context_lines_label(10), "10 行");
        assert_eq!(context_lines_label(100_000), "全部");
    }

    #[core::prelude::v1::test]
    fn test_filter_palette_items_does_not_pin_positional_switch_repo() {
        let items = vec![
            PaletteItem {
                title: "切换到仓库 A".to_string(),
                category: "仓库",
                keywords: "switch repo".to_string(),
                shortcut: None,
                action: PaletteAction::SwitchRepo(0),
            },
            PaletteItem {
                title: "抓取远端更新".to_string(),
                category: "Git",
                keywords: "fetch".to_string(),
                shortcut: None,
                action: PaletteAction::Fetch,
            },
        ];
        // 历史中同时残留了位置类 switch_repo:0 与真实最近命令 fetch：
        // 应忽略 switch_repo:0 的置顶权重，将 fetch 排在首位（而非让原位置在 0 的 SwitchRepo 领先）
        let recent = vec!["switch_repo:0".to_string(), "fetch".to_string()];
        let ordered = filter_palette_items(items, "", &recent);
        assert_eq!(ordered[0].action.command_id(), "fetch");
        assert_eq!(ordered[1].action.command_id(), "switch_repo:0");
    }

    #[core::prelude::v1::test]
    fn test_filter_palette_items_pins_recent_commands() {
        let items = vec![
            PaletteItem {
                title: "抓取远端更新".to_string(),
                category: "Git",
                keywords: "fetch".to_string(),
                shortcut: None,
                action: PaletteAction::Fetch,
            },
            PaletteItem {
                title: "开启 Diff 自动换行".to_string(),
                category: "视图",
                keywords: "diff wrap".to_string(),
                shortcut: None,
                action: PaletteAction::ToggleDiffWrap,
            },
            PaletteItem {
                title: "打开 Tine 配置目录".to_string(),
                category: "设置",
                keywords: "config dir".to_string(),
                shortcut: None,
                action: PaletteAction::OpenConfigDir,
            },
        ];

        let recent = vec!["open_config_dir".to_string(), "toggle_diff_wrap".to_string()];
        let ordered = filter_palette_items(items, "", &recent);
        let ids: Vec<String> = ordered.iter().map(|i| i.action.command_id()).collect();
        assert_eq!(ids, vec!["open_config_dir", "toggle_diff_wrap", "fetch"]);
    }
}
