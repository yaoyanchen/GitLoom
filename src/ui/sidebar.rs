use std::collections::BTreeMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{MainViewMode, SubmoduleStatusKind};
use crate::state::app_state::AppState;
use crate::state::repo_state::{RepoState, SortOrder};
use crate::ui::context_menu::{ContextMenuKind, UiOverlayState};

#[derive(Clone)]
struct BranchEntry {
    full_name: String,
    leaf_name: String,
    is_remote: bool,
    is_head: bool,
    upstream: Option<String>,
    oid: String,
    ahead: usize,
    behind: usize,
}

/// 将分支列表按首个 `/` 拆分为根目录项与可折叠文件夹分组（如 feature/xxx、origin/xxx）
fn group_branches(items: Vec<BranchEntry>) -> (BTreeMap<String, Vec<BranchEntry>>, Vec<BranchEntry>) {
    let mut folders: BTreeMap<String, Vec<BranchEntry>> = BTreeMap::new();
    let mut root_items: Vec<BranchEntry> = Vec::new();

    for mut item in items {
        if let Some((prefix, rest)) = item.full_name.split_once('/') {
            item.leaf_name = rest.to_string();
            folders.entry(prefix.to_string()).or_default().push(item);
        } else {
            root_items.push(item);
        }
    }

    (folders, root_items)
}

pub fn render_sidebar(
    app_state: &Entity<AppState>,
    repo: &Entity<RepoState>,
    branch_filter_input: &Entity<InputState>,
    overlay: &Entity<UiOverlayState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let repo_name = state.display_name();
    let repo_root = state.repo_path.clone();
    let active_view = state.active_view;
    let selected_stash_index = state.selected_stash_index;
    let changes_count = state.working_tree.total_count();
    let has_branch_filter = !state.branch_filter.is_empty();
    let filter = state.branch_filter.trim().to_lowercase();
    let collapsed = state.collapsed_groups.clone();
    let current_branch = state.current_branch_name().map(ToOwned::to_owned);
    let configured_remotes = state.remotes.clone();
    let remote_urls = state.remote_urls.clone();
    let stashes: Vec<_> = state
        .stashes
        .iter()
        .filter(|s| {
            filter.is_empty()
                || s.message.to_lowercase().contains(&filter)
                || s.name.to_lowercase().contains(&filter)
        })
        .cloned()
        .collect();
    let submodules: Vec<_> = state
        .submodules
        .iter()
        .filter(|sm| {
            filter.is_empty()
                || sm.name.to_lowercase().contains(&filter)
                || sm.path.to_lowercase().contains(&filter)
        })
        .cloned()
        .collect();
    let worktrees: Vec<_> = state
        .worktrees
        .iter()
        .filter(|wt| {
            filter.is_empty()
                || wt.name.to_lowercase().contains(&filter)
                || wt.path.to_lowercase().contains(&filter)
                || wt
                    .branch
                    .as_deref()
                    .is_some_and(|b| b.to_lowercase().contains(&filter))
        })
        .cloned()
        .collect();
    let branch_sort = state.branch_sort;
    let tag_sort = state.tag_sort;
    let commit_order: std::collections::HashMap<&str, usize> = state
        .commits
        .iter()
        .enumerate()
        .map(|(i, c)| (c.oid.as_str(), i))
        .collect();

    let mut local_entries: Vec<BranchEntry> = state
        .branches
        .iter()
        .filter(|b| !b.is_remote)
        .filter(|b| filter.is_empty() || b.name.to_lowercase().contains(&filter))
        .map(|b| BranchEntry {
            full_name: b.name.clone(),
            leaf_name: b.name.clone(),
            is_remote: false,
            is_head: b.is_head,
            upstream: None,
            oid: b.target_oid.clone(),
            ahead: b.ahead,
            behind: b.behind,
        })
        .collect();

    let mut remote_entries: Vec<BranchEntry> = state
        .branches
        .iter()
        .filter(|b| b.is_remote)
        .filter(|b| filter.is_empty() || b.name.to_lowercase().contains(&filter))
        .map(|b| BranchEntry {
            full_name: b.name.clone(),
            leaf_name: b.name.clone(),
            is_remote: true,
            is_head: false,
            upstream: None,
            oid: b.target_oid.clone(),
            ahead: 0,
            behind: 0,
        })
        .collect();

    let sort_branches = |entries: &mut Vec<BranchEntry>| match branch_sort {
        SortOrder::AlphaAsc => entries.sort_by(|a, b| a.full_name.cmp(&b.full_name)),
        SortOrder::AlphaDesc => entries.sort_by(|a, b| b.full_name.cmp(&a.full_name)),
        SortOrder::Recent => entries.sort_by_key(|e| {
            commit_order.get(e.oid.as_str()).copied().unwrap_or(usize::MAX)
        }),
    };
    sort_branches(&mut local_entries);
    sort_branches(&mut remote_entries);

    let mut tags: Vec<(String, String)> = state
        .tags
        .iter()
        .filter(|t| filter.is_empty() || t.name.to_lowercase().contains(&filter))
        .map(|t| (t.name.clone(), t.target_oid.clone()))
        .collect();
    match tag_sort {
        SortOrder::AlphaAsc => tags.sort_by(|a, b| a.0.cmp(&b.0)),
        SortOrder::AlphaDesc => tags.sort_by(|a, b| b.0.cmp(&a.0)),
        SortOrder::Recent => tags.sort_by_key(|(_, oid)| {
            commit_order.get(oid.as_str()).copied().unwrap_or(usize::MAX)
        }),
    }

    let local_total = local_entries.len();
    let (local_folders, local_roots) = group_branches(local_entries);
    let (mut remote_folders, remote_roots) = group_branches(remote_entries);
    // 确保所有已配置的远端仓库（即使尚未拉取任何远端分支）都能显示并支持右键编辑/抓取/删除
    for remote in &configured_remotes {
        if filter.is_empty() || remote.to_lowercase().contains(&filter) {
            remote_folders.entry(remote.clone()).or_default();
        }
    }
    let remote_count = remote_folders.len();
    let tag_count = tags.len();

    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let repo_changes = repo.clone();
    let repo_history = repo.clone();
    let repo_reflog = repo.clone();

    let active_nav_bg = if is_dark {
        rgba(0x1E3A8A66)
    } else {
        rgba(0xDBEAFEFF)
    };
    let active_nav_fg = if is_dark {
        rgb(0x93C5FD)
    } else {
        rgb(0x1D4ED8)
    };
    let amber_bg = if is_dark {
        rgba(0x78350F88)
    } else {
        rgba(0xFEF3C7FF)
    };
    let amber_fg = if is_dark {
        rgb(0xFBBF24)
    } else {
        rgb(0xB45309)
    };

    let render_branch_leaf = |entry: BranchEntry,
                              id_prefix: &'static str,
                              idx: usize,
                              indent_px: f32,
                              repo: &Entity<RepoState>,
                              overlay: &Entity<UiOverlayState>,
                              current_branch: &Option<String>,
                              theme: &gpui_kit::component::theme::Theme| {
        let repo_jump = repo.clone();
        let repo_dbl = repo.clone();
        let overlay_dbl = overlay.clone();
        let overlay_ctx = overlay.clone();
        let ab_text = match (entry.ahead, entry.behind) {
            (0, 0) => String::new(),
            (a, 0) => format!("↑{a}"),
            (0, b) => format!("↓{b}"),
            (a, b) => format!("↑{a} ↓{b}"),
        };
        let is_head = entry.is_head;
        let is_remote = entry.is_remote;
        let full_name = entry.full_name.clone();
        let full_name_dbl = entry.full_name.clone();
        let upstream = entry.upstream.clone();
        let curr_br = current_branch.clone();
        let oid = entry.oid.clone();

        h_flex()
            .id((id_prefix, idx))
            .pl(px(indent_px))
            .pr(px(6.0))
            .py(px(1.5))
            .rounded(px(4.0))
            .justify_between()
            .items_center()
            .gap(px(5.0))
            .cursor_pointer()
            .hover(|h| h.bg(theme.secondary))
            .on_click(move |_, _, cx| {
                repo_jump.update(cx, |r, cx| r.jump_to_oid(oid.clone(), cx));
            })
                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                        if event.click_count == 2 && !is_head {
                            crate::ui::context_menu::request_checkout_branch(
                                &overlay_dbl,
                                &repo_dbl,
                                full_name_dbl.clone(),
                                is_remote,
                                cx,
                            );
                        }
                    })
            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                cx.stop_propagation();
                overlay_ctx.update(cx, |o, cx| {
                    o.open_menu(
                        ContextMenuKind::Branch {
                            position: event.position,
                            branch_name: full_name.clone(),
                            is_remote,
                            is_head,
                            upstream: upstream.clone(),
                            current_branch: curr_br.clone(),
                        },
                        cx,
                    );
                });
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(5.0))
                    .child(if is_head {
                        Icon::new(IconName::Check)
                            .size(px(12.0))
                            .text_color(rgb(0x16A34A))
                    } else {
                        Icon::new(IconName::GitBranch)
                            .size(px(12.0))
                            .text_color(theme.muted_foreground)
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .when(is_head, |d| {
                                d.font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                            })
                            .when(!is_head, |d| d.text_color(theme.sidebar_foreground))
                            .child(entry.leaf_name),
                    ),
            )
            .when(!ab_text.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(11.0))
                        .text_color(theme.muted_foreground)
                        .child(ab_text),
                )
            })
    };

    v_flex()
        .id("tine-sidebar")
        .size_full()
        .bg(theme.sidebar)
        .p(px(8.0))
        .gap(px(6.0))
        .child(
            // 仓库标题行
            h_flex()
                .w_full()
                .px(px(4.0))
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(repo_name),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.muted_foreground)
                        .child("Git"),
                ),
        )
        .child(
            // 本地更改 & 全部提交
            v_flex()
                .gap(px(3.0))
                .child(
                    h_flex()
                        .id("nav-changes")
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .justify_between()
                        .items_center()
                        .text_size(px(13.5))
                        .cursor_pointer()
                        .when(active_view == MainViewMode::Changes, |el| {
                            el.bg(active_nav_bg)
                                .text_color(active_nav_fg)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(active_view != MainViewMode::Changes, |el| {
                            el.text_color(theme.sidebar_foreground)
                                .hover(|h| h.bg(theme.secondary))
                        })
                        .on_click(move |_, _, cx| {
                            repo_changes.update(cx, |r, cx| {
                                r.set_active_view(MainViewMode::Changes, cx);
                            });
                        })
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(7.0))
                                .child(Icon::new(IconName::FileDiff).size(px(14.0)))
                                .child("本地更改"),
                        )
                        .when(changes_count > 0, |row| {
                            row.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(99.0))
                                    .bg(amber_bg)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(amber_fg)
                                    .child(changes_count.to_string()),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .id("nav-history")
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .items_center()
                        .gap(px(7.0))
                        .text_size(px(13.5))
                        .cursor_pointer()
                        .when(active_view == MainViewMode::History, |el| {
                            el.bg(active_nav_bg)
                                .text_color(active_nav_fg)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(active_view != MainViewMode::History, |el| {
                            el.text_color(theme.sidebar_foreground)
                                .hover(|h| h.bg(theme.secondary))
                        })
                        .on_click(move |_, _, cx| {
                            repo_history.update(cx, |r, cx| {
                                r.set_active_view(MainViewMode::History, cx);
                            });
                        })
                        .child(Icon::new(IconName::GitCommitHorizontal).size(px(14.0)))
                        .child("全部提交"),
                )
                .child(
                    h_flex()
                        .id("nav-reflog")
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .items_center()
                        .gap(px(7.0))
                        .text_size(px(13.0))
                        .cursor_pointer()
                        .when(active_view == MainViewMode::Reflog, |el| {
                            el.bg(active_nav_bg)
                                .text_color(active_nav_fg)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(active_view != MainViewMode::Reflog, |el| {
                            el.text_color(theme.sidebar_foreground)
                                .hover(|h| h.bg(theme.secondary))
                        })
                        .on_click(move |_, _, cx| {
                            repo_reflog.update(cx, |r, cx| {
                                r.set_active_view(MainViewMode::Reflog, cx);
                            });
                        })
                        .child(Icon::new(IconName::Undo2).size(px(13.5)))
                        .child("Reflog"),
                ),
        )
        .child({
            // 分支过滤输入框（带一键清空按钮）
            let bf_clear = branch_filter_input.clone();
            let repo_bf_clear = repo.clone();
            h_flex()
                .w_full()
                .items_center()
                .gap(px(4.0))
                .child(div().flex_1().min_w_0().child(Input::new(branch_filter_input).small()))
                .when(has_branch_filter, |row| {
                    row.child(
                        div()
                            .id("sidebar-clear-branch-filter")
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.muted_foreground)
                            .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                            .on_click(move |_, window, cx| {
                                bf_clear.update(cx, |inp, cx| {
                                    inp.set_value(String::new(), window, cx);
                                });
                                repo_bf_clear.update(cx, |r, cx| {
                                    r.set_branch_filter(String::new(), cx);
                                });
                            })
                            .child("×"),
                    )
                })
        })
        .child(
            // 可滚动树：本地分支 + 远端分支 + 标签 + 储藏 + 子模块
            v_flex()
                .id("sidebar-tree-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .gap(px(12.0))
                .child({
                    // 本地分支
                    let local_collapsed = collapsed.contains("section/local_branches");
                    let ov = overlay.clone();
                    let repo_toggle_loc = repo.clone();
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .id("sidebar-hdr-branches")
                                .px(px(4.0))
                                .py(px(2.0))
                                .gap(px(4.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|h| h.bg(theme.secondary))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.muted_foreground)
                                .on_click(move |_, _, cx| {
                                    repo_toggle_loc.update(cx, |r, cx| {
                                        r.toggle_group("section/local_branches".to_string(), cx);
                                    });
                                })
                                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                    cx.stop_propagation();
                                    ov.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::BranchesHeader {
                                                position: event.position,
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            Icon::new(if local_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .size(px(11.0)),
                                        )
                                        .child("本地分支"),
                                )
                                .when(local_total > 0, |hdr| {
                                    hdr.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(local_total.to_string()),
                                    )
                                }),
                        )
                        .when(!local_collapsed, |sec| {
                            sec
                        .children(local_folders.into_iter().enumerate().map(
                            |(g_idx, (folder_name, children))| {
                                let group_key = format!("local/{folder_name}");
                                let is_collapsed = collapsed.contains(&group_key);
                                let repo_toggle = repo.clone();
                                let key_for_click = group_key.clone();

                                v_flex()
                                    .gap(px(0.5))
                                    .child(
                                        h_flex()
                                            .id(("local-folder", g_idx))
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .gap(px(4.0))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(theme.sidebar_foreground)
                                            .hover(|h| h.bg(theme.secondary))
                                            .on_click(move |_, _, cx| {
                                                repo_toggle.update(cx, |r, cx| {
                                                    r.toggle_group(key_for_click.clone(), cx);
                                                });
                                            })
                                            .child(
                                                Icon::new(if is_collapsed {
                                                    IconName::ChevronRight
                                                } else {
                                                    IconName::ChevronDown
                                                })
                                                .size(px(12.0))
                                                .text_color(theme.muted_foreground),
                                            )
                                            .child(
                                                Icon::new(IconName::Folder)
                                                    .size(px(13.0))
                                                    .text_color(theme.muted_foreground),
                                            )
                                            .child(folder_name),
                                    )
                                    .when(!is_collapsed, |el| {
                                        el.children(children.into_iter().enumerate().map(
                                            |(c_idx, entry)| {
                                                render_branch_leaf(
                                                    entry,
                                                    "local-folder-branch",
                                                    g_idx * 1000 + c_idx,
                                                    26.0,
                                                    repo,
                                                    overlay,
                                                    &current_branch,
                                                    theme,
                                                )
                                            },
                                        ))
                                    })
                            },
                        ))
                        .children(local_roots.into_iter().enumerate().map(|(idx, entry)| {
                            render_branch_leaf(
                                entry,
                                "local-root-branch",
                                idx,
                                10.0,
                                repo,
                                overlay,
                                &current_branch,
                                theme,
                            )
                        }))
                        })
                })
                .child({
                    // 远端分支
                    let remotes_collapsed = collapsed.contains("section/remotes");
                    let ov = overlay.clone();
                    let repo_toggle_rem = repo.clone();
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .id("sidebar-hdr-remotes")
                                .px(px(4.0))
                                .py(px(2.0))
                                .gap(px(4.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|h| h.bg(theme.secondary))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.muted_foreground)
                                .on_click(move |_, _, cx| {
                                    repo_toggle_rem.update(cx, |r, cx| {
                                        r.toggle_group("section/remotes".to_string(), cx);
                                    });
                                })
                                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                    cx.stop_propagation();
                                    ov.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::RemotesHeader {
                                                position: event.position,
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            Icon::new(if remotes_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .size(px(11.0)),
                                        )
                                        .child("远端分支"),
                                )
                                .when(remote_count > 0, |hdr| {
                                    hdr.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(remote_count.to_string()),
                                    )
                                }),
                        )
                        .when(!remotes_collapsed, |sec| {
                            sec.when(remote_folders.is_empty() && remote_roots.is_empty(), |el| {
                                el.child(
                                    div()
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child("暂无远程仓库（右键标题可添加）"),
                                )
                            })
                            .children(remote_folders.into_iter().enumerate().map(
                                |(g_idx, (folder_name, children))| {
                                    let group_key = format!("remote/{folder_name}");
                                    let is_collapsed = collapsed.contains(&group_key);
                                    let repo_toggle = repo.clone();
                                    let key_for_click = group_key.clone();
                                    let ov_remote = overlay.clone();
                                    let r_name_ctx = folder_name.clone();
                                    let r_url_ctx = remote_urls
                                        .get(&folder_name)
                                        .cloned()
                                        .unwrap_or_default();
                                    let child_count = children.len();

                                    v_flex()
                                        .gap(px(0.5))
                                        .child(
                                            h_flex()
                                                .id(("remote-folder", g_idx))
                                                .px(px(6.0))
                                                .py(px(1.5))
                                                .gap(px(4.0))
                                                .rounded(px(4.0))
                                                .items_center()
                                                .justify_between()
                                                .cursor_pointer()
                                                .text_size(px(12.0))
                                                .text_color(theme.sidebar_foreground)
                                                .hover(|h| h.bg(theme.secondary))
                                                .on_click(move |_, _, cx| {
                                                    repo_toggle.update(cx, |r, cx| {
                                                        r.toggle_group(key_for_click.clone(), cx);
                                                    });
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    move |event, _, cx| {
                                                        cx.stop_propagation();
                                                        ov_remote.update(cx, |o, cx| {
                                                            o.open_menu(
                                                                ContextMenuKind::RemoteItem {
                                                                    position: event.position,
                                                                    remote_name: r_name_ctx.clone(),
                                                                    url: r_url_ctx.clone(),
                                                                },
                                                                cx,
                                                            );
                                                        });
                                                    },
                                                )
                                                .child(
                                                    h_flex()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .items_center()
                                                        .gap(px(5.0))
                                                        .child(
                                                            Icon::new(if is_collapsed {
                                                                IconName::ChevronRight
                                                            } else {
                                                                IconName::ChevronDown
                                                            })
                                                            .size(px(12.0))
                                                            .text_color(theme.muted_foreground),
                                                        )
                                                        .child(
                                                            Icon::new(IconName::Globe)
                                                                .size(px(13.0))
                                                                .text_color(theme.muted_foreground),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(folder_name),
                                                        ),
                                                )
                                                .when(child_count > 0, |row| {
                                                    row.child(
                                                        div()
                                                            .flex_none()
                                                            .text_size(px(11.0))
                                                            .text_color(theme.muted_foreground)
                                                            .child(child_count.to_string()),
                                                    )
                                                }),
                                        )
                                        .when(!is_collapsed, |el| {
                                            el.children(children.into_iter().enumerate().map(
                                                |(c_idx, entry)| {
                                                    render_branch_leaf(
                                                        entry,
                                                        "remote-folder-branch",
                                                        g_idx * 1000 + c_idx,
                                                        26.0,
                                                        repo,
                                                        overlay,
                                                        &current_branch,
                                                        theme,
                                                    )
                                                },
                                            ))
                                        })
                                },
                            ))
                            .children(remote_roots.into_iter().enumerate().map(|(idx, entry)| {
                                render_branch_leaf(
                                    entry,
                                    "remote-root-branch",
                                    idx,
                                    10.0,
                                    repo,
                                    overlay,
                                    &current_branch,
                                    theme,
                                )
                            }))
                        })
                })
                .child({
                    // 标签
                    let tags_collapsed = collapsed.contains("section/tags");
                    let ov = overlay.clone();
                    let repo_toggle_tags = repo.clone();
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .id("sidebar-hdr-tags")
                                .px(px(4.0))
                                .py(px(2.0))
                                .gap(px(4.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|h| h.bg(theme.secondary))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.muted_foreground)
                                .on_click(move |_, _, cx| {
                                    repo_toggle_tags.update(cx, |r, cx| {
                                        r.toggle_group("section/tags".to_string(), cx);
                                    });
                                })
                                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                    cx.stop_propagation();
                                    ov.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::TagsHeader {
                                                position: event.position,
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            Icon::new(if tags_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .size(px(11.0)),
                                        )
                                        .child("标签"),
                                )
                                .when(tag_count > 0, |hdr| {
                                    hdr.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(tag_count.to_string()),
                                    )
                                }),
                        )
                        .when(!tags_collapsed && tags.is_empty(), |el| {
                            el.child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .text_size(px(12.5))
                                    .text_color(theme.muted_foreground)
                                    .child("暂无标签"),
                            )
                        })
                        .when(!tags_collapsed, |sec| {
                            sec.children(tags.into_iter().enumerate().map(|(idx, (name, oid))| {
                            let repo_jump = repo.clone();
                            let ov_tag = overlay.clone();
                            let tag_name_ctx = name.clone();
                            let tag_oid_ctx = oid.clone();
                            h_flex()
                                .id(("tag-item", idx))
                                .px(px(10.0))
                                .py(px(1.5))
                                .gap(px(5.0))
                                .rounded(px(4.0))
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .text_color(theme.sidebar_foreground)
                                .hover(|h| h.bg(theme.secondary))
                                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                    cx.stop_propagation();
                                    ov_tag.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::TagItem {
                                                position: event.position,
                                                tag_name: tag_name_ctx.clone(),
                                                oid: tag_oid_ctx.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .on_click(move |_, _, cx| {
                                    repo_jump.update(cx, |r, cx| r.jump_to_oid(oid.clone(), cx));
                                })
                                .child(
                                    Icon::new(IconName::Tag)
                                        .size(px(12.5))
                                        .text_color(theme.muted_foreground),
                                )
                                .child(div().flex_1().min_w_0().truncate().child(name))
                            }))
                        })
                })
                .child({
                    // 储藏 (Stashes)
                    let stashes_collapsed = collapsed.contains("section/stashes");
                    let stash_count = stashes.len();
                    let repo_toggle_st = repo.clone();
                    let ov_st_hdr = overlay.clone();
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .id("sidebar-hdr-stashes")
                                .px(px(4.0))
                                .py(px(2.0))
                                .gap(px(4.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|h| h.bg(theme.secondary))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.muted_foreground)
                                .on_click(move |_, _, cx| {
                                    repo_toggle_st.update(cx, |r, cx| {
                                        r.toggle_group("section/stashes".to_string(), cx);
                                    });
                                })
                                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                    cx.stop_propagation();
                                    ov_st_hdr.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::StashesHeader {
                                                position: event.position,
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            Icon::new(if stashes_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .size(px(11.0)),
                                        )
                                        .child("储藏"),
                                )
                                .when(stash_count > 0, |hdr| {
                                    hdr.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(stash_count.to_string()),
                                    )
                                }),
                        )
                        .when(!stashes_collapsed && stashes.is_empty(), |el| {
                            el.child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .text_size(px(12.5))
                                    .text_color(theme.muted_foreground)
                                    .child("暂无储藏"),
                            )
                        })
                        .when(!stashes_collapsed, |el| {
                            el.children(stashes.into_iter().enumerate().map(|(idx, s)| {
                                let is_active = active_view == MainViewMode::Stash
                                    && selected_stash_index == Some(s.index);
                                let repo_sel = repo.clone();
                                let ov_st = overlay.clone();
                                let st_index = s.index;
                                let st_name = s.name.clone();
                                let st_msg = s.message.clone();
                                // 去掉 git 默认前缀 `On <branch>: ` 或 `WIP on <branch>: ` 让列表更紧凑
                                let display_msg = s
                                    .message
                                    .split_once(": ")
                                    .map(|(_, rest)| rest.to_string())
                                    .filter(|r| !r.is_empty())
                                    .unwrap_or_else(|| s.message.clone());
                                h_flex()
                                    .id(("stash-item", idx))
                                    .px(px(10.0))
                                    .py(px(1.5))
                                    .gap(px(5.0))
                                    .rounded(px(4.0))
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .when(is_active, |row| {
                                        row.bg(active_nav_bg)
                                            .text_color(active_nav_fg)
                                            .font_weight(FontWeight::MEDIUM)
                                    })
                                    .when(!is_active, |row| {
                                        row.text_color(theme.sidebar_foreground)
                                            .hover(|h| h.bg(theme.secondary))
                                    })
                                    .on_click(move |_, _, cx| {
                                        repo_sel.update(cx, |r, cx| r.select_stash(st_index, cx));
                                    })
                                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                        cx.stop_propagation();
                                        ov_st.update(cx, |o, cx| {
                                            o.open_menu(
                                                ContextMenuKind::StashItem {
                                                    position: event.position,
                                                    index: st_index,
                                                    name: st_name.clone(),
                                                    message: st_msg.clone(),
                                                },
                                                cx,
                                            );
                                        });
                                    })
                                    .child(
                                        Icon::new(IconName::Inbox)
                                            .size(px(12.5))
                                            .text_color(theme.muted_foreground),
                                    )
                                    .child(div().flex_1().min_w_0().truncate().child(display_msg))
                            }))
                        })
                })
                .child({
                    // 子模块 (Submodules)
                    let sm_collapsed = collapsed.contains("section/submodules");
                    let sm_count = submodules.len();
                    let repo_toggle_sm = repo.clone();
                    let ov_sm_hdr = overlay.clone();
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .id("sidebar-hdr-submodules")
                                .px(px(4.0))
                                .py(px(2.0))
                                .gap(px(4.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|h| h.bg(theme.secondary))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.muted_foreground)
                                .on_click(move |_, _, cx| {
                                    repo_toggle_sm.update(cx, |r, cx| {
                                        r.toggle_group("section/submodules".to_string(), cx);
                                    });
                                })
                                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                    cx.stop_propagation();
                                    ov_sm_hdr.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::SubmodulesHeader {
                                                position: event.position,
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            Icon::new(if sm_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .size(px(11.0)),
                                        )
                                        .child("子模块"),
                                )
                                .when(sm_count > 0, |hdr| {
                                    hdr.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(sm_count.to_string()),
                                    )
                                }),
                        )
                        .when(!sm_collapsed && submodules.is_empty(), |el| {
                            el.child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .text_size(px(12.5))
                                    .text_color(theme.muted_foreground)
                                    .child("暂无子模块"),
                            )
                        })
                        .when(!sm_collapsed, |el| {
                            el.children(submodules.into_iter().enumerate().map(|(idx, sm)| {
                                let initialized = !matches!(
                                    sm.status,
                                    SubmoduleStatusKind::Uninitialized
                                        | SubmoduleStatusKind::Missing
                                );
                                let app_dbl = app_state.clone();
                                let full_sub_path = repo_root.join(sm.path.replace('/', "\\"));
                                let ov_sm = overlay.clone();
                                let sm_name_ctx = sm.name.clone();
                                let sm_path_ctx = sm.path.clone();
                                let sm_url_ctx = sm.url.clone();
                                let show_badge = sm.status != SubmoduleStatusKind::Clean;
                                let (badge_bg, badge_fg) = match sm.status {
                                    SubmoduleStatusKind::Modified
                                    | SubmoduleStatusKind::OutOfSync => (amber_bg, amber_fg),
                                    SubmoduleStatusKind::Uninitialized
                                    | SubmoduleStatusKind::Missing => {
                                        if is_dark {
                                            (rgba(0x37415188), rgb(0x9CA3AF))
                                        } else {
                                            (rgba(0xF3F4F6FF), rgb(0x4B5563))
                                        }
                                    }
                                    SubmoduleStatusKind::Clean => (amber_bg, amber_fg),
                                };
                                h_flex()
                                    .id(("submodule-item", idx))
                                    .px(px(10.0))
                                    .py(px(1.5))
                                    .gap(px(5.0))
                                    .rounded(px(4.0))
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.sidebar_foreground)
                                    .hover(|h| h.bg(theme.secondary))
                                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                        if event.click_count == 2 && initialized {
                                            app_dbl.update(cx, |s, cx| {
                                                let _ = s.open_repo(full_sub_path.clone(), cx);
                                            });
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                        cx.stop_propagation();
                                        ov_sm.update(cx, |o, cx| {
                                            o.open_menu(
                                                ContextMenuKind::SubmoduleItem {
                                                    position: event.position,
                                                    name: sm_name_ctx.clone(),
                                                    path: sm_path_ctx.clone(),
                                                    url: sm_url_ctx.clone(),
                                                    initialized,
                                                },
                                                cx,
                                            );
                                        });
                                    })
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                Icon::new(IconName::Folder)
                                                    .size(px(13.0))
                                                    .text_color(theme.muted_foreground),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(sm.name),
                                            ),
                                    )
                                    .when(show_badge, |row| {
                                        row.child(
                                            div()
                                                .flex_none()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(badge_bg)
                                                .text_size(px(10.5))
                                                .text_color(badge_fg)
                                                .child(sm.status.label()),
                                        )
                                    })
                            }))
                        })
                })
                .child({
                    // 工作树 (Worktrees)
                    let wt_collapsed = collapsed.contains("section/worktrees");
                    let wt_count = worktrees.len();
                    let has_prunable = worktrees.iter().any(|w| w.is_prunable);
                    let repo_toggle_wt = repo.clone();
                    let ov_wt_hdr = overlay.clone();
                    v_flex()
                        .gap(px(1.0))
                        .child(
                            h_flex()
                                .id("sidebar-hdr-worktrees")
                                .px(px(4.0))
                                .py(px(2.0))
                                .gap(px(4.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|h| h.bg(theme.secondary))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.muted_foreground)
                                .on_click(move |_, _, cx| {
                                    repo_toggle_wt.update(cx, |r, cx| {
                                        r.toggle_group("section/worktrees".to_string(), cx);
                                    });
                                })
                                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                    cx.stop_propagation();
                                    ov_wt_hdr.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::WorktreesHeader {
                                                position: event.position,
                                                has_prunable,
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            Icon::new(if wt_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .size(px(11.0)),
                                        )
                                        .child("工作树"),
                                )
                                .when(wt_count > 0, |hdr| {
                                    hdr.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(wt_count.to_string()),
                                    )
                                }),
                        )
                        .when(!wt_collapsed && worktrees.is_empty(), |el| {
                            el.child(
                                div()
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .text_size(px(12.0))
                                    .text_color(theme.muted_foreground)
                                    .child("暂无工作树（右键标题可添加）"),
                            )
                        })
                        .when(!wt_collapsed, |el| {
                            el.children(worktrees.into_iter().enumerate().map(|(idx, wt)| {
                                let is_current = crate::git::cli::same_repo_path(
                                    &repo_root,
                                    std::path::Path::new(&wt.path),
                                );
                                let app_dbl = app_state.clone();
                                let open_path = std::path::PathBuf::from(&wt.path);
                                let ov_wt = overlay.clone();
                                let wt_path_ctx = wt.path.clone();
                                let wt_name_ctx = wt.name.clone();
                                let wt_is_main = wt.is_main;
                                let wt_is_locked = wt.is_locked;
                                let wt_is_prunable = wt.is_prunable;
                                let display_label = match &wt.branch {
                                    Some(br) => format!("{} ({})", wt.name, br),
                                    None if wt.is_detached => {
                                        let short: String = wt
                                            .head_oid
                                            .as_deref()
                                            .unwrap_or("")
                                            .chars()
                                            .take(7)
                                            .collect();
                                        if short.is_empty() {
                                            format!("{} (分离头)", wt.name)
                                        } else {
                                            format!("{} ({short})", wt.name)
                                        }
                                    }
                                    None => wt.name.clone(),
                                };
                                let badge_info = if wt.is_prunable {
                                    Some(("缺失", amber_bg, amber_fg))
                                } else if wt.is_locked {
                                    Some(("锁定", amber_bg, amber_fg))
                                } else if is_current {
                                    Some(("当前", active_nav_bg, active_nav_fg))
                                } else if wt.is_main {
                                    let bg = if is_dark {
                                        rgba(0x37415188)
                                    } else {
                                        rgba(0xF3F4F6FF)
                                    };
                                    let fg = if is_dark {
                                        rgb(0x9CA3AF)
                                    } else {
                                        rgb(0x4B5563)
                                    };
                                    Some(("主", bg, fg))
                                } else {
                                    None
                                };

                                h_flex()
                                    .id(("worktree-item", idx))
                                    .px(px(10.0))
                                    .py(px(1.5))
                                    .gap(px(5.0))
                                    .rounded(px(4.0))
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .when(is_current, |row| {
                                        row.font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.foreground)
                                    })
                                    .when(!is_current, |row| {
                                        row.text_color(theme.sidebar_foreground)
                                    })
                                    .hover(|h| h.bg(theme.secondary))
                                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                        if event.click_count == 2
                                            && !is_current
                                            && !wt_is_prunable
                                        {
                                            app_dbl.update(cx, |s, cx| {
                                                let _ = s.open_repo(open_path.clone(), cx);
                                            });
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                        cx.stop_propagation();
                                        ov_wt.update(cx, |o, cx| {
                                            o.open_menu(
                                                ContextMenuKind::WorktreeItem {
                                                    position: event.position,
                                                    path: wt_path_ctx.clone(),
                                                    name: wt_name_ctx.clone(),
                                                    is_main: wt_is_main,
                                                    is_current,
                                                    is_locked: wt_is_locked,
                                                    is_prunable: wt_is_prunable,
                                                },
                                                cx,
                                            );
                                        });
                                    })
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                Icon::new(IconName::FolderOpen)
                                                    .size(px(12.0))
                                                    .text_color(if is_current {
                                                        rgb(0x16A34A).into()
                                                    } else {
                                                        theme.muted_foreground
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(display_label),
                                            ),
                                    )
                                    .when_some(badge_info, |row, (lbl, bg, fg)| {
                                        row.child(
                                            div()
                                                .flex_none()
                                                .px(px(4.0))
                                                .py(px(0.5))
                                                .rounded(px(3.0))
                                                .bg(bg)
                                                .text_size(px(10.0))
                                                .text_color(fg)
                                                .child(lbl),
                                        )
                                    })
                            }))
                        })
                }),
        )
}
