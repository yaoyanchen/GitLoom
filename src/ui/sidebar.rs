use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{
    MainViewMode, StashEntry, SubmoduleInfo, SubmoduleStatusKind, WorktreeInfo,
};
use crate::state::app_state::AppState;
use crate::state::repo_state::{RepoState, SortOrder};
use crate::ui::context_menu::{ContextMenuKind, UiOverlayState};

#[derive(Clone, Debug, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarSectionMenu {
    Branches,
    Remotes,
    Tags,
    Stashes,
    Submodules,
    Worktrees { has_prunable: bool },
}

#[derive(Clone, Debug)]
enum SidebarRow {
    SectionHeader {
        group_key: &'static str,
        title: &'static str,
        count: usize,
        is_collapsed: bool,
        menu: SidebarSectionMenu,
        is_first: bool,
    },
    EmptyHint(&'static str),
    LocalFolder {
        folder_name: String,
        group_key: String,
        is_collapsed: bool,
    },
    RemoteFolder {
        folder_name: String,
        group_key: String,
        is_collapsed: bool,
        child_count: usize,
        url: String,
    },
    BranchLeaf {
        entry: BranchEntry,
        indent_px: f32,
    },
    TagItem {
        name: String,
        oid: String,
    },
    StashItem {
        index: usize,
        name: String,
        message: String,
        display_msg: String,
        is_active: bool,
    },
    SubmoduleItem {
        name: String,
        path: String,
        url: Option<String>,
        status: SubmoduleStatusKind,
        initialized: bool,
    },
    WorktreeItem {
        name: String,
        path: String,
        display_label: String,
        is_main: bool,
        is_current: bool,
        is_locked: bool,
        is_prunable: bool,
    },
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

#[allow(clippy::too_many_arguments)]
fn build_sidebar_rows(
    local_total: usize,
    local_folders: BTreeMap<String, Vec<BranchEntry>>,
    local_roots: Vec<BranchEntry>,
    remote_folders: BTreeMap<String, Vec<BranchEntry>>,
    remote_roots: Vec<BranchEntry>,
    remote_urls: &BTreeMap<String, String>,
    tags: Vec<(String, String)>,
    stashes: Vec<StashEntry>,
    submodules: Vec<SubmoduleInfo>,
    worktrees: Vec<WorktreeInfo>,
    collapsed: &HashSet<String>,
    active_view: MainViewMode,
    selected_stash_index: Option<usize>,
    repo_root: &Path,
    t: &crate::i18n::Strings,
) -> Vec<SidebarRow> {
    let mut rows = Vec::with_capacity(
        16 + local_total + remote_folders.len() + tags.len() + stashes.len() + submodules.len() + worktrees.len(),
    );

    // 1. 本地分支
    let local_collapsed = collapsed.contains("section/local_branches");
    rows.push(SidebarRow::SectionHeader {
        group_key: "section/local_branches",
        title: t.sidebar_local_branches,
        count: local_total,
        is_collapsed: local_collapsed,
        menu: SidebarSectionMenu::Branches,
        is_first: true,
    });
    if !local_collapsed {
        for (folder_name, children) in local_folders {
            let group_key = format!("local/{folder_name}");
            let is_collapsed = collapsed.contains(&group_key);
            rows.push(SidebarRow::LocalFolder {
                folder_name,
                group_key,
                is_collapsed,
            });
            if !is_collapsed {
                for entry in children {
                    rows.push(SidebarRow::BranchLeaf {
                        entry,
                        indent_px: 26.0,
                    });
                }
            }
        }
        for entry in local_roots {
            rows.push(SidebarRow::BranchLeaf {
                entry,
                indent_px: 10.0,
            });
        }
    }

    // 2. 远端分支
    let remotes_collapsed = collapsed.contains("section/remotes");
    let remote_count = remote_folders.len();
    rows.push(SidebarRow::SectionHeader {
        group_key: "section/remotes",
        title: t.sidebar_remote_branches,
        count: remote_count,
        is_collapsed: remotes_collapsed,
        menu: SidebarSectionMenu::Remotes,
        is_first: false,
    });
    if !remotes_collapsed {
        if remote_folders.is_empty() && remote_roots.is_empty() {
            rows.push(SidebarRow::EmptyHint(t.sidebar_no_remotes_hint));
        } else {
            for (folder_name, children) in remote_folders {
                let group_key = format!("remote/{folder_name}");
                let is_collapsed = collapsed.contains(&group_key);
                let url = remote_urls.get(&folder_name).cloned().unwrap_or_default();
                let child_count = children.len();
                rows.push(SidebarRow::RemoteFolder {
                    folder_name,
                    group_key,
                    is_collapsed,
                    child_count,
                    url,
                });
                if !is_collapsed {
                    for entry in children {
                        rows.push(SidebarRow::BranchLeaf {
                            entry,
                            indent_px: 26.0,
                        });
                    }
                }
            }
            for entry in remote_roots {
                rows.push(SidebarRow::BranchLeaf {
                    entry,
                    indent_px: 10.0,
                });
            }
        }
    }

    // 3. 标签
    let tags_collapsed = collapsed.contains("section/tags");
    rows.push(SidebarRow::SectionHeader {
        group_key: "section/tags",
        title: t.sidebar_tags,
        count: tags.len(),
        is_collapsed: tags_collapsed,
        menu: SidebarSectionMenu::Tags,
        is_first: false,
    });
    if !tags_collapsed {
        if tags.is_empty() {
            rows.push(SidebarRow::EmptyHint(t.sidebar_no_tags));
        } else {
            for (name, oid) in tags {
                rows.push(SidebarRow::TagItem { name, oid });
            }
        }
    }

    // 4. 储藏 (Stashes)
    let stashes_collapsed = collapsed.contains("section/stashes");
    rows.push(SidebarRow::SectionHeader {
        group_key: "section/stashes",
        title: t.sidebar_stashes,
        count: stashes.len(),
        is_collapsed: stashes_collapsed,
        menu: SidebarSectionMenu::Stashes,
        is_first: false,
    });
    if !stashes_collapsed {
        if stashes.is_empty() {
            rows.push(SidebarRow::EmptyHint(t.sidebar_no_stashes));
        } else {
            for s in stashes {
                let is_active =
                    active_view == MainViewMode::Stash && selected_stash_index == Some(s.index);
                // 去掉 git 默认前缀 `On <branch>: ` 或 `WIP on <branch>: ` 让列表更紧凑
                let display_msg = s
                    .message
                    .split_once(": ")
                    .map(|(_, rest)| rest.to_string())
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| s.message.clone());
                rows.push(SidebarRow::StashItem {
                    index: s.index,
                    name: s.name,
                    message: s.message,
                    display_msg,
                    is_active,
                });
            }
        }
    }

    // 5. 子模块 (Submodules)
    let sm_collapsed = collapsed.contains("section/submodules");
    rows.push(SidebarRow::SectionHeader {
        group_key: "section/submodules",
        title: t.sidebar_submodules,
        count: submodules.len(),
        is_collapsed: sm_collapsed,
        menu: SidebarSectionMenu::Submodules,
        is_first: false,
    });
    if !sm_collapsed {
        if submodules.is_empty() {
            rows.push(SidebarRow::EmptyHint(t.sidebar_no_submodules));
        } else {
            for sm in submodules {
                let initialized = !matches!(
                    sm.status,
                    SubmoduleStatusKind::Uninitialized | SubmoduleStatusKind::Missing
                );
                rows.push(SidebarRow::SubmoduleItem {
                    name: sm.name,
                    path: sm.path,
                    url: sm.url,
                    status: sm.status,
                    initialized,
                });
            }
        }
    }

    // 6. 工作树 (Worktrees)
    let wt_collapsed = collapsed.contains("section/worktrees");
    let has_prunable = worktrees.iter().any(|w| w.is_prunable);
    rows.push(SidebarRow::SectionHeader {
        group_key: "section/worktrees",
        title: t.sidebar_worktrees,
        count: worktrees.len(),
        is_collapsed: wt_collapsed,
        menu: SidebarSectionMenu::Worktrees { has_prunable },
        is_first: false,
    });
    if !wt_collapsed {
        if worktrees.is_empty() {
            rows.push(SidebarRow::EmptyHint(t.sidebar_no_worktrees_hint));
        } else {
            for wt in worktrees {
                let is_current = crate::git::cli::same_repo_path(repo_root, Path::new(&wt.path));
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
                            crate::i18n::fmt1(t.sidebar_worktree_detached_fmt, &wt.name)
                        } else {
                            format!("{} ({short})", wt.name)
                        }
                    }
                    None => wt.name.clone(),
                };
                rows.push(SidebarRow::WorktreeItem {
                    name: wt.name,
                    path: wt.path,
                    display_label,
                    is_main: wt.is_main,
                    is_current,
                    is_locked: wt.is_locked,
                    is_prunable: wt.is_prunable,
                });
            }
        }
    }

    rows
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
    let sidebar_scroll_handle = state.sidebar_tree_scroll_handle.clone();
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

    let sidebar_rows = Arc::new(build_sidebar_rows(
        local_total,
        local_folders,
        local_roots,
        remote_folders,
        remote_roots,
        &remote_urls,
        tags,
        stashes,
        submodules,
        worktrees,
        &collapsed,
        active_view,
        selected_stash_index,
        &repo_root,
        crate::i18n::s(),
    ));
    let row_count = sidebar_rows.len();

    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let secondary_bg = theme.secondary;
    let border_col = theme.border;
    let muted_fg = theme.muted_foreground;
    let fg = theme.foreground;
    let sidebar_fg = theme.sidebar_foreground;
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

    let app_v = app_state.clone();
    let repo_v = repo.clone();
    let overlay_v = overlay.clone();
    let repo_root_v = repo_root.clone();
    let current_branch_v = current_branch.clone();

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
            // 本地更改 & 全部提交 & Reflog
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
                                .child(crate::i18n::s().sidebar_local_changes),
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
                        .child(crate::i18n::s().sidebar_all_commits),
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
                )
                .child({
                    let repo_insights = repo.clone();
                    h_flex()
                        .id("nav-insights")
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .items_center()
                        .gap(px(7.0))
                        .text_size(px(13.0))
                        .cursor_pointer()
                        .when(active_view == MainViewMode::Insights, |el| {
                            el.bg(active_nav_bg)
                                .text_color(active_nav_fg)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(active_view != MainViewMode::Insights, |el| {
                            el.text_color(theme.sidebar_foreground)
                                .hover(|h| h.bg(theme.secondary))
                        })
                        .on_click(move |_, _, cx| {
                            repo_insights.update(cx, |r, cx| {
                                r.set_active_view(MainViewMode::Insights, cx);
                            });
                        })
                        .child(Icon::new(IconName::ChartNoAxesColumn).size(px(13.5)))
                        .child(crate::i18n::s().sidebar_insights)
                }),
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
            // 可滚动虚拟化树：本地分支 + 远端分支 + 标签 + 储藏 + 子模块 + 工作树
            div()
                .id("sidebar-tree-scroll")
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(
                    uniform_list(
                        "sidebar-tree-uniform-list",
                        row_count,
                        move |range, _window, _cx| {
                            range
                                .map(|idx| match &sidebar_rows[idx] {
                                    SidebarRow::SectionHeader {
                                        group_key,
                                        title,
                                        count,
                                        is_collapsed,
                                        menu,
                                        is_first,
                                    } => {
                                        let repo_toggle = repo_v.clone();
                                        let ov = overlay_v.clone();
                                        let gk = *group_key;
                                        let menu_kind = *menu;
                                        let collapsed_flag = *is_collapsed;
                                        let count_val = *count;
                                        h_flex()
                                            .id(("sidebar-sec-hdr", idx))
                                            .w_full()
                                            .h(px(24.0))
                                            .px(px(4.0))
                                            .gap(px(4.0))
                                            .rounded(px(4.0))
                                            .when(!*is_first, |el| {
                                                el.border_t_1().border_color(border_col.opacity(0.4))
                                            })
                                            .items_center()
                                            .justify_between()
                                            .cursor_pointer()
                                            .hover(move |h| h.bg(secondary_bg))
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(muted_fg)
                                            .on_click(move |_, _, cx| {
                                                repo_toggle.update(cx, |r, cx| {
                                                    r.toggle_group(gk.to_string(), cx);
                                                });
                                            })
                                            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                                cx.stop_propagation();
                                                let ctx_menu = match menu_kind {
                                                    SidebarSectionMenu::Branches => {
                                                        ContextMenuKind::BranchesHeader {
                                                            position: event.position,
                                                        }
                                                    }
                                                    SidebarSectionMenu::Remotes => {
                                                        ContextMenuKind::RemotesHeader {
                                                            position: event.position,
                                                        }
                                                    }
                                                    SidebarSectionMenu::Tags => {
                                                        ContextMenuKind::TagsHeader {
                                                            position: event.position,
                                                        }
                                                    }
                                                    SidebarSectionMenu::Stashes => {
                                                        ContextMenuKind::StashesHeader {
                                                            position: event.position,
                                                        }
                                                    }
                                                    SidebarSectionMenu::Submodules => {
                                                        ContextMenuKind::SubmodulesHeader {
                                                            position: event.position,
                                                        }
                                                    }
                                                    SidebarSectionMenu::Worktrees {
                                                        has_prunable,
                                                    } => ContextMenuKind::WorktreesHeader {
                                                        position: event.position,
                                                        has_prunable,
                                                    },
                                                };
                                                ov.update(cx, |o, cx| {
                                                    o.open_menu(ctx_menu, cx);
                                                });
                                            })
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(
                                                        Icon::new(if collapsed_flag {
                                                            IconName::ChevronRight
                                                        } else {
                                                            IconName::ChevronDown
                                                        })
                                                        .size(px(11.0)),
                                                    )
                                                    .child(*title),
                                            )
                                            .when(count_val > 0, |hdr| {
                                                hdr.child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(muted_fg)
                                                        .child(count_val.to_string()),
                                                )
                                            })
                                            .into_any_element()
                                    }
                                    SidebarRow::EmptyHint(text) => div()
                                        .w_full()
                                        .h(px(24.0))
                                        .flex()
                                        .items_center()
                                        .px(px(10.0))
                                        .text_size(px(12.0))
                                        .text_color(muted_fg)
                                        .truncate()
                                        .child(*text)
                                        .into_any_element(),
                                    SidebarRow::LocalFolder {
                                        folder_name,
                                        group_key,
                                        is_collapsed,
                                    } => {
                                        let repo_toggle = repo_v.clone();
                                        let gk = group_key.clone();
                                        let collapsed_flag = *is_collapsed;
                                        h_flex()
                                            .id(("sidebar-local-folder", idx))
                                            .w_full()
                                            .h(px(24.0))
                                            .px(px(6.0))
                                            .gap(px(4.0))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(sidebar_fg)
                                            .hover(move |h| h.bg(secondary_bg))
                                            .on_click(move |_, _, cx| {
                                                repo_toggle.update(cx, |r, cx| {
                                                    r.toggle_group(gk.clone(), cx);
                                                });
                                            })
                                            .child(
                                                Icon::new(if collapsed_flag {
                                                    IconName::ChevronRight
                                                } else {
                                                    IconName::ChevronDown
                                                })
                                                .size(px(12.0))
                                                .text_color(muted_fg),
                                            )
                                            .child(
                                                Icon::new(IconName::Folder)
                                                    .size(px(13.0))
                                                    .text_color(muted_fg),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(folder_name.clone()),
                                            )
                                            .into_any_element()
                                    }
                                    SidebarRow::RemoteFolder {
                                        folder_name,
                                        group_key,
                                        is_collapsed,
                                        child_count,
                                        url,
                                    } => {
                                        let repo_toggle = repo_v.clone();
                                        let gk = group_key.clone();
                                        let ov_remote = overlay_v.clone();
                                        let r_name_ctx = folder_name.clone();
                                        let r_url_ctx = url.clone();
                                        let collapsed_flag = *is_collapsed;
                                        let count_val = *child_count;
                                        h_flex()
                                            .id(("sidebar-remote-folder", idx))
                                            .w_full()
                                            .h(px(24.0))
                                            .px(px(6.0))
                                            .gap(px(4.0))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .justify_between()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(sidebar_fg)
                                            .hover(move |h| h.bg(secondary_bg))
                                            .on_click(move |_, _, cx| {
                                                repo_toggle.update(cx, |r, cx| {
                                                    r.toggle_group(gk.clone(), cx);
                                                });
                                            })
                                            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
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
                                            })
                                            .child(
                                                h_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .child(
                                                        Icon::new(if collapsed_flag {
                                                            IconName::ChevronRight
                                                        } else {
                                                            IconName::ChevronDown
                                                        })
                                                        .size(px(12.0))
                                                        .text_color(muted_fg),
                                                    )
                                                    .child(
                                                        Icon::new(IconName::Globe)
                                                            .size(px(13.0))
                                                            .text_color(muted_fg),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .child(folder_name.clone()),
                                                    ),
                                            )
                                            .when(count_val > 0, |row| {
                                                row.child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(11.0))
                                                        .text_color(muted_fg)
                                                        .child(count_val.to_string()),
                                                )
                                            })
                                            .into_any_element()
                                    }
                                    SidebarRow::BranchLeaf { entry, indent_px } => {
                                        let repo_jump = repo_v.clone();
                                        let repo_dbl = repo_v.clone();
                                        let overlay_dbl = overlay_v.clone();
                                        let overlay_ctx = overlay_v.clone();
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
                                        let curr_br = current_branch_v.clone();
                                        let oid = entry.oid.clone();

                                        h_flex()
                                            .id(("sidebar-branch-leaf", idx))
                                            .w_full()
                                            .h(px(24.0))
                                            .pl(px(*indent_px))
                                            .pr(px(6.0))
                                            .rounded(px(4.0))
                                            .justify_between()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(move |h| h.bg(secondary_bg))
                                            .on_click(move |_, _, cx| {
                                                repo_jump
                                                    .update(cx, |r, cx| r.jump_to_oid(oid.clone(), cx));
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
                                                            .text_color(muted_fg)
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_size(px(12.0))
                                                            .when(is_head, |d| {
                                                                d.font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(fg)
                                                            })
                                                            .when(!is_head, |d| {
                                                                d.text_color(sidebar_fg)
                                                            })
                                                            .child(entry.leaf_name.clone()),
                                                    ),
                                            )
                                            .when(!ab_text.is_empty(), |row| {
                                                row.child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(11.0))
                                                        .text_color(muted_fg)
                                                        .child(ab_text),
                                                )
                                            })
                                            .into_any_element()
                                    }
                                    SidebarRow::TagItem { name, oid } => {
                                        let repo_jump = repo_v.clone();
                                        let ov_tag = overlay_v.clone();
                                        let tag_name_ctx = name.clone();
                                        let tag_oid_ctx = oid.clone();
                                        let oid_jump = oid.clone();
                                        h_flex()
                                            .id(("sidebar-tag-item", idx))
                                            .w_full()
                                            .h(px(24.0))
                                            .px(px(10.0))
                                            .gap(px(5.0))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(sidebar_fg)
                                            .hover(move |h| h.bg(secondary_bg))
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
                                                repo_jump.update(cx, |r, cx| {
                                                    r.jump_to_oid(oid_jump.clone(), cx)
                                                });
                                            })
                                            .child(
                                                Icon::new(IconName::Tag)
                                                    .size(px(12.5))
                                                    .text_color(muted_fg),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(name.clone()),
                                            )
                                            .into_any_element()
                                    }
                                    SidebarRow::StashItem {
                                        index,
                                        name,
                                        message,
                                        display_msg,
                                        is_active,
                                    } => {
                                        let repo_sel = repo_v.clone();
                                        let ov_st = overlay_v.clone();
                                        let st_index = *index;
                                        let st_name = name.clone();
                                        let st_msg = message.clone();
                                        let active_flag = *is_active;
                                        h_flex()
                                            .id(("sidebar-stash-item", idx))
                                            .w_full()
                                            .h(px(24.0))
                                            .px(px(10.0))
                                            .gap(px(5.0))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .when(active_flag, |row| {
                                                row.bg(active_nav_bg)
                                                    .text_color(active_nav_fg)
                                                    .font_weight(FontWeight::MEDIUM)
                                            })
                                            .when(!active_flag, |row| {
                                                row.text_color(sidebar_fg)
                                                    .hover(move |h| h.bg(secondary_bg))
                                            })
                                            .on_click(move |_, _, cx| {
                                                repo_sel
                                                    .update(cx, |r, cx| r.select_stash(st_index, cx));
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
                                                    .text_color(muted_fg),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(display_msg.clone()),
                                            )
                                            .into_any_element()
                                    }
                                    SidebarRow::SubmoduleItem {
                                        name,
                                        path,
                                        url,
                                        status,
                                        initialized,
                                    } => {
                                        let app_dbl = app_v.clone();
                                        let full_sub_path =
                                            repo_root_v.join(path.replace('/', "\\"));
                                        let ov_sm = overlay_v.clone();
                                        let sm_name_ctx = name.clone();
                                        let sm_path_ctx = path.clone();
                                        let sm_url_ctx = url.clone();
                                        let init_flag = *initialized;
                                        let show_badge = *status != SubmoduleStatusKind::Clean;
                                        let (badge_bg, badge_fg) = match status {
                                            SubmoduleStatusKind::Modified
                                            | SubmoduleStatusKind::OutOfSync => {
                                                (amber_bg, amber_fg)
                                            }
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
                                            .id(("sidebar-submodule-item", idx))
                                            .w_full()
                                            .h(px(24.0))
                                            .px(px(10.0))
                                            .gap(px(5.0))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .justify_between()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(sidebar_fg)
                                            .hover(move |h| h.bg(secondary_bg))
                                            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                                if event.click_count == 2 && init_flag {
                                                    app_dbl.update(cx, |s, cx| {
                                                        let _ =
                                                            s.open_repo(full_sub_path.clone(), cx);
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
                                                            initialized: init_flag,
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
                                                            .text_color(muted_fg),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .child(name.clone()),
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
                                                        .child(status.label()),
                                                )
                                            })
                                            .into_any_element()
                                    }
                                    SidebarRow::WorktreeItem {
                                        name,
                                        path,
                                        display_label,
                                        is_main,
                                        is_current,
                                        is_locked,
                                        is_prunable,
                                    } => {
                                        let app_dbl = app_v.clone();
                                        let open_path = std::path::PathBuf::from(path);
                                        let ov_wt = overlay_v.clone();
                                        let wt_path_ctx = path.clone();
                                        let wt_name_ctx = name.clone();
                                        let wt_is_main = *is_main;
                                        let wt_is_current = *is_current;
                                        let wt_is_locked = *is_locked;
                                        let wt_is_prunable = *is_prunable;
                                        let t = crate::i18n::s();
                                        let badge_info = if wt_is_prunable {
                                            Some((t.sidebar_badge_missing, amber_bg, amber_fg))
                                        } else if wt_is_locked {
                                            Some((t.sidebar_badge_locked, amber_bg, amber_fg))
                                        } else if wt_is_current {
                                            Some((t.sidebar_badge_active, active_nav_bg, active_nav_fg))
                                        } else if wt_is_main {
                                            let bg = if is_dark {
                                                rgba(0x37415188)
                                            } else {
                                                rgba(0xF3F4F6FF)
                                            };
                                            let fg_c = if is_dark {
                                                rgb(0x9CA3AF)
                                            } else {
                                                rgb(0x4B5563)
                                            };
                                            Some((t.sidebar_badge_main, bg, fg_c))
                                        } else {
                                            None
                                        };
                                        h_flex()
                                            .id(("sidebar-worktree-item", idx))
                                            .w_full()
                                            .h(px(24.0))
                                            .px(px(10.0))
                                            .gap(px(5.0))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .justify_between()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .when(wt_is_current, |row| {
                                                row.font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(fg)
                                            })
                                            .when(!wt_is_current, |row| {
                                                row.text_color(sidebar_fg)
                                            })
                                            .hover(move |h| h.bg(secondary_bg))
                                            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                                if event.click_count == 2
                                                    && !wt_is_current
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
                                                            is_current: wt_is_current,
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
                                                            .text_color(if wt_is_current {
                                                                rgb(0x16A34A).into()
                                                            } else {
                                                                muted_fg
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .child(display_label.clone()),
                                                    ),
                                            )
                                            .when_some(badge_info, |row, (lbl, bg, fg_c)| {
                                                row.child(
                                                    div()
                                                        .flex_none()
                                                        .px(px(4.0))
                                                        .py(px(0.5))
                                                        .rounded(px(3.0))
                                                        .bg(bg)
                                                        .text_size(px(10.0))
                                                        .text_color(fg_c)
                                                        .child(lbl),
                                                )
                                            })
                                            .into_any_element()
                                    }
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .track_scroll(&sidebar_scroll_handle),
                )
                .child(
                    Scrollbar::vertical(&sidebar_scroll_handle).mode(ScrollbarMode::Always),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_branch(name: &str, is_remote: bool, is_head: bool) -> BranchEntry {
        BranchEntry {
            full_name: name.to_string(),
            leaf_name: name.to_string(),
            is_remote,
            is_head,
            upstream: None,
            oid: "abc1234".to_string(),
            ahead: 0,
            behind: 0,
        }
    }

    #[core::prelude::v1::test]
    fn test_build_sidebar_rows_collapse_and_empty_states() {
        let local = vec![
            make_branch("main", false, true),
            make_branch("feature/a", false, false),
            make_branch("feature/b", false, false),
        ];
        let (local_folders, local_roots) = group_branches(local);
        let mut collapsed = HashSet::new();
        collapsed.insert("local/feature".to_string());
        collapsed.insert("section/tags".to_string());

        let rows = build_sidebar_rows(
            3,
            local_folders,
            local_roots,
            BTreeMap::new(),
            Vec::new(),
            &BTreeMap::new(),
            vec![("v1.0.0".to_string(), "deadbeef".to_string())],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &collapsed,
            MainViewMode::History,
            None,
            Path::new("D:\\Code\\Tine"),
            crate::i18n::Language::ZhCn.strings(),
        );

        // 本地分支：Header + LocalFolder(feature, collapsed) + BranchLeaf(main)
        assert!(matches!(
            &rows[0],
            SidebarRow::SectionHeader {
                title: "本地分支",
                count: 3,
                is_first: true,
                ..
            }
        ));
        assert!(matches!(
            &rows[1],
            SidebarRow::LocalFolder {
                folder_name,
                is_collapsed: true,
                ..
            } if folder_name == "feature"
        ));
        assert!(matches!(
            &rows[2],
            SidebarRow::BranchLeaf { entry, .. } if entry.full_name == "main"
        ));
        // 折叠的 section/tags 不应展开任何 TagItem
        assert!(rows.iter().all(|r| !matches!(r, SidebarRow::TagItem { .. })));
        // 空的远端/储藏/子模块/工作树区块应输出 EmptyHint
        let empty_hints = rows
            .iter()
            .filter(|r| matches!(r, SidebarRow::EmptyHint(_)))
            .count();
        assert_eq!(empty_hints, 4);
    }
}
