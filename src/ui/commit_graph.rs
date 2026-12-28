use chrono::{DateTime, Local};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::RefBadge;
use crate::graph::layout::{EdgeKind, GraphRow};
use crate::state::repo_state::{BranchScope, CommitSearchScope, RepoState};
use crate::ui::avatar::render_author_avatar;
use crate::ui::context_menu::{ContextMenuKind, UiOverlayState};

const ROW_HEIGHT: f32 = 25.0;
const LANE_WIDTH: f32 = 15.0;
const GRAPH_LEFT_PAD: f32 = 10.0;
const GRAPH_RIGHT_PAD: f32 = 2.0;
const MAX_GRAPH_LANES: usize = 16;
const HEADER_GRAPH_MIN_WIDTH: f32 = 36.0;

/// 计算单行实际绘制到的最大泳道数（含节点所在列与所有连线起止列）
fn row_used_lanes(row: &GraphRow) -> usize {
    let max_lane = row
        .edges
        .iter()
        .fold(row.commit_lane, |acc, e| acc.max(e.from_lane).max(e.to_lane));
    (max_lane + 1).clamp(1, MAX_GRAPH_LANES)
}

/// 按单行实际占用的泳道数计算图形区域宽度，使提交信息紧贴图形右侧
fn row_graph_width(row: &GraphRow) -> f32 {
    GRAPH_LEFT_PAD + (row_used_lanes(row) as f32) * LANE_WIDTH + GRAPH_RIGHT_PAD
}

/// 取所有行所需的最大图形宽度，保证各行作者 / SHA / 时间列与表头垂直对齐
fn graph_column_width(rows: &[GraphRow]) -> f32 {
    rows.iter()
        .map(row_graph_width)
        .fold(HEADER_GRAPH_MIN_WIDTH, f32::max)
}

/// 8 色泳道调色板（高对比、深浅主题均清晰）
const LANE_COLORS: [u32; 8] = [
    0xF59E0B, // 暖橙（主干）
    0x3B82F6, // 蓝
    0x10B981, // 绿
    0xA855F7, // 紫
    0xEC4899, // 粉
    0x06B6D4, // 青
    0xEF4444, // 红
    0x84CC16, // 黄绿
];

fn lane_color(color_index: usize) -> Hsla {
    rgb(LANE_COLORS[color_index % LANE_COLORS.len()]).into()
}

fn lane_x(origin_x: Pixels, lane: usize) -> Pixels {
    origin_x + px(GRAPH_LEFT_PAD + (lane as f32) * LANE_WIDTH + LANE_WIDTH * 0.5)
}

fn format_timestamp(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%Y-%m-%d %H:%M").to_string()
        })
        .unwrap_or_default()
}

/// 柔和色调的分支/标签胶囊（对标参考图，适配深浅双主题）
pub fn render_ref_badge(badge: &RefBadge, is_dark: bool) -> impl IntoElement {
    let (bg, border, fg, prefix) = if badge.is_tag {
        if is_dark {
            (rgba(0x581C8766), rgba(0x9333EA99), rgb(0xE9D5FF), "")
        } else {
            (rgba(0xF3E8FFFF), rgba(0xD8B4FEFF), rgb(0x7E22CE), "")
        }
    } else if badge.is_head {
        if is_dark {
            (rgba(0x78350F66), rgba(0xD9770699), rgb(0xFDE68A), "✓ ")
        } else {
            (rgba(0xFEF3C7FF), rgba(0xFCD34DFF), rgb(0x92400E), "✓ ")
        }
    } else if badge.is_remote {
        if is_dark {
            (rgba(0x33415566), rgba(0x475569AA), rgb(0xCBD5E1), "")
        } else {
            (rgba(0xF1F5F9FF), rgba(0xCBD5E1FF), rgb(0x475569), "")
        }
    } else if is_dark {
        (rgba(0x0C4A6E66), rgba(0x0284C799), rgb(0xBAE6FD), "")
    } else {
        (rgba(0xE0F2FEFF), rgba(0x7DD3FCFF), rgb(0x0369A1), "")
    };

    div()
        .px(px(5.0))
        .py(px(0.5))
        .rounded(px(3.5))
        .flex_none()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(fg)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .child(format!("{prefix}{}", badge.name))
}

fn render_graph_canvas(row: GraphRow, graph_width: f32, bg_color: Hsla) -> impl IntoElement {
    canvas(
        move |_bounds, _window, _cx| {},
        move |bounds, _state, window, _cx| {
            let top_y = bounds.origin.y;
            let mid_y = bounds.origin.y + bounds.size.height * 0.5;
            let bot_y = bounds.origin.y + bounds.size.height;
            let commit_x = lane_x(bounds.origin.x, row.commit_lane);
            let node_color = lane_color(row.color_index);

            // 1. 若有上方泳道连入当前提交，无缝补齐顶边到圆心的上半段竖线
            if row.has_incoming_straight {
                let mut top_seg = PathBuilder::stroke(px(2.0));
                top_seg.move_to(point(commit_x, top_y));
                top_seg.line_to(point(commit_x, mid_y));
                if let Ok(path) = top_seg.build() {
                    window.paint_path(path, node_color);
                }
            }

            // 2. 绘制本行所有泳道连线（直通竖线 + 平滑三次贝塞尔合并/分叉曲线）
            for edge in &row.edges {
                let color = lane_color(edge.color_index);
                let mut builder = PathBuilder::stroke(px(2.0));

                match edge.kind {
                    EdgeKind::Straight => {
                        let x = lane_x(bounds.origin.x, edge.from_lane);
                        if edge.from_lane == row.commit_lane {
                            builder.move_to(point(x, mid_y));
                            builder.line_to(point(x, bot_y));
                        } else {
                            builder.move_to(point(x, top_y));
                            builder.line_to(point(x, bot_y));
                        }
                    }
                    EdgeKind::MergeLeft | EdgeKind::MergeRight => {
                        let start = point(lane_x(bounds.origin.x, edge.from_lane), top_y);
                        let end = point(lane_x(bounds.origin.x, edge.to_lane), mid_y);
                        let ctrl_a = point(start.x, top_y + (mid_y - top_y) * 0.65);
                        let ctrl_b = point(end.x, top_y + (mid_y - top_y) * 0.35);
                        builder.move_to(start);
                        builder.cubic_bezier_to(end, ctrl_a, ctrl_b);
                    }
                    EdgeKind::BranchLeft | EdgeKind::BranchRight => {
                        let start = point(lane_x(bounds.origin.x, edge.from_lane), mid_y);
                        let end = point(lane_x(bounds.origin.x, edge.to_lane), bot_y);
                        let ctrl_a = point(start.x, mid_y + (bot_y - mid_y) * 0.35);
                        let ctrl_b = point(end.x, mid_y + (bot_y - mid_y) * 0.65);
                        builder.move_to(start);
                        builder.cubic_bezier_to(end, ctrl_a, ctrl_b);
                    }
                }

                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
            }

            // 3. 绘制提交节点圆点（背景色外环防穿线 + 实心彩色圆点）
            let outer_r = px(5.0);
            let inner_r = px(3.6);
            let center = point(commit_x, mid_y);

            window.paint_quad(
                fill(
                    Bounds::centered_at(center, size(outer_r * 2.0, outer_r * 2.0)),
                    bg_color,
                )
                .corner_radii(Corners::all(outer_r)),
            );
            window.paint_quad(
                fill(
                    Bounds::centered_at(center, size(inner_r * 2.0, inner_r * 2.0)),
                    node_color,
                )
                .corner_radii(Corners::all(inner_r)),
            );
        },
    )
    .w(px(graph_width))
    .h(px(ROW_HEIGHT))
    .flex_none()
    .overflow_hidden()
}

#[allow(clippy::too_many_arguments)]
pub fn render_commit_graph(
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    search_input: &Entity<InputState>,
    search_author_input: &Entity<InputState>,
    search_path_input: &Entity<InputState>,
    search_code_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let commit_multi_count = state.ordered_selected_commits().len();
    let is_git_busy = state.is_busy;
    let total_commits = state.commits.len();
    let visible_count = state.filtered_indices.len();
    let has_search = state.has_any_search_filter();
    let search_open = state.commit_search_open;
    let search_scope = state.commit_search_scope;
    let date_range = state.search_date_range;
    let regex_mode = state.search_regex_mode;
    let adv_open = state.search_advanced_open;
    let is_searching_adv = state.is_searching_advanced;
    let has_head = state.head_oid.is_some();
    let is_loading = state.is_loading;
    let last_error = state.last_error.clone();
    let scope = state.branch_scope;
    let scroll_handle = state.list_scroll_handle.clone();
    let graph_width = graph_column_width(&state.graph_rows);

    let theme = cx.theme();
    let repo_for_scope = repo.clone();
    let repo_for_head = repo.clone();
    let repo_for_date = repo.clone();
    let repo_for_regex = repo.clone();
    let repo_for_adv = repo.clone();
    let repo_for_clear_adv = repo.clone();
    let repo_for_clear = repo.clone();
    let repo_for_close_search = repo.clone();
    let repo_for_list = repo.clone();
    let overlay_for_list = overlay.clone();
    let clear_search_adv = search_input.clone();
    let clear_author_inp = search_author_input.clone();
    let clear_path_inp = search_path_input.clone();
    let clear_code_inp = search_code_input.clone();
    let close_search_inp = search_input.clone();
    let close_author_inp = search_author_input.clone();
    let close_path_inp = search_path_input.clone();
    let close_code_inp = search_code_input.clone();

    v_flex()
        .id("tine-commit-graph")
        .size_full()
        .bg(theme.background)
        .when(search_open, |container| {
            let repo_scope_all = repo.clone();
            let repo_scope_path = repo.clone();
            let repo_scope_code = repo.clone();
            let repo_scope_author = repo.clone();
            container.child(
                h_flex()
                    .id("commit-search-bar")
                    .w_full()
                    .h(px(34.0))
                    .px(px(10.0))
                    .gap(px(6.0))
                    .items_center()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.title_bar)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.0))
                            .child(Input::new(search_input).xsmall()),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                Button::new("btn-search-scope-all")
                                    .xsmall()
                                    .with_variant(if search_scope == CommitSearchScope::All {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label(crate::i18n::s().graph_search_scope_all)
                                    .on_click(move |_, _, cx| {
                                        repo_scope_all.update(cx, |r, cx| {
                                            r.set_commit_search_scope(CommitSearchScope::All, cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("btn-search-scope-path")
                                    .xsmall()
                                    .with_variant(if search_scope == CommitSearchScope::Path {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label(crate::i18n::s().graph_search_scope_path)
                                    .on_click(move |_, _, cx| {
                                        repo_scope_path.update(cx, |r, cx| {
                                            r.set_commit_search_scope(CommitSearchScope::Path, cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("btn-search-scope-code")
                                    .xsmall()
                                    .with_variant(if search_scope == CommitSearchScope::Code {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label(crate::i18n::s().graph_search_scope_code)
                                    .on_click(move |_, _, cx| {
                                        repo_scope_code.update(cx, |r, cx| {
                                            r.set_commit_search_scope(CommitSearchScope::Code, cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("btn-search-scope-author")
                                    .xsmall()
                                    .with_variant(if search_scope == CommitSearchScope::Author {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label(crate::i18n::s().graph_search_scope_author)
                                    .on_click(move |_, _, cx| {
                                        repo_scope_author.update(cx, |r, cx| {
                                            r.set_commit_search_scope(
                                                CommitSearchScope::Author,
                                                cx,
                                            );
                                        });
                                    }),
                            ),
                    )
                    .when(is_searching_adv, |bar| {
                        bar.child(
                            div()
                                .flex_none()
                                .text_size(px(11.0))
                                .text_color(rgb(0x3B82F6))
                                .child(crate::i18n::s().graph_searching),
                        )
                    })
                    .when(!is_searching_adv && has_search, |bar| {
                        bar.child(
                            div()
                                .flex_none()
                                .text_size(px(11.0))
                                .text_color(theme.muted_foreground)
                                .child(format!("{visible_count} / {total_commits}")),
                        )
                    })
                    .child(
                        div()
                            .id("btn-close-commit-search")
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(4.0))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(13.0))
                            .text_color(theme.muted_foreground)
                            .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                            .on_click(move |_, window, cx| {
                                for inp in [
                                    &close_search_inp,
                                    &close_author_inp,
                                    &close_path_inp,
                                    &close_code_inp,
                                ] {
                                    inp.update(cx, |i, cx| {
                                        i.set_value(String::new(), window, cx);
                                    });
                                }
                                repo_for_close_search.update(cx, |r, cx| {
                                    r.close_commit_search(cx);
                                });
                            })
                            .child("×"),
                    ),
            )
        })
        .child(
            // 顶部表头：图形 | 提交信息 + 高级筛选工具 | 作者 | SHA | 时间
            h_flex()
                .w_full()
                .h(px(30.0))
                .px(px(12.0))
                .gap(px(8.0))
                .items_center()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .text_size(px(12.0))
                .text_color(theme.muted_foreground)
                .child(
                    div()
                        .w(px(graph_width))
                        .flex_none()
                        .child(crate::i18n::s().graph_col_graph),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.0))
                        .child(crate::i18n::fmt2(
                            crate::i18n::s().graph_col_commits_fmt,
                            visible_count,
                            if visible_count != total_commits {
                                format!(" / {total_commits}")
                            } else {
                                String::new()
                            },
                        ))
                        .child(
                            Button::new("btn-branch-scope")
                                .ghost()
                                .xsmall()
                                .label(match scope {
                                    BranchScope::AllBranches => crate::i18n::s().graph_scope_all,
                                    BranchScope::CurrentBranch => crate::i18n::s().graph_scope_current,
                                })
                                .on_click(move |_, _, cx| {
                                    repo_for_scope.update(cx, |r, cx| r.toggle_branch_scope(cx));
                                }),
                        )
                        .when(has_head, |hdr| {
                            hdr.child(
                                Button::new("btn-jump-head")
                                    .ghost()
                                    .xsmall()
                                    .label(crate::i18n::s().graph_jump_head)
                                    .on_click(move |_, _, cx| {
                                        repo_for_head.update(cx, |r, cx| r.jump_to_head(cx));
                                    }),
                            )
                        })
                        .child(
                            Button::new("btn-search-date")
                                .xsmall()
                                .with_variant(if date_range.days().is_some() {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .label(date_range.label())
                                .on_click(move |_, _, cx| {
                                    repo_for_date.update(cx, |r, cx| r.cycle_search_date_range(cx));
                                }),
                        )
                        .child(
                            Button::new("btn-search-regex")
                                .xsmall()
                                .with_variant(if regex_mode {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .label(".*")
                                .on_click(move |_, _, cx| {
                                    repo_for_regex.update(cx, |r, cx| r.toggle_search_regex_mode(cx));
                                }),
                        )
                        .child(
                            Button::new("btn-search-adv-toggle")
                                .xsmall()
                                .with_variant(if adv_open {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .label(crate::i18n::s().graph_filters)
                                .on_click(move |_, _, cx| {
                                    repo_for_adv.update(cx, |r, cx| r.toggle_search_advanced_bar(cx));
                                }),
                        )
                        .when(is_searching_adv, |hdr| {
                            hdr.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(0x3B82F6))
                                    .child(crate::i18n::s().graph_searching),
                            )
                        }),
                )
                .child(div().w(px(145.0)).flex_none().child(crate::i18n::s().graph_col_author))
                .child(div().w(px(74.0)).flex_none().child("SHA"))
                .child(div().w(px(132.0)).flex_none().child(crate::i18n::s().graph_col_date)),
        )
        .when(adv_open, |container| {
            container.child(
                h_flex()
                    .w_full()
                    .h(px(32.0))
                    .px(px(10.0))
                    .gap(px(6.0))
                    .items_center()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.title_bar)
                    .child(
                        div()
                            .w(px(155.0))
                            .flex_none()
                            .child(Input::new(search_author_input).xsmall()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(140.0))
                            .child(Input::new(search_path_input).xsmall()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(150.0))
                            .child(Input::new(search_code_input).xsmall()),
                    )
                    .when(has_search, |bar| {
                        bar.child(
                            Button::new("btn-clear-adv-filters")
                                .ghost()
                                .xsmall()
                                .label(crate::i18n::s().graph_clear_filters)
                                .on_click(move |_, window, cx| {
                                    clear_search_adv.update(cx, |i, cx| {
                                        i.set_value(String::new(), window, cx);
                                    });
                                    clear_author_inp.update(cx, |i, cx| {
                                        i.set_value(String::new(), window, cx);
                                    });
                                    clear_path_inp.update(cx, |i, cx| {
                                        i.set_value(String::new(), window, cx);
                                    });
                                    clear_code_inp.update(cx, |i, cx| {
                                        i.set_value(String::new(), window, cx);
                                    });
                                    repo_for_clear_adv.update(cx, |r, cx| {
                                        r.clear_all_search_filters(cx);
                                    });
                                }),
                        )
                    }),
            )
        })
        .when(commit_multi_count > 1, |col| {
            let ordered = repo.read(cx).ordered_selected_commits();
            let sel_count = ordered.len();
            let oids_newest_first: Vec<String> = ordered.iter().map(|c| c.oid.clone()).collect();
            let mut oids_oldest_first = oids_newest_first.clone();
            oids_oldest_first.reverse();
            let short_list: String = ordered
                .iter()
                .map(|c| c.short_oid.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let repo_cmp = repo.clone();
            let repo_cp = repo.clone();
            let repo_rv = repo.clone();
            let repo_copy = repo.clone();
            let repo_clr = repo.clone();
            let is_dark = theme.is_dark();
            col.child(
                h_flex()
                    .w_full()
                    .h(px(30.0))
                    .px(px(12.0))
                    .gap(px(6.0))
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
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_dark {
                                rgb(0x93C5FD)
                            } else {
                                rgb(0x1D4ED8)
                            })
                            .child(crate::i18n::fmt1(crate::i18n::s().graph_multi_selected_fmt, sel_count)),
                    )
                    .child(
                        h_flex()
                            .gap(px(4.0))
                            .items_center()
                            .when(sel_count == 2, |bar| {
                                bar.child(
                                    Button::new("btn-multi-commit-compare")
                                        .primary()
                                        .xsmall()
                                        .label(crate::i18n::s().graph_compare_two)
                                        .on_click(move |_, _, cx| {
                                            repo_cmp.update(cx, |r, cx| {
                                                r.compare_selected_two_commits(cx);
                                            });
                                        }),
                                )
                            })
                            .child(
                                Button::new("btn-multi-commit-cherry-pick")
                                    .outline()
                                    .xsmall()
                                    .disabled(is_git_busy)
                                    .label(crate::i18n::fmt1(crate::i18n::s().graph_batch_cherry_pick_fmt, sel_count))
                                    .on_click(move |_, _, cx| {
                                        repo_cp.update(cx, |r, cx| {
                                            r.run_cherry_pick_commits(
                                                oids_oldest_first.clone(),
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .child(
                                Button::new("btn-multi-commit-revert")
                                    .outline()
                                    .xsmall()
                                    .disabled(is_git_busy)
                                    .label(crate::i18n::fmt1(crate::i18n::s().graph_batch_revert_fmt, sel_count))
                                    .on_click(move |_, _, cx| {
                                        repo_rv.update(cx, |r, cx| {
                                            r.run_revert_commits(oids_newest_first.clone(), cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("btn-multi-commit-copy")
                                    .ghost()
                                    .xsmall()
                                    .label(crate::i18n::s().graph_copy_short_sha)
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            short_list.clone(),
                                        ));
                                        repo_copy.update(cx, |r, cx| {
                                            r.show_feedback(
                                                crate::state::repo_state::StatusBannerKind::Success,
                                                crate::i18n::fmt1(crate::i18n::s().graph_copied_shas_fmt, sel_count),
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .child(
                                Button::new("btn-multi-commit-clear")
                                    .ghost()
                                    .xsmall()
                                    .label(crate::i18n::s().graph_clear_selection)
                                    .on_click(move |_, _, cx| {
                                        repo_clr.update(cx, |r, cx| {
                                            r.clear_commit_multi_selection(cx);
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
                .child(if let Some(err) = last_error {
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .p(px(16.0))
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(0xEF4444))
                                .child(crate::i18n::s().graph_read_error),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(err),
                        )
                        .into_any_element()
                } else if is_loading && visible_count == 0 {
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(crate::i18n::s().graph_loading)
                        .into_any_element()
                } else if visible_count == 0 {
                    let clear_search_empty = search_input.clone();
                    let clear_author_empty = search_author_input.clone();
                    let clear_path_empty = search_path_input.clone();
                    let clear_code_empty = search_code_input.clone();
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(if has_search {
                            crate::i18n::s().graph_no_matching
                        } else {
                            crate::i18n::s().graph_no_commits
                        })
                        .when(has_search, |col| {
                            col.child(
                                Button::new("btn-clear-commit-search")
                                    .outline()
                                    .xsmall()
                                    .label(crate::i18n::s().graph_clear_search_filters)
                                    .on_click(move |_, window, cx| {
                                        clear_search_empty.update(cx, |inp, cx| {
                                            inp.set_value(String::new(), window, cx);
                                        });
                                        clear_author_empty.update(cx, |inp, cx| {
                                            inp.set_value(String::new(), window, cx);
                                        });
                                        clear_path_empty.update(cx, |inp, cx| {
                                            inp.set_value(String::new(), window, cx);
                                        });
                                        clear_code_empty.update(cx, |inp, cx| {
                                            inp.set_value(String::new(), window, cx);
                                        });
                                        repo_for_clear.update(cx, |r, cx| {
                                            r.clear_all_search_filters(cx);
                                        });
                                    }),
                            )
                        })
                        .into_any_element()
                } else {
                    div()
                        .relative()
                        .size_full()
                        .child(
                            uniform_list(
                                "tine-commit-uniform-list",
                        visible_count,
                        move |range, _window, cx| {
                            let state = repo_for_list.read(cx);
                            let theme = cx.theme();
                            let is_dark = theme.is_dark();
                            let selected_oid = state.selected_commit.as_deref();
                            let selected_bg: Hsla = if is_dark {
                                rgba(0x1E3A8A66).into()
                            } else {
                                rgba(0xDBEAFEFF).into()
                            };
                            let multi_bg: Hsla = if is_dark {
                                rgba(0x1E3A8A44).into()
                            } else {
                                rgba(0xEFF6FFFF).into()
                            };
                            let mut items = Vec::with_capacity(range.len());

                            for row_pos in range {
                                let Some(&commit_idx) = state.filtered_indices.get(row_pos) else {
                                    continue;
                                };
                                let Some(commit) = state.commits.get(commit_idx) else {
                                    continue;
                                };
                                let graph_row = state
                                    .graph_rows
                                    .get(commit_idx)
                                    .cloned()
                                    .unwrap_or_default();

                                let is_primary = selected_oid == Some(commit.oid.as_str());
                                let is_multi_sel = commit_multi_count > 1
                                    && !is_primary
                                    && state.selected_commits.contains(&commit.oid);
                                let is_selected = is_primary || is_multi_sel;
                                let is_head_ancestor = state.head_ancestors.is_empty()
                                    || state.head_ancestors.contains(commit.oid.as_str());
                                let is_dimmed = !is_head_ancestor;
                                let row_bg = if is_primary {
                                    selected_bg
                                } else if is_multi_sel {
                                    multi_bg
                                } else {
                                    theme.background
                                };
                                let summary_color = if is_dimmed && !is_selected {
                                    theme.muted_foreground.opacity(0.75)
                                } else {
                                    theme.foreground
                                };
                                let meta_color = if is_dimmed && !is_selected {
                                    theme.muted_foreground.opacity(0.6)
                                } else {
                                    theme.muted_foreground
                                };
                                let repo_click = repo_for_list.clone();
                                let repo_rclick = repo_for_list.clone();
                                let overlay_rclick = overlay_for_list.clone();
                                let oid_for_click = commit.oid.clone();
                                let oid_for_ctx = commit.oid.clone();
                                let short_for_ctx = commit.short_oid.clone();
                                let summary_for_ctx = commit.summary.clone();
                                let author_for_ctx = commit.author.clone();
                                let ts_for_ctx = commit.timestamp;
                                let current_br = state.current_branch_name().map(ToOwned::to_owned);
                                let time_str = format_timestamp(commit.timestamp);

                                items.push(
                                    h_flex()
                                        .id(("commit-row", commit_idx))
                                        .w_full()
                                        .h(px(ROW_HEIGHT))
                                        .px(px(12.0))
                                        .gap(px(8.0))
                                        .items_center()
                                        .cursor_pointer()
                                        .bg(row_bg)
                                        .when(is_multi_sel, |r| {
                                            r.border_l_2().border_color(rgb(0x3B82F6))
                                        })
                                        .border_b_1()
                                        .border_color(theme.border.opacity(0.25))
                                        .hover(|h| h.bg(theme.secondary.opacity(0.65)))
                                        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                            let ctrl = event.modifiers.control
                                                || event.modifiers.platform;
                                            let shift = event.modifiers.shift;
                                            repo_click.update(cx, |r, cx| {
                                                r.click_commit(
                                                    oid_for_click.clone(),
                                                    ctrl,
                                                    shift,
                                                    cx,
                                                );
                                            });
                                        })
                                        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                            cx.stop_propagation();
                                            let in_multi = {
                                                let r = repo_rclick.read(cx);
                                                commit_multi_count > 1
                                                    && r.selected_commits.contains(&oid_for_ctx)
                                            };
                                            if in_multi {
                                                let (oids, short_oids, summaries) = {
                                                    let r = repo_rclick.read(cx);
                                                    let ordered = r.ordered_selected_commits();
                                                    (
                                                        ordered
                                                            .iter()
                                                            .map(|c| c.oid.clone())
                                                            .collect::<Vec<_>>(),
                                                        ordered
                                                            .iter()
                                                            .map(|c| c.short_oid.clone())
                                                            .collect::<Vec<_>>(),
                                                        ordered
                                                            .iter()
                                                            .map(|c| c.summary.clone())
                                                            .collect::<Vec<_>>(),
                                                    )
                                                };
                                                overlay_rclick.update(cx, |o, cx| {
                                                    o.open_menu(
                                                        ContextMenuKind::MultiCommits {
                                                            position: event.position,
                                                            oids,
                                                            short_oids,
                                                            summaries,
                                                        },
                                                        cx,
                                                    );
                                                });
                                            } else {
                                                repo_rclick.update(cx, |r, cx| {
                                                    r.select_commit(oid_for_ctx.clone(), cx);
                                                });
                                                overlay_rclick.update(cx, |o, cx| {
                                                    o.open_menu(
                                                        ContextMenuKind::Commit {
                                                            position: event.position,
                                                            oid: oid_for_ctx.clone(),
                                                            short_oid: short_for_ctx.clone(),
                                                            summary: summary_for_ctx.clone(),
                                                            author: author_for_ctx.clone(),
                                                            timestamp: ts_for_ctx,
                                                            current_branch: current_br.clone(),
                                                        },
                                                        cx,
                                                    );
                                                });
                                            }
                                        })
                                        .child(render_graph_canvas(graph_row, graph_width, row_bg))
                                        .child(
                                            // 柔和胶囊标签 + 提交标题
                                            h_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .items_center()
                                                .gap(px(6.0))
                                                .overflow_hidden()
                                                .children(commit.refs.iter().map(|b| {
                                                    let el = render_ref_badge(b, is_dark);
                                                    if is_dimmed && !is_selected {
                                                        div().opacity(0.65).child(el)
                                                    } else {
                                                        div().child(el)
                                                    }
                                                }))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(12.5))
                                                        .text_color(summary_color)
                                                        .child(commit.summary.clone()),
                                                ),
                                        )
                                        .child(
                                            // 作者头像 + 作者名
                                            h_flex()
                                                .w(px(145.0))
                                                .flex_none()
                                                .items_center()
                                                .gap(px(6.0))
                                                .overflow_hidden()
                                                .child(if is_dimmed && !is_selected {
                                                    div().opacity(0.65).child(render_author_avatar(
                                                        &commit.author,
                                                        &commit.author_email,
                                                        18.0,
                                                    ))
                                                } else {
                                                    div().child(render_author_avatar(
                                                        &commit.author,
                                                        &commit.author_email,
                                                        18.0,
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(12.5))
                                                        .text_color(meta_color)
                                                        .child(commit.author.clone()),
                                                ),
                                        )
                                        .child(
                                            // 短 Hash
                                            div()
                                                .w(px(74.0))
                                                .flex_none()
                                                .font_family(theme.mono_font_family.clone())
                                                .text_size(px(12.0))
                                                .text_color(meta_color)
                                                .child(commit.short_oid.clone()),
                                        )
                                        .child(
                                            // 时间
                                            div()
                                                .w(px(132.0))
                                                .flex_none()
                                                .text_size(px(12.0))
                                                .text_color(meta_color)
                                                .child(time_str),
                                        ),
                                );
                            }
                            items
                        },
                            )
                            .size_full()
                            .track_scroll(&scroll_handle),
                        )
                        .child(Scrollbar::vertical(&scroll_handle).mode(ScrollbarMode::Always))
                        .into_any_element()
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::{
        GRAPH_LEFT_PAD, GRAPH_RIGHT_PAD, HEADER_GRAPH_MIN_WIDTH, LANE_WIDTH, MAX_GRAPH_LANES,
        graph_column_width, row_graph_width, row_used_lanes,
    };
    use crate::graph::layout::{EdgeKind, GraphEdge, GraphRow};

    #[test]
    fn row_graph_width_hugs_single_lane_commit() {
        let row = GraphRow {
            commit_lane: 0,
            color_index: 0,
            has_incoming_straight: true,
            edges: vec![GraphEdge {
                from_lane: 0,
                to_lane: 0,
                color_index: 0,
                kind: EdgeKind::Straight,
            }],
            max_lanes: 1,
        };
        assert_eq!(row_used_lanes(&row), 1);
        assert_eq!(row_graph_width(&row), GRAPH_LEFT_PAD + LANE_WIDTH + GRAPH_RIGHT_PAD);
    }

    #[test]
    fn row_graph_width_expands_for_edges_and_caps_at_max() {
        let branch_row = GraphRow {
            commit_lane: 0,
            color_index: 0,
            has_incoming_straight: true,
            edges: vec![GraphEdge {
                from_lane: 0,
                to_lane: 2,
                color_index: 1,
                kind: EdgeKind::BranchRight,
            }],
            max_lanes: 3,
        };
        assert_eq!(row_used_lanes(&branch_row), 3);
        assert_eq!(
            row_graph_width(&branch_row),
            GRAPH_LEFT_PAD + 3.0 * LANE_WIDTH + GRAPH_RIGHT_PAD
        );

        let wide_row = GraphRow {
            commit_lane: 25,
            ..Default::default()
        };
        assert_eq!(row_used_lanes(&wide_row), MAX_GRAPH_LANES);
    }

    #[test]
    fn graph_column_width_aligns_all_rows_and_respects_header_min() {
        let single = GraphRow {
            commit_lane: 0,
            ..Default::default()
        };
        let wide = GraphRow {
            commit_lane: 2,
            ..Default::default()
        };
        assert_eq!(
            graph_column_width(std::slice::from_ref(&single)),
            HEADER_GRAPH_MIN_WIDTH
        );
        assert_eq!(
            graph_column_width(&[single, wide.clone()]),
            row_graph_width(&wide)
        );
        assert!(row_graph_width(&wide) > HEADER_GRAPH_MIN_WIDTH);
    }
}
