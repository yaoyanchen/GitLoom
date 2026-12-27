use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::TabPosition;
use crate::git::types::MainViewMode;
use crate::state::app_state::AppState;
use crate::state::repo_state::{RepoState, StatusBannerKind};
use crate::ui::changes_view::render_changes_view;
use crate::ui::commit_graph::render_commit_graph;
use crate::ui::context_menu::{
    InputModalKind, UiOverlayState, render_confirm_modal_overlay, render_context_menu_overlay,
    render_input_modal_overlay, submit_input_modal,
};
use crate::ui::diff_view::render_diff_view;
use crate::ui::fetch_dialog::render_fetch_dialog_overlay;
use crate::ui::pull_dialog::{PullDialogState, render_pull_dialog_overlay};
use crate::ui::push_dialog::render_push_dialog_overlay;
use crate::ui::rebase_dialog::render_rebase_dialog_overlay;
use crate::ui::sidebar::render_sidebar;
use crate::ui::stash_view::{render_stash_dialog_overlay, render_stash_view, submit_stash_dialog};
use crate::ui::toolbar::{render_left_repo_tabs, render_toolbar, trigger_open_repo_dialog};

pub struct WorkspaceView {
    app_state: Entity<AppState>,
    overlay: Entity<UiOverlayState>,
    search_input: Entity<InputState>,
    branch_filter_input: Entity<InputState>,
    modal_input: Entity<InputState>,
    commit_subject_input: Entity<InputState>,
    commit_body_input: Entity<InputState>,
    rebase_msg_input: Entity<InputState>,
    stash_msg_input: Entity<InputState>,
    observed_repo: Option<Entity<RepoState>>,
    last_synced_repo_id: Option<EntityId>,
    _app_subscription: Subscription,
    _overlay_subscription: Subscription,
    _search_subscription: Subscription,
    _branch_filter_subscription: Subscription,
    _modal_input_subscription: Subscription,
    _rebase_msg_subscription: Subscription,
    _stash_msg_subscription: Subscription,
    _repo_subscription: Option<Subscription>,
}

impl WorkspaceView {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let overlay = cx.new(|_| UiOverlayState::default());
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索提交、作者、SHA..."));
        let branch_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("过滤分支..."));
        let modal_input = cx.new(|cx| InputState::new(window, cx).placeholder("请输入名称..."));
        let commit_subject_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("提交标题（必填）..."));
        let commit_body_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("详细描述（可选）..."));
        let rebase_msg_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入新的提交说明..."));
        let stash_msg_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("储藏备注（可选）..."));

        let app_sub = cx.observe(&app_state, |this, app_state, cx| {
            let active = app_state.read(cx).active_repo();
            this.sync_repo_observer(active, cx);
            cx.notify();
        });

        let overlay_sub = cx.observe(&overlay, |_, _, cx| cx.notify());

        let search_sub = cx.subscribe(&search_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                if let Some(repo) = this.app_state.read(cx).active_repo() {
                    repo.update(cx, |r, cx| r.set_search_query(query, cx));
                }
            }
        });

        let branch_sub = cx.subscribe(
            &branch_filter_input,
            |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.set_branch_filter(query, cx));
                    }
                }
            },
        );

        let modal_sub = cx.subscribe(&modal_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if let Some(repo) = this.app_state.read(cx).active_repo() {
                    submit_input_modal(&this.overlay, &repo, &input, cx);
                }
            }
        });

        let rebase_msg_sub = cx.subscribe(&rebase_msg_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let val = input.read(cx).value().to_string();
                this.overlay.update(cx, |o, cx| {
                    if let Some(dialog) = o.rebase.as_mut() {
                        dialog.set_selected_message(val);
                        cx.notify();
                    }
                });
            }
        });

        let stash_msg_sub = cx.subscribe(&stash_msg_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if let Some(repo) = this.app_state.read(cx).active_repo() {
                    submit_stash_dialog(&this.overlay, &repo, &input, cx);
                }
            }
        });

        let initial_repo = app_state.read(cx).active_repo();
        let mut view = Self {
            app_state,
            overlay,
            search_input,
            branch_filter_input,
            modal_input,
            commit_subject_input,
            commit_body_input,
            rebase_msg_input,
            stash_msg_input,
            observed_repo: None,
            last_synced_repo_id: None,
            _app_subscription: app_sub,
            _overlay_subscription: overlay_sub,
            _search_subscription: search_sub,
            _branch_filter_subscription: branch_sub,
            _modal_input_subscription: modal_sub,
            _rebase_msg_subscription: rebase_msg_sub,
            _stash_msg_subscription: stash_msg_sub,
            _repo_subscription: None,
        };
        view.sync_repo_observer(initial_repo, cx);
        view
    }

    fn sync_repo_observer(&mut self, active: Option<Entity<RepoState>>, cx: &mut Context<Self>) {
        let same = match (&self.observed_repo, &active) {
            (Some(a), Some(b)) => a.entity_id() == b.entity_id(),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self._repo_subscription = active
            .as_ref()
            .map(|repo| cx.observe(repo, |_, _, cx| cx.notify()));
        self.observed_repo = active;
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab_position = self.app_state.read(cx).tab_position;
        let active_repo = self.app_state.read(cx).active_repo();
        let current_repo_id = active_repo.as_ref().map(|r| r.entity_id());
        if current_repo_id != self.last_synced_repo_id {
            self.last_synced_repo_id = current_repo_id;
            let (sq, bf) = active_repo
                .as_ref()
                .map(|r| {
                    let st = r.read(cx);
                    (st.search_query.clone(), st.branch_filter.clone())
                })
                .unwrap_or_default();
            self.search_input.update(cx, |inp, cx| {
                inp.set_value(sq, window, cx);
            });
            self.branch_filter_input.update(cx, |inp, cx| {
                inp.set_value(bf, window, cx);
            });
        }

        let theme = cx.theme();
        let is_dark = theme.is_dark();
        let app_error = self.app_state.read(cx).last_error.clone();
        let repo_banner = active_repo
            .as_ref()
            .and_then(|r| r.read(cx).status_banner.clone());
        let is_rebasing = active_repo
            .as_ref()
            .is_some_and(|r| r.read(cx).is_rebasing);

        let app_for_empty = self.app_state.clone();
        let app_for_dismiss = self.app_state.clone();
        let repo_for_banner_dismiss = active_repo.clone();
        let repo_for_rebase_bar = active_repo.clone();
        let viewport = window.viewport_size();

        let context_menu_el = active_repo.as_ref().and_then(|repo| {
            render_context_menu_overlay(
                &self.overlay,
                &self.app_state,
                repo,
                &self.modal_input,
                &self.stash_msg_input,
                viewport,
                cx,
            )
        });
        let modal_el = active_repo.as_ref().and_then(|repo| {
            render_input_modal_overlay(&self.overlay, repo, &self.modal_input, cx)
        });
        let confirm_el = active_repo
            .as_ref()
            .and_then(|repo| render_confirm_modal_overlay(&self.overlay, repo, cx));
        let fetch_el = active_repo
            .as_ref()
            .and_then(|repo| render_fetch_dialog_overlay(&self.overlay, repo, cx));
        let pull_el = active_repo
            .as_ref()
            .and_then(|repo| render_pull_dialog_overlay(&self.overlay, repo, cx));
        let push_el = active_repo
            .as_ref()
            .and_then(|repo| render_push_dialog_overlay(&self.overlay, repo, cx));
        let rebase_el = active_repo.as_ref().and_then(|repo| {
            render_rebase_dialog_overlay(&self.overlay, repo, &self.rebase_msg_input, cx)
        });
        let stash_el = active_repo.as_ref().and_then(|repo| {
            render_stash_dialog_overlay(&self.overlay, repo, &self.stash_msg_input, cx)
        });

        let overlay_kb = self.overlay.clone();
        let repo_kb = active_repo.clone();
        let modal_input_kb = self.modal_input.clone();
        let search_input_kb = self.search_input.clone();
        let branch_input_kb = self.branch_filter_input.clone();
        let subj_input_kb = self.commit_subject_input.clone();
        let body_input_kb = self.commit_body_input.clone();
        let rebase_msg_input_kb = self.rebase_msg_input.clone();
        let stash_msg_input_kb = self.stash_msg_input.clone();

        v_flex()
            .id("tine-workspace")
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                let mods = event.keystroke.modifiers;
                if key == "escape" {
                    if overlay_kb.read(cx).has_any_open() {
                        overlay_kb.update(cx, |o, cx| o.close_all(cx));
                    }
                    return;
                }
                if overlay_kb.read(cx).has_any_open() {
                    return;
                }
                let Some(repo) = &repo_kb else {
                    return;
                };
                let ctrl = mods.control || mods.platform;
                if key == "f5" || (ctrl && !mods.shift && key.eq_ignore_ascii_case("r")) {
                    repo.update(cx, |r, cx| {
                        r.show_feedback(StatusBannerKind::Info, "正在刷新仓库状态...", cx);
                        r.reload(cx);
                    });
                    return;
                }
                if ctrl && mods.shift && key.eq_ignore_ascii_case("b") {
                    let cur = repo
                        .read(cx)
                        .current_branch_name()
                        .unwrap_or("HEAD")
                        .to_string();
                    overlay_kb.update(cx, |o, cx| {
                        o.open_modal(
                            InputModalKind::NewBranch {
                                start_point: None,
                                base_label: format!("基于当前分支 {cur} 创建新分支"),
                            },
                            "",
                            &modal_input_kb,
                            window,
                            cx,
                        );
                    });
                    return;
                }
                if ctrl && mods.shift && key.eq_ignore_ascii_case("g") {
                    let cur = repo
                        .read(cx)
                        .current_branch_name()
                        .unwrap_or("HEAD")
                        .to_string();
                    overlay_kb.update(cx, |o, cx| {
                        o.open_modal(
                            InputModalKind::NewTag {
                                target: None,
                                base_label: format!("在当前分支 {cur} 最新提交上创建标签"),
                            },
                            "",
                            &modal_input_kb,
                            window,
                            cx,
                        );
                    });
                    return;
                }
                if ctrl && mods.shift && key.eq_ignore_ascii_case("l") {
                    let (branches, remotes) = {
                        let r = repo.read(cx);
                        (r.branches.clone(), r.remotes.clone())
                    };
                    overlay_kb.update(cx, |o, cx| {
                        o.open_pull_dialog(PullDialogState::new(branches, remotes, None, None), cx);
                    });
                    return;
                }
                let any_input_focused = search_input_kb.read(cx).focus_handle(cx).is_focused(window)
                    || branch_input_kb.read(cx).focus_handle(cx).is_focused(window)
                    || subj_input_kb.read(cx).focus_handle(cx).is_focused(window)
                    || body_input_kb.read(cx).focus_handle(cx).is_focused(window)
                    || modal_input_kb.read(cx).focus_handle(cx).is_focused(window)
                    || rebase_msg_input_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || stash_msg_input_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window);
                if !any_input_focused && repo.read(cx).active_view == MainViewMode::History {
                    if key == "up" {
                        repo.update(cx, |r, cx| r.step_selected_commit(-1, cx));
                    } else if key == "down" {
                        repo.update(cx, |r, cx| r.step_selected_commit(1, cx));
                    }
                }
            })
            .child(render_toolbar(
                &self.app_state,
                &self.search_input,
                &self.overlay,
                &self.modal_input,
                &self.stash_msg_input,
                cx,
            ))
            .when_some(app_error, |el, err| {
                el.child(
                    h_flex()
                        .w_full()
                        .px(px(12.0))
                        .py(px(6.0))
                        .bg(rgba(0x991B1B33))
                        .border_b_1()
                        .border_color(rgba(0xEF444488))
                        .items_center()
                        .justify_between()
                        .text_size(px(12.5))
                        .text_color(rgb(0xEF4444))
                        .child(err)
                        .child(
                            div()
                                .id("dismiss-app-error")
                                .px(px(6.0))
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    app_for_dismiss.update(cx, |s, cx| s.clear_error(cx));
                                })
                                .child("×"),
                        ),
                )
            })
            .when_some(repo_banner, |el, banner| {
                let (bg, border, fg) = match banner.kind {
                    StatusBannerKind::Info => {
                        if is_dark {
                            (rgba(0x1E3A8A55), rgba(0x3B82F688), rgb(0x93C5FD))
                        } else {
                            (rgba(0xDBEAFEFF), rgba(0x93C5FDFF), rgb(0x1D4ED8))
                        }
                    }
                    StatusBannerKind::Success => {
                        if is_dark {
                            (rgba(0x14532D55), rgba(0x22C55E88), rgb(0x86EFAC))
                        } else {
                            (rgba(0xDCFCE7FF), rgba(0x86EFACFF), rgb(0x15803D))
                        }
                    }
                    StatusBannerKind::Error => {
                        if is_dark {
                            (rgba(0x7F1D1D55), rgba(0xEF444488), rgb(0xFCA5A5))
                        } else {
                            (rgba(0xFEE2E2FF), rgba(0xFCA5A5FF), rgb(0xB91C1C))
                        }
                    }
                };
                el.child(
                    h_flex()
                        .w_full()
                        .px(px(12.0))
                        .py(px(6.0))
                        .bg(bg)
                        .border_b_1()
                        .border_color(border)
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .text_size(px(12.5))
                        .text_color(fg)
                        .child(div().flex_1().min_w_0().truncate().child(banner.text))
                        .child(
                            div()
                                .id("dismiss-repo-banner")
                                .px(px(6.0))
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    if let Some(repo) = &repo_for_banner_dismiss {
                                        repo.update(cx, |r, cx| r.clear_banner(cx));
                                    }
                                })
                                .child("×"),
                        ),
                )
            })
            .when(is_rebasing, |el| {
                let (bg, border, fg) = if is_dark {
                    (rgba(0x78350F66), rgba(0xF59E0B99), rgb(0xFCD34D))
                } else {
                    (rgba(0xFEF3C7FF), rgba(0xF59E0BFF), rgb(0x92400E))
                };
                let r_cont = repo_for_rebase_bar.clone();
                let r_skip = repo_for_rebase_bar.clone();
                let r_abort = repo_for_rebase_bar.clone();
                el.child(
                    h_flex()
                        .w_full()
                        .px(px(12.0))
                        .py(px(6.0))
                        .bg(bg)
                        .border_b_1()
                        .border_color(border)
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .text_size(px(12.5))
                        .text_color(fg)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child("正在进行变基 (Rebase in progress)：解决冲突并暂存后可点击「继续变基」"),
                        )
                        .child(
                            h_flex()
                                .gap(px(6.0))
                                .flex_none()
                                .child(
                                    Button::new("rebase-bar-continue")
                                        .primary()
                                        .xsmall()
                                        .label("继续变基")
                                        .on_click(move |_, _, cx| {
                                            if let Some(repo) = &r_cont {
                                                repo.update(cx, |r, cx| {
                                                    r.run_rebase_continue(cx);
                                                });
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("rebase-bar-skip")
                                        .outline()
                                        .xsmall()
                                        .label("跳过提交")
                                        .on_click(move |_, _, cx| {
                                            if let Some(repo) = &r_skip {
                                                repo.update(cx, |r, cx| {
                                                    r.run_rebase_skip(cx);
                                                });
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("rebase-bar-abort")
                                        .danger()
                                        .xsmall()
                                        .label("中止变基")
                                        .on_click(move |_, _, cx| {
                                            if let Some(repo) = &r_abort {
                                                repo.update(cx, |r, cx| {
                                                    r.run_rebase_abort(cx);
                                                });
                                            }
                                        }),
                                ),
                        ),
                )
            })
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .when(tab_position == TabPosition::Left, |el| {
                        el.child(render_left_repo_tabs(&self.app_state, cx))
                    })
                    .child(div().flex_1().h_full().min_w_0().child(match active_repo {
                        Some(repo) => {
                            let active_view = repo.read(cx).active_view;
                            let right_pane: AnyElement = match active_view {
                                MainViewMode::History => v_resizable("tine-history-split")
                                    .child(
                                        resizable_panel()
                                            .size(px(360.0))
                                            .size_range(px(160.0)..px(900.0))
                                            .child(render_commit_graph(&repo, &self.overlay, cx)),
                                    )
                                    .child(
                                        resizable_panel()
                                            .size_range(px(200.0)..px(900.0))
                                            .child(render_diff_view(&repo, cx)),
                                    )
                                    .into_any_element(),
                                MainViewMode::Changes => render_changes_view(
                                    &repo,
                                    &self.overlay,
                                    &self.commit_subject_input,
                                    &self.commit_body_input,
                                    cx,
                                )
                                .into_any_element(),
                                MainViewMode::Stash => {
                                    render_stash_view(&repo, &self.overlay, cx).into_any_element()
                                }
                            };

                            h_resizable("tine-main-split")
                                .child(
                                    resizable_panel()
                                        .size(px(230.0))
                                        .size_range(px(180.0)..px(420.0))
                                        .child(render_sidebar(
                                            &self.app_state,
                                            &repo,
                                            &self.branch_filter_input,
                                            &self.overlay,
                                            cx,
                                        )),
                                )
                                .child(resizable_panel().child(right_pane))
                                .into_any_element()
                        }
                        None => v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_base()
                                    .text_color(theme.foreground)
                                    .child("欢迎使用 Tine"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child("选择一个本地 Git 仓库目录即可查看多分支提交历史与 Diff"),
                            )
                            .child(
                                Button::new("welcome-open-repo")
                                    .primary()
                                    .small()
                                    .label("+ 打开本地 Git 仓库")
                                    .on_click(move |_, _, cx| {
                                        trigger_open_repo_dialog(app_for_empty.clone(), cx);
                                    }),
                            )
                            .into_any_element(),
                    })),
            )
            .when_some(context_menu_el, |root, menu| root.child(menu))
            .when_some(modal_el, |root, modal| root.child(modal))
            .when_some(confirm_el, |root, confirm| root.child(confirm))
            .when_some(fetch_el, |root, fetch| root.child(fetch))
            .when_some(pull_el, |root, pull| root.child(pull))
            .when_some(push_el, |root, push| root.child(push))
            .when_some(rebase_el, |root, rebase| root.child(rebase))
            .when_some(stash_el, |root, stash| root.child(stash))
    }
}
