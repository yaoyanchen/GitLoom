use chrono::{DateTime, Local};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{CommitDetail, DiffFile, DiffLine, DiffViewMode, FileChangeKind, RefBadge};
use crate::state::repo_state::{DetailTab, RepoState, StatusBannerKind};
use crate::ui::avatar::render_author_avatar;
use crate::ui::commit_graph::render_ref_badge;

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
    let repo_for_copy = repo.clone();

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
            // 完整提交信息（标题加粗 + 多行正文）
            v_flex()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(title),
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
                    div()
                        .pb(px(4.0))
                        .text_size(px(12.5))
                        .text_color(theme.muted_foreground)
                        .child(format!("变更文件 ({}) — 点击查看代码 Diff", detail.files.len())),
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

pub(crate) fn render_unified_diff(file: &DiffFile, cx: &App) -> AnyElement {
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
        .children(file.hunks.iter().map(|hunk| {
            v_flex()
                .w_full()
                .child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(3.0))
                        .bg(hunk_bg)
                        .text_color(theme.muted_foreground)
                        .child(hunk.header.clone()),
                )
                .children(hunk.lines.iter().map(|line| {
                    let bg = match line.origin {
                        '+' => Some(add_bg),
                        '-' => Some(del_bg),
                        _ => None,
                    };
                    let old_no = line.old_lineno.map(|n| n.to_string()).unwrap_or_default();
                    let new_no = line.new_lineno.map(|n| n.to_string()).unwrap_or_default();

                    h_flex()
                        .w_full()
                        .px(px(6.0))
                        .py(px(1.0))
                        .when_some(bg, |el, color| el.bg(color))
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
        .children(file.hunks.iter().map(|hunk| {
            let split_rows = build_split_rows(&hunk.lines);
            v_flex()
                .w_full()
                .child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(3.0))
                        .bg(hunk_bg)
                        .text_color(theme.muted_foreground)
                        .child(hunk.header.clone()),
                )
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

pub fn render_diff_view(repo: &Entity<RepoState>, cx: &App) -> impl IntoElement {
    let state = repo.read(cx);
    let detail_tab = state.detail_tab;
    let diff_mode = state.diff_mode;
    let is_loading_diff = state.is_loading_diff;
    let selected_file_idx = state.selected_file_index;
    let detail = state.selected_diff.clone();
    let refs = state.selected_commit_refs();
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let repo_tab_details = repo.clone();
    let repo_tab_changes = repo.clone();
    let repo_unified = repo.clone();
    let repo_split = repo.clone();

    v_flex()
        .id("tine-diff-view")
        .size_full()
        .bg(theme.background)
        .child(
            // 底部面板标签栏：提交详情 | 文件变更  +  Unified / Side-by-Side 切换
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
                            Some(file) => match diff_mode {
                                DiffViewMode::Unified => render_unified_diff(file, cx),
                                DiffViewMode::SideBySide => render_split_diff(file, cx),
                            },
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
            },
        }))
}
