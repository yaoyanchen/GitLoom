use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::cli::{detect_remote_protocol, test_remote_connection, toggle_remote_url_protocol};
use crate::i18n::{fmt1, s};
use crate::state::repo_state::RepoState;
use crate::ui::context_menu::UiOverlayState;

/// 远程仓库弹窗模式（新增 / 编辑）
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteDialogMode {
    Add,
    Edit {
        original_name: String,
        original_url: String,
    },
}

/// 远程仓库连接测试状态
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum RemoteTestStatus {
    #[default]
    Idle,
    Testing,
    Success(String),
    Error(String),
}

/// 新增 / 编辑远程仓库弹窗状态
#[derive(Clone, Debug)]
pub struct RemoteDialogState {
    pub mode: RemoteDialogMode,
    pub name: String,
    pub url: String,
    pub test_status: RemoteTestStatus,
    pub test_seq: u64,
}

impl RemoteDialogState {
    pub fn new_add() -> Self {
        Self {
            mode: RemoteDialogMode::Add,
            name: String::new(),
            url: String::new(),
            test_status: RemoteTestStatus::Idle,
            test_seq: 0,
        }
    }

    pub fn new_edit(name: String, url: String) -> Self {
        Self {
            mode: RemoteDialogMode::Edit {
                original_name: name.clone(),
                original_url: url.clone(),
            },
            name,
            url,
            test_status: RemoteTestStatus::Idle,
            test_seq: 0,
        }
    }

    pub fn is_edit(&self) -> bool {
        matches!(self.mode, RemoteDialogMode::Edit { .. })
    }

    pub fn can_submit(&self) -> bool {
        let name = self.name.trim();
        let url = self.url.trim();
        if name.is_empty() || url.is_empty() {
            return false;
        }
        match &self.mode {
            RemoteDialogMode::Add => true,
            RemoteDialogMode::Edit {
                original_name,
                original_url,
            } => name != original_name.trim() || url != original_url.trim(),
        }
    }

    pub fn can_test(&self) -> bool {
        !self.url.trim().is_empty() && !matches!(self.test_status, RemoteTestStatus::Testing)
    }

    pub fn set_name(&mut self, name: String) {
        if self.name != name {
            self.name = name;
        }
    }

    pub fn set_url(&mut self, url: String) {
        if self.url != url {
            self.url = url;
            // 修改地址后重置上次测试结果，避免展示过期状态
            if !matches!(self.test_status, RemoteTestStatus::Idle) {
                self.test_status = RemoteTestStatus::Idle;
            }
        }
    }
}

/// 启动后台连接测试（`git ls-remote --heads <url>`）并实时更新弹窗状态
pub fn trigger_remote_connection_test(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &mut App,
) {
    let (url, seq) = {
        let Some(mut dialog) = overlay.read(cx).remote.clone() else {
            return;
        };
        let url = dialog.url.trim().to_string();
        if url.is_empty() {
            return;
        }
        dialog.test_seq = dialog.test_seq.wrapping_add(1);
        let seq = dialog.test_seq;
        dialog.test_status = RemoteTestStatus::Testing;
        overlay.update(cx, |o, cx| {
            o.remote = Some(dialog);
            cx.notify();
        });
        (url, seq)
    };

    let repo_path = repo.read(cx).repo_path.clone();
    let bg = cx.background_executor().clone();
    let overlay_ref = overlay.clone();
    let task = cx.spawn(async move |cx| {
        let result = bg
            .spawn(async move { test_remote_connection(&repo_path, &url) })
            .await;
        let _ = overlay_ref.update(cx, |o, cx| {
            let Some(dialog) = o.remote.as_mut() else {
                return;
            };
            if dialog.test_seq != seq {
                return;
            }
            dialog.test_status = match result {
                Ok(branch_count) => {
                    if branch_count > 0 {
                        RemoteTestStatus::Success(fmt1(
                            s().remote_test_ok_branches_fmt,
                            branch_count,
                        ))
                    } else {
                        RemoteTestStatus::Success(s().remote_test_ok_empty.to_string())
                    }
                }
                Err(err) => {
                    let first_line = err
                        .to_string()
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or(s().remote_test_err_default)
                        .trim()
                        .to_string();
                    RemoteTestStatus::Error(first_line)
                }
            };
            cx.notify();
        });
    });

    overlay.update(cx, |o, _| {
        o._remote_test_task = Some(task);
    });
}

/// 提交新增或编辑远程仓库弹窗
pub fn submit_remote_dialog(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &mut App,
) {
    let Some(dialog) = overlay.read(cx).remote.clone() else {
        return;
    };
    if !dialog.can_submit() {
        return;
    }
    let name = dialog.name.trim().to_string();
    let url = dialog.url.trim().to_string();
    overlay.update(cx, |o, cx| o.close_remote(cx));

    match dialog.mode {
        RemoteDialogMode::Add => {
            repo.update(cx, |r, cx| r.run_add_remote(name, url, cx));
        }
        RemoteDialogMode::Edit { original_name, .. } => {
            repo.update(cx, |r, cx| {
                r.run_update_remote(original_name, name, url, cx)
            });
        }
    }
}

fn field_label(label: &'static str, theme: &gpui_kit::component::theme::Theme) -> impl IntoElement {
    h_flex()
        .w(px(88.0))
        .flex_none()
        .justify_end()
        .text_size(px(12.5))
        .text_color(theme.muted_foreground)
        .child(label)
}

/// 渲染「新增 / 编辑远程仓库」弹窗（对标 Fork，支持协议切换与测试连接）
pub fn render_remote_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    remote_name_input: &Entity<InputState>,
    remote_url_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let dialog = overlay.read(cx).remote.clone()?;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let is_edit = dialog.is_edit();
    let title = if is_edit {
        s().remote_edit_title
    } else {
        s().remote_add_title
    };
    let subtitle = if is_edit {
        s().remote_edit_subtitle
    } else {
        s().remote_add_subtitle
    };
    let submit_label = if is_edit { s().remote_save_changes } else { s().remote_add_submit };
    let can_submit = dialog.can_submit();
    let can_test = dialog.can_test();
    let current_protocol = detect_remote_protocol(&dialog.url);
    let convertible = toggle_remote_url_protocol(&dialog.url);

    let ov_backdrop = overlay.clone();
    let ov_close = overlay.clone();
    let ov_cancel = overlay.clone();
    let ov_submit = overlay.clone();
    let repo_submit = repo.clone();
    let ov_test = overlay.clone();
    let repo_test = repo.clone();
    let ov_proto = overlay.clone();
    let url_input_proto = remote_url_input.clone();

    let status_el: Option<AnyElement> = match &dialog.test_status {
        RemoteTestStatus::Idle => None,
        RemoteTestStatus::Testing => {
            let fg = if is_dark {
                rgb(0x93C5FD)
            } else {
                rgb(0x1D4ED8)
            };
            Some(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(12.0))
                    .text_color(fg)
                    .child(Icon::new(IconName::RefreshCw).size(px(12.5)))
                    .child(s().remote_testing_banner)
                    .into_any_element(),
            )
        }
        RemoteTestStatus::Success(msg) => {
            let (bg, border, fg) = if is_dark {
                (rgba(0x14532D55), rgba(0x22C55E88), rgb(0x86EFAC))
            } else {
                (rgba(0xDCFCE7FF), rgba(0x86EFACFF), rgb(0x15803D))
            };
            Some(
                h_flex()
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(12.0))
                    .text_color(fg)
                    .child(Icon::new(IconName::Check).size(px(13.0)))
                    .child(div().flex_1().min_w_0().child(msg.clone()))
                    .into_any_element(),
            )
        }
        RemoteTestStatus::Error(err) => {
            let (bg, border, fg) = if is_dark {
                (rgba(0x7F1D1D55), rgba(0xEF444488), rgb(0xFCA5A5))
            } else {
                (rgba(0xFEE2E2FF), rgba(0xFCA5A5FF), rgb(0xB91C1C))
            };
            Some(
                h_flex()
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(12.0))
                    .text_color(fg)
                    .child(div().flex_1().min_w_0().child(fmt1(s().remote_test_failed_fmt, err)))
                    .into_any_element(),
            )
        }
    };

    Some(
        div()
            .id("tine-remote-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                ov_backdrop.update(cx, |o, cx| o.close_remote(cx));
            })
            .child(
                v_flex()
                    .id("tine-remote-dialog-card")
                    .w(px(540.0))
                    .p(px(20.0))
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
                        // 标题区
                        h_flex()
                            .w_full()
                            .items_start()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .w(px(36.0))
                                            .h(px(36.0))
                                            .rounded(px(8.0))
                                            .bg(if is_dark {
                                                rgba(0x1E3A8A66)
                                            } else {
                                                rgba(0xDBEAFEFF)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(if is_dark {
                                                rgb(0x93C5FD)
                                            } else {
                                                rgb(0x2563EB)
                                            })
                                            .child(Icon::new(IconName::Globe).size(px(18.0))),
                                    )
                                    .child(
                                        v_flex()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.foreground)
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(theme.muted_foreground)
                                                    .child(subtitle),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("remote-dialog-close-x")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(theme.muted_foreground)
                                    .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                                    .on_click(move |_, _, cx| {
                                        ov_close.update(cx, |o, cx| o.close_remote(cx));
                                    })
                                    .child("×"),
                            ),
                    )
                    .child(
                        // 表单区：远端名称 + 仓库地址 + 协议互转
                        v_flex()
                            .w_full()
                            .gap(px(10.0))
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(field_label(s().remote_field_name, theme))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(Input::new(remote_name_input).small()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(field_label(s().remote_field_url, theme))
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(Input::new(remote_url_input).small()),
                                            )
                                            .when_some(convertible, |row, (next_url, target_proto)| {
                                                let cur_lbl = current_protocol.unwrap_or(s().remote_protocol_fallback);
                                                row.child(
                                                    Button::new("remote-dialog-toggle-proto")
                                                        .outline()
                                                        .xsmall()
                                                        .label(format!("{cur_lbl} → {target_proto}"))
                                                        .on_click(move |_, window, cx| {
                                                            let switched = next_url.clone();
                                                            url_input_proto.update(cx, |inp, cx| {
                                                                inp.set_value(
                                                                    switched.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            });
                                                            ov_proto.update(cx, |o, cx| {
                                                                if let Some(d) = o.remote.as_mut() {
                                                                    d.set_url(switched);
                                                                    cx.notify();
                                                                }
                                                            });
                                                        }),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                // 测试连接行（与表单对齐）
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(div().w(px(88.0)).flex_none())
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(8.0))
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        Button::new("remote-dialog-test-btn")
                                                            .ghost()
                                                            .xsmall()
                                                            .disabled(!can_test)
                                                            .label(if matches!(
                                                                dialog.test_status,
                                                                RemoteTestStatus::Testing
                                                            ) {
                                                                s().remote_testing_btn
                                                            } else {
                                                                s().remote_test_btn
                                                            })
                                                            .on_click(move |_, _, cx| {
                                                                trigger_remote_connection_test(
                                                                    &ov_test,
                                                                    &repo_test,
                                                                    cx,
                                                                );
                                                            }),
                                                    ),
                                            )
                                            .when_some(status_el, |col, s| col.child(s)),
                                    ),
                            ),
                    )
                    .child(
                        // 底部操作按钮
                        h_flex()
                            .w_full()
                            .pt(px(4.0))
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("remote-dialog-cancel")
                                    .outline()
                                    .small()
                                    .label(s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        ov_cancel.update(cx, |o, cx| o.close_remote(cx));
                                    }),
                            )
                            .child(
                                Button::new("remote-dialog-submit")
                                    .primary()
                                    .small()
                                    .disabled(!can_submit)
                                    .label(submit_label)
                                    .on_click(move |_, _, cx| {
                                        submit_remote_dialog(&ov_submit, &repo_submit, cx);
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{RemoteDialogState, RemoteTestStatus};

    #[test]
    fn test_remote_dialog_add_and_edit_validation() {
        let mut add = RemoteDialogState::new_add();
        assert!(!add.is_edit());
        assert!(!add.can_submit());
        assert!(!add.can_test());

        add.set_name("upstream".to_string());
        assert!(!add.can_submit());
        add.set_url("git@example.com:user/repo.git".to_string());
        assert!(add.can_submit());
        assert!(add.can_test());

        let mut edit = RemoteDialogState::new_edit(
            "origin".to_string(),
            "git@example.com:user/repo.git".to_string(),
        );
        assert!(edit.is_edit());
        // 未修改任何字段时禁用保存，但仍可测试连接
        assert!(!edit.can_submit());
        assert!(edit.can_test());

        edit.test_status = RemoteTestStatus::Success("连接成功".to_string());
        edit.set_url("git@example.com:user/renamed.git".to_string());
        assert!(edit.can_submit());
        assert_eq!(edit.test_status, RemoteTestStatus::Idle);
    }
}
