use std::sync::Arc;

use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{DiffViewMode, FileChangeKind, FileInspectorMode};
use crate::i18n::{fmt1, s};
use crate::state::repo_state::{RepoState, parse_blame_line_jump};
use crate::ui::context_menu::{ContextMenuKind, UiOverlayState};
use crate::ui::diff_view::{
    DiffRenderOptions, render_diff_controls, render_image_diff, render_split_diff_with_options,
    render_unified_diff_with_options,
};
use crate::ui::syntax::{SELECTABLE_LINE_ORDER_BASE, build_selectable_line, detect_language};

const BLAME_ROW_HEIGHT: f32 = 20.0;

/// 按提交时间戳在文件历史中的相对新旧计算左侧年龄热力色条颜色（越新越暖，越旧越冷）
fn blame_age_heat_color(
    ts: i64,
    min_ts: i64,
    max_ts: i64,
    is_uncommitted: bool,
    is_dark: bool,
) -> Hsla {
    if is_uncommitted {
        return if is_dark {
            rgb(0x22C55E).into()
        } else {
            rgb(0x16A34A).into()
        };
    }
    if ts <= 0 || min_ts <= 0 {
        return rgba(0x94A3B833).into();
    }
    let ratio = if max_ts > min_ts {
        ((ts - min_ts) as f32 / (max_ts - min_ts) as f32).clamp(0.0, 1.0)
    } else {
        0.85
    };
    if is_dark {
        if ratio >= 0.82 {
            rgb(0xF97316).into()
        } else if ratio >= 0.62 {
            rgb(0xF59E0B).into()
        } else if ratio >= 0.40 {
            rgb(0x38BDF8).into()
        } else if ratio >= 0.20 {
            rgb(0x6366F1).into()
        } else {
            rgba(0x64748B88).into()
        }
    } else if ratio >= 0.82 {
        rgb(0xEA580C).into()
    } else if ratio >= 0.62 {
        rgb(0xD97706).into()
    } else if ratio >= 0.40 {
        rgb(0x0284C7).into()
    } else if ratio >= 0.20 {
        rgb(0x6366F1).into()
    } else {
        rgba(0x94A3B8AA).into()
    }
}

fn format_short_time(ts: i64) -> String {
    if ts == 0 {
        return String::new();
    }
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%Y-%m-%d %H:%M").to_string()
        })
        .unwrap_or_default()
}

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

/// 渲染「文件历史 / Git Blame」检查器主视图
pub fn render_file_inspector_view(
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    diff_search_input: &Entity<InputState>,
    blame_search_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let mode = state.file_inspector_mode;
    let path = if mode == FileInspectorMode::Blame {
        state.blame_view_path.as_ref().or(state.file_inspector_path.as_ref())
    } else {
        state.file_inspector_path.as_ref()
    }
    .cloned()
    .unwrap_or_else(|| s().inspector_no_file.to_string());
    let current_rev = if mode == FileInspectorMode::Blame {
        state.blame_view_rev.clone()
    } else {
        state.file_inspector_rev.clone()
    };
    let diff_mode = state.diff_mode;
    let diff_wrap = state.diff_wrap_lines;
    let diff_search_q = state.diff_search_query.clone();
    let image_mode = state.image_diff_mode;
    let entries = Arc::new(state.file_history_entries.clone());
    let selected_oid = state.selected_file_history_oid.clone();
    let selected_diff = state.selected_file_history_diff.clone();
    let is_loading_hist = state.is_loading_file_history;
    let is_loading_diff = state.is_loading_file_history_diff;
    let file_history_scroll_handle = state.file_history_scroll_handle.clone();
    let blame_lines = state.file_blame_lines.clone();
    let blame_ts_range = state.file_blame_ts_range;
    let blame_scroll_handle = state.blame_scroll_handle.clone();
    let selected_blame_lineno = state.selected_blame_lineno;
    let selected_blame_oid = state.selected_blame_oid.clone();
    let blame_stack_depth = state.blame_rev_stack.len();
    let blame_ignore_ws = state.blame_ignore_whitespace;
    let blame_search_q = state.blame_search_query.clone();
    let blame_search_match_count = state.blame_search_matches.len();
    let blame_search_active_idx = state.blame_search_active_index;
    let blame_search_active_row = state
        .blame_search_matches
        .get(blame_search_active_idx)
        .copied();
    let is_loading_blame = state.is_loading_file_blame;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let repo_back = repo.clone();
    let repo_tab_hist = repo.clone();
    let repo_tab_blame = repo.clone();

    v_flex()
        .id("tine-file-inspector-view")
        .size_full()
        .bg(theme.background)
        .child(
            // 顶部导航栏：返回 + 文件路径 + 历史/Blame 切换 + Diff 控制栏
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
                            Button::new("file-inspector-back")
                                .outline()
                                .xsmall()
                                .label(s().common_back)
                                .on_click(move |_, _, cx| {
                                    repo_back.update(cx, |r, cx| r.close_file_inspector(cx));
                                }),
                        )
                        .child(
                            h_flex()
                                .gap(px(4.0))
                                .child(
                                    Button::new("file-inspector-tab-history")
                                        .xsmall()
                                        .with_variant(if mode == FileInspectorMode::History {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Ghost
                                        })
                                        .label(fmt1(s().inspector_file_history_fmt, entries.len()))
                                        .on_click(move |_, _, cx| {
                                            repo_tab_hist.update(cx, |r, cx| {
                                                r.set_file_inspector_mode(
                                                    FileInspectorMode::History,
                                                    cx,
                                                );
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("file-inspector-tab-blame")
                                        .xsmall()
                                        .with_variant(if mode == FileInspectorMode::Blame {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Ghost
                                        })
                                        .label("Git Blame")
                                        .on_click(move |_, _, cx| {
                                            repo_tab_blame.update(cx, |r, cx| {
                                                r.set_file_inspector_mode(
                                                    FileInspectorMode::Blame,
                                                    cx,
                                                );
                                            });
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.0))
                                .text_color(theme.foreground)
                                .child(path.clone()),
                        ),
                )
                .when(mode == FileInspectorMode::History, |bar| {
                    bar.child(render_diff_controls(
                        "inspector",
                        repo,
                        diff_search_input,
                        selected_diff.as_deref(),
                        cx,
                    ))
                })
                .when(mode == FileInspectorMode::Blame, |bar| {
                    let repo_back_rev = repo.clone();
                    let repo_ws = repo.clone();
                    let repo_prev_hit = repo.clone();
                    let repo_next_hit = repo.clone();
                    let rev_badge = current_rev
                        .as_deref()
                        .map(|r| format!("@{}", r.chars().take(7).collect::<String>()));
                    let trimmed_q = blame_search_q.trim().to_string();
                    let is_line_jump = parse_blame_line_jump(&trimmed_q).is_some();
                    let match_label = if trimmed_q.is_empty() {
                        String::new()
                    } else if is_line_jump {
                        s().inspector_enter_jump.to_string()
                    } else if blame_search_match_count == 0 {
                        s().inspector_zero_matches.to_string()
                    } else {
                        format!(
                            "{}/{}",
                            blame_search_active_idx + 1,
                            blame_search_match_count
                        )
                    };

                    bar.child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap(px(4.0))
                            .when_some(rev_badge, |row, badge| {
                                row.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.5))
                                        .rounded(px(4.0))
                                        .bg(if is_dark {
                                            rgba(0x92400E44)
                                        } else {
                                            rgba(0xFEF3C7FF)
                                        })
                                        .text_color(if is_dark {
                                            rgb(0xFCD34D)
                                        } else {
                                            rgb(0xB45309)
                                        })
                                        .font_family(theme.mono_font_family.clone())
                                        .text_size(px(11.0))
                                        .child(badge),
                                )
                            })
                            .when(blame_stack_depth > 0, |row| {
                                row.child(
                                    Button::new("blame-nav-back-rev")
                                        .outline()
                                        .xsmall()
                                        .label(fmt1(s().inspector_prev_layer_fmt, blame_stack_depth))
                                        .on_click(move |_, _, cx| {
                                            repo_back_rev
                                                .update(cx, |r, cx| r.blame_navigate_back(cx));
                                        }),
                                )
                            })
                            .child(
                                Button::new("blame-toggle-ignore-ws")
                                    .xsmall()
                                    .with_variant(if blame_ignore_ws {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label(s().inspector_ignore_ws)
                                    .on_click(move |_, _, cx| {
                                        repo_ws.update(cx, |r, cx| {
                                            r.toggle_blame_ignore_whitespace(cx);
                                        });
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(180.0))
                                    .child(Input::new(blame_search_input).xsmall()),
                            )
                            .when(!match_label.is_empty(), |row| {
                                row.child(
                                    div()
                                        .min_w(px(42.0))
                                        .text_center()
                                        .text_size(px(11.0))
                                        .text_color(theme.muted_foreground)
                                        .child(match_label),
                                )
                            })
                            .when(blame_search_match_count > 0, |row| {
                                row.child(
                                    Button::new("blame-search-prev")
                                        .ghost()
                                        .xsmall()
                                        .label("↑")
                                        .on_click(move |_, _, cx| {
                                            repo_prev_hit.update(cx, |r, cx| {
                                                r.step_blame_search_match(false, cx);
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("blame-search-next")
                                        .ghost()
                                        .xsmall()
                                        .label("↓")
                                        .on_click(move |_, _, cx| {
                                            repo_next_hit.update(cx, |r, cx| {
                                                r.step_blame_search_match(true, cx);
                                            });
                                        }),
                                )
                            }),
                    )
                }),
        )
        .child(div().flex_1().min_h_0().w_full().child(match mode {
            FileInspectorMode::History => {
                // 左侧提交历史列表（虚拟化滚动） + 右侧该提交下的文件 Diff
                let entries_v = entries.clone();
                let entry_count = entries.len();
                let selected_oid_v = selected_oid.clone();
                let repo_v = repo.clone();
                h_flex()
                    .size_full()
                    .child(
                        div()
                            .relative()
                            .w(px(340.0))
                            .h_full()
                            .flex_none()
                            .border_r_1()
                            .border_color(theme.border)
                            .bg(theme.sidebar)
                            .p(px(6.0))
                            .child(if is_loading_hist {
                                div()
                                    .p(px(16.0))
                                    .text_size(px(12.5))
                                    .text_color(theme.muted_foreground)
                                    .child(s().inspector_loading_history)
                                    .into_any_element()
                            } else if entries.is_empty() {
                                div()
                                    .p(px(16.0))
                                    .text_size(px(12.5))
                                    .text_color(theme.muted_foreground)
                                    .child(s().inspector_no_history)
                                    .into_any_element()
                            } else {
                                div()
                                    .relative()
                                    .size_full()
                                    .child(
                                        uniform_list(
                                            "file-history-uniform-list",
                                            entry_count,
                                            move |range, _window, cx| {
                                                let theme = cx.theme();
                                                let is_dark = theme.is_dark();
                                                range
                                                    .map(|idx| {
                                                        let item = &entries_v[idx];
                                                        let is_sel = selected_oid_v.as_deref()
                                                            == Some(item.oid.as_str());
                                                        let (badge_txt, badge_bg, badge_fg) =
                                                            status_badge_style(
                                                                item.change_kind,
                                                                is_dark,
                                                            );
                                                        let repo_sel = repo_v.clone();
                                                        let oid_sel = item.oid.clone();
                                                        v_flex()
                                                            .id(("file-hist-row", idx))
                                                            .w_full()
                                                            .h(px(46.0))
                                                            .px(px(8.0))
                                                            .py(px(5.0))
                                                            .justify_center()
                                                            .rounded(px(5.0))
                                                            .gap(px(3.0))
                                                            .cursor_pointer()
                                                            .when(is_sel, |r| {
                                                                r.bg(if is_dark {
                                                                    rgba(0x1E3A8A66)
                                                                } else {
                                                                    rgba(0xDBEAFEFF)
                                                                })
                                                            })
                                                            .when(!is_sel, |r| {
                                                                r.hover(|h| {
                                                                    h.bg(theme
                                                                        .secondary
                                                                        .opacity(0.65))
                                                                })
                                                            })
                                                            .on_click(move |_, _, cx| {
                                                                repo_sel.update(cx, |r, cx| {
                                                                    r.select_file_history_commit(
                                                                        oid_sel.clone(),
                                                                        cx,
                                                                    );
                                                                });
                                                            })
                                                            .child(
                                                                h_flex()
                                                                    .w_full()
                                                                    .items_center()
                                                                    .gap(px(6.0))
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
                                                                            .font_weight(
                                                                                FontWeight::BOLD,
                                                                            )
                                                                            .text_color(badge_fg)
                                                                            .child(badge_txt),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .flex_1()
                                                                            .min_w_0()
                                                                            .truncate()
                                                                            .text_size(px(12.5))
                                                                            .font_weight(if is_sel {
                                                                                FontWeight::SEMIBOLD
                                                                            } else {
                                                                                FontWeight::NORMAL
                                                                            })
                                                                            .text_color(
                                                                                theme.foreground,
                                                                            )
                                                                            .child(
                                                                                item.summary
                                                                                    .clone(),
                                                                            ),
                                                                    ),
                                                            )
                                                            .child(
                                                                h_flex()
                                                                    .w_full()
                                                                    .justify_between()
                                                                    .items_center()
                                                                    .text_size(px(11.0))
                                                                    .text_color(
                                                                        theme.muted_foreground,
                                                                    )
                                                                    .child(
                                                                        h_flex()
                                                                            .gap(px(6.0))
                                                                            .child(
                                                                                div()
                                                                                    .font_family(
                                                                                        theme
                                                                                            .mono_font_family
                                                                                            .clone(),
                                                                                    )
                                                                                    .child(
                                                                                        item.short_oid
                                                                                            .clone(),
                                                                                    ),
                                                                            )
                                                                            .child(
                                                                                item.author_name
                                                                                    .clone(),
                                                                            ),
                                                                    )
                                                                    .child(format_short_time(
                                                                        item.timestamp,
                                                                    )),
                                                            )
                                                    })
                                                    .collect()
                                            },
                                        )
                                        .size_full()
                                        .track_scroll(&file_history_scroll_handle),
                                    )
                                    .child(
                                        Scrollbar::vertical(&file_history_scroll_handle)
                                            .mode(ScrollbarMode::Always),
                                    )
                                    .into_any_element()
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .when_some(selected_oid.clone(), |pane, oid_jump| {
                                let short: String = oid_jump.chars().take(7).collect();
                                let repo_jump = repo.clone();
                                pane.child(
                                    h_flex()
                                        .w_full()
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .items_center()
                                        .justify_between()
                                        .border_b_1()
                                        .border_color(theme.border)
                                        .bg(theme.title_bar)
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_family(theme.mono_font_family.clone())
                                                .text_color(theme.muted_foreground)
                                                .child(fmt1(s().inspector_changes_in_commit_fmt, &short)),
                                        )
                                        .child(
                                            Button::new("file-hist-jump-commit")
                                                .ghost()
                                                .xsmall()
                                                .label(s().inspector_jump_to_commit)
                                                .on_click(move |_, _, cx| {
                                                    repo_jump.update(cx, |r, cx| {
                                                        r.jump_to_oid(oid_jump.clone(), cx);
                                                    });
                                                }),
                                        ),
                                )
                            })
                            .child(div().flex_1().min_h_0().w_full().child(
                                if is_loading_diff {
                                    v_flex()
                                        .size_full()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child(s().inspector_loading_diff)
                                        .into_any_element()
                                } else if let Some(file) = selected_diff.as_deref() {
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
                                    if let Some(img_diff) = &file.image_diff {
                                        render_image_diff(img_diff, image_mode, Some(repo), cx)
                                    } else {
                                        match diff_mode {
                                            DiffViewMode::Unified => {
                                                render_unified_diff_with_options(
                                                    file, diff_opts, cx,
                                                )
                                            }
                                            DiffViewMode::SideBySide => {
                                                render_split_diff_with_options(file, diff_opts, cx)
                                            }
                                        }
                                    }
                                } else {
                                    v_flex()
                                        .size_full()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child(s().inspector_select_commit_hint)
                                        .into_any_element()
                                },
                            )),
                    )
                    .into_any_element()
            }
            FileInspectorMode::Blame => {
                if is_loading_blame {
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.5))
                        .text_color(theme.muted_foreground)
                        .child(s().inspector_loading_blame)
                        .into_any_element()
                } else if blame_lines.is_empty() {
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .text_size(px(12.5))
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::File).size(px(24.0)))
                        .child(s().inspector_no_blame)
                        .into_any_element()
                } else {
                    let lang = detect_language(&path);
                    let line_count = blame_lines.len();
                    let (min_ts, max_ts) = blame_ts_range;
                    let code_highlight_query = if parse_blame_line_jump(&blame_search_q).is_some() {
                        String::new()
                    } else {
                        blame_search_q.trim().to_string()
                    };
                    let selected_line_info = selected_blame_lineno.and_then(|ln| {
                        blame_lines
                            .get(ln.saturating_sub(1))
                            .filter(|b| b.lineno == ln)
                            .or_else(|| blame_lines.iter().find(|b| b.lineno == ln))
                            .cloned()
                    });

                    let blame_lines_for_list = blame_lines.clone();
                    let repo_for_list = repo.clone();
                    let overlay_for_list = overlay.clone();
                    let selected_oid_for_list = selected_blame_oid.clone();

                    v_flex()
                        .size_full()
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .child(
                                    uniform_list(
                                        "tine-blame-uniform-list",
                                        line_count,
                                        move |range, _window, cx| {
                                            let theme = cx.theme();
                                            let is_dark = theme.is_dark();
                                            let group_border = theme.border.opacity(0.55);
                                            let gutter_bg = if is_dark {
                                                rgba(0x1E293B55)
                                            } else {
                                                rgba(0xF8FAFCFF)
                                            };
                                            let sha_color = if is_dark {
                                                rgb(0x60A5FA)
                                            } else {
                                                rgb(0x2563EB)
                                            };
                                            let row_hover_bg = if is_dark {
                                                rgba(0x33415544)
                                            } else {
                                                rgba(0xE2E8F066)
                                            };
                                            let selected_line_bg: Hsla = if is_dark {
                                                rgba(0x2563EB44).into()
                                            } else {
                                                rgba(0xBFDBFEFF).into()
                                            };
                                            let same_commit_bg: Hsla = if is_dark {
                                                rgba(0x1E3A8A30).into()
                                            } else {
                                                rgba(0xEFF6FFFF).into()
                                            };
                                            let active_match_bg: Hsla = if is_dark {
                                                rgba(0xF59E0B38).into()
                                            } else {
                                                rgba(0xFEF08AFF).into()
                                            };
                                            let match_bg: Hsla = if is_dark {
                                                rgba(0xF59E0B33).into()
                                            } else {
                                                rgba(0xFEF9C3AA).into()
                                            };

                                            let mut items = Vec::with_capacity(range.len());
                                            for idx in range {
                                                let Some(bl) = blame_lines_for_list.get(idx) else {
                                                    continue;
                                                };
                                                let order = SELECTABLE_LINE_ORDER_BASE + idx as u64;
                                                let selectable = build_selectable_line(
                                                    ("blame-code-line", order),
                                                    &bl.content,
                                                    lang,
                                                    &[],
                                                    &code_highlight_query,
                                                    ' ',
                                                    is_dark,
                                                )
                                                .document_order(order);
                                                let is_uncommitted = bl.is_uncommitted;
                                                let can_jump = !is_uncommitted;
                                                let heat_color = blame_age_heat_color(
                                                    bl.timestamp,
                                                    min_ts,
                                                    max_ts,
                                                    is_uncommitted,
                                                    is_dark,
                                                );

                                                let is_selected_line =
                                                    selected_blame_lineno == Some(bl.lineno);
                                                let is_same_commit = !is_selected_line
                                                    && selected_oid_for_list.as_deref()
                                                        == Some(bl.oid.as_str())
                                                    && !is_uncommitted;
                                                let is_active_match =
                                                    blame_search_active_row == Some(idx);
                                                let is_search_match = repo_for_list
                                                    .read(cx)
                                                    .blame_search_matches
                                                    .binary_search(&idx)
                                                    .is_ok();

                                                let row_bg = if is_active_match {
                                                    Some(active_match_bg)
                                                } else if is_selected_line {
                                                    Some(selected_line_bg)
                                                } else if is_same_commit {
                                                    Some(same_commit_bg)
                                                } else if is_search_match {
                                                    Some(match_bg)
                                                } else {
                                                    None
                                                };

                                                let gutter_row_bg: Hsla =
                                                    row_bg.unwrap_or_else(|| gutter_bg.into());
                                                let repo_sel = repo_for_list.clone();
                                                let oid_sel = bl.oid.clone();
                                                let lineno_sel = bl.lineno;
                                                let repo_jump = repo_for_list.clone();
                                                let oid_jump = bl.oid.clone();
                                                let repo_ctx = repo_for_list.clone();
                                                let ov_ctx = overlay_for_list.clone();

                                                items.push(
                                                    h_flex()
                                                        .id(("blame-line", idx))
                                                        .w_full()
                                                        .h(px(BLAME_ROW_HEIGHT))
                                                        .items_center()
                                                        .font_family(theme.mono_font_family.clone())
                                                        .text_size(px(12.0))
                                                        .line_height(px(BLAME_ROW_HEIGHT))
                                                        .when_some(row_bg, |row, bg| row.bg(bg))
                                                        .when(row_bg.is_none(), |row| {
                                                            row.hover(move |h| h.bg(row_hover_bg))
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |_, _, cx| {
                                                                repo_sel.update(cx, |r, cx| {
                                                                    r.select_blame_line(
                                                                        lineno_sel,
                                                                        oid_sel.clone(),
                                                                        cx,
                                                                    );
                                                                });
                                                            },
                                                        )
                                                        .on_mouse_down(
                                                            MouseButton::Right,
                                                            move |event, _, cx| {
                                                                cx.stop_propagation();
                                                                let line = repo_ctx
                                                                    .read(cx)
                                                                    .file_blame_lines
                                                                    .get(idx)
                                                                    .cloned();
                                                                if let Some(bl) = line {
                                                                    let sel_oid = bl.oid.clone();
                                                                    let sel_lineno = bl.lineno;
                                                                    repo_ctx.update(cx, |r, cx| {
                                                                        r.select_blame_line(
                                                                            sel_lineno,
                                                                            sel_oid,
                                                                            cx,
                                                                        );
                                                                    });
                                                                    ov_ctx.update(cx, |o, cx| {
                                                                        o.open_menu(
                                                                            ContextMenuKind::BlameLine {
                                                                                position: event.position,
                                                                                oid: bl.oid,
                                                                                short_oid: bl.short_oid,
                                                                                author: bl.author,
                                                                                date: bl.date_str,
                                                                                lineno: bl.lineno,
                                                                                orig_lineno: bl.orig_lineno,
                                                                                content: bl.content,
                                                                                previous_oid: bl.previous_oid,
                                                                                previous_path: bl.previous_path,
                                                                            },
                                                                            cx,
                                                                        );
                                                                    });
                                                                }
                                                            },
                                                        )
                                                        .when(bl.is_group_start && idx > 0, |row| {
                                                            row.border_t_1()
                                                                .border_color(group_border)
                                                        })
                                                        .child(
                                                            // 提交年龄热力色条（3px）
                                                            div()
                                                                .w(px(3.0))
                                                                .h_full()
                                                                .flex_none()
                                                                .bg(heat_color),
                                                        )
                                                        .child(
                                                            // 左侧 Blame 归属槽：短 SHA + 作者 + 日期
                                                            h_flex()
                                                                .id(("blame-gutter", idx))
                                                                .w(px(236.0))
                                                                .h_full()
                                                                .flex_none()
                                                                .px(px(7.0))
                                                                .gap(px(6.0))
                                                                .items_center()
                                                                .bg(gutter_row_bg)
                                                                .border_r_1()
                                                                .border_color(theme.border)
                                                                .child(if bl.is_group_start {
                                                                    div()
                                                                        .id(("blame-sha", idx))
                                                                        .w(px(68.0))
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .flex_none()
                                                                        .text_size(px(11.0))
                                                                        .text_color(if can_jump {
                                                                            sha_color.into()
                                                                        } else {
                                                                            theme.muted_foreground
                                                                        })
                                                                        .when(can_jump, |el| {
                                                                            el.cursor_pointer()
                                                                                .hover(|h| {
                                                                                    h.underline()
                                                                                })
                                                                                .on_click(
                                                                                    move |_, _, cx| {
                                                                                        repo_jump.update(
                                                                                            cx,
                                                                                            |r, cx| {
                                                                                                r.jump_to_oid(
                                                                                                    oid_jump.clone(),
                                                                                                    cx,
                                                                                                );
                                                                                            },
                                                                                        );
                                                                                    },
                                                                                )
                                                                        })
                                                                        .child(
                                                                            bl.short_oid.clone(),
                                                                        )
                                                                        .into_any_element()
                                                                } else {
                                                                    div()
                                                                        .w(px(68.0))
                                                                        .min_w_0()
                                                                        .flex_none()
                                                                        .into_any_element()
                                                                })
                                                                .child(if bl.is_group_start {
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .font_family(
                                                                            theme
                                                                                .font_family
                                                                                .clone(),
                                                                        )
                                                                        .text_size(px(11.0))
                                                                        .text_color(
                                                                            theme.foreground,
                                                                        )
                                                                        .child(bl.author.clone())
                                                                        .into_any_element()
                                                                } else {
                                                                    div()
                                                                        .flex_1()
                                                                        .into_any_element()
                                                                })
                                                                .child(if bl.is_group_start {
                                                                    div()
                                                                        .w(px(62.0))
                                                                        .min_w_0()
                                                                        .flex_none()
                                                                        .text_right()
                                                                        .text_size(px(10.5))
                                                                        .text_color(
                                                                            theme.muted_foreground,
                                                                        )
                                                                        .child(bl.date_str.clone())
                                                                        .into_any_element()
                                                                } else {
                                                                    div()
                                                                        .w(px(62.0))
                                                                        .min_w_0()
                                                                        .flex_none()
                                                                        .into_any_element()
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .w(px(44.0))
                                                                .flex_none()
                                                                .pr(px(8.0))
                                                                .text_right()
                                                                .text_size(px(11.0))
                                                                .text_color(theme.muted_foreground)
                                                                .child(bl.lineno.to_string()),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .pr(px(16.0))
                                                                .overflow_hidden()
                                                                .whitespace_nowrap()
                                                                .cursor_text()
                                                                .text_color(theme.foreground)
                                                                .child(selectable),
                                                        ),
                                                );
                                            }
                                            items
                                        },
                                    )
                                    .size_full()
                                    .track_scroll(&blame_scroll_handle),
                                )
                                .child(
                                    Scrollbar::vertical(&blame_scroll_handle)
                                        .mode(ScrollbarMode::Always),
                                )
                                .contain_text_selection("blame-code-selection"),
                        )
                        .when_some(selected_line_info, |root, info| {
                            let is_uncommitted = info.is_uncommitted;
                            let repo_prev = repo.clone();
                            let repo_jmp = repo.clone();
                            let prev_oid_opt = if is_uncommitted {
                                None
                            } else {
                                info.previous_oid.clone()
                            };
                            let prev_path_opt = info.previous_path.clone();
                            let oid_jmp = info.oid.clone();
                            let lineno = info.lineno;
                            let orig_lineno = info.orig_lineno;
                            root.child(
                                h_flex()
                                    .w_full()
                                    .h(px(30.0))
                                    .flex_none()
                                    .px(px(10.0))
                                    .gap(px(8.0))
                                    .items_center()
                                    .justify_between()
                                    .border_t_1()
                                    .border_color(theme.border)
                                    .bg(theme.sidebar)
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.muted_foreground)
                                                    .child(fmt1(s().inspector_line_num_fmt, lineno)),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(3.0))
                                                    .bg(if is_dark {
                                                        rgba(0x1E3A8A55)
                                                    } else {
                                                        rgba(0xDBEAFEFF)
                                                    })
                                                    .text_color(if is_dark {
                                                        rgb(0x93C5FD)
                                                    } else {
                                                        rgb(0x1D4ED8)
                                                    })
                                                    .font_family(theme.mono_font_family.clone())
                                                    .text_size(px(11.0))
                                                    .child(info.short_oid.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.foreground)
                                                    .child(if info.summary.is_empty() {
                                                        s().inspector_no_commit_summary.to_string()
                                                    } else {
                                                        info.summary.clone()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.muted_foreground)
                                                    .child(format!(
                                                        "{} · {}",
                                                        info.author, info.date_str
                                                    )),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_none()
                                            .items_center()
                                            .gap(px(4.0))
                                            .when_some(prev_oid_opt, |actions, prev_oid| {
                                                let prev_short: String =
                                                    prev_oid.chars().take(7).collect();
                                                actions.child(
                                                    Button::new("blame-bar-prev-commit")
                                                        .outline()
                                                        .xsmall()
                                                        .label(fmt1(s().inspector_drill_prev_fmt, &prev_short))
                                                        .on_click(move |_, _, cx| {
                                                            repo_prev.update(cx, |r, cx| {
                                                                r.blame_previous_commit(
                                                                    prev_oid.clone(),
                                                                    prev_path_opt.clone(),
                                                                    lineno,
                                                                    orig_lineno,
                                                                    cx,
                                                                );
                                                            });
                                                        }),
                                                )
                                            })
                                            .when(!is_uncommitted, |actions| {
                                                actions.child(
                                                    Button::new("blame-bar-jump-commit")
                                                        .ghost()
                                                        .xsmall()
                                                        .label(s().inspector_jump_commit_short)
                                                        .on_click(move |_, _, cx| {
                                                            repo_jmp.update(cx, |r, cx| {
                                                                r.jump_to_oid(oid_jmp.clone(), cx);
                                                            });
                                                        }),
                                                )
                                            }),
                                    ),
                            )
                        })
                        .into_any_element()
                }
            }
        }))
}
