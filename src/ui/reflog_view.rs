use std::sync::Arc;

use chrono::{DateTime, Local};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::{fmt1, s};
use crate::state::repo_state::RepoState;
use crate::ui::context_menu::{ConfirmModalKind, InputModalKind, UiOverlayState};

fn format_time(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%Y-%m-%d %H:%M").to_string()
        })
        .unwrap_or_default()
}

fn action_badge_colors(action: &str, is_dark: bool) -> (Hsla, Hsla) {
    let lower = action.to_lowercase();
    if lower.starts_with("commit") {
        if is_dark {
            (rgba(0x14532D88).into(), rgb(0x86EFAC).into())
        } else {
            (rgba(0xDCFCE7FF).into(), rgb(0x15803D).into())
        }
    } else if lower.starts_with("checkout") {
        if is_dark {
            (rgba(0x1E3A8A88).into(), rgb(0x93C5FD).into())
        } else {
            (rgba(0xDBEAFEFF).into(), rgb(0x1D4ED8).into())
        }
    } else if lower.starts_with("reset") {
        if is_dark {
            (rgba(0x7F1D1D88).into(), rgb(0xFCA5A5).into())
        } else {
            (rgba(0xFEE2E2FF).into(), rgb(0xB91C1C).into())
        }
    } else if lower.starts_with("rebase") {
        if is_dark {
            (rgba(0x581C8788).into(), rgb(0xE9D5FF).into())
        } else {
            (rgba(0xF3E8FFFF).into(), rgb(0x7E22CE).into())
        }
    } else if lower.starts_with("merge") || lower.starts_with("pull") {
        if is_dark {
            (rgba(0x78350F88).into(), rgb(0xFDE68A).into())
        } else {
            (rgba(0xFEF3C7FF).into(), rgb(0xB45309).into())
        }
    } else if is_dark {
        (rgba(0x33415588).into(), rgb(0xCBD5E1).into())
    } else {
        (rgba(0xF1F5F9FF).into(), rgb(0x475569).into())
    }
}

/// 渲染「Reflog（HEAD 移动记录）」主视图，支持一键跳转、基于历史点新建恢复分支或重置
pub fn render_reflog_view(
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    modal_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let entries = Arc::new(state.reflog_entries.clone());
    let selected_idx = state.selected_reflog_index;
    let is_loading = state.is_loading_reflog;
    let reflog_scroll_handle = state.reflog_scroll_handle.clone();
    let theme = cx.theme();

    let repo_refresh = repo.clone();
    let selected_entry = selected_idx.and_then(|i| entries.get(i)).cloned();

    v_flex()
        .id("tine-reflog-view")
        .size_full()
        .bg(theme.background)
        .child(
            // 顶部标题与操作栏
            h_flex()
                .w_full()
                .h(px(34.0))
                .px(px(12.0))
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(fmt1(s().reflog_title_fmt, entries.len())),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(theme.muted_foreground)
                                .child(s().reflog_subtitle),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .when_some(selected_entry.clone(), |bar, entry| {
                            let oid_jump = entry.oid.clone();
                            let oid_branch = entry.oid.clone();
                            let label_branch = format!("{} ({})", entry.selector, entry.short_oid);
                            let oid_reset_mixed = entry.oid.clone();
                            let oid_reset_confirm = entry.oid.clone();
                            let short_confirm = entry.short_oid.clone();
                            let selector_confirm = entry.selector.clone();
                            let repo_jump = repo.clone();
                            let repo_mixed = repo.clone();
                            let ov_branch = overlay.clone();
                            let mi_branch = modal_input.clone();
                            let ov_reset = overlay.clone();
                            bar.child(
                                Button::new("reflog-jump-commit")
                                    .outline()
                                    .xsmall()
                                    .label(s().reflog_view_commit)
                                    .on_click(move |_, _, cx| {
                                        repo_jump.update(cx, |r, cx| {
                                            r.jump_to_oid(oid_jump.clone(), cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("reflog-new-branch")
                                    .primary()
                                    .xsmall()
                                    .label(s().reflog_new_branch_here)
                                    .on_click(move |_, window, cx| {
                                        ov_branch.update(cx, |o, cx| {
                                            o.open_modal(
                                                InputModalKind::NewBranch {
                                                    start_point: Some(oid_branch.clone()),
                                                    base_label: label_branch.clone(),
                                                },
                                                "",
                                                &mi_branch,
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .child(
                                Button::new("reflog-reset-mixed")
                                    .outline()
                                    .xsmall()
                                    .label(s().reflog_reset_mixed)
                                    .on_click(move |_, _, cx| {
                                        repo_mixed.update(cx, |r, cx| {
                                            r.run_reset_to_commit(
                                                oid_reset_mixed.clone(),
                                                "mixed",
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .child(
                                Button::new("reflog-reset-confirm")
                                    .danger()
                                    .xsmall()
                                    .label(fmt1(s().reflog_reset_to_fmt, &short_confirm))
                                    .on_click(move |_, _, cx| {
                                        ov_reset.update(cx, |o, cx| {
                                            o.open_confirm(
                                                ConfirmModalKind::ResetCommit {
                                                    oid: oid_reset_confirm.clone(),
                                                    short_oid: short_confirm.clone(),
                                                    branch_label: selector_confirm.clone(),
                                                },
                                                cx,
                                            );
                                        });
                                    }),
                            )
                        })
                        .child(
                            Button::new("reflog-refresh")
                                .ghost()
                                .xsmall()
                                .label(s().toolbar_refresh)
                                .on_click(move |_, _, cx| {
                                    repo_refresh.update(cx, |r, cx| r.load_reflog(cx));
                                }),
                        ),
                ),
        )
        .child(
            // 表头
            h_flex()
                .w_full()
                .h(px(26.0))
                .px(px(12.0))
                .items_center()
                .gap(px(10.0))
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.title_bar)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.muted_foreground)
                .child(div().w(px(76.0)).flex_none().child(s().reflog_col_index))
                .child(div().w(px(66.0)).flex_none().child(s().reflog_col_commit))
                .child(div().w(px(96.0)).flex_none().child(s().reflog_col_action))
                .child(div().flex_1().min_w_0().child(s().reflog_col_message))
                .child(div().w(px(110.0)).flex_none().child(s().reflog_col_actor))
                .child(div().w(px(125.0)).flex_none().text_right().child(s().reflog_col_time)),
        )
        .child(if is_loading {
            div()
                .flex_1()
                .p(px(20.0))
                .text_size(px(12.5))
                .text_color(theme.muted_foreground)
                .child(s().reflog_loading)
                .into_any_element()
        } else if entries.is_empty() {
            div()
                .flex_1()
                .p(px(20.0))
                .text_size(px(12.5))
                .text_color(theme.muted_foreground)
                .child(s().reflog_empty)
                .into_any_element()
        } else {
            let entries_v = entries.clone();
            let entry_count = entries.len();
            let repo_v = repo.clone();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    uniform_list(
                        "reflog-uniform-list",
                        entry_count,
                        move |range, _window, cx| {
                            let theme = cx.theme();
                            let is_dark = theme.is_dark();
                            range
                                .map(|idx| {
                                    let entry = &entries_v[idx];
                                    let is_sel = selected_idx == Some(idx);
                                    let (act_bg, act_fg) =
                                        action_badge_colors(&entry.action, is_dark);
                                    let repo_sel = repo_v.clone();
                                    let repo_dbl = repo_v.clone();
                                    let oid_dbl = entry.oid.clone();

                                    h_flex()
                                        .id(("reflog-row", idx))
                                        .w_full()
                                        .h(px(28.0))
                                        .px(px(12.0))
                                        .items_center()
                                        .gap(px(10.0))
                                        .border_b_1()
                                        .border_color(theme.border.opacity(0.4))
                                        .cursor_pointer()
                                        .when(is_sel, |r| {
                                            r.bg(if is_dark {
                                                rgba(0x1E3A8A66)
                                            } else {
                                                rgba(0xDBEAFEFF)
                                            })
                                        })
                                        .when(!is_sel, |r| {
                                            r.hover(|h| h.bg(theme.secondary.opacity(0.55)))
                                        })
                                        .on_click(move |ev, _, cx| {
                                            repo_sel.update(cx, |r, cx| {
                                                r.select_reflog_index(idx, cx)
                                            });
                                            if ev.click_count() >= 2 {
                                                repo_dbl.update(cx, |r, cx| {
                                                    r.jump_to_oid(oid_dbl.clone(), cx);
                                                });
                                            }
                                        })
                                        .child(
                                            div()
                                                .w(px(76.0))
                                                .flex_none()
                                                .font_family(theme.mono_font_family.clone())
                                                .text_size(px(11.5))
                                                .text_color(theme.muted_foreground)
                                                .child(entry.selector.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(66.0))
                                                .flex_none()
                                                .font_family(theme.mono_font_family.clone())
                                                .text_size(px(11.5))
                                                .text_color(if is_dark {
                                                    rgb(0x60A5FA)
                                                } else {
                                                    rgb(0x2563EB)
                                                })
                                                .child(entry.short_oid.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(96.0))
                                                .flex_none()
                                                .child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(act_bg)
                                                        .text_size(px(11.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(act_fg)
                                                        .truncate()
                                                        .child(entry.action.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(12.5))
                                                .text_color(theme.foreground)
                                                .child(entry.message.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(110.0))
                                                .flex_none()
                                                .truncate()
                                                .text_size(px(11.5))
                                                .text_color(theme.muted_foreground)
                                                .child(entry.committer.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(125.0))
                                                .flex_none()
                                                .text_right()
                                                .font_family(theme.mono_font_family.clone())
                                                .text_size(px(11.0))
                                                .text_color(theme.muted_foreground)
                                                .child(format_time(entry.timestamp)),
                                        )
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .track_scroll(&reflog_scroll_handle),
                )
                .child(Scrollbar::vertical(&reflog_scroll_handle).mode(ScrollbarMode::Always))
                .into_any_element()
        })
}
