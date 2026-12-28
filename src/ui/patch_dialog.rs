use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::git::cli;
use crate::i18n::{self, fmt1};
use crate::state::repo_state::{RepoState, StatusBannerKind};
use crate::ui::context_menu::UiOverlayState;

/// Patch 导入/应用方式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PatchImportMode {
    /// `git apply` 到工作区
    #[default]
    WorkingTree,
    /// `git apply --cached` 直接写入暂存区
    Staged,
    /// `git am` 作为提交导入
    GitAm,
}

/// Patch 导入弹窗状态
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchDialogState {
    pub repo_path: PathBuf,
    pub repo_name: String,
    pub patch_path: Option<PathBuf>,
    pub mode: PatchImportMode,
    pub three_way: bool,
    pub is_checking: bool,
    pub is_applying: bool,
    pub check_ok_msg: Option<String>,
    pub error: Option<String>,
}

impl PatchDialogState {
    pub fn new(repo_path: PathBuf, repo_name: String) -> Self {
        Self {
            repo_path,
            repo_name,
            patch_path: None,
            mode: PatchImportMode::WorkingTree,
            three_way: true,
            is_checking: false,
            is_applying: false,
            check_ok_msg: None,
            error: None,
        }
    }
}

/// 触发「导出指定提交为 Patch 文件」保存对话框并后台写入
pub fn trigger_export_commit_patch(
    repo: Entity<RepoState>,
    oid: String,
    short_oid: String,
    summary: String,
    cx: &mut App,
) {
    let repo_dir = repo.read(cx).repo_path.clone();
    let suggested = cli::suggest_commit_patch_filename(&short_oid, &summary);
    let receiver = cx.prompt_for_new_path(&repo_dir, Some(&suggested));
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(dest_path))) = receiver.await {
            let repo_path_bg = repo_dir.clone();
            let oid_bg = oid.clone();
            let dest_bg = dest_path.clone();
            let result = cx
                .background_executor()
                .spawn(async move { cli::export_commit_patch(&repo_path_bg, &oid_bg, &dest_bg) })
                .await;
            let _ = repo.update(cx, |r, cx| match result {
                Ok(_) => {
                    let msg = fmt1(i18n::s().patch_ok_exported_fmt, dest_path.display());
                    r.show_feedback(StatusBannerKind::Success, msg, cx);
                }
                Err(err) => {
                    let act = fmt1(i18n::s().patch_act_export_commit_fmt, &short_oid);
                    r.show_feedback(
                        StatusBannerKind::Error,
                        format!("{act}: {err:#}"),
                        cx,
                    );
                }
            });
        }
    })
    .detach();
}

/// 触发「导出当前未提交工作区更改为 Patch 文件」保存对话框并后台写入
pub fn trigger_export_working_tree_patch(
    repo: Entity<RepoState>,
    staged_only: bool,
    cx: &mut App,
) {
    let repo_dir = repo.read(cx).repo_path.clone();
    let repo_name = repo.read(cx).display_name();
    let suffix = if staged_only { "staged" } else { "changes" };
    let suggested = format!("{repo_name}-{suffix}.patch");
    let receiver = cx.prompt_for_new_path(&repo_dir, Some(&suggested));
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(dest_path))) = receiver.await {
            let repo_path_bg = repo_dir.clone();
            let dest_bg = dest_path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    cli::export_working_tree_patch(&repo_path_bg, staged_only, &dest_bg)
                })
                .await;
            let _ = repo.update(cx, |r, cx| match result {
                Ok(_) => {
                    let msg = fmt1(i18n::s().patch_ok_exported_fmt, dest_path.display());
                    r.show_feedback(StatusBannerKind::Success, msg, cx);
                }
                Err(err) => {
                    r.show_feedback(
                        StatusBannerKind::Error,
                        format!("{}: {err:#}", i18n::s().patch_act_export_wt),
                        cx,
                    );
                }
            });
        }
    })
    .detach();
}

/// 触发 Patch 兼容性检查（`git apply --check`）
fn run_patch_check(overlay: Entity<UiOverlayState>, cx: &mut App) {
    let Some(dialog) = overlay.read(cx).patch_dialog.clone() else {
        return;
    };
    if dialog.is_checking || dialog.is_applying {
        return;
    }
    let Some(patch_path) = dialog.patch_path.clone() else {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.patch_dialog.as_mut() {
                d.error = Some(i18n::s().patch_dlg_err_no_file.to_string());
                d.check_ok_msg = None;
            }
            cx.notify();
        });
        return;
    };
    let repo_path = dialog.repo_path.clone();
    let three_way = dialog.three_way;
    let cached = dialog.mode == PatchImportMode::Staged;

    overlay.update(cx, |o, cx| {
        if let Some(d) = o.patch_dialog.as_mut() {
            d.is_checking = true;
            d.error = None;
            d.check_ok_msg = None;
        }
        cx.notify();
    });

    let expected_repo = repo_path.clone();
    let expected_patch = patch_path.clone();
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                cli::apply_patch_file(&repo_path, &patch_path, true, three_way, cached)
            })
            .await;
        let _ = overlay.update(cx, |o, cx| {
            if let Some(d) = o.patch_dialog.as_mut()
                && d.repo_path == expected_repo
                && d.patch_path.as_ref() == Some(&expected_patch)
            {
                d.is_checking = false;
                match result {
                    Ok(_) => {
                        d.check_ok_msg = Some(i18n::s().patch_dlg_check_ok.to_string());
                        d.error = None;
                    }
                    Err(err) => {
                        d.error = Some(format!("{err:#}"));
                        d.check_ok_msg = None;
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// 执行 Patch 导入（`git apply` 或 `git am`）
pub fn submit_patch_dialog(
    overlay: Entity<UiOverlayState>,
    repo: Entity<RepoState>,
    cx: &mut App,
) {
    let Some(dialog) = overlay.read(cx).patch_dialog.clone() else {
        return;
    };
    if dialog.is_applying || dialog.is_checking {
        return;
    }
    let Some(patch_path) = dialog.patch_path.clone() else {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.patch_dialog.as_mut() {
                d.error = Some(i18n::s().patch_dlg_err_no_file.to_string());
            }
            cx.notify();
        });
        return;
    };
    let repo_path = dialog.repo_path.clone();
    let mode = dialog.mode;
    let three_way = dialog.three_way;

    overlay.update(cx, |o, cx| {
        if let Some(d) = o.patch_dialog.as_mut() {
            d.is_applying = true;
            d.error = None;
            d.check_ok_msg = None;
        }
        cx.notify();
    });

    let expected_repo = repo_path.clone();
    let expected_patch = patch_path.clone();
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                match mode {
                    PatchImportMode::WorkingTree => {
                        cli::apply_patch_file(&repo_path, &patch_path, false, three_way, false)
                    }
                    PatchImportMode::Staged => {
                        cli::apply_patch_file(&repo_path, &patch_path, false, three_way, true)
                    }
                    PatchImportMode::GitAm => {
                        cli::am_patch_file(&repo_path, &patch_path, three_way)
                    }
                }
            })
            .await;

        match result {
            Ok(_) => {
                let _ = overlay.update(cx, |o, cx| {
                    if o.patch_dialog.as_ref().is_some_and(|d| {
                        d.repo_path == expected_repo && d.patch_path.as_ref() == Some(&expected_patch)
                    }) {
                        o.close_patch_dialog(cx);
                    }
                });
                let _ = repo.update(cx, |r, cx| {
                    let msg = if mode == PatchImportMode::GitAm {
                        i18n::s().patch_ok_am_applied.to_string()
                    } else {
                        i18n::s().patch_ok_applied.to_string()
                    };
                    r.show_feedback(StatusBannerKind::Success, msg, cx);
                    r.reload(cx);
                });
            }
            Err(err) => {
                let err_text = format!("{err:#}");
                let _ = overlay.update(cx, |o, cx| {
                    if let Some(d) = o.patch_dialog.as_mut()
                        && d.repo_path == expected_repo
                        && d.patch_path.as_ref() == Some(&expected_patch)
                    {
                        d.is_applying = false;
                        d.error = Some(err_text);
                    }
                    cx.notify();
                });
                // 若 3-way 合并产生冲突，刷新仓库让合并冲突条立即可见
                let _ = repo.update(cx, |r, cx| r.reload(cx));
            }
        }
    })
    .detach();
}

/// 渲染「导入 / 应用 Patch」模态弹窗
pub fn render_patch_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &App,
) -> Option<AnyElement> {
    let dialog = overlay.read(cx).patch_dialog.clone()?;
    let t = i18n::s();
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let title = fmt1(t.patch_dlg_title_fmt, &dialog.repo_name);
    let file_display = dialog
        .patch_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| t.patch_dlg_file_empty.to_string());
    let has_file = dialog.patch_path.is_some();
    let mode_hint = match dialog.mode {
        PatchImportMode::WorkingTree => t.patch_dlg_mode_hint_worktree,
        PatchImportMode::Staged => t.patch_dlg_mode_hint_staged,
        PatchImportMode::GitAm => t.patch_dlg_mode_hint_am,
    };
    let busy = dialog.is_checking || dialog.is_applying;

    let ov_bg = overlay.clone();
    let ov_close = overlay.clone();
    let ov_cancel = overlay.clone();
    let ov_choose = overlay.clone();
    let ov_m_wt = overlay.clone();
    let ov_m_st = overlay.clone();
    let ov_m_am = overlay.clone();
    let ov_3way = overlay.clone();
    let ov_check = overlay.clone();
    let ov_apply = overlay.clone();
    let repo_apply = repo.clone();

    let ok_bg = if is_dark {
        rgba(0x1e462055)
    } else {
        rgba(0xdcfce7ff)
    };
    let ok_fg = if is_dark {
        rgb(0x86efac)
    } else {
        rgb(0x166534)
    };
    let err_bg = if is_dark {
        rgba(0x5c1d1d66)
    } else {
        rgba(0xfee2e2ff)
    };
    let err_fg = if is_dark {
        rgb(0xfca5a5)
    } else {
        rgb(0x991b1b)
    };

    Some(
        div()
            .id("gitloom-patch-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                if !busy {
                    ov_bg.update(cx, |o, cx| o.close_patch_dialog(cx));
                }
            })
            .child(
                v_flex()
                    .id("gitloom-patch-dialog-card")
                    .w(px(540.0))
                    .p(px(16.0))
                    .gap(px(14.0))
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    // 标题栏
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id("patch-dlg-close-x")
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
                                        if !busy {
                                            ov_close.update(cx, |o, cx| o.close_patch_dialog(cx));
                                        }
                                    })
                                    .child("×"),
                            ),
                    )
                    // 补丁文件选择
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.foreground)
                                    .child(t.patch_dlg_file_label),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap(px(8.0))
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .px(px(10.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(theme.secondary)
                                            .border_1()
                                            .border_color(theme.border)
                                            .text_size(px(12.0))
                                            .text_color(if has_file {
                                                theme.foreground
                                            } else {
                                                theme.muted_foreground
                                            })
                                            .truncate()
                                            .child(file_display),
                                    )
                                    .child(
                                        Button::new("patch-dlg-choose-file")
                                            .small()
                                            .with_variant(ButtonVariant::Secondary)
                                            .disabled(busy)
                                            .label(t.patch_dlg_choose_file)
                                            .on_click(move |_, _, cx| {
                                                let receiver = cx.prompt_for_paths(PathPromptOptions {
                                                    files: true,
                                                    directories: false,
                                                    multiple: false,
                                                    prompt: Some(t.patch_dlg_choose_file.into()),
                                                });
                                                let ov = ov_choose.clone();
                                                cx.spawn(async move |cx| {
                                                    if let Ok(Ok(Some(paths))) = receiver.await
                                                        && let Some(first) = paths.into_iter().next()
                                                    {
                                                        let _ = ov.update(cx, |o, cx| {
                                                            if let Some(d) = o.patch_dialog.as_mut() {
                                                                d.patch_path = Some(first);
                                                                d.error = None;
                                                                d.check_ok_msg = None;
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
                    // 应用方式
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.foreground)
                                    .child(t.patch_dlg_mode_label),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap(px(6.0))
                                    .child(
                                        Button::new("patch-mode-wt")
                                            .xsmall()
                                            .disabled(busy)
                                            .with_variant(
                                                if dialog.mode == PatchImportMode::WorkingTree {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                },
                                            )
                                            .label(t.patch_dlg_mode_worktree)
                                            .on_click(move |_, _, cx| {
                                                ov_m_wt.update(cx, |o, cx| {
                                                    if let Some(d) = o.patch_dialog.as_mut() {
                                                        d.mode = PatchImportMode::WorkingTree;
                                                        d.check_ok_msg = None;
                                                    }
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("patch-mode-staged")
                                            .xsmall()
                                            .disabled(busy)
                                            .with_variant(
                                                if dialog.mode == PatchImportMode::Staged {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                },
                                            )
                                            .label(t.patch_dlg_mode_staged)
                                            .on_click(move |_, _, cx| {
                                                ov_m_st.update(cx, |o, cx| {
                                                    if let Some(d) = o.patch_dialog.as_mut() {
                                                        d.mode = PatchImportMode::Staged;
                                                        d.check_ok_msg = None;
                                                    }
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("patch-mode-am")
                                            .xsmall()
                                            .disabled(busy)
                                            .with_variant(
                                                if dialog.mode == PatchImportMode::GitAm {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                },
                                            )
                                            .label(t.patch_dlg_mode_am)
                                            .on_click(move |_, _, cx| {
                                                ov_m_am.update(cx, |o, cx| {
                                                    if let Some(d) = o.patch_dialog.as_mut() {
                                                        d.mode = PatchImportMode::GitAm;
                                                        d.check_ok_msg = None;
                                                    }
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.muted_foreground)
                                    .child(mode_hint),
                            ),
                    )
                    // --3way 选项
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(4.0))
                            .child(
                                h_flex()
                                    .id("patch-dlg-3way-toggle")
                                    .gap(px(8.0))
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(move |_, _, cx| {
                                        if busy {
                                            return;
                                        }
                                        ov_3way.update(cx, |o, cx| {
                                            if let Some(d) = o.patch_dialog.as_mut() {
                                                d.three_way = !d.three_way;
                                                d.check_ok_msg = None;
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .h(px(15.0))
                                            .rounded(px(3.0))
                                            .border_1()
                                            .border_color(if dialog.three_way {
                                                theme.primary
                                            } else {
                                                theme.border
                                            })
                                            .bg(if dialog.three_way {
                                                theme.primary
                                            } else {
                                                theme.secondary
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(11.0))
                                            .text_color(theme.primary_foreground)
                                            .child(if dialog.three_way { "✓" } else { "" }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.foreground)
                                            .child(t.patch_dlg_three_way),
                                    ),
                            )
                            .child(
                                div()
                                    .pl(px(23.0))
                                    .text_size(px(11.0))
                                    .text_color(theme.muted_foreground)
                                    .child(t.patch_dlg_three_way_hint),
                            ),
                    )
                    // 预检成功提示 / 错误提示
                    .when_some(dialog.check_ok_msg, |el, msg| {
                        el.child(
                            div()
                                .w_full()
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(6.0))
                                .bg(ok_bg)
                                .text_size(px(12.0))
                                .text_color(ok_fg)
                                .child(msg),
                        )
                    })
                    .when_some(dialog.error, |el, err| {
                        el.child(
                            div()
                                .w_full()
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(6.0))
                                .bg(err_bg)
                                .text_size(px(12.0))
                                .text_color(err_fg)
                                .child(err),
                        )
                    })
                    // 底部操作按钮
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .pt(px(4.0))
                            .child(
                                div().when(dialog.mode != PatchImportMode::GitAm, |el| {
                                    el.child(
                                        Button::new("patch-dlg-check")
                                            .small()
                                            .with_variant(ButtonVariant::Secondary)
                                            .disabled(busy || !has_file)
                                            .label(if dialog.is_checking {
                                                t.patch_dlg_checking
                                            } else {
                                                t.patch_dlg_check_btn
                                            })
                                            .on_click(move |_, _, cx| {
                                                run_patch_check(ov_check.clone(), cx);
                                            }),
                                    )
                                }),
                            )
                            .child(
                                h_flex()
                                    .gap(px(8.0))
                                    .child(
                                        Button::new("patch-dlg-cancel")
                                            .small()
                                            .with_variant(ButtonVariant::Secondary)
                                            .disabled(busy)
                                            .label(t.common_cancel)
                                            .on_click(move |_, _, cx| {
                                                ov_cancel.update(cx, |o, cx| o.close_patch_dialog(cx));
                                            }),
                                    )
                                    .child(
                                        Button::new("patch-dlg-apply")
                                            .small()
                                            .with_variant(ButtonVariant::Primary)
                                            .disabled(busy || !has_file)
                                            .label(if dialog.is_applying {
                                                t.patch_dlg_applying
                                            } else {
                                                t.patch_dlg_apply_btn
                                            })
                                            .on_click(move |_, _, cx| {
                                                submit_patch_dialog(
                                                    ov_apply.clone(),
                                                    repo_apply.clone(),
                                                    cx,
                                                );
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element(),
    )
}
