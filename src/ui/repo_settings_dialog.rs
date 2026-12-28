use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::git::cli::{self, RepoConfigSnapshot};
use crate::i18n::{self, fmt1};
use crate::state::repo_state::{RepoState, StatusBannerKind};
use crate::ui::context_menu::UiOverlayState;

/// 仓库级配置面板弹窗状态
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSettingsDialogState {
    pub repo_path: PathBuf,
    pub repo_name: String,
    pub is_loading: bool,
    pub is_saving: bool,
    pub is_running_gc: bool,
    pub snapshot: RepoConfigSnapshot,
    /// 本地覆写选择项（`None` 表示继承全局，`Some(val)` 表示本地覆写）
    pub autocrlf: Option<String>,
    pub pull_rebase: Option<String>,
    pub fetch_prune: Option<String>,
    pub gpgsign: Option<String>,
    /// 后台加载完成后等待在 render 阶段回填输入框的值 `(name, email)`
    pub pending_input_fill: Option<(String, String)>,
    pub status_msg: Option<String>,
    pub error: Option<String>,
}

impl RepoSettingsDialogState {
    pub fn new_loading(repo_path: PathBuf, repo_name: String) -> Self {
        Self {
            repo_path,
            repo_name,
            is_loading: true,
            is_saving: false,
            is_running_gc: false,
            snapshot: RepoConfigSnapshot::default(),
            autocrlf: None,
            pull_rebase: None,
            fetch_prune: None,
            gpgsign: None,
            pending_input_fill: None,
            status_msg: None,
            error: None,
        }
    }

    pub fn apply_snapshot(&mut self, snap: RepoConfigSnapshot) {
        let local_name = snap.local_user_name.clone().unwrap_or_default();
        let local_email = snap.local_user_email.clone().unwrap_or_default();
        self.autocrlf = snap.local_autocrlf.clone();
        self.pull_rebase = snap.local_pull_rebase.clone();
        self.fetch_prune = snap.local_fetch_prune.clone();
        self.gpgsign = snap.local_gpgsign.clone();
        self.snapshot = snap;
        self.is_loading = false;
        self.pending_input_fill = Some((local_name, local_email));
    }
}

/// 打开仓库级配置面板并异步读取本地/全局配置与对象库统计
pub fn open_repo_settings_dialog(
    overlay: Entity<UiOverlayState>,
    repo: Entity<RepoState>,
    cx: &mut App,
) {
    let (repo_path, repo_name) = {
        let r = repo.read(cx);
        (r.repo_path.clone(), r.display_name())
    };
    overlay.update(cx, |o, cx| {
        o.open_repo_settings_dialog(repo_path.clone(), repo_name, cx);
    });

    let repo_path_bg = repo_path.clone();
    cx.spawn(async move |cx| {
        let res = cx
            .background_executor()
            .spawn(async move { cli::read_repo_config_snapshot(&repo_path_bg) })
            .await;
        let _ = overlay.update(cx, |o, cx| {
            if let Some(d) = o.repo_settings_dialog.as_mut()
                && d.repo_path == repo_path
            {
                match res {
                    Ok(snap) => {
                        d.apply_snapshot(snap);
                        d.error = None;
                    }
                    Err(err) => {
                        d.is_loading = false;
                        d.error = Some(format!("{err:#}"));
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// 保存仓库级本地配置到 `.git/config`
pub fn submit_repo_settings_dialog(
    overlay: Entity<UiOverlayState>,
    repo: Entity<RepoState>,
    name_input: Entity<InputState>,
    email_input: Entity<InputState>,
    cx: &mut App,
) {
    let Some(dialog) = overlay.read(cx).repo_settings_dialog.clone() else {
        return;
    };
    if dialog.is_loading || dialog.is_saving || dialog.is_running_gc {
        return;
    }

    let name_val = name_input.read(cx).value().to_string();
    let email_val = email_input.read(cx).value().to_string();
    let repo_path = dialog.repo_path.clone();
    let autocrlf = dialog.autocrlf.clone();
    let pull_rebase = dialog.pull_rebase.clone();
    let fetch_prune = dialog.fetch_prune.clone();
    let gpgsign = dialog.gpgsign.clone();

    overlay.update(cx, |o, cx| {
        if let Some(d) = o.repo_settings_dialog.as_mut() {
            d.is_saving = true;
            d.error = None;
            d.status_msg = None;
        }
        cx.notify();
    });

    cx.spawn(async move |cx| {
        let repo_path_bg = repo_path.clone();
        let res = cx
            .background_executor()
            .spawn(async move {
                cli::set_or_unset_local_config(&repo_path_bg, "user.name", Some(&name_val))?;
                cli::set_or_unset_local_config(&repo_path_bg, "user.email", Some(&email_val))?;
                cli::set_or_unset_local_config(
                    &repo_path_bg,
                    "core.autocrlf",
                    autocrlf.as_deref(),
                )?;
                cli::set_or_unset_local_config(
                    &repo_path_bg,
                    "pull.rebase",
                    pull_rebase.as_deref(),
                )?;
                cli::set_or_unset_local_config(
                    &repo_path_bg,
                    "fetch.prune",
                    fetch_prune.as_deref(),
                )?;
                cli::set_or_unset_local_config(
                    &repo_path_bg,
                    "commit.gpgsign",
                    gpgsign.as_deref(),
                )?;
                cli::read_repo_config_snapshot(&repo_path_bg)
            })
            .await;

        match res {
            Ok(new_snap) => {
                let _ = overlay.update(cx, |o, cx| {
                    if let Some(d) = o.repo_settings_dialog.as_mut()
                        && d.repo_path == repo_path
                    {
                        d.is_saving = false;
                        d.apply_snapshot(new_snap);
                        d.status_msg = Some(i18n::s().repo_cfg_saved_ok.to_string());
                        d.error = None;
                    }
                    cx.notify();
                });
                let _ = repo.update(cx, |r, cx| {
                    r.show_feedback(
                        StatusBannerKind::Success,
                        i18n::s().repo_cfg_saved_ok.to_string(),
                        cx,
                    );
                });
            }
            Err(err) => {
                let _ = overlay.update(cx, |o, cx| {
                    if let Some(d) = o.repo_settings_dialog.as_mut()
                        && d.repo_path == repo_path
                    {
                        d.is_saving = false;
                        d.error = Some(format!("{err:#}"));
                    }
                    cx.notify();
                });
            }
        }
    })
    .detach();
}

/// 执行 `git gc` 并在完成后刷新对象库统计摘要
fn trigger_repo_gc(overlay: Entity<UiOverlayState>, repo: Entity<RepoState>, cx: &mut App) {
    let Some(dialog) = overlay.read(cx).repo_settings_dialog.clone() else {
        return;
    };
    if dialog.is_loading || dialog.is_saving || dialog.is_running_gc {
        return;
    }
    let repo_path = dialog.repo_path.clone();

    overlay.update(cx, |o, cx| {
        if let Some(d) = o.repo_settings_dialog.as_mut() {
            d.is_running_gc = true;
            d.error = None;
            d.status_msg = None;
        }
        cx.notify();
    });

    cx.spawn(async move |cx| {
        let repo_path_bg = repo_path.clone();
        let res = cx
            .background_executor()
            .spawn(async move {
                cli::run_git_gc(&repo_path_bg, false)?;
                cli::read_repo_config_snapshot(&repo_path_bg)
            })
            .await;

        match res {
            Ok(new_snap) => {
                let _ = overlay.update(cx, |o, cx| {
                    if let Some(d) = o.repo_settings_dialog.as_mut()
                        && d.repo_path == repo_path
                    {
                        d.is_running_gc = false;
                        d.snapshot.objects_summary = new_snap.objects_summary;
                        d.status_msg = Some(i18n::s().repo_cfg_gc_ok.to_string());
                    }
                    cx.notify();
                });
                let _ = repo.update(cx, |r, cx| {
                    r.show_feedback(
                        StatusBannerKind::Success,
                        i18n::s().repo_cfg_gc_ok.to_string(),
                        cx,
                    );
                });
            }
            Err(err) => {
                let _ = overlay.update(cx, |o, cx| {
                    if let Some(d) = o.repo_settings_dialog.as_mut()
                        && d.repo_path == repo_path
                    {
                        d.is_running_gc = false;
                        d.error = Some(format!("{err:#}"));
                    }
                    cx.notify();
                });
            }
        }
    })
    .detach();
}

fn global_hint(val: Option<&str>) -> String {
    let t = i18n::s();
    match val {
        Some(v) if !v.is_empty() => fmt1(t.repo_cfg_inherit_global_fmt, v),
        _ => t.repo_cfg_inherit_unset.to_string(),
    }
}

fn render_override_row(
    id_prefix: &'static str,
    label: &'static str,
    current: Option<&str>,
    global_val: Option<&str>,
    options: &[(&'static str, &'static str)],
    busy: bool,
    overlay: &Entity<UiOverlayState>,
    on_select: fn(&mut RepoSettingsDialogState, Option<String>),
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    let t = i18n::s();
    let ov_inherit = overlay.clone();
    let mut row = h_flex().gap(px(4.0)).child(
        Button::new((id_prefix, 0usize))
            .xsmall()
            .disabled(busy)
            .with_variant(if current.is_none() {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            })
            .label(t.repo_cfg_inherit_btn)
            .on_click(move |_, _, cx| {
                ov_inherit.update(cx, |o, cx| {
                    if let Some(d) = o.repo_settings_dialog.as_mut() {
                        on_select(d, None);
                    }
                    cx.notify();
                });
            }),
    );

    for (idx, &(val, text)) in options.iter().enumerate() {
        let ov_opt = overlay.clone();
        let active = current == Some(val);
        row = row.child(
            Button::new((id_prefix, idx + 1))
                .xsmall()
                .disabled(busy)
                .with_variant(if active {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                })
                .label(text)
                .on_click(move |_, _, cx| {
                    ov_opt.update(cx, |o, cx| {
                        if let Some(d) = o.repo_settings_dialog.as_mut() {
                            on_select(d, Some(val.to_string()));
                        }
                        cx.notify();
                    });
                }),
        );
    }

    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            v_flex()
                .gap(px(1.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.foreground)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.muted_foreground)
                        .child(global_hint(global_val)),
                ),
        )
        .child(row)
        .into_any_element()
}

/// 渲染「仓库级配置面板」模态弹窗
pub fn render_repo_settings_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    name_input: &Entity<InputState>,
    email_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let dialog = overlay.read(cx).repo_settings_dialog.clone()?;
    let t = i18n::s();
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let title = fmt1(t.repo_cfg_title_fmt, &dialog.repo_name);
    let busy = dialog.is_loading || dialog.is_saving || dialog.is_running_gc;

    let ov_bg = overlay.clone();
    let ov_close = overlay.clone();
    let ov_cancel = overlay.clone();
    let ov_save = overlay.clone();
    let ov_gc = overlay.clone();
    let repo_save = repo.clone();
    let repo_gc = repo.clone();
    let repo_open_cfg = repo.clone();
    let repo_open_ign = repo.clone();
    let name_for_save = name_input.clone();
    let email_for_save = email_input.clone();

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
            .id("gitloom-repo-settings-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                if !busy {
                    ov_bg.update(cx, |o, cx| o.close_repo_settings_dialog(cx));
                }
            })
            .child(
                v_flex()
                    .id("gitloom-repo-settings-card")
                    .w(px(580.0))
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
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(dialog.repo_path.display().to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .id("repo-cfg-close-x")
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
                                            ov_close.update(cx, |o, cx| {
                                                o.close_repo_settings_dialog(cx)
                                            });
                                        }
                                    })
                                    .child("×"),
                            ),
                    )
                    // 主体内容
                    .when(dialog.is_loading, |el| {
                        el.child(
                            div()
                                .py(px(24.0))
                                .text_size(px(12.0))
                                .text_color(theme.muted_foreground)
                                .child(t.repo_cfg_loading),
                        )
                    })
                    .when(!dialog.is_loading, |el| {
                        el.child(
                            // 区块 1：提交身份
                            v_flex()
                                .w_full()
                                .p(px(12.0))
                                .gap(px(8.0))
                                .rounded(px(8.0))
                                .bg(theme.secondary.opacity(0.45))
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.foreground)
                                        .child(t.repo_cfg_section_identity),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(150.0))
                                                .flex_shrink_0()
                                                .text_size(px(12.0))
                                                .text_color(theme.foreground)
                                                .child(t.repo_cfg_user_name),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(Input::new(name_input).small()),
                                        ),
                                )
                                .child(
                                    div()
                                        .pl(px(160.0))
                                        .text_size(px(11.0))
                                        .text_color(theme.muted_foreground)
                                        .child(global_hint(
                                            dialog.snapshot.global_user_name.as_deref(),
                                        )),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(150.0))
                                                .flex_shrink_0()
                                                .text_size(px(12.0))
                                                .text_color(theme.foreground)
                                                .child(t.repo_cfg_user_email),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(Input::new(email_input).small()),
                                        ),
                                )
                                .child(
                                    div()
                                        .pl(px(160.0))
                                        .text_size(px(11.0))
                                        .text_color(theme.muted_foreground)
                                        .child(global_hint(
                                            dialog.snapshot.global_user_email.as_deref(),
                                        )),
                                ),
                        )
                        .child(
                            // 区块 2：常用 Git 行为
                            v_flex()
                                .w_full()
                                .p(px(12.0))
                                .gap(px(10.0))
                                .rounded(px(8.0))
                                .bg(theme.secondary.opacity(0.45))
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.foreground)
                                        .child(t.repo_cfg_section_behavior),
                                )
                                .child(render_override_row(
                                    "rcfg-crlf",
                                    t.repo_cfg_autocrlf,
                                    dialog.autocrlf.as_deref(),
                                    dialog.snapshot.global_autocrlf.as_deref(),
                                    &[("true", "true"), ("input", "input"), ("false", "false")],
                                    busy,
                                    overlay,
                                    |d, v| d.autocrlf = v,
                                    theme,
                                ))
                                .child(render_override_row(
                                    "rcfg-rebase",
                                    t.repo_cfg_pull_rebase,
                                    dialog.pull_rebase.as_deref(),
                                    dialog.snapshot.global_pull_rebase.as_deref(),
                                    &[("true", "true"), ("false", "false")],
                                    busy,
                                    overlay,
                                    |d, v| d.pull_rebase = v,
                                    theme,
                                ))
                                .child(render_override_row(
                                    "rcfg-prune",
                                    t.repo_cfg_fetch_prune,
                                    dialog.fetch_prune.as_deref(),
                                    dialog.snapshot.global_fetch_prune.as_deref(),
                                    &[("true", "true"), ("false", "false")],
                                    busy,
                                    overlay,
                                    |d, v| d.fetch_prune = v,
                                    theme,
                                ))
                                .child(render_override_row(
                                    "rcfg-gpg",
                                    t.repo_cfg_gpgsign,
                                    dialog.gpgsign.as_deref(),
                                    dialog.snapshot.global_gpgsign.as_deref(),
                                    &[("true", "true"), ("false", "false")],
                                    busy,
                                    overlay,
                                    |d, v| d.gpgsign = v,
                                    theme,
                                )),
                        )
                        .child(
                            // 区块 3：仓库维护与配置文件
                            v_flex()
                                .w_full()
                                .p(px(12.0))
                                .gap(px(8.0))
                                .rounded(px(8.0))
                                .bg(theme.secondary.opacity(0.45))
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.foreground)
                                        .child(t.repo_cfg_section_maintenance),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(theme.muted_foreground)
                                        .child(dialog.snapshot.objects_summary.clone()),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .gap(px(8.0))
                                        .child(
                                            Button::new("repo-cfg-run-gc")
                                                .xsmall()
                                                .with_variant(ButtonVariant::Secondary)
                                                .disabled(busy)
                                                .label(if dialog.is_running_gc {
                                                    t.repo_cfg_running_gc
                                                } else {
                                                    t.repo_cfg_run_gc
                                                })
                                                .on_click(move |_, _, cx| {
                                                    trigger_repo_gc(
                                                        ov_gc.clone(),
                                                        repo_gc.clone(),
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .child(
                                            Button::new("repo-cfg-open-config")
                                                .xsmall()
                                                .with_variant(ButtonVariant::Secondary)
                                                .disabled(busy)
                                                .label(t.repo_cfg_open_git_config)
                                                .on_click(move |_, _, cx| {
                                                    let p = repo_open_cfg.read(cx).repo_path.clone();
                                                    let r = repo_open_cfg.clone();
                                                    cx.spawn(async move |cx| {
                                                        let res = cx
                                                            .background_executor()
                                                            .spawn(async move {
                                                                cli::open_file_in_default_app(
                                                                    &p,
                                                                    ".git/config",
                                                                )
                                                            })
                                                            .await;
                                                        if let Err(err) = res {
                                                            let _ = r.update(cx, |s, cx| {
                                                                s.show_feedback(
                                                                    StatusBannerKind::Error,
                                                                    format!("{err:#}"),
                                                                    cx,
                                                                );
                                                            });
                                                        }
                                                    })
                                                    .detach();
                                                }),
                                        )
                                        .child(
                                            Button::new("repo-cfg-open-gitignore")
                                                .xsmall()
                                                .with_variant(ButtonVariant::Secondary)
                                                .disabled(busy)
                                                .label(t.repo_cfg_open_gitignore)
                                                .on_click(move |_, _, cx| {
                                                    let p = repo_open_ign.read(cx).repo_path.clone();
                                                    let r = repo_open_ign.clone();
                                                    cx.spawn(async move |cx| {
                                                        let res = cx
                                                            .background_executor()
                                                            .spawn(async move {
                                                                cli::open_file_in_default_app(
                                                                    &p,
                                                                    ".gitignore",
                                                                )
                                                            })
                                                            .await;
                                                        if let Err(err) = res {
                                                            let _ = r.update(cx, |s, cx| {
                                                                s.show_feedback(
                                                                    StatusBannerKind::Error,
                                                                    format!("{err:#}"),
                                                                    cx,
                                                                );
                                                            });
                                                        }
                                                    })
                                                    .detach();
                                                }),
                                        ),
                                ),
                        )
                    })
                    // 状态反馈 / 错误信息
                    .when_some(dialog.status_msg, |el, msg| {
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
                            .justify_end()
                            .gap(px(8.0))
                            .pt(px(4.0))
                            .child(
                                Button::new("repo-cfg-cancel")
                                    .small()
                                    .with_variant(ButtonVariant::Secondary)
                                    .disabled(busy)
                                    .label(t.common_cancel)
                                    .on_click(move |_, _, cx| {
                                        ov_cancel.update(cx, |o, cx| {
                                            o.close_repo_settings_dialog(cx)
                                        });
                                    }),
                            )
                            .child(
                                Button::new("repo-cfg-save")
                                    .small()
                                    .with_variant(ButtonVariant::Primary)
                                    .disabled(busy)
                                    .label(if dialog.is_saving {
                                        t.repo_cfg_saving
                                    } else {
                                        t.repo_cfg_save_btn
                                    })
                                    .on_click(move |_, _, cx| {
                                        submit_repo_settings_dialog(
                                            ov_save.clone(),
                                            repo_save.clone(),
                                            name_for_save.clone(),
                                            email_for_save.clone(),
                                            cx,
                                        );
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}
