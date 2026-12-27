use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::{ScrollableElement, ScrollbarAxis};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::cli::preferred_commit_web_url;
use crate::git::types::{
    CommitDetail, DiffFile, DiffHunk, DiffLine, DiffViewMode, FileChangeKind, FileInspectorMode,
    FilePreviewContent, ImageDiffData, ImageDiffMode, ImageSide, RefBadge, TreeDirEntry,
};
use crate::state::repo_state::{DetailTab, RepoState, StatusBannerKind};
use crate::ui::avatar::render_author_avatar;
use crate::ui::commit_graph::render_ref_badge;
use crate::ui::context_menu::{ConfirmModalKind, ContextMenuKind, UiOverlayState};
use crate::ui::syntax::{
    build_styled_line, build_styled_line_with_active_match, compute_intraline_diff,
    detect_language, find_search_matches,
};

fn format_full_timestamp(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%Y-%m-%d %H:%M:%S").to_string()
        })
        .unwrap_or_default()
}

/// 对标 Fork 的高辨识度文件状态小徽标（新增/未跟踪统一用绿色 `+`）
pub(crate) fn file_kind_badge(kind: FileChangeKind, _is_dark: bool) -> (&'static str, Rgba, Rgba) {
    match kind {
        FileChangeKind::Added => ("+", rgba(0x16A34AFF), rgb(0xFFFFFF)),
        FileChangeKind::Untracked => ("+", rgba(0x22C55EFF), rgb(0xFFFFFF)),
        FileChangeKind::Modified => ("M", rgba(0xD97706FF), rgb(0xFFFFFF)),
        FileChangeKind::Deleted => ("D", rgba(0xDC2626FF), rgb(0xFFFFFF)),
        FileChangeKind::Renamed => ("R", rgba(0x2563EBFF), rgb(0xFFFFFF)),
        FileChangeKind::Conflicted => ("!", rgba(0xB91C1CFF), rgb(0xFFFFFF)),
    }
}

struct SplitRow<'a> {
    left: Option<&'a DiffLine>,
    left_idx: Option<usize>,
    right: Option<&'a DiffLine>,
    right_idx: Option<usize>,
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
                    left_idx: if k < del_slice.len() {
                        Some(del_start + k)
                    } else {
                        None
                    },
                    right: add_slice.get(k),
                    right_idx: if k < add_slice.len() {
                        Some(add_start + k)
                    } else {
                        None
                    },
                });
            }
        } else if line.origin == '+' {
            rows.push(SplitRow {
                left: None,
                left_idx: None,
                right: Some(line),
                right_idx: Some(i),
            });
            i += 1;
        } else {
            rows.push(SplitRow {
                left: Some(line),
                left_idx: Some(i),
                right: Some(line),
                right_idx: Some(i),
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
    overlay: &Entity<UiOverlayState>,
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

    div()
        .id("commit-detail-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .child(
            v_flex()
                .w_full()
                .p(px(12.0))
                .gap(px(10.0))
                .child(
            // 顶部元信息卡片（头像 + AUTHOR / REFS / SHA / PARENTS + 右侧时间）
            h_flex()
                .w_full()
                .flex_none()
                .gap(px(12.0))
                .items_start()
                .pb(px(10.0))
                .border_b_1()
                .border_color(theme.border)
                .child(render_author_avatar(&detail.author, &detail.email, 36.0))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.0))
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
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(64.0))
                                        .flex_none()
                                        .text_size(px(11.5))
                                        .text_color(theme.muted_foreground)
                                        .child("SHA"),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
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
                                )
                                .when_some(
                                    preferred_commit_web_url(&repo.read(cx).remote_urls, &detail.oid),
                                    |row, web_url| {
                                        let url_open = web_url.clone();
                                        let url_copy = web_url;
                                        let repo_open = repo.clone();
                                        let repo_copy_link = repo.clone();
                                        row.child(
                                            Button::new("btn-open-commit-browser")
                                                .ghost()
                                                .xsmall()
                                                .label("浏览器打开")
                                                .on_click(move |_, _, cx| {
                                                    repo_open.update(cx, |r, cx| {
                                                        r.run_open_remote_in_browser(
                                                            url_open.clone(),
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("btn-copy-commit-link")
                                                .ghost()
                                                .xsmall()
                                                .label("复制链接")
                                                .on_click(move |_, _, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(url_copy.clone()),
                                                    );
                                                    repo_copy_link.update(cx, |r, cx| {
                                                        r.show_feedback(
                                                            StatusBannerKind::Success,
                                                            "✓ 已复制提交链接到剪贴板",
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        )
                                    },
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
                .flex_none()
                .gap(px(5.0))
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
                                .text_size(px(14.0))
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
                            .w_full()
                            .text_size(px(12.5))
                            .line_height(px(19.0))
                            .text_color(theme.muted_foreground)
                            .child(body),
                    )
                }),
        )
        .child(
            // 变更文件列表（点击直接跳转到「文件变更」标签并打开对应 Diff）
            v_flex()
                .flex_none()
                .gap(px(2.0))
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
                    let overlay_ctx = overlay.clone();
                    let ctx_path = f.path.clone();
                    let ctx_oid = detail.oid.clone();
                    let ctx_is_deleted = f.kind == FileChangeKind::Deleted;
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
                        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                            cx.stop_propagation();
                            let pos = event.position;
                            let path = ctx_path.clone();
                            let oid = ctx_oid.clone();
                            overlay_ctx.update(cx, |o, cx| {
                                o.open_menu(
                                    ContextMenuKind::CommitFile {
                                        position: pos,
                                        path,
                                        commit_oid: oid,
                                        in_file_tree: false,
                                        is_deleted: ctx_is_deleted,
                                    },
                                    cx,
                                );
                            });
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
        )
        .into_any_element()
}

/// Diff 渲染控制选项（换行、查找关键字、当前命中索引、滚动句柄、图片对比模式与复制反馈回调）
#[derive(Clone, Copy)]
pub(crate) struct DiffRenderOptions<'a> {
    pub wrap_lines: bool,
    pub search_query: &'a str,
    pub active_search_hit: Option<usize>,
    pub scroll_handle: Option<&'a ScrollHandle>,
    pub image_mode: ImageDiffMode,
    pub repo: Option<&'a Entity<RepoState>>,
}

impl Default for DiffRenderOptions<'static> {
    fn default() -> Self {
        Self {
            wrap_lines: false,
            search_query: "",
            active_search_hit: None,
            scroll_handle: None,
            image_mode: ImageDiffMode::SideBySide,
            repo: None,
        }
    }
}

/// 本地更改 Diff 的按块/按行交互上下文
pub(crate) struct InteractiveDiffCtx<'a> {
    pub staged: bool,
    pub selected_lines: &'a HashSet<(usize, usize)>,
    pub repo: &'a Entity<RepoState>,
    pub overlay: &'a Entity<UiOverlayState>,
}

pub(crate) fn render_unified_diff(file: &DiffFile, cx: &App) -> AnyElement {
    render_unified_diff_impl(file, None, DiffRenderOptions::default(), cx)
}

pub(crate) fn render_unified_diff_with_options(
    file: &DiffFile,
    opts: DiffRenderOptions<'_>,
    cx: &App,
) -> AnyElement {
    render_unified_diff_impl(file, None, opts, cx)
}

pub(crate) fn render_unified_diff_interactive(
    file: &DiffFile,
    interactive: InteractiveDiffCtx<'_>,
    opts: DiffRenderOptions<'_>,
    cx: &App,
) -> AnyElement {
    render_unified_diff_impl(file, Some(interactive), opts, cx)
}

/// Diff 查找单次命中的定位信息（位于哪个 hunk、哪一行以及该行内的第几次命中）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DiffSearchHitLocation {
    pub hunk_idx: usize,
    pub line_idx: usize,
    pub match_in_line: usize,
}

/// 统计当前 Diff 文件中搜索关键字命中的总次数
pub(crate) fn count_diff_search_hits(file: &DiffFile, query: &str) -> usize {
    if query.trim().is_empty() {
        return 0;
    }
    file.hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .map(|l| find_search_matches(&l.content, query).len())
        .sum()
}

/// 根据全局 0-based 命中序号定位到具体的 `(hunk_idx, line_idx, match_in_line)`
pub(crate) fn locate_diff_search_hit(
    file: &DiffFile,
    query: &str,
    active_hit: usize,
) -> Option<DiffSearchHitLocation> {
    if query.trim().is_empty() {
        return None;
    }
    let total = count_diff_search_hits(file, query);
    if total == 0 {
        return None;
    }
    let target = active_hit.min(total - 1);
    let mut cursor = 0usize;
    for (hunk_idx, hunk) in file.hunks.iter().enumerate() {
        for (line_idx, line) in hunk.lines.iter().enumerate() {
            let count = find_search_matches(&line.content, query).len();
            if target < cursor + count {
                return Some(DiffSearchHitLocation {
                    hunk_idx,
                    line_idx,
                    match_in_line: target - cursor,
                });
            }
            cursor += count;
        }
    }
    None
}

/// 计算分栏模式下某一行左右两侧各自需要高亮的行内命中序号（上下文行仅在右侧高亮，避免双重激活态）
fn split_row_active_matches(
    left_idx: Option<usize>,
    right_idx: Option<usize>,
    active_loc: Option<DiffSearchHitLocation>,
) -> (Option<usize>, Option<usize>) {
    let left = active_loc.and_then(|loc| {
        if left_idx.is_some() && left_idx != right_idx && left_idx == Some(loc.line_idx) {
            Some(loc.match_in_line)
        } else {
            None
        }
    });
    let right = active_loc.and_then(|loc| {
        if right_idx == Some(loc.line_idx) {
            Some(loc.match_in_line)
        } else {
            None
        }
    });
    (left, right)
}

/// 计算最小滚动距离偏移，使 `[target_y, target_y + target_h]` 落入可视区；已在可视区内时保持 `cur_offset_y` 不变
pub(crate) fn minimal_scroll_offset_y(
    target_y: f32,
    target_h: f32,
    viewport_h: f32,
    cur_offset_y: f32,
    max_offset_y: f32,
) -> f32 {
    let max_offset_y = max_offset_y.max(0.0);
    let cur = cur_offset_y.clamp(0.0, max_offset_y);
    if target_y < cur {
        target_y.clamp(0.0, max_offset_y)
    } else if target_y + target_h > cur + viewport_h {
        (target_y + target_h - viewport_h).clamp(0.0, max_offset_y)
    } else {
        cur
    }
}

/// 估算指定命中项在 Diff 滚动容器中的纵向偏移（单位：px），支持合并与分栏两种视图
pub(crate) fn estimate_diff_search_hit_y(
    file: &DiffFile,
    query: &str,
    active_hit: usize,
    mode: DiffViewMode,
) -> Option<f32> {
    const HUNK_HEADER_HEIGHT: f32 = 26.0;
    const DIFF_LINE_HEIGHT: f32 = 19.0;

    let loc = locate_diff_search_hit(file, query, active_hit)?;
    let mut y = 0.0f32;
    for (hunk_idx, hunk) in file.hunks.iter().enumerate() {
        y += HUNK_HEADER_HEIGHT;
        if hunk_idx < loc.hunk_idx {
            let rows = match mode {
                DiffViewMode::Unified => hunk.lines.len(),
                DiffViewMode::SideBySide => build_split_rows(&hunk.lines).len(),
            };
            y += (rows as f32) * DIFF_LINE_HEIGHT;
        } else {
            let row_offset = match mode {
                DiffViewMode::Unified => loc.line_idx,
                DiffViewMode::SideBySide => build_split_rows(&hunk.lines)
                    .iter()
                    .position(|r| r.left_idx == Some(loc.line_idx) || r.right_idx == Some(loc.line_idx))
                    .unwrap_or(0),
            };
            y += (row_offset as f32) * DIFF_LINE_HEIGHT;
            break;
        }
    }
    Some(y)
}

/// 渲染紧凑型 Diff 阅读控制条（Diff 内搜索 / 上下一处跳转 / 忽略空白 / 上下文行数 / 换行 / 合并与分栏切换）
pub(crate) fn render_diff_controls(
    id_prefix: &'static str,
    repo: &Entity<RepoState>,
    diff_search_input: &Entity<InputState>,
    active_file: Option<&DiffFile>,
    cx: &App,
) -> AnyElement {
    let state = repo.read(cx);
    let diff_mode = state.diff_mode;
    let ignore_ws = state.diff_options.ignore_whitespace;
    let ctx_lines = state.diff_options.context_lines;
    let auto_split = state.diff_options.auto_split_hunks;
    let wrap_lines = state.diff_wrap_lines;
    let search_q = state.diff_search_query.clone();
    let active_hit = state.diff_search_active_index;
    let hit_count = active_file
        .map(|f| count_diff_search_hits(f, &search_q))
        .unwrap_or(0);
    let display_idx = if hit_count > 0 {
        active_hit.min(hit_count - 1) + 1
    } else {
        0
    };
    let theme = cx.theme();

    let repo_ws = repo.clone();
    let repo_ctx = repo.clone();
    let repo_split_hunks = repo.clone();
    let repo_wrap = repo.clone();
    let repo_unified = repo.clone();
    let repo_split = repo.clone();
    let repo_clear = repo.clone();
    let repo_prev = repo.clone();
    let repo_next = repo.clone();
    let search_clear = diff_search_input.clone();

    let ctx_label = match ctx_lines {
        0..=5 => "3行",
        6..=50 => "10行",
        _ => "全部",
    };

    h_flex()
        .flex_none()
        .items_center()
        .gap(px(2.0))
        .child(
            h_flex()
                .items_center()
                .gap(px(2.0))
                .child(div().w(px(100.0)).child(Input::new(diff_search_input).small()))
                .when(!search_q.trim().is_empty(), |row| {
                    row.child(
                        div()
                            .px(px(4.0))
                            .text_size(px(11.5))
                            .text_color(if hit_count > 0 {
                                Hsla::from(rgb(0xD97706))
                            } else {
                                theme.muted_foreground
                            })
                            .child(format!("{display_idx}/{hit_count}")),
                    )
                    .child(
                        div()
                            .id((id_prefix, 902usize))
                            .px(px(4.0))
                            .rounded(px(4.0))
                            .text_size(px(11.5))
                            .text_color(if hit_count > 0 {
                                theme.foreground
                            } else {
                                theme.muted_foreground.opacity(0.45)
                            })
                            .when(hit_count > 0, |el| {
                                el.cursor_pointer()
                                    .hover(|h| h.bg(theme.secondary))
                                    .on_click(move |_, _, cx| {
                                        repo_prev.update(cx, |r, cx| {
                                            r.step_diff_search_match(false, cx);
                                        });
                                    })
                            })
                            .child("↑"),
                    )
                    .child(
                        div()
                            .id((id_prefix, 903usize))
                            .px(px(4.0))
                            .rounded(px(4.0))
                            .text_size(px(11.5))
                            .text_color(if hit_count > 0 {
                                theme.foreground
                            } else {
                                theme.muted_foreground.opacity(0.45)
                            })
                            .when(hit_count > 0, |el| {
                                el.cursor_pointer()
                                    .hover(|h| h.bg(theme.secondary))
                                    .on_click(move |_, _, cx| {
                                        repo_next.update(cx, |r, cx| {
                                            r.step_diff_search_match(true, cx);
                                        });
                                    })
                            })
                            .child("↓"),
                    )
                    .child(
                        div()
                            .id((id_prefix, 901usize))
                            .px(px(5.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.muted_foreground)
                            .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                            .on_click(move |_, window, cx| {
                                search_clear.update(cx, |inp, cx| {
                                    inp.set_value(String::new(), window, cx);
                                });
                                repo_clear.update(cx, |r, cx| {
                                    r.set_diff_search_query(String::new(), cx);
                                });
                            })
                            .child("×"),
                    )
                }),
        )
        .child(div().w(px(1.0)).h(px(16.0)).mx(px(1.0)).bg(theme.border))
        .child(
            Button::new((id_prefix, 1usize))
                .small()
                .with_variant(if ignore_ws {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                })
                .label("略空白")
                .on_click(move |_, _, cx| {
                    repo_ws.update(cx, |r, cx| r.toggle_ignore_whitespace(cx));
                }),
        )
        .child(
            Button::new((id_prefix, 2usize))
                .ghost()
                .small()
                .label(format!("上下文:{ctx_label}"))
                .on_click(move |_, _, cx| {
                    repo_ctx.update(cx, |r, cx| r.cycle_context_lines(cx));
                }),
        )
        .child(
            Button::new((id_prefix, 6usize))
                .small()
                .with_variant(if auto_split {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                })
                .label("自动分块")
                .on_click(move |_, _, cx| {
                    repo_split_hunks.update(cx, |r, cx| r.toggle_auto_split_hunks(cx));
                }),
        )
        .child(
            Button::new((id_prefix, 3usize))
                .small()
                .with_variant(if wrap_lines {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                })
                .label("换行")
                .on_click(move |_, _, cx| {
                    repo_wrap.update(cx, |r, cx| r.toggle_diff_wrap(cx));
                }),
        )
        .child(div().w(px(1.0)).h(px(16.0)).mx(px(1.0)).bg(theme.border))
        .child(
            Button::new((id_prefix, 4usize))
                .small()
                .with_variant(if diff_mode == DiffViewMode::Unified {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                })
                .label("合并")
                .on_click(move |_, _, cx| {
                    repo_unified.update(cx, |r, cx| r.set_diff_mode(DiffViewMode::Unified, cx));
                }),
        )
        .child(
            Button::new((id_prefix, 5usize))
                .small()
                .with_variant(if diff_mode == DiffViewMode::SideBySide {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                })
                .label("分栏")
                .on_click(move |_, _, cx| {
                    repo_split.update(cx, |r, cx| r.set_diff_mode(DiffViewMode::SideBySide, cx));
                }),
        )
        .into_any_element()
}

/// 为单个 Hunk 中成对出现的 `-` / `+` 连续行计算行内词级差异范围
fn compute_hunk_intraline_maps(lines: &[DiffLine]) -> Vec<Vec<Range<usize>>> {
    let mut result = vec![Vec::new(); lines.len()];
    let mut i = 0usize;
    while i < lines.len() {
        if lines[i].origin == '-' {
            let del_start = i;
            while i < lines.len() && lines[i].origin == '-' {
                i += 1;
            }
            let del_end = i;
            let add_start = i;
            while i < lines.len() && lines[i].origin == '+' {
                i += 1;
            }
            let add_end = i;
            let pair_count = (del_end - del_start).min(add_end - add_start);
            for k in 0..pair_count {
                let (old_r, new_r) = compute_intraline_diff(
                    &lines[del_start + k].content,
                    &lines[add_start + k].content,
                );
                result[del_start + k] = old_r;
                result[add_start + k] = new_r;
            }
        } else {
            i += 1;
        }
    }
    result
}

fn render_image_side_card(
    title: &'static str,
    accent: Rgba,
    side: Option<&ImageSide>,
    empty_text: &'static str,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let meta_text = match side {
        Some(s) => {
            let dim = match (s.width, s.height) {
                (Some(w), Some(h)) => format!("{w} × {h} · "),
                _ => String::new(),
            };
            format!("{dim}{}", format_byte_size(s.size))
        }
        None => empty_text.to_string(),
    };

    v_flex()
        .flex_1()
        .min_w_0()
        .p(px(10.0))
        .gap(px(8.0))
        .rounded(px(8.0))
        .bg(theme.sidebar)
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.5))
                        .rounded(px(4.0))
                        .bg(accent)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xFFFFFF))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .child(meta_text),
                ),
        )
        .child(
            div()
                .w_full()
                .min_h(px(180.0))
                .p(px(10.0))
                .rounded(px(6.0))
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .flex()
                .items_center()
                .justify_center()
                .child(match side {
                    Some(s) => img(s.path.clone())
                        .max_w(px(460.0))
                        .max_h(px(360.0))
                        .object_fit(ObjectFit::Contain)
                        .into_any_element(),
                    None => div()
                        .text_size(px(12.0))
                        .text_color(theme.muted_foreground)
                        .child(empty_text)
                        .into_any_element(),
                }),
        )
        .into_any_element()
}

pub(crate) fn render_image_diff(
    image: &ImageDiffData,
    mode: ImageDiffMode,
    repo: Option<&Entity<RepoState>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let repo_sbs = repo.cloned();
    let repo_old = repo.cloned();
    let repo_new = repo.cloned();

    v_flex()
        .id("image-diff-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .p(px(12.0))
        .gap(px(10.0))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child("图片对比预览"),
                )
                .when(repo.is_some(), |bar| {
                    bar.child(
                        h_flex()
                            .gap(px(4.0))
                            .child(
                                Button::new("img-diff-sbs")
                                    .xsmall()
                                    .with_variant(if mode == ImageDiffMode::SideBySide {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label("并排对比")
                                    .on_click(move |_, _, cx| {
                                        if let Some(r) = &repo_sbs {
                                            r.update(cx, |s, cx| {
                                                s.set_image_diff_mode(ImageDiffMode::SideBySide, cx)
                                            });
                                        }
                                    }),
                            )
                            .child(
                                Button::new("img-diff-old")
                                    .xsmall()
                                    .with_variant(if mode == ImageDiffMode::OldOnly {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label("仅旧图")
                                    .on_click(move |_, _, cx| {
                                        if let Some(r) = &repo_old {
                                            r.update(cx, |s, cx| {
                                                s.set_image_diff_mode(ImageDiffMode::OldOnly, cx)
                                            });
                                        }
                                    }),
                            )
                            .child(
                                Button::new("img-diff-new")
                                    .xsmall()
                                    .with_variant(if mode == ImageDiffMode::NewOnly {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label("仅新图")
                                    .on_click(move |_, _, cx| {
                                        if let Some(r) = &repo_new {
                                            r.update(cx, |s, cx| {
                                                s.set_image_diff_mode(ImageDiffMode::NewOnly, cx)
                                            });
                                        }
                                    }),
                            ),
                    )
                }),
        )
        .child(match mode {
            ImageDiffMode::SideBySide => h_flex()
                .w_full()
                .gap(px(12.0))
                .items_start()
                .child(render_image_side_card(
                    "旧版本",
                    rgba(0xDC2626FF),
                    image.old.as_ref(),
                    "无旧版本（新增图片）",
                    cx,
                ))
                .child(render_image_side_card(
                    "新版本",
                    rgba(0x16A34AFF),
                    image.new.as_ref(),
                    "已删除图片",
                    cx,
                ))
                .into_any_element(),
            ImageDiffMode::OldOnly => render_image_side_card(
                "旧版本",
                rgba(0xDC2626FF),
                image.old.as_ref(),
                "无旧版本（新增图片）",
                cx,
            ),
            ImageDiffMode::NewOnly => render_image_side_card(
                "新版本",
                rgba(0x16A34AFF),
                image.new.as_ref(),
                "已删除图片",
                cx,
            ),
        })
        .into_any_element()
}

fn render_hunk_header(
    hunk_idx: usize,
    hunk: &DiffHunk,
    file_path: &str,
    hunk_bg: Rgba,
    interactive: Option<&InteractiveDiffCtx<'_>>,
    repo_for_copy: Option<&Entity<RepoState>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let hunk_code: String = hunk
        .lines
        .iter()
        .filter(|l| l.origin != '-')
        .map(|l| l.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let copy_repo = repo_for_copy.cloned();

    let mut actions = h_flex().flex_none().items_center().gap(px(4.0));

    if let Some(ctx) = interactive {
        let staged = ctx.staged;
        let repo_stage = ctx.repo.clone();
        let overlay_discard = ctx.overlay.clone();
        let path_for_discard = file_path.to_string();
        actions = actions
            .child(
                Button::new(("hunk-stage-toggle", hunk_idx))
                    .outline()
                    .xsmall()
                    .label(if staged { "取消暂存" } else { "暂存块" })
                    .on_click(move |_, _, cx| {
                        if staged {
                            repo_stage.update(cx, |r, cx| r.run_unstage_hunk(hunk_idx, cx));
                        } else {
                            repo_stage.update(cx, |r, cx| r.run_stage_hunk(hunk_idx, cx));
                        }
                    }),
            )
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
            });
    }

    actions = actions.child(
        Button::new(("hunk-copy", hunk_idx))
            .ghost()
            .xsmall()
            .label("复制块")
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(hunk_code.clone()));
                if let Some(r) = &copy_repo {
                    r.update(cx, |s, cx| {
                        s.show_feedback(StatusBannerKind::Success, "✓ 已复制当前代码块", cx);
                    });
                }
            }),
    );

    // 操作按钮靠左紧贴块头放置，确保非全屏横向滚动未右移时也能直接看到每个块的按钮
    h_flex()
        .w_full()
        .px(px(8.0))
        .py(px(2.5))
        .gap(px(8.0))
        .items_center()
        .justify_start()
        .bg(hunk_bg)
        .child(actions)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child(hunk.header.clone()),
        )
        .into_any_element()
}

fn render_unified_diff_impl(
    file: &DiffFile,
    interactive: Option<InteractiveDiffCtx<'_>>,
    opts: DiffRenderOptions<'_>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let is_dark = theme.is_dark();
    let lang = detect_language(&file.path);
    let copy_repo = interactive.as_ref().map(|i| i.repo).or(opts.repo);

    if let Some(image) = &file.image_diff {
        return render_image_diff(image, opts.image_mode, copy_repo, cx);
    }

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

    let selection_count: usize = interactive
        .as_ref()
        .map(|ctx| ctx.selected_lines.len())
        .unwrap_or(0);
    let repo_mouse_up = interactive.as_ref().map(|ctx| ctx.repo.clone());
    let sel_border = if is_dark { rgb(0x60A5FA) } else { rgb(0x3B82F6) };
    let active_hit_border = rgb(0xF97316);
    let active_loc = opts
        .active_search_hit
        .and_then(|idx| locate_diff_search_hit(file, opts.search_query, idx));

    let hunk_elements: Vec<AnyElement> = file
        .hunks
        .iter()
        .enumerate()
        .map(|(hunk_idx, hunk)| {
            let intraline = compute_hunk_intraline_maps(&hunk.lines);
            let hunk_line_count = hunk.lines.len();
            let hunk_lines_box = v_flex()
                .id(("unified-hunk-box", hunk_idx))
                .relative()
                .w_full()
                .rounded(px(3.0))
                .border_1()
                .border_color(rgba(0x00000000))
                .when(interactive.is_some() && selection_count == 0, |b| {
                    b.hover(move |h| h.border_color(sel_border))
                })
                .children(hunk.lines.iter().enumerate().map(|(line_idx, line)| {
                    let is_selectable = interactive.is_some() && matches!(line.origin, '+' | '-');
                    let is_selected = interactive
                        .as_ref()
                        .is_some_and(|ctx| ctx.selected_lines.contains(&(hunk_idx, line_idx)));
                    let prev_selected = line_idx > 0
                        && interactive.as_ref().is_some_and(|ctx| {
                            ctx.selected_lines.contains(&(hunk_idx, line_idx - 1))
                        });
                    let next_selected = line_idx + 1 < hunk_line_count
                        && interactive.as_ref().is_some_and(|ctx| {
                            ctx.selected_lines.contains(&(hunk_idx, line_idx + 1))
                        });
                    let active_match_in_line = active_loc.and_then(|loc| {
                        if loc.hunk_idx == hunk_idx && loc.line_idx == line_idx {
                            Some(loc.match_in_line)
                        } else {
                            None
                        }
                    });
                    let is_active_search_line = active_match_in_line.is_some();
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
                    let repo_down = interactive.as_ref().map(|ctx| ctx.repo.clone());
                    let repo_move = interactive.as_ref().map(|ctx| ctx.repo.clone());
                    let repo_up = interactive.as_ref().map(|ctx| ctx.repo.clone());
                    let repo_clear_ctx = interactive.as_ref().map(|ctx| ctx.repo.clone());
                    let repo_copy_line = copy_repo.cloned();
                    let line_text_copy = line.content.clone();
                    let styled = build_styled_line_with_active_match(
                        &line.content,
                        lang,
                        &intraline[line_idx],
                        opts.search_query,
                        active_match_in_line,
                        line.origin,
                        is_dark,
                    );

                    h_flex()
                        .id(("unified-diff-line", hunk_idx * 100_000 + line_idx))
                        .w_full()
                        .px(px(6.0))
                        .py(px(0.5))
                        .when_some(bg, |el, color| el.bg(color))
                        .when(is_selected, |el| {
                            el.border_l_2()
                                .when(!prev_selected, |d| d.border_t_1())
                                .when(!next_selected, |d| d.border_b_1())
                                .border_color(sel_border)
                        })
                        .when(!is_selected && is_active_search_line, |el| {
                            el.border_l_2().border_color(active_hit_border)
                        })
                    .when(interactive.is_some(), |el| {
                        el.on_mouse_move(move |ev, _, cx| {
                            if ev.pressed_button == Some(MouseButton::Left) {
                                if let Some(repo) = &repo_move {
                                    repo.update(cx, |r, cx| {
                                        r.update_diff_line_drag(hunk_idx, line_idx, cx);
                                    });
                                }
                            }
                        })
                    })
                    .when(is_selectable, |el| {
                        el.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
                                if let Some(repo) = &repo_down {
                                    let shift = ev.modifiers.shift;
                                    let ctrl = ev.modifiers.control || ev.modifiers.platform;
                                    repo.update(cx, |r, cx| {
                                        r.begin_diff_line_drag(
                                            hunk_idx, line_idx, shift, ctrl, cx,
                                        );
                                    });
                                }
                            })
                            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                                if let Some(repo) = &repo_up {
                                    repo.update(cx, |r, _| r.end_diff_line_drag());
                                }
                            })
                    })
                    .when(!is_selectable, |el| {
                        el.on_click(move |ev, _, cx| {
                            if ev.click_count() >= 2 {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    line_text_copy.clone(),
                                ));
                                if let Some(repo) = &repo_copy_line {
                                    repo.update(cx, |r, cx| {
                                        r.show_feedback(
                                            StatusBannerKind::Success,
                                            "✓ 已复制该行代码",
                                            cx,
                                        );
                                    });
                                }
                            } else if let Some(repo) = &repo_clear_ctx {
                                repo.update(cx, |r, cx| r.clear_selected_diff_lines(cx));
                            }
                        })
                    })
                    .child(
                        div()
                            .w(px(40.0))
                            .flex_none()
                            .pr(px(6.0))
                            .text_right()
                            .text_color(theme.muted_foreground)
                            .child(old_no),
                    )
                    .child(
                        div()
                            .w(px(40.0))
                            .flex_none()
                            .pr(px(6.0))
                            .text_right()
                            .text_color(theme.muted_foreground)
                            .child(new_no),
                    )
                    .child(
                        div()
                            .w(px(14.0))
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
                            .when(!opts.wrap_lines, |d| d.whitespace_nowrap())
                            .text_color(theme.foreground)
                            .child(styled),
                    )
            }));

        v_flex()
            .w_full()
            .child(render_hunk_header(
                hunk_idx,
                hunk,
                &file.path,
                hunk_bg,
                interactive.as_ref(),
                copy_repo,
                cx,
            ))
            .child(hunk_lines_box)
            .into_any_element()
    })
    .collect();

    let diff_content: AnyElement = if let Some(handle) = opts.scroll_handle {
        if opts.wrap_lines {
            let area = v_flex()
                .id("unified-diff-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(handle)
                .font_family(mono)
                .text_size(px(12.0))
                .line_height(px(18.0))
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    if let Some(repo) = &repo_mouse_up {
                        repo.update(cx, |r, _| r.end_diff_line_drag());
                    }
                })
                .children(hunk_elements);
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .child(area)
                .vertical_scrollbar(handle)
                .into_any_element()
        } else {
            let inner = v_flex()
                .size_auto()
                .min_size_full()
                .font_family(mono)
                .text_size(px(12.0))
                .line_height(px(18.0))
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    if let Some(repo) = &repo_mouse_up {
                        repo.update(cx, |r, _| r.end_diff_line_drag());
                    }
                })
                .children(hunk_elements);
            let area = div()
                .id("unified-diff-scroll")
                .size_full()
                .flex()
                .flex_row()
                .items_start()
                .overflow_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(handle)
                .child(inner);
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .child(area)
                .scrollbar(handle, ScrollbarAxis::Both)
                .into_any_element()
        }
    } else {
        let base = v_flex()
            .id("unified-diff-scroll")
            .size_full()
            .font_family(mono)
            .text_size(px(12.0))
            .line_height(px(18.0))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                if let Some(repo) = &repo_mouse_up {
                    repo.update(cx, |r, _| r.end_diff_line_drag());
                }
            });
        if opts.wrap_lines {
            base.overflow_y_scrollbar()
                .children(hunk_elements)
                .into_any_element()
        } else {
            base.overflow_scrollbar()
                .children(hunk_elements)
                .into_any_element()
        }
    };

    // 浮动按行暂存/丢弃操作条固定在可视视口右上角，确保非全屏小窗口或横向/纵向滚动时始终可见
    div()
        .id("unified-diff-viewport")
        .relative()
        .size_full()
        .child(diff_content)
        .when(selection_count > 0, |wrap| {
            let Some(ctx) = interactive.as_ref() else {
                return wrap;
            };
            let staged = ctx.staged;
            let repo_stage = ctx.repo.clone();
            let repo_clear = ctx.repo.clone();
            let overlay_discard = ctx.overlay.clone();
            let file_path_discard = file.path.clone();
            wrap.child(
                h_flex()
                    .id("diff-selection-floating-actions")
                    .absolute()
                    .top(px(6.0))
                    .right(px(14.0))
                    .items_center()
                    .gap(px(4.0))
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(6.0))
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_md()
                    .font_family(theme.font_family.clone())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        Button::new("diff-float-stage-lines")
                            .primary()
                            .small()
                            .label(if staged {
                                format!("取消暂存 ({selection_count})")
                            } else {
                                format!("暂存 ({selection_count})")
                            })
                            .on_click(move |_, _, cx| {
                                repo_stage.update(cx, |r, cx| {
                                    if staged {
                                        r.run_unstage_selected_lines(cx);
                                    } else {
                                        r.run_stage_selected_lines(cx);
                                    }
                                });
                            }),
                    )
                    .when(!staged, |bar| {
                        bar.child(
                            Button::new("diff-float-discard-lines")
                                .outline()
                                .small()
                                .label("丢弃...")
                                .on_click(move |_, _, cx| {
                                    overlay_discard.update(cx, |o, cx| {
                                        o.open_confirm(
                                            ConfirmModalKind::DiscardSelectedLines {
                                                count: selection_count,
                                                file_path: file_path_discard.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                }),
                        )
                    })
                    .child(
                        Button::new("diff-float-clear-lines")
                            .ghost()
                            .small()
                            .label("×")
                            .on_click(move |_, _, cx| {
                                repo_clear.update(cx, |r, cx| {
                                    r.clear_selected_diff_lines(cx);
                                });
                            }),
                    ),
            )
        })
        .into_any_element()
}

pub(crate) fn render_split_diff(file: &DiffFile, cx: &App) -> AnyElement {
    render_split_diff_impl(file, None, DiffRenderOptions::default(), cx)
}

pub(crate) fn render_split_diff_with_options(
    file: &DiffFile,
    opts: DiffRenderOptions<'_>,
    cx: &App,
) -> AnyElement {
    render_split_diff_impl(file, None, opts, cx)
}

pub(crate) fn render_split_diff_interactive(
    file: &DiffFile,
    interactive: InteractiveDiffCtx<'_>,
    opts: DiffRenderOptions<'_>,
    cx: &App,
) -> AnyElement {
    render_split_diff_impl(file, Some(interactive), opts, cx)
}

fn render_split_diff_impl(
    file: &DiffFile,
    interactive: Option<InteractiveDiffCtx<'_>>,
    opts: DiffRenderOptions<'_>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let is_dark = theme.is_dark();
    let lang = detect_language(&file.path);
    let copy_repo = interactive.as_ref().map(|i| i.repo).or(opts.repo);

    if let Some(image) = &file.image_diff {
        return render_image_diff(image, opts.image_mode, copy_repo, cx);
    }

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

    let sel_border = if is_dark { rgb(0x60A5FA) } else { rgb(0x3B82F6) };
    let active_hit_border = rgb(0xF97316);
    let active_loc = opts
        .active_search_hit
        .and_then(|idx| locate_diff_search_hit(file, opts.search_query, idx));

    let hunk_elements: Vec<AnyElement> = file
        .hunks
        .iter()
        .enumerate()
        .map(|(hunk_idx, hunk)| {
            let split_rows = build_split_rows(&hunk.lines);
            let split_selection_count = interactive
                .as_ref()
                .map(|ctx| ctx.selected_lines.len())
                .unwrap_or(0);
            let split_lines_box = v_flex()
                .id(("split-hunk-box", hunk_idx))
                .relative()
                .w_full()
                .rounded(px(3.0))
                .border_1()
                .border_color(rgba(0x00000000))
                .when(interactive.is_some() && split_selection_count == 0, |b| {
                    b.hover(move |h| h.border_color(sel_border))
                })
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
                    let (old_ranges, new_ranges) = match (row.left, row.right) {
                        (Some(l), Some(r)) if l.origin == '-' && r.origin == '+' => {
                            compute_intraline_diff(&l.content, &r.content)
                        }
                        _ => (Vec::new(), Vec::new()),
                    };
                    let (left_active_match, right_active_match) = split_row_active_matches(
                        row.left_idx,
                        row.right_idx,
                        active_loc.filter(|loc| loc.hunk_idx == hunk_idx),
                    );
                    let left_styled = row.left.map(|l| {
                        build_styled_line_with_active_match(
                            &l.content,
                            lang,
                            &old_ranges,
                            opts.search_query,
                            left_active_match,
                            l.origin,
                            is_dark,
                        )
                    });
                    let right_styled = row.right.map(|r| {
                        build_styled_line_with_active_match(
                            &r.content,
                            lang,
                            &new_ranges,
                            opts.search_query,
                            right_active_match,
                            r.origin,
                            is_dark,
                        )
                    });

                    h_flex()
                        .w_full()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
                                .py(px(0.5))
                                .border_r_1()
                                .border_color(theme.border)
                                .when_some(left_bg, |el, c| el.bg(c))
                                .when(left_active_match.is_some(), |el| {
                                    el.border_l_2().border_color(active_hit_border)
                                })
                                .child(
                                    div()
                                        .w(px(38.0))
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
                                        .when(!opts.wrap_lines, |d| {
                                            d.overflow_x_hidden().whitespace_nowrap()
                                        })
                                        .text_color(theme.foreground)
                                        .when_some(left_styled, |d, st| d.child(st)),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
                                .py(px(0.5))
                                .when_some(right_bg, |el, c| el.bg(c))
                                .when(right_active_match.is_some(), |el| {
                                    el.border_l_2().border_color(active_hit_border)
                                })
                                .child(
                                    div()
                                        .w(px(38.0))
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
                                        .when(!opts.wrap_lines, |d| {
                                            d.overflow_x_hidden().whitespace_nowrap()
                                        })
                                        .text_color(theme.foreground)
                                        .when_some(right_styled, |d, st| d.child(st)),
                                ),
                        )
                }));
            v_flex()
                .w_full()
                .child(render_hunk_header(
                    hunk_idx,
                    hunk,
                    &file.path,
                    hunk_bg,
                    interactive.as_ref(),
                    copy_repo,
                    cx,
                ))
                .child(split_lines_box)
                .into_any_element()
        })
        .collect();

    if let Some(handle) = opts.scroll_handle {
        let area = v_flex()
            .id("split-diff-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(handle)
            .font_family(mono)
            .text_size(px(12.0))
            .line_height(px(18.0))
            .children(hunk_elements);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(area)
            .vertical_scrollbar(handle)
            .into_any_element()
    } else {
        v_flex()
            .id("split-diff-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .font_family(mono)
            .text_size(px(12.0))
            .line_height(px(18.0))
            .children(hunk_elements)
            .into_any_element()
    }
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
    commit_oid: &str,
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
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
                                    .on_click({
                                        let full_path = full_path.clone();
                                        move |_, _, cx| {
                                            repo_sel.update(cx, |r, cx| {
                                                r.select_tree_file(full_path.clone(), cx);
                                            });
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Right, {
                                        let overlay_ctx = overlay.clone();
                                        let ctx_path = full_path.clone();
                                        let ctx_oid = commit_oid.to_string();
                                        move |event, _, cx| {
                                            cx.stop_propagation();
                                            let pos = event.position;
                                            let path = ctx_path.clone();
                                            let oid = ctx_oid.clone();
                                            overlay_ctx.update(cx, |o, cx| {
                                                o.open_menu(
                                                    ContextMenuKind::CommitFile {
                                                        position: pos,
                                                        path,
                                                        commit_oid: oid,
                                                        in_file_tree: true,
                                                        is_deleted: false,
                                                    },
                                                    cx,
                                                );
                                            });
                                        }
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
                        let path_hist = p.path.clone();
                        let path_blame = p.path.clone();
                        let rev_for_blame = repo.read(cx).selected_commit.clone();
                        let repo_copy = repo.clone();
                        let repo_hist = repo.clone();
                        let repo_blame = repo.clone();
                        let size_text = format_byte_size(p.size);
                        v_flex()
                            .size_full()
                            .child(
                                h_flex()
                                    .w_full()
                                    .h(px(28.0))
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
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .mr(px(4.0))
                                                    .text_size(px(11.5))
                                                    .text_color(theme.muted_foreground)
                                                    .child(if p.truncated {
                                                        format!("{size_text}（已截断预览前 256 KB）")
                                                    } else {
                                                        size_text
                                                    }),
                                            )
                                            .child(
                                                Button::new("tree-file-history")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("历史")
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
                                                Button::new("tree-file-blame")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("Blame")
                                                    .on_click(move |_, _, cx| {
                                                        repo_blame.update(cx, |r, cx| {
                                                            r.open_file_inspector(
                                                                path_blame.clone(),
                                                                rev_for_blame.clone(),
                                                                FileInspectorMode::Blame,
                                                                cx,
                                                            );
                                                        });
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
                                let lang = detect_language(&p.path);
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
                                    .overflow_scrollbar()
                                    .font_family(theme.mono_font_family.clone())
                                    .text_size(px(12.0))
                                    .line_height(px(18.0))
                                    .py(px(4.0))
                                    .children(lines.into_iter().map(|(lineno, content)| {
                                        let styled = build_styled_line(
                                            &content,
                                            lang,
                                            &[],
                                            "",
                                            ' ',
                                            is_dark,
                                        );
                                        h_flex()
                                            .w_full()
                                            .px(px(6.0))
                                            .child(
                                                div()
                                                    .w(px(44.0))
                                                    .flex_none()
                                                    .pr(px(8.0))
                                                    .text_right()
                                                    .text_color(theme.muted_foreground)
                                                    .child(lineno.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .whitespace_nowrap()
                                                    .text_color(theme.foreground)
                                                    .child(styled),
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

pub fn render_diff_view(
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    diff_search_input: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let detail_tab = state.detail_tab;
    let diff_mode = state.diff_mode;
    let diff_wrap = state.diff_wrap_lines;
    let diff_search_q = state.diff_search_query.clone();
    let image_diff_mode = state.image_diff_mode;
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
    let active_diff_file = detail.as_ref().and_then(|d| d.files.get(selected_file_idx));

    let repo_tab_details = repo.clone();
    let repo_tab_changes = repo.clone();
    let repo_tab_tree = repo.clone();

    v_flex()
        .id("tine-diff-view")
        .size_full()
        .bg(theme.background)
        .child(
            // 底部面板标签栏：提交详情 | 文件变更 | 文件树 + Diff 阅读控制栏
            h_flex()
                .w_full()
                .h(px(30.0))
                .px(px(10.0))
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
                    bar.child(render_diff_controls(
                        "commit-diff-ctrl",
                        repo,
                        diff_search_input,
                        active_diff_file,
                        cx,
                    ))
                }),
        )
        .child(v_flex().flex_1().w_full().min_h_0().overflow_hidden().child(match &detail {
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
                DetailTab::Details => render_details_tab(d, &refs, repo, overlay, cx),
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
                                let overlay_ctx = overlay.clone();
                                let ctx_path = f.path.clone();
                                let ctx_oid = d.oid.clone();
                                let ctx_is_deleted = f.kind == FileChangeKind::Deleted;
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
                                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                                        cx.stop_propagation();
                                        let pos = event.position;
                                        let path = ctx_path.clone();
                                        let oid = ctx_oid.clone();
                                        overlay_ctx.update(cx, |o, cx| {
                                            o.open_menu(
                                                ContextMenuKind::CommitFile {
                                                    position: pos,
                                                    path,
                                                    commit_oid: oid,
                                                    in_file_tree: false,
                                                    is_deleted: ctx_is_deleted,
                                                },
                                                cx,
                                            );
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
                                            .text_size(px(12.0))
                                            .child(f.path.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(px(11.0))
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
                                let path_hist = file.path.clone();
                                let path_blame = file.path.clone();
                                let commit_oid_blame = Some(d.oid.clone());
                                let repo_copy = repo.clone();
                                let repo_reveal = repo.clone();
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
                                    image_mode: image_diff_mode,
                                    repo: Some(repo),
                                };
                                v_flex()
                                    .size_full()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(28.0))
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
                                                        Button::new("diff-file-history")
                                                            .ghost()
                                                            .xsmall()
                                                            .label("历史")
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
                                                        Button::new("diff-file-blame")
                                                            .ghost()
                                                            .xsmall()
                                                            .label("Blame")
                                                            .on_click(move |_, _, cx| {
                                                                repo_blame.update(cx, |r, cx| {
                                                                    r.open_file_inspector(
                                                                        path_blame.clone(),
                                                                        commit_oid_blame.clone(),
                                                                        FileInspectorMode::Blame,
                                                                        cx,
                                                                    );
                                                                });
                                                            }),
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
                                            DiffViewMode::Unified => {
                                                render_unified_diff_with_options(file, diff_opts, cx)
                                            }
                                            DiffViewMode::SideBySide => {
                                                render_split_diff_with_options(file, diff_opts, cx)
                                            }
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
                    &d.oid,
                    repo,
                    overlay,
                    cx,
                ),
            },
        }))
}

#[cfg(test)]
mod tests {
    use super::{
        DiffSearchHitLocation, count_diff_search_hits, estimate_diff_search_hit_y,
        locate_diff_search_hit,
    };
    use crate::git::types::{DiffFile, DiffHunk, DiffLine, DiffViewMode, FileChangeKind};

    fn sample_diff_file() -> DiffFile {
        DiffFile {
            path: "src/main.rs".to_string(),
            kind: FileChangeKind::Modified,
            additions: 2,
            deletions: 1,
            hunks: vec![
                DiffHunk {
                    header: "@@ -1,2 +1,2 @@".to_string(),
                    old_start: 1,
                    old_lines: 2,
                    new_start: 1,
                    new_lines: 2,
                    lines: vec![
                        DiffLine {
                            origin: '-',
                            old_lineno: Some(1),
                            new_lineno: None,
                            content: "let foo = foo_init();".to_string(),
                        },
                        DiffLine {
                            origin: '+',
                            old_lineno: None,
                            new_lineno: Some(1),
                            content: "let bar = 1;".to_string(),
                        },
                    ],
                },
                DiffHunk {
                    header: "@@ -10,1 +10,1 @@".to_string(),
                    old_start: 10,
                    old_lines: 1,
                    new_start: 10,
                    new_lines: 1,
                    lines: vec![DiffLine {
                        origin: '+',
                        old_lineno: None,
                        new_lineno: Some(10),
                        content: "println!(\"{foo}\");".to_string(),
                    }],
                },
            ],
            image_diff: None,
        }
    }

    #[core::prelude::v1::test]
    fn test_split_row_active_matches_highlights_single_side() {
        use super::split_row_active_matches;

        let loc = |line_idx, match_in_line| {
            Some(DiffSearchHitLocation {
                hunk_idx: 0,
                line_idx,
                match_in_line,
            })
        };
        // 上下文行在左右两栏共享同一 hunk 行号，只允许右侧高亮
        assert_eq!(split_row_active_matches(Some(4), Some(4), loc(4, 1)), (None, Some(1)));
        // 删除行（同行配对或单独一侧）只在左栏高亮
        assert_eq!(split_row_active_matches(Some(3), Some(5), loc(3, 0)), (Some(0), None));
        assert_eq!(split_row_active_matches(Some(3), None, loc(3, 0)), (Some(0), None));
        // 新增行只在右栏高亮
        assert_eq!(split_row_active_matches(None, Some(6), loc(6, 0)), (None, Some(0)));
        // 无激活命中时两侧均不高亮
        assert_eq!(split_row_active_matches(Some(4), Some(4), None), (None, None));
    }

    #[core::prelude::v1::test]
    fn test_minimal_scroll_offset_y_only_scrolls_when_out_of_view() {
        use super::minimal_scroll_offset_y;

        // 目标已在可视区内：保持当前滚动偏移不动，避免逐条跳转时视口反复跳动
        assert_eq!(minimal_scroll_offset_y(400.0, 19.0, 400.0, 200.0, 2000.0), 200.0);
        // 目标在可视区上方：最小上滚到目标顶部
        assert_eq!(minimal_scroll_offset_y(50.0, 19.0, 400.0, 200.0, 2000.0), 50.0);
        // 目标在可视区下方：最小下滚到目标底部刚好露出
        assert_eq!(minimal_scroll_offset_y(900.0, 19.0, 400.0, 200.0, 2000.0), 519.0);
        // 上下边界夹紧
        assert_eq!(minimal_scroll_offset_y(5000.0, 19.0, 400.0, 200.0, 2000.0), 2000.0);
        assert_eq!(minimal_scroll_offset_y(0.0, 19.0, 400.0, 200.0, 2000.0), 0.0);
    }

    #[core::prelude::v1::test]
    fn test_locate_diff_search_hit_and_estimate_y() {
        let file = sample_diff_file();
        assert_eq!(count_diff_search_hits(&file, "foo"), 3);
        assert_eq!(
            locate_diff_search_hit(&file, "foo", 0),
            Some(DiffSearchHitLocation {
                hunk_idx: 0,
                line_idx: 0,
                match_in_line: 0,
            })
        );
        assert_eq!(
            locate_diff_search_hit(&file, "foo", 1),
            Some(DiffSearchHitLocation {
                hunk_idx: 0,
                line_idx: 0,
                match_in_line: 1,
            })
        );
        assert_eq!(
            locate_diff_search_hit(&file, "foo", 2),
            Some(DiffSearchHitLocation {
                hunk_idx: 1,
                line_idx: 0,
                match_in_line: 0,
            })
        );
        // 超出范围自动夹紧到末位命中
        assert_eq!(
            locate_diff_search_hit(&file, "foo", 99),
            locate_diff_search_hit(&file, "foo", 2)
        );

        let y_unified_0 =
            estimate_diff_search_hit_y(&file, "foo", 0, DiffViewMode::Unified).unwrap();
        let y_unified_2 =
            estimate_diff_search_hit_y(&file, "foo", 2, DiffViewMode::Unified).unwrap();
        assert!(y_unified_2 > y_unified_0);

        // 分栏模式下第 0 块中 1 条删除与 1 条新增并排为 1 行，因此第 1 块的估算 Y 小于合并模式
        let y_split_2 =
            estimate_diff_search_hit_y(&file, "foo", 2, DiffViewMode::SideBySide).unwrap();
        assert!(y_split_2 < y_unified_2);
    }
}
