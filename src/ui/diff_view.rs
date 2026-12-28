use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::base::SelectableText;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::{ScrollableElement, Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::cli::preferred_commit_web_url;
use crate::i18n::{fmt1, s};
use crate::git::types::{
    CommitDetail, DiffFile, DiffHunk, DiffLine, DiffViewMode, FileChangeKind, FileInspectorMode,
    FilePreviewContent, ImageDiffData, ImageDiffMode, ImageSide, RefBadge, TreeDirEntry,
};
use crate::state::repo_state::{DetailTab, RepoState, StatusBannerKind};
use crate::ui::avatar::render_author_avatar;
use crate::ui::commit_graph::render_ref_badge;
use crate::ui::context_menu::{ConfirmModalKind, ContextMenuKind, UiOverlayState};
use crate::ui::syntax::{
    SELECTABLE_LINE_ORDER_BASE, build_selectable_line,
    build_selectable_line_with_active_match, build_styled_line_with_active_match,
    compute_intraline_diff, detect_language, find_search_matches,
};

/// 计算各段首行的显式 `document_order` 基准（从 `SELECTABLE_LINE_ORDER_BASE` 起按段长前缀累加，严格递增且互不重叠）。
fn line_order_starts(lengths: &[usize]) -> Vec<u64> {
    let mut next = SELECTABLE_LINE_ORDER_BASE;
    lengths
        .iter()
        .map(|len| {
            let start = next;
            next += *len as u64;
            start
        })
        .collect()
}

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

/// 底部「提交详情」标签页内容（大提交文件数 > 60 时自动启用虚拟化滚动列表，避免数千 DOM 节点导致卡顿）
fn render_details_tab(
    detail: Arc<CommitDetail>,
    refs: &[RefBadge],
    files_scroll_handle: &UniformListScrollHandle,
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
    let use_virtual_files = detail.files.len() > 60;
    let repo_for_copy = repo.clone();
    let repo_for_copy_msg = repo.clone();

    let top_meta_and_msg = v_flex()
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
                                                .child(s().diff_meta_author),
                                        )
                                        .child(
                                            div()
                                                .cursor_text()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.foreground)
                                                .child(
                                                    SelectableText::new(
                                                        "commit-meta-author",
                                                        detail.author.clone(),
                                                    )
                                                    .in_paint_order(),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .cursor_text()
                                                .text_size(px(12.5))
                                                .text_color(theme.muted_foreground)
                                                .child(
                                                    SelectableText::new(
                                                        "commit-meta-email",
                                                        format!("<{}>", detail.email),
                                                    )
                                                    .in_paint_order(),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .cursor_text()
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child(
                                            SelectableText::new(
                                                "commit-meta-time",
                                                format_full_timestamp(detail.timestamp),
                                            )
                                            .in_paint_order(),
                                        ),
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
                                            .child(s().diff_meta_refs),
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
                                        .cursor_text()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_size(px(12.5))
                                        .text_color(theme.foreground)
                                        .child(
                                            SelectableText::new(
                                                "commit-meta-sha",
                                                detail.oid.clone(),
                                            )
                                            .in_paint_order(),
                                        ),
                                )
                                .child(
                                    Button::new("btn-copy-sha")
                                        .ghost()
                                        .xsmall()
                                        .label(s().common_copy)
                                        .on_click(move |_, _, cx| {
                                            let short: String = full_sha.chars().take(7).collect();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                full_sha.clone(),
                                            ));
                                            repo_for_copy.update(cx, |r, cx| {
                                                r.show_feedback(
                                                    StatusBannerKind::Success,
                                                    fmt1(s().diff_copied_sha_fmt, &short),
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
                                                .label(s().diff_open_in_browser)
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
                                                .label(s().diff_copy_link)
                                                .on_click(move |_, _, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(url_copy.clone()),
                                                    );
                                                    repo_copy_link.update(cx, |r, cx| {
                                                        r.show_feedback(
                                                            StatusBannerKind::Success,
                                                            s().diff_copied_link,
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
                                        .child(s().diff_meta_parents),
                                )
                                .child(if detail.parents.is_empty() {
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(theme.muted_foreground)
                                        .child(s().diff_root_commit)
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
                                .cursor_text()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(
                                    SelectableText::new("commit-msg-title", title)
                                        .in_paint_order(),
                                ),
                        )
                        .child(
                            Button::new("btn-copy-commit-msg")
                                .ghost()
                                .xsmall()
                                .label(s().diff_copy_commit_msg)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        full_message.clone(),
                                    ));
                                    repo_for_copy_msg.update(cx, |r, cx| {
                                        r.show_feedback(
                                            StatusBannerKind::Success,
                                            s().diff_copied_commit_msg,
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
                            .cursor_text()
                            .text_size(px(12.5))
                            .line_height(px(19.0))
                            .text_color(theme.muted_foreground)
                            .child(
                                SelectableText::new("commit-msg-body", body).in_paint_order(),
                            ),
                    )
                }),
        );

    let files_header = h_flex()
        .w_full()
        .pb(px(2.0))
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child(fmt1(s().diff_changed_files_header_fmt, detail.files.len())),
        )
        .child(
            h_flex()
                .gap(px(6.0))
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.5))
                .child(div().text_color(rgb(0x16A34A)).child(format!("+{total_additions}")))
                .child(div().text_color(rgb(0xEF4444)).child(format!("-{total_deletions}"))),
        );

    let render_file_row = |idx: usize, f: &DiffFile, oid: &str, repo: &Entity<RepoState>, overlay: &Entity<UiOverlayState>, cx: &App| -> AnyElement {
        let theme = cx.theme();
        let is_dark = theme.is_dark();
        let (badge_txt, badge_bg, badge_fg) = file_kind_badge(f.kind, is_dark);
        let repo_open = repo.clone();
        let overlay_ctx = overlay.clone();
        let ctx_path = f.path.clone();
        let ctx_oid = oid.to_string();
        let ctx_is_deleted = f.kind == FileChangeKind::Deleted;
        h_flex()
            .id(("detail-file-row", idx))
            .w_full()
            .h(px(21.0))
            .px(px(6.0))
            .gap(px(6.0))
            .rounded(px(3.0))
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
                    .w(px(15.0))
                    .h(px(15.0))
                    .rounded(px(3.0))
                    .flex_none()
                    .bg(badge_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.0))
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
                    .text_color(theme.foreground)
                    .child(f.path.clone()),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(5.0))
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.0))
                    .child(div().text_color(rgb(0x16A34A)).child(format!("+{}", f.additions)))
                    .child(div().text_color(rgb(0xEF4444)).child(format!("-{}", f.deletions))),
            )
            .into_any_element()
    };

    if use_virtual_files {
        let detail_v = detail.clone();
        let repo_v = repo.clone();
        let overlay_v = overlay.clone();
        let file_count = detail.files.len();
        v_flex()
            .id("commit-detail-virtual-root")
            .size_full()
            .child(
                div()
                    .id("commit-detail-meta-scroll")
                    .w_full()
                    .flex_none()
                    .max_h(px(230.0))
                    .overflow_y_scrollbar()
                    .child(top_meta_and_msg),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .border_t_1()
                    .border_color(theme.border)
                    .px(px(12.0))
                    .pt(px(8.0))
                    .pb(px(4.0))
                    .child(files_header)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(
                                uniform_list(
                                    "commit-details-files-list",
                                    file_count,
                                    move |range, _window, cx| {
                                        range
                                            .map(|idx| {
                                                let f = &detail_v.files[idx];
                                                render_file_row(
                                                    idx,
                                                    f,
                                                    &detail_v.oid,
                                                    &repo_v,
                                                    &overlay_v,
                                                    cx,
                                                )
                                            })
                                            .collect()
                                    },
                                )
                                .size_full()
                                .track_scroll(files_scroll_handle),
                            )
                            .child(
                                Scrollbar::vertical(files_scroll_handle).mode(ScrollbarMode::Always),
                            ),
                    ),
            )
            .into_any_element()
    } else {
        div()
            .id("commit-detail-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                top_meta_and_msg.child(
                    v_flex()
                        .flex_none()
                        .gap(px(1.0))
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(theme.border)
                        .child(files_header)
                        .children(detail.files.iter().enumerate().map(|(idx, f)| {
                            render_file_row(idx, f, &detail.oid, repo, overlay, cx)
                        })),
                ),
            )
            .into_any_element()
    }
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
    const HUNK_HEADER_HEIGHT: f32 = 18.0;
    const DIFF_LINE_HEIGHT: f32 = DIFF_VIRTUAL_ROW_HEIGHT;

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

/// Diff 单行高度（对标 Fork 紧凑密度，同屏可显示约 35~40 行代码）
pub(crate) const DIFF_VIRTUAL_ROW_HEIGHT: f32 = 16.0;

/// 大文件 Diff 虚拟化渲染的行数阈值（不开启自动换行时生效）
pub(crate) const VIRTUAL_DIFF_LINE_THRESHOLD: usize = 250;

/// 判断当前 Diff 文件是否达到虚拟化渲染阈值（按所有 Hunk 的总行数计算）
pub(crate) fn should_virtualize_diff(file: &DiffFile) -> bool {
    let total_lines: usize = file.hunks.iter().map(|h| h.lines.len()).sum();
    total_lines > VIRTUAL_DIFF_LINE_THRESHOLD
}

/// 计算虚拟化 Diff 内容条带的保守像素宽度，保证横向滚动到底时最长行也不会被行内容器的 overflow 裁掉。
/// 分栏模式按两侧各容纳一整条最长行预留宽度，避免长行集中在一侧时被对侧挤压。
pub(crate) fn virtual_diff_content_width(file: &DiffFile, mode: DiffViewMode) -> f32 {
    let max_cols = file
        .hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .map(|line| {
            line.content
                .chars()
                .map(|c| match c {
                    '\t' => 4usize,
                    c if c.is_ascii() => 1,
                    _ => 2,
                })
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    match mode {
        DiffViewMode::Unified => (max_cols as f32) * 8.0 + 130.0,
        DiffViewMode::SideBySide => (max_cols as f32) * 16.0 + 140.0,
    }
}

/// 计算指定搜索命中项在虚拟化 Diff 列表（含 Hunk 标题行）中的 0-based 行索引
pub(crate) fn virtual_diff_search_hit_row(
    file: &DiffFile,
    query: &str,
    active_hit: usize,
    mode: DiffViewMode,
) -> Option<usize> {
    let loc = locate_diff_search_hit(file, query, active_hit)?;
    let mut row_idx = 0usize;
    for (hunk_idx, hunk) in file.hunks.iter().enumerate() {
        row_idx += 1;
        if hunk_idx < loc.hunk_idx {
            row_idx += match mode {
                DiffViewMode::Unified => hunk.lines.len(),
                DiffViewMode::SideBySide => build_split_rows(&hunk.lines).len(),
            };
        } else {
            let offset = match mode {
                DiffViewMode::Unified => loc.line_idx,
                DiffViewMode::SideBySide => build_split_rows(&hunk.lines)
                    .iter()
                    .position(|r| {
                        r.left_idx == Some(loc.line_idx) || r.right_idx == Some(loc.line_idx)
                    })
                    .unwrap_or(0),
            };
            row_idx += offset;
            return Some(row_idx);
        }
    }
    None
}

/// 连续删除/新增块超过该行数时跳过行内词级差异（大块重写逐行配对既无语义价值又消耗滚动帧 CPU）
const MAX_INTRALINE_BLOCK_LEN: usize = 40;
/// 单行超过该字节数时跳过行内词级差异，避免超长压缩行拖慢渲染
const MAX_INTRALINE_LINE_BYTES: usize = 512;

#[derive(Clone, Copy)]
enum UnifiedVirtualRow {
    HunkHeader { hunk_idx: usize },
    Line { hunk_idx: usize, line_idx: usize },
}

#[derive(Clone, Copy)]
enum SplitVirtualRow {
    HunkHeader { hunk_idx: usize },
    Pair {
        hunk_idx: usize,
        left_idx: Option<usize>,
        right_idx: Option<usize>,
        allow_intraline: bool,
    },
}

struct CachedVirtualDiffLayout {
    file_ptr: usize,
    path: String,
    additions: usize,
    deletions: usize,
    hunk_count: usize,
    total_lines: usize,
    first_header: String,
    last_header: String,
    unified_rows: Arc<Vec<UnifiedVirtualRow>>,
    unified_width: f32,
    split_rows: Option<Arc<Vec<SplitVirtualRow>>>,
    split_width: f32,
}

thread_local! {
    static VIRTUAL_DIFF_LAYOUT_CACHE: RefCell<Option<CachedVirtualDiffLayout>> = const { RefCell::new(None) };
}

fn build_split_virtual_rows(file: &DiffFile) -> Vec<SplitVirtualRow> {
    let mut rows = Vec::new();
    for (hunk_idx, hunk) in file.hunks.iter().enumerate() {
        rows.push(SplitVirtualRow::HunkHeader { hunk_idx });
        let lines = &hunk.lines;
        let mut i = 0usize;
        while i < lines.len() {
            if lines[i].origin == '-' {
                let del_start = i;
                while i < lines.len() && lines[i].origin == '-' {
                    i += 1;
                }
                let del_len = i - del_start;
                let add_start = i;
                while i < lines.len() && lines[i].origin == '+' {
                    i += 1;
                }
                let add_len = i - add_start;
                let allow_intraline =
                    del_len <= MAX_INTRALINE_BLOCK_LEN && add_len <= MAX_INTRALINE_BLOCK_LEN;
                let max_len = del_len.max(add_len);
                for k in 0..max_len {
                    rows.push(SplitVirtualRow::Pair {
                        hunk_idx,
                        left_idx: if k < del_len { Some(del_start + k) } else { None },
                        right_idx: if k < add_len { Some(add_start + k) } else { None },
                        allow_intraline,
                    });
                }
            } else if lines[i].origin == '+' {
                rows.push(SplitVirtualRow::Pair {
                    hunk_idx,
                    left_idx: None,
                    right_idx: Some(i),
                    allow_intraline: false,
                });
                i += 1;
            } else {
                rows.push(SplitVirtualRow::Pair {
                    hunk_idx,
                    left_idx: Some(i),
                    right_idx: Some(i),
                    allow_intraline: false,
                });
                i += 1;
            }
        }
    }
    rows
}

fn ensure_virtual_diff_cache(file: &DiffFile) -> (Arc<Vec<UnifiedVirtualRow>>, f32) {
    let file_ptr = file as *const DiffFile as usize;
    let total_lines: usize = file.hunks.iter().map(|h| h.lines.len()).sum();
    let hunk_count = file.hunks.len();
    let first_header = file.hunks.first().map(|h| h.header.as_str()).unwrap_or("");
    let last_header = file.hunks.last().map(|h| h.header.as_str()).unwrap_or("");

    VIRTUAL_DIFF_LAYOUT_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let hit = slot.as_ref().is_some_and(|c| {
            c.file_ptr == file_ptr
                && c.hunk_count == hunk_count
                && c.total_lines == total_lines
                && c.additions == file.additions
                && c.deletions == file.deletions
                && c.path == file.path
                && c.first_header == first_header
                && c.last_header == last_header
        });
        if !hit {
            let mut unified_rows = Vec::with_capacity(hunk_count + total_lines);
            for (hunk_idx, hunk) in file.hunks.iter().enumerate() {
                unified_rows.push(UnifiedVirtualRow::HunkHeader { hunk_idx });
                for line_idx in 0..hunk.lines.len() {
                    unified_rows.push(UnifiedVirtualRow::Line { hunk_idx, line_idx });
                }
            }
            let unified_width = virtual_diff_content_width(file, DiffViewMode::Unified);
            let split_width = virtual_diff_content_width(file, DiffViewMode::SideBySide);
            *slot = Some(CachedVirtualDiffLayout {
                file_ptr,
                path: file.path.clone(),
                additions: file.additions,
                deletions: file.deletions,
                hunk_count,
                total_lines,
                first_header: first_header.to_string(),
                last_header: last_header.to_string(),
                unified_rows: Arc::new(unified_rows),
                unified_width,
                split_rows: None,
                split_width,
            });
        }
        let c = slot.as_ref().expect("virtual diff cache initialized");
        (c.unified_rows.clone(), c.unified_width)
    })
}

fn ensure_split_virtual_diff_cache(file: &DiffFile) -> (Arc<Vec<SplitVirtualRow>>, f32) {
    let _ = ensure_virtual_diff_cache(file);
    VIRTUAL_DIFF_LAYOUT_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let c = slot.as_mut().expect("virtual diff cache initialized");
        let rows = c
            .split_rows
            .get_or_insert_with(|| Arc::new(build_split_virtual_rows(file)))
            .clone();
        (rows, c.split_width)
    })
}

/// 仅针对单个可见行按需计算其对应的行内词级差异范围（用于大文件 Diff 虚拟化渲染，超大重写块自动跳过）
fn compute_line_intraline_ranges(lines: &[DiffLine], line_idx: usize) -> Vec<Range<usize>> {
    let Some(line) = lines.get(line_idx) else {
        return Vec::new();
    };
    if line.content.len() > MAX_INTRALINE_LINE_BYTES {
        return Vec::new();
    }
    match line.origin {
        '-' => {
            let mut del_start = line_idx;
            while del_start > 0 && lines[del_start - 1].origin == '-' {
                del_start -= 1;
                if line_idx - del_start >= MAX_INTRALINE_BLOCK_LEN {
                    return Vec::new();
                }
            }
            let mut del_end = line_idx + 1;
            while del_end < lines.len() && lines[del_end].origin == '-' {
                del_end += 1;
                if del_end - del_start > MAX_INTRALINE_BLOCK_LEN {
                    return Vec::new();
                }
            }
            let add_start = del_end;
            let mut add_end = add_start;
            while add_end < lines.len() && lines[add_end].origin == '+' {
                add_end += 1;
                if add_end - add_start > MAX_INTRALINE_BLOCK_LEN {
                    return Vec::new();
                }
            }
            let offset = line_idx - del_start;
            if offset < add_end - add_start {
                let other = &lines[add_start + offset].content;
                if other.len() > MAX_INTRALINE_LINE_BYTES {
                    return Vec::new();
                }
                compute_intraline_diff(&line.content, other).0
            } else {
                Vec::new()
            }
        }
        '+' => {
            let mut add_start = line_idx;
            while add_start > 0 && lines[add_start - 1].origin == '+' {
                add_start -= 1;
                if line_idx - add_start >= MAX_INTRALINE_BLOCK_LEN {
                    return Vec::new();
                }
            }
            let mut add_end = line_idx + 1;
            while add_end < lines.len() && lines[add_end].origin == '+' {
                add_end += 1;
                if add_end - add_start > MAX_INTRALINE_BLOCK_LEN {
                    return Vec::new();
                }
            }
            let del_end = add_start;
            let mut del_start = del_end;
            while del_start > 0 && lines[del_start - 1].origin == '-' {
                del_start -= 1;
                if del_end - del_start > MAX_INTRALINE_BLOCK_LEN {
                    return Vec::new();
                }
            }
            let offset = line_idx - add_start;
            if offset < del_end - del_start {
                let other = &lines[del_start + offset].content;
                if other.len() > MAX_INTRALINE_LINE_BYTES {
                    return Vec::new();
                }
                compute_intraline_diff(other, &line.content).1
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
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
        0..=5 => s().diff_ctx_3,
        6..=50 => s().diff_ctx_10,
        _ => s().common_all,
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
                .label(s().diff_ignore_ws_short)
                .on_click(move |_, _, cx| {
                    repo_ws.update(cx, |r, cx| r.toggle_ignore_whitespace(cx));
                }),
        )
        .child(
            Button::new((id_prefix, 2usize))
                .ghost()
                .small()
                .label(fmt1(s().diff_ctx_btn_fmt, ctx_label))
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
                .label(s().diff_auto_split_short)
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
                .label(s().diff_wrap_short)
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
                .label(s().diff_unified_short)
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
                .label(s().diff_split_short)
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
            let del_len = del_end - del_start;
            let add_len = add_end - add_start;
            if del_len <= MAX_INTRALINE_BLOCK_LEN && add_len <= MAX_INTRALINE_BLOCK_LEN {
                let pair_count = del_len.min(add_len);
                for k in 0..pair_count {
                    let old_s = &lines[del_start + k].content;
                    let new_s = &lines[add_start + k].content;
                    if old_s.len() <= MAX_INTRALINE_LINE_BYTES
                        && new_s.len() <= MAX_INTRALINE_LINE_BYTES
                    {
                        let (old_r, new_r) = compute_intraline_diff(old_s, new_s);
                        result[del_start + k] = old_r;
                        result[add_start + k] = new_r;
                    }
                }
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
                        .child(s().diff_img_preview_title),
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
                                    .label(s().diff_img_side_by_side)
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
                                    .label(s().diff_img_old_only)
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
                                    .label(s().diff_img_new_only)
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
                    s().diff_img_old_label,
                    rgba(0xDC2626FF),
                    image.old.as_ref(),
                    s().diff_img_no_old,
                    cx,
                ))
                .child(render_image_side_card(
                    s().diff_img_new_label,
                    rgba(0x16A34AFF),
                    image.new.as_ref(),
                    s().diff_img_deleted,
                    cx,
                ))
                .into_any_element(),
            ImageDiffMode::OldOnly => render_image_side_card(
                s().diff_img_old_label,
                rgba(0xDC2626FF),
                image.old.as_ref(),
                s().diff_img_no_old,
                cx,
            ),
            ImageDiffMode::NewOnly => render_image_side_card(
                s().diff_img_new_label,
                rgba(0x16A34AFF),
                image.new.as_ref(),
                s().diff_img_deleted,
                cx,
            ),
        })
        .into_any_element()
}

fn render_hunk_header(
    hunk: &DiffHunk,
    hunk_bg: Rgba,
    compact_virtual: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .w_full()
        .h(px(if compact_virtual {
            DIFF_VIRTUAL_ROW_HEIGHT
        } else {
            18.0
        }))
        .px(px(8.0))
        .items_center()
        .bg(hunk_bg)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.0))
                .line_height(px(14.0))
                .text_color(theme.muted_foreground)
                .child(hunk.header.clone()),
        )
        .into_any_element()
}

/// Fork 风格悬浮块操作按钮条：仅在光标悬停对应变更块时浮现在该块右上角
fn render_hunk_floating_actions(
    hunk_idx: usize,
    hunk: &DiffHunk,
    file_path: &str,
    interactive: Option<&InteractiveDiffCtx<'_>>,
    repo_for_copy: Option<&Entity<RepoState>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let copy_repo = repo_for_copy.cloned();
    let fallback_hunk_code = if copy_repo.is_none() {
        Some(
            hunk.lines
                .iter()
                .filter(|l| l.origin != '-')
                .map(|l| l.content.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    } else {
        None
    };

    let mut actions = h_flex()
        .id(("diff-hunk-float-actions", hunk_idx))
        .flex_none()
        .items_center()
        .gap(px(3.0))
        .px(px(4.0))
        .py(px(1.5))
        .rounded(px(4.0))
        .bg(theme.background)
        .border_1()
        .border_color(theme.border)
        .shadow_sm()
        // 使用 stop_propagation 而非 occlude，避免遮挡祖先 hitbox 导致 on_hover 反复离开/进入引发闪烁
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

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
                    .label(if staged { s().diff_hunk_unstage } else { s().diff_hunk_stage })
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
                        .label(s().diff_hunk_discard)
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
            .label(s().diff_hunk_copy)
            .on_click(move |_, _, cx| {
                let text = if let Some(r) = &copy_repo {
                    r.read(cx)
                        .active_diff_file()
                        .and_then(|f| f.hunks.get(hunk_idx))
                        .map(|h| {
                            h.lines
                                .iter()
                                .filter(|l| l.origin != '-')
                                .map(|l| l.content.as_str())
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default()
                } else {
                    fallback_hunk_code.clone().unwrap_or_default()
                };
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if let Some(r) = &copy_repo {
                    r.update(cx, |s, cx| {
                        s.show_feedback(StatusBannerKind::Success, crate::i18n::s().diff_copied_hunk, cx);
                    });
                }
            }),
    );

    actions.into_any_element()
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
            .child(s().diff_binary_or_empty)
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

    // 大文件且未开启自动换行时启用虚拟化列表，仅对可视区间内的行执行语法高亮与行内差异计算
    let diff_content: AnyElement = if !opts.wrap_lines && should_virtualize_diff(file) {
        if let Some(repo_entity) = copy_repo {
            let (rows_arc, cached_width) = ensure_virtual_diff_cache(file);
            let row_count = rows_arc.len();
            let (virtual_scroll_handle, horizontal_scroll_handle, hovered_hunk) = {
                let s = repo_entity.read(cx);
                (
                    s.diff_virtual_scroll_handle.clone(),
                    s.diff_horizontal_scroll_handle.clone(),
                    s.hovered_diff_hunk,
                )
            };
            let content_width = cached_width
                .max(f32::from(horizontal_scroll_handle.bounds().size.width))
                .max(1.0);
            let rows_for_hover = rows_arc.clone();
            let repo_v = repo_entity.clone();
            let interactive_meta = interactive
                .as_ref()
                .map(|ctx| (ctx.staged, ctx.overlay.clone()));
            let search_query_owned = opts.search_query.to_string();
            let muted_fg = theme.muted_foreground;
            let fg = theme.foreground;

            let list = uniform_list(
                "unified-diff-virtual-list",
                row_count,
                move |range, _window, cx| {
                    let state = repo_v.read(cx);
                    let Some(active_file) = state.active_diff_file() else {
                        return range
                            .map(|_| div().h(px(DIFF_VIRTUAL_ROW_HEIGHT)).into_any_element())
                            .collect();
                    };
                    let selected_lines = &state.selected_diff_lines;
                    let cur_hovered_hunk = state.hovered_diff_hunk;
                    range
                        .map(|idx| match rows_arc[idx] {
                            UnifiedVirtualRow::HunkHeader { hunk_idx } => {
                                let Some(hunk) = active_file.hunks.get(hunk_idx) else {
                                    return div().h(px(DIFF_VIRTUAL_ROW_HEIGHT)).into_any_element();
                                };
                                let repo_hover = repo_v.clone();
                                div()
                                    .id(("unified-vdiff-hunk", hunk_idx))
                                    .w_full()
                                    .h(px(DIFF_VIRTUAL_ROW_HEIGHT))
                                    .flex()
                                    .items_center()
                                    .overflow_hidden()
                                    .on_hover(move |hovered, _, cx| {
                                        if *hovered {
                                            repo_hover.update(cx, |r, cx| {
                                                r.set_hovered_diff_hunk(hunk_idx, true, cx);
                                            });
                                        }
                                    })
                                    .child(render_hunk_header(hunk, hunk_bg, true, cx))
                                    .into_any_element()
                            }
                            UnifiedVirtualRow::Line { hunk_idx, line_idx } => {
                                let Some(hunk) = active_file.hunks.get(hunk_idx) else {
                                    return div().h(px(DIFF_VIRTUAL_ROW_HEIGHT)).into_any_element();
                                };
                                let Some(line) = hunk.lines.get(line_idx) else {
                                    return div().h(px(DIFF_VIRTUAL_ROW_HEIGHT)).into_any_element();
                                };
                                let is_interactive = interactive_meta.is_some();
                                let is_selectable =
                                    is_interactive && matches!(line.origin, '+' | '-');
                                let is_selected = is_interactive
                                    && selected_lines.contains(&(hunk_idx, line_idx));
                                let prev_selected = is_interactive
                                    && line_idx > 0
                                    && selected_lines.contains(&(hunk_idx, line_idx - 1));
                                let next_selected = is_interactive
                                    && line_idx + 1 < hunk.lines.len()
                                    && selected_lines.contains(&(hunk_idx, line_idx + 1));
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
                                let old_no = line
                                    .old_lineno
                                    .map(|n| n.to_string())
                                    .unwrap_or_default();
                                let new_no = line
                                    .new_lineno
                                    .map(|n| n.to_string())
                                    .unwrap_or_default();
                                let intraline_ranges =
                                    compute_line_intraline_ranges(&hunk.lines, line_idx);
                                let code_el: AnyElement = if is_interactive {
                                    build_styled_line_with_active_match(
                                        &line.content,
                                        lang,
                                        &intraline_ranges,
                                        &search_query_owned,
                                        active_match_in_line,
                                        line.origin,
                                        is_dark,
                                    )
                                    .into_any_element()
                                } else {
                                    let order = SELECTABLE_LINE_ORDER_BASE + idx as u64;
                                    build_selectable_line_with_active_match(
                                        ("unified-vdiff-code", order),
                                        &line.content,
                                        lang,
                                        &intraline_ranges,
                                        &search_query_owned,
                                        active_match_in_line,
                                        line.origin,
                                        is_dark,
                                    )
                                    .document_order(order)
                                    .into_any_element()
                                };
                                let repo_down = repo_v.clone();
                                let repo_move = repo_v.clone();
                                let repo_up = repo_v.clone();
                                let repo_click = repo_v.clone();
                                let line_text_copy = line.content.clone();
                                let repo_hover = repo_v.clone();
                                let is_hunk_hovered = cur_hovered_hunk == Some(hunk_idx)
                                    && selected_lines.is_empty();

                                h_flex()
                                    .id(("unified-vdiff-line", hunk_idx * 100_000 + line_idx))
                                    .w_full()
                                    .h(px(DIFF_VIRTUAL_ROW_HEIGHT))
                                    .items_center()
                                    .px(px(6.0))
                                    .overflow_x_hidden()
                                    .on_hover(move |hovered, _, cx| {
                                        if *hovered {
                                            repo_hover.update(cx, |r, cx| {
                                                r.set_hovered_diff_hunk(hunk_idx, true, cx);
                                            });
                                        }
                                    })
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
                                    .when(!is_selected && !is_active_search_line && is_hunk_hovered, |el| {
                                        el.border_l_2().border_color(sel_border)
                                    })
                                    .when(is_interactive, |el| {
                                        el.on_mouse_move(move |ev, _, cx| {
                                            if ev.pressed_button == Some(MouseButton::Left) {
                                                repo_move.update(cx, |r, cx| {
                                                    r.update_diff_line_drag(hunk_idx, line_idx, cx);
                                                });
                                            }
                                        })
                                    })
                                    .when(is_selectable, |el| {
                                        el.cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
                                                let shift = ev.modifiers.shift;
                                                let ctrl = ev.modifiers.control
                                                    || ev.modifiers.platform;
                                                repo_down.update(cx, |r, cx| {
                                                    r.begin_diff_line_drag(
                                                        hunk_idx, line_idx, shift, ctrl, cx,
                                                    );
                                                });
                                            })
                                            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                                                repo_up.update(cx, |r, _| r.end_diff_line_drag());
                                            })
                                    })
                                    .when(is_interactive && !is_selectable, |el| {
                                        el.on_click(move |ev, _, cx| {
                                            if ev.click_count() >= 2 {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    line_text_copy.clone(),
                                                ));
                                                repo_click.update(cx, |r, cx| {
                                                    r.show_feedback(
                                                        StatusBannerKind::Success,
                                                        s().diff_copied_line,
                                                        cx,
                                                    );
                                                });
                                            } else {
                                                repo_click.update(cx, |r, cx| {
                                                    r.clear_selected_diff_lines(cx)
                                                });
                                            }
                                        })
                                    })
                                    .child(
                                        div()
                                            .w(px(40.0))
                                            .flex_none()
                                            .pr(px(6.0))
                                            .text_right()
                                            .text_color(muted_fg)
                                            .child(old_no),
                                    )
                                    .child(
                                        div()
                                            .w(px(40.0))
                                            .flex_none()
                                            .pr(px(6.0))
                                            .text_right()
                                            .text_color(muted_fg)
                                            .child(new_no),
                                    )
                                    .child(
                                        div()
                                            .w(px(14.0))
                                            .flex_none()
                                            .text_color(match line.origin {
                                                '+' => rgb(0x22C55E).into(),
                                                '-' => rgb(0xEF4444).into(),
                                                _ => muted_fg,
                                            })
                                            .child(line.origin.to_string()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_x_hidden()
                                            .whitespace_nowrap()
                                            .when(!is_interactive, |d| d.cursor_text())
                                            .text_color(fg)
                                            .child(code_el),
                                    )
                                    .into_any_element()
                            }
                        })
                        .collect()
                },
            )
            .size_full()
            .track_scroll(&virtual_scroll_handle);

            let repo_leave = repo_entity.clone();
            let floating_hunk_bar = if selection_count == 0 {
                hovered_hunk.and_then(|hi| {
                    let hunk = file.hunks.get(hi)?;
                    let start_row = rows_for_hover
                        .iter()
                        .position(|r| matches!(r, UnifiedVirtualRow::HunkHeader { hunk_idx } if *hunk_idx == hi))?;
                    let (scroll_y, viewport_h) = {
                        let st = virtual_scroll_handle.0.borrow();
                        (
                            -f32::from(st.base_handle.offset().y),
                            f32::from(st.base_handle.bounds().size.height),
                        )
                    };
                    let raw_y = (start_row as f32) * DIFF_VIRTUAL_ROW_HEIGHT - scroll_y + 1.0;
                    let max_y = if viewport_h > 36.0 { viewport_h - 30.0 } else { 4.0 };
                    let clamped_y = raw_y.clamp(4.0, max_y);
                    let repo_keep = repo_entity.clone();
                    Some(
                        div()
                            .id(("unified-vdiff-float-wrap", hi))
                            .absolute()
                            .top(px(clamped_y))
                            .right(px(16.0))
                            .on_hover(move |hovered, _, cx| {
                                if *hovered {
                                    repo_keep.update(cx, |r, cx| {
                                        r.set_hovered_diff_hunk(hi, true, cx);
                                    });
                                }
                            })
                            .child(render_hunk_floating_actions(
                                hi,
                                hunk,
                                &file.path,
                                interactive.as_ref(),
                                Some(repo_entity),
                                cx,
                            )),
                    )
                })
            } else {
                None
            };

            div()
                .id("unified-diff-virtual-root")
                .relative()
                .size_full()
                .overflow_hidden()
                .font_family(mono)
                .text_size(px(11.5))
                .line_height(px(DIFF_VIRTUAL_ROW_HEIGHT))
                .on_hover(move |hovered, _, cx| {
                    if !*hovered {
                        repo_leave.update(cx, |r, cx| r.clear_hovered_diff_hunk(cx));
                    }
                })
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    if let Some(repo) = &repo_mouse_up {
                        repo.update(cx, |r, _| r.end_diff_line_drag());
                    }
                })
                .child(
                    div()
                        .id("unified-diff-virtual-hscroll")
                        .size_full()
                        .flex()
                        .flex_row()
                        .overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .track_scroll(&horizontal_scroll_handle)
                        .child(
                            div()
                                .w(px(content_width))
                                .h_full()
                                .flex_none()
                                .on_scroll(|ev, _, cx| {
                                    let delta = ev.delta.pixel_delta(px(20.0));
                                    // 纯纵向滚轮/触控板竖滑在到达外层横向容器前截断，避免竖滚时横向滚动条自动右移
                                    if delta.x.abs() <= px(0.5) && !ev.modifiers.shift {
                                        cx.stop_propagation();
                                    }
                                })
                                .child(list),
                        ),
                )
                .when_some(floating_hunk_bar, |el, bar| el.child(bar))
                .child(
                    Scrollbar::vertical(&virtual_scroll_handle)
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout(),
                )
                .child(
                    Scrollbar::horizontal(&horizontal_scroll_handle)
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout(),
                )
                .into_any_element()
        } else {
            // 无 repo 句柄时的兜底全量渲染
            render_unified_diff_non_virtual(
                file,
                interactive.as_ref(),
                opts,
                copy_repo,
                mono,
                is_dark,
                lang,
                add_bg,
                del_bg,
                sel_bg,
                hunk_bg,
                selection_count,
                repo_mouse_up,
                sel_border,
                active_hit_border,
                active_loc,
                cx,
            )
        }
    } else {
        render_unified_diff_non_virtual(
            file,
            interactive.as_ref(),
            opts,
            copy_repo,
            mono,
            is_dark,
            lang,
            add_bg,
            del_bg,
            sel_bg,
            hunk_bg,
            selection_count,
            repo_mouse_up,
            sel_border,
            active_hit_border,
            active_loc,
            cx,
        )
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
                                fmt1(s().diff_lines_unstage_fmt, selection_count)
                            } else {
                                fmt1(s().diff_lines_stage_fmt, selection_count)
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
                                .label(s().diff_lines_discard)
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
        .contain_text_selection("unified-diff-selection")
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_unified_diff_non_virtual(
    file: &DiffFile,
    interactive: Option<&InteractiveDiffCtx<'_>>,
    opts: DiffRenderOptions<'_>,
    copy_repo: Option<&Entity<RepoState>>,
    mono: SharedString,
    is_dark: bool,
    lang: crate::ui::syntax::SyntaxLang,
    add_bg: Rgba,
    del_bg: Rgba,
    sel_bg: Rgba,
    hunk_bg: Rgba,
    selection_count: usize,
    repo_mouse_up: Option<Entity<RepoState>>,
    sel_border: Rgba,
    active_hit_border: Rgba,
    active_loc: Option<DiffSearchHitLocation>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let hovered_hunk = copy_repo.and_then(|r| r.read(cx).hovered_diff_hunk);
    let (hscroll_left, hscroll_viewport_w) = if !opts.wrap_lines {
        opts.scroll_handle
            .map(|h| {
                (
                    (-f32::from(h.offset().x)).max(0.0),
                    f32::from(h.bounds().size.width),
                )
            })
            .unwrap_or((0.0, 0.0))
    } else {
        (0.0, 0.0)
    };
    let hunk_line_lengths: Vec<usize> = file.hunks.iter().map(|h| h.lines.len()).collect();
    let hunk_order_starts = line_order_starts(&hunk_line_lengths);
    let hunk_elements: Vec<AnyElement> = file
        .hunks
        .iter()
        .enumerate()
        .map(|(hunk_idx, hunk)| {
            let intraline = compute_hunk_intraline_maps(&hunk.lines);
            let hunk_line_count = hunk.lines.len();
            let is_hunk_hovered = hovered_hunk == Some(hunk_idx) && selection_count == 0;
            let hunk_lines_box = v_flex()
                .id(("unified-hunk-box", hunk_idx))
                .relative()
                .w_full()
                .rounded(px(3.0))
                .border_1()
                .border_color(if is_hunk_hovered {
                    sel_border
                } else {
                    rgba(0x00000000)
                })
                .children(hunk.lines.iter().enumerate().map(|(line_idx, line)| {
                    let is_selectable = interactive.is_some() && matches!(line.origin, '+' | '-');
                    let is_selected = interactive
                        .is_some_and(|ctx| ctx.selected_lines.contains(&(hunk_idx, line_idx)));
                    let prev_selected = line_idx > 0
                        && interactive
                            .is_some_and(|ctx| ctx.selected_lines.contains(&(hunk_idx, line_idx - 1)));
                    let next_selected = line_idx + 1 < hunk_line_count
                        && interactive
                            .is_some_and(|ctx| ctx.selected_lines.contains(&(hunk_idx, line_idx + 1)));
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
                    let repo_down = interactive.map(|ctx| ctx.repo.clone());
                    let repo_move = interactive.map(|ctx| ctx.repo.clone());
                    let repo_up = interactive.map(|ctx| ctx.repo.clone());
                    let repo_clear_ctx = interactive.map(|ctx| ctx.repo.clone());
                    let is_interactive_line = interactive.is_some();
                    let repo_copy_line = copy_repo.cloned();
                    let line_text_copy = line.content.clone();
                    let line_key = hunk_idx * 100_000 + line_idx;
                    let code_el: AnyElement = if is_interactive_line {
                        build_styled_line_with_active_match(
                            &line.content,
                            lang,
                            &intraline[line_idx],
                            opts.search_query,
                            active_match_in_line,
                            line.origin,
                            is_dark,
                        )
                        .into_any_element()
                    } else {
                        let order = hunk_order_starts[hunk_idx] + line_idx as u64;
                        build_selectable_line_with_active_match(
                            ("unified-diff-code", order),
                            &line.content,
                            lang,
                            &intraline[line_idx],
                            opts.search_query,
                            active_match_in_line,
                            line.origin,
                            is_dark,
                        )
                        .document_order(order)
                        .into_any_element()
                    };

                    h_flex()
                        .id(("unified-diff-line", line_key))
                        .w_full()
                        .px(px(6.0))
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
                        .when(is_interactive_line, |el| {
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
                        .when(is_interactive_line && !is_selectable, |el| {
                            el.on_click(move |ev, _, cx| {
                                if ev.click_count() >= 2 {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        line_text_copy.clone(),
                                    ));
                                    if let Some(repo) = &repo_copy_line {
                                        repo.update(cx, |r, cx| {
                                            r.show_feedback(
                                                StatusBannerKind::Success,
                                                s().diff_copied_line,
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
                                .when(opts.wrap_lines, |d| d.min_w_0())
                                .when(!opts.wrap_lines, |d| d.whitespace_nowrap())
                                .when(!is_interactive_line, |d| d.cursor_text())
                                .text_color(theme.foreground)
                                .child(code_el),
                        )
                }));

            v_flex()
                .id(("unified-hunk-wrap", hunk_idx))
                .relative()
                .w_full()
                .when_some(copy_repo.cloned(), |wrap, repo| {
                    wrap.on_hover(move |hovered, _, cx| {
                        repo.update(cx, |r, cx| {
                            r.set_hovered_diff_hunk(hunk_idx, *hovered, cx);
                        });
                    })
                })
                .child(render_hunk_header(hunk, hunk_bg, false, cx))
                .child(hunk_lines_box)
                .when(is_hunk_hovered, |wrap_el| {
                    let bar = render_hunk_floating_actions(
                        hunk_idx,
                        hunk,
                        &file.path,
                        interactive,
                        copy_repo,
                        cx,
                    );
                    if !opts.wrap_lines && hscroll_viewport_w > 120.0 {
                        wrap_el.child(
                            h_flex()
                                .absolute()
                                .top(px(1.0))
                                .left(px(hscroll_left))
                                .w(px(hscroll_viewport_w))
                                .pr(px(16.0))
                                .justify_end()
                                .child(bar),
                        )
                    } else {
                        wrap_el.child(
                            div()
                                .absolute()
                                .top(px(1.0))
                                .right(px(14.0))
                                .child(bar),
                        )
                    }
                })
                .into_any_element()
        })
        .collect();

    let repo_leave = copy_repo.cloned();
    if let Some(handle) = opts.scroll_handle {
        if opts.wrap_lines {
            let area = v_flex()
                .id("unified-diff-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(handle)
                .font_family(mono)
                .text_size(px(11.5))
                .line_height(px(DIFF_VIRTUAL_ROW_HEIGHT))
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    if let Some(repo) = &repo_mouse_up {
                        repo.update(cx, |r, _| r.end_diff_line_drag());
                    }
                })
                .children(hunk_elements);
            div()
                .id("unified-diff-nonvirtual-wrap-root")
                .relative()
                .size_full()
                .overflow_hidden()
                .when_some(repo_leave, |el, repo| {
                    el.on_hover(move |hovered, _, cx| {
                        if !*hovered {
                            repo.update(cx, |r, cx| r.clear_hovered_diff_hunk(cx));
                        }
                    })
                })
                .child(area)
                .child(Scrollbar::vertical(handle).mode(ScrollbarMode::Always))
                .into_any_element()
        } else {
            let inner = v_flex()
                .size_auto()
                .min_size_full()
                .flex_none()
                .font_family(mono)
                .text_size(px(11.5))
                .line_height(px(DIFF_VIRTUAL_ROW_HEIGHT))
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
                .id("unified-diff-nonvirtual-nowrap-root")
                .relative()
                .size_full()
                .overflow_hidden()
                .when_some(repo_leave, |el, repo| {
                    el.on_hover(move |hovered, _, cx| {
                        if !*hovered {
                            repo.update(cx, |r, cx| r.clear_hovered_diff_hunk(cx));
                        }
                    })
                })
                .child(area)
                .child(Scrollbar::vertical(handle).mode(ScrollbarMode::Always))
                .child(Scrollbar::horizontal(handle).mode(ScrollbarMode::Always))
                .into_any_element()
        }
    } else {
        let base = v_flex()
            .id("unified-diff-scroll")
            .size_full()
            .font_family(mono)
            .text_size(px(11.5))
            .line_height(px(DIFF_VIRTUAL_ROW_HEIGHT))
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
    }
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

#[allow(clippy::collapsible_if)] // 保留虚拟化分支与非虚拟回退分支的嵌套结构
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
            .child(s().diff_binary_or_empty)
            .into_any_element();
    }

    let sel_border = if is_dark { rgb(0x60A5FA) } else { rgb(0x3B82F6) };
    let active_hit_border = rgb(0xF97316);
    let active_loc = opts
        .active_search_hit
        .and_then(|idx| locate_diff_search_hit(file, opts.search_query, idx));

    // 大文件分栏 Diff 且未开启自动换行时启用虚拟化列表，仅对可视区间内的行对执行高亮与词级差异计算
    if !opts.wrap_lines && should_virtualize_diff(file) {
        if let Some(repo_entity) = copy_repo {
            let (rows_arc, cached_width) = ensure_split_virtual_diff_cache(file);
            let row_count = rows_arc.len();
            let right_order_base = SELECTABLE_LINE_ORDER_BASE + row_count as u64;
            let (virtual_scroll_handle, horizontal_scroll_handle, hovered_hunk, selection_is_empty) = {
                let s = repo_entity.read(cx);
                (
                    s.diff_virtual_scroll_handle.clone(),
                    s.diff_horizontal_scroll_handle.clone(),
                    s.hovered_diff_hunk,
                    s.selected_diff_lines.is_empty(),
                )
            };
            let content_width = cached_width
                .max(f32::from(horizontal_scroll_handle.bounds().size.width))
                .max(1.0);
            let rows_for_hover = rows_arc.clone();
            let repo_v = repo_entity.clone();
            let search_query_owned = opts.search_query.to_string();
            let border_color = theme.border;
            let muted_fg = theme.muted_foreground;
            let fg = theme.foreground;

            let list = uniform_list(
                "split-diff-virtual-list",
                row_count,
                move |range, _window, cx| {
                    let state = repo_v.read(cx);
                    let Some(active_file) = state.active_diff_file() else {
                        return range
                            .map(|_| div().h(px(DIFF_VIRTUAL_ROW_HEIGHT)).into_any_element())
                            .collect();
                    };
                    let cur_hovered_hunk = state.hovered_diff_hunk;
                    range
                        .map(|idx| match rows_arc[idx] {
                            SplitVirtualRow::HunkHeader { hunk_idx } => {
                                let Some(hunk) = active_file.hunks.get(hunk_idx) else {
                                    return div().h(px(DIFF_VIRTUAL_ROW_HEIGHT)).into_any_element();
                                };
                                let repo_hover = repo_v.clone();
                                div()
                                    .id(("split-vdiff-hunk", hunk_idx))
                                    .w_full()
                                    .h(px(DIFF_VIRTUAL_ROW_HEIGHT))
                                    .flex()
                                    .items_center()
                                    .overflow_hidden()
                                    .on_hover(move |hovered, _, cx| {
                                        if *hovered {
                                            repo_hover.update(cx, |r, cx| {
                                                r.set_hovered_diff_hunk(hunk_idx, true, cx);
                                            });
                                        }
                                    })
                                    .child(render_hunk_header(hunk, hunk_bg, true, cx))
                                    .into_any_element()
                            }
                            SplitVirtualRow::Pair {
                                hunk_idx,
                                left_idx,
                                right_idx,
                                allow_intraline,
                            } => {
                                let Some(hunk) = active_file.hunks.get(hunk_idx) else {
                                    return div().h(px(DIFF_VIRTUAL_ROW_HEIGHT)).into_any_element();
                                };
                                let left = left_idx.and_then(|i| hunk.lines.get(i));
                                let right = right_idx.and_then(|i| hunk.lines.get(i));
                                let left_bg = match left {
                                    Some(l) if l.origin == '-' => Some(del_bg),
                                    None => Some(empty_bg.into()),
                                    _ => None,
                                };
                                let right_bg = match right {
                                    Some(r) if r.origin == '+' => Some(add_bg),
                                    None => Some(empty_bg.into()),
                                    _ => None,
                                };
                                let (old_ranges, new_ranges) = match (left, right) {
                                    (Some(l), Some(r))
                                        if allow_intraline
                                            && l.origin == '-'
                                            && r.origin == '+'
                                            && l.content.len() <= MAX_INTRALINE_LINE_BYTES
                                            && r.content.len() <= MAX_INTRALINE_LINE_BYTES =>
                                    {
                                        compute_intraline_diff(&l.content, &r.content)
                                    }
                                    _ => (Vec::new(), Vec::new()),
                                };
                                let (left_active_match, right_active_match) =
                                    split_row_active_matches(
                                        left_idx,
                                        right_idx,
                                        active_loc.filter(|loc| loc.hunk_idx == hunk_idx),
                                    );
                                let left_order = SELECTABLE_LINE_ORDER_BASE + idx as u64;
                                let right_order = right_order_base + idx as u64;
                                let left_styled = left.map(|l| {
                                    build_selectable_line_with_active_match(
                                        ("split-vdiff-left", left_order),
                                        &l.content,
                                        lang,
                                        &old_ranges,
                                        &search_query_owned,
                                        left_active_match,
                                        l.origin,
                                        is_dark,
                                    )
                                    .document_order(left_order)
                                });
                                let right_styled = right.map(|r| {
                                    build_selectable_line_with_active_match(
                                        ("split-vdiff-right", right_order),
                                        &r.content,
                                        lang,
                                        &new_ranges,
                                        &search_query_owned,
                                        right_active_match,
                                        r.origin,
                                        is_dark,
                                    )
                                    .document_order(right_order)
                                });

                                let repo_hover = repo_v.clone();
                                let is_hunk_hovered = cur_hovered_hunk == Some(hunk_idx) && selection_is_empty;
                                h_flex()
                                    .id(("split-vdiff-pair", idx))
                                    .w_full()
                                    .h(px(DIFF_VIRTUAL_ROW_HEIGHT))
                                    .items_center()
                                    .on_hover(move |hovered, _, cx| {
                                        if *hovered {
                                            repo_hover.update(cx, |r, cx| {
                                                r.set_hovered_diff_hunk(hunk_idx, true, cx);
                                            });
                                        }
                                    })
                                    .when(is_hunk_hovered, |el| {
                                        el.border_l_2().border_color(sel_border)
                                    })
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .h_full()
                                            .min_w_0()
                                            .items_center()
                                            .px(px(6.0))
                                            .border_r_1()
                                            .border_color(border_color)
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
                                                    .text_color(muted_fg)
                                                    .child(
                                                        left.and_then(|l| l.old_lineno)
                                                            .map(|n| n.to_string())
                                                            .unwrap_or_default(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_x_hidden()
                                                    .whitespace_nowrap()
                                                    .cursor_text()
                                                    .text_color(fg)
                                                    .when_some(left_styled, |d, st| d.child(st)),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .h_full()
                                            .min_w_0()
                                            .items_center()
                                            .px(px(6.0))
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
                                                    .text_color(muted_fg)
                                                    .child(
                                                        right
                                                            .and_then(|r| r.new_lineno)
                                                            .map(|n| n.to_string())
                                                            .unwrap_or_default(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_x_hidden()
                                                    .whitespace_nowrap()
                                                    .cursor_text()
                                                    .text_color(fg)
                                                    .when_some(right_styled, |d, st| d.child(st)),
                                            ),
                                    )
                                    .into_any_element()
                            }
                        })
                        .collect()
                },
            )
            .size_full()
            .track_scroll(&virtual_scroll_handle);

            let repo_leave = repo_entity.clone();
            let floating_hunk_bar = if selection_is_empty {
                hovered_hunk.and_then(|hi| {
                    let hunk = file.hunks.get(hi)?;
                    let start_row = rows_for_hover
                        .iter()
                        .position(|r| matches!(r, SplitVirtualRow::HunkHeader { hunk_idx } if *hunk_idx == hi))?;
                    let (scroll_y, viewport_h) = {
                        let st = virtual_scroll_handle.0.borrow();
                        (
                            -f32::from(st.base_handle.offset().y),
                            f32::from(st.base_handle.bounds().size.height),
                        )
                    };
                    let raw_y = (start_row as f32) * DIFF_VIRTUAL_ROW_HEIGHT - scroll_y + 1.0;
                    let max_y = if viewport_h > 36.0 { viewport_h - 30.0 } else { 4.0 };
                    let clamped_y = raw_y.clamp(4.0, max_y);
                    let repo_keep = repo_entity.clone();
                    Some(
                        div()
                            .id(("split-vdiff-float-wrap", hi))
                            .absolute()
                            .top(px(clamped_y))
                            .right(px(16.0))
                            .on_hover(move |hovered, _, cx| {
                                if *hovered {
                                    repo_keep.update(cx, |r, cx| {
                                        r.set_hovered_diff_hunk(hi, true, cx);
                                    });
                                }
                            })
                            .child(render_hunk_floating_actions(
                                hi,
                                hunk,
                                &file.path,
                                interactive.as_ref(),
                                Some(repo_entity),
                                cx,
                            )),
                    )
                })
            } else {
                None
            };

            return div()
                .id("split-diff-virtual-root")
                .relative()
                .size_full()
                .overflow_hidden()
                .font_family(mono)
                .text_size(px(11.5))
                .line_height(px(DIFF_VIRTUAL_ROW_HEIGHT))
                .on_hover(move |hovered, _, cx| {
                    if !*hovered {
                        repo_leave.update(cx, |r, cx| r.clear_hovered_diff_hunk(cx));
                    }
                })
                .child(
                    div()
                        .id("split-diff-virtual-hscroll")
                        .size_full()
                        .flex()
                        .flex_row()
                        .overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .track_scroll(&horizontal_scroll_handle)
                        .child(
                            div()
                                .w(px(content_width))
                                .h_full()
                                .flex_none()
                                .on_scroll(|ev, _, cx| {
                                    let delta = ev.delta.pixel_delta(px(20.0));
                                    // 纯纵向滚轮/触控板竖滑在到达外层横向容器前截断，避免竖滚时横向滚动条自动右移
                                    if delta.x.abs() <= px(0.5) && !ev.modifiers.shift {
                                        cx.stop_propagation();
                                    }
                                })
                                .child(list),
                        ),
                )
                .when_some(floating_hunk_bar, |el, bar| el.child(bar))
                .child(
                    Scrollbar::vertical(&virtual_scroll_handle)
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout(),
                )
                .child(
                    Scrollbar::horizontal(&horizontal_scroll_handle)
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout(),
                )
                .contain_text_selection("split-diff-selection")
                .into_any_element();
        }
    }

    let hovered_hunk = copy_repo.and_then(|r| r.read(cx).hovered_diff_hunk);
    let split_rows_by_hunk: Vec<Vec<SplitRow<'_>>> = file
        .hunks
        .iter()
        .map(|h| build_split_rows(&h.lines))
        .collect();
    let split_row_lengths: Vec<usize> = split_rows_by_hunk.iter().map(Vec::len).collect();
    let total_split_rows: usize = split_row_lengths.iter().sum();
    let split_row_starts = line_order_starts(&split_row_lengths);
    let split_right_order_base = SELECTABLE_LINE_ORDER_BASE + total_split_rows as u64;
    let hunk_elements: Vec<AnyElement> = file
        .hunks
        .iter()
        .enumerate()
        .zip(split_rows_by_hunk)
        .map(|((hunk_idx, hunk), split_rows)| {
            let split_selection_count = interactive
                .as_ref()
                .map(|ctx| ctx.selected_lines.len())
                .unwrap_or(0);
            let is_hunk_hovered = hovered_hunk == Some(hunk_idx) && split_selection_count == 0;
            let split_lines_box = v_flex()
                .id(("split-hunk-box", hunk_idx))
                .relative()
                .w_full()
                .rounded(px(3.0))
                .border_1()
                .border_color(if is_hunk_hovered {
                    sel_border
                } else {
                    rgba(0x00000000)
                })
                .children(split_rows.into_iter().enumerate().map(|(row_idx, row)| {
                    let row_offset =
                        split_row_starts[hunk_idx] - SELECTABLE_LINE_ORDER_BASE + row_idx as u64;
                    let left_order = SELECTABLE_LINE_ORDER_BASE + row_offset;
                    let right_order = split_right_order_base + row_offset;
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
                        build_selectable_line_with_active_match(
                            ("split-diff-left", left_order),
                            &l.content,
                            lang,
                            &old_ranges,
                            opts.search_query,
                            left_active_match,
                            l.origin,
                            is_dark,
                        )
                        .document_order(left_order)
                    });
                    let right_styled = row.right.map(|r| {
                        build_selectable_line_with_active_match(
                            ("split-diff-right", right_order),
                            &r.content,
                            lang,
                            &new_ranges,
                            opts.search_query,
                            right_active_match,
                            r.origin,
                            is_dark,
                        )
                        .document_order(right_order)
                    });

                    h_flex()
                        .w_full()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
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
                                        .cursor_text()
                                        .text_color(theme.foreground)
                                        .when_some(left_styled, |d, st| d.child(st)),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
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
                                        .cursor_text()
                                        .text_color(theme.foreground)
                                        .when_some(right_styled, |d, st| d.child(st)),
                                ),
                        )
                }));
            v_flex()
                .id(("split-hunk-wrap", hunk_idx))
                .relative()
                .w_full()
                .when_some(copy_repo.cloned(), |wrap, repo| {
                    wrap.on_hover(move |hovered, _, cx| {
                        repo.update(cx, |r, cx| {
                            r.set_hovered_diff_hunk(hunk_idx, *hovered, cx);
                        });
                    })
                })
                .child(render_hunk_header(hunk, hunk_bg, false, cx))
                .child(split_lines_box)
                .when(is_hunk_hovered, |wrap_el| {
                    wrap_el.child(
                        div()
                            .absolute()
                            .top(px(1.0))
                            .right(px(14.0))
                            .child(render_hunk_floating_actions(
                                hunk_idx,
                                hunk,
                                &file.path,
                                interactive.as_ref(),
                                copy_repo,
                                cx,
                            )),
                    )
                })
                .into_any_element()
        })
        .collect();

    let repo_leave = copy_repo.cloned();
    if let Some(handle) = opts.scroll_handle {
        let area = v_flex()
            .id("split-diff-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(handle)
            .font_family(mono)
            .text_size(px(11.5))
            .line_height(px(DIFF_VIRTUAL_ROW_HEIGHT))
            .children(hunk_elements);
        div()
            .id("split-diff-nonvirtual-root")
            .relative()
            .size_full()
            .overflow_hidden()
            .when_some(repo_leave, |el, repo| {
                el.on_hover(move |hovered, _, cx| {
                    if !*hovered {
                        repo.update(cx, |r, cx| r.clear_hovered_diff_hunk(cx));
                    }
                })
            })
            .child(area)
            .child(Scrollbar::vertical(handle).mode(ScrollbarMode::Always))
            .contain_text_selection("split-diff-selection")
            .into_any_element()
    } else {
        v_flex()
            .id("split-diff-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .font_family(mono)
            .text_size(px(11.5))
            .line_height(px(DIFF_VIRTUAL_ROW_HEIGHT))
            .children(hunk_elements)
            .contain_text_selection("split-diff-selection")
            .into_any_element()
    }
}

// 提交文件树缩进步长与基准左距：同级文件图标对齐目录文件夹列，文件名左缘一致且比父目录递进一级。
const COMMIT_TREE_DEPTH_STEP: f32 = 10.0;
const COMMIT_TREE_DIR_BASE_INDENT: f32 = 2.0;
const COMMIT_TREE_FILE_BASE_INDENT: f32 = 18.0;
const COMMIT_TREE_ROW_GAP: f32 = 3.0;

fn commit_tree_dir_indent(depth: usize) -> f32 {
    depth as f32 * COMMIT_TREE_DEPTH_STEP + COMMIT_TREE_DIR_BASE_INDENT
}

fn commit_tree_file_indent(depth: usize) -> f32 {
    depth as f32 * COMMIT_TREE_DEPTH_STEP + COMMIT_TREE_FILE_BASE_INDENT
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
    preview_lines: Arc<Vec<String>>,
    tree_scroll_handle: &UniformListScrollHandle,
    preview_scroll_handle: &UniformListScrollHandle,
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
    let row_count = flat_rows.len();
    let flat_rows_arc = Arc::new(flat_rows);
    let selected_file_owned = selected_file.clone();
    let commit_oid_owned = commit_oid.to_string();
    let repo_v = repo.clone();
    let overlay_v = overlay.clone();
    let secondary_bg = theme.secondary;
    let muted_fg = theme.muted_foreground;
    let fg = theme.foreground;

    h_flex()
        .size_full()
        .child(
            // 左侧提交文件树（按目录懒加载 + 虚拟化列表，支撑大目录瞬时滚动）
            div()
                .id("commit-tree-scroll")
                .relative()
                .w(px(280.0))
                .h_full()
                .flex_none()
                .overflow_hidden()
                .border_r_1()
                .border_color(theme.border)
                .p(px(6.0))
                .child(if is_loading_tree {
                    div()
                        .p(px(10.0))
                        .text_size(px(12.5))
                        .text_color(theme.muted_foreground)
                        .child(s().diff_loading_tree)
                        .into_any_element()
                } else if row_count == 0 {
                    div()
                        .p(px(10.0))
                        .text_size(px(12.5))
                        .text_color(theme.muted_foreground)
                        .child(s().diff_tree_empty)
                        .into_any_element()
                } else {
                    div()
                        .relative()
                        .size_full()
                        .child(
                            uniform_list(
                                "commit-tree-uniform-list",
                                row_count,
                                move |range, _window, _cx| {
                                    range
                                        .map(|idx| match &flat_rows_arc[idx] {
                                            FlatCommitTreeRow::Dir {
                                                name,
                                                rel_path,
                                                depth,
                                                is_expanded,
                                                is_loading,
                                            } => {
                                                let indent = px(commit_tree_dir_indent(*depth));
                                                let dir_key = rel_path.clone();
                                                let repo_toggle = repo_v.clone();
                                                h_flex()
                                                    .id(("commit-tree-dir", idx))
                                                    .w_full()
                                                    .h(px(24.0))
                                                    .pl(indent)
                                                    .pr(px(6.0))
                                                    .gap(px(COMMIT_TREE_ROW_GAP))
                                                    .rounded(px(4.0))
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .hover(move |h| h.bg(secondary_bg))
                                                    .on_click(move |_, _, cx| {
                                                        repo_toggle.update(cx, |r, cx| {
                                                            r.toggle_tree_dir(dir_key.clone(), cx);
                                                        });
                                                    })
                                                    .child(
                                                        Icon::new(if *is_expanded {
                                                            IconName::ChevronDown
                                                        } else {
                                                            IconName::ChevronRight
                                                        })
                                                        .size(px(12.0))
                                                        .text_color(muted_fg),
                                                    )
                                                    .child(
                                                        Icon::new(if *is_expanded {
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
                                                            .text_color(fg)
                                                            .child(name.clone()),
                                                    )
                                                    .when(*is_loading, |row| {
                                                        row.child(
                                                            div()
                                                                .flex_none()
                                                                .text_size(px(11.0))
                                                                .text_color(muted_fg)
                                                                .child(s().stash_loading_short),
                                                        )
                                                    })
                                                    .into_any_element()
                                            }
                                            FlatCommitTreeRow::File {
                                                leaf_name,
                                                full_path,
                                                depth,
                                            } => {
                                                let indent = px(commit_tree_file_indent(*depth));
                                                let is_sel = selected_file_owned.as_deref()
                                                    == Some(full_path.as_str());
                                                let repo_sel = repo_v.clone();
                                                h_flex()
                                                    .id(("commit-tree-file", idx))
                                                    .w_full()
                                                    .h(px(24.0))
                                                    .pl(indent)
                                                    .pr(px(6.0))
                                                    .gap(px(COMMIT_TREE_ROW_GAP))
                                                    .rounded(px(4.0))
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .when(is_sel, |el| el.bg(active_bg))
                                                    .when(!is_sel, |el| {
                                                        el.hover(move |h| {
                                                            h.bg(secondary_bg.opacity(0.7))
                                                        })
                                                    })
                                                    .on_click({
                                                        let full_path = full_path.clone();
                                                        move |_, _, cx| {
                                                            repo_sel.update(cx, |r, cx| {
                                                                r.select_tree_file(
                                                                    full_path.clone(),
                                                                    cx,
                                                                );
                                                            });
                                                        }
                                                    })
                                                    .on_mouse_down(MouseButton::Right, {
                                                        let overlay_ctx = overlay_v.clone();
                                                        let ctx_path = full_path.clone();
                                                        let ctx_oid = commit_oid_owned.clone();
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
                                                            .text_color(muted_fg),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_size(px(12.5))
                                                            .text_color(fg)
                                                            .child(leaf_name.clone()),
                                                    )
                                                    .into_any_element()
                                            }
                                        })
                                        .collect()
                                },
                            )
                            .size_full()
                            .track_scroll(tree_scroll_handle),
                        )
                        .child(
                            Scrollbar::vertical(tree_scroll_handle)
                                .mode(ScrollbarMode::Always),
                        )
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
                                                        fmt1(s().diff_truncated_256k_fmt, &size_text)
                                                    } else {
                                                        size_text
                                                    }),
                                            )
                                            .child(
                                                Button::new("tree-file-history")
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
                            .child(if p.is_binary {
                                v_flex()
                                    .flex_1()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(fmt1(s().diff_binary_preview_unsupported_fmt, format_byte_size(p.size)))
                                    .into_any_element()
                            } else {
                                let lang = detect_language(&p.path);
                                let line_count = preview_lines.len();
                                let lines_v = preview_lines.clone();
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .font_family(theme.mono_font_family.clone())
                                    .text_size(px(12.0))
                                    .line_height(px(18.0))
                                    .child(
                                        uniform_list(
                                            "commit-tree-preview-list",
                                            line_count,
                                            move |range, _window, cx| {
                                                let theme = cx.theme();
                                                let is_dark = theme.is_dark();
                                                range
                                                    .map(|idx| {
                                                        let content = &lines_v[idx];
                                                        let order = SELECTABLE_LINE_ORDER_BASE + idx as u64;
                                                        let selectable = build_selectable_line(
                                                            ("tree-preview-line", order),
                                                            content,
                                                            lang,
                                                            &[],
                                                            "",
                                                            ' ',
                                                            is_dark,
                                                        )
                                                        .document_order(order);
                                                        h_flex()
                                                            .w_full()
                                                            .h(px(18.0))
                                                            .px(px(6.0))
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .w(px(46.0))
                                                                    .flex_none()
                                                                    .pr(px(8.0))
                                                                    .text_right()
                                                                    .text_color(
                                                                        theme.muted_foreground,
                                                                    )
                                                                    .child((idx + 1).to_string()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .overflow_hidden()
                                                                    .whitespace_nowrap()
                                                                    .cursor_text()
                                                                    .text_color(theme.foreground)
                                                                    .child(selectable),
                                                            )
                                                    })
                                                    .collect()
                                            },
                                        )
                                        .size_full()
                                        .track_scroll(preview_scroll_handle),
                                    )
                                    .child(
                                        Scrollbar::vertical(preview_scroll_handle)
                                            .mode(ScrollbarMode::Always),
                                    )
                                    .contain_text_selection("tree-preview-selection")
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
                            s().diff_loading_file_content
                        } else {
                            s().diff_select_tree_file_hint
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
    let is_loading_selected_file_diff = state.is_loading_selected_file_diff;
    let selected_file_idx = state.selected_file_index;
    let detail = state.selected_diff.clone();
    let refs = if detail_tab == DetailTab::Details {
        state.selected_commit_refs()
    } else {
        Vec::new()
    };
    let details_files_scroll_handle = state.details_files_scroll_handle.clone();
    let changes_files_scroll_handle = state.changes_files_scroll_handle.clone();
    let commit_tree_scroll_handle = state.commit_tree_scroll_handle.clone();
    let tree_preview_scroll_handle = state.tree_preview_scroll_handle.clone();
    let theme = cx.theme();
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
                                .child(s().diff_tab_details),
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
                                    Some(d) => fmt1(s().diff_tab_changes_count_fmt, d.files.len()),
                                    None => s().diff_tab_changes.to_string(),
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
                                .child(s().diff_tab_tree),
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
                    s().diff_loading_commit
                } else {
                    s().diff_select_commit_hint
                })
                .into_any_element(),
            Some(d) => match detail_tab {
                DetailTab::Details => render_details_tab(
                    d.clone(),
                    &refs,
                    &details_files_scroll_handle,
                    repo,
                    overlay,
                    cx,
                ),
                DetailTab::Changes => {
                    let detail_list = d.clone();
                    let file_count = d.files.len();
                    let repo_list = repo.clone();
                    let overlay_list = overlay.clone();
                    h_flex()
                        .size_full()
                        .child(
                            div()
                                .relative()
                                .w(px(270.0))
                                .h_full()
                                .flex_none()
                                .border_r_1()
                                .border_color(theme.border)
                                .px(px(6.0))
                                .py(px(6.0))
                                .child(
                                    uniform_list(
                                        "commit-changes-files-list",
                                        file_count,
                                        move |range, _window, cx| {
                                            let theme = cx.theme();
                                            let is_dark = theme.is_dark();
                                            range
                                                .map(|idx| {
                                                    let f = &detail_list.files[idx];
                                                    let (badge_txt, badge_bg, badge_fg) =
                                                        file_kind_badge(f.kind, is_dark);
                                                    let is_active = idx == selected_file_idx;
                                                    let repo_file = repo_list.clone();
                                                    let overlay_ctx = overlay_list.clone();
                                                    let ctx_path = f.path.clone();
                                                    let ctx_oid = detail_list.oid.clone();
                                                    let ctx_is_deleted =
                                                        f.kind == FileChangeKind::Deleted;
                                                    h_flex()
                                                        .id(("diff-file-item", idx))
                                                        .w_full()
                                                        .h(px(22.0))
                                                        .px(px(6.0))
                                                        .gap(px(6.0))
                                                        .rounded(px(3.0))
                                                        .items_center()
                                                        .cursor_pointer()
                                                        .when(is_active, |row| {
                                                            row.bg(theme.secondary)
                                                                .text_color(theme.foreground)
                                                        })
                                                        .when(!is_active, |row| {
                                                            row.text_color(theme.foreground)
                                                                .hover(|h| {
                                                                    h.bg(theme
                                                                        .secondary
                                                                        .opacity(0.6))
                                                                })
                                                        })
                                                        .on_click(move |_, _, cx| {
                                                            repo_file.update(cx, |r, cx| {
                                                                r.select_file(idx, cx)
                                                            });
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Right,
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
                                                                            in_file_tree: false,
                                                                            is_deleted: ctx_is_deleted,
                                                                        },
                                                                        cx,
                                                                    );
                                                                });
                                                            },
                                                        )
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
                                                                .font_family(
                                                                    theme.mono_font_family.clone(),
                                                                )
                                                                .text_size(px(11.0))
                                                                .text_color(theme.muted_foreground)
                                                                .child(if !f.hunks_loaded {
                                                                    s().diff_pending_load.to_string()
                                                                } else {
                                                                    format!(
                                                                        "+{} -{}",
                                                                        f.additions, f.deletions
                                                                    )
                                                                }),
                                                        )
                                                })
                                                .collect()
                                        },
                                    )
                                    .size_full()
                                    .track_scroll(&changes_files_scroll_handle),
                                )
                                .child(
                                    Scrollbar::vertical(&changes_files_scroll_handle)
                                        .mode(ScrollbarMode::Always),
                                ),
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
                                                    )
                                                    .child(
                                                        Button::new("diff-file-reveal")
                                                            .ghost()
                                                            .xsmall()
                                                            .label(s().diff_reveal_in_explorer)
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
                                    .child(div().flex_1().w_full().min_h_0().child(
                                        if !file.hunks_loaded {
                                            let repo_retry = repo.clone();
                                            let mut pane = v_flex()
                                                .size_full()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(8.0))
                                                .text_sm()
                                                .text_color(theme.muted_foreground);
                                            if is_loading_selected_file_diff {
                                                pane = pane.child(s().compare_loading_file_diff);
                                            } else {
                                                pane = pane
                                                    .child(s().compare_file_diff_not_loaded)
                                                    .child(
                                                        Button::new("commit-file-diff-retry")
                                                            .outline()
                                                            .label(s().compare_load_diff)
                                                            .on_click(move |_, _, cx| {
                                                                repo_retry.update(cx, |r, cx| {
                                                                    r.ensure_selected_commit_file_loaded(cx);
                                                                    cx.notify();
                                                                });
                                                            }),
                                                    );
                                            }
                                            pane.into_any_element()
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
                            None => v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(s().diff_commit_no_files)
                                .into_any_element(),
                        },
                    ))
                    .into_any_element()
                }
                DetailTab::FileTree => {
                    let state = repo.read(cx);
                    let tree_children = state.commit_tree_children.clone();
                    let expanded_tree_dirs = state.expanded_tree_dirs.clone();
                    let loading_tree_dirs = state.loading_tree_dirs.clone();
                    let selected_tree_file = state.selected_tree_file.clone();
                    let selected_tree_preview = state.selected_tree_preview.clone();
                    let selected_tree_preview_lines = state.selected_tree_preview_lines.clone();
                    let is_loading_tree = state.is_loading_tree;
                    let is_loading_tree_preview = state.is_loading_tree_preview;
                    render_file_tree_tab(
                        &tree_children,
                        &expanded_tree_dirs,
                        &loading_tree_dirs,
                        &selected_tree_file,
                        selected_tree_preview.as_deref(),
                        selected_tree_preview_lines,
                        &commit_tree_scroll_handle,
                        &tree_preview_scroll_handle,
                        is_loading_tree,
                        is_loading_tree_preview,
                        &d.oid,
                        repo,
                        overlay,
                        cx,
                    )
                }
            },
        }))
}

#[cfg(test)]
mod tests {
    use super::{
        COMMIT_TREE_ROW_GAP, DiffSearchHitLocation, commit_tree_dir_indent,
        commit_tree_file_indent, count_diff_search_hits, estimate_diff_search_hit_y,
        locate_diff_search_hit,
    };
    use crate::git::types::{DiffFile, DiffHunk, DiffLine, DiffViewMode, FileChangeKind};

    #[test]
    fn test_commit_tree_indents_align_siblings_and_nest_under_parent() {
        // 与渲染行固定尺寸对应：目录为箭头 12 + 文件夹 13.5，文件图标 12.5
        for depth in 0..16 {
            let dir_label_x = commit_tree_dir_indent(depth)
                + 12.0
                + COMMIT_TREE_ROW_GAP
                + 13.5
                + COMMIT_TREE_ROW_GAP;
            let file_label_x =
                commit_tree_file_indent(depth) + 12.5 + COMMIT_TREE_ROW_GAP;
            assert!(
                (dir_label_x - file_label_x).abs() <= f32::EPSILON,
                "depth {depth} 同级目录与文件名左缘未对齐：{dir_label_x} != {file_label_x}"
            );

            let dir_folder_center =
                commit_tree_dir_indent(depth) + 12.0 + COMMIT_TREE_ROW_GAP + 13.5 / 2.0;
            let file_icon_center = commit_tree_file_indent(depth) + 12.5 / 2.0;
            assert!(
                (dir_folder_center - file_icon_center).abs() <= 0.5 + f32::EPSILON,
                "depth {depth} 同级目录与文件图标中心偏差过大"
            );

            let child_file_label_x =
                commit_tree_file_indent(depth + 1) + 12.5 + COMMIT_TREE_ROW_GAP;
            assert!(
                child_file_label_x > dir_label_x,
                "depth {} 子文件名未向右缩进于父目录：{child_file_label_x} <= {dir_label_x}",
                depth + 1
            );
        }
    }

    fn sample_diff_file() -> DiffFile {
        DiffFile {
            path: "src/main.rs".to_string(),
            kind: FileChangeKind::Modified,
            additions: 2,
            deletions: 1,
            hunks_loaded: true,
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
    fn test_line_order_starts_avoid_paint_order_and_band_collisions() {
        use super::line_order_starts;
        use crate::ui::syntax::SELECTABLE_LINE_ORDER_BASE;

        let mut lengths = vec![100_005usize];
        lengths.extend(std::iter::repeat_n(3usize, 120));
        let starts = line_order_starts(&lengths);
        assert_eq!(starts.len(), lengths.len());
        assert_eq!(starts[0], SELECTABLE_LINE_ORDER_BASE);

        let mut expected = SELECTABLE_LINE_ORDER_BASE;
        for (start, len) in starts.iter().zip(&lengths) {
            assert_eq!(*start, expected);
            expected += *len as u64;
        }

        let total_rows: usize = lengths.iter().sum();
        let left_orders: Vec<u64> = starts
            .iter()
            .zip(&lengths)
            .flat_map(|(start, len)| (0..*len as u64).map(move |i| start + i))
            .collect();
        let right_base = SELECTABLE_LINE_ORDER_BASE + total_rows as u64;
        assert!(left_orders.iter().all(|o| *o < right_base));
        assert!(left_orders.windows(2).all(|w| w[0] < w[1]));
        // 超过 100 个 hunk 或单 hunk 超过 10 万行时，右栏基准也不得与左栏序号重叠
        assert!(right_base > *left_orders.last().unwrap());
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

    #[core::prelude::v1::test]
    fn test_virtual_diff_threshold_and_search_hit_row() {
        use super::{
            VIRTUAL_DIFF_LINE_THRESHOLD, should_virtualize_diff, virtual_diff_search_hit_row,
        };

        let small = sample_diff_file();
        assert!(!should_virtualize_diff(&small));
        // hunk 0 有 2 行：标题占第 0 行，line 0 在第 1 行、line 1 在第 2 行，hunk 1 标题在第 3 行，hunk 1 line 0 在第 4 行
        assert_eq!(
            virtual_diff_search_hit_row(&small, "foo", 0, DiffViewMode::Unified),
            Some(1)
        );
        assert_eq!(
            virtual_diff_search_hit_row(&small, "foo", 2, DiffViewMode::Unified),
            Some(4)
        );
        // Split 模式下 hunk 0 的 1 删 1 增配成 1 行（第 1 行），hunk 1 标题在第 2 行，hunk 1 line 0 在第 3 行
        assert_eq!(
            virtual_diff_search_hit_row(&small, "foo", 2, DiffViewMode::SideBySide),
            Some(3)
        );

        let large_lines = (0..=VIRTUAL_DIFF_LINE_THRESHOLD)
            .map(|i| DiffLine {
                origin: '+',
                old_lineno: None,
                new_lineno: Some((i + 1) as u32),
                content: format!("let v_{i} = {i};"),
            })
            .collect();
        let large = DiffFile {
            path: "big.rs".to_string(),
            kind: FileChangeKind::Added,
            additions: VIRTUAL_DIFF_LINE_THRESHOLD + 1,
            deletions: 0,
            hunks: vec![DiffHunk {
                header: "@@ -0,0 +1,251 @@".to_string(),
                old_start: 0,
                old_lines: 0,
                new_start: 1,
                new_lines: (VIRTUAL_DIFF_LINE_THRESHOLD + 1) as u32,
                lines: large_lines,
            }],
            hunks_loaded: true,
            image_diff: None,
        };
        assert!(should_virtualize_diff(&large));
    }

    #[core::prelude::v1::test]
    fn test_virtual_diff_content_width_covers_long_ascii_cjk_and_split() {
        use super::virtual_diff_content_width;

        let long_ascii = "x".repeat(400);
        let long_cjk = "中".repeat(120);
        let with_tabs = "\t".repeat(80);
        let file = DiffFile {
            path: "long.txt".to_string(),
            kind: FileChangeKind::Modified,
            additions: 3,
            deletions: 0,
            hunks: vec![DiffHunk {
                header: "@@ -0,0 +1,3 @@".to_string(),
                old_start: 0,
                old_lines: 0,
                new_start: 1,
                new_lines: 3,
                lines: vec![
                    DiffLine {
                        origin: '+',
                        old_lineno: None,
                        new_lineno: Some(1),
                        content: long_ascii,
                    },
                    DiffLine {
                        origin: '+',
                        old_lineno: None,
                        new_lineno: Some(2),
                        content: long_cjk,
                    },
                    DiffLine {
                        origin: '+',
                        old_lineno: None,
                        new_lineno: Some(3),
                        content: with_tabs,
                    },
                ],
            }],
            hunks_loaded: true,
            image_diff: None,
        };

        let unified_w = virtual_diff_content_width(&file, DiffViewMode::Unified);
        // 400 个 ASCII 字符按 12px 等宽字体保守 7.5px/字符估算，外加行号与标记栏约 110px
        assert!(unified_w >= 400.0 * 7.5 + 110.0);
        // 120 个 CJK 字符每个按 2 列计，宽度也应能容纳整行（120 * 12px + 行号栏）
        assert!(unified_w >= 120.0 * 12.0 + 110.0);

        let split_w = virtual_diff_content_width(&file, DiffViewMode::SideBySide);
        // 分栏左右两侧各自都要能容纳最长行，不能被对侧压缩后由 overflow_x_hidden 裁掉
        assert!(split_w / 2.0 >= 400.0 * 7.5 + 50.0);
        assert!(split_w / 2.0 >= 120.0 * 12.0 + 50.0);
    }

    #[core::prelude::v1::test]
    fn test_intraline_guard_skips_giant_rewrite_block_and_layout_cache_hits() {
        use super::{
            MAX_INTRALINE_BLOCK_LEN, compute_line_intraline_ranges, ensure_split_virtual_diff_cache,
            ensure_virtual_diff_cache,
        };

        // 小块配对正常计算行内差异
        let small_lines = vec![
            DiffLine {
                origin: '-',
                old_lineno: Some(1),
                new_lineno: None,
                content: "let alpha = 1;".to_string(),
            },
            DiffLine {
                origin: '+',
                old_lineno: None,
                new_lineno: Some(1),
                content: "let beta = 1;".to_string(),
            },
        ];
        assert!(!compute_line_intraline_ranges(&small_lines, 0).is_empty());
        assert!(!compute_line_intraline_ranges(&small_lines, 1).is_empty());

        // 超大连续重写块自动跳过行内词级差异，避免滚动每帧跑数十次无意义 word-diff
        let mut giant_lines = Vec::new();
        for i in 0..=MAX_INTRALINE_BLOCK_LEN {
            giant_lines.push(DiffLine {
                origin: '-',
                old_lineno: Some((i + 1) as u32),
                new_lineno: None,
                content: format!("let old_{i} = {i};"),
            });
        }
        for i in 0..=MAX_INTRALINE_BLOCK_LEN {
            giant_lines.push(DiffLine {
                origin: '+',
                old_lineno: None,
                new_lineno: Some((i + 1) as u32),
                content: format!("let new_{i} = {i};"),
            });
        }
        assert!(compute_line_intraline_ranges(&giant_lines, 0).is_empty());
        assert!(compute_line_intraline_ranges(&giant_lines, MAX_INTRALINE_BLOCK_LEN + 1).is_empty());

        // 同一 DiffFile 连续滚动帧命中布局缓存，直接复用同一个 Arc
        let file = DiffFile {
            path: "rewrite.rs".to_string(),
            kind: FileChangeKind::Modified,
            additions: MAX_INTRALINE_BLOCK_LEN + 1,
            deletions: MAX_INTRALINE_BLOCK_LEN + 1,
            hunks: vec![DiffHunk {
                header: "@@ -1,41 +1,41 @@".to_string(),
                old_start: 1,
                old_lines: (MAX_INTRALINE_BLOCK_LEN + 1) as u32,
                new_start: 1,
                new_lines: (MAX_INTRALINE_BLOCK_LEN + 1) as u32,
                lines: giant_lines,
            }],
            hunks_loaded: true,
            image_diff: None,
        };
        let (u1, w1) = ensure_virtual_diff_cache(&file);
        let (u2, w2) = ensure_virtual_diff_cache(&file);
        assert!(std::sync::Arc::ptr_eq(&u1, &u2));
        assert_eq!(w1, w2);

        let (s1, sw1) = ensure_split_virtual_diff_cache(&file);
        let (s2, sw2) = ensure_split_virtual_diff_cache(&file);
        assert!(std::sync::Arc::ptr_eq(&s1, &s2));
        assert_eq!(sw1, sw2);
    }
}
