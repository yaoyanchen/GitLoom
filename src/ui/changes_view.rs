use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Editor, EditorState, Input, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::scroll::{ScrollableElement, Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{DiffViewMode, FileChangeKind, FileInspectorMode, WorkingTreeFile};
use crate::i18n::{fmt1, fmt2, fmt3, s};
use crate::state::repo_state::{RepoState, StatusBannerKind};
use crate::ui::context_menu::{ConfirmModalKind, ContextMenuKind, UiOverlayState};
use crate::ui::diff_view::{
    DiffRenderOptions, InteractiveDiffCtx, file_kind_badge, render_diff_controls,
    render_split_diff_interactive, render_unified_diff_interactive,
};
use crate::ui::merge_editor::open_merge_conflict_editor;

/// 嵌套目录树节点（文件夹优先按字母排序，文件随后按字母排序）
#[derive(Default)]
struct FileTreeNode {
    dirs: BTreeMap<String, FileTreeNode>,
    files: Vec<(String, WorkingTreeFile)>,
}

impl FileTreeNode {
    fn insert(&mut self, entry: WorkingTreeFile) {
        let normalized = entry.path.replace('\\', "/");
        let parts: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            return;
        }
        let mut cursor = self;
        for dir in &parts[..parts.len() - 1] {
            cursor = cursor.dirs.entry((*dir).to_string()).or_default();
        }
        let file_name = (*parts.last().unwrap()).to_string();
        cursor.files.push((file_name, entry));
    }

    fn collect_items(&self, out: &mut Vec<(String, bool)>) {
        for child in self.dirs.values() {
            child.collect_items(out);
        }
        for (_, f) in &self.files {
            let is_untracked = f.kind == Some(FileChangeKind::Untracked);
            out.push((f.path.clone(), is_untracked));
        }
    }
}

/// 展平后的树行（用于高密度虚拟化渲染，保留层级缩进、折叠状态与子树文件集合）
#[derive(Clone)]
pub(crate) enum FlatTreeRow {
    Dir {
        name: String,
        rel_path: String,
        depth: usize,
        is_collapsed: bool,
        descendants: Vec<(String, bool)>,
    },
    File {
        leaf_name: String,
        parent_hint: Option<String>,
        entry: WorkingTreeFile,
        depth: usize,
    },
}

// 树行缩进步长与基准左距：配合 3px 间距使目录/文件图标中心相差不超过 0.5px，且文件名左缘完全一致。
const TREE_DEPTH_STEP: f32 = 10.0;
const TREE_DIR_BASE_INDENT: f32 = 6.0;
const TREE_FILE_BASE_INDENT: f32 = 4.0;
const TREE_FLAT_BASE_INDENT: f32 = 4.0;
const TREE_ROW_GAP: f32 = 3.0;
// 行右缘与滚动条视口右缘重合，右内边距须不小于滚动条轨道宽度（16px），避免按钮与轨道重叠。
const TREE_ROW_PR: f32 = 16.0;

fn dir_tree_indent(depth: usize) -> f32 {
    depth as f32 * TREE_DEPTH_STEP + TREE_DIR_BASE_INDENT
}

fn file_tree_indent(depth: usize, is_flat_mode: bool) -> f32 {
    if is_flat_mode {
        TREE_FLAT_BASE_INDENT
    } else {
        depth as f32 * TREE_DEPTH_STEP + TREE_FILE_BASE_INDENT
    }
}

/// 本地更改目录树缓存（仅在工作区状态、过滤词、树状/列表模式或折叠状态变更时重建）
pub(crate) struct ChangesTreeCache {
    pub conflicted: Vec<WorkingTreeFile>,
    pub unstaged_rows: Vec<FlatTreeRow>,
    pub staged_rows: Vec<FlatTreeRow>,
    pub visible_order: Vec<(String, bool)>,
    pub unstaged_stats: (usize, usize, usize),
    pub staged_stats: (usize, usize, usize),
}

fn flatten_tree(
    node: &FileTreeNode,
    prefix: &str,
    depth: usize,
    section_key: &str,
    collapsed: &HashSet<String>,
    out: &mut Vec<FlatTreeRow>,
) {
    for (dir_name, child) in &node.dirs {
        let rel_path = if prefix.is_empty() {
            dir_name.clone()
        } else {
            format!("{prefix}/{dir_name}")
        };
        let group_key = format!("{section_key}/{rel_path}");
        let is_collapsed = collapsed.contains(&group_key);
        let mut descendants = Vec::new();
        child.collect_items(&mut descendants);
        out.push(FlatTreeRow::Dir {
            name: dir_name.clone(),
            rel_path: rel_path.clone(),
            depth,
            is_collapsed,
            descendants,
        });
        if !is_collapsed {
            flatten_tree(child, &rel_path, depth + 1, section_key, collapsed, out);
        }
    }

    let mut files = node.files.clone();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (leaf_name, entry) in files {
        out.push(FlatTreeRow::File {
            leaf_name,
            parent_hint: None,
            entry,
            depth,
        });
    }
}

fn build_flat_tree(
    entries: &[WorkingTreeFile],
    section_key: &str,
    collapsed: &HashSet<String>,
) -> Vec<FlatTreeRow> {
    let mut root = FileTreeNode::default();
    for e in entries {
        root.insert(e.clone());
    }
    let mut out = Vec::new();
    flatten_tree(&root, "", 0, section_key, collapsed, &mut out);
    out
}

fn build_flat_list(entries: &[WorkingTreeFile]) -> Vec<FlatTreeRow> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    sorted
        .into_iter()
        .map(|entry| {
            let normalized = entry.path.replace('\\', "/");
            let (leaf_name, parent_hint) = match normalized.rsplit_once('/') {
                Some((dir, file)) => (file.to_string(), Some(dir.to_string())),
                None => (normalized, None),
            };
            FlatTreeRow::File {
                leaf_name,
                parent_hint,
                entry,
                depth: 0,
            }
        })
        .collect()
}

/// 按当前视图模式（树状/列表）、过滤关键字和目录折叠状态生成可见工作区文件的视觉顺序，
/// 供本地更改列表的键盘导航（↑/↓/PageUp/PageDown/Home/End）与渲染顺序保持严格一致。
#[cfg(test)]
pub(crate) fn visible_wt_file_order(
    conflicted: &[WorkingTreeFile],
    unstaged: &[WorkingTreeFile],
    staged: &[WorkingTreeFile],
    filter_query: &str,
    flat_mode: bool,
    collapsed_dirs: &HashSet<String>,
) -> Vec<(String, bool)> {
    let q = filter_query.trim().to_lowercase();
    let filter_slice = |src: &[WorkingTreeFile]| -> Vec<WorkingTreeFile> {
        if q.is_empty() {
            src.to_vec()
        } else {
            src.iter()
                .filter(|f| f.path.to_lowercase().contains(&q))
                .cloned()
                .collect()
        }
    };

    let mut out = Vec::new();
    for f in filter_slice(conflicted) {
        out.push((f.path, false));
    }

    let collect_section = |entries: &[WorkingTreeFile],
                           section_key: &str,
                           is_staged: bool,
                           out: &mut Vec<(String, bool)>| {
        let filtered = filter_slice(entries);
        let rows = if flat_mode {
            build_flat_list(&filtered)
        } else {
            build_flat_tree(&filtered, section_key, collapsed_dirs)
        };
        for row in rows {
            if let FlatTreeRow::File { entry, .. } = row {
                out.push((entry.path, is_staged));
            }
        }
    };

    collect_section(unstaged, "wt-u", false, &mut out);
    collect_section(staged, "wt-s", true, &mut out);
    out
}

/// 一次性构建过滤后的冲突列表、未暂存/已暂存展平树行、可见顺序与增删统计，供 RepoState 缓存
pub(crate) fn build_changes_tree_cache(
    conflicted: &[WorkingTreeFile],
    unstaged: &[WorkingTreeFile],
    staged: &[WorkingTreeFile],
    filter_query: &str,
    flat_mode: bool,
    collapsed_dirs: &HashSet<String>,
) -> ChangesTreeCache {
    let q = filter_query.trim().to_lowercase();
    let filter_slice = |src: &[WorkingTreeFile]| -> Vec<WorkingTreeFile> {
        if q.is_empty() {
            src.to_vec()
        } else {
            src.iter()
                .filter(|f| f.path.to_lowercase().contains(&q))
                .cloned()
                .collect()
        }
    };

    let f_conflicted = filter_slice(conflicted);
    let f_unstaged = filter_slice(unstaged);
    let f_staged = filter_slice(staged);

    let (u_add, u_del) = sum_wt_line_stats(&f_unstaged);
    let (s_add, s_del) = sum_wt_line_stats(&f_staged);
    let unstaged_stats = (f_unstaged.len(), u_add, u_del);
    let staged_stats = (f_staged.len(), s_add, s_del);

    let unstaged_rows = if flat_mode {
        build_flat_list(&f_unstaged)
    } else {
        build_flat_tree(&f_unstaged, "wt-u", collapsed_dirs)
    };
    let staged_rows = if flat_mode {
        build_flat_list(&f_staged)
    } else {
        build_flat_tree(&f_staged, "wt-s", collapsed_dirs)
    };

    let mut visible_order = Vec::with_capacity(
        f_conflicted.len() + unstaged_rows.len() + staged_rows.len(),
    );
    for f in &f_conflicted {
        visible_order.push((f.path.clone(), false));
    }
    for row in &unstaged_rows {
        if let FlatTreeRow::File { entry, .. } = row {
            visible_order.push((entry.path.clone(), false));
        }
    }
    for row in &staged_rows {
        if let FlatTreeRow::File { entry, .. } = row {
            visible_order.push((entry.path.clone(), true));
        }
    }

    ChangesTreeCache {
        conflicted: f_conflicted,
        unstaged_rows,
        staged_rows,
        visible_order,
        unstaged_stats,
        staged_stats,
    }
}

/// 汇总工作区文件列表的新增与删除总行数
fn sum_wt_line_stats(files: &[WorkingTreeFile]) -> (usize, usize) {
    files.iter().fold((0usize, 0usize), |(a, d), f| {
        (a + f.additions, d + f.deletions)
    })
}

#[allow(clippy::too_many_arguments)]
fn render_tree_section(
    section_id: &'static str,
    section_key: &'static str,
    title: String,
    total_additions: usize,
    total_deletions: usize,
    action_label: &'static str,
    empty_hint: &'static str,
    staged: bool,
    rows: Arc<Vec<FlatTreeRow>>,
    scroll_handle: &UniformListScrollHandle,
    selected_wt: &Option<(String, bool)>,
    selected_wt_files: &HashSet<(String, bool)>,
    visible_order: Arc<Vec<(String, bool)>>,
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let is_flat_mode = repo.read(cx).changes_flat_mode;
    let has_items = !rows.is_empty();
    let repo_all = repo.clone();
    let folder_color = if is_dark {
        rgb(0xEAB308)
    } else {
        rgb(0xD97706)
    };
    let active_bg = if is_dark {
        rgba(0x1E3A8A88)
    } else {
        rgba(0xDBEAFEFF)
    };
    let multi_bg = if is_dark {
        rgba(0x1E3A8A4A)
    } else {
        rgba(0xEFF6FFFF)
    };
    let has_visible_multi = visible_order
        .iter()
        .filter(|item| selected_wt_files.contains(item))
        .count()
        > 1;
    let add_stat_color = if is_dark {
        rgb(0x4ADE80)
    } else {
        rgb(0x16A34A)
    };
    let del_stat_color = if is_dark {
        rgb(0xF87171)
    } else {
        rgb(0xDC2626)
    };

    v_flex()
        .size_full()
        .bg(theme.sidebar)
        .child(
            // 区块标题栏（与 Fork 对齐：28px 紧凑高度，左标题计数与增删合计，右一键全部暂存/取消暂存）
            h_flex()
                .w_full()
                .h(px(28.0))
                .px(px(8.0))
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.title_bar)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(title),
                        )
                        .when(total_additions > 0 || total_deletions > 0, |row| {
                            row.child(
                                h_flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(4.0))
                                    .font_family(theme.mono_font_family.clone())
                                    .text_size(px(10.5))
                                    .when(total_additions > 0, |s| {
                                        s.child(
                                            div()
                                                .text_color(add_stat_color)
                                                .child(format!("+{total_additions}")),
                                        )
                                    })
                                    .when(total_deletions > 0, |s| {
                                        s.child(
                                            div()
                                                .text_color(del_stat_color)
                                                .child(format!("−{total_deletions}")),
                                        )
                                    }),
                            )
                        }),
                )
                .when(has_items, |bar| {
                    bar.child(
                        Button::new((section_id, 999_999usize))
                            .ghost()
                            .xsmall()
                            .label(action_label)
                            .on_click(move |_, _, cx| {
                                if staged {
                                    repo_all.update(cx, |r, cx| r.run_unstage_all(cx));
                                } else {
                                    repo_all.update(cx, |r, cx| r.run_stage_all(cx));
                                }
                            }),
                    )
                }),
        )
        .child(if !has_items {
            div()
                .flex_1()
                .px(px(14.0))
                .py(px(14.0))
                .text_size(px(12.0))
                .text_color(theme.muted_foreground)
                .child(empty_hint)
                .into_any_element()
        } else {
            let row_count = rows.len();
            let rows_v = rows;
            let selected_wt_v = Arc::new(selected_wt.clone());
            let selected_wt_files_v = Arc::new(selected_wt_files.clone());
            let visible_order_v = visible_order;
            let repo_v = repo.clone();
            let overlay_v = overlay.clone();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .px(px(2.0))
                .py(px(4.0))
                .child(
                    uniform_list(
                        (section_id, 0usize),
                        row_count,
                        move |range, _window, cx| {
                            let theme = cx.theme();
                            let is_dark = theme.is_dark();
                            range
                                .map(|idx| match &rows_v[idx] {
                                    FlatTreeRow::Dir {
                                        name,
                                        rel_path,
                                        depth,
                                        is_collapsed,
                                        descendants,
                                    } => {
                                        let indent = px(dir_tree_indent(*depth));
                                        let group_key = format!("{section_key}/{rel_path}");
                                        let count = descendants.len();
                                        let paths: Vec<String> =
                                            descendants.iter().map(|(p, _)| p.clone()).collect();

                                        let hover_group =
                                            format!("{section_id}-row-{idx}");
                                        let repo_toggle = repo_v.clone();
                                        let key_toggle = group_key.clone();
                                        let repo_dbl = repo_v.clone();
                                        let paths_dbl = paths.clone();
                                        let rp_dbl = rel_path.clone();
                                        let repo_btn = repo_v.clone();
                                        let paths_btn = paths.clone();
                                        let rp_btn = rel_path.clone();
                                        let overlay_ctx = overlay_v.clone();
                                        let rp_ctx = rel_path.clone();
                                        let desc_ctx = descendants.clone();
                                        let is_collapsed = *is_collapsed;

                                        h_flex()
                                            .id((section_id, idx + 1))
                                            .relative()
                                            .w_full()
                                            .h(px(22.0))
                                            .pl(indent)
                                            .pr(px(TREE_ROW_PR))
                                            .gap(px(TREE_ROW_GAP))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|h| h.bg(theme.secondary))
                                            .group(hover_group.clone())
                                            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                                if event.click_count == 2 {
                                                    if staged {
                                                        let lbl = fmt1(s().changes_unstage_file_fmt, &rp_dbl);
                                                        repo_dbl.update(cx, |r, cx| {
                                                            r.run_unstage_paths(
                                                                paths_dbl.clone(),
                                                                lbl,
                                                                cx,
                                                            );
                                                        });
                                                    } else {
                                                        let lbl = fmt1(s().changes_stage_file_fmt, &rp_dbl);
                                                        repo_dbl.update(cx, |r, cx| {
                                                            r.run_stage_paths(
                                                                paths_dbl.clone(),
                                                                lbl,
                                                                cx,
                                                            );
                                                        });
                                                    }
                                                } else {
                                                    repo_toggle.update(cx, |r, cx| {
                                                        r.toggle_group(key_toggle.clone(), cx);
                                                    });
                                                }
                                            })
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                move |event, _, cx| {
                                                    cx.stop_propagation();
                                                    overlay_ctx.update(cx, |o, cx| {
                                                        o.open_menu(
                                                            ContextMenuKind::WorkingTreeItem {
                                                                position: event.position,
                                                                rel_path: rp_ctx.clone(),
                                                                is_dir: true,
                                                                staged,
                                                                items: desc_ctx.clone(),
                                                            },
                                                            cx,
                                                        );
                                                    });
                                                },
                                            )
                                            .child(
                                                Icon::new(if is_collapsed {
                                                    IconName::ChevronRight
                                                } else {
                                                    IconName::ChevronDown
                                                })
                                                .size(px(11.0))
                                                .text_color(theme.muted_foreground),
                                            )
                                            .child(
                                                Icon::new(if is_collapsed {
                                                    IconName::Folder
                                                } else {
                                                    IconName::FolderOpen
                                                })
                                                .size(px(13.0))
                                                .text_color(folder_color),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.foreground)
                                                    .child(name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.muted_foreground)
                                                    .group_hover(hover_group.clone(), |s| {
                                                        s.opacity(0.0)
                                                    })
                                                    .child(format!("{count}")),
                                            )
                                            .child(
                                                div()
                                                    .absolute()
                                                    .right(px(TREE_ROW_PR))
                                                    .top(px(2.0))
                                                    .flex()
                                                    .items_center()
                                                    .opacity(0.0)
                                                    .group_hover(
                                                        hover_group,
                                                        |s| s.opacity(1.0),
                                                    )
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        |_, _, cx| {
                                                            cx.stop_propagation();
                                                        },
                                                    )
                                                    .child(
                                                        div()
                                                            .id((section_id, 100_000 + idx))
                                                            .h(px(18.0))
                                                            .min_w(px(18.0))
                                                            .px(px(4.0))
                                                            .rounded(px(4.0))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .text_size(px(12.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.foreground)
                                                            .hover(|h| h.bg(theme.accent))
                                                            .child(if staged { "-" } else { "+" })
                                                            .on_click(move |_, _, cx| {
                                                                cx.stop_propagation();
                                                                if staged {
                                                                    let lbl = fmt1(
                                                                        s().changes_unstage_file_fmt,
                                                                        &rp_btn,
                                                                    );
                                                                    repo_btn.update(cx, |r, cx| {
                                                                        r.run_unstage_paths(
                                                                            paths_btn.clone(),
                                                                            lbl,
                                                                            cx,
                                                                        );
                                                                    });
                                                                } else {
                                                                    let lbl = fmt1(
                                                                        s().changes_stage_file_fmt,
                                                                        &rp_btn,
                                                                    );
                                                                    repo_btn.update(cx, |r, cx| {
                                                                        r.run_stage_paths(
                                                                            paths_btn.clone(),
                                                                            lbl,
                                                                            cx,
                                                                        );
                                                                    });
                                                                }
                                                            }),
                                                    ),
                                            )
                                            .into_any_element()
                                    }
                                    FlatTreeRow::File {
                                        leaf_name,
                                        parent_hint,
                                        entry,
                                        depth,
                                    } => {
                                        let indent = px(file_tree_indent(*depth, is_flat_mode));
                                        let kind = entry.kind.unwrap_or(FileChangeKind::Modified);
                                        let is_untracked = kind == FileChangeKind::Untracked;
                                        let (badge_txt, badge_bg, badge_fg) =
                                            file_kind_badge(kind, is_dark);
                                        let key = (entry.path.clone(), staged);
                                        let is_primary = selected_wt_v.as_ref().as_ref() == Some(&key);
                                        let is_multi_sel = has_visible_multi
                                            && !is_primary
                                            && selected_wt_files_v.contains(&key);
                                        let is_sel = is_primary || is_multi_sel;
                                        let hover_group =
                                            format!("{section_id}-row-{idx}");

                                        let path_sel = entry.path.clone();
                                        let path_dbl = entry.path.clone();
                                        let path_btn = entry.path.clone();
                                        let path_dis = entry.path.clone();
                                        let path_ctx = entry.path.clone();
                                        let vis_order_click = visible_order_v.clone();
                                        let repo_sel = repo_v.clone();
                                        let repo_dbl = repo_v.clone();
                                        let repo_btn = repo_v.clone();
                                        let repo_ctx = repo_v.clone();
                                        let overlay_dis = overlay_v.clone();
                                        let overlay_ctx = overlay_v.clone();

                                        h_flex()
                                            .id((section_id, idx + 1))
                                            .relative()
                                            .w_full()
                                            .h(px(22.0))
                                            .pl(indent)
                                            .pr(px(TREE_ROW_PR))
                                            .gap(px(TREE_ROW_GAP))
                                            .rounded(px(4.0))
                                            .items_center()
                                            .cursor_pointer()
                                            .when(is_primary, |el| el.bg(active_bg))
                                            .when(is_multi_sel, |el| {
                                                el.bg(multi_bg)
                                                    .border_l_2()
                                                    .border_color(rgb(0x3B82F6))
                                            })
                                            .when(!is_sel, |el| {
                                                el.hover(|h| h.bg(theme.secondary.opacity(0.7)))
                                            })
                                            .group(hover_group.clone())
                                            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                                let ctrl = event.modifiers.control
                                                    || event.modifiers.platform;
                                                let shift = event.modifiers.shift;
                                                if event.click_count == 2 && !ctrl && !shift {
                                                    if staged {
                                                        repo_dbl.update(cx, |r, cx| {
                                                            r.run_unstage_file(
                                                                path_dbl.clone(),
                                                                cx,
                                                            );
                                                        });
                                                    } else {
                                                        repo_dbl.update(cx, |r, cx| {
                                                            r.run_stage_file(path_dbl.clone(), cx);
                                                        });
                                                    }
                                                } else {
                                                    repo_sel.update(cx, |r, cx| {
                                                        r.click_working_tree_file(
                                                            path_sel.clone(),
                                                            staged,
                                                            ctrl,
                                                            shift,
                                                            &vis_order_click,
                                                            cx,
                                                        );
                                                    });
                                                }
                                            })
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                move |event, _, cx| {
                                                    cx.stop_propagation();
                                                    let in_multi = {
                                                        let r = repo_ctx.read(cx);
                                                        r.visible_selected_wt_count() > 1
                                                            && r.selected_wt_files.contains(&(
                                                                path_ctx.clone(),
                                                                staged,
                                                            ))
                                                    };
                                                    if in_multi {
                                                        let (
                                                            unstaged_items,
                                                            staged_paths,
                                                            all_paths,
                                                        ) = repo_ctx
                                                            .read(cx)
                                                            .selected_wt_items_grouped();
                                                        overlay_ctx.update(cx, |o, cx| {
                                                            o.open_menu(
                                                                ContextMenuKind::WorkingTreeMultiSelection {
                                                                    position: event.position,
                                                                    unstaged_items,
                                                                    staged_paths,
                                                                    all_paths,
                                                                },
                                                                cx,
                                                            );
                                                        });
                                                    } else {
                                                        let already_primary = repo_ctx
                                                            .read(cx)
                                                            .selected_wt_file
                                                            .as_ref()
                                                            == Some(&(path_ctx.clone(), staged));
                                                        if !already_primary {
                                                            repo_ctx.update(cx, |r, cx| {
                                                                r.select_working_tree_file(
                                                                    path_ctx.clone(),
                                                                    staged,
                                                                    cx,
                                                                );
                                                            });
                                                        }
                                                        overlay_ctx.update(cx, |o, cx| {
                                                            o.open_menu(
                                                                ContextMenuKind::WorkingTreeItem {
                                                                    position: event.position,
                                                                    rel_path: path_ctx.clone(),
                                                                    is_dir: false,
                                                                    staged,
                                                                    items: vec![(
                                                                        path_ctx.clone(),
                                                                        is_untracked,
                                                                    )],
                                                                },
                                                                cx,
                                                            );
                                                        });
                                                    }
                                                },
                                            )
                                            .child(
                                                div()
                                                    .w(px(14.0))
                                                    .h(px(14.0))
                                                    .rounded(px(3.0))
                                                    .flex_none()
                                                    .bg(badge_bg)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(9.5))
                                                    .line_height(px(10.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(badge_fg)
                                                    .child(badge_txt),
                                            )
                                            .child(
                                                Icon::new(IconName::File)
                                                    .size(px(12.0))
                                                    .text_color(theme.muted_foreground),
                                            )
                                            .child(
                                                h_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap(px(5.0))
                                                    .items_baseline()
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_size(px(12.0))
                                                            .text_color(theme.foreground)
                                                            .child(leaf_name.clone()),
                                                    )
                                                    .when_some(parent_hint.clone(), |row, dir| {
                                                        row.child(
                                                            div()
                                                                .truncate()
                                                                .text_size(px(11.0))
                                                                .text_color(
                                                                    theme.muted_foreground,
                                                                )
                                                                .child(dir),
                                                        )
                                                    }),
                                            )
                                            .when(
                                                entry.additions > 0 || entry.deletions > 0,
                                                |row| {
                                                    let add_n = entry.additions;
                                                    let del_n = entry.deletions;
                                                    row.child(
                                                        h_flex()
                                                            .flex_none()
                                                            .items_center()
                                                            .gap(px(3.0))
                                                            .font_family(
                                                                theme.mono_font_family.clone(),
                                                            )
                                                            .text_size(px(10.5))
                                                            .group_hover(
                                                                hover_group.clone(),
                                                                |s| s.opacity(0.0),
                                                            )
                                                            .when(add_n > 0, |s| {
                                                                s.child(
                                                                    div()
                                                                        .text_color(add_stat_color)
                                                                        .child(format!("+{add_n}")),
                                                                )
                                                            })
                                                            .when(del_n > 0, |s| {
                                                                s.child(
                                                                    div()
                                                                        .text_color(del_stat_color)
                                                                        .child(format!("−{del_n}")),
                                                                )
                                                            }),
                                                    )
                                                },
                                            )
                                            .child(
                                                h_flex()
                                                    .absolute()
                                                    .right(px(TREE_ROW_PR))
                                                    .top(px(2.0))
                                                    .items_center()
                                                    .gap(px(2.0))
                                                    .opacity(0.0)
                                                    .group_hover(
                                                        hover_group,
                                                        |s| s.opacity(1.0),
                                                    )
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        |_, _, cx| {
                                                            cx.stop_propagation();
                                                        },
                                                    )
                                                    .when(!staged, |actions| {
                                                        actions.child(
                                                            div()
                                                                .id((section_id, 200_000 + idx))
                                                                .h(px(18.0))
                                                                .min_w(px(18.0))
                                                                .px(px(4.0))
                                                                .rounded(px(4.0))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .cursor_pointer()
                                                                .text_size(px(12.0))
                                                                .text_color(theme.foreground)
                                                                .hover(|h| h.bg(theme.accent))
                                                                .child("↺")
                                                                .on_click(move |_, _, cx| {
                                                                    cx.stop_propagation();
                                                                    overlay_dis.update(
                                                                        cx,
                                                                        |o, cx| {
                                                                            o.open_confirm(
                                                                                ConfirmModalKind::DiscardFile {
                                                                                    path: path_dis
                                                                                        .clone(),
                                                                                    is_untracked,
                                                                                },
                                                                                cx,
                                                                            );
                                                                        },
                                                                    );
                                                                }),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .id((section_id, 300_000 + idx))
                                                            .h(px(18.0))
                                                            .min_w(px(18.0))
                                                            .px(px(4.0))
                                                            .rounded(px(4.0))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .text_size(px(12.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.foreground)
                                                            .hover(|h| h.bg(theme.accent))
                                                            .child(if staged { "-" } else { "+" })
                                                            .on_click(move |_, _, cx| {
                                                                cx.stop_propagation();
                                                                if staged {
                                                                    repo_btn.update(cx, |r, cx| {
                                                                        r.run_unstage_file(
                                                                            path_btn.clone(),
                                                                            cx,
                                                                        );
                                                                    });
                                                                } else {
                                                                    repo_btn.update(cx, |r, cx| {
                                                                        r.run_stage_file(
                                                                            path_btn.clone(),
                                                                            cx,
                                                                        );
                                                                    });
                                                                }
                                                            }),
                                                    ),
                                            )
                                            .into_any_element()
                                    }
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .track_scroll(scroll_handle),
                )
                .child(Scrollbar::vertical(scroll_handle).mode(ScrollbarMode::Always))
                .into_any_element()
        })
        .into_any_element()
}

fn render_conflicted_section(
    conflicted: &[WorkingTreeFile],
    selected_wt: &Option<(String, bool)>,
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let (hdr_bg, hdr_fg) = if is_dark {
        (rgba(0x7F1D1D66), rgb(0xFCA5A5))
    } else {
        (rgba(0xFEE2E2FF), rgb(0xB91C1C))
    };
    let active_bg = if is_dark {
        rgba(0x991B1B66)
    } else {
        rgba(0xFECACAFF)
    };
    let count = conflicted.len();

    v_flex()
        .size_full()
        .bg(theme.sidebar)
        .child(
            h_flex()
                .w_full()
                .h(px(34.0))
                .px(px(10.0))
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(theme.border)
                .bg(hdr_bg)
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(hdr_fg)
                        .child(fmt1(s().changes_conflicts_header_fmt, count)),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(hdr_fg)
                        .child(s().changes_dblclick_merge_hint),
                ),
        )
        .child(
            v_flex()
                .id("wt-conflicted-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p(px(6.0))
                .gap(px(2.0))
                .children(conflicted.iter().enumerate().map(|(idx, f)| {
                    let is_sel = matches!(selected_wt, Some((p, false)) if p == &f.path);
                    let (badge_txt, badge_bg, badge_fg) =
                        file_kind_badge(FileChangeKind::Conflicted, is_dark);
                    let path_click = f.path.clone();
                    let path_ctx = f.path.clone();
                    let path_btn = f.path.clone();
                    let repo_click = repo.clone();
                    let ov_dbl = overlay.clone();
                    let repo_dbl = repo.clone();
                    let ov_ctx = overlay.clone();
                    let ov_btn = overlay.clone();
                    let repo_btn = repo.clone();

                    h_flex()
                        .id(("wt-conflict-row", idx))
                        .w_full()
                        .px(px(6.0))
                        .py(px(4.0))
                        .gap(px(6.0))
                        .rounded(px(4.0))
                        .items_center()
                        .cursor_pointer()
                        .when(is_sel, |r| r.bg(active_bg))
                        .when(!is_sel, |r| r.hover(|h| h.bg(theme.secondary)))
                        .on_click(move |event, _, cx| {
                            if event.click_count() >= 2 {
                                open_merge_conflict_editor(
                                    &ov_dbl,
                                    &repo_dbl,
                                    path_click.clone(),
                                    cx,
                                );
                            } else {
                                repo_click.update(cx, |r, cx| {
                                    r.select_working_tree_file(path_click.clone(), false, cx);
                                });
                            }
                        })
                        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                            cx.stop_propagation();
                            ov_ctx.update(cx, |o, cx| {
                                o.open_menu(
                                    ContextMenuKind::ConflictedFile {
                                        position: event.position,
                                        path: path_ctx.clone(),
                                    },
                                    cx,
                                );
                            });
                        })
                        .child(
                            div()
                                .w(px(16.0))
                                .h(px(16.0))
                                .rounded(px(3.0))
                                .flex_none()
                                .bg(badge_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(badge_fg)
                                .child(badge_txt),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(theme.foreground)
                                .child(f.path.clone()),
                        )
                        .child(
                            Button::new(("wt-conflict-resolve", idx))
                                .primary()
                                .xsmall()
                                .label(s().changes_resolve_btn)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    open_merge_conflict_editor(
                                        &ov_btn,
                                        &repo_btn,
                                        path_btn.clone(),
                                        cx,
                                    );
                                }),
                        )
                })),
        )
        .into_any_element()
}

/// 统一处理提交动作（供「提交」按钮与 `Ctrl+Enter` 快捷键共用，支持 Amend 修改上次提交）
pub fn submit_commit_from_inputs(
    repo: &Entity<RepoState>,
    commit_subject_input: &Entity<InputState>,
    commit_body_input: &Entity<EditorState>,
    _window: &mut Window,
    cx: &mut App,
) {
    let (staged_count, amend_mode) = {
        let r = repo.read(cx);
        (r.working_tree.staged.len(), r.amend_mode)
    };
    if !amend_mode && staged_count == 0 {
        repo.update(cx, |r, cx| {
            r.show_feedback(
                StatusBannerKind::Error,
                s().changes_err_stage_first,
                cx,
            );
        });
        return;
    }
    let subject = commit_subject_input.read(cx).value().trim().to_string();
    let body = commit_body_input.read(cx).value().trim().to_string();
    if subject.is_empty() {
        repo.update(cx, |r, cx| {
            r.show_feedback(
                StatusBannerKind::Error,
                s().changes_err_empty_subject,
                cx,
            );
        });
        return;
    }
    // 提交成功后由 RepoState 清空该仓库草稿并通知 WorkspaceView 清空输入框，避免提交失败丢失草稿
    repo.update(cx, |r, cx| {
        r.run_commit_with_amend(subject, body, amend_mode, cx)
    });
}

/// Fork 风格本地更改视图：左侧过滤栏 + 树状/扁平更改列表，右侧紧凑 Diff 预览 + 多行提交区
#[allow(clippy::too_many_arguments)]
pub fn render_changes_view(
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    commit_subject_input: &Entity<InputState>,
    commit_body_input: &Entity<EditorState>,
    changes_filter_input: &Entity<InputState>,
    diff_search_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let filter_q = state.changes_filter.trim().to_lowercase();
    let conflicted = state.cached_wt_conflicted.clone();
    let unstaged_rows = state.cached_wt_unstaged_rows.clone();
    let staged_rows = state.cached_wt_staged_rows.clone();
    let visible_order = state.cached_wt_visible_order.clone();
    let (unstaged_count, unstaged_add, unstaged_del) = state.cached_wt_unstaged_stats;
    let (staged_count, staged_add, staged_del) = state.cached_wt_staged_stats;
    let flat_mode = state.changes_flat_mode;
    let selected_wt = state.selected_wt_file.clone();
    let selected_wt_files = state.selected_wt_files.clone();
    let (multi_unstaged, multi_staged, multi_all_paths) = state.selected_wt_items_grouped();
    let visible_selected_wt_count = multi_unstaged.len() + multi_staged.len();
    let wt_diff = state.selected_wt_diff.clone();
    let wt_unstaged_scroll_handle = state.wt_unstaged_scroll_handle.clone();
    let wt_staged_scroll_handle = state.wt_staged_scroll_handle.clone();
    let selected_diff_lines = state.selected_diff_lines.clone();
    let diff_mode = state.diff_mode;
    let diff_wrap = state.diff_wrap_lines;
    let diff_search_q = state.diff_search_query.clone();
    let image_diff_mode = state.image_diff_mode;
    let amend_mode = state.amend_mode;
    let commit_and_push = state.commit_and_push;
    let show_history_menu = state.show_commit_history_menu;
    let recent_messages = if show_history_menu {
        state.recent_commit_messages(8)
    } else {
        Vec::new()
    };
    let has_head = state.head_oid.is_some();
    let is_busy = state.is_busy;

    let conflicted_count = conflicted.len();
    let total_staged_count = state.working_tree.staged.len();
    let total_unstaged_count = state.working_tree.unstaged.len();
    let selected_conflict_path = selected_wt.as_ref().and_then(|(p, staged)| {
        if !*staged && conflicted.iter().any(|f| f.path == *p) {
            Some(p.clone())
        } else {
            None
        }
    });
    let subject_char_count = commit_subject_input.read(cx).value().chars().count();

    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let repo_commit = repo.clone();
    let subj_for_commit = commit_subject_input.clone();
    let body_for_commit = commit_body_input.clone();
    let repo_flat = repo.clone();
    let repo_filter_clear = repo.clone();
    let filter_input_clear = changes_filter_input.clone();
    let repo_hist_toggle = repo.clone();
    let repo_push_toggle = repo.clone();

    let unstaged_panel = render_tree_section(
        "wt-unstaged-tree",
        "wt-u",
        fmt1(s().changes_unstaged_header_fmt, unstaged_count),
        unstaged_add,
        unstaged_del,
        s().changes_stage_all,
        s().changes_unstaged_empty,
        false,
        unstaged_rows,
        &wt_unstaged_scroll_handle,
        &selected_wt,
        &selected_wt_files,
        visible_order.clone(),
        repo,
        overlay,
        cx,
    );

    let staged_panel = render_tree_section(
        "wt-staged-tree",
        "wt-s",
        fmt1(s().changes_staged_header_fmt, staged_count),
        staged_add,
        staged_del,
        s().changes_unstage_all,
        s().changes_staged_empty,
        true,
        staged_rows,
        &wt_staged_scroll_handle,
        &selected_wt,
        &selected_wt_files,
        visible_order,
        repo,
        overlay,
        cx,
    );

    let left_trees: AnyElement = if conflicted_count > 0 {
        let conflicted_panel =
            render_conflicted_section(&conflicted, &selected_wt, repo, overlay, cx);
        v_resizable("tine-changes-trees-with-conflicts")
            .child(
                resizable_panel()
                    .size(px(160.0))
                    .size_range(px(90.0)..px(500.0))
                    .child(conflicted_panel),
            )
            .child(
                resizable_panel()
                    .size(px(260.0))
                    .size_range(px(120.0)..px(800.0))
                    .child(unstaged_panel),
            )
            .child(
                resizable_panel()
                    .size_range(px(120.0)..px(800.0))
                    .child(staged_panel),
            )
            .into_any_element()
    } else {
        v_resizable("tine-changes-trees")
            .child(
                resizable_panel()
                    .size(px(360.0))
                    .size_range(px(140.0)..px(900.0))
                    .child(unstaged_panel),
            )
            .child(
                resizable_panel()
                    .size_range(px(140.0)..px(900.0))
                    .child(staged_panel),
            )
            .into_any_element()
    };

    let left_column = v_flex()
        .size_full()
        .bg(theme.sidebar)
        .child(
            // 顶部过滤栏 + 树状/扁平切换（34px）
            h_flex()
                .w_full()
                .h(px(34.0))
                .px(px(8.0))
                .gap(px(6.0))
                .items_center()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.title_bar)
                .child(div().flex_1().min_w_0().child(Input::new(changes_filter_input).small()))
                .when(!filter_q.is_empty(), |bar| {
                    bar.child(
                        div()
                            .id("wt-filter-clear")
                            .px(px(5.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.muted_foreground)
                            .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                            .on_click(move |_, window, cx| {
                                filter_input_clear.update(cx, |inp, cx| {
                                    inp.set_value(String::new(), window, cx);
                                });
                                repo_filter_clear.update(cx, |r, cx| {
                                    r.set_changes_filter(String::new(), cx);
                                });
                            })
                            .child("×"),
                    )
                })
                .child(
                    Button::new("wt-toggle-flat-mode")
                        .small()
                        .with_variant(if flat_mode {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .label(if flat_mode { s().changes_view_flat } else { s().changes_view_tree })
                        .on_click(move |_, _, cx| {
                            repo_flat.update(cx, |r, cx| r.toggle_changes_flat_mode(cx));
                        }),
                ),
        )
        .child(
            // 补丁快捷栏（28px，独立成行避免挤压顶部过滤输入框）
            h_flex()
                .w_full()
                .h(px(28.0))
                .px(px(8.0))
                .gap(px(6.0))
                .items_center()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .child({
                    let repo_ep = repo.clone();
                    let has_changes = total_staged_count + total_unstaged_count > 0;
                    Button::new("wt-export-patch")
                        .xsmall()
                        .with_variant(ButtonVariant::Ghost)
                        .disabled(!has_changes || is_busy)
                        .label(s().changes_export_patch)
                        .on_click(move |_, _, cx| {
                            crate::ui::patch_dialog::trigger_export_working_tree_patch(
                                repo_ep.clone(),
                                false,
                                cx,
                            );
                        })
                })
                .child({
                    let repo_ip = repo.clone();
                    let ov_ip = overlay.clone();
                    Button::new("wt-import-patch")
                        .xsmall()
                        .with_variant(ButtonVariant::Ghost)
                        .disabled(is_busy)
                        .label(s().changes_import_patch)
                        .on_click(move |_, _, cx| {
                            let (rp, rn) = {
                                let r = repo_ip.read(cx);
                                (r.repo_path.clone(), r.display_name())
                            };
                            ov_ip.update(cx, |o, cx| o.open_patch_dialog(rp, rn, cx));
                        })
                }),
        )
        .when(visible_selected_wt_count > 1, |col| {
            let sel_count = visible_selected_wt_count;
            let unstaged_paths: Vec<String> =
                multi_unstaged.iter().map(|(p, _)| p.clone()).collect();
            let unstaged_cnt = unstaged_paths.len();
            let staged_cnt = multi_staged.len();
            let all_cnt = multi_all_paths.len();
            let repo_stage = repo.clone();
            let repo_unstage = repo.clone();
            let repo_stash = repo.clone();
            let repo_clr = repo.clone();
            let ov_discard = overlay.clone();
            let discard_items = multi_unstaged.clone();
            let staged_list = multi_staged.clone();
            let stash_list = multi_all_paths.clone();
            col.child(
                h_flex()
                    .w_full()
                    .px(px(8.0))
                    .py(px(4.0))
                    .gap(px(4.0))
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(if is_dark {
                        rgba(0x1E3A8A44)
                    } else {
                        rgba(0xEFF6FFFF)
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_dark {
                                rgb(0x93C5FD)
                            } else {
                                rgb(0x1D4ED8)
                            })
                            .child(fmt1(s().changes_selected_count_fmt, sel_count)),
                    )
                    .child(
                        h_flex()
                            .gap(px(3.0))
                            .items_center()
                            .when(unstaged_cnt > 0, |bar| {
                                let paths = unstaged_paths.clone();
                                bar.child(
                                    Button::new("wt-multi-stage")
                                        .primary()
                                        .xsmall()
                                        .disabled(is_busy)
                                        .label(fmt1(s().changes_stage_n_fmt, unstaged_cnt))
                                        .on_click(move |_, _, cx| {
                                            let lbl = fmt1(s().changes_batch_stage_fmt, unstaged_cnt);
                                            repo_stage.update(cx, |r, cx| {
                                                r.run_stage_paths(paths.clone(), lbl, cx);
                                            });
                                        }),
                                )
                            })
                            .when(staged_cnt > 0, |bar| {
                                let paths = staged_list.clone();
                                bar.child(
                                    Button::new("wt-multi-unstage")
                                        .outline()
                                        .xsmall()
                                        .disabled(is_busy)
                                        .label(fmt1(s().changes_unstage_n_fmt, staged_cnt))
                                        .on_click(move |_, _, cx| {
                                            let lbl = fmt1(s().changes_batch_unstage_fmt, staged_cnt);
                                            repo_unstage.update(cx, |r, cx| {
                                                r.run_unstage_paths(paths.clone(), lbl, cx);
                                            });
                                        }),
                                )
                            })
                            .when(all_cnt > 0, |bar| {
                                let paths = stash_list.clone();
                                bar.child(
                                    Button::new("wt-multi-stash")
                                        .outline()
                                        .xsmall()
                                        .disabled(is_busy)
                                        .label(s().toolbar_stash)
                                        .on_click(move |_, _, cx| {
                                            let lbl = fmt1(s().changes_stash_selected_fmt, all_cnt);
                                            repo_stash.update(cx, |r, cx| {
                                                r.run_stash_paths(paths.clone(), lbl, cx);
                                            });
                                        }),
                                )
                            })
                            .when(unstaged_cnt > 0, |bar| {
                                let items = discard_items.clone();
                                bar.child(
                                    Button::new("wt-multi-discard")
                                        .ghost()
                                        .xsmall()
                                        .disabled(is_busy)
                                        .label(s().changes_discard_btn)
                                        .on_click(move |_, _, cx| {
                                            ov_discard.update(cx, |o, cx| {
                                                o.open_confirm(
                                                    ConfirmModalKind::DiscardPaths {
                                                        label: fmt1(s().changes_discard_selected_fmt, unstaged_cnt),
                                                        items: items.clone(),
                                                    },
                                                    cx,
                                                );
                                            });
                                        }),
                                )
                            })
                            .child(
                                Button::new("wt-multi-clear")
                                    .ghost()
                                    .xsmall()
                                    .label("×")
                                    .on_click(move |_, _, cx| {
                                        repo_clr.update(cx, |r, cx| {
                                            r.clear_wt_multi_selection(cx);
                                        });
                                    }),
                            ),
                    ),
            )
        })
        .child(div().flex_1().w_full().min_h_0().child(left_trees));

    let (diff_search_active_idx, diff_scroll_handle) = {
        let s = repo.read(cx);
        (s.diff_search_active_index, s.diff_scroll_handle.clone())
    };
    let diff_opts = DiffRenderOptions {
        wrap_lines: diff_wrap,
        search_query: &diff_search_q,
        active_search_hit: (!diff_search_q.trim().is_empty()).then_some(diff_search_active_idx),
        scroll_handle: Some(&diff_scroll_handle),
        image_mode: image_diff_mode,
        repo: Some(repo),
    };

    let right_pane = v_flex()
        .size_full()
        .bg(theme.background)
        .child(
            // 右上：选中文件实时 Diff 预览区
            v_flex()
                .flex_1()
                .w_full()
                .min_h_0()
                .child(
                    h_flex()
                        .w_full()
                        .h(px(34.0))
                        .px(px(10.0))
                        .gap(px(6.0))
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(theme.border)
                        .bg(theme.title_bar)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.5))
                                .text_color(theme.foreground)
                                .child(match &selected_wt {
                                    Some((path, true)) => fmt1(s().changes_badge_staged_fmt, path),
                                    Some((path, false)) => fmt1(s().changes_badge_unstaged_fmt, path),
                                    None => s().changes_select_file_hint.to_string(),
                                }),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(4.0))
                                .when_some(selected_wt.as_ref().map(|(p, _)| p.clone()), |bar, p| {
                                    let p_hist = p.clone();
                                    let p_blame = p;
                                    let r_hist = repo.clone();
                                    let r_blame = repo.clone();
                                    bar.child(
                                        Button::new("wt-file-history")
                                            .ghost()
                                            .small()
                                            .label(s().common_history)
                                            .on_click(move |_, _, cx| {
                                                r_hist.update(cx, |r, cx| {
                                                    r.open_file_inspector(
                                                        p_hist.clone(),
                                                        None,
                                                        FileInspectorMode::History,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("wt-file-blame")
                                            .ghost()
                                            .small()
                                            .label("Blame")
                                            .on_click(move |_, _, cx| {
                                                r_blame.update(cx, |r, cx| {
                                                    r.open_file_inspector(
                                                        p_blame.clone(),
                                                        None,
                                                        FileInspectorMode::Blame,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .child(
                                        div().w(px(1.0)).h(px(16.0)).mx(px(2.0)).bg(theme.border),
                                    )
                                })
                                .child(render_diff_controls(
                                    "wt-diff-ctrl",
                                    repo,
                                    diff_search_input,
                                    wt_diff.as_deref(),
                                    cx,
                                )),
                        ),
                )
                .when_some(selected_conflict_path, |pane, cpath| {
                    let ov_ed = overlay.clone();
                    let repo_ed = repo.clone();
                    let repo_ours = repo.clone();
                    let repo_theirs = repo.clone();
                    let p_ed = cpath.clone();
                    let p_ours = cpath.clone();
                    let p_theirs = cpath.clone();
                    let (bg, fg) = if is_dark {
                        (rgba(0x7F1D1D55), rgb(0xFCA5A5))
                    } else {
                        (rgba(0xFEE2E2FF), rgb(0x991B1B))
                    };
                    pane.child(
                        h_flex()
                            .w_full()
                            .px(px(10.0))
                            .py(px(5.0))
                            .bg(bg)
                            .border_b_1()
                            .border_color(theme.border)
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(fg)
                                    .child(fmt1(s().changes_conflict_file_fmt, &cpath)),
                            )
                            .child(
                                h_flex()
                                    .flex_none()
                                    .gap(px(4.0))
                                    .child(
                                        Button::new("wt-open-3way-editor")
                                            .primary()
                                            .xsmall()
                                            .label(s().changes_open_3way_btn)
                                            .on_click(move |_, _, cx| {
                                                open_merge_conflict_editor(
                                                    &ov_ed,
                                                    &repo_ed,
                                                    p_ed.clone(),
                                                    cx,
                                                );
                                            }),
                                    )
                                    .child(
                                        Button::new("wt-quick-ours")
                                            .outline()
                                            .xsmall()
                                            .label(s().changes_use_ours)
                                            .on_click(move |_, _, cx| {
                                                repo_ours.update(cx, |r, cx| {
                                                    r.run_resolve_conflict_ours(
                                                        p_ours.clone(),
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("wt-quick-theirs")
                                            .outline()
                                            .xsmall()
                                            .label(s().changes_use_theirs)
                                            .on_click(move |_, _, cx| {
                                                repo_theirs.update(cx, |r, cx| {
                                                    r.run_resolve_conflict_theirs(
                                                        p_theirs.clone(),
                                                        cx,
                                                    );
                                                });
                                            }),
                                    ),
                            ),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .child(match (wt_diff.as_deref(), selected_wt.as_ref()) {
                            (Some(file), Some((_, is_staged))) => {
                                let interactive = InteractiveDiffCtx {
                                    staged: *is_staged,
                                    selected_lines: &selected_diff_lines,
                                    repo,
                                    overlay,
                                };
                                match diff_mode {
                                    DiffViewMode::Unified => render_unified_diff_interactive(
                                        file,
                                        interactive,
                                        diff_opts,
                                        cx,
                                    ),
                                    DiffViewMode::SideBySide => render_split_diff_interactive(
                                        file,
                                        interactive,
                                        diff_opts,
                                        cx,
                                    ),
                                }
                            }
                            _ => v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.5))
                                .text_color(theme.muted_foreground)
                                .child(if selected_wt.is_some() {
                                    s().changes_no_text_diff
                                } else {
                                    s().changes_click_tree_hint
                                })
                                .into_any_element(),
                        }),
                ),
        )
        .child(
            // 右下：紧凑 Fork 风格提交区（标题字数提示 + 历史消息复用 + 多行正文编辑器 + Amend / 提交并推送）
            v_flex()
                .w_full()
                .p(px(8.0))
                .gap(px(5.0))
                .border_t_1()
                .border_color(theme.border)
                .bg(theme.title_bar)
                .when(show_history_menu, |panel| {
                    let subj_pick = commit_subject_input.clone();
                    let repo_pick = repo.clone();
                    panel.child(
                        v_flex()
                            .w_full()
                            .max_h(px(140.0))
                            .p(px(4.0))
                            .gap(px(2.0))
                            .rounded(px(6.0))
                            .bg(theme.popover)
                            .border_1()
                            .border_color(theme.border)
                            .overflow_y_scrollbar()
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child(s().changes_recent_messages),
                            )
                            .children(if recent_messages.is_empty() {
                                vec![
                                    div()
                                        .px(px(6.0))
                                        .py(px(4.0))
                                        .text_size(px(11.5))
                                        .text_color(theme.muted_foreground)
                                        .child(s().changes_no_commit_history)
                                        .into_any_element(),
                                ]
                            } else {
                                recent_messages
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, msg)| {
                                        let msg_fill = msg.clone();
                                        let subj_c = subj_pick.clone();
                                        let repo_c = repo_pick.clone();
                                        div()
                                            .id(("commit-hist-msg", i))
                                            .w_full()
                                            .px(px(6.0))
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .truncate()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(theme.foreground)
                                            .hover(|h| h.bg(theme.secondary))
                                            .on_click(move |_, window, cx| {
                                                let draft = msg_fill.clone();
                                                subj_c.update(cx, |inp, cx| {
                                                    inp.set_value(msg_fill.clone(), window, cx);
                                                });
                                                repo_c.update(cx, |r, cx| {
                                                    r.set_commit_draft_subject(draft);
                                                    r.close_commit_history_menu(cx);
                                                });
                                            })
                                            .child(msg)
                                            .into_any_element()
                                    })
                                    .collect()
                            }),
                    )
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(commit_subject_input).small()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px(px(4.0))
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.0))
                                .text_color(if subject_char_count > 72 {
                                    Hsla::from(rgb(0xEF4444))
                                } else if subject_char_count > 50 {
                                    Hsla::from(rgb(0xD97706))
                                } else {
                                    theme.muted_foreground
                                })
                                .child(format!("{subject_char_count}/50")),
                        )
                        .child(
                            Button::new("btn-commit-history-menu")
                                .small()
                                .with_variant(if show_history_menu {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .label(s().common_history)
                                .on_click(move |_, _, cx| {
                                    repo_hist_toggle
                                        .update(cx, |r, cx| r.toggle_commit_history_menu(cx));
                                }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(72.0))
                        .rounded(px(5.0))
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .overflow_hidden()
                        .child(
                            Editor::new(commit_body_input)
                                .h_full()
                                .w_full()
                                .bordered(false),
                        ),
                )
                .child({
                    let repo_amend = repo.clone();
                    let subj_amend = commit_subject_input.clone();
                    let body_amend = commit_body_input.clone();
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(if conflicted_count > 0 {
                                            Hsla::from(rgb(0xEF4444))
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .child(if conflicted_count > 0 {
                                            fmt3(s().changes_footer_conflicts_fmt, conflicted_count, total_staged_count, total_unstaged_count)
                                        } else {
                                            fmt2(s().changes_footer_counts_fmt, total_staged_count, total_unstaged_count)
                                        }),
                                )
                                .when(has_head, |row| {
                                    row.child(
                                        Checkbox::new("chk-commit-amend")
                                            .checked(amend_mode)
                                            .label("Amend")
                                            .on_click(move |checked, window, cx| {
                                                let next = *checked;
                                                let prefill = if next {
                                                    let cur_subj = subj_amend.read(cx).value();
                                                    if cur_subj.trim().is_empty() {
                                                        repo_amend.read(cx).head_commit_message()
                                                    } else {
                                                        None
                                                    }
                                                } else {
                                                    None
                                                };
                                                repo_amend.update(cx, |r, cx| {
                                                    r.set_amend_mode(next, cx);
                                                });
                                                if let Some((s, b)) = prefill {
                                                    let s_draft = s.clone();
                                                    let b_draft = b.clone();
                                                    subj_amend.update(cx, |inp, cx| {
                                                        inp.set_value(s, window, cx);
                                                    });
                                                    if !b.is_empty() {
                                                        body_amend.update(cx, |ed, cx| {
                                                            ed.set_value(b, window, cx);
                                                        });
                                                    }
                                                    repo_amend.update(cx, |r, _| {
                                                        r.set_commit_draft_subject(s_draft);
                                                        if !b_draft.is_empty() {
                                                            r.set_commit_draft_body(b_draft);
                                                        }
                                                    });
                                                }
                                            }),
                                    )
                                })
                                .child(
                                    Checkbox::new("chk-commit-and-push")
                                        .checked(commit_and_push)
                                        .label(s().changes_commit_and_push_opt)
                                        .on_click(move |checked, _, cx| {
                                            let next = *checked;
                                            repo_push_toggle.update(cx, |r, cx| {
                                                r.set_commit_and_push(next, cx);
                                            });
                                        }),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(theme.muted_foreground)
                                        .child("Ctrl+Enter"),
                                )
                                .child(
                                    Button::new("btn-commit-submit")
                                        .primary()
                                        .small()
                                        .label(if is_busy {
                                            s().changes_processing.to_string()
                                        } else if amend_mode && commit_and_push {
                                            fmt1(s().changes_amend_and_push_fmt, total_staged_count)
                                        } else if amend_mode {
                                            fmt1(s().changes_amend_fmt, total_staged_count)
                                        } else if commit_and_push {
                                            fmt1(s().changes_commit_and_push_fmt, total_staged_count)
                                        } else {
                                            fmt1(s().changes_commit_fmt, total_staged_count)
                                        })
                                        .on_click(move |_, window, cx| {
                                            submit_commit_from_inputs(
                                                &repo_commit,
                                                &subj_for_commit,
                                                &body_for_commit,
                                                window,
                                                cx,
                                            );
                                        }),
                                ),
                        )
                }),
        );

    h_resizable("tine-changes-split")
        .child(
            resizable_panel()
                .size(px(300.0))
                .size_range(px(200.0)..px(540.0))
                .child(left_column),
        )
        .child(resizable_panel().child(right_pane))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{
        TREE_ROW_GAP, TREE_ROW_PR, dir_tree_indent, file_tree_indent, sum_wt_line_stats,
        visible_wt_file_order,
    };
    use crate::git::types::{FileChangeKind, WorkingTreeFile};
    use gpui_kit::component::scroll::Scrollbar;
    use gpui_kit::px;

    fn wt(path: &str, kind: FileChangeKind) -> WorkingTreeFile {
        WorkingTreeFile {
            path: path.to_string(),
            kind: Some(kind),
            additions: 0,
            deletions: 0,
        }
    }

    #[test]
    fn test_tree_row_geometry_aligns_siblings_and_avoids_scrollbar() {
        // 与渲染行固定尺寸对应：目录为箭头 11 + 文件夹 13，文件为徽标 14 + 文件图标 12
        for depth in 0..16 {
            let dir_label_x =
                dir_tree_indent(depth) + 11.0 + TREE_ROW_GAP + 13.0 + TREE_ROW_GAP;
            let file_label_x = file_tree_indent(depth, false)
                + 14.0
                + TREE_ROW_GAP
                + 12.0
                + TREE_ROW_GAP;
            assert!(
                (dir_label_x - file_label_x).abs() <= f32::EPSILON,
                "depth {depth} 同级目录与文件名左缘未对齐：{dir_label_x} != {file_label_x}"
            );

            let dir_folder_center =
                dir_tree_indent(depth) + 11.0 + TREE_ROW_GAP + 13.0 / 2.0;
            let file_icon_center = file_tree_indent(depth, false)
                + 14.0
                + TREE_ROW_GAP
                + 12.0 / 2.0;
            assert!(
                (dir_folder_center - file_icon_center).abs() <= 0.5,
                "depth {depth} 同级目录与文件图标中心偏差过大"
            );
        }

        assert_eq!(file_tree_indent(3, true), file_tree_indent(0, false));
        assert!(
            px(TREE_ROW_PR) >= Scrollbar::width(),
            "行右内边距 {} 小于滚动条轨道宽度 {:?}",
            TREE_ROW_PR,
            Scrollbar::width()
        );
    }

    #[core::prelude::v1::test]
    fn test_sum_wt_line_stats() {
        let files = vec![
            WorkingTreeFile {
                path: "a.rs".to_string(),
                kind: Some(FileChangeKind::Modified),
                additions: 12,
                deletions: 4,
            },
            WorkingTreeFile {
                path: "b.rs".to_string(),
                kind: Some(FileChangeKind::Untracked),
                additions: 30,
                deletions: 0,
            },
        ];
        assert_eq!(sum_wt_line_stats(&files), (42, 4));
    }

    #[test]
    fn test_visible_wt_file_order_tree_dir_first_collapsed_and_filter() {
        let conflicted = vec![wt("conflict.rs", FileChangeKind::Conflicted)];
        let unstaged = vec![
            wt("a.txt", FileChangeKind::Modified),
            wt("b/c.txt", FileChangeKind::Modified),
            wt("hidden_dir/x.rs", FileChangeKind::Untracked),
        ];
        let staged = vec![wt("staged.rs", FileChangeKind::Added)];

        let mut collapsed = HashSet::new();
        collapsed.insert("wt-u/hidden_dir".to_string());

        // 树状模式：目录优先（b/c.txt 在 a.txt 之前），且折叠目录 hidden_dir 内文件不可见
        let tree_order = visible_wt_file_order(
            &conflicted,
            &unstaged,
            &staged,
            "",
            false,
            &collapsed,
        );
        assert_eq!(
            tree_order,
            vec![
                ("conflict.rs".to_string(), false),
                ("b/c.txt".to_string(), false),
                ("a.txt".to_string(), false),
                ("staged.rs".to_string(), true),
            ]
        );

        // 扁平列表模式：按路径字典序且不受目录折叠影响
        let flat_order = visible_wt_file_order(
            &conflicted,
            &unstaged,
            &staged,
            "",
            true,
            &collapsed,
        );
        assert_eq!(
            flat_order,
            vec![
                ("conflict.rs".to_string(), false),
                ("a.txt".to_string(), false),
                ("b/c.txt".to_string(), false),
                ("hidden_dir/x.rs".to_string(), false),
                ("staged.rs".to_string(), true),
            ]
        );

        // 过滤关键字生效
        let filtered = visible_wt_file_order(
            &conflicted,
            &unstaged,
            &staged,
            ".rs",
            false,
            &collapsed,
        );
        assert_eq!(
            filtered,
            vec![
                ("conflict.rs".to_string(), false),
                ("staged.rs".to_string(), true),
            ]
        );
    }
}
