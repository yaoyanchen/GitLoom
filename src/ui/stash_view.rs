use chrono::{DateTime, Local};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::DiffViewMode;
use crate::i18n::{fmt1, fmt2, s};
use crate::state::repo_state::RepoState;
use crate::ui::context_menu::{ConfirmModalKind, UiOverlayState};
use crate::ui::diff_view::{
    DiffRenderOptions, file_kind_badge, render_split_diff_with_options,
    render_unified_diff_with_options,
};

/// Fork 风格「保存储藏」弹窗状态
#[derive(Clone, Debug)]
pub struct StashDialogState {
    pub include_untracked: bool,
}

impl Default for StashDialogState {
    fn default() -> Self {
        Self {
            include_untracked: false,
        }
    }
}

/// 提交「保存储藏」弹窗
pub fn submit_stash_dialog(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    stash_msg_input: &Entity<InputState>,
    cx: &mut App,
) {
    let Some(dialog) = overlay.read(cx).stash.clone() else {
        return;
    };
    let raw = stash_msg_input.read(cx).value().trim().to_string();
    let msg = if raw.is_empty() { None } else { Some(raw) };
    overlay.update(cx, |o, cx| o.close_stash(cx));
    repo.update(cx, |r, cx| {
        r.run_stash_save(msg, dialog.include_untracked, cx);
    });
}

/// 渲染对标 Fork 的「保存储藏」居中弹窗
pub fn render_stash_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    stash_msg_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let dialog = overlay.read(cx).stash.clone()?;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let badge_bg = if is_dark {
        rgba(0x1D4ED844)
    } else {
        rgba(0xDBEAFEFF)
    };
    let badge_fg = if is_dark {
        rgb(0x60A5FA)
    } else {
        rgb(0x2563EB)
    };

    let overlay_bg = overlay.clone();
    let overlay_x = overlay.clone();
    let overlay_cancel = overlay.clone();
    let overlay_toggle = overlay.clone();
    let overlay_ok = overlay.clone();
    let repo_ok = repo.clone();
    let input_ok = stash_msg_input.clone();

    Some(
        div()
            .id("tine-stash-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000077))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                overlay_bg.update(cx, |o, cx| o.close_stash(cx));
            })
            .child(
                v_flex()
                    .id("tine-stash-dialog-card")
                    .w(px(470.0))
                    .p(px(18.0))
                    .gap(px(14.0))
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        // 顶部：图标 + 标题/副标题 + 右上关闭按钮
                        h_flex()
                            .w_full()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .w(px(40.0))
                                            .h(px(40.0))
                                            .rounded(px(99.0))
                                            .flex_none()
                                            .bg(badge_bg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(badge_fg)
                                            .child(Icon::new(IconName::Folder).size(px(20.0))),
                                    )
                                    .child(
                                        v_flex()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(15.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.foreground)
                                                    .child(s().stash_dialog_title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(theme.muted_foreground)
                                                    .child(s().stash_dialog_subtitle),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("stash-dialog-close-x")
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(15.0))
                                    .text_color(theme.muted_foreground)
                                    .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                                    .on_click(move |_, _, cx| {
                                        overlay_x.update(cx, |o, cx| o.close_stash(cx));
                                    })
                                    .child("×"),
                            ),
                    )
                    .child(
                        // 备注输入行
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w(px(56.0))
                                    .flex_none()
                                    .text_right()
                                    .text_size(px(13.0))
                                    .text_color(theme.foreground)
                                    .child(s().stash_field_message),
                            )
                            .child(div().flex_1().child(Input::new(stash_msg_input).small())),
                    )
                    .child(
                        // 勾选框：包含未跟踪新文件（与 Fork "Stage new files" 一致）
                        h_flex()
                            .w_full()
                            .pl(px(66.0))
                            .child(
                                h_flex()
                                    .id("stash-dialog-untracked-toggle")
                                    .items_start()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .on_click(move |_, _, cx| {
                                        overlay_toggle.update(cx, |o, cx| {
                                            if let Some(st) = o.stash.as_mut() {
                                                st.include_untracked = !st.include_untracked;
                                                cx.notify();
                                            }
                                        });
                                    })
                                    .child(
                                        div()
                                            .mt(px(2.0))
                                            .w(px(15.0))
                                            .h(px(15.0))
                                            .rounded(px(3.5))
                                            .flex_none()
                                            .border_1()
                                            .border_color(if dialog.include_untracked {
                                                rgb(0x2563EB).into()
                                            } else {
                                                theme.border
                                            })
                                            .when(dialog.include_untracked, |el| {
                                                el.bg(rgb(0x2563EB))
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(dialog.include_untracked, |el| {
                                                el.child(
                                                    Icon::new(IconName::Check)
                                                        .size(px(11.0))
                                                        .text_color(rgb(0xFFFFFF)),
                                                )
                                            }),
                                    )
                                    .child(
                                        v_flex()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .text_color(theme.foreground)
                                                    .child(s().stash_include_untracked),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(theme.muted_foreground)
                                                    .child(s().stash_include_untracked_desc),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        // 底部操作按钮
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .pt(px(4.0))
                            .child(
                                Button::new("stash-dialog-save")
                                    .primary()
                                    .small()
                                    .label(s().stash_save_btn)
                                    .on_click(move |_, _, cx| {
                                        submit_stash_dialog(&overlay_ok, &repo_ok, &input_ok, cx);
                                    }),
                            )
                            .child(
                                Button::new("stash-dialog-cancel")
                                    .ghost()
                                    .small()
                                    .label(s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        overlay_cancel.update(cx, |o, cx| o.close_stash(cx));
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

fn format_stash_time(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%Y-%m-%d %H:%M:%S").to_string()
        })
        .unwrap_or_default()
}

/// 储藏（Stash）详情与 Diff 预览视图
pub fn render_stash_view(
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    cx: &App,
) -> impl IntoElement {
    let state = repo.read(cx);
    let selected_idx = state.selected_stash_index;
    let stash = selected_idx.and_then(|i| state.stashes.iter().find(|s| s.index == i).cloned());
    let detail = state.selected_stash_detail.clone();
    let is_loading = state.is_loading_stash;
    let selected_file_idx = state.selected_stash_file_index;
    let stash_files_scroll_handle = state.stash_files_scroll_handle.clone();
    let diff_mode = state.diff_mode;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let Some(stash) = stash else {
        return v_flex()
            .id("tine-stash-empty")
            .size_full()
            .bg(theme.background)
            .items_center()
            .justify_center()
            .text_size(px(13.5))
            .text_color(theme.muted_foreground)
            .child(s().stash_empty_selection)
            .into_any_element();
    };

    let stash_index = stash.index;
    let stash_name = stash.name.clone();
    let stash_msg = stash.message.clone();
    let stash_time = format_stash_time(stash.timestamp);

    let repo_apply = repo.clone();
    let repo_pop = repo.clone();
    let overlay_drop = overlay.clone();
    let drop_name = stash_name.clone();
    let drop_msg = stash_msg.clone();
    let repo_unified = repo.clone();
    let repo_split = repo.clone();

    v_flex()
        .id("tine-stash-view")
        .size_full()
        .bg(theme.background)
        .child(
            // 顶部信息与操作栏
            h_flex()
                .w_full()
                .px(px(14.0))
                .py(px(10.0))
                .gap(px(12.0))
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.title_bar)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.0))
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.5))
                                        .rounded(px(4.0))
                                        .bg(if is_dark {
                                            rgba(0x4C1D9588)
                                        } else {
                                            rgba(0xEDE9FEFF)
                                        })
                                        .font_family(theme.mono_font_family.clone())
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if is_dark {
                                            rgb(0xC4B5FD)
                                        } else {
                                            rgb(0x6D28D9)
                                        })
                                        .child(stash_name),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.foreground)
                                        .child(stash_msg),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.muted_foreground)
                                .child(fmt2(
                                    s().stash_meta_fmt,
                                    &stash_time,
                                    match &detail {
                                        Some(d) => fmt1(s().stash_files_count_fmt, d.files.len()),
                                        None => s().stash_loading_short.to_string(),
                                    },
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Button::new("stash-btn-apply")
                                .outline()
                                .small()
                                .label(s().stash_apply_btn)
                                .on_click(move |_, _, cx| {
                                    repo_apply.update(cx, |r, cx| r.run_stash_apply(stash_index, cx));
                                }),
                        )
                        .child(
                            Button::new("stash-btn-pop")
                                .primary()
                                .small()
                                .label(s().stash_pop_btn)
                                .on_click(move |_, _, cx| {
                                    repo_pop.update(cx, |r, cx| r.run_stash_pop(stash_index, cx));
                                }),
                        )
                        .child(
                            Button::new("stash-btn-drop")
                                .danger()
                                .small()
                                .label(s().common_delete)
                                .on_click(move |_, _, cx| {
                                    overlay_drop.update(cx, |o, cx| {
                                        o.open_confirm(
                                            ConfirmModalKind::DropStash {
                                                index: stash_index,
                                                name: drop_name.clone(),
                                                message: drop_msg.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .child(div().w(px(1.0)).h(px(20.0)).mx(px(4.0)).bg(theme.border))
                        .child(
                            Button::new("stash-diff-unified")
                                .xsmall()
                                .with_variant(if diff_mode == DiffViewMode::Unified {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .label(s().settings_diff_unified)
                                .on_click(move |_, _, cx| {
                                    repo_unified.update(cx, |r, cx| {
                                        r.set_diff_mode(DiffViewMode::Unified, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("stash-diff-split")
                                .xsmall()
                                .with_variant(if diff_mode == DiffViewMode::SideBySide {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .label(s().settings_diff_split)
                                .on_click(move |_, _, cx| {
                                    repo_split.update(cx, |r, cx| {
                                        r.set_diff_mode(DiffViewMode::SideBySide, cx);
                                    });
                                }),
                        ),
                ),
        )
        .child(div().flex_1().w_full().min_h_0().child(match &detail {
            None => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(if is_loading {
                    s().stash_loading_diff
                } else {
                    s().stash_no_diff
                })
                .into_any_element(),
            Some(d) => {
                let detail_list = d.clone();
                let file_count = d.files.len();
                let repo_list = repo.clone();
                let diff_opts = DiffRenderOptions {
                    repo: Some(repo),
                    ..Default::default()
                };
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
                            .p(px(6.0))
                            .child(
                                uniform_list(
                                    "stash-files-uniform-list",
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
                                                h_flex()
                                                    .id(("stash-file-item", idx))
                                                    .w_full()
                                                    .h(px(26.0))
                                                    .px(px(6.0))
                                                    .gap(px(6.0))
                                                    .rounded(px(5.0))
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .when(is_active, |row| {
                                                        row.bg(theme.secondary)
                                                            .text_color(theme.foreground)
                                                    })
                                                    .when(!is_active, |row| {
                                                        row.text_color(theme.foreground)
                                                            .hover(|h| {
                                                                h.bg(theme.secondary.opacity(0.6))
                                                            })
                                                    })
                                                    .on_click(move |_, _, cx| {
                                                        repo_file.update(cx, |r, cx| {
                                                            r.select_stash_file(idx, cx)
                                                        });
                                                    })
                                                    .child(
                                                        div()
                                                            .w(px(16.0))
                                                            .h(px(16.0))
                                                            .rounded(px(4.0))
                                                            .flex_none()
                                                            .bg(badge_bg)
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_size(px(10.5))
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
                                                            .child(f.path.clone()),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .flex_none()
                                                            .gap(px(4.0))
                                                            .font_family(
                                                                theme.mono_font_family.clone(),
                                                            )
                                                            .text_size(px(11.0))
                                                            .child(
                                                                div()
                                                                    .text_color(rgb(0x16A34A))
                                                                    .child(format!(
                                                                        "+{}",
                                                                        f.additions
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_color(rgb(0xEF4444))
                                                                    .child(format!(
                                                                        "-{}",
                                                                        f.deletions
                                                                    )),
                                                            ),
                                                    )
                                            })
                                            .collect()
                                    },
                                )
                                .size_full()
                                .track_scroll(&stash_files_scroll_handle),
                            )
                            .child(
                                Scrollbar::vertical(&stash_files_scroll_handle)
                                    .mode(ScrollbarMode::Always),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .child(match d.files.get(selected_file_idx) {
                                Some(file) => match diff_mode {
                                    DiffViewMode::Unified => {
                                        render_unified_diff_with_options(file, diff_opts, cx)
                                    }
                                    DiffViewMode::SideBySide => {
                                        render_split_diff_with_options(file, diff_opts, cx)
                                    }
                                },
                                None => v_flex()
                                    .size_full()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(s().stash_no_files)
                                    .into_any_element(),
                            }),
                    )
                    .into_any_element()
            }
        }))
        .into_any_element()
}
