use std::collections::HashMap;

use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::{BranchInfo, CommitSummary};
use crate::i18n::{fmt1, s};
use crate::state::repo_state::RepoState;
use crate::ui::command_palette::fuzzy_match_score;
use crate::ui::context_menu::{UiOverlayState, request_checkout_branch};

/// 快速切换分支弹窗状态（Ctrl+B 或点击顶部中央分支胶囊）
#[derive(Clone, Debug)]
pub struct BranchSwitcherState {
    pub query: String,
    pub selected_index: usize,
    pub scroll_handle: UniformListScrollHandle,
}

impl Default for BranchSwitcherState {
    fn default() -> Self {
        Self {
            query: String::new(),
            selected_index: 0,
            scroll_handle: UniformListScrollHandle::new(),
        }
    }
}

impl BranchSwitcherState {
    pub fn move_selection(&mut self, next_index: usize) {
        self.selected_index = next_index;
        self.scroll_handle
            .scroll_to_item(next_index, ScrollStrategy::Nearest);
    }
}

#[derive(Clone, Debug)]
pub struct BranchSwitcherItem {
    pub name: String,
    pub is_remote: bool,
    pub is_head: bool,
    pub ahead: usize,
    pub behind: usize,
    pub last_commit_time: Option<i64>,
    pub last_commit_summary: Option<String>,
}

/// 格式化相对时间（用于快速分支列表右侧展示）
pub fn format_relative_time(t: &crate::i18n::Strings, ts: i64, now_ts: i64) -> String {
    let diff = now_ts.saturating_sub(ts);
    if diff < 60 {
        t.time_just_now.to_string()
    } else if diff < 3600 {
        fmt1(t.time_mins_ago_fmt, diff / 60)
    } else if diff < 86_400 {
        fmt1(t.time_hours_ago_fmt, diff / 3600)
    } else if diff < 86_400 * 30 {
        fmt1(t.time_days_ago_fmt, diff / 86_400)
    } else {
        DateTime::from_timestamp(ts, 0)
            .map(|utc| {
                let local: DateTime<Local> = utc.with_timezone(&Local);
                local.format("%Y-%m-%d").to_string()
            })
            .unwrap_or_default()
    }
}

/// 从分支元数据与提交历史构建有序候选分支列表（优先使用 BranchInfo 自带的 tip 时间与摘要，
/// 避免在「当前分支」筛选或超 2 万条提交上限时丢失其他分支信息）
pub fn build_branch_switcher_items_from_data(
    branches: &[BranchInfo],
    commits: &[CommitSummary],
) -> Vec<BranchSwitcherItem> {
    let commit_map: HashMap<&str, (i64, &str)> = commits
        .iter()
        .map(|c| (c.oid.as_str(), (c.timestamp, c.summary.as_str())))
        .collect();

    let mut items: Vec<BranchSwitcherItem> = branches
        .iter()
        .map(|b| {
            let fallback = commit_map.get(b.target_oid.as_str()).copied();
            let ts = b.tip_time.or_else(|| fallback.map(|(t, _)| t));
            let summary = b
                .tip_summary
                .clone()
                .or_else(|| fallback.map(|(_, s)| s.to_string()));
            BranchSwitcherItem {
                name: b.name.clone(),
                is_remote: b.is_remote,
                is_head: b.is_head,
                ahead: b.ahead,
                behind: b.behind,
                last_commit_time: ts,
                last_commit_summary: summary,
            }
        })
        .collect();

    items.sort_by(|a, b| {
        b.is_head
            .cmp(&a.is_head)
            .then_with(|| a.is_remote.cmp(&b.is_remote))
            .then_with(|| b.last_commit_time.cmp(&a.last_commit_time))
            .then_with(|| a.name.cmp(&b.name))
    });
    items
}

/// 从仓库状态构建有序候选分支列表（HEAD 置顶 -> 本地分支按最近提交时间倒序 -> 远端分支）
pub fn build_branch_switcher_items(repo: &Entity<RepoState>, cx: &App) -> Vec<BranchSwitcherItem> {
    let state = repo.read(cx);
    build_branch_switcher_items_from_data(&state.branches, &state.commits)
}

/// 按模糊搜索关键词过滤并排序分支列表
pub fn filter_branch_switcher_items(
    items: Vec<BranchSwitcherItem>,
    query: &str,
) -> Vec<BranchSwitcherItem> {
    let q = query.trim();
    if q.is_empty() {
        return items;
    }
    let mut scored: Vec<(usize, BranchSwitcherItem)> = items
        .into_iter()
        .filter_map(|item| {
            let hay = match &item.last_commit_summary {
                Some(s) => format!("{} {}", item.name, s),
                None => item.name.clone(),
            };
            let score = fuzzy_match_score(&item.name, q)
                .map(|s| s + 500)
                .or_else(|| fuzzy_match_score(&hay, q))?;
            // 本地分支略微优先于同名远端分支
            let bonus = if item.is_remote { 0 } else { 50 };
            Some((score + bonus, item))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.is_head.cmp(&a.1.is_head))
            .then_with(|| a.1.name.cmp(&b.1.name))
    });
    scored.into_iter().map(|(_, item)| item).collect()
}

/// 执行选中分支的检出动作（自动关闭弹窗并触发脏工作区检查）
pub fn execute_branch_switch(
    item: &BranchSwitcherItem,
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &mut App,
) {
    overlay.update(cx, |o, cx| o.close_branch_switcher(cx));
    if item.is_head {
        return;
    }
    request_checkout_branch(overlay, repo, item.name.clone(), item.is_remote, cx);
}

/// 渲染快速切换分支弹窗（Ctrl+B / 点击顶部中央分支胶囊）
pub fn render_branch_switcher_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    switcher_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let state = overlay.read(cx).branch_switcher.clone()?;
    let all_items = build_branch_switcher_items(repo, cx);
    let filtered = filter_branch_switcher_items(all_items, &state.query);
    let selected_idx = if filtered.is_empty() {
        0
    } else {
        state.selected_index.min(filtered.len() - 1)
    };
    let now_ts = Local::now().timestamp();

    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let active_row_bg = if is_dark {
        rgba(0x1E3A8A88)
    } else {
        rgba(0xDBEAFEFF)
    };
    let head_badge_bg = if is_dark {
        rgba(0x14532D88)
    } else {
        rgba(0xDCFCE7FF)
    };
    let head_badge_fg = if is_dark {
        rgb(0x86EFAC)
    } else {
        rgb(0x15803D)
    };
    let remote_badge_bg = if is_dark {
        rgba(0x1E293BFF)
    } else {
        rgba(0xF1F5F9FF)
    };
    let ov_backdrop = overlay.clone();

    Some(
        div()
            .id("tine-branch-switcher-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000055))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(72.0))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                ov_backdrop.update(cx, |o, cx| o.close_branch_switcher(cx));
            })
            .child(
                v_flex()
                    .id("tine-branch-switcher-card")
                    .w(px(560.0))
                    .max_h(px(440.0))
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .gap(px(8.0))
                            .items_center()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(
                                Icon::new(IconName::GitBranch)
                                    .size(px(15.0))
                                    .text_color(theme.muted_foreground),
                            )
                            .child(div().flex_1().child(Input::new(switcher_input).small()))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.secondary)
                                    .text_size(px(10.5))
                                    .text_color(theme.muted_foreground)
                                    .child("Ctrl+B"),
                            ),
                    )
                    .child({
                        let item_count = filtered.len();
                        let list_h = if item_count == 0 {
                            76.0
                        } else {
                            (item_count as f32 * 44.0 + 12.0).min(340.0)
                        };
                        let filtered_list = std::rc::Rc::new(filtered);
                        let ov_list = overlay.clone();
                        let repo_list = repo.clone();
                        let scroll_handle = state.scroll_handle.clone();

                        div()
                            .id("tine-branch-switcher-list")
                            .w_full()
                            .h(px(list_h))
                            .p(px(6.0))
                            .child(if item_count == 0 {
                                div()
                                    .w_full()
                                    .py(px(24.0))
                                    .text_center()
                                    .text_size(px(12.5))
                                    .text_color(theme.muted_foreground)
                                    .child(s().switcher_no_matches)
                                    .into_any_element()
                            } else {
                                uniform_list(
                                    "tine-branch-switcher-uniform-list",
                                    item_count,
                                    move |range, _window, cx| {
                                        let theme = cx.theme();
                                        let mut rows = Vec::with_capacity(range.len());
                                        for idx in range {
                                            let Some(item) = filtered_list.get(idx) else {
                                                continue;
                                            };
                                            let is_sel = idx == selected_idx;
                                            let ov_run = ov_list.clone();
                                            let repo_run = repo_list.clone();
                                            let item_run = item.clone();
                                            let rel_time = item
                                                .last_commit_time
                                                .map(|ts| format_relative_time(s(), ts, now_ts));

                                            rows.push(
                                                div().w_full().h(px(44.0)).pb(px(2.0)).child(
                                                    h_flex()
                                                        .id(("branch-switcher-item", idx))
                                                        .size_full()
                                                        .px(px(10.0))
                                                        .gap(px(8.0))
                                                        .rounded(px(6.0))
                                                        .items_center()
                                                        .justify_between()
                                                        .cursor_pointer()
                                                        .when(is_sel, |r| r.bg(active_row_bg))
                                                        .when(!is_sel, |r| {
                                                            r.hover(|h| h.bg(theme.secondary))
                                                        })
                                                        .on_click(move |_, _, cx| {
                                                            execute_branch_switch(
                                                                &item_run, &ov_run, &repo_run, cx,
                                                            );
                                                        })
                                                        .child(
                                                            h_flex()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .items_center()
                                                                .gap(px(7.0))
                                                                .child(
                                                                    Icon::new(if item.is_head {
                                                                        IconName::Check
                                                                    } else if item.is_remote {
                                                                        IconName::Globe
                                                                    } else {
                                                                        IconName::GitBranch
                                                                    })
                                                                    .size(px(13.0))
                                                                    .text_color(if item.is_head {
                                                                        Hsla::from(rgb(0x16A34A))
                                                                    } else {
                                                                        theme.muted_foreground
                                                                    }),
                                                                )
                                                                .child(
                                                                    v_flex()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .gap(px(1.0))
                                                                        .child(
                                                                            h_flex()
                                                                                .items_center()
                                                                                .gap(px(6.0))
                                                                                .child(
                                                                                    div()
                                                                                        .truncate()
                                                                                        .text_size(px(
                                                                                            13.0,
                                                                                        ))
                                                                                        .font_weight(
                                                                                            if item
                                                                                                .is_head
                                                                                            {
                                                                                                FontWeight::SEMIBOLD
                                                                                            } else {
                                                                                                FontWeight::NORMAL
                                                                                            },
                                                                                        )
                                                                                        .text_color(
                                                                                            theme
                                                                                                .foreground,
                                                                                        )
                                                                                        .child(
                                                                                            item.name
                                                                                                .clone(),
                                                                                        ),
                                                                                )
                                                                                .when(
                                                                                    item.is_head,
                                                                                    |r| {
                                                                                        r.child(
                                                                                            div()
                                                                                                .flex_none()
                                                                                                .px(px(5.0))
                                                                                                .py(px(1.0))
                                                                                                .rounded(px(4.0))
                                                                                                .bg(head_badge_bg)
                                                                                                .text_size(px(10.5))
                                                                                                .font_weight(FontWeight::MEDIUM)
                                                                                                .text_color(head_badge_fg)
                                                                                                .child(s().switcher_current_head),
                                                                                        )
                                                                                    },
                                                                                )
                                                                                .when(
                                                                                    item.is_remote,
                                                                                    |r| {
                                                                                        r.child(
                                                                                            div()
                                                                                                .flex_none()
                                                                                                .px(px(5.0))
                                                                                                .py(px(1.0))
                                                                                                .rounded(px(4.0))
                                                                                                .bg(remote_badge_bg)
                                                                                                .text_size(px(10.5))
                                                                                                .text_color(theme.muted_foreground)
                                                                                                .child(s().switcher_remote_badge),
                                                                                        )
                                                                                    },
                                                                                ),
                                                                        )
                                                                        .when_some(
                                                                            item.last_commit_summary
                                                                                .clone(),
                                                                            |col, summary| {
                                                                                col.child(
                                                                                    div()
                                                                                        .truncate()
                                                                                        .text_size(px(
                                                                                            11.5,
                                                                                        ))
                                                                                        .text_color(
                                                                                            theme
                                                                                                .muted_foreground,
                                                                                        )
                                                                                        .child(
                                                                                            summary,
                                                                                        ),
                                                                                )
                                                                            },
                                                                        ),
                                                                ),
                                                        )
                                                        .child(
                                                            h_flex()
                                                                .flex_none()
                                                                .items_center()
                                                                .gap(px(8.0))
                                                                .when(
                                                                    item.ahead > 0
                                                                        || item.behind > 0,
                                                                    |r| {
                                                                        r.child(
                                                                            h_flex()
                                                                                .gap(px(4.0))
                                                                                .font_family(
                                                                                    theme
                                                                                        .mono_font_family
                                                                                        .clone(),
                                                                                )
                                                                                .text_size(px(11.5))
                                                                                .when(
                                                                                    item.ahead > 0,
                                                                                    |row| {
                                                                                        row.child(
                                                                                            div()
                                                                                                .text_color(rgb(0x16A34A))
                                                                                                .child(format!("↑{}", item.ahead)),
                                                                                        )
                                                                                    },
                                                                                )
                                                                                .when(
                                                                                    item.behind > 0,
                                                                                    |row| {
                                                                                        row.child(
                                                                                            div()
                                                                                                .text_color(rgb(0x3B82F6))
                                                                                                .child(format!("↓{}", item.behind)),
                                                                                        )
                                                                                    },
                                                                                ),
                                                                        )
                                                                    },
                                                                )
                                                                .when_some(rel_time, |r, t| {
                                                                    r.child(
                                                                        div()
                                                                            .text_size(px(11.0))
                                                                            .text_color(
                                                                                theme
                                                                                    .muted_foreground,
                                                                            )
                                                                            .child(t),
                                                                    )
                                                                }),
                                                        ),
                                                ),
                                            );
                                        }
                                        rows
                                    },
                                )
                                .h_full()
                                .track_scroll(&scroll_handle)
                                .into_any_element()
                            })
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .px(px(12.0))
                            .py(px(6.0))
                            .border_t_1()
                            .border_color(theme.border)
                            .bg(theme.sidebar)
                            .justify_between()
                            .text_size(px(11.0))
                            .text_color(theme.muted_foreground)
                            .child(s().switcher_kbd_hint)
                            .child(s().switcher_click_hint),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        BranchSwitcherItem, build_branch_switcher_items_from_data, filter_branch_switcher_items,
        format_relative_time,
    };
    use crate::git::types::BranchInfo;

    fn mk_item(name: &str, is_remote: bool, is_head: bool) -> BranchSwitcherItem {
        BranchSwitcherItem {
            name: name.to_string(),
            is_remote,
            is_head,
            ahead: 0,
            behind: 0,
            last_commit_time: Some(1_700_000_000),
            last_commit_summary: Some("init".to_string()),
        }
    }

    #[test]
    fn test_filter_branch_switcher_items_prefers_local_and_fuzzy_match() {
        let items = vec![
            mk_item("origin/feature/login", true, false),
            mk_item("feature/login", false, false),
            mk_item("main", false, true),
        ];
        let res = filter_branch_switcher_items(items, "flgn");
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].name, "feature/login");
        assert_eq!(res[1].name, "origin/feature/login");
    }

    #[test]
    fn test_format_relative_time() {
        use crate::i18n::Language;
        let zh = Language::ZhCn.strings();
        let now = 1_700_000_000;
        assert_eq!(format_relative_time(zh, now + 120, now), "刚刚");
        assert_eq!(format_relative_time(zh, now - 20, now), "刚刚");
        assert_eq!(format_relative_time(zh, now - 300, now), "5 分钟前");
        assert_eq!(format_relative_time(zh, now - 7200, now), "2 小时前");
        assert_eq!(format_relative_time(zh, now - 86_400 * 3, now), "3 天前");

        let en = Language::EnUs.strings();
        assert_eq!(format_relative_time(en, now - 20, now), en.time_just_now);
        assert_eq!(format_relative_time(en, now - 300, now), "5 min ago");
    }

    #[test]
    fn test_build_branch_switcher_items_preserves_metadata_without_commits() {
        let branches = vec![
            BranchInfo {
                name: "main".to_string(),
                is_head: true,
                is_remote: false,
                target_oid: "aaa".to_string(),
                ahead: 0,
                behind: 0,
                upstream: Some("origin/main".to_string()),
                tip_time: Some(1_700_000_100),
                tip_summary: Some("main tip".to_string()),
            },
            BranchInfo {
                name: "feature/new".to_string(),
                is_head: false,
                is_remote: false,
                target_oid: "bbb".to_string(),
                ahead: 2,
                behind: 0,
                upstream: None,
                tip_time: Some(1_700_000_500),
                tip_summary: Some("feature tip".to_string()),
            },
            BranchInfo {
                name: "feature/old".to_string(),
                is_head: false,
                is_remote: false,
                target_oid: "ccc".to_string(),
                ahead: 0,
                behind: 1,
                upstream: None,
                tip_time: Some(1_700_000_200),
                tip_summary: Some("old tip".to_string()),
            },
        ];
        // 模拟「当前分支」筛选后 commits 列表不含其他分支提交的场景
        let items = build_branch_switcher_items_from_data(&branches, &[]);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].name, "main");
        assert_eq!(items[1].name, "feature/new");
        assert_eq!(items[1].last_commit_summary.as_deref(), Some("feature tip"));
        assert_eq!(items[2].name, "feature/old");
        assert_eq!(items[2].last_commit_time, Some(1_700_000_200));
    }
}
