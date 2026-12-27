use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::cli::worktree_add;
use crate::i18n::{fmt1, s};
use crate::state::app_state::AppState;
use crate::state::repo_state::{RepoState, StatusBannerKind};
use crate::ui::context_menu::UiOverlayState;

/// 新建工作树模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorktreeCreateMode {
    #[default]
    NewBranch,
    ExistingBranch,
    Detached,
}

impl WorktreeCreateMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::NewBranch => s().wt_mode_new_branch,
            Self::ExistingBranch => s().wt_mode_existing_branch,
            Self::Detached => s().wt_mode_detached,
        }
    }
}

/// 添加工作树（Worktree）弹窗状态
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeDialogState {
    pub mode: WorktreeCreateMode,
    pub dest_parent: Option<PathBuf>,
    pub repo_name: String,
    /// 可检出到新工作树的本地分支（已排除当前各工作树占用的分支）
    pub available_branches: Vec<String>,
    pub selected_existing_branch: Option<String>,
    pub open_after_create: bool,
    pub is_creating: bool,
    pub error: Option<String>,
}

impl WorktreeDialogState {
    pub fn from_repo(repo: &RepoState, default_mode: WorktreeCreateMode) -> Self {
        let occupied: HashSet<&str> = repo
            .worktrees
            .iter()
            .filter_map(|wt| wt.branch.as_deref())
            .collect();
        let mut available_branches: Vec<String> = repo
            .branches
            .iter()
            .filter(|b| !b.is_remote && !occupied.contains(b.name.as_str()))
            .map(|b| b.name.clone())
            .collect();
        available_branches.sort();

        let selected_existing_branch = available_branches.first().cloned();
        let dest_parent = repo.repo_path.parent().map(PathBuf::from);
        let repo_name = repo.display_name();

        Self {
            mode: default_mode,
            dest_parent,
            repo_name,
            available_branches,
            selected_existing_branch,
            open_after_create: true,
            is_creating: false,
            error: None,
        }
    }

    /// 「已有分支」模式下按方向键移动选中分支（首尾循环，空列表时清空选中）
    pub fn move_existing_branch_selection(&mut self, delta: isize) {
        if self.available_branches.is_empty() {
            self.selected_existing_branch = None;
            return;
        }
        let len = self.available_branches.len() as isize;
        let current_pos = self
            .selected_existing_branch
            .as_ref()
            .and_then(|cur| self.available_branches.iter().position(|b| b == cur));
        let next_idx = match current_pos {
            Some(pos) => (pos as isize + delta).rem_euclid(len) as usize,
            None => 0,
        };
        self.selected_existing_branch = Some(self.available_branches[next_idx].clone());
    }
}

/// 根据仓库名与分支/引用名生成合法的默认工作树目录名（如 `Tine-feat-auth`）
pub fn suggest_worktree_folder_name(repo_name: &str, branch_or_ref: &str) -> String {
    let base = repo_name.trim();
    let suffix: String = branch_or_ref
        .trim()
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | ' ' => '-',
            c => c,
        })
        .collect();
    let suffix = suffix.trim_matches('-');
    if suffix.is_empty() {
        if base.is_empty() {
            "worktree".to_string()
        } else {
            format!("{base}-wt")
        }
    } else if base.is_empty() {
        suffix.to_string()
    } else {
        format!("{base}-{suffix}")
    }
}

/// 计算最终要创建的工作树完整路径
pub fn resolve_worktree_target_path(
    dest_parent: Option<&PathBuf>,
    custom_folder: &str,
    repo_name: &str,
    hint_ref: &str,
) -> Option<PathBuf> {
    let parent = dest_parent?;
    let folder = if !custom_folder.trim().is_empty() {
        custom_folder.trim().to_string()
    } else {
        suggest_worktree_folder_name(repo_name, hint_ref)
    };
    if folder.is_empty() {
        return None;
    }
    Some(parent.join(folder))
}

/// 校验工作树目标路径：允许尚不存在或已存在的空目录（与 git worktree add 语义一致），拒绝文件与非空目录
pub fn worktree_target_dir_error(target: &Path) -> Option<String> {
    if !target.exists() {
        return None;
    }
    if !target.is_dir() {
        return Some(fmt1(s().wt_err_not_dir_fmt, target.display()));
    }
    match std::fs::read_dir(target) {
        Ok(mut entries) => match entries.next() {
            None => None,
            Some(Ok(_)) => Some(fmt1(s().wt_err_dir_not_empty_fmt, target.display())),
            Some(Err(err)) => Some(fmt1(s().wt_err_read_entries_fmt, err)),
        },
        Err(err) => Some(fmt1(s().wt_err_read_dir_fmt, err)),
    }
}

/// 提交「添加工作树」弹窗并在成功后刷新仓库（可选立即在新标签页打开）
pub fn submit_worktree_dialog(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    repo: &Entity<RepoState>,
    branch_input: &Entity<InputState>,
    base_input: &Entity<InputState>,
    folder_input: &Entity<InputState>,
    cx: &mut App,
) {
    let Some(dialog) = overlay.read(cx).worktree_dialog.clone() else {
        return;
    };
    if dialog.is_creating {
        return;
    }
    if repo.read(cx).is_busy {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.worktree_dialog.as_mut() {
                d.error = Some(s().wt_err_busy.to_string());
            }
            cx.notify();
        });
        return;
    }

    let new_branch = branch_input.read(cx).value().trim().to_string();
    let base_ref = base_input.read(cx).value().trim().to_string();
    let custom_folder = folder_input.read(cx).value().trim().to_string();

    let hint_ref = match dialog.mode {
        WorktreeCreateMode::NewBranch => new_branch.as_str(),
        WorktreeCreateMode::ExistingBranch => dialog
            .selected_existing_branch
            .as_deref()
            .unwrap_or(""),
        WorktreeCreateMode::Detached => {
            if base_ref.is_empty() {
                "detached"
            } else {
                base_ref.as_str()
            }
        }
    };

    if dialog.mode == WorktreeCreateMode::NewBranch && new_branch.is_empty() {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.worktree_dialog.as_mut() {
                d.error = Some(s().wt_err_empty_branch.to_string());
            }
            cx.notify();
        });
        return;
    }
    if dialog.mode == WorktreeCreateMode::ExistingBranch
        && dialog.selected_existing_branch.is_none()
    {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.worktree_dialog.as_mut() {
                d.error = Some(s().wt_err_no_free_branches.to_string());
            }
            cx.notify();
        });
        return;
    }

    let Some(target_dir) = resolve_worktree_target_path(
        dialog.dest_parent.as_ref(),
        &custom_folder,
        &dialog.repo_name,
        hint_ref,
    ) else {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.worktree_dialog.as_mut() {
                d.error = Some(s().wt_err_no_parent_dir.to_string());
            }
            cx.notify();
        });
        return;
    };

    if let Some(target_error) = worktree_target_dir_error(&target_dir) {
        overlay.update(cx, |o, cx| {
            if let Some(d) = o.worktree_dialog.as_mut() {
                d.error = Some(target_error);
            }
            cx.notify();
        });
        return;
    }

    overlay.update(cx, |o, cx| {
        if let Some(d) = o.worktree_dialog.as_mut() {
            d.is_creating = true;
            d.error = None;
        }
        cx.notify();
    });
    repo.update(cx, |r, cx| {
        r.is_busy = true;
        cx.notify();
    });
    let submitted_state = overlay.read(cx).worktree_dialog.clone();

    let repo_path = repo.read(cx).repo_path.clone();
    let mode = dialog.mode;
    let existing_branch = dialog.selected_existing_branch.clone();
    let open_after = dialog.open_after_create;
    let overlay_done = overlay.clone();
    let app_done = app_state.clone();
    let repo_done = repo.clone();

    cx.spawn(async move |cx| {
        let target_for_git = target_dir.clone();
        let res = cx
            .background_executor()
            .spawn(async move {
                match mode {
                    WorktreeCreateMode::NewBranch => worktree_add(
                        &repo_path,
                        &target_for_git,
                        None,
                        Some(&new_branch),
                        if base_ref.is_empty() {
                            None
                        } else {
                            Some(base_ref.as_str())
                        },
                        false,
                    ),
                    WorktreeCreateMode::ExistingBranch => worktree_add(
                        &repo_path,
                        &target_for_git,
                        existing_branch.as_deref(),
                        None,
                        None,
                        false,
                    ),
                    WorktreeCreateMode::Detached => worktree_add(
                        &repo_path,
                        &target_for_git,
                        None,
                        None,
                        if base_ref.is_empty() {
                            None
                        } else {
                            Some(base_ref.as_str())
                        },
                        true,
                    ),
                }
            })
            .await;

        match res {
            Ok(_) => {
                let mut session_open = false;
                overlay_done.update(cx, |o, cx| {
                    if o.worktree_dialog.as_ref() == submitted_state.as_ref() {
                        session_open = true;
                        o.close_worktree_dialog(cx);
                    }
                });
                let target_display = target_dir.display().to_string();
                repo_done.update(cx, |r, cx| {
                    r.is_busy = false;
                    r.show_feedback(
                        StatusBannerKind::Success,
                        fmt1(s().wt_created_ok_fmt, &target_display),
                        cx,
                    );
                    r.reload(cx);
                });
                if open_after && session_open {
                    app_done.update(cx, |s, cx| {
                        let _ = s.open_repo(target_dir, cx);
                    });
                }
            }
            Err(err) => {
                let mut session_open = false;
                overlay_done.update(cx, |o, cx| {
                    if o.worktree_dialog.as_ref() == submitted_state.as_ref() {
                        session_open = true;
                        if let Some(d) = o.worktree_dialog.as_mut() {
                            d.is_creating = false;
                            d.error = Some(fmt1(s().wt_create_failed_fmt, format_args!("{err:#}")));
                        }
                        cx.notify();
                    }
                });
                repo_done.update(cx, |r, cx| {
                    r.is_busy = false;
                    if !session_open {
                        r.show_feedback(
                            StatusBannerKind::Error,
                            fmt1(s().wt_create_failed_fmt, format_args!("{err:#}")),
                            cx,
                        );
                    }
                    r.reload(cx);
                });
            }
        }
    })
    .detach();
}

/// 渲染「添加工作树（Worktree）」模态弹窗
#[allow(clippy::too_many_arguments)]
pub fn render_worktree_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    repo: Option<&Entity<RepoState>>,
    branch_input: &Entity<InputState>,
    base_input: &Entity<InputState>,
    folder_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let dialog = overlay.read(cx).worktree_dialog.clone()?;
    let repo = repo?;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let new_branch_val = branch_input.read(cx).value().to_string();
    let base_val = base_input.read(cx).value().to_string();
    let folder_val = folder_input.read(cx).value().to_string();
    let hint_ref = match dialog.mode {
        WorktreeCreateMode::NewBranch => new_branch_val.as_str(),
        WorktreeCreateMode::ExistingBranch => dialog
            .selected_existing_branch
            .as_deref()
            .unwrap_or(""),
        WorktreeCreateMode::Detached => {
            if base_val.trim().is_empty() {
                "detached"
            } else {
                base_val.trim()
            }
        }
    };
    let suggested_folder = suggest_worktree_folder_name(&dialog.repo_name, hint_ref);
    let target_preview = resolve_worktree_target_path(
        dialog.dest_parent.as_ref(),
        &folder_val,
        &dialog.repo_name,
        hint_ref,
    );

    let can_submit = !dialog.is_creating
        && target_preview.is_some()
        && match dialog.mode {
            WorktreeCreateMode::NewBranch => !new_branch_val.trim().is_empty(),
            WorktreeCreateMode::ExistingBranch => dialog.selected_existing_branch.is_some(),
            WorktreeCreateMode::Detached => true,
        };

    let overlay_bg = overlay.clone();
    let overlay_cancel = overlay.clone();
    let overlay_pick = overlay.clone();
    let overlay_chk = overlay.clone();
    let overlay_submit = overlay.clone();
    let app_submit = app_state.clone();
    let repo_submit = repo.clone();
    let br_submit = branch_input.clone();
    let base_submit = base_input.clone();
    let folder_submit = folder_input.clone();
    let branch_input_tabs = branch_input.clone();
    let base_input_tabs = base_input.clone();

    let active_tab_bg = if is_dark {
        rgba(0x1E3A8A88)
    } else {
        rgba(0xDBEAFEFF)
    };
    let active_tab_fg = if is_dark {
        rgb(0x93C5FD)
    } else {
        rgb(0x1D4ED8)
    };

    Some(
        div()
            .id("tine-worktree-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                if !dialog.is_creating {
                    overlay_bg.update(cx, |o, cx| o.close_worktree_dialog(cx));
                }
            })
            .child(
                v_flex()
                    .id("tine-worktree-dialog-card")
                    .w(px(500.0))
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
                            .child(s().wt_title),
                    )
                    // 模式切换栏
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(6.0))
                            .children(
                                [
                                    WorktreeCreateMode::NewBranch,
                                    WorktreeCreateMode::ExistingBranch,
                                    WorktreeCreateMode::Detached,
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(idx, mode)| {
                                    let is_active = dialog.mode == mode;
                                    let creating = dialog.is_creating;
                                    let ov = overlay.clone();
                                    let br_tab = branch_input_tabs.clone();
                                    let base_tab = base_input_tabs.clone();
                                    div()
                                        .id(("wt-mode-tab", idx))
                                        .flex_1()
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .text_center()
                                        .text_size(px(12.0))
                                        .when(!creating, |el| el.cursor_pointer())
                                        .border_1()
                                        .when(is_active, |el| {
                                            el.bg(active_tab_bg)
                                                .border_color(active_tab_fg)
                                                .text_color(active_tab_fg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .when(!is_active, |el| {
                                            el.bg(theme.secondary.opacity(0.4))
                                                .border_color(theme.border)
                                                .text_color(theme.muted_foreground)
                                                .hover(|h| h.bg(theme.secondary))
                                        })
                                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                            if creating {
                                                return;
                                            }
                                            ov.update(cx, |o, cx| {
                                                if let Some(d) = o.worktree_dialog.as_mut() {
                                                    d.mode = mode;
                                                    d.error = None;
                                                }
                                                cx.notify();
                                            });
                                            match mode {
                                                WorktreeCreateMode::NewBranch => {
                                                    br_tab.update(cx, |inp, cx| {
                                                        inp.focus_handle(cx).focus(window, cx);
                                                    });
                                                }
                                                WorktreeCreateMode::Detached => {
                                                    base_tab.update(cx, |inp, cx| {
                                                        inp.focus_handle(cx).focus(window, cx);
                                                    });
                                                }
                                                WorktreeCreateMode::ExistingBranch => {
                                                    window.blur(cx);
                                                }
                                            }
                                        })
                                        .child(mode.label())
                                }),
                            ),
                    )
                    // 模式专属表单区
                    .when(dialog.mode == WorktreeCreateMode::NewBranch, |card| {
                        card.child(
                            v_flex()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.muted_foreground)
                                        .child(s().wt_new_branch_label),
                                )
                                .child(Input::new(branch_input).small().disabled(dialog.is_creating)),
                        )
                        .child(
                            v_flex()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.muted_foreground)
                                        .child(s().wt_base_ref_label),
                                )
                                .child(
                                    Input::new(base_input)
                                        .small()
                                        .disabled(dialog.is_creating),
                                ),
                        )
                    })
                    .when(dialog.mode == WorktreeCreateMode::ExistingBranch, |card| {
                        card.child(
                            v_flex()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.muted_foreground)
                                        .child(fmt1(
                                            s().wt_free_branch_label_fmt,
                                            dialog.available_branches.len(),
                                        )),
                                )
                                .child(if dialog.available_branches.is_empty() {
                                    div()
                                        .px(px(8.0))
                                        .py(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(theme.secondary.opacity(0.4))
                                        .text_size(px(12.0))
                                        .text_color(theme.muted_foreground)
                                        .child(s().wt_all_branches_checked_out)
                                        .into_any_element()
                                } else {
                                    v_flex()
                                        .id("wt-existing-branch-list")
                                        .max_h(px(130.0))
                                        .overflow_y_scrollbar()
                                        .p(px(4.0))
                                        .gap(px(2.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(theme.border)
                                        .bg(theme.background)
                                        .children(
                                            dialog.available_branches.iter().enumerate().map(
                                                |(idx, br)| {
                                                    let is_sel = dialog
                                                        .selected_existing_branch
                                                        .as_deref()
                                                        == Some(br.as_str());
                                                    let br_click = br.clone();
                                                    let creating = dialog.is_creating;
                                                    let ov = overlay.clone();
                                                    div()
                                                        .id(("wt-branch-opt", idx))
                                                        .px(px(8.0))
                                                        .py(px(4.0))
                                                        .rounded(px(4.0))
                                                        .cursor_pointer()
                                                        .text_size(px(12.5))
                                                        .when(is_sel, |el| {
                                                            el.bg(active_tab_bg)
                                                                .text_color(active_tab_fg)
                                                                .font_weight(FontWeight::MEDIUM)
                                                        })
                                                        .when(!is_sel, |el| {
                                                            el.text_color(theme.foreground)
                                                                .hover(|h| h.bg(theme.secondary))
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |_, _, cx| {
                                                                if creating {
                                                                    return;
                                                                }
                                                                ov.update(cx, |o, cx| {
                                                                    if let Some(d) =
                                                                        o.worktree_dialog.as_mut()
                                                                    {
                                                                        d.selected_existing_branch =
                                                                            Some(br_click.clone());
                                                                        d.error = None;
                                                                    }
                                                                    cx.notify();
                                                                });
                                                            },
                                                        )
                                                        .child(br.clone())
                                                },
                                            ),
                                        )
                                        .into_any_element()
                                }),
                        )
                    })
                    .when(dialog.mode == WorktreeCreateMode::Detached, |card| {
                        card.child(
                            v_flex()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.muted_foreground)
                                        .child(s().wt_detached_ref_label),
                                )
                                .child(
                                    Input::new(base_input)
                                        .small()
                                        .disabled(dialog.is_creating),
                                ),
                        )
                    })
                    // 父目录与文件夹名称
                    .child(
                        v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted_foreground)
                                    .child(s().wt_parent_dir_label),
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
                                        Button::new("wt-pick-dir")
                                            .outline()
                                            .small()
                                            .disabled(dialog.is_creating)
                                            .label(s().clone_choose_dir)
                                            .on_click(move |_, _, cx| {
                                                let receiver = cx.prompt_for_paths(
                                                    PathPromptOptions {
                                                        files: false,
                                                        directories: true,
                                                        multiple: false,
                                                        prompt: Some(
                                                            s().wt_choose_parent_prompt.into(),
                                                        ),
                                                    },
                                                );
                                                let overlay_set = overlay_pick.clone();
                                                cx.spawn(async move |cx| {
                                                    if let Ok(Ok(Some(paths))) = receiver.await
                                                        && let Some(dir) = paths.into_iter().next()
                                                    {
                                                        overlay_set.update(cx, |o, cx| {
                                                            if let Some(d) =
                                                                o.worktree_dialog.as_mut()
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
                                    .child(fmt1(s().wt_folder_name_fmt, &suggested_folder)),
                            )
                            .child(Input::new(folder_input).small().disabled(dialog.is_creating)),
                    )
                    .when_some(target_preview, |card, path| {
                        card.child(
                            div()
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(5.0))
                                .bg(theme.secondary.opacity(0.45))
                                .text_size(px(11.5))
                                .font_family(theme.mono_font_family.clone())
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(fmt1(s().clone_target_path_fmt, path.display())),
                        )
                    })
                    .child(
                        Checkbox::new("wt-open-after-create")
                            .checked(dialog.open_after_create)
                            .disabled(dialog.is_creating)
                            .label(s().wt_open_after_create)
                            .on_click(move |checked, _, cx| {
                                let val = *checked;
                                overlay_chk.update(cx, |o, cx| {
                                    if let Some(d) = o.worktree_dialog.as_mut() {
                                        d.open_after_create = val;
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .when_some(dialog.error.clone(), |card, err| {
                        card.child(
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(5.0))
                                .bg(rgba(0x7F1D1D44))
                                .text_size(px(12.0))
                                .text_color(if is_dark {
                                    rgb(0xFCA5A5)
                                } else {
                                    rgb(0xB91C1C)
                                })
                                .child(err),
                        )
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("wt-cancel")
                                    .outline()
                                    .small()
                                    .disabled(dialog.is_creating)
                                    .label(s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        overlay_cancel.update(cx, |o, cx| {
                                            o.close_worktree_dialog(cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("wt-submit")
                                    .primary()
                                    .small()
                                    .disabled(!can_submit)
                                    .label(if dialog.is_creating {
                                        s().wt_creating
                                    } else {
                                        s().wt_create_btn
                                    })
                                    .on_click(move |_, _, cx| {
                                        submit_worktree_dialog(
                                            &overlay_submit,
                                            &app_submit,
                                            &repo_submit,
                                            &br_submit,
                                            &base_submit,
                                            &folder_submit,
                                            cx,
                                        );
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        WorktreeCreateMode, WorktreeDialogState, resolve_worktree_target_path,
        suggest_worktree_folder_name, worktree_target_dir_error,
    };

    #[test]
    fn test_worktree_target_dir_accepts_missing_or_empty_only() {
        let base = std::env::temp_dir().join(format!(
            "tine_wt_target_dir_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let missing = base.join("missing");
        assert_eq!(worktree_target_dir_error(&missing), None);

        let empty = base.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(worktree_target_dir_error(&empty), None);

        std::fs::write(empty.join("a.txt"), "data").unwrap();
        assert!(worktree_target_dir_error(&empty).is_some());

        let file_path = base.join("file.txt");
        std::fs::write(&file_path, "x").unwrap();
        assert!(worktree_target_dir_error(&file_path).is_some());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_move_existing_branch_selection_wraps_and_handles_empty() {
        let mut dialog = WorktreeDialogState {
            mode: WorktreeCreateMode::ExistingBranch,
            dest_parent: None,
            repo_name: "Tine".to_string(),
            available_branches: vec!["a".to_string(), "b".to_string(), "c".to_string()],
            selected_existing_branch: Some("c".to_string()),
            open_after_create: true,
            is_creating: false,
            error: None,
        };
        dialog.move_existing_branch_selection(1);
        assert_eq!(dialog.selected_existing_branch.as_deref(), Some("a"));
        dialog.move_existing_branch_selection(-1);
        assert_eq!(dialog.selected_existing_branch.as_deref(), Some("c"));
        dialog.move_existing_branch_selection(-4);
        assert_eq!(dialog.selected_existing_branch.as_deref(), Some("b"));

        dialog.available_branches.clear();
        dialog.move_existing_branch_selection(1);
        assert_eq!(dialog.selected_existing_branch, None);
    }

    #[test]
    fn test_suggest_worktree_folder_name() {
        assert_eq!(
            suggest_worktree_folder_name("Tine", "feat/worktree"),
            "Tine-feat-worktree"
        );
        assert_eq!(suggest_worktree_folder_name("Tine", "  "), "Tine-wt");
        assert_eq!(
            suggest_worktree_folder_name("Tine", "fix: a/b"),
            "Tine-fix--a-b"
        );
    }

    #[test]
    fn test_resolve_worktree_target_path() {
        let parent = PathBuf::from(r"D:\Code");
        assert_eq!(
            resolve_worktree_target_path(Some(&parent), "", "Tine", "feat/ui"),
            Some(PathBuf::from(r"D:\Code\Tine-feat-ui"))
        );
        assert_eq!(
            resolve_worktree_target_path(Some(&parent), "custom-wt", "Tine", "feat/ui"),
            Some(PathBuf::from(r"D:\Code\custom-wt"))
        );
        assert_eq!(
            resolve_worktree_target_path(None, "custom-wt", "Tine", "feat/ui"),
            None
        );
    }
}
