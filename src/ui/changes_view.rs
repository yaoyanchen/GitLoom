use std::collections::{BTreeMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{DiffViewMode, FileChangeKind, WorkingTreeFile};
use crate::state::repo_state::{RepoState, StatusBannerKind};
use crate::ui::context_menu::{ConfirmModalKind, ContextMenuKind, UiOverlayState};
use crate::ui::diff_view::{
    InteractiveDiffCtx, file_kind_badge, render_split_diff_interactive,
    render_unified_diff_interactive,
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

/// 展平后的树行（用于高密度渲染，保留层级缩进、折叠状态与子树文件集合）
enum FlatTreeRow {
    Dir {
        name: String,
        rel_path: String,
        depth: usize,
        is_collapsed: bool,
        descendants: Vec<(String, bool)>,
    },
    File {
        leaf_name: String,
        entry: WorkingTreeFile,
        depth: usize,
    },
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

#[allow(clippy::too_many_arguments)]
fn render_tree_section(
    section_id: &'static str,
    section_key: &'static str,
    title: String,
    action_label: &'static str,
    empty_hint: &'static str,
    staged: bool,
    rows: Vec<FlatTreeRow>,
    selected_wt: &Option<(String, bool)>,
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let is_dark = theme.is_dark();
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

    v_flex()
        .size_full()
        .bg(theme.sidebar)
        .child(
            // 区块标题栏（与 Fork 对齐：左标题计数，右一键全部暂存/取消暂存）
            h_flex()
                .w_full()
                .h(px(34.0))
                .px(px(10.0))
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.title_bar)
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(title),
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
        .child(
            v_flex()
                .id((section_id, 0usize))
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p(px(6.0))
                .gap(px(1.0))
                .child(if !has_items {
                    div()
                        .px(px(8.0))
                        .py(px(10.0))
                        .text_size(px(12.0))
                        .text_color(theme.muted_foreground)
                        .child(empty_hint)
                        .into_any_element()
                } else {
                    v_flex()
                        .gap(px(1.0))
                        .children(rows.into_iter().enumerate().map(|(idx, row)| match row {
                            FlatTreeRow::Dir {
                                name,
                                rel_path,
                                depth,
                                is_collapsed,
                                descendants,
                            } => {
                                let indent = px((depth as f32) * 16.0 + 4.0);
                                let group_key = format!("{section_key}/{rel_path}");
                                let count = descendants.len();
                                let paths: Vec<String> =
                                    descendants.iter().map(|(p, _)| p.clone()).collect();

                                let repo_toggle = repo.clone();
                                let key_toggle = group_key.clone();
                                let repo_dbl = repo.clone();
                                let paths_dbl = paths.clone();
                                let rp_dbl = rel_path.clone();
                                let repo_btn = repo.clone();
                                let paths_btn = paths.clone();
                                let rp_btn = rel_path.clone();
                                let overlay_ctx = overlay.clone();
                                let rp_ctx = rel_path.clone();
                                let desc_ctx = descendants.clone();

                                h_flex()
                                    .id((section_id, idx + 1))
                                    .w_full()
                                    .pl(indent)
                                    .pr(px(6.0))
                                    .py(px(4.0))
                                    .gap(px(5.0))
                                    .rounded(px(5.0))
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|h| h.bg(theme.secondary))
                                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                        if event.click_count == 2 {
                                            if staged {
                                                let lbl = format!("取消暂存 {rp_dbl}");
                                                repo_dbl.update(cx, |r, cx| {
                                                    r.run_unstage_paths(
                                                        paths_dbl.clone(),
                                                        lbl,
                                                        cx,
                                                    );
                                                });
                                            } else {
                                                let lbl = format!("暂存 {rp_dbl}");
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
                                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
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
                                        Icon::new(if is_collapsed {
                                            IconName::Folder
                                        } else {
                                            IconName::FolderOpen
                                        })
                                        .size(px(14.0))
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
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(format!("{count}")),
                                    )
                                    .child(
                                        Button::new((section_id, 100_000 + idx))
                                            .ghost()
                                            .xsmall()
                                            .label(if staged { "-" } else { "+" })
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                if staged {
                                                    let lbl = format!("取消暂存 {rp_btn}");
                                                    repo_btn.update(cx, |r, cx| {
                                                        r.run_unstage_paths(
                                                            paths_btn.clone(),
                                                            lbl,
                                                            cx,
                                                        );
                                                    });
                                                } else {
                                                    let lbl = format!("暂存 {rp_btn}");
                                                    repo_btn.update(cx, |r, cx| {
                                                        r.run_stage_paths(
                                                            paths_btn.clone(),
                                                            lbl,
                                                            cx,
                                                        );
                                                    });
                                                }
                                            }),
                                    )
                                    .into_any_element()
                            }
                            FlatTreeRow::File {
                                leaf_name,
                                entry,
                                depth,
                            } => {
                                let indent = px((depth as f32) * 16.0 + 20.0);
                                let kind = entry.kind.unwrap_or(FileChangeKind::Modified);
                                let is_untracked = kind == FileChangeKind::Untracked;
                                let (badge_txt, badge_bg, badge_fg) =
                                    file_kind_badge(kind, is_dark);
                                let is_sel =
                                    selected_wt.as_ref() == Some(&(entry.path.clone(), staged));

                                let path_sel = entry.path.clone();
                                let path_dbl = entry.path.clone();
                                let path_btn = entry.path.clone();
                                let path_dis = entry.path.clone();
                                let path_ctx = entry.path.clone();
                                let repo_sel = repo.clone();
                                let repo_dbl = repo.clone();
                                let repo_btn = repo.clone();
                                let overlay_dis = overlay.clone();
                                let overlay_ctx = overlay.clone();

                                h_flex()
                                    .id((section_id, idx + 1))
                                    .w_full()
                                    .pl(indent)
                                    .pr(px(6.0))
                                    .py(px(4.0))
                                    .gap(px(5.0))
                                    .rounded(px(5.0))
                                    .items_center()
                                    .cursor_pointer()
                                    .when(is_sel, |el| el.bg(active_bg))
                                    .when(!is_sel, |el| {
                                        el.hover(|h| h.bg(theme.secondary.opacity(0.7)))
                                    })
                                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                        if event.click_count == 2 {
                                            if staged {
                                                repo_dbl.update(cx, |r, cx| {
                                                    r.run_unstage_file(path_dbl.clone(), cx);
                                                });
                                            } else {
                                                repo_dbl.update(cx, |r, cx| {
                                                    r.run_stage_file(path_dbl.clone(), cx);
                                                });
                                            }
                                        } else {
                                            repo_sel.update(cx, |r, cx| {
                                                r.select_working_tree_file(
                                                    path_sel.clone(),
                                                    staged,
                                                    cx,
                                                );
                                            });
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                        cx.stop_propagation();
                                        overlay_ctx.update(cx, |o, cx| {
                                            o.open_menu(
                                                ContextMenuKind::WorkingTreeItem {
                                                    position: event.position,
                                                    rel_path: path_ctx.clone(),
                                                    is_dir: false,
                                                    staged,
                                                    items: vec![(path_ctx.clone(), is_untracked)],
                                                },
                                                cx,
                                            );
                                        });
                                    })
                                    .child(
                                        div()
                                            .w(px(16.0))
                                            .h(px(16.0))
                                            .rounded(px(3.5))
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
                                        Icon::new(IconName::File)
                                            .size(px(13.0))
                                            .text_color(theme.muted_foreground),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .text_color(theme.foreground)
                                            .child(leaf_name),
                                    )
                                    .when(!staged, |row| {
                                        row.child(
                                            Button::new((section_id, 200_000 + idx))
                                                .ghost()
                                                .xsmall()
                                                .label("↺")
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    overlay_dis.update(cx, |o, cx| {
                                                        o.open_confirm(
                                                            ConfirmModalKind::DiscardFile {
                                                                path: path_dis.clone(),
                                                                is_untracked,
                                                            },
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        )
                                    })
                                    .child(
                                        Button::new((section_id, 300_000 + idx))
                                            .ghost()
                                            .xsmall()
                                            .label(if staged { "-" } else { "+" })
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                if staged {
                                                    repo_btn.update(cx, |r, cx| {
                                                        r.run_unstage_file(path_btn.clone(), cx);
                                                    });
                                                } else {
                                                    repo_btn.update(cx, |r, cx| {
                                                        r.run_stage_file(path_btn.clone(), cx);
                                                    });
                                                }
                                            }),
                                    )
                                    .into_any_element()
                            }
                        }))
                        .into_any_element()
                }),
        )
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
                        .child(format!("合并冲突 ({count})")),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(hdr_fg)
                        .child("双击打开三方编辑器"),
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
                                .label("解决")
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
    commit_body_input: &Entity<InputState>,
    window: &mut Window,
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
                "请先双击或点击「+」暂存至少一个文件后再提交",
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
                "请填写提交标题（Commit Subject）",
                cx,
            );
        });
        return;
    }
    repo.update(cx, |r, cx| {
        r.run_commit_with_amend(subject, body, amend_mode, cx)
    });
    commit_subject_input.update(cx, |inp, cx| {
        inp.set_value(String::new(), window, cx);
    });
    commit_body_input.update(cx, |inp, cx| {
        inp.set_value(String::new(), window, cx);
    });
}

/// Fork 风格本地更改视图：左侧上下分栏目录树（冲突 / 未暂存 / 已暂存），右侧上 Diff 预览 + 下提交区
pub fn render_changes_view(
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    commit_subject_input: &Entity<InputState>,
    commit_body_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let conflicted = state.working_tree.conflicted.clone();
    let unstaged = state.working_tree.unstaged.clone();
    let staged = state.working_tree.staged.clone();
    let collapsed = state.collapsed_groups.clone();
    let selected_wt = state.selected_wt_file.clone();
    let wt_diff = state.selected_wt_diff.clone();
    let selected_diff_lines = state.selected_diff_lines.clone();
    let selected_line_count = selected_diff_lines.len();
    let diff_mode = state.diff_mode;
    let amend_mode = state.amend_mode;
    let has_head = state.head_oid.is_some();
    let is_busy = state.is_busy;

    let conflicted_count = conflicted.len();
    let unstaged_count = unstaged.len();
    let staged_count = staged.len();
    let selected_conflict_path = selected_wt.as_ref().and_then(|(p, staged)| {
        if !*staged && conflicted.iter().any(|f| f.path == *p) {
            Some(p.clone())
        } else {
            None
        }
    });
    let unstaged_rows = build_flat_tree(&unstaged, "wt-u", &collapsed);
    let staged_rows = build_flat_tree(&staged, "wt-s", &collapsed);

    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let repo_commit = repo.clone();
    let subj_for_commit = commit_subject_input.clone();
    let body_for_commit = commit_body_input.clone();
    let repo_unified = repo.clone();
    let repo_split = repo.clone();
    let repo_stage_lines = repo.clone();
    let repo_clear_lines = repo.clone();
    let overlay_discard_lines = overlay.clone();

    let unstaged_panel = render_tree_section(
        "wt-unstaged-tree",
        "wt-u",
        format!("未暂存 ({unstaged_count})"),
        "全部暂存",
        "工作区干净，暂无未暂存更改",
        false,
        unstaged_rows,
        &selected_wt,
        repo,
        overlay,
        cx,
    );

    let staged_panel = render_tree_section(
        "wt-staged-tree",
        "wt-s",
        format!("已暂存 ({staged_count})"),
        "全部取消",
        "暂无已暂存文件（双击文件或文件夹可快速暂存）",
        true,
        staged_rows,
        &selected_wt,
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
                    .size(px(170.0))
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
                        .px(px(12.0))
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
                                .text_size(px(12.5))
                                .text_color(theme.foreground)
                                .child(match &selected_wt {
                                    Some((path, true)) => format!("[已暂存] {path}"),
                                    Some((path, false)) => format!("[未暂存] {path}"),
                                    None => "单击左侧文件查看 Diff，双击文件或文件夹快速暂存/取消暂存"
                                        .to_string(),
                                }),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(selected_line_count > 0 && selected_wt.is_some(), |bar| {
                                    let (sel_path, sel_staged) = selected_wt.clone().unwrap();
                                    let path_for_discard = sel_path.clone();
                                    bar.child(
                                        div()
                                            .pr(px(4.0))
                                            .text_size(px(11.5))
                                            .text_color(rgb(0x3B82F6))
                                            .child(format!("已选 {selected_line_count} 行")),
                                    )
                                    .child(
                                        Button::new("wt-stage-sel-lines")
                                            .primary()
                                            .xsmall()
                                            .label(if sel_staged {
                                                "取消暂存选中行"
                                            } else {
                                                "暂存选中行"
                                            })
                                            .on_click(move |_, _, cx| {
                                                if sel_staged {
                                                    repo_stage_lines.update(cx, |r, cx| {
                                                        r.run_unstage_selected_lines(cx)
                                                    });
                                                } else {
                                                    repo_stage_lines.update(cx, |r, cx| {
                                                        r.run_stage_selected_lines(cx)
                                                    });
                                                }
                                            }),
                                    )
                                    .when(!sel_staged, |row| {
                                        row.child(
                                            Button::new("wt-discard-sel-lines")
                                                .danger()
                                                .xsmall()
                                                .label("丢弃选中行")
                                                .on_click(move |_, _, cx| {
                                                    overlay_discard_lines.update(cx, |o, cx| {
                                                        o.open_confirm(
                                                            ConfirmModalKind::DiscardSelectedLines {
                                                                count: selected_line_count,
                                                                file_path: path_for_discard.clone(),
                                                            },
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        )
                                    })
                                    .child(
                                        Button::new("wt-clear-sel-lines")
                                            .ghost()
                                            .xsmall()
                                            .label("清除")
                                            .on_click(move |_, _, cx| {
                                                repo_clear_lines.update(cx, |r, cx| {
                                                    r.clear_selected_diff_lines(cx)
                                                });
                                            }),
                                    )
                                    .child(
                                        div().w(px(1.0)).h(px(16.0)).mx(px(4.0)).bg(theme.border),
                                    )
                                })
                                .child(
                                    Button::new("wt-diff-unified")
                                        .xsmall()
                                        .with_variant(if diff_mode == DiffViewMode::Unified {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Ghost
                                        })
                                        .label("合并视图")
                                        .on_click(move |_, _, cx| {
                                            repo_unified.update(cx, |r, cx| {
                                                r.set_diff_mode(DiffViewMode::Unified, cx)
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("wt-diff-split")
                                        .xsmall()
                                        .with_variant(if diff_mode == DiffViewMode::SideBySide {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Ghost
                                        })
                                        .label("分栏视图")
                                        .on_click(move |_, _, cx| {
                                            repo_split.update(cx, |r, cx| {
                                                r.set_diff_mode(DiffViewMode::SideBySide, cx)
                                            });
                                        }),
                                ),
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
                            .px(px(12.0))
                            .py(px(7.0))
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
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(fg)
                                    .child(format!("合并冲突文件：{cpath}")),
                            )
                            .child(
                                h_flex()
                                    .flex_none()
                                    .gap(px(6.0))
                                    .child(
                                        Button::new("wt-open-3way-editor")
                                            .primary()
                                            .xsmall()
                                            .label("打开三方合并编辑器")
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
                                            .label("采用当前 (Ours)")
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
                                            .label("采用传入 (Theirs)")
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
                        .child(match (wt_diff.as_ref(), selected_wt.as_ref()) {
                            (Some(file), Some((_, is_staged))) => {
                                let interactive = InteractiveDiffCtx {
                                    staged: *is_staged,
                                    selected_lines: &selected_diff_lines,
                                    repo,
                                    overlay,
                                };
                                match diff_mode {
                                    DiffViewMode::Unified => {
                                        render_unified_diff_interactive(file, interactive, cx)
                                    }
                                    DiffViewMode::SideBySide => {
                                        render_split_diff_interactive(file, interactive, cx)
                                    }
                                }
                            }
                            _ => v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .text_size(px(13.0))
                                .text_color(theme.muted_foreground)
                                .child(if selected_wt.is_some() {
                                    "该文件暂无文本 Diff 内容（可能为空文件或二进制文件）"
                                } else {
                                    "单击左侧树中任意文件即可查看实时代码变更"
                                })
                                .into_any_element(),
                        }),
                ),
        )
        .child(
            // 右下：提交信息填写与提交区（支持 Amend 修改上次提交与 Ctrl+Enter 快捷提交）
            v_flex()
                .w_full()
                .p(px(10.0))
                .gap(px(8.0))
                .border_t_1()
                .border_color(theme.border)
                .bg(theme.title_bar)
                .child(Input::new(commit_subject_input).small())
                .child(Input::new(commit_body_input).small())
                .child({
                    let repo_amend = repo.clone();
                    let subj_amend = commit_subject_input.clone();
                    let body_amend = commit_body_input.clone();
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(if conflicted_count > 0 {
                                            Hsla::from(rgb(0xEF4444))
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .child(if conflicted_count > 0 {
                                            format!("存在 {conflicted_count} 个冲突 · 已暂存 {staged_count}，未暂存 {unstaged_count}")
                                        } else {
                                            format!("已暂存 {staged_count} 个，未暂存 {unstaged_count} 个")
                                        }),
                                )
                                .when(has_head, |row| {
                                    row.child(
                                        Checkbox::new("chk-commit-amend")
                                            .checked(amend_mode)
                                            .label("修改上次提交 (Amend)")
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
                                                    subj_amend.update(cx, |inp, cx| {
                                                        inp.set_value(s, window, cx);
                                                    });
                                                    if !b.is_empty() {
                                                        body_amend.update(cx, |inp, cx| {
                                                            inp.set_value(b, window, cx);
                                                        });
                                                    }
                                                }
                                            }),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(theme.muted_foreground)
                                        .child("Ctrl+Enter 提交"),
                                )
                                .child(
                                    Button::new("btn-commit-submit")
                                        .primary()
                                        .small()
                                        .label(if is_busy {
                                            "正在提交...".to_string()
                                        } else if amend_mode {
                                            format!("修改上次提交 ({staged_count})")
                                        } else {
                                            format!("提交 ({staged_count})")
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
                .size(px(340.0))
                .size_range(px(220.0)..px(560.0))
                .child(left_trees),
        )
        .child(resizable_panel().child(right_pane))
}
