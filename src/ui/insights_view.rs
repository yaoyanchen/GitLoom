use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::base::SelectableText;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{
    FileInspectorMode, InsightsBranchScope, InsightsDayCell, InsightsRange, RepoInsightsData,
};
use crate::i18n::{fmt1, fmt2, fmt3, s};
use crate::state::repo_state::RepoState;
use crate::ui::avatar::render_author_avatar;

fn format_day_header(strings: &crate::i18n::Strings, cell: &InsightsDayCell) -> String {
    let wd = (cell.weekday as usize).min(strings.insights_weekdays.len() - 1);
    fmt3(
        strings.insights_day_header_fmt,
        &cell.date,
        strings.insights_weekdays[wd],
        cell.count,
    )
}

fn format_hhmm(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%H:%M").to_string()
        })
        .unwrap_or_default()
}

fn heatmap_level(count: usize, max_count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    if max_count <= 4 {
        return count.min(4);
    }
    let ratio = count as f64 / max_count as f64;
    if ratio <= 0.25 {
        1
    } else if ratio <= 0.50 {
        2
    } else if ratio <= 0.75 {
        3
    } else {
        4
    }
}

fn heatmap_cell_color(level: usize, is_dark: bool) -> Hsla {
    if is_dark {
        match level {
            0 => rgb(0x1E2530).into(),
            1 => rgb(0x0E4429).into(),
            2 => rgb(0x006D32).into(),
            3 => rgb(0x26A641).into(),
            _ => rgb(0x39D353).into(),
        }
    } else {
        match level {
            0 => rgb(0xEBEDF0).into(),
            1 => rgb(0x9BE9A8).into(),
            2 => rgb(0x40C463).into(),
            3 => rgb(0x30A14E).into(),
            _ => rgb(0x216E39).into(),
        }
    }
}

/// 渲染「仓库统计 (Insights)」主视图：KPI 概览、52/53 周提交热力图、近 12 周趋势、贡献者与热点文件排行
pub fn render_insights_view(repo: &Entity<RepoState>, cx: &App) -> impl IntoElement {
    let state = repo.read(cx);
    let repo_name = state.display_name();
    let current_branch = state.current_branch_name().unwrap_or("HEAD").to_string();
    let range = state.insights_range;
    let branch_scope = state.insights_branch_scope;
    let author_filter = state.insights_author_filter.clone();
    let insights_error = state.insights_error.clone();
    let selected_day = state.insights_selected_day.clone();
    let selected_week = state.insights_selected_week;
    let is_loading = state.is_loading_insights;
    let is_loading_hotspots = state.is_loading_insights_hotspots;
    let data = state.insights_data.clone();
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let card_bg: Hsla = if is_dark {
        rgb(0x181C23).into()
    } else {
        rgb(0xFFFFFF).into()
    };
    let surface_bg: Hsla = if is_dark {
        rgb(0x12151B).into()
    } else {
        rgb(0xF8FAFC).into()
    };
    let accent_color: Hsla = if is_dark {
        rgb(0x60A5FA).into()
    } else {
        rgb(0x2563EB).into()
    };
    let accent_soft_bg: Hsla = if is_dark {
        rgba(0x1E3A8A66).into()
    } else {
        rgba(0xDBEAFEFF).into()
    };
    let add_color: Hsla = if is_dark {
        rgb(0x4ADE80).into()
    } else {
        rgb(0x15803D).into()
    };
    let del_color: Hsla = if is_dark {
        rgb(0xF87171).into()
    } else {
        rgb(0xDC2626).into()
    };

    let repo_r90 = repo.clone();
    let repo_r1y = repo.clone();
    let repo_rall = repo.clone();
    let repo_scope_all = repo.clone();
    let repo_scope_cur = repo.clone();
    let repo_refresh = repo.clone();
    let repo_retry = repo.clone();
    let repo_clear_author = repo.clone();

    v_flex()
        .id("insights-view-root")
        .size_full()
        .bg(surface_bg)
        // 顶部标题与筛选栏
        .child(
            h_flex()
                .w_full()
                .px(px(16.0))
                .py(px(10.0))
                .bg(theme.background)
                .border_b_1()
                .border_color(theme.border)
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(10.0))
                        .min_w_0()
                        .child(
                            Icon::new(IconName::ChartNoAxesColumn)
                                .size(px(16.0))
                                .text_color(accent_color),
                        )
                        .child(
                            v_flex().gap(px(1.0)).min_w_0().child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .truncate()
                                    .child(fmt1(s().insights_title_fmt, &repo_name)),
                            ),
                        )
                        .when_some(author_filter.clone(), |row, author| {
                            row.child(
                                h_flex()
                                    .id("insights-author-chip")
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(999.0))
                                    .bg(accent_soft_bg)
                                    .border_1()
                                    .border_color(accent_color)
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(11.5))
                                    .text_color(accent_color)
                                    .cursor_pointer()
                                    .on_click(move |_, _, cx| {
                                        repo_clear_author.update(cx, |r, cx| {
                                            r.clear_insights_author_filter(cx);
                                        });
                                    })
                                    .child(fmt1(s().insights_author_chip_fmt, &author))
                                    .child(Icon::new(IconName::Close).size(px(11.0))),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_shrink_0()
                        // 时间范围分段按钮
                        .child(
                            h_flex()
                                .p(px(2.0))
                                .rounded(px(6.0))
                                .bg(theme.secondary)
                                .border_1()
                                .border_color(theme.border)
                                .gap(px(2.0))
                                .child(render_seg_btn(
                                    "insights-range-90d",
                                    s().insights_range_90d.to_string(),
                                    range == InsightsRange::Days90,
                                    theme.background,
                                    theme.foreground,
                                    theme.muted_foreground,
                                    move |cx| {
                                        repo_r90.update(cx, |r, cx| {
                                            r.set_insights_range(InsightsRange::Days90, cx);
                                        });
                                    },
                                ))
                                .child(render_seg_btn(
                                    "insights-range-1y",
                                    s().insights_range_1y.to_string(),
                                    range == InsightsRange::Days365,
                                    theme.background,
                                    theme.foreground,
                                    theme.muted_foreground,
                                    move |cx| {
                                        repo_r1y.update(cx, |r, cx| {
                                            r.set_insights_range(InsightsRange::Days365, cx);
                                        });
                                    },
                                ))
                                .child(render_seg_btn(
                                    "insights-range-all",
                                    s().insights_range_all.to_string(),
                                    range == InsightsRange::All,
                                    theme.background,
                                    theme.foreground,
                                    theme.muted_foreground,
                                    move |cx| {
                                        repo_rall.update(cx, |r, cx| {
                                            r.set_insights_range(InsightsRange::All, cx);
                                        });
                                    },
                                )),
                        )
                        // 分支范围分段按钮
                        .child(
                            h_flex()
                                .p(px(2.0))
                                .rounded(px(6.0))
                                .bg(theme.secondary)
                                .border_1()
                                .border_color(theme.border)
                                .gap(px(2.0))
                                .child(render_seg_btn(
                                    "insights-scope-all",
                                    s().insights_scope_all.to_string(),
                                    branch_scope == InsightsBranchScope::AllBranches,
                                    theme.background,
                                    theme.foreground,
                                    theme.muted_foreground,
                                    move |cx| {
                                        repo_scope_all.update(cx, |r, cx| {
                                            r.set_insights_branch_scope(
                                                InsightsBranchScope::AllBranches,
                                                cx,
                                            );
                                        });
                                    },
                                ))
                                .child(render_seg_btn(
                                    "insights-scope-cur",
                                    fmt1(s().insights_scope_current_fmt, &current_branch),
                                    branch_scope == InsightsBranchScope::CurrentBranch,
                                    theme.background,
                                    theme.foreground,
                                    theme.muted_foreground,
                                    move |cx| {
                                        repo_scope_cur.update(cx, |r, cx| {
                                            r.set_insights_branch_scope(
                                                InsightsBranchScope::CurrentBranch,
                                                cx,
                                            );
                                        });
                                    },
                                )),
                        )
                        // 手动刷新按钮
                        .child(
                            Button::new("insights-refresh-btn")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .label(s().toolbar_refresh)
                                .disabled(is_loading)
                                .on_click(move |_, _, cx| {
                                    repo_refresh.update(cx, |r, cx| {
                                        r.ensure_insights_loaded(true, cx);
                                    });
                                }),
                        ),
                ),
        )
        // 主内容滚动区
        .child(
            v_flex()
                .id("insights-scroll-body")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .p(px(16.0))
                .gap(px(14.0))
                .when(data.is_none(), |body| {
                    let show_error = !is_loading && insights_error.is_some();
                    let message = if is_loading {
                        s().insights_loading.to_string()
                    } else if let Some(err) = &insights_error {
                        fmt1(s().repo_err_load_insights_fmt, err)
                    } else {
                        s().insights_empty.to_string()
                    };
                    let status_color = if show_error {
                        del_color
                    } else {
                        theme.muted_foreground
                    };
                    body.child(
                        v_flex()
                            .w_full()
                            .h(px(260.0))
                            .items_center()
                            .justify_center()
                            .gap(px(12.0))
                            .text_size(px(13.0))
                            .text_color(status_color)
                            .child(message)
                            .when(!is_loading, |box_el| {
                                box_el.child(
                                    Button::new("insights-retry-btn")
                                        .outline()
                                        .xsmall()
                                        .label(s().insights_retry)
                                        .on_click(move |_, _, cx| {
                                            repo_retry.update(cx, |r, cx| {
                                                r.ensure_insights_loaded(true, cx);
                                            });
                                        }),
                                )
                            }),
                    )
                })
                .when_some(data, |body, insights| {
                    body.when(is_loading, |b| {
                        b.child(
                            h_flex()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(accent_soft_bg)
                                .text_size(px(12.0))
                                .text_color(accent_color)
                                .child(s().insights_loading),
                        )
                    })
                    .when(insights.head_oid.is_empty(), |b| {
                        b.child(
                            h_flex()
                                .w_full()
                                .h(px(260.0))
                                .items_center()
                                .justify_center()
                                .text_size(px(13.0))
                                .text_color(theme.muted_foreground)
                                .child(s().insights_empty),
                        )
                    })
                    .when(!insights.head_oid.is_empty(), |b| {
                        b.child(render_kpi_row(
                            &insights,
                            card_bg,
                            theme.border,
                            theme.foreground,
                            theme.muted_foreground,
                            add_color,
                            del_color,
                            is_dark,
                        ))
                        .child(render_heatmap_card(
                            repo,
                            &insights,
                            selected_day.as_deref(),
                            card_bg,
                            theme.border,
                            theme.foreground,
                            theme.muted_foreground,
                            theme.secondary,
                            accent_color,
                            is_dark,
                        ))
                        .child(render_trend_card(
                            repo,
                            &insights,
                            selected_week,
                            card_bg,
                            theme.border,
                            theme.foreground,
                            theme.muted_foreground,
                            theme.secondary,
                            accent_color,
                            accent_soft_bg,
                            is_dark,
                        ))
                        .child(
                            h_flex()
                                .w_full()
                                .items_start()
                                .gap(px(14.0))
                                .child(render_contributors_card(
                                    repo,
                                    &insights,
                                    author_filter.as_deref(),
                                    card_bg,
                                    theme.border,
                                    theme.foreground,
                                    theme.muted_foreground,
                                    theme.secondary,
                                    accent_color,
                                    accent_soft_bg,
                                ))
                                .child(render_hotspots_card(
                                    repo,
                                    &insights,
                                    is_loading_hotspots,
                                    card_bg,
                                    theme.border,
                                    theme.foreground,
                                    theme.muted_foreground,
                                    theme.secondary,
                                    accent_color,
                                    add_color,
                                    del_color,
                                )),
                        )
                    })
                }),
        )
}

fn render_seg_btn(
    id: &'static str,
    label: String,
    active: bool,
    active_bg: Hsla,
    active_fg: Hsla,
    inactive_fg: Hsla,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(4.5))
        .text_size(px(11.5))
        .cursor_pointer()
        .when(active, |el| {
            el.bg(active_bg)
                .text_color(active_fg)
                .font_weight(FontWeight::MEDIUM)
                .shadow_xs()
        })
        .when(!active, |el| el.text_color(inactive_fg))
        .on_click(move |_, _, cx| on_click(cx))
        .child(div().max_w(px(200.0)).truncate().child(label))
}

#[allow(clippy::too_many_arguments)]
fn render_kpi_row(
    data: &RepoInsightsData,
    card_bg: Hsla,
    border: Hsla,
    fg: Hsla,
    muted: Hsla,
    add_color: Hsla,
    del_color: Hsla,
    is_dark: bool,
) -> impl IntoElement {
    let commits_sub = if data.range == InsightsRange::All {
        s().insights_kpi_commits_all_sub.to_string()
    } else {
        fmt1(s().insights_kpi_commits_sub_fmt, data.window_days)
    };
    let active_rate =
        crate::git::reader::compute_insights_active_rate_pct(data.active_days, data.window_days);
    let avg_text = format!("{:.1}", data.avg_weekly_12w);

    h_flex()
        .w_full()
        .gap(px(12.0))
        // KPI 1: 区间总提交
        .child(kpi_card(
            card_bg,
            border,
            muted,
            s().insights_kpi_commits,
            h_flex().items_baseline().gap(px(4.0)).child(
                div()
                    .text_size(px(22.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(fg)
                    .child(data.total_commits.to_string()),
            ),
            commits_sub,
        ))
        // KPI 2: 连续提交天数
        .child(kpi_card(
            card_bg,
            border,
            muted,
            s().insights_kpi_streak,
            h_flex()
                .items_baseline()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(data.current_streak.to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(s().insights_kpi_days_unit),
                ),
            fmt1(s().insights_kpi_longest_streak_fmt, data.longest_streak),
        ))
        // KPI 3: 活跃天数
        .child(kpi_card(
            card_bg,
            border,
            muted,
            s().insights_kpi_active_days,
            h_flex()
                .items_baseline()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(data.active_days.to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(s().insights_kpi_days_unit),
                ),
            fmt1(s().insights_kpi_active_rate_fmt, active_rate),
        ))
        // KPI 4: 近 12 周周均
        .child(kpi_card(
            card_bg,
            border,
            muted,
            s().insights_kpi_velocity,
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(avg_text),
                )
                .when_some(data.velocity_delta_pct, |row, delta| {
                    let (badge_bg, badge_fg, label): (Hsla, Hsla, String) = if delta > 0 {
                        (
                            if is_dark {
                                rgba(0x14532D88).into()
                            } else {
                                rgba(0xDCFCE7FF).into()
                            },
                            add_color,
                            format!("+{delta}%"),
                        )
                    } else if delta < 0 {
                        (
                            if is_dark {
                                rgba(0x7F1D1D88).into()
                            } else {
                                rgba(0xFEE2E2FF).into()
                            },
                            del_color,
                            format!("{delta}%"),
                        )
                    } else {
                        (
                            if is_dark {
                                rgba(0x33415588).into()
                            } else {
                                rgba(0xF1F5F9FF).into()
                            },
                            muted,
                            "0%".to_string(),
                        )
                    };
                    row.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(999.0))
                            .bg(badge_bg)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(badge_fg)
                            .child(label),
                    )
                }),
            s().insights_kpi_velocity_sub.to_string(),
        ))
}

fn kpi_card(
    card_bg: Hsla,
    border: Hsla,
    muted: Hsla,
    title: &'static str,
    value_el: impl IntoElement,
    sub: String,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .gap(px(4.0))
        .child(div().text_size(px(11.5)).text_color(muted).child(title))
        .child(value_el)
        .child(div().text_size(px(11.0)).text_color(muted).child(sub))
}

#[allow(clippy::too_many_arguments)]
fn render_heatmap_card(
    repo: &Entity<RepoState>,
    data: &RepoInsightsData,
    selected_day: Option<&str>,
    card_bg: Hsla,
    border: Hsla,
    fg: Hsla,
    muted: Hsla,
    secondary_bg: Hsla,
    accent: Hsla,
    is_dark: bool,
) -> impl IntoElement {
    // 按周日对齐分列（每列 7 行）
    let mut columns: Vec<[Option<&InsightsDayCell>; 7]> = Vec::new();
    let mut cur_col: [Option<&InsightsDayCell>; 7] = [None; 7];
    let mut has_any_in_col = false;
    for cell in &data.heatmap_days {
        let wd = (cell.weekday as usize).min(6);
        if wd == 0 && has_any_in_col {
            columns.push(cur_col);
            cur_col = [None; 7];
        }
        cur_col[wd] = Some(cell);
        has_any_in_col = true;
    }
    if has_any_in_col {
        columns.push(cur_col);
    }

    let max_day_count = data.heatmap_days.iter().map(|c| c.count).max().unwrap_or(0);

    // 月份标签：列距 >= 3 防止首尾短月重叠
    let cell_size = 12.0_f32;
    let cell_gap = 3.0_f32;
    let col_step = cell_size + cell_gap;
    let mut month_labels: Vec<(usize, &'static str)> = Vec::new();
    let mut prev_month: Option<u32> = None;
    let mut last_label_col: Option<usize> = None;
    let months = s().insights_months;
    for (col_idx, col) in columns.iter().enumerate() {
        if let Some(first_cell) = col.iter().flatten().next() {
            let month_changed = prev_month != Some(first_cell.month);
            if month_changed {
                prev_month = Some(first_cell.month);
                if last_label_col.is_none_or(|prev| col_idx >= prev + 3) {
                    let m_idx = (first_cell.month.saturating_sub(1) as usize).min(11);
                    month_labels.push((col_idx, months[m_idx]));
                    last_label_col = Some(col_idx);
                }
            }
        }
    }

    let total_grid_w = (columns.len() as f32 * col_step).max(120.0);
    let weekdays = s().insights_weekdays;
    let selected_cell = selected_day.and_then(|d| data.heatmap_days.iter().find(|c| c.date == d));
    let repo_collapse = repo.clone();

    v_flex()
        .w_full()
        .p(px(14.0))
        .rounded(px(8.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .gap(px(10.0))
        // 卡片标题 + 图例
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    h_flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(s().insights_heatmap_title),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(s().insights_heatmap_hint),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(s().insights_heatmap_less)
                        .children((0..=4).map(|lv| {
                            div()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded(px(2.0))
                                .bg(heatmap_cell_color(lv, is_dark))
                        }))
                        .child(s().insights_heatmap_more),
                ),
        )
        // 热力图主体（窄屏允许横向滚动）
        .child(
            div()
                .id("insights-heatmap-scroll")
                .w_full()
                .overflow_x_scroll()
                .pb(px(4.0))
                .child(
                    v_flex()
                        .gap(px(4.0))
                        // 月份标签行
                        .child(
                            h_flex()
                                .items_center()
                                .child(div().w(px(30.0)).flex_shrink_0())
                                .child(div().relative().w(px(total_grid_w)).h(px(15.0)).children(
                                    month_labels.into_iter().map(|(col_idx, label)| {
                                        div()
                                            .absolute()
                                            .left(px(col_idx as f32 * col_step))
                                            .top(px(0.0))
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .whitespace_nowrap()
                                            .child(label)
                                    }),
                                )),
                        )
                        // 星期标签 + 53 列方块
                        .child(
                            h_flex()
                                .items_start()
                                .child(
                                    v_flex()
                                        .w(px(30.0))
                                        .flex_shrink_0()
                                        .gap(px(cell_gap))
                                        .children((0..7).map(|wd| {
                                            let lbl = if wd == 1 || wd == 3 || wd == 5 {
                                                weekdays[wd]
                                            } else {
                                                ""
                                            };
                                            div()
                                                .h(px(cell_size))
                                                .flex()
                                                .items_center()
                                                .text_size(px(10.0))
                                                .text_color(muted)
                                                .child(lbl)
                                        })),
                                )
                                .child(h_flex().gap(px(cell_gap)).children(
                                    columns.into_iter().enumerate().map(|(col_idx, col)| {
                                        v_flex().gap(px(cell_gap)).children(
                                            col.into_iter().enumerate().map(
                                                move |(wd, maybe_cell)| {
                                                    if let Some(cell) = maybe_cell {
                                                        let lv = heatmap_level(
                                                            cell.count,
                                                            max_day_count,
                                                        );
                                                        let is_selected = selected_day
                                                            == Some(cell.date.as_str());
                                                        let repo_click = repo.clone();
                                                        let date_str = cell.date.clone();
                                                        div()
                                                            .id(("hm-cell", col_idx * 7 + wd))
                                                            .w(px(cell_size))
                                                            .h(px(cell_size))
                                                            .rounded(px(2.5))
                                                            .bg(heatmap_cell_color(lv, is_dark))
                                                            .cursor_pointer()
                                                            .when(is_selected, |el| {
                                                                el.border_2().border_color(accent)
                                                            })
                                                            .hover(|h| {
                                                                h.border_1().border_color(fg)
                                                            })
                                                            .on_click(move |_, _, cx| {
                                                                repo_click.update(cx, |r, cx| {
                                                                    r.select_insights_day(
                                                                        Some(date_str.clone()),
                                                                        cx,
                                                                    );
                                                                });
                                                            })
                                                            .into_any_element()
                                                    } else {
                                                        div()
                                                            .w(px(cell_size))
                                                            .h(px(cell_size))
                                                            .into_any_element()
                                                    }
                                                },
                                            ),
                                        )
                                    }),
                                )),
                        ),
                ),
        )
        // 底部提示
        .child(
            div()
                .text_size(px(11.0))
                .text_color(muted)
                .child(s().insights_heatmap_footer_tip),
        )
        // 展开的单日提交明细抽屉
        .when_some(selected_cell, |card, cell| {
            let shown_commits = cell.commits.iter().take(12).collect::<Vec<_>>();
            let remaining = cell.count.saturating_sub(shown_commits.len());
            card.child(
                v_flex()
                    .w_full()
                    .mt(px(4.0))
                    .p(px(10.0))
                    .rounded(px(6.0))
                    .bg(secondary_bg)
                    .border_1()
                    .border_color(border)
                    .gap(px(6.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(format_day_header(s(), cell)),
                            )
                            .child(
                                Button::new("insights-day-collapse")
                                    .ghost()
                                    .xsmall()
                                    .label(s().insights_collapse)
                                    .on_click(move |_, _, cx| {
                                        repo_collapse.update(cx, |r, cx| {
                                            r.select_insights_day(None, cx);
                                        });
                                    }),
                            ),
                    )
                    .when(shown_commits.is_empty(), |box_el| {
                        box_el.child(
                            div()
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child(s().insights_day_empty),
                        )
                    })
                    .children(shown_commits.into_iter().enumerate().map(|(i, c)| {
                        let repo_jump = repo.clone();
                        let oid = c.oid.clone();
                        let hhmm = format_hhmm(c.timestamp);
                        h_flex()
                            .id(("insights-day-commit", i))
                            .w_full()
                            .px(px(6.0))
                            .py(px(4.0))
                            .rounded(px(4.0))
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|h| h.bg(card_bg))
                            .on_click(move |_, _, cx| {
                                repo_jump.update(cx, |r, cx| {
                                    r.jump_from_insights_to_commit(oid.clone(), cx);
                                });
                            })
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(card_bg)
                                    .border_1()
                                    .border_color(border)
                                    .font_family("Consolas")
                                    .text_size(px(11.0))
                                    .text_color(accent)
                                    .flex_shrink_0()
                                    .child(c.short_oid.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .text_color(fg)
                                    .truncate()
                                    .child(c.summary.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .flex_shrink_0()
                                    .child(c.author.clone()),
                            )
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .flex_shrink_0()
                                    .child(hhmm),
                            )
                    }))
                    .when(remaining > 0, |box_el| {
                        box_el.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(fmt1(s().insights_day_more_fmt, remaining)),
                        )
                    }),
            )
        })
}

#[allow(clippy::too_many_arguments)]
fn render_trend_card(
    repo: &Entity<RepoState>,
    data: &RepoInsightsData,
    selected_week: Option<usize>,
    card_bg: Hsla,
    border: Hsla,
    fg: Hsla,
    muted: Hsla,
    secondary_bg: Hsla,
    accent: Hsla,
    accent_soft_bg: Hsla,
    is_dark: bool,
) -> impl IntoElement {
    let total_12w: usize = data.weekly_trend.iter().map(|w| w.count).sum();
    let max_week = data
        .weekly_trend
        .iter()
        .map(|w| w.count)
        .max()
        .unwrap_or(0)
        .max(1);
    let avg_str = format!("{:.1}", data.avg_weekly_12w);
    let selected_point = selected_week.and_then(|idx| data.weekly_trend.get(idx));

    let bar_normal: Hsla = if is_dark {
        rgba(0x3B82F6AA).into()
    } else {
        rgba(0x3B82F6CC).into()
    };
    let bar_zero: Hsla = if is_dark {
        rgb(0x272E3B).into()
    } else {
        rgb(0xE2E8F0).into()
    };

    v_flex()
        .w_full()
        .p(px(14.0))
        .rounded(px(8.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .gap(px(10.0))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    h_flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(s().insights_trend_title),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(s().insights_trend_hint),
                        ),
                )
                .child(div().text_size(px(11.5)).text_color(muted).child(fmt2(
                    s().insights_trend_summary_fmt,
                    total_12w,
                    &avg_str,
                ))),
        )
        // 12 柱状图
        .child(
            h_flex()
                .w_full()
                .h(px(138.0))
                .items_end()
                .gap(px(8.0))
                .pt(px(8.0))
                .children(data.weekly_trend.iter().enumerate().map(|(idx, wk)| {
                    let bar_h = if wk.count == 0 {
                        3.0_f32
                    } else {
                        ((wk.count as f32 / max_week as f32) * 92.0).max(6.0)
                    };
                    let is_selected = selected_week == Some(idx);
                    let is_latest = wk.weeks_ago == 0;
                    let week_label = if is_latest {
                        s().insights_trend_this_week.to_string()
                    } else {
                        fmt1(s().insights_trend_weeks_ago_fmt, wk.weeks_ago)
                    };
                    let repo_click = repo.clone();
                    let bar_bg = if wk.count == 0 {
                        bar_zero
                    } else if is_selected || is_latest {
                        accent
                    } else {
                        bar_normal
                    };

                    v_flex()
                        .id(("insights-week-bar", idx))
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_end()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            repo_click.update(cx, |r, cx| {
                                r.select_insights_week(Some(idx), cx);
                            });
                        })
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(if is_selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if is_selected { accent } else { muted })
                                .child(wk.count.to_string()),
                        )
                        .child(
                            div()
                                .w_full()
                                .max_w(px(36.0))
                                .h(px(bar_h))
                                .rounded_t(px(4.0))
                                .bg(bar_bg)
                                .when(is_selected, |b| b.border_2().border_color(fg)),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(if is_selected || is_latest { fg } else { muted })
                                .whitespace_nowrap()
                                .child(week_label),
                        )
                })),
        )
        .when_some(selected_point, |card, wk| {
            card.child(
                h_flex()
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .bg(accent_soft_bg)
                    .border_1()
                    .border_color(secondary_bg)
                    .text_size(px(11.5))
                    .text_color(accent)
                    .child(fmt3(
                        s().insights_trend_week_selected_fmt,
                        &wk.start_label,
                        &wk.end_label,
                        wk.count,
                    )),
            )
        })
}

#[allow(clippy::too_many_arguments)]
fn render_contributors_card(
    repo: &Entity<RepoState>,
    data: &RepoInsightsData,
    active_author: Option<&str>,
    card_bg: Hsla,
    border: Hsla,
    fg: Hsla,
    muted: Hsla,
    secondary_bg: Hsla,
    accent: Hsla,
    accent_soft_bg: Hsla,
) -> impl IntoElement {
    let max_commits = data
        .contributors
        .iter()
        .map(|c| c.commits)
        .max()
        .unwrap_or(1)
        .max(1);
    let total_all: usize = data.contributors_total_commits.max(1);

    v_flex()
        .flex_1()
        .min_w_0()
        .p(px(14.0))
        .rounded(px(8.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .gap(px(10.0))
        .child(
            v_flex()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(s().insights_contributors_title),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(s().insights_contributors_hint),
                ),
        )
        .when(data.contributors.is_empty(), |card| {
            card.child(
                div()
                    .py(px(16.0))
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(s().insights_contributors_empty),
            )
        })
        .children(
            data.contributors
                .iter()
                .take(12)
                .enumerate()
                .map(|(idx, c)| {
                    let is_active = active_author.is_some_and(|a| a.eq_ignore_ascii_case(&c.name));
                    let share_pct =
                        ((c.commits as f64 / total_all as f64) * 100.0).round() as usize;
                    let bar_ratio = (c.commits as f32 / max_commits as f32).clamp(0.03, 1.0);
                    let repo_toggle = repo.clone();
                    let repo_jump = repo.clone();
                    let name_toggle = c.name.clone();
                    let name_jump = c.name.clone();

                    v_flex()
                        .id(("insights-contributor-row", idx))
                        .w_full()
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .gap(px(5.0))
                        .cursor_pointer()
                        .when(is_active, |el| {
                            el.bg(accent_soft_bg).border_1().border_color(accent)
                        })
                        .when(!is_active, |el| el.hover(|h| h.bg(secondary_bg)))
                        .on_click(move |_, _, cx| {
                            repo_toggle.update(cx, |r, cx| {
                                r.toggle_insights_author_filter(name_toggle.clone(), cx);
                            });
                        })
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .min_w_0()
                                        .flex_1()
                                        .child(render_author_avatar(&c.name, &c.email, 22.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if is_active { accent } else { fg })
                                                .truncate()
                                                .child(c.name.clone()),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .flex_shrink_0()
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("{} ({share_pct}%)", c.commits)),
                                        )
                                        .child(
                                            Button::new(("insights-author-jump", idx))
                                                .ghost()
                                                .xsmall()
                                                .label(s().insights_filter_in_commits)
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    repo_jump.update(cx, |r, cx| {
                                                        r.jump_from_insights_to_author(
                                                            name_jump.clone(),
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(4.0))
                                .rounded(px(2.0))
                                .bg(secondary_bg)
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(bar_ratio))
                                        .rounded(px(2.0))
                                        .bg(accent),
                                ),
                        )
                }),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_hotspots_card(
    repo: &Entity<RepoState>,
    data: &RepoInsightsData,
    is_loading_hotspots: bool,
    card_bg: Hsla,
    border: Hsla,
    fg: Hsla,
    muted: Hsla,
    secondary_bg: Hsla,
    accent: Hsla,
    add_color: Hsla,
    del_color: Hsla,
) -> impl IntoElement {
    let max_touches = data
        .hotspots
        .iter()
        .map(|h| h.touches)
        .max()
        .unwrap_or(1)
        .max(1);
    let hint = if is_loading_hotspots && data.hotspots.is_empty() {
        s().insights_hotspots_loading.to_string()
    } else if data.hotspot_truncated {
        fmt1(
            s().insights_hotspots_truncated_hint_fmt,
            data.hotspot_commits_scanned,
        )
    } else {
        fmt1(s().insights_hotspots_hint_fmt, data.hotspot_commits_scanned)
    };

    v_flex()
        .flex_1()
        .min_w_0()
        .p(px(14.0))
        .rounded(px(8.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .gap(px(10.0))
        .child(
            v_flex()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(s().insights_hotspots_title),
                )
                .child(div().text_size(px(11.0)).text_color(muted).child(hint)),
        )
        .when(data.hotspots.is_empty(), |card| {
            card.child(
                div()
                    .py(px(16.0))
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(if is_loading_hotspots {
                        s().insights_hotspots_loading
                    } else {
                        s().insights_hotspots_empty
                    }),
            )
        })
        .children(data.hotspots.iter().take(15).enumerate().map(|(idx, h)| {
            let bar_ratio = (h.touches as f32 / max_touches as f32).clamp(0.03, 1.0);
            let repo_hist = repo.clone();
            let repo_blame = repo.clone();
            let path_hist = h.path.clone();
            let path_blame = h.path.clone();

            v_flex()
                .id(("insights-hotspot-row", idx))
                .w_full()
                .p(px(8.0))
                .rounded(px(6.0))
                .gap(px(5.0))
                .hover(|el| el.bg(secondary_bg))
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
                                .font_family("Consolas")
                                .text_size(px(11.5))
                                .text_color(fg)
                                .truncate()
                                .child(SelectableText::new(
                                    ("insights-hotspot-path", idx),
                                    h.path.clone(),
                                )),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(fmt1(s().insights_hotspots_touches_fmt, h.touches)),
                                )
                                .when(h.additions > 0 || h.deletions > 0, |row| {
                                    row.child(
                                        h_flex()
                                            .gap(px(4.0))
                                            .font_family("Consolas")
                                            .text_size(px(10.5))
                                            .child(
                                                div()
                                                    .text_color(add_color)
                                                    .child(format!("+{}", h.additions)),
                                            )
                                            .child(
                                                div()
                                                    .text_color(del_color)
                                                    .child(format!("-{}", h.deletions)),
                                            ),
                                    )
                                })
                                .child(
                                    Button::new(("insights-hotspot-hist", idx))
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
                                    Button::new(("insights-hotspot-blame", idx))
                                        .ghost()
                                        .xsmall()
                                        .label("Blame")
                                        .on_click(move |_, _, cx| {
                                            repo_blame.update(cx, |r, cx| {
                                                r.open_file_inspector(
                                                    path_blame.clone(),
                                                    None,
                                                    FileInspectorMode::Blame,
                                                    cx,
                                                );
                                            });
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(secondary_bg)
                        .child(
                            div()
                                .h_full()
                                .w(relative(bar_ratio))
                                .rounded(px(2.0))
                                .bg(accent),
                        ),
                )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    #[core::prelude::v1::test]
    fn test_format_day_header_uses_date_weekday_and_count() {
        let cell = InsightsDayCell {
            date: "2026-12-28".to_string(),
            month: 12,
            day: 28,
            weekday: 1,
            days_ago: 0,
            count: 3,
            commits: Vec::new(),
        };
        assert_eq!(
            format_day_header(Language::ZhCn.strings(), &cell),
            "2026-12-28（周一）· 共 3 次提交"
        );
        assert_eq!(
            format_day_header(Language::EnUs.strings(), &cell),
            "2026-12-28 (Mon) · 3 commit(s)"
        );
    }
}
