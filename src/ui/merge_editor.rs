use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::base::SelectableText;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::merge::{
    ConflictBlock, ConflictFileData, ConflictKind, ConflictResolution, MergeSegment,
    has_conflict_markers,
};
use crate::git::reader::GitReader;
use crate::i18n::{fmt1, fmt2, s};
use crate::state::repo_state::{RepoState, StatusBannerKind};
use crate::ui::context_menu::UiOverlayState;
use crate::ui::syntax::SELECTABLE_LINE_ORDER_BASE;

/// 公共上下文段自动折叠阈值（超过该行数默认折叠中间未变更行，仅保留首尾上下文）
pub(crate) const COMMON_FOLD_THRESHOLD: usize = 12;
/// 折叠长公共上下文段时首尾各保留的可见行数
pub(crate) const COMMON_FOLD_EDGE_LINES: usize = 4;

/// 三方合并冲突编辑器状态（挂载在 UiOverlayState 上）
#[derive(Clone, Debug)]
pub struct MergeEditorState {
    pub file_path: String,
    /// 当前仓库所有冲突文件列表，支持在编辑器内快速切换
    pub conflict_files: Vec<String>,
    pub data: Option<ConflictFileData>,
    pub is_loading: bool,
    pub load_error: Option<String>,
    /// 是否显示中间「共同祖先 (Base)」栏（默认开启，构成标准三方视图）
    pub show_base: bool,
    /// 当前高亮聚焦的冲突块序号（0-based）
    pub active_conflict: usize,
    /// 底部结果编辑器的最新文本镜像
    pub result_text: String,
    /// 用户是否在底部编辑器中手动修改过结果
    pub manual_edited: bool,
    /// 下一次 Editor Change 事件来自程序同步，不标记为 manual_edited
    pub suppress_next_change: bool,
    /// 后台加载完成或块选择变化后待写入 EditorState 的文本
    pub pending_editor_sync: Option<String>,
    /// 若结果仍含冲突标记，首次点击「保存并暂存」提示警告，二次点击可强制保存
    pub warn_markers_on_save: bool,
    /// 已手动展开的长公共上下文段索引集合（默认长公共段折叠以加速大文件冲突渲染）
    pub expanded_common_segments: HashSet<usize>,
}

impl MergeEditorState {
    pub fn loading(file_path: String, conflict_files: Vec<String>) -> Self {
        Self {
            file_path,
            conflict_files,
            data: None,
            is_loading: true,
            load_error: None,
            show_base: true,
            active_conflict: 0,
            result_text: String::new(),
            manual_edited: false,
            suppress_next_change: false,
            pending_editor_sync: None,
            warn_markers_on_save: false,
            expanded_common_segments: HashSet::new(),
        }
    }

    pub fn set_loaded(&mut self, data: ConflictFileData) {
        self.is_loading = false;
        self.load_error = None;
        let composed = if data.segments.is_empty() {
            data.workdir_content.clone()
        } else {
            data.compose_result()
        };
        self.result_text = composed.clone();
        self.pending_editor_sync = Some(composed);
        self.manual_edited = false;
        self.warn_markers_on_save = false;
        self.active_conflict = 0;
        self.expanded_common_segments.clear();
        self.data = Some(data);
    }

    /// 判断指定公共上下文段当前是否处于折叠状态
    pub fn is_common_segment_folded(&self, seg_idx: usize, line_count: usize) -> bool {
        line_count > COMMON_FOLD_THRESHOLD && !self.expanded_common_segments.contains(&seg_idx)
    }

    /// 切换单个公共上下文段的展开/折叠状态
    pub fn toggle_common_segment(&mut self, seg_idx: usize) {
        if !self.expanded_common_segments.remove(&seg_idx) {
            self.expanded_common_segments.insert(seg_idx);
        }
    }

    /// 当前文件是否存在可折叠的长公共上下文段
    pub fn has_foldable_common_segments(&self) -> bool {
        self.data.as_ref().is_some_and(|d| {
            d.segments.iter().any(|seg| {
                matches!(seg, MergeSegment::Common { lines, .. } if lines.len() > COMMON_FOLD_THRESHOLD)
            })
        })
    }

    /// 所有可折叠的长公共上下文段是否已全部展开
    pub fn all_common_segments_expanded(&self) -> bool {
        let Some(data) = self.data.as_ref() else {
            return false;
        };
        let mut any = false;
        for (idx, seg) in data.segments.iter().enumerate() {
            if let MergeSegment::Common { lines, .. } = seg
                && lines.len() > COMMON_FOLD_THRESHOLD
            {
                any = true;
                if !self.expanded_common_segments.contains(&idx) {
                    return false;
                }
            }
        }
        any
    }

    /// 一键展开或折叠全部长公共上下文段
    pub fn toggle_all_common_segments(&mut self) {
        if self.all_common_segments_expanded() {
            self.expanded_common_segments.clear();
        } else if let Some(data) = self.data.as_ref() {
            for (idx, seg) in data.segments.iter().enumerate() {
                if let MergeSegment::Common { lines, .. } = seg
                    && lines.len() > COMMON_FOLD_THRESHOLD
                {
                    self.expanded_common_segments.insert(idx);
                }
            }
        }
    }

    pub fn set_error(&mut self, err: String) {
        self.is_loading = false;
        self.load_error = Some(err);
    }

    /// 更新某个冲突块的解决策略并同步重算底部结果文本
    pub fn set_block_resolution(&mut self, block_id: usize, resolution: ConflictResolution) {
        if let Some(data) = self.data.as_mut()
            && data.set_block_resolution(block_id, resolution)
        {
            let composed = data.compose_result();
            self.result_text = composed.clone();
            self.pending_editor_sync = Some(composed);
            self.manual_edited = false;
            self.warn_markers_on_save = false;
            self.active_conflict = block_id;
        }
    }

    /// 对所有冲突块批量应用同一种策略并同步结果文本
    pub fn resolve_all(&mut self, resolution: ConflictResolution) {
        if let Some(data) = self.data.as_mut() {
            data.resolve_all(resolution);
            let composed = data.compose_result();
            self.result_text = composed.clone();
            self.pending_editor_sync = Some(composed);
            self.manual_edited = false;
            self.warn_markers_on_save = false;
        }
    }

    /// 从当前块选择重新生成底部结果文本（覆盖手动编辑）
    pub fn resync_from_blocks(&mut self) {
        if let Some(data) = self.data.as_ref() {
            let composed = data.compose_result();
            self.result_text = composed.clone();
            self.pending_editor_sync = Some(composed);
            self.manual_edited = false;
            self.warn_markers_on_save = false;
        }
    }

    pub fn step_conflict(&mut self, delta: isize) {
        let count = self.data.as_ref().map_or(0, ConflictFileData::conflict_count);
        if count == 0 {
            return;
        }
        let next = (self.active_conflict as isize + delta).rem_euclid(count as isize) as usize;
        self.active_conflict = next;
    }

    pub fn on_editor_text_changed(&mut self, new_text: String) {
        if self.suppress_next_change {
            self.suppress_next_change = false;
            self.result_text = new_text;
            return;
        }
        if new_text != self.result_text {
            self.result_text = new_text;
            self.manual_edited = true;
            self.warn_markers_on_save = false;
        }
    }
}

/// 异步打开三方合并冲突编辑器并从 Git Index Stage 1/2/3 与工作区加载冲突数据
pub fn open_merge_conflict_editor(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    file_path: String,
    cx: &mut App,
) {
    let (repo_path, conflict_files) = {
        let r = repo.read(cx);
        let list: Vec<String> = r
            .working_tree
            .conflicted
            .iter()
            .map(|f| f.path.clone())
            .collect();
        (r.repo_path.clone(), list)
    };

    overlay.update(cx, |o, cx| {
        o.open_merge_editor(
            MergeEditorState::loading(file_path.clone(), conflict_files),
            cx,
        );
    });

    let overlay_weak = overlay.downgrade();
    let target_path = file_path.clone();
    let bg = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let result = bg
            .spawn(async move {
                let reader = GitReader::open(&repo_path)?;
                reader.load_conflict_file(&target_path)
            })
            .await;
        let _ = overlay_weak.update(cx, |o, cx| {
            if let Some(editor) = o.merge_editor.as_mut()
                && editor.file_path == file_path
            {
                match result {
                    Ok(data) => editor.set_loaded(data),
                    Err(err) => editor.set_error(fmt1(s().merge_err_load_fmt, format_args!("{err:#}"))),
                }
                cx.notify();
            }
        });
    })
    .detach();
}

fn format_bytes(bytes: Option<u64>) -> String {
    match bytes {
        None => s().merge_side_deleted.to_string(),
        Some(b) if b < 1024 => format!("{b} B"),
        Some(b) if b < 1024 * 1024 => format!("{:.1} KB", b as f64 / 1024.0),
        Some(b) => format!("{:.2} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

/// 三方对照一组代码行在三列中的 `document_order` 起始基准
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct MergeColumnOrderBases {
    ours: u64,
    base: u64,
    theirs: u64,
}

impl MergeColumnOrderBases {
    /// 偏移 `delta` 行（用于折叠公共段中尾部切片接续头部切片的序号）
    fn offset_lines(self, delta: u64) -> Self {
        Self {
            ours: self.ours + delta,
            base: self.base + delta,
            theirs: self.theirs + delta,
        }
    }
}

/// 计算三方对照各片段首行在三列中的绝对 `document_order` 基准。
///
/// 三列按「ours → base → theirs」列优先区间排列，区间内部按实际渲染的视觉行顺序递增，
/// 保证在任意一栏纵向划选时不会串入其它栏或公共上下文；折叠公共段只为可见首尾行分配序号。
fn merge_three_way_doc_bases(
    segments: &[MergeSegment],
    expanded_common: &HashSet<usize>,
) -> Vec<MergeColumnOrderBases> {
    let mut local_starts = Vec::with_capacity(segments.len());
    let mut ours_total = 0u64;
    let mut base_total = 0u64;
    let mut theirs_total = 0u64;

    for (seg_idx, seg) in segments.iter().enumerate() {
        local_starts.push(MergeColumnOrderBases {
            ours: ours_total,
            base: base_total,
            theirs: theirs_total,
        });
        match seg {
            MergeSegment::Common { lines, .. } => {
                let visible = if lines.len() > COMMON_FOLD_THRESHOLD
                    && !expanded_common.contains(&seg_idx)
                {
                    (COMMON_FOLD_EDGE_LINES * 2) as u64
                } else {
                    lines.len() as u64
                };
                ours_total += visible;
                base_total += visible;
                theirs_total += visible;
            }
            MergeSegment::Conflict(block) => {
                ours_total += block.ours_lines.len() as u64;
                base_total += block.base_lines.as_deref().map_or(0, |l| l.len()) as u64;
                theirs_total += block.theirs_lines.len() as u64;
            }
        }
    }

    let band_ours = SELECTABLE_LINE_ORDER_BASE;
    let band_base = band_ours + ours_total;
    let band_theirs = band_base + base_total;
    local_starts
        .into_iter()
        .map(|s| MergeColumnOrderBases {
            ours: band_ours + s.ours,
            base: band_base + s.base,
            theirs: band_theirs + s.theirs,
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn render_code_lines_column(
    id_prefix: &'static str,
    doc_order_base: u64,
    lines: &[String],
    bg: Option<Rgba>,
    gutter_bg: Option<Rgba>,
    fg: Rgba,
    muted_fg: Rgba,
    mono_font: SharedString,
    start_lineno: usize,
    empty_placeholder: Option<&'static str>,
) -> AnyElement {
    if lines.is_empty() {
        return div()
            .flex_1()
            .min_w_0()
            .px(px(10.0))
            .py(px(6.0))
            .when_some(bg, |el, c| el.bg(c))
            .text_size(px(11.5))
            .text_color(muted_fg)
            .child(empty_placeholder.unwrap_or(s().merge_empty_placeholder))
            .into_any_element();
    }

    v_flex()
        .flex_1()
        .min_w_0()
        .when_some(bg, |el, c| el.bg(c))
        .font_family(mono_font)
        .text_size(px(12.0))
        .children(lines.iter().enumerate().map(|(i, line)| {
            let display_text = if line.is_empty() {
                " ".to_string()
            } else {
                line.clone()
            };
            let order = doc_order_base + i as u64;
            h_flex()
                .w_full()
                .items_start()
                .child(
                    div()
                        .w(px(38.0))
                        .flex_none()
                        .pr(px(8.0))
                        .py(px(1.5))
                        .text_right()
                        .text_size(px(11.0))
                        .text_color(muted_fg)
                        .when_some(gutter_bg, |g, c| g.bg(c))
                        .child((start_lineno + i).to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(px(8.0))
                        .py(px(1.5))
                        .cursor_text()
                        .text_color(fg)
                        .child(
                            SelectableText::new((id_prefix, order), display_text)
                                .document_order(order),
                        ),
                )
        }))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_conflict_block(
    block: &ConflictBlock,
    is_active: bool,
    show_base: bool,
    order_bases: MergeColumnOrderBases,
    overlay: &Entity<UiOverlayState>,
    is_dark: bool,
    mono_font: SharedString,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let block_id = block.id;
    let is_resolved = block.resolution.is_resolved();
    let has_base = block.base_lines.is_some();

    let border_col = if is_resolved {
        if is_dark {
            rgba(0x22C55E99)
        } else {
            rgba(0x16A34AAA)
        }
    } else if is_active {
        rgb(0xF59E0B)
    } else if is_dark {
        rgba(0xEF4444AA)
    } else {
        rgba(0xDC2626AA)
    };

    let header_bg = if is_resolved {
        if is_dark {
            rgba(0x14532D66)
        } else {
            rgba(0xDCFCE7FF)
        }
    } else if is_dark {
        rgba(0x7F1D1D66)
    } else {
        rgba(0xFEE2E2FF)
    };

    let status_fg = if is_resolved {
        if is_dark {
            rgb(0x86EFAC)
        } else {
            rgb(0x15803D)
        }
    } else if is_dark {
        rgb(0xFCA5A5)
    } else {
        rgb(0xB91C1C)
    };

    let ours_bg = if is_dark {
        rgba(0x1E3A8A44)
    } else {
        rgba(0xDBEAFE99)
    };
    let ours_gutter = if is_dark {
        rgba(0x1E3A8A66)
    } else {
        rgba(0xBFDBFEAA)
    };
    let base_bg = if is_dark {
        rgba(0x78350F33)
    } else {
        rgba(0xFEF3C799)
    };
    let base_gutter = if is_dark {
        rgba(0x78350F55)
    } else {
        rgba(0xFDE68AAA)
    };
    let theirs_bg = if is_dark {
        rgba(0x581C8744)
    } else {
        rgba(0xF3E8FFAA)
    };
    let theirs_gutter = if is_dark {
        rgba(0x581C8766)
    } else {
        rgba(0xE9D5FFBB)
    };

    let ov_ours = overlay.clone();
    let ov_theirs = overlay.clone();
    let ov_both1 = overlay.clone();
    let ov_both2 = overlay.clone();
    let ov_base = overlay.clone();
    let ov_none = overlay.clone();

    v_flex()
        .id(("merge-conflict-block", block_id))
        .w_full()
        .my(px(4.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(border_col)
        .overflow_hidden()
        .child(
            // 冲突块顶部操作栏
            h_flex()
                .w_full()
                .px(px(10.0))
                .py(px(5.0))
                .bg(header_bg)
                .border_b_1()
                .border_color(border_col)
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(status_fg)
                                .child(fmt2(
                                    s().merge_conflict_num_fmt,
                                    block_id + 1,
                                    block.resolution.label(),
                                )),
                        )
                        .when(is_active, |row| {
                            row.child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(rgba(0xF59E0B44))
                                    .text_size(px(10.5))
                                    .text_color(if is_dark {
                                        rgb(0xFCD34D)
                                    } else {
                                        rgb(0x92400E)
                                    })
                                    .child(s().merge_focused_badge),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            Button::new(("mc-ours", block_id))
                                .xsmall()
                                .when_else(
                                    block.resolution == ConflictResolution::Ours,
                                    |b| b.primary(),
                                    |b| b.outline(),
                                )
                                .label(s().changes_use_ours)
                                .on_click(move |_, _, cx| {
                                    ov_ours.update(cx, |o, cx| {
                                        if let Some(m) = o.merge_editor.as_mut() {
                                            m.set_block_resolution(
                                                block_id,
                                                ConflictResolution::Ours,
                                            );
                                            cx.notify();
                                        }
                                    });
                                }),
                        )
                        .child(
                            Button::new(("mc-theirs", block_id))
                                .xsmall()
                                .when_else(
                                    block.resolution == ConflictResolution::Theirs,
                                    |b| b.primary(),
                                    |b| b.outline(),
                                )
                                .label(s().changes_use_theirs)
                                .on_click(move |_, _, cx| {
                                    ov_theirs.update(cx, |o, cx| {
                                        if let Some(m) = o.merge_editor.as_mut() {
                                            m.set_block_resolution(
                                                block_id,
                                                ConflictResolution::Theirs,
                                            );
                                            cx.notify();
                                        }
                                    });
                                }),
                        )
                        .child(
                            Button::new(("mc-both-ours", block_id))
                                .xsmall()
                                .when_else(
                                    block.resolution == ConflictResolution::BothOursFirst,
                                    |b| b.primary(),
                                    |b| b.outline(),
                                )
                                .label(s().merge_keep_both)
                                .on_click(move |_, _, cx| {
                                    ov_both1.update(cx, |o, cx| {
                                        if let Some(m) = o.merge_editor.as_mut() {
                                            m.set_block_resolution(
                                                block_id,
                                                ConflictResolution::BothOursFirst,
                                            );
                                            cx.notify();
                                        }
                                    });
                                }),
                        )
                        .child(
                            Button::new(("mc-both-theirs", block_id))
                                .xsmall()
                                .with_variant(
                                    if block.resolution == ConflictResolution::BothTheirsFirst {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    },
                                )
                                .label(s().merge_theirs_first)
                                .on_click(move |_, _, cx| {
                                    ov_both2.update(cx, |o, cx| {
                                        if let Some(m) = o.merge_editor.as_mut() {
                                            m.set_block_resolution(
                                                block_id,
                                                ConflictResolution::BothTheirsFirst,
                                            );
                                            cx.notify();
                                        }
                                    });
                                }),
                        )
                        .when(has_base, |row| {
                            row.child(
                                Button::new(("mc-base", block_id))
                                    .xsmall()
                                    .with_variant(if block.resolution == ConflictResolution::Base {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label(s().merge_restore_base)
                                    .on_click(move |_, _, cx| {
                                        ov_base.update(cx, |o, cx| {
                                            if let Some(m) = o.merge_editor.as_mut() {
                                                m.set_block_resolution(
                                                    block_id,
                                                    ConflictResolution::Base,
                                                );
                                                cx.notify();
                                            }
                                        });
                                    }),
                            )
                        })
                        .child(
                            Button::new(("mc-none", block_id))
                                .xsmall()
                                .with_variant(if block.resolution == ConflictResolution::None {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .label(s().common_clear)
                                .on_click(move |_, _, cx| {
                                    ov_none.update(cx, |o, cx| {
                                        if let Some(m) = o.merge_editor.as_mut() {
                                            m.set_block_resolution(
                                                block_id,
                                                ConflictResolution::None,
                                            );
                                            cx.notify();
                                        }
                                    });
                                }),
                        ),
                ),
        )
        .child(
            // 三栏内容对照区：当前分支 (Ours) | 共同祖先 (Base) | 传入分支 (Theirs)
            h_flex()
                .w_full()
                .items_stretch()
                .child(render_code_lines_column(
                    "merge-blk-ours",
                    order_bases.ours,
                    &block.ours_lines,
                    Some(ours_bg),
                    Some(ours_gutter),
                    theme.foreground.into(),
                    theme.muted_foreground.into(),
                    mono_font.clone(),
                    1,
                    Some(s().merge_ours_empty),
                ))
                .when(show_base, |row| {
                    row.child(div().w(px(1.0)).bg(theme.border))
                        .child(render_code_lines_column(
                            "merge-blk-base",
                            order_bases.base,
                            block.base_lines.as_deref().unwrap_or(&[]),
                            Some(base_bg),
                            Some(base_gutter),
                            theme.foreground.into(),
                            theme.muted_foreground.into(),
                            mono_font.clone(),
                            1,
                            Some(if has_base {
                                s().merge_base_empty
                            } else {
                                s().merge_no_base
                            }),
                        ))
                })
                .child(div().w(px(1.0)).bg(theme.border))
                .child(render_code_lines_column(
                    "merge-blk-theirs",
                    order_bases.theirs,
                    &block.theirs_lines,
                    Some(theirs_bg),
                    Some(theirs_gutter),
                    theme.foreground.into(),
                    theme.muted_foreground.into(),
                    mono_font,
                    1,
                    Some(s().merge_theirs_empty),
                )),
        )
        .into_any_element()
}

fn render_special_conflict_view(
    data: &ConflictFileData,
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let path_ours = data.path.clone();
    let path_theirs = data.path.clone();
    let path_del = data.path.clone();
    let repo_ours = repo.clone();
    let repo_theirs = repo.clone();
    let repo_del = repo.clone();
    let ov_ours = overlay.clone();
    let ov_theirs = overlay.clone();
    let ov_del = overlay.clone();

    let desc = match data.kind {
        ConflictKind::Binary => fmt2(
            s().merge_binary_desc_fmt,
            format_bytes(data.binary_sizes.0),
            format_bytes(data.binary_sizes.1),
        ),
        ConflictKind::DeletedByUs => fmt2(
            s().merge_deleted_ours_desc_fmt,
            &data.ours_label,
            &data.theirs_label,
        ),
        ConflictKind::DeletedByThem => fmt2(
            s().merge_deleted_theirs_desc_fmt,
            &data.ours_label,
            &data.theirs_label,
        ),
        _ => String::new(),
    };

    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .gap(px(14.0))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(format!("{} — {}", data.kind.label(), data.path)),
        )
        .child(
            div()
                .max_w(px(560.0))
                .text_center()
                .text_size(px(13.0))
                .text_color(theme.muted_foreground)
                .child(desc),
        )
        .child(
            h_flex()
                .gap(px(10.0))
                .when(data.kind != ConflictKind::DeletedByUs, |row| {
                    row.child(
                        Button::new("special-resolve-ours")
                            .primary()
                            .small()
                            .label(fmt1(s().merge_keep_ours_ver_fmt, &data.ours_label))
                            .on_click(move |_, _, cx| {
                                repo_ours.update(cx, |r, cx| {
                                    r.run_resolve_conflict_ours(path_ours.clone(), cx);
                                });
                                ov_ours.update(cx, |o, cx| o.close_merge_editor(cx));
                            }),
                    )
                })
                .when(data.kind != ConflictKind::DeletedByThem, |row| {
                    row.child(
                        Button::new("special-resolve-theirs")
                            .primary()
                            .small()
                            .label(fmt1(s().merge_keep_theirs_ver_fmt, &data.theirs_label))
                            .on_click(move |_, _, cx| {
                                repo_theirs.update(cx, |r, cx| {
                                    r.run_resolve_conflict_theirs(path_theirs.clone(), cx);
                                });
                                ov_theirs.update(cx, |o, cx| o.close_merge_editor(cx));
                            }),
                    )
                })
                .child(
                    Button::new("special-resolve-delete")
                        .danger()
                        .small()
                        .label(s().merge_delete_and_stage)
                        .on_click(move |_, _, cx| {
                            repo_del.update(cx, |r, cx| {
                                r.run_resolve_conflict_delete(path_del.clone(), cx);
                            });
                            ov_del.update(cx, |o, cx| o.close_merge_editor(cx));
                        }),
                ),
        )
        .into_any_element()
}

/// 渲染三方合并冲突编辑器全屏弹窗浮层
pub fn render_merge_editor_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    merge_result_editor: &Entity<EditorState>,
    cx: &App,
) -> Option<AnyElement> {
    let state = overlay.read(cx).merge_editor.clone()?;
    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let mono_font = theme.mono_font_family.clone();

    let conflict_count = state.data.as_ref().map_or(0, ConflictFileData::conflict_count);
    let unresolved_count = state
        .data
        .as_ref()
        .map_or(0, ConflictFileData::unresolved_count);
    let is_special = state.data.as_ref().is_some_and(|d| {
        matches!(
            d.kind,
            ConflictKind::Binary | ConflictKind::DeletedByUs | ConflictKind::DeletedByThem
        )
    });
    let markers_remaining = has_conflict_markers(&state.result_text);

    let ov_close = overlay.clone();
    let ov_prev = overlay.clone();
    let ov_next = overlay.clone();
    let ov_all_ours = overlay.clone();
    let ov_all_theirs = overlay.clone();
    let ov_all_both = overlay.clone();
    let ov_reset = overlay.clone();
    let ov_toggle_base = overlay.clone();
    let ov_toggle_all_common = overlay.clone();
    let ov_resync = overlay.clone();
    let ov_save_only = overlay.clone();
    let ov_save_stage = overlay.clone();
    let repo_save_only = repo.clone();
    let repo_save_stage = repo.clone();
    let editor_save_only = merge_result_editor.clone();
    let editor_save_stage = merge_result_editor.clone();
    let path_save_only = state.file_path.clone();
    let path_save_stage = state.file_path.clone();

    let (ours_label, theirs_label, kind_label) = state
        .data
        .as_ref()
        .map(|d| (d.ours_label.clone(), d.theirs_label.clone(), d.kind.label()))
        .unwrap_or_else(|| (s().merge_ours_default.to_string(), s().merge_theirs_default.to_string(), s().merge_loading_short));

    let show_base = state.show_base;
    let active_conflict = state.active_conflict;
    let manual_edited = state.manual_edited;
    let warn_markers = state.warn_markers_on_save;
    let has_foldable_common = state.has_foldable_common_segments();
    let all_common_expanded = state.all_common_segments_expanded();

    let body_el: AnyElement = if state.is_loading {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(s().merge_loading_3way)
            .into_any_element()
    } else if let Some(err) = state.load_error.clone() {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .text_sm()
            .text_color(rgb(0xEF4444))
            .child(err)
            .into_any_element()
    } else if let Some(data) = state.data.as_ref() {
        if is_special {
            render_special_conflict_view(data, repo, overlay, cx)
        } else {
            // 上半区：三方对照与按块选择；下半区：可实时编辑的合并结果代码编辑器
            let segment_order_bases =
                merge_three_way_doc_bases(&data.segments, &state.expanded_common_segments);
            let top_three_way = v_flex()
                .size_full()
                .min_h_0()
                .child(
                    // 三栏列头
                    h_flex()
                        .w_full()
                        .h(px(30.0))
                        .border_b_1()
                        .border_color(theme.border)
                        .bg(theme.sidebar)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(10.0))
                                .items_center()
                                .gap(px(6.0))
                                .text_color(if is_dark {
                                    rgb(0x93C5FD)
                                } else {
                                    rgb(0x1D4ED8)
                                })
                                .child(fmt1(s().merge_pane_ours_fmt, &ours_label)),
                        )
                        .when(show_base, |row| {
                            row.child(div().w(px(1.0)).h_full().bg(theme.border))
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .px(px(10.0))
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_color(if is_dark {
                                            rgb(0xFCD34D)
                                        } else {
                                            rgb(0xB45309)
                                        })
                                        .child(s().merge_pane_base),
                                )
                        })
                        .child(div().w(px(1.0)).h_full().bg(theme.border))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(10.0))
                                .items_center()
                                .gap(px(6.0))
                                .text_color(if is_dark {
                                    rgb(0xD8B4FE)
                                } else {
                                    rgb(0x7E22CE)
                                })
                                .child(fmt1(s().merge_pane_theirs_fmt, &theirs_label)),
                        ),
                )
                .child(
                    v_flex()
                        .id("merge-three-way-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .p(px(8.0))
                        .gap(px(2.0))
                        .children(data.segments.iter().enumerate().map(|(seg_idx, seg)| match seg {
                            MergeSegment::Common { start_line, lines } => {
                                let seg_bases = segment_order_bases[seg_idx];
                                let render_common_slice = |
                                    slice: &[String],
                                    slice_start: usize,
                                    bases: MergeColumnOrderBases,
                                | {
                                    h_flex()
                                        .w_full()
                                        .items_stretch()
                                        .opacity(0.82)
                                        .child(render_code_lines_column(
                                            "merge-cmn-ours",
                                            bases.ours,
                                            slice,
                                            None,
                                            None,
                                            theme.foreground.into(),
                                            theme.muted_foreground.into(),
                                            mono_font.clone(),
                                            slice_start,
                                            None,
                                        ))
                                        .when(show_base, |row| {
                                            row.child(div().w(px(1.0)).bg(theme.border)).child(
                                                render_code_lines_column(
                                                    "merge-cmn-base",
                                                    bases.base,
                                                    slice,
                                                    None,
                                                    None,
                                                    theme.muted_foreground.into(),
                                                    theme.muted_foreground.into(),
                                                    mono_font.clone(),
                                                    slice_start,
                                                    None,
                                                ),
                                            )
                                        })
                                        .child(div().w(px(1.0)).bg(theme.border))
                                        .child(render_code_lines_column(
                                            "merge-cmn-theirs",
                                            bases.theirs,
                                            slice,
                                            None,
                                            None,
                                            theme.foreground.into(),
                                            theme.muted_foreground.into(),
                                            mono_font.clone(),
                                            slice_start,
                                            None,
                                        ))
                                };

                                if state.is_common_segment_folded(seg_idx, lines.len()) {
                                    // 长公共上下文段默认折叠中间未变更行，避免数千行大文件冲突时铺开海量 DOM 节点
                                    let head = &lines[..COMMON_FOLD_EDGE_LINES];
                                    let tail_offset = lines.len() - COMMON_FOLD_EDGE_LINES;
                                    let tail = &lines[tail_offset..];
                                    let tail_bases = seg_bases.offset_lines(head.len() as u64);
                                    let hidden_count = lines.len() - COMMON_FOLD_EDGE_LINES * 2;
                                    let ov_expand = overlay.clone();
                                    v_flex()
                                        .id(("merge-common-seg", seg_idx))
                                        .w_full()
                                        .child(render_common_slice(head, *start_line, seg_bases))
                                        .child(
                                            h_flex()
                                                .id(("merge-common-fold-btn", seg_idx))
                                                .w_full()
                                                .my(px(2.0))
                                                .px(px(10.0))
                                                .py(px(3.5))
                                                .rounded(px(4.0))
                                                .bg(theme.secondary.opacity(0.75))
                                                .border_1()
                                                .border_color(theme.border)
                                                .items_center()
                                                .justify_center()
                                                .gap(px(6.0))
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(theme.muted_foreground)
                                                .hover(|h| {
                                                    h.bg(theme.secondary)
                                                        .text_color(theme.foreground)
                                                })
                                                .on_click(move |_, _, cx| {
                                                    ov_expand.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.toggle_common_segment(seg_idx);
                                                            cx.notify();
                                                        }
                                                    });
                                                })
                                                .child(fmt1(s().merge_folded_ctx_fmt, hidden_count)),
                                        )
                                        .child(render_common_slice(
                                            tail,
                                            *start_line + tail_offset,
                                            tail_bases,
                                        ))
                                        .into_any_element()
                                } else if lines.len() > COMMON_FOLD_THRESHOLD {
                                    let ov_collapse = overlay.clone();
                                    let total = lines.len();
                                    v_flex()
                                        .id(("merge-common-seg", seg_idx))
                                        .w_full()
                                        .child(
                                            h_flex()
                                                .id(("merge-common-collapse-btn", seg_idx))
                                                .w_full()
                                                .mb(px(2.0))
                                                .px(px(10.0))
                                                .py(px(2.5))
                                                .rounded(px(4.0))
                                                .bg(theme.secondary.opacity(0.45))
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(theme.muted_foreground)
                                                .hover(|h| {
                                                    h.bg(theme.secondary)
                                                        .text_color(theme.foreground)
                                                })
                                                .on_click(move |_, _, cx| {
                                                    ov_collapse.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.toggle_common_segment(seg_idx);
                                                            cx.notify();
                                                        }
                                                    });
                                                })
                                                .child(fmt1(s().merge_collapse_ctx_fmt, total)),
                                        )
                                        .child(render_common_slice(lines, *start_line, seg_bases))
                                        .into_any_element()
                                } else {
                                    render_common_slice(lines, *start_line, seg_bases)
                                        .id(("merge-common-seg", seg_idx))
                                        .into_any_element()
                                }
                            }
                            MergeSegment::Conflict(block) => render_conflict_block(
                                block,
                                block.id == active_conflict,
                                show_base,
                                segment_order_bases[seg_idx],
                                overlay,
                                is_dark,
                                mono_font.clone(),
                                cx,
                            ),
                        }))
                        .contain_text_selection("merge-three-way-selection"),
                );

            let bottom_result = v_flex()
                .size_full()
                .min_h_0()
                .bg(theme.background)
                .child(
                    h_flex()
                        .w_full()
                        .h(px(32.0))
                        .px(px(10.0))
                        .bg(theme.title_bar)
                        .border_b_1()
                        .border_color(theme.border)
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.foreground)
                                        .child(s().merge_result_header),
                                )
                                .when(manual_edited, |row| {
                                    row.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(rgba(0x3B82F633))
                                            .text_size(px(11.0))
                                            .text_color(rgb(0x60A5FA))
                                            .child(s().merge_manual_edited),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(if markers_remaining {
                                            rgb(0xEF4444)
                                        } else if is_dark {
                                            rgb(0x4ADE80)
                                        } else {
                                            rgb(0x15803D)
                                        })
                                        .child(if markers_remaining {
                                            s().merge_markers_remain
                                        } else {
                                            s().merge_markers_clean
                                        }),
                                ),
                        )
                        .when(manual_edited, |bar| {
                            bar.child(
                                Button::new("merge-resync-blocks")
                                    .ghost()
                                    .xsmall()
                                    .label(s().merge_regen_from_top)
                                    .on_click(move |_, _, cx| {
                                        ov_resync.update(cx, |o, cx| {
                                            if let Some(m) = o.merge_editor.as_mut() {
                                                m.resync_from_blocks();
                                                cx.notify();
                                            }
                                        });
                                    }),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .child(
                            Editor::new(merge_result_editor)
                                .h_full()
                                .w_full()
                                .bordered(false),
                        ),
                );

            v_resizable("tine-merge-editor-split")
                .child(
                    resizable_panel()
                        .size(px(360.0))
                        .size_range(px(180.0)..px(900.0))
                        .child(top_three_way),
                )
                .child(
                    resizable_panel()
                        .size_range(px(160.0)..px(900.0))
                        .child(bottom_result),
                )
                .into_any_element()
        }
    } else {
        div().flex_1().into_any_element()
    };

    Some(
        div()
            .id("merge-editor-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000099))
            .flex()
            .items_center()
            .justify_center()
            .p(px(18.0))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                v_flex()
                    .id("merge-editor-dialog")
                    .w_full()
                    .h_full()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(px(10.0))
                    .shadow_lg()
                    .overflow_hidden()
                    .child(
                        // 顶部标题与文件切换栏
                        h_flex()
                            .w_full()
                            .h(px(44.0))
                            .px(px(14.0))
                            .bg(theme.title_bar)
                            .border_b_1()
                            .border_color(theme.border)
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Icon::new(IconName::GitBranch)
                                            .size(px(15.0))
                                            .text_color(rgb(0xF59E0B)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.foreground)
                                            .child(s().merge_title),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(theme.secondary)
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(px(12.0))
                                            .text_color(theme.foreground)
                                            .truncate()
                                            .child(state.file_path.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(if unresolved_count == 0 && !markers_remaining {
                                                rgba(0x22C55E33)
                                            } else {
                                                rgba(0xEF444433)
                                            })
                                            .text_size(px(11.5))
                                            .text_color(
                                                if unresolved_count == 0 && !markers_remaining {
                                                    if is_dark {
                                                        rgb(0x86EFAC)
                                                    } else {
                                                        rgb(0x15803D)
                                                    }
                                                } else if is_dark {
                                                    rgb(0xFCA5A5)
                                                } else {
                                                    rgb(0xB91C1C)
                                                },
                                            )
                                            .child(if is_special {
                                                kind_label.to_string()
                                            } else if conflict_count == 0 {
                                                s().merge_no_markers.to_string()
                                            } else if unresolved_count == 0 {
                                                fmt1(s().merge_all_chosen_fmt, conflict_count)
                                            } else {
                                                fmt2(s().merge_unresolved_fmt, unresolved_count, conflict_count)
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(!is_special && conflict_count > 0, |bar| {
                                        bar.child(
                                            Button::new("merge-prev-conflict")
                                                .outline()
                                                .xsmall()
                                                .label(s().merge_prev_conflict)
                                                .on_click(move |_, _, cx| {
                                                    ov_prev.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.step_conflict(-1);
                                                            cx.notify();
                                                        }
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("merge-next-conflict")
                                                .outline()
                                                .xsmall()
                                                .label(s().merge_next_conflict)
                                                .on_click(move |_, _, cx| {
                                                    ov_next.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.step_conflict(1);
                                                            cx.notify();
                                                        }
                                                    });
                                                }),
                                        )
                                        .child(
                                            div()
                                                .w(px(1.0))
                                                .h(px(16.0))
                                                .mx(px(2.0))
                                                .bg(theme.border),
                                        )
                                        .child(
                                            Button::new("merge-all-ours")
                                                .ghost()
                                                .xsmall()
                                                .label(s().merge_all_ours)
                                                .on_click(move |_, _, cx| {
                                                    ov_all_ours.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.resolve_all(ConflictResolution::Ours);
                                                            cx.notify();
                                                        }
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("merge-all-theirs")
                                                .ghost()
                                                .xsmall()
                                                .label(s().merge_all_theirs)
                                                .on_click(move |_, _, cx| {
                                                    ov_all_theirs.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.resolve_all(
                                                                ConflictResolution::Theirs,
                                                            );
                                                            cx.notify();
                                                        }
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("merge-all-both")
                                                .ghost()
                                                .xsmall()
                                                .label(s().merge_all_both)
                                                .on_click(move |_, _, cx| {
                                                    ov_all_both.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.resolve_all(
                                                                ConflictResolution::BothOursFirst,
                                                            );
                                                            cx.notify();
                                                        }
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("merge-reset-all")
                                                .ghost()
                                                .xsmall()
                                                .label(s().merge_reset)
                                                .on_click(move |_, _, cx| {
                                                    ov_reset.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.resolve_all(
                                                                ConflictResolution::Unresolved,
                                                            );
                                                            cx.notify();
                                                        }
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("merge-toggle-base")
                                                .xsmall()
                                                .when_else(show_base, |b| b.primary(), |b| b.outline())
                                                .label(if show_base {
                                                    s().merge_3pane_btn
                                                } else {
                                                    s().merge_2pane_btn
                                                })
                                                .on_click(move |_, _, cx| {
                                                    ov_toggle_base.update(cx, |o, cx| {
                                                        if let Some(m) = o.merge_editor.as_mut() {
                                                            m.show_base = !m.show_base;
                                                            cx.notify();
                                                        }
                                                    });
                                                }),
                                        )
                                        .when(has_foldable_common, |bar| {
                                            bar.child(
                                                Button::new("merge-toggle-all-common")
                                                    .outline()
                                                    .xsmall()
                                                    .label(if all_common_expanded {
                                                        s().merge_fold_ctx_btn
                                                    } else {
                                                        s().merge_expand_ctx_btn
                                                    })
                                                    .on_click(move |_, _, cx| {
                                                        ov_toggle_all_common.update(cx, |o, cx| {
                                                            if let Some(m) = o.merge_editor.as_mut() {
                                                                m.toggle_all_common_segments();
                                                                cx.notify();
                                                            }
                                                        });
                                                    }),
                                            )
                                        })
                                    })
                                    .child(
                                        Button::new("merge-editor-close")
                                            .ghost()
                                            .xsmall()
                                            .label(s().common_close)
                                            .on_click(move |_, _, cx| {
                                                ov_close
                                                    .update(cx, |o, cx| o.close_merge_editor(cx));
                                            }),
                                    ),
                            ),
                    )
                    .when(state.conflict_files.len() > 1, |dialog| {
                        // 多冲突文件快捷切换标签栏
                        let current_file = state.file_path.clone();
                        dialog.child(
                            h_flex()
                                .w_full()
                                .px(px(12.0))
                                .py(px(5.0))
                                .gap(px(6.0))
                                .bg(theme.sidebar)
                                .border_b_1()
                                .border_color(theme.border)
                                .items_center()
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.5))
                                        .text_color(theme.muted_foreground)
                                        .child(fmt1(
                                            s().merge_conflict_files_fmt,
                                            state.conflict_files.len(),
                                        )),
                                )
                                .children(state.conflict_files.iter().enumerate().map(
                                    |(idx, fpath)| {
                                        let is_cur = *fpath == current_file;
                                        let ov_sw = overlay.clone();
                                        let repo_sw = repo.clone();
                                        let target = fpath.clone();
                                        Button::new(("merge-switch-file", idx))
                                            .xsmall()
                                            .when_else(is_cur, |b| b.primary(), |b| b.outline())
                                            .label(fpath.clone())
                                            .on_click(move |_, _, cx| {
                                                if !is_cur {
                                                    open_merge_conflict_editor(
                                                        &ov_sw,
                                                        &repo_sw,
                                                        target.clone(),
                                                        cx,
                                                    );
                                                }
                                            })
                                    },
                                )),
                        )
                    })
                    .child(div().flex_1().w_full().min_h_0().child(body_el))
                    .when(!is_special && state.data.is_some(), |dialog| {
                        dialog.child(
                            // 底部操作与保存栏
                            h_flex()
                                .w_full()
                                .h(px(46.0))
                                .px(px(14.0))
                                .bg(theme.title_bar)
                                .border_t_1()
                                .border_color(theme.border)
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.0))
                                        .text_color(if warn_markers {
                                            Hsla::from(rgb(0xEF4444))
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .child(if warn_markers {
                                            s().merge_warn_force_save
                                        } else {
                                            s().merge_footer_hint
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .flex_none()
                                        .gap(px(8.0))
                                        .child(
                                            Button::new("merge-save-only")
                                                .outline()
                                                .small()
                                                .label(s().merge_save_only)
                                                .on_click(move |_, _, cx| {
                                                    let content =
                                                        editor_save_only.read(cx).value().to_string();
                                                    repo_save_only.update(cx, |r, cx| {
                                                        r.run_save_resolved_conflict(
                                                            path_save_only.clone(),
                                                            content,
                                                            false,
                                                            cx,
                                                        );
                                                    });
                                                    ov_save_only.update(cx, |o, cx| {
                                                        o.close_merge_editor(cx);
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("merge-save-and-stage")
                                                .primary()
                                                .small()
                                                .label(if warn_markers {
                                                    s().merge_force_save_stage
                                                } else {
                                                    s().merge_save_mark_resolved
                                                })
                                                .on_click(move |_, _, cx| {
                                                    let content =
                                                        editor_save_stage.read(cx).value().to_string();
                                                    if has_conflict_markers(&content)
                                                        && !warn_markers
                                                    {
                                                        ov_save_stage.update(cx, |o, cx| {
                                                            if let Some(m) =
                                                                o.merge_editor.as_mut()
                                                            {
                                                                m.warn_markers_on_save = true;
                                                                cx.notify();
                                                            }
                                                        });
                                                        repo_save_stage.update(cx, |r, cx| {
                                                            r.show_feedback(
                                                                StatusBannerKind::Error,
                                                                s().merge_err_markers_remain,
                                                                cx,
                                                            );
                                                        });
                                                        return;
                                                    }
                                                    repo_save_stage.update(cx, |r, cx| {
                                                        r.run_save_resolved_conflict(
                                                            path_save_stage.clone(),
                                                            content,
                                                            true,
                                                            cx,
                                                        );
                                                    });
                                                    ov_save_stage.update(cx, |o, cx| {
                                                        o.close_merge_editor(cx);
                                                    });
                                                }),
                                        ),
                                ),
                        )
                    }),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn merge_three_way_doc_bases_keep_columns_monotonic_and_disjoint() {
        let big_lines: Vec<String> = (0..100_005).map(|i| format!("line {i}")).collect();
        let segments = vec![
            MergeSegment::Common {
                start_line: 1,
                lines: (0..30).map(|i| format!("c0-{i}")).collect(),
            },
            MergeSegment::Conflict(ConflictBlock {
                id: 0,
                ours_label: "ours".to_string(),
                base_label: Some("base".to_string()),
                theirs_label: "theirs".to_string(),
                ours_lines: vec!["o1".into(), "o2".into(), "o3".into()],
                base_lines: Some(vec!["b1".into(), "b2".into()]),
                theirs_lines: vec!["t1".into(), "t2".into(), "t3".into(), "t4".into()],
                resolution: ConflictResolution::Unresolved,
            }),
            MergeSegment::Common {
                start_line: 40,
                lines: big_lines,
            },
            MergeSegment::Conflict(ConflictBlock {
                id: 1,
                ours_label: "ours".to_string(),
                base_label: None,
                theirs_label: "theirs".to_string(),
                ours_lines: vec!["o4".into(), "o5".into()],
                base_lines: None,
                theirs_lines: vec!["t5".into()],
                resolution: ConflictResolution::Unresolved,
            }),
        ];
        let expanded = HashSet::from([2usize]);
        let bases = merge_three_way_doc_bases(&segments, &expanded);
        assert_eq!(bases.len(), segments.len());

        let mut col_orders: [Vec<u64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for (seg_idx, seg) in segments.iter().enumerate() {
            let seg_base = bases[seg_idx];
            match seg {
                MergeSegment::Common { lines, .. } => {
                    if lines.len() > COMMON_FOLD_THRESHOLD && !expanded.contains(&seg_idx) {
                        let edge = COMMON_FOLD_EDGE_LINES as u64;
                        let tail_base = seg_base.offset_lines(edge);
                        let first_cols = [seg_base.ours, seg_base.base, seg_base.theirs];
                        let tail_cols = [tail_base.ours, tail_base.base, tail_base.theirs];
                        for col in 0..3 {
                            for i in 0..COMMON_FOLD_EDGE_LINES {
                                col_orders[col].push(first_cols[col] + i as u64);
                            }
                            for i in 0..COMMON_FOLD_EDGE_LINES {
                                col_orders[col].push(tail_cols[col] + i as u64);
                            }
                        }
                    } else {
                        let first_cols = [seg_base.ours, seg_base.base, seg_base.theirs];
                        for (col, orders) in col_orders.iter_mut().enumerate() {
                            let first = first_cols[col];
                            for i in 0..lines.len() {
                                orders.push(first + i as u64);
                            }
                        }
                    }
                }
                MergeSegment::Conflict(block) => {
                    let lens = [
                        block.ours_lines.len(),
                        block.base_lines.as_deref().map_or(0, |l| l.len()),
                        block.theirs_lines.len(),
                    ];
                    let first_cols = [seg_base.ours, seg_base.base, seg_base.theirs];
                    for (col, len) in lens.into_iter().enumerate() {
                        let first = first_cols[col];
                        for i in 0..len {
                            col_orders[col].push(first + i as u64);
                        }
                    }
                }
            }
        }

        for orders in &col_orders {
            assert!(orders.windows(2).all(|w| w[0] < w[1]));
        }
        let mut all = col_orders.concat();
        let total = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), total, "任意两行的 document_order 不得重复");

        // 各栏序号区间互不重叠（有序数组只需比较首尾即可证明任意栏内区间不含其它栏序号）
        assert!(!col_orders[0].is_empty() && !col_orders[1].is_empty() && !col_orders[2].is_empty());
        assert!(col_orders[0].last() < col_orders[1].first());
        assert!(col_orders[1].last() < col_orders[2].first());
    }

    fn sample_conflict_data() -> ConflictFileData {
        let segments = vec![
            MergeSegment::Common {
                start_line: 1,
                lines: vec!["fn demo() {".to_string()],
            },
            MergeSegment::Conflict(ConflictBlock {
                id: 0,
                ours_label: "main".to_string(),
                base_label: Some("base".to_string()),
                theirs_label: "feature".to_string(),
                ours_lines: vec!["    let value = 1;".to_string()],
                base_lines: Some(vec!["    let value = 0;".to_string()]),
                theirs_lines: vec!["    let value = 2;".to_string()],
                resolution: ConflictResolution::Unresolved,
            }),
            MergeSegment::Common {
                start_line: 6,
                lines: vec!["".to_string(), "    // 分隔上下文".to_string()],
            },
            MergeSegment::Conflict(ConflictBlock {
                id: 1,
                ours_label: "main".to_string(),
                base_label: None,
                theirs_label: "feature".to_string(),
                ours_lines: vec!["    let added = \"ours\";".to_string()],
                base_lines: None,
                theirs_lines: vec!["    let added = \"theirs\";".to_string()],
                resolution: ConflictResolution::Unresolved,
            }),
            MergeSegment::Common {
                start_line: 12,
                lines: vec!["}".to_string()],
            },
        ];
        ConflictFileData {
            path: "demo.rs".to_string(),
            kind: ConflictKind::BothModified,
            ours_label: "main".to_string(),
            theirs_label: "feature".to_string(),
            base_content: Some("fn demo() {\n    let value = 0;\n}\n".to_string()),
            ours_content: None,
            theirs_content: None,
            workdir_content: String::new(),
            use_crlf: false,
            trailing_newline: true,
            binary_sizes: (None, None),
            segments,
        }
    }

    #[core::prelude::v1::test]
    fn test_merge_editor_state_load_manual_edit_and_resync() {
        let mut state = MergeEditorState::loading(
            "demo.rs".to_string(),
            vec!["demo.rs".to_string(), "other.rs".to_string()],
        );
        assert!(state.is_loading);
        assert!(state.data.is_none());
        assert_eq!(state.conflict_files.len(), 2);

        state.set_loaded(sample_conflict_data());
        assert!(!state.is_loading);
        assert!(!state.manual_edited);
        assert_eq!(state.active_conflict, 0);
        assert_eq!(state.data.as_ref().unwrap().unresolved_count(), 2);
        assert!(has_conflict_markers(&state.result_text));
        assert_eq!(
            state.pending_editor_sync.as_deref(),
            Some(state.result_text.as_str())
        );

        // 模拟 Workspace 消费程序同步事件：不应误标为用户手动编辑
        state.pending_editor_sync = None;
        state.suppress_next_change = true;
        let synced = state.result_text.clone();
        state.on_editor_text_changed(synced);
        assert!(!state.suppress_next_change);
        assert!(!state.manual_edited);

        // 用户手动输入：标记已手动编辑并清除旧警告
        state.warn_markers_on_save = true;
        let manual = format!("{}\n// 手动补充\n", state.result_text);
        state.on_editor_text_changed(manual.clone());
        assert!(state.manual_edited);
        assert!(!state.warn_markers_on_save);
        assert_eq!(state.result_text, manual);

        // 从块选择重新生成：覆盖手动内容并恢复为未手动编辑状态
        state.resync_from_blocks();
        assert!(!state.manual_edited);
        let recomposed = state.data.as_ref().unwrap().compose_result();
        assert_eq!(state.result_text, recomposed);
        assert_eq!(
            state.pending_editor_sync.as_deref(),
            Some(recomposed.as_str())
        );
    }

    #[core::prelude::v1::test]
    fn test_merge_editor_state_base_batch_skips_missing_base_and_step_wraps() {
        let mut state =
            MergeEditorState::loading("demo.rs".to_string(), vec!["demo.rs".to_string()]);
        state.set_loaded(sample_conflict_data());

        // 第 1 块有祖先可恢复；第 2 块无祖先（如双方新增），批量恢复祖先应跳过第 2 块
        state.resolve_all(ConflictResolution::Base);
        assert_eq!(state.data.as_ref().unwrap().unresolved_count(), 1);
        assert!(!state.result_text.contains("let value = 1"));
        assert!(state.result_text.contains("let value = 0"));
        assert!(has_conflict_markers(&state.result_text));

        // 无祖先块改用传入在前（保留双方顺序反转）
        state.set_block_resolution(1, ConflictResolution::BothTheirsFirst);
        assert_eq!(state.data.as_ref().unwrap().unresolved_count(), 0);
        assert!(!has_conflict_markers(&state.result_text));
        let ours_pos = state.result_text.find("let added = \"ours\"").unwrap();
        let theirs_pos = state.result_text.find("let added = \"theirs\"").unwrap();
        assert!(theirs_pos < ours_pos);
        assert_eq!(state.active_conflict, 1);
        assert_eq!(
            state.pending_editor_sync.as_deref(),
            Some(state.result_text.as_str())
        );

        // 上一处 / 下一处按冲突块数循环
        state.step_conflict(1);
        assert_eq!(state.active_conflict, 0);
        state.step_conflict(-1);
        assert_eq!(state.active_conflict, 1);

        state.resolve_all(ConflictResolution::Unresolved);
        assert_eq!(state.data.as_ref().unwrap().unresolved_count(), 2);
        assert!(has_conflict_markers(&state.result_text));
    }

    #[core::prelude::v1::test]
    fn test_merge_editor_state_empty_data_navigation_and_error_state() {
        let mut state = MergeEditorState::loading("empty.txt".to_string(), Vec::new());
        state.step_conflict(1);
        assert_eq!(state.active_conflict, 0);

        state.set_error("模拟读取失败".to_string());
        assert!(!state.is_loading);
        assert_eq!(state.load_error.as_deref(), Some("模拟读取失败"));

        let mut empty_data = sample_conflict_data();
        empty_data.segments.clear();
        state.set_loaded(empty_data);
        assert_eq!(state.load_error, None);
        assert_eq!(
            state.data.as_ref().map(ConflictFileData::conflict_count),
            Some(0)
        );
    }

    #[core::prelude::v1::test]
    fn test_merge_editor_common_segment_folding_toggle() {
        let mut data = sample_conflict_data();
        // 将第 2 段公共上下文扩充为 20 行（超过 COMMON_FOLD_THRESHOLD = 12）
        data.segments[2] = MergeSegment::Common {
            start_line: 6,
            lines: (0..20).map(|i| format!("    let ctx_{i} = {i};")).collect(),
        };
        let mut state = MergeEditorState::loading("big.rs".to_string(), vec!["big.rs".to_string()]);
        state.set_loaded(data);

        assert!(state.has_foldable_common_segments());
        assert!(!state.all_common_segments_expanded());
        // 短公共段不折叠，长公共段默认折叠
        assert!(!state.is_common_segment_folded(0, 1));
        assert!(state.is_common_segment_folded(2, 20));

        // 单段展开与收起
        state.toggle_common_segment(2);
        assert!(!state.is_common_segment_folded(2, 20));
        assert!(state.all_common_segments_expanded());

        // 一键折叠全部再一键展开全部
        state.toggle_all_common_segments();
        assert!(state.is_common_segment_folded(2, 20));
        assert!(!state.all_common_segments_expanded());
        state.toggle_all_common_segments();
        assert!(!state.is_common_segment_folded(2, 20));
        assert!(state.all_common_segments_expanded());
    }
}
