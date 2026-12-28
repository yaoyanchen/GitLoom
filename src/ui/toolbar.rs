use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use std::path::PathBuf;

use crate::config::{AppThemeMode, TabPosition};
use crate::git::cli::init_repo;
use crate::state::app_state::AppState;
use crate::state::repo_state::StatusBannerKind;
use crate::ui::context_menu::{ContextMenuKind, InputModalKind, UiOverlayState};
use crate::ui::fetch_dialog::FetchDialogState;
use crate::ui::pull_dialog::PullDialogState;
use crate::ui::push_dialog::PushDialogState;
use crate::ui::win_theme::sync_native_window_chrome;

/// 仓库标签页拖拽载荷
#[derive(Clone, Debug)]
struct DraggedRepoTab {
    index: usize,
    name: String,
}

/// 拖拽过程中的浮动预览卡片
struct DraggedRepoTabView {
    name: String,
}

impl Render for DraggedRepoTabView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .px(px(10.0))
            .py(px(5.0))
            .gap(px(6.0))
            .rounded(px(6.0))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.ring)
            .shadow_md()
            .items_center()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.foreground)
            .child(Icon::new(IconName::Folder).size(px(13.0)))
            .child(self.name.clone())
    }
}

pub fn apply_tine_theme(mode: AppThemeMode, window: Option<&mut Window>, cx: &mut App) {
    let is_dark = crate::ui::win_theme::resolve_theme_is_dark(mode);
    let target = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(target, window, cx);
    Theme::update(cx, |theme| {
        // Windows 简体中文字体与代码等宽字体配置（对标 Fork 的紧凑桌面密度）
        theme.font_family = "Microsoft YaHei UI".into();
        theme.mono_font_family = "Consolas".into();
        theme.font_size = px(13.0);
        theme.mono_font_size = px(12.0);
    });
    // 同步 Windows 原生标题栏深浅色与窗口图标
    sync_native_window_chrome(mode);
}

/// 弹出 Windows 原生文件夹选择对话框并打开选中的本地 Git 仓库
pub fn trigger_open_repo_dialog(app_state: Entity<AppState>, cx: &mut App) {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(crate::i18n::s().prompt_open_repo.into()),
    });

    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = receiver.await
            && let Some(path) = paths.into_iter().next()
        {
            let _ = app_state.update(cx, |state, cx| {
                let _ = state.open_repo(path, cx);
            });
        }
    })
    .detach();
}

/// 弹出目录选择对话框，在所选目录执行 `git init` 并直接打开新仓库
pub fn trigger_init_repo_dialog(app_state: Entity<AppState>, cx: &mut App) {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(crate::i18n::s().prompt_init_repo.into()),
    });

    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = receiver.await
            && let Some(dir) = paths.into_iter().next()
        {
            let dir_for_init = dir.clone();
            let res = cx
                .background_executor()
                .spawn(async move { init_repo(&dir_for_init) })
                .await;
            match res {
                Ok(_) => {
                    let _ = app_state.update(cx, |state, cx| {
                        let _ = state.open_repo(dir, cx);
                    });
                }
                Err(err) => {
                    let _ = app_state.update(cx, |state, cx| {
                        state.last_error = Some(crate::i18n::fmt1(
                            crate::i18n::s().err_init_repo_fmt,
                            format_args!("{err:#}"),
                        ));
                        cx.notify();
                    });
                }
            }
        }
    })
    .detach();
}

/// 上图标 + 下文字的工具栏按钮（支持右上角数字角标，如待拉取/待推送提交数）
fn toolbar_icon_btn(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    active: bool,
    badge: Option<(usize, Rgba)>,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .id(id)
        .relative()
        .px(px(7.0))
        .py(px(3.0))
        .gap(px(1.5))
        .rounded(px(5.0))
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(active, |el| {
            el.bg(theme.secondary).text_color(theme.foreground)
        })
        .when(!active, |el| {
            el.text_color(theme.muted_foreground)
                .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
        })
        .on_click(on_click)
        .child(Icon::new(icon).size(px(14.0)))
        .child(div().text_size(px(10.5)).child(label))
        .when_some(badge.filter(|(count, _)| *count > 0), |el, (count, bg)| {
            el.child(
                div()
                    .absolute()
                    .top(px(1.0))
                    .right(px(2.0))
                    .min_w(px(15.0))
                    .h(px(15.0))
                    .px(px(4.0))
                    .rounded(px(99.0))
                    .bg(bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(if count > 99 {
                        "99+".to_string()
                    } else {
                        count.to_string()
                    }),
            )
        })
}

/// 左侧纵向仓库标签栏（「工作区」面板，展示分支与领先/落后徽章，支持打开/克隆/初始化）
pub fn render_left_repo_tabs(
    app_state: &Entity<AppState>,
    overlay: &Entity<UiOverlayState>,
    clone_url_input: &Entity<InputState>,
    clone_name_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = app_state.read(cx);
    let active_idx = state.active_repo_index;
    let default_clone_parent = state
        .active_repo()
        .and_then(|r| r.read(cx).repo_path.parent().map(|p| p.to_path_buf()));
    let items: Vec<(String, PathBuf, String, usize, usize, usize)> = state
        .open_repos
        .iter()
        .map(|repo| {
            let r = repo.read(cx);
            let branch = r
                .current_branch_name()
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| "HEAD".to_string());
            let (ahead, behind) = r.head_ahead_behind();
            (
                r.display_name(),
                r.repo_path.clone(),
                branch,
                r.working_tree.total_count(),
                ahead,
                behind,
            )
        })
        .collect();
    let total_tabs = items.len();
    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let app_for_open = app_state.clone();
    let app_for_init = app_state.clone();
    let overlay_for_clone = overlay.clone();
    let clone_url_c = clone_url_input.clone();
    let clone_name_c = clone_name_input.clone();

    let badge_bg = if is_dark {
        rgba(0x78350F88)
    } else {
        rgba(0xFEF3C7FF)
    };
    let badge_fg = if is_dark {
        rgb(0xFBBF24)
    } else {
        rgb(0xB45309)
    };

    v_flex()
        .id("tine-left-repo-tabs")
        .w(px(192.0))
        .h_full()
        .flex_none()
        .bg(theme.sidebar)
        .border_r_1()
        .border_color(theme.border)
        .p(px(8.0))
        .gap(px(6.0))
        .child(
            // 顶部标题行：工作区 + 打开/克隆/初始化快捷入口
            h_flex()
                .w_full()
                .px(px(2.0))
                .py(px(2.0))
                .gap(px(4.0))
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::Folder).size(px(13.0)).flex_none())
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(crate::i18n::s().toolbar_workspace),
                        ),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .id("left-clone-repo-btn")
                                .px(px(3.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .text_size(px(10.5))
                                .text_color(theme.muted_foreground)
                                .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                                .on_click(move |_, window, cx| {
                                    overlay_for_clone.update(cx, |o, cx| {
                                        o.open_clone_dialog(
                                            default_clone_parent.clone(),
                                            &clone_url_c,
                                            &clone_name_c,
                                            window,
                                            cx,
                                        );
                                    });
                                })
                                .child(crate::i18n::s().toolbar_clone),
                        )
                        .child(
                            div()
                                .id("left-init-repo-btn")
                                .px(px(3.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .text_size(px(10.5))
                                .text_color(theme.muted_foreground)
                                .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                                .on_click(move |_, _, cx| {
                                    trigger_init_repo_dialog(app_for_init.clone(), cx);
                                })
                                .child(crate::i18n::s().toolbar_init),
                        )
                        .child(
                            div()
                                .id("left-open-repo-plus")
                                .w(px(20.0))
                                .h(px(20.0))
                                .flex_none()
                                .rounded(px(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(theme.muted_foreground)
                                .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                                .on_click(move |_, _, cx| {
                                    trigger_open_repo_dialog(app_for_open.clone(), cx);
                                })
                                .child(Icon::new(IconName::Plus).size(px(13.0))),
                        ),
                ),
        )
        .child(
            v_flex()
                .id("left-repo-list-scroll")
                .flex_1()
                .gap(px(2.0))
                .overflow_y_scroll()
                .children(items.into_iter().enumerate().map(
                    |(idx, (name, repo_path, branch, changes, ahead, behind))| {
                        let is_active = idx == active_idx;
                        let app_for_tab = app_state.clone();
                        let app_for_close = app_state.clone();
                        let app_for_mid = app_state.clone();
                        let app_for_drop = app_state.clone();
                        let overlay_for_ctx = overlay.clone();
                        let drag_name = name.clone();
                        let ctx_name = name.clone();
                        let ctx_path = repo_path.clone();
                        let drop_ring = theme.ring;
                        let drop_bg = theme.secondary.opacity(0.85);

                        v_flex()
                            .id(("left-repo-tab", idx))
                            .px(px(8.0))
                            .py(px(5.0))
                            .gap(px(2.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .when(is_active, |el| {
                                el.bg(theme.secondary)
                                    .text_color(theme.foreground)
                                    .font_weight(FontWeight::MEDIUM)
                            })
                            .when(!is_active, |el| {
                                el.text_color(theme.sidebar_foreground)
                                    .hover(|h| h.bg(theme.secondary.opacity(0.6)))
                            })
                            .on_drag(
                                DraggedRepoTab {
                                    index: idx,
                                    name: drag_name,
                                },
                                |drag, _pos, _window, cx| {
                                    cx.new(|_| DraggedRepoTabView {
                                        name: drag.name.clone(),
                                    })
                                },
                            )
                            .drag_over::<DraggedRepoTab>(move |style, drag, _window, _cx| {
                                if drag.index == idx {
                                    style.opacity(0.5)
                                } else if drag.index < idx {
                                    style.bg(drop_bg).border_b_2().border_color(drop_ring)
                                } else {
                                    style.bg(drop_bg).border_t_2().border_color(drop_ring)
                                }
                            })
                            .on_drop(move |drag: &DraggedRepoTab, _window, cx| {
                                app_for_drop
                                    .update(cx, |s, cx| s.reorder_repo(drag.index, idx, cx));
                            })
                            .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                                cx.stop_propagation();
                                app_for_mid.update(cx, |s, cx| s.close_repo(idx, cx));
                            })
                            .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                                cx.stop_propagation();
                                overlay_for_ctx.update(cx, |o, cx| {
                                    o.open_menu(
                                        ContextMenuKind::RepoTab {
                                            position: ev.position,
                                            index: idx,
                                            repo_name: ctx_name.clone(),
                                            repo_path: ctx_path.clone(),
                                            total_count: total_tabs,
                                        },
                                        cx,
                                    );
                                });
                            })
                            .on_click(move |_, _, cx| {
                                app_for_tab.update(cx, |s, cx| s.set_active_repo(idx, cx));
                            })
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .text_size(px(12.5))
                                    .child(div().flex_1().min_w_0().truncate().child(name))
                                    .when(changes > 0, |row| {
                                        row.child(
                                            div()
                                                .px(px(5.0))
                                                .py(px(0.5))
                                                .rounded(px(99.0))
                                                .bg(badge_bg)
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(badge_fg)
                                                .child(changes.to_string()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("left-repo-close", idx))
                                            .px(px(2.0))
                                            .text_size(px(11.5))
                                            .text_color(theme.muted_foreground.opacity(0.7))
                                            .hover(|h| h.text_color(theme.foreground))
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                app_for_close
                                                    .update(cx, |s, cx| s.close_repo(idx, cx));
                                            })
                                            .child("×"),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(theme.muted_foreground)
                                    .child(div().flex_1().min_w_0().truncate().child(branch))
                                    .when(ahead > 0 || behind > 0, |row| {
                                        row.child(
                                            h_flex()
                                                .flex_none()
                                                .gap(px(3.0))
                                                .when(ahead > 0, |r| {
                                                    r.child(
                                                        div()
                                                            .text_color(rgb(0x16A34A))
                                                            .child(format!("↑{ahead}")),
                                                    )
                                                })
                                                .when(behind > 0, |r| {
                                                    r.child(
                                                        div()
                                                            .text_color(rgb(0x3B82F6))
                                                            .child(format!("↓{behind}")),
                                                    )
                                                }),
                                        )
                                    }),
                            )
                    },
                )),
        )
}

#[allow(clippy::too_many_arguments)]
pub fn render_toolbar(
    app_state: &Entity<AppState>,
    search_input: &Entity<InputState>,
    overlay: &Entity<UiOverlayState>,
    modal_input: &Entity<InputState>,
    stash_msg_input: &Entity<InputState>,
    clone_url_input: &Entity<InputState>,
    clone_name_input: &Entity<InputState>,
    branch_switcher_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = app_state.read(cx);
    let theme_mode = state.theme;
    let tab_position = state.tab_position;
    let active_idx = state.active_repo_index;
    let active_repo = state.active_repo();
    let default_clone_parent = active_repo
        .as_ref()
        .and_then(|r| r.read(cx).repo_path.parent().map(|p| p.to_path_buf()));
    let tab_items: Vec<(String, PathBuf, usize, usize, usize)> = state
        .open_repos
        .iter()
        .map(|repo| {
            let r = repo.read(cx);
            let (ahead, behind) = r.head_ahead_behind();
            (
                r.display_name(),
                r.repo_path.clone(),
                r.working_tree.total_count(),
                ahead,
                behind,
            )
        })
        .collect();
    let total_top_tabs = tab_items.len();
    let active_repo_name = tab_items
        .get(active_idx)
        .map(|(n, _, _, _, _)| n.clone())
        .unwrap_or_else(|| "GitLoom".to_string());
    let active_branch = active_repo
        .as_ref()
        .and_then(|r| r.read(cx).current_branch_name().map(ToOwned::to_owned));
    let (ahead_count, behind_count) = active_repo
        .as_ref()
        .map(|r| r.read(cx).head_ahead_behind())
        .unwrap_or((0, 0));

    let theme = cx.theme();
    let app_for_theme = app_state.clone();
    let app_for_tabs = app_state.clone();
    let app_for_open = app_state.clone();
    let repo_for_fetch = active_repo.clone();
    let repo_for_pull = active_repo.clone();
    let repo_for_push = active_repo.clone();
    let repo_for_refresh = active_repo.clone();
    let repo_for_terminal = active_repo.clone();
    let repo_for_explorer = active_repo.clone();
    let repo_for_settings = active_repo.clone();
    let overlay_for_repo_settings = overlay.clone();
    let repo_for_search_clear = active_repo.clone();
    let search_input_clear = search_input.clone();
    let has_search_query = active_repo
        .as_ref()
        .is_some_and(|r| !r.read(cx).search_query.is_empty());
    let overlay_for_branch = overlay.clone();
    let overlay_for_branch_pill = overlay.clone();
    let switcher_input_for_pill = branch_switcher_input.clone();
    let overlay_for_fetch = overlay.clone();
    let overlay_for_pull = overlay.clone();
    let overlay_for_push = overlay.clone();
    let overlay_for_stash = overlay.clone();
    let modal_input_for_branch = modal_input.clone();
    let stash_input_for_btn = stash_msg_input.clone();
    let has_active_repo = active_repo.is_some();

    v_flex()
        .id("tine-toolbar-wrapper")
        .w_full()
        .bg(theme.title_bar)
        .border_b_1()
        .border_color(theme.border)
        .child(
            // 主工具栏（52px 高，左操作组 | 中仓库卡片 | 右搜索与视图控制）
            h_flex()
                .id("tine-toolbar")
                .w_full()
                .h(px(52.0))
                .px(px(12.0))
                .gap(px(10.0))
                .items_center()
                .justify_between()
                .child(
                    // 左侧：工作区切换 + 高频 Git 图标+文字操作组（带领先/落后角标与即时反馈）
                    h_flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(toolbar_icon_btn(
                            "btn-tab-pos-toggle",
                            IconName::PanelLeft,
                            crate::i18n::s().toolbar_tabs,
                            tab_position == TabPosition::Left,
                            None,
                            cx,
                            move |_, _, cx| {
                                app_for_tabs.update(cx, |s, cx| {
                                    s.toggle_tab_position(cx);
                                });
                            },
                        ))
                        .child(div().w(px(1.0)).h(px(26.0)).mx(px(4.0)).bg(theme.border))
                        .child(toolbar_icon_btn(
                            "btn-fetch",
                            IconName::Download,
                            crate::i18n::s().toolbar_fetch,
                            false,
                            Some((behind_count, rgb(0x3B82F6))),
                            cx,
                            move |_, _, cx| {
                                if let Some(repo) = &repo_for_fetch {
                                    let (branches, remotes) = {
                                        let r = repo.read(cx);
                                        (r.branches.clone(), r.remotes.clone())
                                    };
                                    overlay_for_fetch.update(cx, |o, cx| {
                                        o.open_fetch_dialog(
                                            FetchDialogState::new(branches, remotes, None),
                                            cx,
                                        );
                                    });
                                }
                            },
                        ))
                        .child(toolbar_icon_btn(
                            "btn-pull",
                            IconName::ArrowDown,
                            crate::i18n::s().toolbar_pull,
                            false,
                            Some((behind_count, rgb(0x3B82F6))),
                            cx,
                            move |_, _, cx| {
                                if let Some(repo) = &repo_for_pull {
                                    let (branches, remotes) = {
                                        let r = repo.read(cx);
                                        (r.branches.clone(), r.remotes.clone())
                                    };
                                    overlay_for_pull.update(cx, |o, cx| {
                                        o.open_pull_dialog(
                                            PullDialogState::new(branches, remotes, None, None),
                                            cx,
                                        );
                                    });
                                }
                            },
                        ))
                        .child(toolbar_icon_btn(
                            "btn-push",
                            IconName::ArrowUp,
                            crate::i18n::s().toolbar_push,
                            false,
                            Some((ahead_count, rgb(0x16A34A))),
                            cx,
                            move |_, _, cx| {
                                if let Some(repo) = &repo_for_push {
                                    let (branches, remotes) = {
                                        let r = repo.read(cx);
                                        (r.branches.clone(), r.remotes.clone())
                                    };
                                    overlay_for_push.update(cx, |o, cx| {
                                        o.open_push_dialog(
                                            PushDialogState::new(branches, remotes, None, None),
                                            cx,
                                        );
                                    });
                                }
                            },
                        ))
                        .child(toolbar_icon_btn(
                            "btn-stash",
                            IconName::Inbox,
                            crate::i18n::s().toolbar_stash,
                            false,
                            None,
                            cx,
                            move |_, window, cx| {
                                if has_active_repo {
                                    overlay_for_stash.update(cx, |o, cx| {
                                        o.open_stash_dialog(&stash_input_for_btn, window, cx);
                                    });
                                }
                            },
                        ))
                        .child(div().w(px(1.0)).h(px(26.0)).mx(px(4.0)).bg(theme.border))
                        .child(toolbar_icon_btn(
                            "btn-branch",
                            IconName::GitBranch,
                            crate::i18n::s().toolbar_new_branch,
                            false,
                            None,
                            cx,
                            move |_, window, cx| {
                                if has_active_repo {
                                    overlay_for_branch.update(cx, |o, cx| {
                                        o.open_modal(
                                            InputModalKind::NewBranch {
                                                start_point: None,
                                                base_label: crate::i18n::s().toolbar_new_branch_base.to_string(),
                                            },
                                            "",
                                            &modal_input_for_branch,
                                            window,
                                            cx,
                                        );
                                    });
                                }
                            },
                        ))
                        .child(toolbar_icon_btn(
                            "btn-refresh",
                            IconName::RefreshCw,
                            crate::i18n::s().toolbar_refresh,
                            false,
                            None,
                            cx,
                            move |_, _, cx| {
                                if let Some(repo) = &repo_for_refresh {
                                    repo.update(cx, |r, cx| {
                                        r.show_feedback(
                                            StatusBannerKind::Success,
                                            crate::i18n::s().feedback_refresh_triggered,
                                            cx,
                                        );
                                        r.reload(cx);
                                    });
                                }
                            },
                        )),
                )
                .child(
                    // 中间：当前仓库名 + HEAD 分支胶囊（点击打开快速分支切换弹窗 Ctrl+B）
                    v_flex()
                        .id("toolbar-branch-pill")
                        .px(px(16.0))
                        .py(px(4.0))
                        .rounded(px(7.0))
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .items_center()
                        .justify_center()
                        .when(has_active_repo, |el| {
                            el.cursor_pointer()
                                .hover(|h| h.bg(theme.secondary).border_color(theme.ring))
                                .on_click(move |_, window, cx| {
                                    overlay_for_branch_pill.update(cx, |o, cx| {
                                        o.open_branch_switcher(&switcher_input_for_pill, window, cx);
                                    });
                                })
                        })
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(active_repo_name),
                        )
                        .when_some(active_branch, |el, branch| {
                            el.child(
                                h_flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(px(11.5))
                                    .text_color(rgb(0x16A34A))
                                    .child(Icon::new(IconName::Check).size(px(11.0)))
                                    .child(
                                        div()
                                            .text_color(theme.muted_foreground)
                                            .child(branch),
                                    )
                                    .child(
                                        Icon::new(IconName::ChevronDown)
                                            .size(px(11.0))
                                            .text_color(theme.muted_foreground),
                                    ),
                            )
                        }),
                )
                .child(
                    // 右侧：搜索框（带清空）+ 终端/资源管理器快捷入口 + 外观（深浅切换）
                    h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(3.0))
                                .child(div().w(px(210.0)).child(Input::new(search_input).small()))
                                .when(has_search_query, |row| {
                                    row.child(
                                        div()
                                            .id("toolbar-clear-search")
                                            .w(px(22.0))
                                            .h(px(22.0))
                                            .rounded(px(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(theme.muted_foreground)
                                            .hover(|h| {
                                                h.bg(theme.secondary).text_color(theme.foreground)
                                            })
                                            .on_click(move |_, window, cx| {
                                                search_input_clear.update(cx, |inp, cx| {
                                                    inp.set_value(String::new(), window, cx);
                                                });
                                                if let Some(repo) = &repo_for_search_clear {
                                                    repo.update(cx, |r, cx| {
                                                        r.set_search_query(String::new(), cx);
                                                    });
                                                }
                                            })
                                            .child("×"),
                                    )
                                }),
                        )
                        .child(div().w(px(1.0)).h(px(26.0)).mx(px(2.0)).bg(theme.border))
                        .child(toolbar_icon_btn(
                            "btn-open-terminal",
                            IconName::SquareTerminal,
                            crate::i18n::s().toolbar_terminal,
                            false,
                            None,
                            cx,
                            move |_, _, cx| {
                                if let Some(repo) = &repo_for_terminal {
                                    repo.update(cx, |r, cx| r.run_open_in_terminal(cx));
                                }
                            },
                        ))
                        .child(toolbar_icon_btn(
                            "btn-open-explorer",
                            IconName::FolderOpen,
                            crate::i18n::s().toolbar_folder,
                            false,
                            None,
                            cx,
                            move |_, _, cx| {
                                if let Some(repo) = &repo_for_explorer {
                                    repo.update(cx, |r, cx| {
                                        r.run_reveal_in_explorer(String::new(), cx);
                                    });
                                }
                            },
                        ))
                        .child(toolbar_icon_btn(
                            "btn-repo-settings",
                            IconName::Settings2,
                            crate::i18n::s().toolbar_repo_settings,
                            false,
                            None,
                            cx,
                            move |_, _, cx| {
                                if let Some(repo) = &repo_for_settings {
                                    crate::ui::repo_settings_dialog::open_repo_settings_dialog(
                                        overlay_for_repo_settings.clone(),
                                        repo.clone(),
                                        cx,
                                    );
                                }
                            },
                        ))
                        .child(toolbar_icon_btn(
                            "btn-theme-toggle",
                            if theme.is_dark() {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            },
                            match theme_mode {
                                AppThemeMode::System => crate::i18n::s().theme_auto_short,
                                AppThemeMode::Dark => crate::i18n::s().dark,
                                AppThemeMode::Light => crate::i18n::s().light,
                            },
                            false,
                            None,
                            cx,
                            move |_, window, cx| {
                                let next = app_for_theme.update(cx, |s, cx| s.toggle_theme(cx));
                                apply_tine_theme(next, Some(window), cx);
                            },
                        )),
                ),
        )
        .when(tab_position == TabPosition::Top, |wrapper| {
            let app_for_init_top = app_state.clone();
            let overlay_for_clone_top = overlay.clone();
            let clone_url_top = clone_url_input.clone();
            let clone_name_top = clone_name_input.clone();
            // 顶部横向标签模式：在工具栏下方显示清爽的多仓库标签条（含更改数与领先/落后徽章）
            wrapper.child(
                h_flex()
                    .w_full()
                    .h(px(34.0))
                    .px(px(10.0))
                    .gap(px(4.0))
                    .items_center()
                    .border_t_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar)
                    .children(tab_items.into_iter().enumerate().map(
                        |(idx, (name, repo_path, changes, ahead, behind))| {
                            let is_active = idx == active_idx;
                            let app_for_tab = app_state.clone();
                            let app_for_close = app_state.clone();
                            let app_for_mid = app_state.clone();
                            let app_for_drop = app_state.clone();
                            let overlay_for_ctx = overlay.clone();
                            let drag_name = name.clone();
                            let ctx_name = name.clone();
                            let ctx_path = repo_path.clone();
                            let drop_ring = theme.ring;
                            let drop_bg = theme.secondary.opacity(0.85);
                            h_flex()
                                .id(("repo-tab", idx))
                                .px(px(9.0))
                                .py(px(3.0))
                                .gap(px(5.0))
                                .rounded(px(5.0))
                                .items_center()
                                .text_size(px(12.5))
                                .cursor_pointer()
                                .when(is_active, |el| {
                                    el.bg(theme.background)
                                        .text_color(theme.foreground)
                                        .border_1()
                                        .border_color(theme.border)
                                })
                                .when(!is_active, |el| {
                                    el.text_color(theme.muted_foreground)
                                        .hover(|h| h.bg(theme.secondary))
                                })
                                .on_drag(
                                    DraggedRepoTab {
                                        index: idx,
                                        name: drag_name,
                                    },
                                    |drag, _pos, _window, cx| {
                                        cx.new(|_| DraggedRepoTabView {
                                            name: drag.name.clone(),
                                        })
                                    },
                                )
                                .drag_over::<DraggedRepoTab>(move |style, drag, _window, _cx| {
                                    if drag.index == idx {
                                        style.opacity(0.5)
                                    } else if drag.index < idx {
                                        style.bg(drop_bg).border_r_2().border_color(drop_ring)
                                    } else {
                                        style.bg(drop_bg).border_l_2().border_color(drop_ring)
                                    }
                                })
                                .on_drop(move |drag: &DraggedRepoTab, _window, cx| {
                                    app_for_drop
                                        .update(cx, |s, cx| s.reorder_repo(drag.index, idx, cx));
                                })
                                .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                                    cx.stop_propagation();
                                    app_for_mid.update(cx, |s, cx| s.close_repo(idx, cx));
                                })
                                .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                                    cx.stop_propagation();
                                    overlay_for_ctx.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::RepoTab {
                                                position: ev.position,
                                                index: idx,
                                                repo_name: ctx_name.clone(),
                                                repo_path: ctx_path.clone(),
                                                total_count: total_top_tabs,
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .on_click(move |_, _, cx| {
                                    app_for_tab.update(cx, |s, cx| s.set_active_repo(idx, cx));
                                })
                                .child(name)
                                .when(changes > 0, |row| {
                                    row.child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(0xD97706))
                                            .child(format!("({changes})")),
                                    )
                                })
                                .when(ahead > 0, |row| {
                                    row.child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(0x16A34A))
                                            .child(format!("↑{ahead}")),
                                    )
                                })
                                .when(behind > 0, |row| {
                                    row.child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(0x3B82F6))
                                            .child(format!("↓{behind}")),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("top-repo-close", idx))
                                        .text_size(px(12.0))
                                        .text_color(theme.muted_foreground)
                                        .hover(|h| h.text_color(theme.foreground))
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            app_for_close
                                                .update(cx, |s, cx| s.close_repo(idx, cx));
                                        })
                                        .child("×"),
                                )
                        },
                    ))
                    .child(
                        div()
                            .id("top-open-repo-plus")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.muted_foreground)
                            .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                            .on_click(move |_, _, cx| {
                                trigger_open_repo_dialog(app_for_open.clone(), cx);
                            })
                            .child(crate::i18n::s().toolbar_open_plus),
                    )
                    .child(
                        div()
                            .id("top-clone-repo-btn")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.muted_foreground)
                            .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                            .on_click(move |_, window, cx| {
                                overlay_for_clone_top.update(cx, |o, cx| {
                                    o.open_clone_dialog(
                                        default_clone_parent.clone(),
                                        &clone_url_top,
                                        &clone_name_top,
                                        window,
                                        cx,
                                    );
                                });
                            })
                            .child(crate::i18n::s().toolbar_clone),
                    )
                    .child(
                        div()
                            .id("top-init-repo-btn")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.muted_foreground)
                            .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                            .on_click(move |_, _, cx| {
                                trigger_init_repo_dialog(app_for_init_top.clone(), cx);
                            })
                            .child(crate::i18n::s().toolbar_init),
                    ),
            )
        })
}
