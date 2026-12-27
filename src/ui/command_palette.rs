use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::AppThemeMode;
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
    SwitchBranch,
    NewBranch,
    NewTag,
    RefreshRepo,
    ViewHistory,
    ViewChanges,
    ViewStash,
    ViewReflog,
    ToggleDiffMode,
    ToggleAutoSplitHunks,
    OpenTerminal,
    OpenExplorer,
    OpenRepo,
    CloneRepo,
    InitRepo,
    SwitchRepo(usize),
    ToggleTheme,
    ToggleTabPosition,
    CycleAutoFetch,
    ToggleActivityLog,
    OpenSettings,
    ShowShortcuts,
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

/// 根据当前应用与仓库状态动态构建可执行命令列表
pub fn build_palette_items(app_state: &Entity<AppState>, cx: &App) -> Vec<PaletteItem> {
    let app = app_state.read(cx);
    let has_repo = app.active_repo().is_some();
    let theme_label = match app.theme {
        AppThemeMode::Dark => "切换到浅色外观",
        AppThemeMode::Light => "切换到深色外观",
    };
    let af_label = match app.auto_fetch_interval_minutes {
        0 => "开启后台定时自动抓取（当前：关闭）".to_string(),
        m => format!("切换后台定时自动抓取间隔（当前：每 {m} 分钟）"),
    };

    let mut items = Vec::new();
    if has_repo {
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
            title: "查看键盘快捷键速查表".to_string(),
            category: "帮助",
            keywords: "shortcuts keybindings help 快捷键 帮助".to_string(),
            shortcut: Some("F1"),
            action: PaletteAction::ShowShortcuts,
        },
    ]);

    items
}

/// 按当前输入过滤并排序命令条目
pub fn filter_palette_items(items: Vec<PaletteItem>, query: &str) -> Vec<PaletteItem> {
    let mut scored: Vec<(usize, usize, PaletteItem)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(orig_idx, item)| {
            let text = format!("{} {} {}", item.title, item.category, item.keywords);
            fuzzy_match_score(&text, query).map(|score| (score, orig_idx, item))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, item)| item).collect()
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
    let filtered = filter_palette_items(all_items, &state.query);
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
    use super::fuzzy_match_score;

    #[core::prelude::v1::test]
    fn test_fuzzy_match_score_substring_and_subsequence() {
        assert!(fuzzy_match_score("抓取远端更新 (Fetch)", "fetch").is_some());
        assert!(fuzzy_match_score("克隆远程仓库 (git clone)", "clone").is_some());
        assert!(fuzzy_match_score("切换到「Reflog 救援记录」", "rfg").is_some());
        assert!(fuzzy_match_score("打开本地仓库", "xyz").is_none());
    }
}
