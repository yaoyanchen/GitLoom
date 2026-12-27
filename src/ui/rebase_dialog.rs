use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::cli::{self, RebaseTodoAction, RebaseTodoEntry};
use crate::i18n::{fmt1, fmt3, fmt5, s};
use crate::state::repo_state::RepoState;
use crate::ui::context_menu::UiOverlayState;

/// 交互式变基（Interactive Rebase）弹窗状态
#[derive(Clone, Debug)]
pub struct RebaseDialogState {
    pub onto: Option<String>,
    pub onto_label: String,
    pub current_branch: String,
    pub entries: Vec<RebaseTodoEntry>,
    pub selected_index: Option<usize>,
    pub is_loading: bool,
    pub load_error: Option<String>,
}

impl RebaseDialogState {
    pub fn loading(onto: Option<String>, onto_label: String, current_branch: String) -> Self {
        Self {
            onto,
            onto_label,
            current_branch,
            entries: Vec::new(),
            selected_index: None,
            is_loading: true,
            load_error: None,
        }
    }

    pub fn set_loaded(&mut self, entries: Vec<RebaseTodoEntry>) {
        self.is_loading = false;
        self.load_error = None;
        self.entries = entries;
        self.selected_index = (!self.entries.is_empty()).then_some(0);
    }

    pub fn set_error(&mut self, err: String) {
        self.is_loading = false;
        self.load_error = Some(err);
    }

    pub fn move_up(&mut self, idx: usize) {
        if idx > 0 && idx < self.entries.len() {
            self.entries.swap(idx - 1, idx);
            if self.selected_index == Some(idx) {
                self.selected_index = Some(idx - 1);
            } else if self.selected_index == Some(idx - 1) {
                self.selected_index = Some(idx);
            }
        }
    }

    pub fn move_down(&mut self, idx: usize) {
        if idx + 1 < self.entries.len() {
            self.entries.swap(idx, idx + 1);
            if self.selected_index == Some(idx) {
                self.selected_index = Some(idx + 1);
            } else if self.selected_index == Some(idx + 1) {
                self.selected_index = Some(idx);
            }
        }
    }

    pub fn set_action(&mut self, idx: usize, action: RebaseTodoAction) {
        if let Some(entry) = self.entries.get_mut(idx) {
            entry.action = action;
            if matches!(action, RebaseTodoAction::Reword | RebaseTodoAction::Squash)
                && entry.new_message.is_none()
            {
                entry.new_message = Some(entry.original_message.clone());
            }
            self.selected_index = Some(idx);
        }
    }

    pub fn set_selected_message(&mut self, msg: String) {
        if let Some(idx) = self.selected_index
            && let Some(entry) = self.entries.get_mut(idx)
            && matches!(
                entry.action,
                RebaseTodoAction::Reword | RebaseTodoAction::Squash
            )
        {
            entry.new_message = Some(msg);
        }
    }

    pub fn selected_entry(&self) -> Option<&RebaseTodoEntry> {
        self.selected_index.and_then(|i| self.entries.get(i))
    }

    pub fn validation_error(&self) -> Option<&'static str> {
        if self.is_loading {
            return None;
        }
        if self.entries.is_empty() {
            return Some(s().rebase_err_no_commits);
        }
        if let Some(first_active) = self
            .entries
            .iter()
            .find(|e| e.action != RebaseTodoAction::Drop)
            && matches!(
                first_active.action,
                RebaseTodoAction::Squash | RebaseTodoAction::Fixup
            )
        {
            return Some(s().rebase_err_first_cannot_squash);
        }
        None
    }

    pub fn summary_counts(&self) -> (usize, usize, usize, usize, usize) {
        let (mut pick, mut reword, mut squash, mut fixup, mut drop) = (0, 0, 0, 0, 0);
        for e in &self.entries {
            match e.action {
                RebaseTodoAction::Pick => pick += 1,
                RebaseTodoAction::Reword => reword += 1,
                RebaseTodoAction::Squash => squash += 1,
                RebaseTodoAction::Fixup => fixup += 1,
                RebaseTodoAction::Drop => drop += 1,
            }
        }
        (pick, reword, squash, fixup, drop)
    }
}

/// 打开交互式变基弹窗并在后台加载待变基的提交列表
pub fn open_interactive_rebase_dialog(
    overlay: Entity<UiOverlayState>,
    repo_path: PathBuf,
    onto: Option<String>,
    onto_label: String,
    current_branch: String,
    cx: &mut App,
) {
    let onto_for_bg = onto.clone();
    overlay.update(cx, |o, cx| {
        o.open_rebase_dialog(
            RebaseDialogState::loading(onto, onto_label, current_branch),
            cx,
        );
    });

    let bg = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let result = bg
            .spawn(async move { cli::list_rebase_commits(&repo_path, onto_for_bg.as_deref()) })
            .await;
        let _ = overlay.update(cx, |o, cx| {
            if let Some(dialog) = o.rebase.as_mut() {
                match result {
                    Ok(entries) => dialog.set_loaded(entries),
                    Err(err) => dialog.set_error(format!("{err}")),
                }
                cx.notify();
            }
        });
    })
    .detach();
}

/// 提交当前交互式变基计划（关闭弹窗并在后台执行 git rebase -i）
pub fn submit_rebase_dialog(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &mut App,
) {
    let Some(state) = overlay.read(cx).rebase.clone() else {
        return;
    };
    if state.is_loading || state.validation_error().is_some() {
        return;
    }

    overlay.update(cx, |o, cx| o.close_rebase(cx));
    repo.update(cx, |r, cx| {
        r.run_interactive_rebase(state.onto, state.onto_label, state.entries, cx);
    });
}

fn action_colors(action: RebaseTodoAction, is_dark: bool) -> (Rgba, Rgba) {
    match action {
        RebaseTodoAction::Pick => {
            if is_dark {
                (rgba(0x1E3A8A99), rgba(0x93C5FDFF))
            } else {
                (rgba(0xDBEAFEFF), rgba(0x1D4ED8FF))
            }
        }
        RebaseTodoAction::Reword => {
            if is_dark {
                (rgba(0x581C8799), rgba(0xD8B4FEFF))
            } else {
                (rgba(0xF3E8FFFF), rgba(0x7E22CEFF))
            }
        }
        RebaseTodoAction::Squash => {
            if is_dark {
                (rgba(0x78350F99), rgba(0xFCD34DFF))
            } else {
                (rgba(0xFEF3C7FF), rgba(0xB45309FF))
            }
        }
        RebaseTodoAction::Fixup => {
            if is_dark {
                (rgba(0x7C2D1299), rgba(0xFDBA74FF))
            } else {
                (rgba(0xFFEDD5FF), rgba(0xC2410CFF))
            }
        }
        RebaseTodoAction::Drop => {
            if is_dark {
                (rgba(0x7F1D1D99), rgba(0xFCA5A5FF))
            } else {
                (rgba(0xFEE2E2FF), rgba(0xB91C1CFF))
            }
        }
    }
}

/// 渲染交互式变基（Interactive Rebase）弹窗
pub fn render_rebase_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    rebase_msg_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let state = overlay.read(cx).rebase.clone()?;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let validation_err = state.validation_error();
    let can_submit = !state.is_loading && state.load_error.is_none() && validation_err.is_none();
    let (pick, reword, squash, fixup, drop) = state.summary_counts();

    let icon_bg = if is_dark {
        rgba(0x581C8788)
    } else {
        rgba(0xF3E8FFFF)
    };
    let icon_fg = if is_dark {
        rgb(0xC084FC)
    } else {
        rgb(0x7E22CE)
    };
    let selected_bg = if is_dark {
        rgba(0x1E3A8A55)
    } else {
        rgba(0xEFF6FFFF)
    };

    let selected_editable = state
        .selected_entry()
        .filter(|e| matches!(e.action, RebaseTodoAction::Reword | RebaseTodoAction::Squash))
        .map(|e| (e.short_oid.clone(), e.action));

    let ov_bg = overlay.clone();
    let ov_close = overlay.clone();
    let ov_cancel = overlay.clone();
    let ov_ok = overlay.clone();
    let repo_ok = repo.clone();
    let total = state.entries.len();

    Some(
        div()
            .id("tine-rebase-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000077))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                ov_bg.update(cx, |o, cx| o.close_rebase(cx));
            })
            .child(
                v_flex()
                    .id("tine-rebase-card")
                    .w(px(740.0))
                    .max_h(px(620.0))
                    .p(px(20.0))
                    .gap(px(12.0))
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        // 顶部标题区
                        h_flex()
                            .w_full()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .w(px(38.0))
                                            .h(px(38.0))
                                            .flex_none()
                                            .rounded(px(99.0))
                                            .bg(icon_bg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(icon_fg)
                                            .child(Icon::new(IconName::GitBranch).size(px(19.0))),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(16.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.foreground)
                                                    .child(s().rebase_title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(theme.muted_foreground)
                                                    .child(fmt3(
                                                        s().rebase_subtitle_fmt,
                                                        &state.current_branch,
                                                        &state.onto_label,
                                                        total,
                                                    )),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new("rebase-modal-close")
                                    .ghost()
                                    .small()
                                    .label("×")
                                    .on_click(move |_, _, cx| {
                                        ov_close.update(cx, |o, cx| o.close_rebase(cx));
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted_foreground)
                            .child(s().rebase_order_hint),
                    )
                    .child(
                        // 提交计划列表
                        v_flex()
                            .id("rebase-todo-scroll")
                            .w_full()
                            .max_h(px(320.0))
                            .min_h(px(140.0))
                            .overflow_y_scrollbar()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .p(px(6.0))
                            .gap(px(4.0))
                            .child(if state.is_loading {
                                div()
                                    .w_full()
                                    .py(px(36.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(13.0))
                                    .text_color(theme.muted_foreground)
                                    .child(s().rebase_loading)
                                    .into_any_element()
                            } else if let Some(ref err) = state.load_error {
                                div()
                                    .w_full()
                                    .py(px(28.0))
                                    .px(px(12.0))
                                    .text_size(px(12.5))
                                    .text_color(rgb(0xEF4444))
                                    .child(fmt1(s().rebase_load_err_fmt, err))
                                    .into_any_element()
                            } else if state.entries.is_empty() {
                                div()
                                    .w_full()
                                    .py(px(36.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(13.0))
                                    .text_color(theme.muted_foreground)
                                    .child(s().rebase_empty)
                                    .into_any_element()
                            } else {
                                v_flex()
                                    .w_full()
                                    .gap(px(3.0))
                                    .children(state.entries.iter().enumerate().map(
                                        |(idx, entry)| {
                                            let is_selected = state.selected_index == Some(idx);
                                            let is_dropped = entry.action == RebaseTodoAction::Drop;
                                            let has_custom_msg = entry
                                                .new_message
                                                .as_deref()
                                                .map(str::trim)
                                                .is_some_and(|m| {
                                                    !m.is_empty()
                                                        && m != entry.original_message.trim()
                                                });
                                            let ov_row = overlay.clone();
                                            let msg_inp_row = rebase_msg_input.clone();
                                            let ov_up = overlay.clone();
                                            let ov_down = overlay.clone();
                                            let row_msg_val = entry
                                                .new_message
                                                .clone()
                                                .unwrap_or_else(|| entry.original_message.clone());

                                            h_flex()
                                                .id(("rebase-row", idx))
                                                .w_full()
                                                .px(px(8.0))
                                                .py(px(5.0))
                                                .gap(px(8.0))
                                                .rounded(px(5.0))
                                                .items_center()
                                                .cursor_pointer()
                                                .when(is_selected, |el| el.bg(selected_bg))
                                                .when(!is_selected, |el| {
                                                    el.hover(|h| h.bg(theme.secondary.opacity(0.5)))
                                                })
                                                .on_click(move |_, window, cx| {
                                                    ov_row.update(cx, |o, cx| {
                                                        if let Some(d) = o.rebase.as_mut() {
                                                            d.selected_index = Some(idx);
                                                        }
                                                        cx.notify();
                                                    });
                                                    msg_inp_row.update(cx, |inp, cx| {
                                                        inp.set_value(
                                                            row_msg_val.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .child(
                                                    // 上移 / 下移按钮
                                                    h_flex()
                                                        .gap(px(2.0))
                                                        .flex_none()
                                                        .child(
                                                            div()
                                                                .id(("rebase-up", idx))
                                                                .w(px(20.0))
                                                                .h(px(22.0))
                                                                .rounded(px(4.0))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .text_size(px(11.0))
                                                                .when(idx == 0, |el| {
                                                                    el.text_color(
                                                                        theme
                                                                            .muted_foreground
                                                                            .opacity(0.35),
                                                                    )
                                                                })
                                                                .when(idx > 0, |el| {
                                                                    el.text_color(
                                                                        theme.muted_foreground,
                                                                    )
                                                                    .cursor_pointer()
                                                                    .hover(|h| {
                                                                        h.bg(theme.secondary)
                                                                            .text_color(
                                                                                theme.foreground,
                                                                            )
                                                                    })
                                                                    .on_click(move |_, _, cx| {
                                                                        cx.stop_propagation();
                                                                        ov_up.update(cx, |o, cx| {
                                                                            if let Some(d) =
                                                                                o.rebase.as_mut()
                                                                            {
                                                                                d.move_up(idx);
                                                                            }
                                                                            cx.notify();
                                                                        });
                                                                    })
                                                                })
                                                                .child("↑"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(("rebase-down", idx))
                                                                .w(px(20.0))
                                                                .h(px(22.0))
                                                                .rounded(px(4.0))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .text_size(px(11.0))
                                                                .when(idx + 1 >= total, |el| {
                                                                    el.text_color(
                                                                        theme
                                                                            .muted_foreground
                                                                            .opacity(0.35),
                                                                    )
                                                                })
                                                                .when(idx + 1 < total, |el| {
                                                                    el.text_color(
                                                                        theme.muted_foreground,
                                                                    )
                                                                    .cursor_pointer()
                                                                    .hover(|h| {
                                                                        h.bg(theme.secondary)
                                                                            .text_color(
                                                                                theme.foreground,
                                                                            )
                                                                    })
                                                                    .on_click(move |_, _, cx| {
                                                                        cx.stop_propagation();
                                                                        ov_down.update(
                                                                            cx,
                                                                            |o, cx| {
                                                                                if let Some(d) = o
                                                                                    .rebase
                                                                                    .as_mut()
                                                                                {
                                                                                    d.move_down(
                                                                                        idx,
                                                                                    );
                                                                                }
                                                                                cx.notify();
                                                                            },
                                                                        );
                                                                    })
                                                                })
                                                                .child("↓"),
                                                        ),
                                                )
                                                .child(
                                                    // 5 动作快速切换胶囊
                                                    h_flex().gap(px(3.0)).flex_none().children(
                                                        [
                                                            RebaseTodoAction::Pick,
                                                            RebaseTodoAction::Reword,
                                                            RebaseTodoAction::Squash,
                                                            RebaseTodoAction::Fixup,
                                                            RebaseTodoAction::Drop,
                                                        ]
                                                        .into_iter()
                                                        .enumerate()
                                                        .map(|(a_idx, act)| {
                                                            let active = entry.action == act;
                                                            let (bg, fg) =
                                                                action_colors(act, is_dark);
                                                            let ov_act = overlay.clone();
                                                            let inp_act = rebase_msg_input.clone();
                                                            let init_msg = entry
                                                                .new_message
                                                                .clone()
                                                                .unwrap_or_else(|| {
                                                                    entry.original_message.clone()
                                                                });
                                                            div()
                                                                .id((
                                                                    "rebase-act",
                                                                    idx * 10 + a_idx,
                                                                ))
                                                                .px(px(6.0))
                                                                .py(px(2.0))
                                                                .rounded(px(4.0))
                                                                .text_size(px(11.0))
                                                                .cursor_pointer()
                                                                .when(active, |el| {
                                                                    el.bg(bg)
                                                                        .text_color(fg)
                                                                        .font_weight(
                                                                            FontWeight::SEMIBOLD,
                                                                        )
                                                                })
                                                                .when(!active, |el| {
                                                                    el.text_color(
                                                                        theme
                                                                            .muted_foreground
                                                                            .opacity(0.75),
                                                                    )
                                                                    .hover(|h| {
                                                                        h.bg(theme.secondary)
                                                                            .text_color(
                                                                                theme.foreground,
                                                                            )
                                                                    })
                                                                })
                                                                .on_click(move |_, window, cx| {
                                                                    cx.stop_propagation();
                                                                    ov_act.update(cx, |o, cx| {
                                                                        if let Some(d) =
                                                                            o.rebase.as_mut()
                                                                        {
                                                                            d.set_action(idx, act);
                                                                        }
                                                                        cx.notify();
                                                                    });
                                                                    if matches!(
                                                                        act,
                                                                        RebaseTodoAction::Reword
                                                                            | RebaseTodoAction::Squash
                                                                    ) {
                                                                        inp_act.update(
                                                                            cx,
                                                                            |inp, cx| {
                                                                                inp.set_value(
                                                                                    init_msg
                                                                                        .clone(),
                                                                                    window,
                                                                                    cx,
                                                                                );
                                                                                inp.focus_handle(cx)
                                                                                    .focus(
                                                                                        window, cx,
                                                                                    );
                                                                            },
                                                                        );
                                                                    }
                                                                })
                                                                .child(act.short_label())
                                                        }),
                                                    ),
                                                )
                                                .child(
                                                    // 短 SHA
                                                    div()
                                                        .w(px(62.0))
                                                        .flex_none()
                                                        .font_family(theme.mono_font_family.clone())
                                                        .text_size(px(11.5))
                                                        .text_color(theme.muted_foreground)
                                                        .when(is_dropped, |el| el.opacity(0.5))
                                                        .child(entry.short_oid.clone()),
                                                )
                                                .child(
                                                    // 提交摘要 + 已修改角标
                                                    h_flex()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(px(12.5))
                                                                .when(is_dropped, |el| {
                                                                    el.text_color(
                                                                        theme
                                                                            .muted_foreground
                                                                            .opacity(0.55),
                                                                    )
                                                                    .line_through()
                                                                })
                                                                .when(!is_dropped, |el| {
                                                                    el.text_color(theme.foreground)
                                                                })
                                                                .child(entry.display_summary()),
                                                        )
                                                        .when(has_custom_msg && !is_dropped, |r| {
                                                            r.child(
                                                                div()
                                                                    .flex_none()
                                                                    .px(px(5.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(4.0))
                                                                    .bg(icon_bg)
                                                                    .text_size(px(10.5))
                                                                    .text_color(icon_fg)
                                                                    .child(s().rebase_badge_edited),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    // 作者
                                                    div()
                                                        .w(px(90.0))
                                                        .flex_none()
                                                        .truncate()
                                                        .text_size(px(11.5))
                                                        .text_color(theme.muted_foreground)
                                                        .when(is_dropped, |el| el.opacity(0.5))
                                                        .child(entry.author.clone()),
                                                )
                                        },
                                    ))
                                    .into_any_element()
                            }),
                    )
                    .when_some(selected_editable, |card, (short_oid, action)| {
                        let prompt = match action {
                            RebaseTodoAction::Reword => {
                                fmt1(s().rebase_reword_label_fmt, &short_oid)
                            }
                            _ => {
                                fmt1(s().rebase_squash_label_fmt, &short_oid)
                            }
                        };
                        card.child(
                            v_flex()
                                .w_full()
                                .gap(px(6.0))
                                .p(px(10.0))
                                .rounded(px(6.0))
                                .bg(theme.sidebar)
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.foreground)
                                        .child(prompt),
                                )
                                .child(Input::new(rebase_msg_input).small()),
                        )
                    })
                    .child(
                        // 底部统计/校验与提交按钮
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(if let Some(err) = validation_err {
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(0xEF4444))
                                    .child(err)
                            } else {
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted_foreground)
                                    .child(fmt5(
                                        s().rebase_summary_fmt,
                                        pick,
                                        reword,
                                        squash,
                                        fixup,
                                        drop,
                                    ))
                            })
                            .child(
                                h_flex()
                                    .gap(px(8.0))
                                    .child(
                                        Button::new("rebase-cancel")
                                            .ghost()
                                            .small()
                                            .label(s().common_cancel)
                                            .on_click(move |_, _, cx| {
                                                ov_cancel.update(cx, |o, cx| o.close_rebase(cx));
                                            }),
                                    )
                                    .child(
                                        Button::new("rebase-confirm")
                                            .primary()
                                            .small()
                                            .label(s().rebase_start)
                                            .disabled(!can_submit)
                                            .on_click(move |_, _, cx| {
                                                submit_rebase_dialog(&ov_ok, &repo_ok, cx);
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::RebaseDialogState;
    use crate::git::cli::{RebaseTodoAction, RebaseTodoEntry};

    fn entry(oid: &str, msg: &str) -> RebaseTodoEntry {
        RebaseTodoEntry {
            oid: oid.to_string(),
            short_oid: oid.to_string(),
            author: "tester".to_string(),
            original_message: msg.to_string(),
            action: RebaseTodoAction::Pick,
            new_message: None,
        }
    }

    #[test]
    fn test_rebase_dialog_move_and_validation() {
        let mut state = RebaseDialogState::loading(
            Some("origin/master".into()),
            "origin/master".into(),
            "feature".into(),
        );
        state.set_loaded(vec![entry("aaa", "first"), entry("bbb", "second")]);
        assert!(state.validation_error().is_none());

        // 第一条设为 squash 应报错
        state.set_action(0, RebaseTodoAction::Squash);
        assert!(state.validation_error().is_some());

        // 上移第二条后，首条为 pick，次条为 squash，校验通过
        state.move_up(1);
        assert_eq!(state.entries[0].oid, "bbb");
        assert_eq!(state.entries[1].oid, "aaa");
        assert!(state.validation_error().is_none());
    }
}
