use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::cli::{clone_repo, infer_repo_name_from_url};
use crate::i18n::{fmt1, s};
use crate::state::app_state::AppState;
use crate::ui::context_menu::UiOverlayState;

/// 克隆远程仓库弹窗状态
#[derive(Clone, Debug, Default)]
pub struct CloneDialogState {
    pub dest_parent: Option<PathBuf>,
    pub is_cloning: bool,
    pub error: Option<String>,
}

impl CloneDialogState {
    pub fn new(default_parent: Option<PathBuf>) -> Self {
        Self {
            dest_parent: default_parent,
            is_cloning: false,
            error: None,
        }
    }
}

/// 根据用户输入计算最终克隆目标目录
pub fn resolve_clone_target_path(
    url: &str,
    dest_parent: Option<&PathBuf>,
    custom_name: &str,
) -> Option<PathBuf> {
    let parent = dest_parent?;
    let folder_name = if !custom_name.trim().is_empty() {
        custom_name.trim().to_string()
    } else {
        infer_repo_name_from_url(url)
    };
    if folder_name.is_empty() {
        return None;
    }
    Some(parent.join(folder_name))
}

/// 触发克隆远程仓库并在成功后自动打开该仓库
pub fn submit_clone_dialog(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    clone_url_input: &Entity<InputState>,
    clone_name_input: &Entity<InputState>,
    cx: &mut App,
) {
    let Some(dialog) = overlay.read(cx).clone_dialog.clone() else {
        return;
    };
    if dialog.is_cloning {
        return;
    }
    let url = clone_url_input.read(cx).value().trim().to_string();
    let custom_name = clone_name_input.read(cx).value().trim().to_string();
    if url.is_empty() {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.clone_dialog.as_mut() {
                d.error = Some(s().clone_err_empty_url.to_string());
            }
            cx.notify();
        });
        return;
    }
    let Some(target_dir) =
        resolve_clone_target_path(&url, dialog.dest_parent.as_ref(), &custom_name)
    else {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.clone_dialog.as_mut() {
                d.error = Some(s().clone_err_invalid_dir.to_string());
            }
            cx.notify();
        });
        return;
    };

    overlay.update(cx, |o, cx| {
        if let Some(d) = o.clone_dialog.as_mut() {
            d.is_cloning = true;
            d.error = None;
        }
        cx.notify();
    });

    let overlay_done = overlay.clone();
    let app_done = app_state.clone();
    cx.spawn(async move |cx| {
        let target_for_clone = target_dir.clone();
        let res = cx
            .background_executor()
            .spawn(async move { clone_repo(&url, &target_for_clone) })
            .await;
        match res {
            Ok(_) => {
                let _ = overlay_done.update(cx, |o, cx| o.close_clone_dialog(cx));
                let _ = app_done.update(cx, |s, cx| {
                    let _ = s.open_repo(target_dir, cx);
                });
            }
            Err(err) => {
                let _ = overlay_done.update(cx, |o, cx| {
                    if let Some(d) = o.clone_dialog.as_mut() {
                        d.is_cloning = false;
                        d.error = Some(fmt1(s().clone_err_failed_fmt, format_args!("{err:#}")));
                    }
                    cx.notify();
                });
            }
        }
    })
    .detach();
}

/// 渲染「克隆远程仓库」模态弹窗
pub fn render_clone_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    clone_url_input: &Entity<InputState>,
    clone_name_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let dialog = overlay.read(cx).clone_dialog.clone()?;
    let theme = cx.theme();
    let url_val = clone_url_input.read(cx).value().to_string();
    let name_val = clone_name_input.read(cx).value().to_string();
    let inferred = infer_repo_name_from_url(&url_val);
    let target_preview = resolve_clone_target_path(&url_val, dialog.dest_parent.as_ref(), &name_val);

    let overlay_bg = overlay.clone();
    let overlay_cancel = overlay.clone();
    let overlay_pick = overlay.clone();
    let overlay_submit = overlay.clone();
    let app_submit = app_state.clone();
    let url_submit = clone_url_input.clone();
    let name_submit = clone_name_input.clone();

    let can_submit = !dialog.is_cloning && !url_val.trim().is_empty() && target_preview.is_some();

    Some(
        div()
            .id("tine-clone-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                if !dialog.is_cloning {
                    overlay_bg.update(cx, |o, cx| o.close_clone_dialog(cx));
                }
            })
            .child(
                v_flex()
                    .id("tine-clone-dialog-card")
                    .w(px(480.0))
                    .p(px(16.0))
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
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(s().welcome_clone_repo),
                    )
                    .child(
                        v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted_foreground)
                                    .child(s().clone_url_label),
                            )
                            .child(Input::new(clone_url_input).small()),
                    )
                    .child(
                        v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted_foreground)
                                    .child(s().clone_parent_dir_label),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .px(px(8.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(theme.secondary.opacity(0.6))
                                            .border_1()
                                            .border_color(theme.border)
                                            .truncate()
                                            .text_size(px(12.0))
                                            .text_color(if dialog.dest_parent.is_some() {
                                                theme.foreground
                                            } else {
                                                theme.muted_foreground
                                            })
                                            .child(
                                                dialog
                                                    .dest_parent
                                                    .as_ref()
                                                    .map(|p| p.display().to_string())
                                                    .unwrap_or_else(|| s().clone_dir_not_selected.to_string()),
                                            ),
                                    )
                                    .child(
                                        Button::new("clone-pick-dir")
                                            .outline()
                                            .small()
                                            .disabled(dialog.is_cloning)
                                            .label(s().clone_choose_dir)
                                            .on_click(move |_, _, cx| {
                                                let receiver = cx.prompt_for_paths(
                                                    PathPromptOptions {
                                                        files: false,
                                                        directories: true,
                                                        multiple: false,
                                                        prompt: Some(s().clone_choose_dir_prompt.into()),
                                                    },
                                                );
                                                let overlay_set = overlay_pick.clone();
                                                cx.spawn(async move |cx| {
                                                    if let Ok(Ok(Some(paths))) = receiver.await
                                                        && let Some(dir) = paths.into_iter().next()
                                                    {
                                                        let _ = overlay_set.update(cx, |o, cx| {
                                                            if let Some(d) = o.clone_dialog.as_mut()
                                                            {
                                                                d.dest_parent = Some(dir);
                                                                d.error = None;
                                                            }
                                                            cx.notify();
                                                        });
                                                    }
                                                })
                                                .detach();
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted_foreground)
                                    .child(if inferred.is_empty() {
                                        s().clone_folder_opt_auto.to_string()
                                    } else {
                                        fmt1(s().clone_folder_opt_default_fmt, &inferred)
                                    }),
                            )
                            .child(Input::new(clone_name_input).small()),
                    )
                    .when_some(target_preview, |col, preview| {
                        col.child(
                            div()
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(5.0))
                                .bg(theme.sidebar)
                                .text_size(px(11.5))
                                .font_family(theme.mono_font_family.clone())
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(fmt1(s().clone_target_path_fmt, preview.display())),
                        )
                    })
                    .when_some(dialog.error.clone(), |col, err| {
                        col.child(
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(5.0))
                                .bg(rgba(0x991B1B22))
                                .border_1()
                                .border_color(rgba(0xEF444466))
                                .text_size(px(12.0))
                                .text_color(rgb(0xEF4444))
                                .child(err),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("clone-cancel")
                                    .ghost()
                                    .small()
                                    .disabled(dialog.is_cloning)
                                    .label(s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        overlay_cancel.update(cx, |o, cx| o.close_clone_dialog(cx));
                                    }),
                            )
                            .child(
                                Button::new("clone-confirm")
                                    .primary()
                                    .small()
                                    .disabled(!can_submit)
                                    .label(if dialog.is_cloning {
                                        s().clone_cloning
                                    } else {
                                        s().clone_submit
                                    })
                                    .on_click(move |_, _, cx| {
                                        submit_clone_dialog(
                                            &overlay_submit,
                                            &app_submit,
                                            &url_submit,
                                            &name_submit,
                                            cx,
                                        );
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}
