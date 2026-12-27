use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{
    CommitDetail, DiffFile, DiffLine, DiffViewMode, FileChangeKind, FilePreviewContent, RefBadge,
    TreeDirEntry,
};
use crate::state::repo_state::{DetailTab, RepoState, StatusBannerKind};
use crate::ui::avatar::render_author_avatar;
use crate::ui::commit_graph::render_ref_badge;
use crate::ui::context_menu::{ConfirmModalKind, UiOverlayState};

fn format_full_timestamp(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%Y-%m-%d %H:%M:%S").to_string()
        })
        .unwrap_or_default()
}

pub(crate) fn file_kind_badge(kind: FileChangeKind, is_dark: bool) -> (&'static str, Rgba, Rgba) {
    match kind {
        FileChangeKind::Added => {
            if is_dark {
                ("A", rgba(0x14532D88), rgb(0x4ADE80))
            } else {
                ("A", rgba(0xDCFCE7FF), rgb(0x15803D))
            }
        }
        FileChangeKind::Modified => {
            if is_dark {
                ("M", rgba(0x78350F88), rgb(0xFBBF24))
            } else {
                ("M", rgba(0xFEF3C7FF), rgb(0xB45309))
            }
        }
        FileChangeKind::Deleted => {
            if is_dark {
                ("D", rgba(0x7F1D1D88), rgb(0xF87171))
            } else {
                ("D", rgba(0xFEE2E2FF), rgb(0xB91C1C))
            }
        }
        FileChangeKind::Renamed => {
            if is_dark {
                ("R", rgba(0x1E3A8A88), rgb(0x60A5FA))
            } else {
                ("R", rgba(0xDBEAFEFF), rgb(0x1D4ED8))
            }
        }
        FileChangeKind::Untracked => {
            if is_dark {
                ("?", rgba(0x37415188), rgb(0x9CA3AF))
            } else {
                ("?", rgba(0xF3F4F6FF), rgb(0x4B5563))
            }
        }
        FileChangeKind::Conflicted => {
            if is_dark {
                ("!", rgba(0x991B1B99), rgb(0xFCA5A5))
            } else {
                ("!", rgba(0xFEE2E2FF), rgb(0xDC2626))
            }
        }
    }
}

struct SplitRow<'a> {
    left: Option<&'a DiffLine>,
    right: Option<&'a DiffLine>,
}

fn build_split_rows(lines: &[DiffLine]) -> Vec<SplitRow<'_>> {
    let mut rows = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        if line.origin == '-' {
            let del_start = i;
            while i < lines.len() && lines[i].origin == '-' {
                i += 1;
            }
            let del_slice = &lines[del_start..i];
            let add_start = i;
            while i < lines.len() && lines[i].origin == '+' {
                i += 1;
            }
            let add_slice = &lines[add_start..i];
            let max_len = del_slice.len().max(add_slice.len());
            for k in 0..max_len {
                rows.push(SplitRow {
                    left: del_slice.get(k),
                    right: add_slice.get(k),
                });
            }
        } else if line.origin == '+' {
            rows.push(SplitRow {
                left: None,
                right: Some(line),
            });
            i += 1;
        } else {
            rows.push(SplitRow {
                left: Some(line),
                right: Some(line),
            });
            i += 1;
        }
    }
    rows
}

/// 底部「提交详情」标签页内容（对标参考图：大头像 + AUTHOR/REFS/SHA/PARENTS + 完整 Message + 变更文件列表）
fn render_details_tab(
    detail: &CommitDetail,
    refs: &[RefBadge],
    repo: &Entity<RepoState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let mut lines = detail.message.lines();
    let title = lines.next().unwrap_or("").to_string();
    let body: String = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    let full_sha = detail.oid.clone();
    let full_message = detail.message.trim().to_string();
    let total_additions: usize = detail.files.iter().map(|f| f.additions).sum();
    let total_deletions: usize = detail.files.iter().map(|f| f.deletions).sum();
    let repo_for_copy = repo.clone();
    let repo_for_copy_msg = repo.clone();

    v_flex()
        .id("commit-detail-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .p(px(16.0))
        .gap(px(16.0))
        .child(
            // 顶部元信息卡片（头像 + AUTHOR / REFS / SHA / PARENTS + 右侧时间）
            h_flex()
                .w_full()
                .gap(px(14.0))
                .items_start()
                .pb(px(14.0))
                .border_b_1()
                .border_color(theme.border)
                .child(render_author_avatar(&detail.author, &detail.email, 42.0))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(5.0))
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(64.0))
                                                .text_size(px(11.5))
                                                .text_color(theme.muted_foreground)
                                                .child("AUTHOR"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.foreground)
                                                .child(detail.author.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(theme.muted_foreground)
                                                .child(format!("<{}>", detail.email)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child(format_full_timestamp(detail.timestamp)),
                                ),
                        )
                        .when(!refs.is_empty(), |col| {
                            col.child(
                                h_flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .w(px(64.0))
                                            .text_size(px(11.5))
                                            .text_color(theme.muted_foreground)
                                            .child("REFS"),
                                    )
                                    .child(
                                        h_flex()
                                            .gap(px(6.0))
                                            .children(
                                                refs.iter().map(|b| render_ref_badge(b, is_dark)),
                                            ),
                                    ),
                            )
                        })
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(64.0))
                                        .text_size(px(11.5))
                                        .text_color(theme.muted_foreground)
                                        .child("SHA"),
                                )
                                .child(
                                    div()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_size(px(12.5))
                                        .text_color(theme.foreground)
                                        .child(detail.oid.clone()),
                                )
                                .child(
                                    Button::new("btn-copy-sha")
                                        .ghost()
                                        .xsmall()
                                        .label("复制")
                                        .on_click(move |_, _, cx| {
                                            let short: String = full_sha.chars().take(7).collect();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                full_sha.clone(),
                                            ));
                                            repo_for_copy.update(cx, |r, cx| {
                                                r.show_feedback(
                                                    StatusBannerKind::Success,
                                                    format!("✓ 已复制 SHA：{short}"),
                                                    cx,
                                                );
                                            });
                                        }),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(64.0))
                                        .text_size(px(11.5))
                                        .text_color(theme.muted_foreground)
                                        .child("PARENTS"),
                                )
                                .child(if detail.parents.is_empty() {
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child("无（根提交）")
                                        .into_any_element()
                                } else {
                                    h_flex()
                                        .gap(px(8.0))
                                        .children(detail.parents.iter().enumerate().map(
                                            |(idx, p)| {
                                                let short_p: String = p.chars().take(7).collect();
                                                let oid = p.clone();
                                                let repo_jump = repo.clone();
                                                div()
                                                    .id(("parent-sha-link", idx))
                                                    .font_family(theme.mono_font_family.clone())
                                                    .text_size(px(12.5))
                                                    .text_color(rgb(0x3B82F6))
                                                    .cursor_pointer()
                                                    .hover(|h| h.underline())
                                                    .on_click(move |_, _, cx| {
                                                        repo_jump.update(cx, |r, cx| {
                                                            r.jump_to_oid(oid.clone(), cx);
                                                        });
                                                    })
                                                    .child(short_p)
                                            },
                                        ))
                                        .into_any_element()
                                }),
                        ),
                ),
        )
        .child(
            // 完整提交信息（标题加粗 + 一键复制提交信息 + 多行正文）
            v_flex()
                .gap(px(6.0))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(title),
                        )
                        .child(
                            Button::new("btn-copy-commit-msg")
                                .ghost()
                                .xsmall()
                                .label("复制提交信息")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        full_message.clone(),
                                    ));
                                    repo_for_copy_msg.update(cx, |r, cx| {
                                        r.show_feedback(
                                            StatusBannerKind::Success,
                                            "✓ 已复制完整提交信息",
                                            cx,
                                        );
                                    });
                                }),
                        ),
                )
                .when(!body.is_empty(), |col| {
                    col.child(
                        div()
                            .text_size(px(13.5))
                            .text_color(theme.muted_foreground)
                            .child(body),
                    )
                }),
        )
        .child(
            // 变更文件列表（点击直接跳转到「文件变更」标签并打开对应 Diff）
            v_flex()
                .gap(px(4.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .w_full()
                        .pb(px(4.0))
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(theme.muted_foreground)
                                .child(format!("变更文件 ({}) — 点击查看代码 Diff", detail.files.len())),
                        )
                        .child(
                            h_flex()
                                .gap(px(8.0))
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.0))
                                .child(div().text_color(rgb(0x16A34A)).child(format!("+{total_additions}")))
                                .child(div().text_color(rgb(0xEF4444)).child(format!("-{total_deletions}"))),
                        ),
                )
                .children(detail.files.iter().enumerate().map(|(idx, f)| {
                    let (badge_txt, badge_bg, badge_fg) = file_kind_badge(f.kind, is_dark);
                    let repo_open = repo.clone();
                    h_flex()
                        .id(("detail-file-row", idx))
                        .w_full()
                        .px(px(8.0))
                        .py(px(5.0))
                        .gap(px(8.0))
                        .rounded(px(5.0))
                        .items_center()
                        .cursor_pointer()
                        .hover(|h| h.bg(theme.secondary))
                        .on_click(move |_, _, cx| {
                            repo_open.update(cx, |r, cx| r.open_file_diff(idx, cx));
                        })
                        .child(
                            div()
                                .w(px(20.0))
                                .h(px(20.0))
                                .rounded(px(4.0))
                                .flex_none()
                                .bg(badge_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(badge_fg)
                                .child(badge_txt),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.0))
                                .text_color(theme.foreground)
                                .child(f.path.clone()),
                        )
                        .child(
                            h_flex()
                                .flex_none()
                                .gap(px(6.0))
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.0))
                                .child(div().text_color(rgb(0x16A34A)).child(format!("+{}", f.additions)))
                                .child(div().text_color(rgb(0xEF4444)).child(format!("-{}", f.deletions))),
                        )
                })),
        )
        .into_any_element()
}

/// 本地更改 Diff 的按块/按行交互上下文
pub(crate) struct InteractiveDiffCtx<'a> {
    pub staged: bool,
    pub selected_lines: &'a HashSet<(usize, usize)>,
    pub repo: &'a Entity<RepoState>,
    pub overlay: &'a Entity<UiOverlayState>,
}

pub(crate) fn render_unified_diff(file: &DiffFile, cx: &App) -> AnyElement {
    render_unified_diff_impl(file, None, cx)
}

pub(crate) fn render_unified_diff_interactive(
    file: &DiffFile,
    interactive: InteractiveDiffCtx<'_>,
    cx: &App,
) -> AnyElement {
    render_unified_diff_impl(file, Some(interactive), cx)
}

fn render_hunk_header(
    hunk_idx: usize,
    header: String,
    file_path: &str,
    hunk_bg: Rgba,
    interactive: Option<&InteractiveDiffCtx<'_>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mut bar = h_flex()
        .w_full()
        .px(px(10.0))
        .py(px(3.0))
        .gap(px(8.0))
        .items_center()
        .justify_between()
        .bg(hunk_bg)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(theme.muted_foreground)
                .child(header),
        );

    if let Some(ctx) = interactive {
        let staged = ctx.staged;
        let repo_stage = ctx.repo.clone();
        let overlay_discard = ctx.overlay.clone();
        let path_for_discard = file_path.to_string();
        bar = bar.child(
            h_flex()
                .flex_none()
                .gap(px(4.0))
                .when(!staged, |row| {
                    row.child(
                        Button::new(("hunk-discard", hunk_idx))
                            .ghost()
                            .xsmall()
                            .label("丢弃块")
                            .on_click(move |_, _, cx| {
                                overlay_discard.update(cx, |o, cx| {
                                    o.open_confirm(
                                        ConfirmModalKind::DiscardHunk {
                                            hunk_idx,
                                            file_path: path_for_discard.clone(),
                                        },
                                        cx,
                                    );
                                });
                            }),
                    )
                })
                .child(
                    Button::new(("hunk-stage-toggle", hunk_idx))
                        .outline()
                        .xsmall()
                        .label(if staged { "取消暂存块" } else { "暂存块" })
                        .on_click(move |_, _, cx| {
                            if staged {
                                repo_stage.update(cx, |r, cx| r.run_unstage_hunk(hunk_idx, cx));
                            } else {
                                repo_stage.update(cx, |r, cx| r.run_stage_hunk(hunk_idx, cx));
                            }
                        }),
                ),
        );
    }

    bar.into_any_element()
}

fn render_unified_diff_impl(
    file: &DiffFile,
    interactive: Option<InteractiveDiffCtx<'_>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let is_dark = theme.is_dark();

    let add_bg = if is_dark {
        rgba(0x16653455)
    } else {
        rgba(0xDCFCE7FF)
    };
    let del_bg = if is_dark {
        rgba(0x991B1B55)
    } else {
        rgba(0xFEE2E2FF)
    };
    let sel_bg = if is_dark {
        rgba(0x1D4ED866)
    } else {
        rgba(0xBFDBFEFF)
    };
    let hunk_bg = if is_dark {
        rgba(0x1E3A5F66)
    } else {
        rgba(0xDBEAFEFF)
    };

    if file.hunks.is_empty() {
        return v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child("二进制文件或无文本差异")
            .into_any_element();
    }

    v_flex()
        .id("unified-diff-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .font_family(mono)
        .text_size(px(13.0))
        .children(file.hunks.iter().enumerate().map(|(hunk_idx, hunk)| {
            v_flex()
                .w_full()
                .child(render_hunk_header(
                    hunk_idx,
                    hunk.header.clone(),
                    &file.path,
                    hunk_bg,
                    interactive.as_ref(),
                    cx,
                ))
                .children(hunk.lines.iter().enumerate().map(|(line_idx, line)| {
                    let is_selectable = interactive.is_some() && matches!(line.origin, '+' | '-');
                    let is_selected = interactive
                        .as_ref()
                        .is_some_and(|ctx| ctx.selected_lines.contains(&(hunk_idx, line_idx)));
                    let bg = if is_selected {
                        Some(sel_bg)
                    } else {
                        match line.origin {
                            '+' => Some(add_bg),
                            '-' => Some(del_bg),
                            _ => None,
                        }
                    };
                    let old_no = line.old_lineno.map(|n| n.to_string()).unwrap_or_default();
                    let new_no = line.new_lineno.map(|n| n.to_string()).unwrap_or_default();
                    let repo_toggle = interactive.as_ref().map(|ctx| ctx.repo.clone());

                    h_flex()
                        .id(("unified-diff-line", hunk_idx * 100_000 + line_idx))
                        .w_full()
                        .px(px(6.0))
                        .py(px(1.0))
                        .when_some(bg, |el, color| el.bg(color))
                        .when(is_selected, |el| {
                            el.border_l_2().border_color(rgb(0x3B82F6))
                        })
                        .when(is_selectable, |el| {
                            el.cursor_pointer().on_click(move |_, _, cx| {
                                if let Some(repo) = &repo_toggle {
                                    repo.update(cx, |r, cx| {
                                        r.toggle_diff_line(hunk_idx, line_idx, cx)
                                    });
                                }
                            })
                        })
                        .when(interactive.is_some(), |el| {
                            el.child(
                                div()
                                    .w(px(18.0))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.0))
                                    .text_color(if is_selected {
                                        rgb(0x3B82F6).into()
                                    } else {
                                        theme.muted_foreground.opacity(0.45)
                                    })
                                    .child(if !is_selectable {
                                        ""
                                    } else if is_selected {
                                        "☑"
                                    } else {
                                        "☐"
                                    }),
                            )
                        })
                        .child(
                            div()
                                .w(px(44.0))
                                .flex_none()
                                .pr(px(6.0))
                                .text_right()
                                .text_color(theme.muted_foreground)
                                .child(old_no),
                        )
                        .child(
                            div()
                                .w(px(44.0))
                                .flex_none()
                                .pr(px(8.0))
                                .text_right()
                                .text_color(theme.muted_foreground)
                                .child(new_no),
                        )
                        .child(
                            div()
                                .w(px(16.0))
                                .flex_none()
                                .text_color(match line.origin {
                                    '+' => rgb(0x22C55E).into(),
                                    '-' => rgb(0xEF4444).into(),
                                    _ => theme.muted_foreground,
                                })
                                .child(line.origin.to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(theme.foreground)
                                .child(line.content.clone()),
                        )
                }))
        }))
        .into_any_element()
}

pub(crate) fn render_split_diff(file: &DiffFile, cx: &App) -> AnyElement {
    render_split_diff_impl(file, None, cx)
}

pub(crate) fn render_split_diff_interactive(
    file: &DiffFile,
    interactive: InteractiveDiffCtx<'_>,
    cx: &App,
) -> AnyElement {
    render_split_diff_impl(file, Some(interactive), cx)
}

fn render_split_diff_impl(
    file: &DiffFile,
    interactive: Option<InteractiveDiffCtx<'_>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let is_dark = theme.is_dark();

    let add_bg = if is_dark {
        rgba(0x16653455)
    } else {
        rgba(0xDCFCE7FF)
    };
    let del_bg = if is_dark {
        rgba(0x991B1B55)
    } else {
        rgba(0xFEE2E2FF)
    };
    let empty_bg = theme.secondary.opacity(0.4);
    let hunk_bg = if is_dark {
        rgba(0x1E3A5F66)
    } else {
        rgba(0xDBEAFEFF)
    };

    if file.hunks.is_empty() {
        return v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child("二进制文件或无文本差异")
            .into_any_element();
    }

    v_flex()
        .id("split-diff-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .font_family(mono)
        .text_size(px(13.0))
        .children(file.hunks.iter().enumerate().map(|(hunk_idx, hunk)| {
            let split_rows = build_split_rows(&hunk.lines);
            v_flex()
                .w_full()
                .child(render_hunk_header(
                    hunk_idx,
                    hunk.header.clone(),
                    &file.path,
                    hunk_bg,
                    interactive.as_ref(),
                    cx,
                ))
                .children(split_rows.into_iter().map(|row| {
                    let left_bg = match row.left {
                        Some(l) if l.origin == '-' => Some(del_bg),
                        None => Some(empty_bg.into()),
                        _ => None,
                    };
                    let right_bg = match row.right {
                        Some(r) if r.origin == '+' => Some(add_bg),
                        None => Some(empty_bg.into()),
                        _ => None,
                    };

                    h_flex()
                        .w_full()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
                                .py(px(1.0))
                                .border_r_1()
                                .border_color(theme.border)
                                .when_some(left_bg, |el, c| el.bg(c))
                                .child(
                                    div()
                                        .w(px(42.0))
                                        .flex_none()
                                        .pr(px(6.0))
                                        .text_right()
                                        .text_color(theme.muted_foreground)
                                        .child(
                                            row.left
                                                .and_then(|l| l.old_lineno)
                                                .map(|n| n.to_string())
                                                .unwrap_or_default(),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(theme.foreground)
                                        .child(
                                            row.left
                                                .map(|l| l.content.clone())
                                                .unwrap_or_default(),
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
                                .py(px(1.0))
                                .when_some(right_bg, |el, c| el.bg(c))
                                .child(
                                    div()
                                        .w(px(42.0))
                                        .flex_none()
                                        .pr(px(6.0))
                                        .text_right()
                                        .text_color(theme.muted_foreground)
                                        .child(
                                            row.right
                                                .and_then(|r| r.new_lineno)
                                                .map(|n| n.to_string())
                                                .unwrap_or_default(),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(theme.foreground)
                                        .child(
                                            row.right
                                                .map(|r| r.content.clone())
                                                .unwrap_or_default(),
                                        ),
                                ),
                        )
                }))
        }))
        .into_any_element()
}

enum FlatCommitTreeRow {
    Dir {
        name: String,
        rel_path: String,
        depth: usize,
        is_expanded: bool,
        is_loading: bool,
    },
    File {
        leaf_name: String,
        full_path: String,
        depth: usize,
    },
}

fn flatten_lazy_commit_tree(
    children_map: &BTreeMap<String, Vec<TreeDirEntry>>,
    expanded_dirs: &HashSet<String>,
    loading_dirs: &HashSet<String>,
    dir_path: &str,
    depth: usize,
    out: &mut Vec<FlatCommitTreeRow>,
) {
    let Some(entries) = children_map.get(dir_path) else {
        return;
    };
    for entry in entries {
        if entry.is_dir {
            let is_expanded = expanded_dirs.contains(&entry.path);
            let is_loading = loading_dirs.contains(&entry.path);
            out.push(FlatCommitTreeRow::Dir {
                name: entry.name.clone(),
                rel_path: entry.path.clone(),
                depth,
                is_expanded,
                is_loading,
            });
            if is_expanded {
                flatten_lazy_commit_tree(
                    children_map,
                    expanded_dirs,
                    loading_dirs,
                    &entry.path,
                    depth + 1,
                    out,
                );
            }
        } else {
            out.push(FlatCommitTreeRow::File {
                leaf_name: entry.name.clone(),
                full_path: entry.path.clone(),
                depth,
            });
        }
    }
}

fn format_byte_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[allow(clippy::too_many_arguments)]
fn render_file_tree_tab(
    children_map: &BTreeMap<String, Vec<TreeDirEntry>>,
    expanded_dirs: &HashSet<String>,
    loading_dirs: &HashSet<String>,
    selected_file: &Option<String>,
    preview: Option<&FilePreviewContent>,
    is_loading_tree: bool,
    is_loading_preview: bool,
    repo: &Entity<RepoState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let is_dark = theme.is_dark();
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

    let mut flat_rows = Vec::new();
    flatten_lazy_commit_tree(children_map, expanded_dirs, loading_dirs, "", 0, &mut flat_rows);

    h_flex()
        .size_full()
        .child(
            // 左侧提交文件树（按目录懒加载，仅渲染已展开层级）
            v_flex()
                .id("commit-tree-scroll")
                .w(px(280.0))
                .h_full()
                .flex_none()
                .overflow_y_scrollbar()
                .border_r_1()
                .border_color(theme.border)
                .p(px(6.0))
                .gap(px(1.0))
                .child(if is_loading_tree {
                    div()
                        .p(px(10.0))
                        .text_size(px(12.5))
                        .text_color(theme.muted_foreground)
                        .child("正在加载提交文件树...")
                        .into_any_element()
                } else if flat_rows.is_empty() {
                    div()
                        .p(px(10.0))
                        .text_size(px(12.5))
                        .text_color(theme.muted_foreground)
                        .child("该提交快照中没有文件")
                        .into_any_element()
                } else {
                    v_flex()
                        .gap(px(1.0))
                        .children(flat_rows.into_iter().enumerate().map(|(idx, row)| match row {
                            FlatCommitTreeRow::Dir {
                                name,
                                rel_path,
                                depth,
                                is_expanded,
                                is_loading,
                            } => {
                                let indent = px((depth as f32) * 14.0 + 4.0);
                                let dir_key = rel_path.clone();
                                let repo_toggle = repo.clone();
                                h_flex()
                                    .id(("commit-tree-dir", idx))
                                    .w_full()
                                    .pl(indent)
                                    .pr(px(6.0))
                                    .py(px(3.5))
                                    .gap(px(5.0))
                                    .rounded(px(4.0))
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|h| h.bg(theme.secondary))
                                    .on_click(move |_, _, cx| {
                                        repo_toggle.update(cx, |r, cx| {
                                            r.toggle_tree_dir(dir_key.clone(), cx);
                                        });
                                    })
                                    .child(
                                        Icon::new(if is_expanded {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .size(px(12.0))
                                        .text_color(theme.muted_foreground),
                                    )
                                    .child(
                                        Icon::new(if is_expanded {
                                            IconName::FolderOpen
                                        } else {
                                            IconName::Folder
                                        })
                                        .size(px(13.5))
                                        .text_color(folder_color),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .text_color(theme.foreground)
                                            .child(name),
                                    )
                                    .when(is_loading, |row| {
                                        row.child(
                                            div()
                                                .flex_none()
                                                .text_size(px(11.0))
                                                .text_color(theme.muted_foreground)
                                                .child("加载中..."),
                                        )
                                    })
                                    .into_any_element()
                            }
                            FlatCommitTreeRow::File {
                                leaf_name,
                                full_path,
                                depth,
                            } => {
                                let indent = px((depth as f32) * 14.0 + 20.0);
                                let is_sel = selected_file.as_deref() == Some(full_path.as_str());
                                let repo_sel = repo.clone();
                                h_flex()
                                    .id(("commit-tree-file", idx))
                                    .w_full()
                                    .pl(indent)
                                    .pr(px(6.0))
                                    .py(px(3.5))
                                    .gap(px(5.0))
                                    .rounded(px(4.0))
                                    .items_center()
                                    .cursor_pointer()
                                    .when(is_sel, |el| el.bg(active_bg))
                                    .when(!is_sel, |el| {
                                        el.hover(|h| h.bg(theme.secondary.opacity(0.7)))
                                    })
                                    .on_click(move |_, _, cx| {
                                        repo_sel.update(cx, |r, cx| {
                                            r.select_tree_file(full_path.clone(), cx);
                                        });
                                    })
                                    .child(
                                        Icon::new(IconName::File)
                                            .size(px(12.5))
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
                                    .into_any_element()
                            }
                        }))
                        .into_any_element()
                }),
        )
        .child(
            // 右侧文件内容预览
            v_flex()
                .flex_1()
                .h_full()
                .min_w_0()
                .child(match preview {
                    Some(p) => {
                        let path_copy = p.path.clone();
                        let repo_copy = repo.clone();
                        let size_text = format_byte_size(p.size);
                        v_flex()
                            .size_full()
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .border_b_1()
                                    .border_color(theme.border)
                                    .bg(theme.title_bar)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(px(12.0))
                                            .text_color(theme.foreground)
                                            .child(p.path.clone()),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_none()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(theme.muted_foreground)
                                                    .child(if p.truncated {
                                                        format!("{size_text}（已截断预览前 256 KB）")
                                                    } else {
                                                        size_text
                                                    }),
                                            )
                                            .child(
                                                Button::new("tree-copy-path")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("复制路径")
                                                    .on_click(move |_, _, cx| {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                path_copy.clone(),
                                                            ),
                                                        );
                                                        repo_copy.update(cx, |r, cx| {
                                                            r.show_feedback(
                                                                StatusBannerKind::Success,
                                                                format!("✓ 已复制路径：{path_copy}"),
                                                                cx,
                                                            );
                                                        });
                                                    }),
                                            ),
                                    ),
                            )
                            .child(if p.is_binary {
                                v_flex()
                                    .flex_1()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("二进制文件（{}），暂不支持文本预览", format_byte_size(p.size)))
                                    .into_any_element()
                            } else {
                                let text = p.content.as_deref().unwrap_or("");
                                let lines: Vec<(usize, String)> = text
                                    .lines()
                                    .take(3000)
                                    .enumerate()
                                    .map(|(i, l)| (i + 1, l.to_string()))
                                    .collect();
                                v_flex()
                                    .id("commit-tree-preview-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scrollbar()
                                    .font_family(theme.mono_font_family.clone())
                                    .text_size(px(12.5))
                                    .py(px(6.0))
                                    .children(lines.into_iter().map(|(lineno, content)| {
                                        h_flex()
                                            .w_full()
                                            .px(px(8.0))
                                            .py(px(1.0))
                                            .child(
                                                div()
                                                    .w(px(48.0))
                                                    .flex_none()
                                                    .pr(px(10.0))
                                                    .text_right()
                                                    .text_color(theme.muted_foreground)
                                                    .child(lineno.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_color(theme.foreground)
                                                    .child(content),
                                            )
                                    }))
                                    .into_any_element()
                            })
                            .into_any_element()
                    }
                    None => v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(if is_loading_preview {
                            "正在读取文件内容..."
                        } else {
                            "点击左侧文件树中的任意文件即可预览该提交时的完整内容"
                        })
                        .into_any_element(),
                }),
        )
        .into_any_element()
}

pub fn render_diff_view(repo: &Entity<RepoState>, cx: &App) -> impl IntoElement {
    let state = repo.read(cx);
    let detail_tab = state.detail_tab;
    let diff_mode = state.diff_mode;
    let is_loading_diff = state.is_loading_diff;
    let selected_file_idx = state.selected_file_index;
    let detail = state.selected_diff.clone();
    let refs = state.selected_commit_refs();
    let tree_children = state.commit_tree_children.clone();
    let expanded_tree_dirs = state.expanded_tree_dirs.clone();
    let loading_tree_dirs = state.loading_tree_dirs.clone();
    let selected_tree_file = state.selected_tree_file.clone();
    let selected_tree_preview = state.selected_tree_preview.clone();
    let is_loading_tree = state.is_loading_tree;
    let is_loading_tree_preview = state.is_loading_tree_preview;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let repo_tab_details = repo.clone();
    let repo_tab_changes = repo.clone();
    let repo_tab_tree = repo.clone();
    let repo_unified = repo.clone();
    let repo_split = repo.clone();

    v_flex()
        .id("tine-diff-view")
        .size_full()
        .bg(theme.background)
        .child(
            // 底部面板标签栏：提交详情 | 文件变更 | 文件树  +  Unified / Side-by-Side 切换
            h_flex()
                .w_full()
                .h(px(36.0))
                .px(px(12.0))
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .child(
                    h_flex()
                        .h_full()
                        .gap(px(16.0))
                        .items_center()
                        .child(
                            div()
                                .id("tab-commit-details")
                                .h_full()
                                .flex()
                                .items_center()
                                .px(px(4.0))
                                .text_size(px(13.0))
                                .cursor_pointer()
                                .when(detail_tab == DetailTab::Details, |el| {
                                    el.font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0x2563EB))
                                        .border_b_2()
                                        .border_color(rgb(0x2563EB))
                                })
                                .when(detail_tab != DetailTab::Details, |el| {
                                    el.text_color(theme.muted_foreground)
                                        .hover(|h| h.text_color(theme.foreground))
                                })
                                .on_click(move |_, _, cx| {
                                    repo_tab_details
                                        .update(cx, |r, cx| r.set_detail_tab(DetailTab::Details, cx));
                                })
                                .child("提交详情"),
                        )
                        .child(
                            div()
                                .id("tab-commit-changes")
                                .h_full()
                                .flex()
                                .items_center()
                                .px(px(4.0))
                                .text_size(px(13.0))
                                .cursor_pointer()
                                .when(detail_tab == DetailTab::Changes, |el| {
                                    el.font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0x2563EB))
                                        .border_b_2()
                                        .border_color(rgb(0x2563EB))
                                })
                                .when(detail_tab != DetailTab::Changes, |el| {
                                    el.text_color(theme.muted_foreground)
                                        .hover(|h| h.text_color(theme.foreground))
                                })
                                .on_click(move |_, _, cx| {
                                    repo_tab_changes
                                        .update(cx, |r, cx| r.set_detail_tab(DetailTab::Changes, cx));
                                })
                                .child(match &detail {
                                    Some(d) => format!("文件变更 ({})", d.files.len()),
                                    None => "文件变更".to_string(),
                                }),
                        )
                        .child(
                            div()
                                .id("tab-commit-file-tree")
                                .h_full()
                                .flex()
                                .items_center()
                                .px(px(4.0))
                                .text_size(px(13.0))
                                .cursor_pointer()
                                .when(detail_tab == DetailTab::FileTree, |el| {
                                    el.font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0x2563EB))
                                        .border_b_2()
                                        .border_color(rgb(0x2563EB))
                                })
                                .when(detail_tab != DetailTab::FileTree, |el| {
                                    el.text_color(theme.muted_foreground)
                                        .hover(|h| h.text_color(theme.foreground))
                                })
                                .on_click(move |_, _, cx| {
                                    repo_tab_tree
                                        .update(cx, |r, cx| r.set_detail_tab(DetailTab::FileTree, cx));
                                })
                                .child("文件树"),
                        ),
                )
                .when(detail_tab == DetailTab::Changes, |bar| {
                    bar.child(
                        h_flex()
                            .flex_none()
                            .gap(px(4.0))
                            .child(
                                Button::new("diff-mode-unified")
                                    .xsmall()
                                    .with_variant(if diff_mode == DiffViewMode::Unified {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label("合并视图")
                                    .on_click(move |_, _, cx| {
                                        repo_unified.update(cx, |r, cx| {
                                            r.set_diff_mode(DiffViewMode::Unified, cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("diff-mode-split")
                                    .xsmall()
                                    .with_variant(if diff_mode == DiffViewMode::SideBySide {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label("分栏视图")
                                    .on_click(move |_, _, cx| {
                                        repo_split.update(cx, |r, cx| {
                                            r.set_diff_mode(DiffViewMode::SideBySide, cx);
                                        });
                                    }),
                            ),
                    )
                }),
        )
        .child(div().flex_1().w_full().min_h_0().child(match &detail {
            None => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(if is_loading_diff {
                    "正在加载提交详情与 Diff…"
                } else {
                    "选中上方任意提交查看详情与代码变更"
                })
                .into_any_element(),
            Some(d) => match detail_tab {
                DetailTab::Details => render_details_tab(d, &refs, repo, cx),
                DetailTab::Changes => h_flex()
                    .size_full()
                    .child(
                        v_flex()
                            .id("diff-file-list")
                            .w(px(270.0))
                            .h_full()
                            .flex_none()
                            .overflow_y_scrollbar()
                            .border_r_1()
                            .border_color(theme.border)
                            .p(px(8.0))
                            .gap(px(3.0))
                            .children(d.files.iter().enumerate().map(|(idx, f)| {
                                let (badge_txt, badge_bg, badge_fg) =
                                    file_kind_badge(f.kind, is_dark);
                                let is_active = idx == selected_file_idx;
                                let repo_file = repo.clone();
                                h_flex()
                                    .id(("diff-file-item", idx))
                                    .w_full()
                                    .px(px(6.0))
                                    .py(px(5.0))
                                    .gap(px(6.0))
                                    .rounded(px(5.0))
                                    .items_center()
                                    .cursor_pointer()
                                    .when(is_active, |row| {
                                        row.bg(theme.secondary).text_color(theme.foreground)
                                    })
                                    .when(!is_active, |row| {
                                        row.text_color(theme.foreground)
                                            .hover(|h| h.bg(theme.secondary.opacity(0.6)))
                                    })
                                    .on_click(move |_, _, cx| {
                                        repo_file.update(cx, |r, cx| r.select_file(idx, cx));
                                    })
                                    .child(
                                        div()
                                            .w(px(18.0))
                                            .h(px(18.0))
                                            .rounded(px(4.0))
                                            .flex_none()
                                            .bg(badge_bg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(badge_fg)
                                            .child(badge_txt),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.0))
                                            .child(f.path.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(px(11.5))
                                            .text_color(theme.muted_foreground)
                                            .child(format!("+{} -{}", f.additions, f.deletions)),
                                    )
                            })),
                    )
                    .child(div().flex_1().h_full().min_w_0().child(
                        match d.files.get(selected_file_idx) {
                            Some(file) => {
                                let path_copy = file.path.clone();
                                let path_reveal = file.path.clone();
                                let repo_copy = repo.clone();
                                let repo_reveal = repo.clone();
                                v_flex()
                                    .size_full()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(32.0))
                                            .px(px(12.0))
                                            .gap(px(8.0))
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
                                                    .text_size(px(12.0))
                                                    .text_color(theme.foreground)
                                                    .child(file.path.clone()),
                                            )
                                            .child(
                                                h_flex()
                                                    .flex_none()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        h_flex()
                                                            .gap(px(5.0))
                                                            .font_family(theme.mono_font_family.clone())
                                                            .text_size(px(11.5))
                                                            .child(
                                                                div()
                                                                    .text_color(rgb(0x16A34A))
                                                                    .child(format!("+{}", file.additions)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_color(rgb(0xEF4444))
                                                                    .child(format!("-{}", file.deletions)),
                                                            ),
                                                    )
                                                    .child(
                                                        Button::new("diff-file-copy-path")
                                                            .ghost()
                                                            .xsmall()
                                                            .label("复制路径")
                                                            .on_click(move |_, _, cx| {
                                                                cx.write_to_clipboard(
                                                                    ClipboardItem::new_string(
                                                                        path_copy.clone(),
                                                                    ),
                                                                );
                                                                repo_copy.update(cx, |r, cx| {
                                                                    r.show_feedback(
                                                                        StatusBannerKind::Success,
                                                                        format!("✓ 已复制路径：{path_copy}"),
                                                                        cx,
                                                                    );
                                                                });
                                                            }),
                                                    )
                                                    .child(
                                                        Button::new("diff-file-reveal")
                                                            .ghost()
                                                            .xsmall()
                                                            .label("在资源管理器中显示")
                                                            .on_click(move |_, _, cx| {
                                                                repo_reveal.update(cx, |r, cx| {
                                                                    r.run_reveal_in_explorer(
                                                                        path_reveal.clone(),
                                                                        cx,
                                                                    );
                                                                });
                                                            }),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div().flex_1().w_full().min_h_0().child(match diff_mode {
                                            DiffViewMode::Unified => render_unified_diff(file, cx),
                                            DiffViewMode::SideBySide => render_split_diff(file, cx),
                                        }),
                                    )
                                    .into_any_element()
                            }
                            None => v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("本次提交没有文件变更")
                                .into_any_element(),
                        },
                    ))
                    .into_any_element(),
                DetailTab::FileTree => render_file_tree_tab(
                    &tree_children,
                    &expanded_tree_dirs,
                    &loading_tree_dirs,
                    &selected_tree_file,
                    selected_tree_preview.as_ref(),
                    is_loading_tree,
                    is_loading_tree_preview,
                    repo,
                    cx,
                ),
            },
        }))
}
