use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{DiffViewMode, FileChangeKind, FileInspectorMode};
use crate::i18n::{fmt1, fmt3, s};
use crate::state::repo_state::{RepoState, StatusBannerKind};
use crate::ui::diff_view::{
    DiffRenderOptions, render_diff_controls, render_image_diff, render_split_diff_with_options,
    render_unified_diff_with_options,
};

fn status_badge_style(kind: FileChangeKind, is_dark: bool) -> (&'static str, Hsla, Hsla) {
    let fg: Hsla = rgb(0xFFFFFF).into();
    match kind {
        FileChangeKind::Added | FileChangeKind::Untracked => (
            "+",
            if is_dark {
                rgb(0x16A34A).into()
            } else {
                rgb(0x22C55E).into()
            },
            fg,
        ),
        FileChangeKind::Modified => (
            "M",
            if is_dark {
                rgb(0xD97706).into()
            } else {
                rgb(0xEAB308).into()
            },
            fg,
        ),
        FileChangeKind::Deleted => ("D", rgb(0xEF4444).into(), fg),
        FileChangeKind::Renamed => ("R", rgb(0x2563EB).into(), fg),
        FileChangeKind::Conflicted => ("!", rgb(0xDC2626).into(), fg),
    }
}

/// 渲染「双提交 / 双分支差异对比」主视图
pub fn render_compare_view(
    repo: &Entity<RepoState>,
    diff_search_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let detail = state.compare_detail.clone();
    let is_loading = state.is_loading_compare;
    let is_loading_file = state.is_loading_compare_file_diff;
    let selected_idx = state.selected_compare_file_index;
    let files_scroll_handle = state.compare_files_scroll_handle.clone();
    let diff_mode = state.diff_mode;
    let diff_wrap = state.diff_wrap_lines;
    let diff_search_q = state.diff_search_query.clone();
    let image_mode = state.image_diff_mode;
    let active_file = detail.as_ref().and_then(|d| d.files.get(selected_idx));
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let repo_back = repo.clone();
    let repo_swap = repo.clone();

    v_flex()
        .id("tine-compare-view")
        .size_full()
        .bg(theme.background)
        .child(
            // 顶部对比头部栏：返回 + Base → Target + 交换方向 + Diff 控制栏
            h_flex()
                .w_full()
                .h(px(32.0))
                .px(px(10.0))
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("compare-back")
                                .outline()
                                .xsmall()
                                .label(s().common_back)
                                .on_click(move |_, _, cx| {
                                    repo_back.update(cx, |r, cx| r.close_compare(cx));
                                }),
                        )
                        .when_some(detail.as_ref(), |bar, d| {
                            bar.child(
                                h_flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(theme.secondary)
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(px(12.0))
                                            .text_color(theme.foreground)
                                            .child(d.base.label.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.muted_foreground)
                                            .child("→"),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(if is_dark {
                                                rgba(0x1E3A8A66)
                                            } else {
                                                rgba(0xDBEAFEFF)
                                            })
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(px(12.0))
                                            .text_color(if is_dark {
                                                rgb(0x93C5FD)
                                            } else {
                                                rgb(0x1D4ED8)
                                            })
                                            .child(d.head.label.clone()),
                                    )
                                    .child(
                                        Button::new("compare-swap")
                                            .ghost()
                                            .xsmall()
                                            .label(s().compare_swap)
                                            .on_click(move |_, _, cx| {
                                                repo_swap.update(cx, |r, cx| {
                                                    r.swap_compare_direction(cx);
                                                });
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_family(theme.mono_font_family.clone())
                                            .text_color(theme.muted_foreground)
                                            .child(fmt3(
                                                s().compare_stats_fmt,
                                                d.files.len(),
                                                d.total_additions,
                                                d.total_deletions,
                                            )),
                                    ),
                            )
                        }),
                )
                .child(render_diff_controls(
                    "compare",
                    repo,
                    diff_search_input,
                    active_file,
                    cx,
                )),
        )
        .child(div().flex_1().min_h_0().w_full().child(if is_loading {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(theme.muted_foreground)
                .child(s().compare_computing)
                .into_any_element()
        } else if let Some(d) = detail.as_ref() {
            if d.files.is_empty() {
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.0))
                    .text_color(theme.muted_foreground)
                    .child(s().compare_no_diff)
                    .into_any_element()
            } else {
                let detail_list = d.clone();
                let file_count = d.files.len();
                let repo_list = repo.clone();
                h_flex()
                    .size_full()
                    .child(
                        // 左侧变更文件列表（虚拟化滚动，支持数千变更文件流畅滚动）
                        div()
                            .relative()
                            .w(px(280.0))
                            .h_full()
                            .flex_none()
                            .border_r_1()
                            .border_color(theme.border)
                            .bg(theme.sidebar)
                            .p(px(6.0))
                            .child(
                                uniform_list(
                                    "compare-files-uniform-list",
                                    file_count,
                                    move |range, _window, cx| {
                                        let theme = cx.theme();
                                        let is_dark = theme.is_dark();
                                        range
                                            .map(|idx| {
                                                let f = &detail_list.files[idx];
                                                let is_active = idx == selected_idx;
                                                let (badge_txt, badge_bg, badge_fg) =
                                                    status_badge_style(f.kind, is_dark);
                                                let repo_sel = repo_list.clone();
                                                h_flex()
                                                    .id(("compare-file-row", idx))
                                                    .w_full()
                                                    .h(px(26.0))
                                                    .px(px(6.0))
                                                    .rounded(px(4.0))
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .cursor_pointer()
                                                    .when(is_active, |r| {
                                                        r.bg(if is_dark {
                                                            rgba(0x1E3A8A66)
                                                        } else {
                                                            rgba(0xDBEAFEFF)
                                                        })
                                                        .font_weight(FontWeight::MEDIUM)
                                                    })
                                                    .when(!is_active, |r| {
                                                        r.hover(|h| {
                                                            h.bg(theme.secondary.opacity(0.6))
                                                        })
                                                    })
                                                    .on_click(move |_, _, cx| {
                                                        repo_sel.update(cx, |r, cx| {
                                                            r.select_compare_file(idx, cx)
                                                        });
                                                    })
                                                    .child(
                                                        div()
                                                            .w(px(15.0))
                                                            .h(px(15.0))
                                                            .rounded(px(3.0))
                                                            .flex_none()
                                                            .bg(badge_bg)
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_size(px(10.0))
                                                            .line_height(px(10.0))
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
                                                        div()
                                                            .flex_none()
                                                            .font_family(
                                                                theme.mono_font_family.clone(),
                                                            )
                                                            .text_size(px(11.0))
                                                            .text_color(theme.muted_foreground)
                                                            .child(format!(
                                                                "+{} -{}",
                                                                f.additions, f.deletions
                                                            )),
                                                    )
                                            })
                                            .collect()
                                    },
                                )
                                .size_full()
                                .track_scroll(&files_scroll_handle),
                            )
                            .child(
                                Scrollbar::vertical(&files_scroll_handle)
                                    .mode(ScrollbarMode::Always),
                            ),
                    )
                    .child(div().flex_1().h_full().min_w_0().child(
                        match d.files.get(selected_idx) {
                            Some(file) => {
                                let path_copy = file.path.clone();
                                let path_hist = file.path.clone();
                                let path_blame = file.path.clone();
                                let head_oid_blame = Some(d.head.oid.clone());
                                let repo_copy = repo.clone();
                                let repo_hist = repo.clone();
                                let repo_blame = repo.clone();
                                let (diff_search_active_idx, diff_scroll_handle) = {
                                    let s = repo.read(cx);
                                    (s.diff_search_active_index, s.diff_scroll_handle.clone())
                                };
                                let diff_opts = DiffRenderOptions {
                                    wrap_lines: diff_wrap,
                                    search_query: &diff_search_q,
                                    active_search_hit: (!diff_search_q.trim().is_empty())
                                        .then_some(diff_search_active_idx),
                                    scroll_handle: Some(&diff_scroll_handle),
                                    image_mode,
                                    repo: Some(repo),
                                };
                                v_flex()
                                    .size_full()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(28.0))
                                            .px(px(10.0))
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
                                                    .child(file.path.clone()),
                                            )
                                            .child(
                                                h_flex()
                                                    .flex_none()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(
                                                        Button::new("compare-file-history")
                                                            .ghost()
                                                            .xsmall()
                                                            .label(s().common_history)
                                                            .on_click(move |_, _, cx| {
                                                                repo_hist.update(cx, |r, cx| {
                                                                    r.open_file_inspector(
                                                                        path_hist.clone(),
                                                                        None,
                                                                        FileInspectorMode::History,
                                                                        cx,
                                                                    );
                                                                });
                                                            }),
                                                    )
                                                    .child(
                                                        Button::new("compare-file-blame")
                                                            .ghost()
                                                            .xsmall()
                                                            .label("Blame")
                                                            .on_click(move |_, _, cx| {
                                                                repo_blame.update(cx, |r, cx| {
                                                                    r.open_file_inspector(
                                                                        path_blame.clone(),
                                                                        head_oid_blame.clone(),
                                                                        FileInspectorMode::Blame,
                                                                        cx,
                                                                    );
                                                                });
                                                            }),
                                                    )
                                                    .child(
                                                        Button::new("compare-file-copy")
                                                            .ghost()
                                                            .xsmall()
                                                            .label(s().common_copy_path)
                                                            .on_click(move |_, _, cx| {
                                                                cx.write_to_clipboard(
                                                                    ClipboardItem::new_string(
                                                                        path_copy.clone(),
                                                                    ),
                                                                );
                                                                repo_copy.update(cx, |r, cx| {
                                                                    r.show_feedback(
                                                                        StatusBannerKind::Success,
                                                                        fmt1(s().feedback_copied_path_fmt, &path_copy),
                                                                        cx,
                                                                    );
                                                                });
                                                            }),
                                                    ),
                                            ),
                                    )
                                    .child(div().flex_1().min_h_0().w_full().child(
                                        if !file.hunks_loaded {
                                            let repo_retry = repo.clone();
                                            let mut pane = v_flex()
                                                .size_full()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(8.0))
                                                .text_size(px(12.5))
                                                .text_color(theme.muted_foreground);
                                            if is_loading_file {
                                                pane = pane.child(s().compare_loading_file_diff);
                                            } else {
                                                pane = pane
                                                    .child(s().compare_file_diff_not_loaded)
                                                    .child(
                                                        Button::new("compare-file-diff-retry")
                                                            .outline()
                                                            .label(s().compare_load_diff)
                                                            .on_click(move |_, _, cx| {
                                                                repo_retry.update(cx, |r, cx| {
                                                                    r.ensure_selected_compare_file_loaded(cx);
                                                                    cx.notify();
                                                                });
                                                            }),
                                                    );
                                            }
                                            pane.into_any_element()
                                        } else if let Some(img_diff) = &file.image_diff {
                                            render_image_diff(img_diff, image_mode, Some(repo), cx)
                                        } else {
                                            match diff_mode {
                                                DiffViewMode::Unified => {
                                                    render_unified_diff_with_options(
                                                        file, diff_opts, cx,
                                                    )
                                                }
                                                DiffViewMode::SideBySide => {
                                                    render_split_diff_with_options(
                                                        file, diff_opts, cx,
                                                    )
                                                }
                                            }
                                        },
                                    ))
                                    .into_any_element()
                            }
                            None => div().into_any_element(),
                        },
                    ))
                    .into_any_element()
            }
        } else {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(theme.muted_foreground)
                .child(s().compare_empty_hint)
                .into_any_element()
        }))
}
