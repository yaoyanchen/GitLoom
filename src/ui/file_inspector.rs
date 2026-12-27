use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{DiffViewMode, FileChangeKind, FileInspectorMode};
use crate::state::repo_state::RepoState;
use crate::ui::context_menu::{ContextMenuKind, UiOverlayState};
use crate::ui::diff_view::{
    DiffRenderOptions, render_diff_controls, render_image_diff, render_split_diff_with_options,
    render_unified_diff_with_options,
};
use crate::ui::syntax::{build_styled_line, detect_language};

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

fn format_short_date(ts: i64) -> String {
    if ts == 0 {
        return String::new();
    }
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%Y-%m-%d").to_string()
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
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let path = state
        .file_inspector_path
        .clone()
        .unwrap_or_else(|| "(未选择文件)".to_string());
    let mode = state.file_inspector_mode;
    let diff_mode = state.diff_mode;
    let diff_wrap = state.diff_wrap_lines;
    let diff_search_q = state.diff_search_query.clone();
    let image_mode = state.image_diff_mode;
    let entries = state.file_history_entries.clone();
    let selected_oid = state.selected_file_history_oid.clone();
    let selected_diff = state.selected_file_history_diff.clone();
    let is_loading_hist = state.is_loading_file_history;
    let is_loading_diff = state.is_loading_file_history_diff;
    let blame_lines = state.file_blame_lines.clone();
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
                                .label("← 返回")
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
                                        .label(format!("文件历史 ({})", entries.len()))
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
                        selected_diff.as_ref(),
                        cx,
                    ))
                }),
        )
        .child(div().flex_1().min_h_0().w_full().child(match mode {
            FileInspectorMode::History => {
                // 左侧提交历史列表 + 右侧该提交下的文件 Diff
                h_flex()
                    .size_full()
                    .child(
                        v_flex()
                            .id("file-history-list-scroll")
                            .w(px(340.0))
                            .h_full()
                            .flex_none()
                            .overflow_y_scrollbar()
                            .border_r_1()
                            .border_color(theme.border)
                            .bg(theme.sidebar)
                            .p(px(6.0))
                            .gap(px(2.0))
                            .when(is_loading_hist, |el| {
                                el.child(
                                    div()
                                        .p(px(16.0))
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child("正在加载文件提交历史..."),
                                )
                            })
                            .when(!is_loading_hist && entries.is_empty(), |el| {
                                el.child(
                                    div()
                                        .p(px(16.0))
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child("未找到该文件的提交历史"),
                                )
                            })
                            .children(entries.iter().enumerate().map(|(idx, item)| {
                                let is_sel =
                                    selected_oid.as_deref() == Some(item.oid.as_str());
                                let (badge_txt, badge_bg, badge_fg) =
                                    status_badge_style(item.change_kind, is_dark);
                                let repo_sel = repo.clone();
                                let oid_sel = item.oid.clone();
                                v_flex()
                                    .id(("file-hist-row", idx))
                                    .w_full()
                                    .px(px(8.0))
                                    .py(px(6.0))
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
                                        r.hover(|h| h.bg(theme.secondary.opacity(0.65)))
                                    })
                                    .on_click(move |_, _, cx| {
                                        repo_sel.update(cx, |r, cx| {
                                            r.select_file_history_commit(oid_sel.clone(), cx);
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
                                                    .font_weight(if is_sel {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(theme.foreground)
                                                    .child(item.summary.clone()),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .items_center()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(
                                                h_flex()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .font_family(
                                                                theme.mono_font_family.clone(),
                                                            )
                                                            .child(item.short_oid.clone()),
                                                    )
                                                    .child(item.author_name.clone()),
                                            )
                                            .child(format_short_time(item.timestamp)),
                                    )
                            })),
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
                                                .child(format!("提交 {short} 中的变更")),
                                        )
                                        .child(
                                            Button::new("file-hist-jump-commit")
                                                .ghost()
                                                .xsmall()
                                                .label("跳转到此提交 →")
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
                                        .child("正在加载文件差异...")
                                        .into_any_element()
                                } else if let Some(file) = selected_diff.as_ref() {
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
                                        .child("请选择左侧提交查看该文件的具体改动")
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
                        .child("正在计算 Git Blame 逐行归属...")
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
                        .child("无 Blame 内容（可能为二进制文件、未跟踪文件或空文件）")
                        .into_any_element()
                } else {
                    let lang = detect_language(&path);
                    let group_border = theme.border.opacity(0.6);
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

                    v_flex()
                        .id("file-blame-scroll")
                        .size_full()
                        .overflow_scrollbar()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .children(blame_lines.iter().enumerate().map(|(idx, bl)| {
                            let styled = build_styled_line(
                                &bl.content,
                                lang,
                                &[],
                                "",
                                ' ',
                                is_dark,
                            );
                            let oid_jump = bl.oid.clone();
                            let can_jump = !bl.oid.is_empty() && !bl.oid.starts_with("0000000");
                            let repo_jump = repo.clone();
                            let ov_ctx = overlay.clone();
                            let oid_ctx = bl.oid.clone();
                            let short_ctx = bl.short_oid.clone();
                            let author_ctx = bl.author.clone();
                            let date_ctx = format_short_date(bl.timestamp);
                            let lineno_ctx = bl.lineno;
                            let content_ctx = bl.content.clone();
                            let row_hover_bg = if is_dark {
                                rgba(0x33415544)
                            } else {
                                rgba(0xE2E8F066)
                            };

                            h_flex()
                                .id(("blame-line", idx))
                                .w_full()
                                .hover(move |h| h.bg(row_hover_bg))
                                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                    cx.stop_propagation();
                                    ov_ctx.update(cx, |o, cx| {
                                        o.open_menu(
                                            ContextMenuKind::BlameLine {
                                                position: event.position,
                                                oid: oid_ctx.clone(),
                                                short_oid: short_ctx.clone(),
                                                author: author_ctx.clone(),
                                                date: date_ctx.clone(),
                                                lineno: lineno_ctx,
                                                content: content_ctx.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .when(bl.is_group_start && idx > 0, |row| {
                                    row.border_t_1().border_color(group_border)
                                })
                                .child(
                                    // 左侧 Blame 归属槽：短 SHA + 作者 + 日期（点击归属槽任意行均可跳转提交，避免误触右侧代码区）
                                    h_flex()
                                        .id(("blame-gutter", idx))
                                        .w(px(236.0))
                                        .flex_none()
                                        .px(px(8.0))
                                        .gap(px(6.0))
                                        .items_center()
                                        .bg(gutter_bg)
                                        .border_r_1()
                                        .border_color(theme.border)
                                        .when(can_jump, |el| {
                                            el.cursor_pointer().on_click(move |_, _, cx| {
                                                repo_jump.update(cx, |r, cx| {
                                                    r.jump_to_oid(oid_jump.clone(), cx);
                                                });
                                            })
                                        })
                                        .child(if bl.is_group_start {
                                            div()
                                                .w(px(56.0))
                                                .flex_none()
                                                .text_size(px(11.0))
                                                .text_color(if can_jump {
                                                    sha_color.into()
                                                } else {
                                                    theme.muted_foreground
                                                })
                                                .child(bl.short_oid.clone())
                                                .into_any_element()
                                        } else {
                                            div().w(px(56.0)).flex_none().into_any_element()
                                        })
                                        .child(if bl.is_group_start {
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .font_family(theme.font_family.clone())
                                                .text_size(px(11.0))
                                                .text_color(theme.foreground)
                                                .child(bl.author.clone())
                                                .into_any_element()
                                        } else {
                                            div().flex_1().into_any_element()
                                        })
                                        .child(if bl.is_group_start {
                                            div()
                                                .w(px(70.0))
                                                .flex_none()
                                                .text_right()
                                                .text_size(px(10.5))
                                                .text_color(theme.muted_foreground)
                                                .child(format_short_date(bl.timestamp))
                                                .into_any_element()
                                        } else {
                                            div().w(px(70.0)).flex_none().into_any_element()
                                        }),
                                )
                                .child(
                                    div()
                                        .w(px(42.0))
                                        .flex_none()
                                        .pr(px(8.0))
                                        .text_right()
                                        .text_color(theme.muted_foreground)
                                        .child(bl.lineno.to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .pr(px(12.0))
                                        .whitespace_nowrap()
                                        .text_color(theme.foreground)
                                        .child(styled),
                                )
                        }))
                        .into_any_element()
                }
            }
        }))
}
