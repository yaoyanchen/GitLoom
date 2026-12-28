use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::input::Copy as BaseCopy;
use gpui_kit::base::{SelectableText, TextSelection};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::TabPosition;
use crate::git::cli::git_activity_log_counts;
use crate::git::types::{FileInspectorMode, MainViewMode, RepoOperationState};
use crate::i18n::{fmt1, fmt2, fmt3, s};
use crate::state::app_state::AppState;
use crate::state::repo_state::{
    EscapeMultiSelectionTarget, RepoState, StatusBannerKind, escape_multi_selection_target,
};
use crate::ui::activity_log::render_activity_log_drawer;
use crate::ui::branch_switcher::{
    build_branch_switcher_items, execute_branch_switch, filter_branch_switcher_items,
    render_branch_switcher_overlay,
};
use crate::ui::changes_view::{render_changes_view, submit_commit_from_inputs};
use crate::ui::clone_dialog::{render_clone_dialog_overlay, submit_clone_dialog};
use crate::ui::command_palette::{
    build_palette_items, execute_palette_action, filter_palette_items,
    render_command_palette_overlay,
};
use crate::ui::commit_graph::render_commit_graph;
use crate::ui::compare_view::render_compare_view;
use crate::ui::context_menu::{
    ConfirmModalKind, InputModalKind, UiOverlayState, render_confirm_modal_overlay,
    render_context_menu_overlay, render_input_modal_overlay, submit_input_modal,
};
use crate::ui::diff_view::render_diff_view;
use crate::ui::fetch_dialog::{FetchDialogState, render_fetch_dialog_overlay};
use crate::ui::file_inspector::render_file_inspector_view;
use crate::ui::insights_view::render_insights_view;
use crate::ui::merge_editor::{open_merge_conflict_editor, render_merge_editor_overlay};
use crate::ui::patch_dialog::render_patch_dialog_overlay;
use crate::ui::pull_dialog::{PullDialogState, render_pull_dialog_overlay};
use crate::ui::push_dialog::{PushDialogState, render_push_dialog_overlay};
use crate::ui::rebase_dialog::render_rebase_dialog_overlay;
use crate::ui::reflog_view::render_reflog_view;
use crate::ui::remote_dialog::{render_remote_dialog_overlay, submit_remote_dialog};
use crate::ui::repo_settings_dialog::render_repo_settings_dialog_overlay;
use crate::ui::settings_dialog::render_settings_dialog_overlay;
use crate::ui::shortcuts_dialog::render_shortcuts_dialog_overlay;
use crate::ui::sidebar::render_sidebar;
use crate::ui::stash_view::{render_stash_dialog_overlay, render_stash_view, submit_stash_dialog};
use crate::ui::toolbar::{
    render_left_repo_tabs, render_toolbar, trigger_init_repo_dialog, trigger_open_repo_dialog,
};
use crate::ui::worktree_dialog::{
    WorktreeCreateMode, render_worktree_dialog_overlay, submit_worktree_dialog,
};

pub struct WorkspaceView {
    app_state: Entity<AppState>,
    overlay: Entity<UiOverlayState>,
    search_input: Entity<InputState>,
    search_author_input: Entity<InputState>,
    search_path_input: Entity<InputState>,
    search_code_input: Entity<InputState>,
    branch_filter_input: Entity<InputState>,
    changes_filter_input: Entity<InputState>,
    diff_search_input: Entity<InputState>,
    blame_search_input: Entity<InputState>,
    modal_input: Entity<InputState>,
    commit_subject_input: Entity<InputState>,
    commit_body_input: Entity<EditorState>,
    rebase_msg_input: Entity<InputState>,
    stash_msg_input: Entity<InputState>,
    remote_name_input: Entity<InputState>,
    remote_url_input: Entity<InputState>,
    clone_url_input: Entity<InputState>,
    clone_name_input: Entity<InputState>,
    worktree_branch_input: Entity<InputState>,
    worktree_base_input: Entity<InputState>,
    worktree_folder_input: Entity<InputState>,
    palette_input: Entity<InputState>,
    branch_switcher_input: Entity<InputState>,
    shortcuts_search_input: Entity<InputState>,
    repo_cfg_name_input: Entity<InputState>,
    repo_cfg_email_input: Entity<InputState>,
    workspace_focus_handle: FocusHandle,
    merge_result_editor: Entity<EditorState>,
    observed_repo: Option<Entity<RepoState>>,
    last_synced_repo_id: Option<EntityId>,
    placeholder_lang: crate::i18n::Language,
    _app_subscription: Subscription,
    _overlay_subscription: Subscription,
    _window_activation_subscription: Subscription,
    _window_appearance_subscription: Subscription,
    _search_subscription: Subscription,
    _search_author_subscription: Subscription,
    _search_path_subscription: Subscription,
    _search_code_subscription: Subscription,
    _branch_filter_subscription: Subscription,
    _changes_filter_subscription: Subscription,
    _diff_search_subscription: Subscription,
    _blame_search_subscription: Subscription,
    _commit_subject_subscription: Subscription,
    _commit_body_subscription: Subscription,
    _modal_input_subscription: Subscription,
    _rebase_msg_subscription: Subscription,
    _stash_msg_subscription: Subscription,
    _remote_name_subscription: Subscription,
    _remote_url_subscription: Subscription,
    _clone_url_subscription: Subscription,
    _clone_name_subscription: Subscription,
    _worktree_branch_subscription: Subscription,
    _worktree_base_subscription: Subscription,
    _worktree_folder_subscription: Subscription,
    _palette_input_subscription: Subscription,
    _branch_switcher_subscription: Subscription,
    _shortcuts_search_subscription: Subscription,
    _merge_result_subscription: Subscription,
    _repo_subscription: Option<Subscription>,
}

impl WorkspaceView {
    /// 按当前激活语言同步所有输入框占位文案（语言热切换后立即生效，无需重启）
    fn sync_input_placeholders(&mut self, window: &mut Window, cx: &mut App) {
        let values = workspace_placeholder_values(crate::i18n::s());
        let inputs = [
            &self.search_input,
            &self.search_author_input,
            &self.search_path_input,
            &self.search_code_input,
            &self.branch_filter_input,
            &self.changes_filter_input,
            &self.diff_search_input,
            &self.blame_search_input,
            &self.modal_input,
            &self.commit_subject_input,
            &self.rebase_msg_input,
            &self.stash_msg_input,
            &self.remote_name_input,
            &self.remote_url_input,
            &self.clone_url_input,
            &self.clone_name_input,
            &self.worktree_branch_input,
            &self.worktree_base_input,
            &self.worktree_folder_input,
            &self.palette_input,
            &self.branch_switcher_input,
            &self.shortcuts_search_input,
        ];
        for (input, text) in inputs.into_iter().zip(values) {
            apply_input_placeholder(input, text, window, cx);
        }
    }

    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let overlay = cx.new(|_| UiOverlayState::default());
        let tr = s();
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_search_commits));
        let search_author_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_filter_author));
        let search_path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_filter_path));
        let search_code_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_search_code));
        let branch_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_filter_branches));
        let changes_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_filter_files));
        let diff_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_find_in_diff));
        let blame_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_blame_search));
        let modal_input = cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_enter_name));
        let commit_subject_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_commit_summary));
        let commit_body_input = cx.new(|cx| EditorState::new(window, cx));
        let rebase_msg_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_rebase_msg));
        let stash_msg_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_stash_msg));
        let remote_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_remote_name));
        let remote_url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_remote_url));
        let clone_url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_clone_url));
        let clone_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_clone_name));
        let worktree_branch_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_worktree_branch));
        let worktree_base_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_worktree_base));
        let worktree_folder_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_worktree_folder));
        let palette_input = cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_palette));
        let branch_switcher_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_branch_switcher));
        let shortcuts_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr.ph_shortcuts_search));
        let repo_cfg_name_input = cx.new(|cx| InputState::new(window, cx));
        let repo_cfg_email_input = cx.new(|cx| InputState::new(window, cx));
        let workspace_focus_handle = cx.focus_handle();
        let merge_result_editor = cx.new(|cx| EditorState::new(window, cx));

        let app_sub = cx.observe_in(&app_state, window, |this, app_state, window, cx| {
            let active = app_state.read(cx).active_repo();
            this.sync_repo_observer(active, cx);
            let cur_lang = crate::i18n::current_language();
            if this.placeholder_lang != cur_lang {
                this.placeholder_lang = cur_lang;
                this.sync_input_placeholders(window, cx);
            }
            cx.notify();
        });

        let overlay_sub = cx.observe(&overlay, |_, _, cx| cx.notify());

        // 窗口重新获得焦点时若距上次刷新超过 3 秒则静默重载当前仓库（不触发网络 fetch），并同步系统深浅主题
        let window_activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.app_state.update(cx, |s, cx| s.refresh_system_language(cx));
                let theme_mode = this.app_state.read(cx).theme;
                if theme_mode == crate::config::AppThemeMode::System
                    && cx.theme().is_dark()
                        != crate::ui::win_theme::resolve_theme_is_dark(theme_mode)
                {
                    crate::ui::toolbar::apply_tine_theme(theme_mode, Some(window), cx);
                }
                if let Some(repo) = this.app_state.read(cx).active_repo() {
                    repo.update(cx, |r, cx| r.reload_if_stale(Duration::from_secs(3), cx));
                }
            }
        });

        // 监听 Windows 系统深浅外观变更，在「跟随系统」模式下实时热切换主题与原生标题栏
        let window_appearance_sub = cx.observe_window_appearance(window, |this, window, cx| {
            let theme_mode = this.app_state.read(cx).theme;
            if theme_mode == crate::config::AppThemeMode::System {
                crate::ui::toolbar::apply_tine_theme(theme_mode, Some(window), cx);
                cx.notify();
            }
        });

        let search_sub = cx.subscribe(&search_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                if let Some(repo) = this.app_state.read(cx).active_repo() {
                    repo.update(cx, |r, cx| r.set_search_query(query, cx));
                }
            }
        });

        let search_author_sub = cx.subscribe(
            &search_author_input,
            |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = input.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.set_search_author_filter(val, cx));
                    }
                }
            },
        );

        let search_path_sub = cx.subscribe(
            &search_path_input,
            |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = input.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.set_search_path_filter(val, cx));
                    }
                }
            },
        );

        let search_code_sub = cx.subscribe(
            &search_code_input,
            |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = input.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.set_search_code_filter(val, cx));
                    }
                }
            },
        );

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

        let changes_filter_sub = cx.subscribe(
            &changes_filter_input,
            |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.set_changes_filter(query, cx));
                    }
                }
            },
        );

        let diff_search_sub = cx.subscribe(
            &diff_search_input,
            |this, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.set_diff_search_query(query, cx));
                    }
                }
                InputEvent::PressEnter { shift, .. } => {
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.step_diff_search_match(!shift, cx));
                    }
                }
                _ => {}
            },
        );

        let blame_search_sub = cx.subscribe(
            &blame_search_input,
            |this, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.set_blame_search_query(query, cx));
                    }
                }
                InputEvent::PressEnter { shift, .. } => {
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, cx| r.step_blame_search_match(!shift, cx));
                    }
                }
                _ => {}
            },
        );

        let commit_subject_sub = cx.subscribe(
            &commit_subject_input,
            |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = input.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, _| r.set_commit_draft_subject(val));
                    }
                    cx.notify();
                }
            },
        );

        let commit_body_sub = cx.subscribe(
            &commit_body_input,
            |this, editor, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = editor.read(cx).value().to_string();
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        repo.update(cx, |r, _| r.set_commit_draft_body(val));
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

        let remote_name_sub = cx.subscribe(
            &remote_name_input,
            |this, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let val = input.read(cx).value().to_string();
                    this.overlay.update(cx, |o, cx| {
                        if let Some(dialog) = o.remote.as_mut() {
                            dialog.set_name(val);
                            cx.notify();
                        }
                    });
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        submit_remote_dialog(&this.overlay, &repo, cx);
                    }
                }
                _ => {}
            },
        );

        let remote_url_sub = cx.subscribe(
            &remote_url_input,
            |this, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let val = input.read(cx).value().to_string();
                    this.overlay.update(cx, |o, cx| {
                        if let Some(dialog) = o.remote.as_mut() {
                            dialog.set_url(val);
                            cx.notify();
                        }
                    });
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        submit_remote_dialog(&this.overlay, &repo, cx);
                    }
                }
                _ => {}
            },
        );

        let merge_result_sub = cx.subscribe(
            &merge_result_editor,
            |this, editor, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = editor.read(cx).value().to_string();
                    this.overlay.update(cx, |o, cx| {
                        if let Some(m) = o.merge_editor.as_mut() {
                            m.on_editor_text_changed(val);
                            cx.notify();
                        }
                    });
                }
            },
        );

        let clone_url_sub = cx.subscribe(&clone_url_input, |this, _, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    submit_clone_dialog(
                        &this.overlay,
                        &this.app_state,
                        &this.clone_url_input,
                        &this.clone_name_input,
                        cx,
                    );
                }
                _ => {}
            }
        });

        let clone_name_sub = cx.subscribe(&clone_name_input, |this, _, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    submit_clone_dialog(
                        &this.overlay,
                        &this.app_state,
                        &this.clone_url_input,
                        &this.clone_name_input,
                        cx,
                    );
                }
                _ => {}
            }
        });

        let worktree_branch_sub = cx.subscribe(&worktree_branch_input, |this, _, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        submit_worktree_dialog(
                            &this.overlay,
                            &this.app_state,
                            &repo,
                            &this.worktree_branch_input,
                            &this.worktree_base_input,
                            &this.worktree_folder_input,
                            cx,
                        );
                    }
                }
                _ => {}
            }
        });

        let worktree_base_sub = cx.subscribe(&worktree_base_input, |this, _, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        submit_worktree_dialog(
                            &this.overlay,
                            &this.app_state,
                            &repo,
                            &this.worktree_branch_input,
                            &this.worktree_base_input,
                            &this.worktree_folder_input,
                            cx,
                        );
                    }
                }
                _ => {}
            }
        });

        let worktree_folder_sub = cx.subscribe(&worktree_folder_input, |this, _, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    if let Some(repo) = this.app_state.read(cx).active_repo() {
                        submit_worktree_dialog(
                            &this.overlay,
                            &this.app_state,
                            &repo,
                            &this.worktree_branch_input,
                            &this.worktree_base_input,
                            &this.worktree_folder_input,
                            cx,
                        );
                    }
                }
                _ => {}
            }
        });

        let shortcuts_search_sub = cx.subscribe(
            &shortcuts_search_input,
            |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let q = input.read(cx).value().to_string();
                    this.overlay.update(cx, |o, cx| o.set_shortcuts_query(q, cx));
                }
            },
        );

        let palette_sub = cx.subscribe_in(
            &palette_input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let q = input.read(cx).value().to_string();
                    this.overlay.update(cx, |o, cx| {
                        if let Some(p) = o.command_palette.as_mut() {
                            p.query = q;
                            p.selected_index = 0;
                            cx.notify();
                        }
                    });
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(palette_state) = this.overlay.read(cx).command_palette.clone() {
                        let all_items = build_palette_items(&this.app_state, cx);
                        let recent_ids = this.app_state.read(cx).recent_palette_commands.clone();
                        let filtered = filter_palette_items(all_items, &palette_state.query, &recent_ids);
                        if !filtered.is_empty() {
                            let idx = palette_state.selected_index.min(filtered.len() - 1);
                            let action = filtered[idx].action.clone();
                            execute_palette_action(
                                action,
                                &this.app_state,
                                &this.overlay,
                                &this.modal_input,
                                &this.stash_msg_input,
                                &this.clone_url_input,
                                &this.clone_name_input,
                                &this.branch_switcher_input,
                                window,
                                cx,
                            );
                        }
                    }
                }
                _ => {}
            },
        );

        let branch_switcher_sub = cx.subscribe(
            &branch_switcher_input,
            |this, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let q = input.read(cx).value().to_string();
                    this.overlay.update(cx, |o, cx| {
                        if let Some(bs) = o.branch_switcher.as_mut() {
                            bs.query = q;
                            // 选中项归 0 的同时把列表滚回顶部，避免高亮落在滚动区域之外
                            bs.move_selection(0);
                            cx.notify();
                        }
                    });
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(bs_state) = this.overlay.read(cx).branch_switcher.clone() {
                        if let Some(repo) = this.app_state.read(cx).active_repo() {
                            let all = build_branch_switcher_items(&repo, cx);
                            let filtered = filter_branch_switcher_items(all, &bs_state.query);
                            if !filtered.is_empty() {
                                let idx = bs_state.selected_index.min(filtered.len() - 1);
                                execute_branch_switch(&filtered[idx], &this.overlay, &repo, cx);
                            }
                        }
                    }
                }
                _ => {}
            },
        );

        let initial_repo = app_state.read(cx).active_repo();
        let mut view = Self {
            app_state,
            overlay,
            search_input,
            search_author_input,
            search_path_input,
            search_code_input,
            branch_filter_input,
            changes_filter_input,
            diff_search_input,
            blame_search_input,
            modal_input,
            commit_subject_input,
            commit_body_input,
            rebase_msg_input,
            stash_msg_input,
            remote_name_input,
            remote_url_input,
            clone_url_input,
            clone_name_input,
            worktree_branch_input,
            worktree_base_input,
            worktree_folder_input,
            palette_input,
            branch_switcher_input,
            shortcuts_search_input,
            repo_cfg_name_input,
            repo_cfg_email_input,
            workspace_focus_handle,
            merge_result_editor,
            observed_repo: None,
            last_synced_repo_id: None,
            placeholder_lang: crate::i18n::current_language(),
            _app_subscription: app_sub,
            _overlay_subscription: overlay_sub,
            _window_activation_subscription: window_activation_sub,
            _window_appearance_subscription: window_appearance_sub,
            _search_subscription: search_sub,
            _search_author_subscription: search_author_sub,
            _search_path_subscription: search_path_sub,
            _search_code_subscription: search_code_sub,
            _branch_filter_subscription: branch_sub,
            _changes_filter_subscription: changes_filter_sub,
            _diff_search_subscription: diff_search_sub,
            _blame_search_subscription: blame_search_sub,
            _commit_subject_subscription: commit_subject_sub,
            _commit_body_subscription: commit_body_sub,
            _modal_input_subscription: modal_sub,
            _rebase_msg_subscription: rebase_msg_sub,
            _stash_msg_subscription: stash_msg_sub,
            _remote_name_subscription: remote_name_sub,
            _remote_url_subscription: remote_url_sub,
            _clone_url_subscription: clone_url_sub,
            _clone_name_subscription: clone_name_sub,
            _worktree_branch_subscription: worktree_branch_sub,
            _worktree_base_subscription: worktree_base_sub,
            _worktree_folder_subscription: worktree_folder_sub,
            _palette_input_subscription: palette_sub,
            _branch_switcher_subscription: branch_switcher_sub,
            _shortcuts_search_subscription: shortcuts_search_sub,
            _merge_result_subscription: merge_result_sub,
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
        // 搜索框为条件渲染：隐藏后若焦点仍停留在其输入框上，会吞掉 Esc 并禁用方向键快捷键，需归还工作区
        let (commit_search_visible, adv_search_visible) = active_repo
            .as_ref()
            .map(|r| {
                let st = r.read(cx);
                let in_history = st.active_view == MainViewMode::History;
                (
                    in_history && st.commit_search_open,
                    in_history && st.search_advanced_open,
                )
            })
            .unwrap_or((false, false));
        if !commit_search_visible
            && self.search_input.read(cx).focus_handle(cx).is_focused(window)
        {
            self.workspace_focus_handle.focus(window, cx);
        }
        let adv_search_focused = [
            &self.search_author_input,
            &self.search_path_input,
            &self.search_code_input,
        ]
        .iter()
        .any(|inp| inp.read(cx).focus_handle(cx).is_focused(window));
        if !adv_search_visible && adv_search_focused {
            self.workspace_focus_handle.focus(window, cx);
        }
        if current_repo_id != self.last_synced_repo_id {
            self.last_synced_repo_id = current_repo_id;
            let (sq, bf, cf, ds, sa, sp, sc, draft_subj, draft_body) = active_repo
                .as_ref()
                .map(|r| {
                    let st = r.read(cx);
                    (
                        st.search_query.clone(),
                        st.branch_filter.clone(),
                        st.changes_filter.clone(),
                        st.diff_search_query.clone(),
                        st.search_author_filter.clone(),
                        st.search_path_filter.clone(),
                        st.search_code_filter.clone(),
                        st.commit_draft_subject.clone(),
                        st.commit_draft_body.clone(),
                    )
                })
                .unwrap_or_default();
            self.search_input.update(cx, |inp, cx| {
                inp.set_value(sq, window, cx);
            });
            self.branch_filter_input.update(cx, |inp, cx| {
                inp.set_value(bf, window, cx);
            });
            self.changes_filter_input.update(cx, |inp, cx| {
                inp.set_value(cf, window, cx);
            });
            self.diff_search_input.update(cx, |inp, cx| {
                inp.set_value(ds, window, cx);
            });
            let bs_q = active_repo
                .as_ref()
                .map(|r| r.read(cx).blame_search_query.clone())
                .unwrap_or_default();
            self.blame_search_input.update(cx, |inp, cx| {
                inp.set_value(bs_q, window, cx);
            });
            self.search_author_input.update(cx, |inp, cx| {
                inp.set_value(sa, window, cx);
            });
            self.search_path_input.update(cx, |inp, cx| {
                inp.set_value(sp, window, cx);
            });
            self.search_code_input.update(cx, |inp, cx| {
                inp.set_value(sc, window, cx);
            });
            self.commit_subject_input.update(cx, |inp, cx| {
                inp.set_value(draft_subj, window, cx);
            });
            self.commit_body_input.update(cx, |ed, cx| {
                ed.set_value(draft_body, window, cx);
            });
        }

        // 代码侧修改搜索筛选（如仓库统计跳转）后，同步到所有相关搜索输入框
        if let Some(repo) = &active_repo {
            let pending_filters = repo.read(cx).pending_sync_search_filters.clone();
            if let Some(vals) = pending_filters {
                repo.update(cx, |r, _| r.pending_sync_search_filters = None);
                for (input, value) in [
                    (&self.search_input, vals.query),
                    (&self.search_author_input, vals.author),
                    (&self.search_path_input, vals.path),
                    (&self.search_code_input, vals.code),
                ] {
                    input.update(cx, |inp, cx| {
                        if inp.value() != value {
                            inp.set_value(value, window, cx);
                        }
                    });
                }
            }
        }

        // 提交成功后仅清空仍与本次提交快照一致的输入框，避免吞掉用户新输入的下一笔提交信息
        if let Some(repo) = &active_repo {
            let clear_snapshot = repo.read(cx).pending_clear_commit_snapshot.clone();
            if let Some((submitted_subj, submitted_body)) = clear_snapshot {
                repo.update(cx, |r, _| r.pending_clear_commit_snapshot = None);
                let cur_subj = self.commit_subject_input.read(cx).value().to_string();
                let cur_body = self.commit_body_input.read(cx).value().to_string();
                let (clear_subj, clear_body) = crate::state::repo_state::should_clear_commit_draft(
                    &cur_subj,
                    &cur_body,
                    &submitted_subj,
                    &submitted_body,
                );
                if clear_subj {
                    self.commit_subject_input.update(cx, |inp, cx| {
                        inp.set_value(String::new(), window, cx);
                    });
                }
                if clear_body {
                    self.commit_body_input.update(cx, |ed, cx| {
                        ed.set_value(String::new(), window, cx);
                    });
                }
            }
            // 若删除未合并分支失败，且当前没有其他业务弹窗打开时，自动弹出「强制删除 (-D)」二次确认弹窗
            if !self.overlay.read(cx).has_blocking_modal() {
                let pending_force_del = repo.read(cx).pending_force_delete_branch.clone();
                if let Some(branch_name) = pending_force_del {
                    repo.update(cx, |r, _| r.pending_force_delete_branch = None);
                    self.overlay.update(cx, |o, cx| {
                        o.open_confirm(
                            ConfirmModalKind::ForceDeleteBranch { branch_name },
                            cx,
                        );
                    });
                }
            }
        }

        // 将三方合并编辑器待同步的文本写入底部代码编辑器
        let pending_merge_text = self
            .overlay
            .read(cx)
            .merge_editor
            .as_ref()
            .and_then(|m| m.pending_editor_sync.clone());
        if let Some(text) = pending_merge_text {
            self.overlay.update(cx, |o, _| {
                if let Some(m) = o.merge_editor.as_mut() {
                    m.pending_editor_sync = None;
                    m.suppress_next_change = true;
                }
            });
            self.merge_result_editor.update(cx, |ed, cx| {
                ed.set_value(text, window, cx);
            });
        }

        if self.overlay.read(cx).shortcuts_needs_focus {
            self.overlay.update(cx, |o, _| o.shortcuts_needs_focus = false);
            self.shortcuts_search_input.update(cx, |inp, cx| {
                inp.set_value(String::new(), window, cx);
                inp.focus_handle(cx).focus(window, cx);
            });
        }
        if self.overlay.read(cx).shortcuts_needs_blur {
            self.overlay.update(cx, |o, _| o.shortcuts_needs_blur = false);
            if self
                .shortcuts_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            {
                self.workspace_focus_handle.focus(window, cx);
            }
        }
        if let Some((fill_name, fill_email)) = self
            .overlay
            .read(cx)
            .repo_settings_dialog
            .as_ref()
            .and_then(|d| d.pending_input_fill.clone())
        {
            self.overlay.update(cx, |o, _| {
                if let Some(d) = o.repo_settings_dialog.as_mut() {
                    d.pending_input_fill = None;
                }
            });
            self.repo_cfg_name_input.update(cx, |inp, cx| {
                inp.set_value(fill_name, window, cx);
            });
            self.repo_cfg_email_input.update(cx, |inp, cx| {
                inp.set_value(fill_email, window, cx);
            });
        }

        let viewport = window.viewport_size();
        let (win_x, win_y, win_w, win_h, win_max) = match window.window_bounds() {
            WindowBounds::Windowed(b) => (
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height),
                false,
            ),
            WindowBounds::Maximized(b) => (
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height),
                true,
            ),
            WindowBounds::Fullscreen(b) => (
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height),
                true,
            ),
        };
        self.app_state
            .update(cx, |s, _| s.update_window_placement(win_x, win_y, win_w, win_h, win_max));

        let theme = cx.theme();
        let is_dark = theme.is_dark();
        let app_error = self.app_state.read(cx).last_error.clone();
        let repo_banner = active_repo
            .as_ref()
            .and_then(|r| r.read(cx).status_banner.clone());
        let (repo_operation, conflict_count, first_conflict_path) = active_repo
            .as_ref()
            .map(|r| {
                let st = r.read(cx);
                (
                    st.repo_operation,
                    st.working_tree.conflicted.len(),
                    st.working_tree
                        .conflicted
                        .first()
                        .map(|f| f.path.clone()),
                )
            })
            .unwrap_or((RepoOperationState::None, 0, None));
        let show_operation_bar = repo_operation != RepoOperationState::None || conflict_count > 0;

        let app_for_empty = self.app_state.clone();
        let app_for_dismiss = self.app_state.clone();
        let repo_for_banner_dismiss = active_repo.clone();
        let repo_for_op_bar = active_repo.clone();
        let overlay_for_op_bar = self.overlay.clone();

        let context_menu_el = active_repo.as_ref().and_then(|repo| {
            render_context_menu_overlay(
                &self.overlay,
                &self.app_state,
                repo,
                &self.modal_input,
                &self.stash_msg_input,
                &self.remote_name_input,
                &self.remote_url_input,
                &self.worktree_branch_input,
                &self.worktree_base_input,
                &self.worktree_folder_input,
                viewport,
                cx,
            )
        });
        let modal_el = active_repo.as_ref().and_then(|repo| {
            render_input_modal_overlay(&self.overlay, repo, &self.modal_input, cx)
        });
        let confirm_el = active_repo.as_ref().and_then(|repo| {
            render_confirm_modal_overlay(&self.overlay, &self.app_state, repo, cx)
        });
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
        let remote_el = active_repo.as_ref().and_then(|repo| {
            render_remote_dialog_overlay(
                &self.overlay,
                repo,
                &self.remote_name_input,
                &self.remote_url_input,
                cx,
            )
        });
        let merge_editor_el = active_repo.as_ref().and_then(|repo| {
            render_merge_editor_overlay(&self.overlay, repo, &self.merge_result_editor, cx)
        });
        let clone_dialog_el = render_clone_dialog_overlay(
            &self.overlay,
            &self.app_state,
            &self.clone_url_input,
            &self.clone_name_input,
            cx,
        );
        let worktree_branch_kb = self.worktree_branch_input.clone();
        let worktree_base_kb = self.worktree_base_input.clone();
        let worktree_folder_kb = self.worktree_folder_input.clone();
        let worktree_dialog_el = render_worktree_dialog_overlay(
            &self.overlay,
            &self.app_state,
            active_repo.as_ref(),
            &self.worktree_branch_input,
            &self.worktree_base_input,
            &self.worktree_folder_input,
            cx,
        );
        let command_palette_el = render_command_palette_overlay(
            &self.overlay,
            &self.app_state,
            &self.palette_input,
            &self.modal_input,
            &self.stash_msg_input,
            &self.clone_url_input,
            &self.clone_name_input,
            &self.branch_switcher_input,
            cx,
        );
        let branch_switcher_el = active_repo.as_ref().and_then(|repo| {
            render_branch_switcher_overlay(&self.overlay, repo, &self.branch_switcher_input, cx)
        });
        let patch_dialog_el = active_repo
            .as_ref()
            .and_then(|repo| render_patch_dialog_overlay(&self.overlay, repo, cx));
        let repo_settings_el = active_repo.as_ref().and_then(|repo| {
            render_repo_settings_dialog_overlay(
                &self.overlay,
                repo,
                &self.repo_cfg_name_input,
                &self.repo_cfg_email_input,
                cx,
            )
        });
        let activity_log_el = render_activity_log_drawer(&self.overlay, cx);
        let settings_el = render_settings_dialog_overlay(&self.overlay, &self.app_state, cx);
        let shortcuts_el = render_shortcuts_dialog_overlay(
            &self.overlay,
            &self.shortcuts_search_input,
            viewport,
            cx,
        );

        let app_kb = self.app_state.clone();
        let app_for_drop = self.app_state.clone();
        let overlay_for_drop = self.overlay.clone();
        let app_for_welcome_init = self.app_state.clone();
        let overlay_kb = self.overlay.clone();
        let overlay_for_welcome_clone = self.overlay.clone();
        let clone_url_welcome = self.clone_url_input.clone();
        let clone_name_welcome = self.clone_name_input.clone();
        let repo_kb = active_repo.clone();
        let modal_input_kb = self.modal_input.clone();
        let search_input_kb = self.search_input.clone();
        let search_author_kb = self.search_author_input.clone();
        let search_path_kb = self.search_path_input.clone();
        let search_code_kb = self.search_code_input.clone();
        let branch_input_kb = self.branch_filter_input.clone();
        let changes_filter_kb = self.changes_filter_input.clone();
        let diff_search_kb = self.diff_search_input.clone();
        let blame_search_kb = self.blame_search_input.clone();
        let subj_input_kb = self.commit_subject_input.clone();
        let body_input_kb = self.commit_body_input.clone();
        let rebase_msg_input_kb = self.rebase_msg_input.clone();
        let stash_msg_input_kb = self.stash_msg_input.clone();
        let remote_name_input_kb = self.remote_name_input.clone();
        let remote_url_input_kb = self.remote_url_input.clone();
        let clone_url_kb = self.clone_url_input.clone();
        let clone_name_kb = self.clone_name_input.clone();
        let palette_input_kb = self.palette_input.clone();
        let branch_switcher_kb = self.branch_switcher_input.clone();
        let shortcuts_search_kb = self.shortcuts_search_input.clone();
        let workspace_focus_kb = self.workspace_focus_handle.clone();

        let recent_paths_for_welcome = self.app_state.read(cx).recent_paths.clone();
        let app_for_recent = self.app_state.clone();
        let status_bar_el = active_repo.as_ref().map(|repo| {
            render_status_bar(
                &self.app_state,
                repo,
                &self.overlay,
                &self.palette_input,
                cx,
            )
        });

        v_flex()
            .id("tine-workspace")
            .track_focus(&self.workspace_focus_handle)
            // 覆盖框架 Root 默认会 trim 的 Copy：保留代码首行前导缩进，空选区继续传播给输入框等控件
            .on_action(|_: &BaseCopy, window, cx| {
                let text = TextSelection::selected_text(window, cx);
                if text.is_empty() {
                    cx.propagate();
                    return;
                }
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            })
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_drop(move |paths: &ExternalPaths, _window, cx| {
                if !overlay_for_drop.read(cx).can_accept_external_drop() {
                    return;
                }
                app_for_drop.update(cx, |s, cx| s.open_dropped_paths(paths.paths(), cx));
            })
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                let mods = event.keystroke.modifiers;
                let ctrl = mods.control || mods.platform;
                let can_open_overlay_shortcut =
                    overlay_kb.read(cx).can_open_overlay_from_shortcut();
                if can_open_overlay_shortcut {
                    // 命令面板（Ctrl+K / Ctrl+P）快捷开关与键盘导航
                    if ctrl
                        && !mods.shift
                        && (key.eq_ignore_ascii_case("k") || key.eq_ignore_ascii_case("p"))
                    {
                        let is_open = overlay_kb.read(cx).command_palette.is_some();
                        overlay_kb.update(cx, |o, cx| {
                            if is_open {
                                o.close_command_palette(cx);
                            } else {
                                o.open_command_palette(&palette_input_kb, window, cx);
                            }
                        });
                        return;
                    }
                    // 快速切换分支弹窗（Ctrl+B）
                    if ctrl && !mods.shift && key.eq_ignore_ascii_case("b") {
                        if repo_kb.is_some() {
                            let is_open = overlay_kb.read(cx).branch_switcher.is_some();
                            overlay_kb.update(cx, |o, cx| {
                                if is_open {
                                    o.close_branch_switcher(cx);
                                } else {
                                    o.open_branch_switcher(&branch_switcher_kb, window, cx);
                                }
                            });
                        }
                        return;
                    }
                }
                if let Some(bs_state) = overlay_kb.read(cx).branch_switcher.clone() {
                    if key == "escape" {
                        overlay_kb.update(cx, |o, cx| o.close_branch_switcher(cx));
                        return;
                    }
                    if let Some(repo) = &repo_kb {
                        let all = build_branch_switcher_items(repo, cx);
                        let filtered = filter_branch_switcher_items(all, &bs_state.query);
                        if !filtered.is_empty() {
                            if key == "down" {
                                let next = (bs_state.selected_index + 1) % filtered.len();
                                overlay_kb.update(cx, |o, cx| {
                                    if let Some(bs) = o.branch_switcher.as_mut() {
                                        bs.move_selection(next);
                                    }
                                    cx.notify();
                                });
                                return;
                            }
                            if key == "up" {
                                let prev = (bs_state.selected_index + filtered.len() - 1)
                                    % filtered.len();
                                overlay_kb.update(cx, |o, cx| {
                                    if let Some(bs) = o.branch_switcher.as_mut() {
                                        bs.move_selection(prev);
                                    }
                                    cx.notify();
                                });
                                return;
                            }
                            if key == "enter" {
                                let idx = bs_state.selected_index.min(filtered.len() - 1);
                                execute_branch_switch(&filtered[idx], &overlay_kb, repo, cx);
                                return;
                            }
                        }
                    }
                    return;
                }
                if let Some(palette_state) = overlay_kb.read(cx).command_palette.clone() {
                    if key == "escape" {
                        overlay_kb.update(cx, |o, cx| o.close_command_palette(cx));
                        return;
                    }
                    let all_items = build_palette_items(&app_kb, cx);
                    let recent_ids = app_kb.read(cx).recent_palette_commands.clone();
                    let filtered = filter_palette_items(all_items, &palette_state.query, &recent_ids);
                    if !filtered.is_empty() {
                        if key == "down" {
                            let next = (palette_state.selected_index + 1) % filtered.len();
                            overlay_kb.update(cx, |o, cx| {
                                if let Some(p) = o.command_palette.as_mut() {
                                    p.selected_index = next;
                                }
                                cx.notify();
                            });
                            return;
                        }
                        if key == "up" {
                            let prev = (palette_state.selected_index + filtered.len() - 1)
                                % filtered.len();
                            overlay_kb.update(cx, |o, cx| {
                                if let Some(p) = o.command_palette.as_mut() {
                                    p.selected_index = prev;
                                }
                                cx.notify();
                            });
                            return;
                        }
                        if key == "enter" {
                            let idx = palette_state.selected_index.min(filtered.len() - 1);
                            let action = filtered[idx].action.clone();
                            execute_palette_action(
                                action,
                                &app_kb,
                                &overlay_kb,
                                &modal_input_kb,
                                &stash_msg_input_kb,
                                &clone_url_kb,
                                &clone_name_kb,
                                &branch_switcher_kb,
                                window,
                                cx,
                            );
                            return;
                        }
                    }
                    return;
                }
                if key == "escape" {
                    if overlay_kb
                        .read(cx)
                        .clone_dialog
                        .as_ref()
                        .is_some_and(|d| d.is_cloning)
                        || overlay_kb
                            .read(cx)
                            .worktree_dialog
                            .as_ref()
                            .is_some_and(|d| d.is_creating)
                        || overlay_kb
                            .read(cx)
                            .patch_dialog
                            .as_ref()
                            .is_some_and(|d| d.is_checking || d.is_applying)
                        || overlay_kb
                            .read(cx)
                            .repo_settings_dialog
                            .as_ref()
                            .is_some_and(|d| d.is_saving || d.is_running_gc)
                    {
                        return;
                    }
                    if overlay_kb.read(cx).has_any_open() {
                        overlay_kb.update(cx, |o, cx| o.close_all(cx));
                        return;
                    }
                    if let Some(repo) = &repo_kb
                        && repo.read(cx).show_commit_history_menu
                    {
                        repo.update(cx, |r, cx| r.close_commit_history_menu(cx));
                        return;
                    }
                    if diff_search_kb.read(cx).focus_handle(cx).is_focused(window) {
                        diff_search_kb.update(cx, |inp, cx| {
                            inp.set_value(String::new(), window, cx);
                        });
                        if let Some(repo) = &repo_kb {
                            repo.update(cx, |r, cx| r.set_diff_search_query(String::new(), cx));
                        }
                        return;
                    }
                    if blame_search_kb.read(cx).focus_handle(cx).is_focused(window)
                        && (!blame_search_kb.read(cx).value().is_empty()
                            || repo_kb
                                .as_ref()
                                .is_some_and(|r| !r.read(cx).blame_search_query.is_empty()))
                    {
                        // 第一次 Esc 清空非空查询；查询已空时放行到下方关闭文件检查器
                        blame_search_kb.update(cx, |inp, cx| {
                            inp.set_value(String::new(), window, cx);
                        });
                        if let Some(repo) = &repo_kb {
                            repo.update(cx, |r, cx| r.set_blame_search_query(String::new(), cx));
                        }
                        return;
                    }
                    if changes_filter_kb.read(cx).focus_handle(cx).is_focused(window) {
                        changes_filter_kb.update(cx, |inp, cx| {
                            inp.set_value(String::new(), window, cx);
                        });
                        if let Some(repo) = &repo_kb {
                            repo.update(cx, |r, cx| r.set_changes_filter(String::new(), cx));
                        }
                        return;
                    }
                    if branch_input_kb.read(cx).focus_handle(cx).is_focused(window) {
                        branch_input_kb.update(cx, |inp, cx| {
                            inp.set_value(String::new(), window, cx);
                        });
                        if let Some(repo) = &repo_kb {
                            repo.update(cx, |r, cx| r.set_branch_filter(String::new(), cx));
                        }
                        return;
                    }
                    let commit_search_focused = search_input_kb.read(cx).focus_handle(cx).is_focused(window)
                        || search_author_kb.read(cx).focus_handle(cx).is_focused(window)
                        || search_path_kb.read(cx).focus_handle(cx).is_focused(window)
                        || search_code_kb.read(cx).focus_handle(cx).is_focused(window);
                    let commit_search_open = repo_kb.as_ref().is_some_and(|r| {
                        let r = r.read(cx);
                        r.active_view == MainViewMode::History && r.commit_search_open
                    });
                    if commit_search_focused || commit_search_open {
                        for inp in [
                            &search_input_kb,
                            &search_author_kb,
                            &search_path_kb,
                            &search_code_kb,
                        ] {
                            inp.update(cx, |i, cx| {
                                i.set_value(String::new(), window, cx);
                            });
                        }
                        if let Some(repo) = &repo_kb {
                            repo.update(cx, |r, cx| r.close_commit_search(cx));
                        }
                        workspace_focus_kb.focus(window, cx);
                        return;
                    }
                    if let Some(repo) = &repo_kb {
                        let view = repo.read(cx).active_view;
                        if !repo.read(cx).selected_diff_lines.is_empty() {
                            repo.update(cx, |r, cx| r.clear_selected_diff_lines(cx));
                        } else if let Some(target) = escape_multi_selection_target(
                            view,
                            repo.read(cx).ordered_selected_commits().len() > 1,
                            repo.read(cx).visible_selected_wt_count() > 1,
                        ) {
                            match target {
                                EscapeMultiSelectionTarget::Commit => {
                                    repo.update(cx, |r, cx| r.clear_commit_multi_selection(cx));
                                }
                                EscapeMultiSelectionTarget::WorkingTree => {
                                    repo.update(cx, |r, cx| r.clear_wt_multi_selection(cx));
                                }
                            }
                        } else if matches!(view, MainViewMode::FileInspector | MainViewMode::Compare) {
                            repo.update(cx, |r, cx| match view {
                                MainViewMode::FileInspector => r.close_file_inspector(cx),
                                MainViewMode::Compare => r.close_compare(cx),
                                _ => {}
                            });
                        }
                    }
                    return;
                }
                // 工作树弹窗内部支持回车提交、「已有分支」模式下 ↑/↓ 选择分支，拦截其余全局快捷键
                if overlay_kb.read(cx).worktree_dialog.is_some() {
                    if key == "enter" && !ctrl && !mods.shift && !mods.alt {
                        if let Some(repo) = &repo_kb {
                            submit_worktree_dialog(
                                &overlay_kb,
                                &app_kb,
                                repo,
                                &worktree_branch_kb,
                                &worktree_base_kb,
                                &worktree_folder_kb,
                                cx,
                            );
                        }
                    } else if (key == "up" || key == "down")
                        && !ctrl
                        && !worktree_folder_kb
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window)
                    {
                        let delta = if key == "up" { -1 } else { 1 };
                        overlay_kb.update(cx, |o, cx| {
                            if let Some(d) = o.worktree_dialog.as_mut()
                                && !d.is_creating
                                && d.mode == WorktreeCreateMode::ExistingBranch
                            {
                                d.move_existing_branch_selection(delta);
                                cx.notify();
                            }
                        });
                    }
                    return;
                }
                if overlay_kb.read(cx).has_any_open() {
                    if ctrl && !mods.shift && key == "," && overlay_kb.read(cx).show_settings {
                        overlay_kb.update(cx, |o, cx| o.toggle_settings(cx));
                    } else if key == "f1" || (ctrl && !mods.shift && key == "/") {
                        overlay_kb.update(cx, |o, cx| o.toggle_shortcuts(cx));
                    }
                    return;
                }
                if ctrl && !mods.shift && key == "," {
                    overlay_kb.update(cx, |o, cx| o.toggle_settings(cx));
                    return;
                }
                if key == "f1" || (ctrl && !mods.shift && key == "/") {
                    overlay_kb.update(cx, |o, cx| o.toggle_shortcuts(cx));
                    return;
                }
                if ctrl && !mods.shift && key.eq_ignore_ascii_case("o") {
                    trigger_open_repo_dialog(app_kb.clone(), cx);
                    return;
                }
                if ctrl && !mods.shift && key.eq_ignore_ascii_case("w") {
                    app_kb.update(cx, |s, cx| {
                        if !s.open_repos.is_empty() {
                            let idx = s.active_repo_index;
                            s.close_repo(idx, cx);
                        }
                    });
                    return;
                }
                if ctrl && mods.shift && key.eq_ignore_ascii_case("t") {
                    app_kb.update(cx, |s, cx| {
                        s.reopen_last_closed_repo(cx);
                    });
                    return;
                }
                if ctrl && key == "tab" {
                    app_kb.update(cx, |s, cx| {
                        let len = s.open_repos.len();
                        if len > 1 {
                            let next = if mods.shift {
                                (s.active_repo_index + len - 1) % len
                            } else {
                                (s.active_repo_index + 1) % len
                            };
                            s.set_active_repo(next, cx);
                        }
                    });
                    return;
                }
                let Some(repo) = &repo_kb else {
                    return;
                };
                if ctrl && !mods.shift && key == "enter" {
                    if repo.read(cx).active_view == MainViewMode::Changes {
                        submit_commit_from_inputs(
                            repo,
                            &subj_input_kb,
                            &body_input_kb,
                            window,
                            cx,
                        );
                        return;
                    }
                }
                if ctrl && !mods.shift && key.eq_ignore_ascii_case("f") {
                    let (view, inspector_mode) = {
                        let r = repo.read(cx);
                        (r.active_view, r.file_inspector_mode)
                    };
                    if view == MainViewMode::FileInspector
                        && inspector_mode == FileInspectorMode::Blame
                    {
                        blame_search_kb.read(cx).focus_handle(cx).focus(window, cx);
                    } else if view == MainViewMode::History {
                        repo.update(cx, |r, cx| r.open_commit_search(cx));
                        search_input_kb.read(cx).focus_handle(cx).focus(window, cx);
                    }
                    return;
                }
                if ctrl && !mods.shift && key == "1" {
                    repo.update(cx, |r, cx| r.set_active_view(MainViewMode::History, cx));
                    return;
                }
                if ctrl && !mods.shift && key == "2" {
                    repo.update(cx, |r, cx| r.set_active_view(MainViewMode::Changes, cx));
                    return;
                }
                if ctrl && !mods.shift && key == "3" {
                    repo.update(cx, |r, cx| r.set_active_view(MainViewMode::Stash, cx));
                    return;
                }
                if key == "f5" || (ctrl && !mods.shift && key.eq_ignore_ascii_case("r")) {
                    repo.update(cx, |r, cx| {
                        r.show_feedback(StatusBannerKind::Info, s().feedback_refreshing_repo, cx);
                        r.reload(cx);
                    });
                    return;
                }
                if ctrl && mods.shift && key.eq_ignore_ascii_case("f") {
                    let (branches, remotes) = {
                        let r = repo.read(cx);
                        (r.branches.clone(), r.remotes.clone())
                    };
                    overlay_kb.update(cx, |o, cx| {
                        o.open_fetch_dialog(FetchDialogState::new(branches, remotes, None), cx);
                    });
                    return;
                }
                if ctrl && mods.shift && key.eq_ignore_ascii_case("p") {
                    let (branches, remotes) = {
                        let r = repo.read(cx);
                        (r.branches.clone(), r.remotes.clone())
                    };
                    overlay_kb.update(cx, |o, cx| {
                        o.open_push_dialog(
                            PushDialogState::new(branches, remotes, None, None),
                            cx,
                        );
                    });
                    return;
                }
                if ctrl && mods.shift && key.eq_ignore_ascii_case("s") {
                    overlay_kb.update(cx, |o, cx| {
                        o.open_stash_dialog(&stash_msg_input_kb, window, cx);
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
                                base_label: fmt1(s().create_branch_from_cur_fmt, &cur),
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
                                base_label: fmt1(s().create_tag_on_cur_fmt, &cur),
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
                    || search_author_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || search_path_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || search_code_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || branch_input_kb.read(cx).focus_handle(cx).is_focused(window)
                    || changes_filter_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || diff_search_kb.read(cx).focus_handle(cx).is_focused(window)
                    || blame_search_kb.read(cx).focus_handle(cx).is_focused(window)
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
                        .is_focused(window)
                    || remote_name_input_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || remote_url_input_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || clone_url_kb.read(cx).focus_handle(cx).is_focused(window)
                    || clone_name_kb.read(cx).focus_handle(cx).is_focused(window)
                    || palette_input_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || branch_switcher_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || shortcuts_search_kb
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window);
                if !any_input_focused {
                    match repo.read(cx).active_view {
                        MainViewMode::History => match key {
                            "up" => repo.update(cx, |r, cx| r.step_selected_commit(-1, cx)),
                            "down" => repo.update(cx, |r, cx| r.step_selected_commit(1, cx)),
                            "pageup" => repo.update(cx, |r, cx| r.step_selected_commit(-15, cx)),
                            "pagedown" => repo.update(cx, |r, cx| r.step_selected_commit(15, cx)),
                            "home" => repo.update(cx, |r, cx| r.jump_selected_commit_edge(false, cx)),
                            "end" => repo.update(cx, |r, cx| r.jump_selected_commit_edge(true, cx)),
                            _ => {}
                        },
                        MainViewMode::Changes => match key {
                            "up" => repo.update(cx, |r, cx| r.step_selected_wt_file(-1, cx)),
                            "down" => repo.update(cx, |r, cx| r.step_selected_wt_file(1, cx)),
                            "pageup" => repo.update(cx, |r, cx| r.step_selected_wt_file(-10, cx)),
                            "pagedown" => repo.update(cx, |r, cx| r.step_selected_wt_file(10, cx)),
                            "home" => repo.update(cx, |r, cx| r.jump_selected_wt_file_edge(false, cx)),
                            "end" => repo.update(cx, |r, cx| r.jump_selected_wt_file_edge(true, cx)),
                            "space" => repo.update(cx, |r, cx| r.toggle_stage_selected_wt_file(cx)),
                            _ => {}
                        },
                        MainViewMode::Stash
                        | MainViewMode::Reflog
                        | MainViewMode::Insights
                        | MainViewMode::FileInspector
                        | MainViewMode::Compare => {}
                    }
                }
            })
            .child(render_toolbar(
                &self.app_state,
                &self.overlay,
                &self.modal_input,
                &self.stash_msg_input,
                &self.clone_url_input,
                &self.clone_name_input,
                &self.branch_switcher_input,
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
                        .gap(px(10.0))
                        .text_size(px(12.5))
                        .text_color(rgb(0xEF4444))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .cursor_text()
                                .child(SelectableText::new("workspace-app-error", err).in_paint_order()),
                        )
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
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .cursor_text()
                                .child(
                                    SelectableText::new("workspace-repo-banner", banner.text)
                                        .in_paint_order(),
                                ),
                        )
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
            .when(show_operation_bar, |el| {
                let (bg, border, fg) = if conflict_count > 0 {
                    if is_dark {
                        (rgba(0x7F1D1D66), rgba(0xEF444499), rgb(0xFCA5A5))
                    } else {
                        (rgba(0xFEF2F2FF), rgba(0xEF4444AA), rgb(0x991B1B))
                    }
                } else if is_dark {
                    (rgba(0x78350F66), rgba(0xF59E0B99), rgb(0xFCD34D))
                } else {
                    (rgba(0xFEF3C7FF), rgba(0xF59E0BFF), rgb(0x92400E))
                };
                let tr = s();
                let banner_msg = match (repo_operation, conflict_count > 0) {
                    (RepoOperationState::Merging, true) => {
                        fmt1(tr.op_merge_conflicts_fmt, conflict_count)
                    }
                    (RepoOperationState::Merging, false) => tr.op_merge_ready.to_string(),
                    (RepoOperationState::Rebasing, true) => {
                        fmt1(tr.op_rebase_conflicts_fmt, conflict_count)
                    }
                    (RepoOperationState::Rebasing, false) => tr.op_rebase_ready.to_string(),
                    (RepoOperationState::CherryPicking, true) => {
                        fmt1(tr.op_cherry_conflicts_fmt, conflict_count)
                    }
                    (RepoOperationState::CherryPicking, false) => tr.op_cherry_ready.to_string(),
                    (RepoOperationState::Reverting, true) => {
                        fmt1(tr.op_revert_conflicts_fmt, conflict_count)
                    }
                    (RepoOperationState::Reverting, false) => tr.op_revert_ready.to_string(),
                    (RepoOperationState::None, _) => {
                        fmt1(tr.op_generic_conflicts_fmt, conflict_count)
                    }
                };
                let r_open = repo_for_op_bar.clone();
                let ov_open = overlay_for_op_bar.clone();
                let r_cont = repo_for_op_bar.clone();
                let r_skip = repo_for_op_bar.clone();
                let r_abort = repo_for_op_bar.clone();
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
                                .child(banner_msg),
                        )
                        .child(
                            h_flex()
                                .gap(px(6.0))
                                .flex_none()
                                .when_some(first_conflict_path, |bar, path| {
                                    bar.child(
                                        Button::new("op-bar-open-merge-editor")
                                            .primary()
                                            .xsmall()
                                            .label(fmt1(
                                                tr.op_open_merge_editor_fmt,
                                                conflict_count,
                                            ))
                                            .on_click(move |_, _, cx| {
                                                if let Some(repo) = &r_open {
                                                    open_merge_conflict_editor(
                                                        &ov_open,
                                                        repo,
                                                        path.clone(),
                                                        cx,
                                                    );
                                                }
                                            }),
                                    )
                                })
                                .when(repo_operation != RepoOperationState::None, |bar| {
                                    let cont_label = match repo_operation {
                                        RepoOperationState::Merging => tr.op_continue_merge,
                                        RepoOperationState::Rebasing => tr.op_continue_rebase,
                                        RepoOperationState::CherryPicking => tr.op_continue_cherry,
                                        RepoOperationState::Reverting => tr.op_continue_revert,
                                        RepoOperationState::None => tr.op_continue,
                                    };
                                    let abort_label = match repo_operation {
                                        RepoOperationState::Merging => tr.op_abort_merge,
                                        RepoOperationState::Rebasing => tr.op_abort_rebase,
                                        RepoOperationState::CherryPicking => tr.op_abort_cherry,
                                        RepoOperationState::Reverting => tr.op_abort_revert,
                                        RepoOperationState::None => tr.op_abort,
                                    };
                                    bar.child(
                                        Button::new("op-bar-continue")
                                            .outline()
                                            .xsmall()
                                            .disabled(conflict_count > 0)
                                            .label(cont_label)
                                            .on_click(move |_, _, cx| {
                                                if let Some(repo) = &r_cont {
                                                    repo.update(cx, |r, cx| match repo_operation {
                                                        RepoOperationState::Merging => {
                                                            r.run_merge_continue(cx)
                                                        }
                                                        RepoOperationState::Rebasing => {
                                                            r.run_rebase_continue(cx)
                                                        }
                                                        RepoOperationState::CherryPicking => {
                                                            r.run_cherry_pick_continue(cx)
                                                        }
                                                        RepoOperationState::Reverting => {
                                                            r.run_revert_continue(cx)
                                                        }
                                                        RepoOperationState::None => {}
                                                    });
                                                }
                                            }),
                                    )
                                    .when(repo_operation == RepoOperationState::Rebasing, |b| {
                                        b.child(
                                            Button::new("op-bar-skip")
                                                .outline()
                                                .xsmall()
                                                .label(tr.op_skip_commit)
                                                .on_click(move |_, _, cx| {
                                                    if let Some(repo) = &r_skip {
                                                        repo.update(cx, |r, cx| {
                                                            r.run_rebase_skip(cx);
                                                        });
                                                    }
                                                }),
                                        )
                                    })
                                    .child(
                                        Button::new("op-bar-abort")
                                            .danger()
                                            .xsmall()
                                            .label(abort_label)
                                            .on_click(move |_, _, cx| {
                                                if let Some(repo) = &r_abort {
                                                    repo.update(cx, |r, cx| match repo_operation {
                                                        RepoOperationState::Merging => {
                                                            r.run_merge_abort(cx)
                                                        }
                                                        RepoOperationState::Rebasing => {
                                                            r.run_rebase_abort(cx)
                                                        }
                                                        RepoOperationState::CherryPicking => {
                                                            r.run_cherry_pick_abort(cx)
                                                        }
                                                        RepoOperationState::Reverting => {
                                                            r.run_revert_abort(cx)
                                                        }
                                                        RepoOperationState::None => {}
                                                    });
                                                }
                                            }),
                                    )
                                }),
                        ),
                )
            })
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .when(tab_position == TabPosition::Left, |el| {
                        el.child(render_left_repo_tabs(
                            &self.app_state,
                            &self.overlay,
                            &self.clone_url_input,
                            &self.clone_name_input,
                            cx,
                        ))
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
                                            .child(render_commit_graph(
                                                &repo,
                                                &self.overlay,
                                                &self.search_input,
                                                &self.search_author_input,
                                                &self.search_path_input,
                                                &self.search_code_input,
                                                cx,
                                            )),
                                    )
                                    .child(
                                        resizable_panel()
                                            .size_range(px(200.0)..px(900.0))
                                            .child(render_diff_view(
                                                &repo,
                                                &self.overlay,
                                                &self.diff_search_input,
                                                cx,
                                            )),
                                    )
                                    .into_any_element(),
                                MainViewMode::Changes => render_changes_view(
                                    &repo,
                                    &self.overlay,
                                    &self.commit_subject_input,
                                    &self.commit_body_input,
                                    &self.changes_filter_input,
                                    &self.diff_search_input,
                                    cx,
                                )
                                .into_any_element(),
                                MainViewMode::Stash => {
                                    render_stash_view(&repo, &self.overlay, cx).into_any_element()
                                }
                                MainViewMode::Reflog => render_reflog_view(
                                    &repo,
                                    &self.overlay,
                                    &self.modal_input,
                                    cx,
                                )
                                .into_any_element(),
                                MainViewMode::Insights => {
                                    render_insights_view(&repo, cx).into_any_element()
                                }
                                MainViewMode::FileInspector => render_file_inspector_view(
                                    &repo,
                                    &self.overlay,
                                    &self.diff_search_input,
                                    &self.blame_search_input,
                                    cx,
                                )
                                .into_any_element(),
                                MainViewMode::Compare => render_compare_view(
                                    &repo,
                                    &self.diff_search_input,
                                    cx,
                                )
                                .into_any_element(),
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
                        None => {
                            let tr = s();
                            v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(tr.welcome_title),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(tr.welcome_subtitle),
                            )
                            .child(
                                h_flex()
                                    .gap(px(8.0))
                                    .items_center()
                                    .child(
                                        Button::new("welcome-open-repo")
                                            .primary()
                                            .small()
                                            .label(tr.welcome_open_repo)
                                            .on_click(move |_, _, cx| {
                                                trigger_open_repo_dialog(app_for_empty.clone(), cx);
                                            }),
                                    )
                                    .child(
                                        Button::new("welcome-clone-repo")
                                            .outline()
                                            .small()
                                            .label(tr.welcome_clone_repo)
                                            .on_click(move |_, window, cx| {
                                                overlay_for_welcome_clone.update(cx, |o, cx| {
                                                    o.open_clone_dialog(
                                                        None,
                                                        &clone_url_welcome,
                                                        &clone_name_welcome,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("welcome-init-repo")
                                            .outline()
                                            .small()
                                            .label(tr.welcome_init_repo)
                                            .on_click(move |_, _, cx| {
                                                trigger_init_repo_dialog(
                                                    app_for_welcome_init.clone(),
                                                    cx,
                                                );
                                            }),
                                    ),
                            )
                            .when(!recent_paths_for_welcome.is_empty(), |box_el| {
                                box_el.child(
                                    v_flex()
                                        .mt(px(12.0))
                                        .w(px(420.0))
                                        .p(px(10.0))
                                        .rounded(px(8.0))
                                        .bg(theme.sidebar)
                                        .border_1()
                                        .border_color(theme.border)
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .px(px(6.0))
                                                .pb(px(4.0))
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.muted_foreground)
                                                .child(tr.welcome_recent_repos),
                                        )
                                        .children(recent_paths_for_welcome.into_iter().take(6).enumerate().map(|(idx, path)| {
                                            let app_open = app_for_recent.clone();
                                            let title = path
                                                .file_name()
                                                .map(|n| n.to_string_lossy().into_owned())
                                                .unwrap_or_else(|| path.to_string_lossy().into_owned());
                                            let subtitle = path.to_string_lossy().into_owned();
                                            h_flex()
                                                .id(("welcome-recent-repo", idx))
                                                .px(px(8.0))
                                                .py(px(6.0))
                                                .rounded(px(5.0))
                                                .gap(px(8.0))
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|h| h.bg(theme.secondary))
                                                .on_click(move |_, _, cx| {
                                                    let p = path.clone();
                                                    app_open.update(cx, |s, cx| {
                                                        let _ = s.open_repo(p, cx);
                                                    });
                                                })
                                                .child(
                                                    Icon::new(IconName::Folder)
                                                        .size(px(14.0))
                                                        .text_color(theme.muted_foreground),
                                                )
                                                .child(
                                                    v_flex()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_size(px(13.0))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(theme.foreground)
                                                                .truncate()
                                                                .child(title),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(theme.muted_foreground)
                                                                .truncate()
                                                                .child(subtitle),
                                                        ),
                                                )
                                        })),
                                )
                            })
                            .into_any_element()
                        }
                    })),
            )
            .when_some(activity_log_el, |root, drawer| root.child(drawer))
            .when_some(status_bar_el, |root, bar| root.child(bar))
            .when_some(context_menu_el, |root, menu| root.child(menu))
            .when_some(modal_el, |root, modal| root.child(modal))
            .when_some(confirm_el, |root, confirm| root.child(confirm))
            .when_some(fetch_el, |root, fetch| root.child(fetch))
            .when_some(pull_el, |root, pull| root.child(pull))
            .when_some(push_el, |root, push| root.child(push))
            .when_some(rebase_el, |root, rebase| root.child(rebase))
            .when_some(stash_el, |root, stash| root.child(stash))
            .when_some(remote_el, |root, remote| root.child(remote))
            .when_some(merge_editor_el, |root, me| root.child(me))
            .when_some(clone_dialog_el, |root, cd| root.child(cd))
            .when_some(worktree_dialog_el, |root, wd| root.child(wd))
            .when_some(patch_dialog_el, |root, pd| root.child(pd))
            .when_some(repo_settings_el, |root, rsd| root.child(rsd))
            .when_some(command_palette_el, |root, cp| root.child(cp))
            .when_some(branch_switcher_el, |root, bs| root.child(bs))
            .when_some(settings_el, |root, st| root.child(st))
            .when_some(shortcuts_el, |root, sc| root.child(sc))
    }
}

/// 底部紧凑状态栏：展示当前分支、领先/落后状态、工作区变更统计、自动抓取状态、命令面板与快捷键入口
fn render_status_bar(
    app_state: &Entity<AppState>,
    repo: &Entity<RepoState>,
    overlay: &Entity<UiOverlayState>,
    palette_input: &Entity<InputState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let tr = s();
    let state = repo.read(cx);
    let auto_fetch_mins = app_state.read(cx).auto_fetch_interval_minutes;
    let branch = state
        .current_branch_name()
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| tr.detached_head.to_string());
    let (ahead, behind) = state.head_ahead_behind();
    let staged = state.working_tree.staged.len();
    let unstaged = state.working_tree.unstaged.len();
    let conflicted = state.working_tree.conflicted.len();
    let total_commits = state.commits.len();
    let filtered_commits = state.filtered_indices.len();
    let is_filtered = !state.search_query.trim().is_empty() || filtered_commits != total_commits;
    let is_loading = state.is_loading;
    let last_auto_fetch_time = state.last_auto_fetch_time.clone();

    let repo_for_changes = repo.clone();
    let app_for_af = app_state.clone();
    let repo_for_af = repo.clone();
    let overlay_for_activity = overlay.clone();
    let overlay_for_palette = overlay.clone();
    let palette_inp_btn = palette_input.clone();
    let overlay_for_settings = overlay.clone();
    let overlay_for_shortcuts = overlay.clone();
    let (log_total, log_errs) = git_activity_log_counts();
    let activity_open = overlay.read(cx).show_activity_log;

    h_flex()
        .id("tine-status-bar")
        .w_full()
        .h(px(24.0))
        .px(px(12.0))
        .bg(theme.sidebar)
        .border_t_1()
        .border_color(theme.border)
        .items_center()
        .justify_between()
        .text_size(px(11.5))
        .text_color(theme.muted_foreground)
        .child(
            h_flex()
                .items_center()
                .gap(px(12.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_color(theme.foreground)
                        .child(Icon::new(IconName::GitBranch).size(px(12.0)))
                        .child(branch),
                )
                .when(ahead > 0 || behind > 0, |row| {
                    row.child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(ahead > 0, |r| {
                                r.child(div().text_color(rgb(0x16A34A)).child(format!("↑{ahead}")))
                            })
                            .when(behind > 0, |r| {
                                r.child(div().text_color(rgb(0x3B82F6)).child(format!("↓{behind}")))
                            }),
                    )
                })
                .child(
                    div()
                        .id("status-bar-changes")
                        .cursor_pointer()
                        .hover(|h| h.text_color(theme.foreground))
                        .on_click(move |_, _, cx| {
                            repo_for_changes
                                .update(cx, |r, cx| r.set_active_view(MainViewMode::Changes, cx));
                        })
                        .child(if conflicted > 0 {
                            fmt3(tr.status_conflicts_fmt, conflicted, staged, unstaged)
                        } else if staged + unstaged > 0 {
                            fmt2(tr.status_changes_fmt, staged, unstaged)
                        } else {
                            tr.status_clean.to_string()
                        }),
                )
                .child(if is_filtered {
                    fmt2(tr.status_commits_filtered_fmt, filtered_commits, total_commits)
                } else {
                    fmt1(tr.status_commits_total_fmt, total_commits)
                })
                .when(is_loading, |row| {
                    row.child(div().text_color(rgb(0x3B82F6)).child(tr.status_syncing))
                }),
        )
        .child(
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .id("status-bar-auto-fetch")
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                        .on_click(move |_, _, cx| {
                            let next = app_for_af.update(cx, |s, cx| s.cycle_auto_fetch_interval(cx));
                            let tr = s();
                            let msg = if next == 0 {
                                tr.feedback_af_disabled.to_string()
                            } else {
                                fmt1(tr.feedback_af_set_fmt, next)
                            };
                            repo_for_af.update(cx, |r, cx| {
                                r.show_feedback(StatusBannerKind::Info, msg, cx);
                            });
                        })
                        .child(if auto_fetch_mins == 0 {
                            tr.status_af_off.to_string()
                        } else if let Some(ref ts) = last_auto_fetch_time {
                            fmt2(tr.status_af_with_ts_fmt, auto_fetch_mins, ts)
                        } else {
                            fmt1(tr.status_af_mins_fmt, auto_fetch_mins)
                        }),
                )
                .child(
                    div()
                        .id("status-bar-activity-log")
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .when(activity_open, |d| d.bg(theme.secondary).text_color(theme.foreground))
                        .when(log_errs > 0 && !activity_open, |d| {
                            d.text_color(rgb(0xEF4444))
                        })
                        .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                        .on_click(move |_, _, cx| {
                            overlay_for_activity.update(cx, |o, cx| o.toggle_activity_log(cx));
                        })
                        .child(if log_errs > 0 {
                            fmt2(tr.status_log_errs_fmt, log_total, log_errs)
                        } else if log_total > 0 {
                            fmt1(tr.status_log_count_fmt, log_total)
                        } else {
                            tr.status_activity_log.to_string()
                        }),
                )
                .child(
                    div()
                        .id("status-bar-palette")
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                        .on_click(move |_, window, cx| {
                            overlay_for_palette.update(cx, |o, cx| {
                                o.open_command_palette(&palette_inp_btn, window, cx);
                            });
                        })
                        .child(tr.status_palette),
                )
                .child(
                    div()
                        .id("status-bar-settings")
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                        .on_click(move |_, _, cx| {
                            overlay_for_settings.update(cx, |o, cx| o.toggle_settings(cx));
                        })
                        .child(tr.status_settings),
                )
                .child(
                    div()
                        .id("status-bar-shortcuts")
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(|h| h.bg(theme.secondary).text_color(theme.foreground))
                        .on_click(move |_, _, cx| {
                            overlay_for_shortcuts.update(cx, |o, cx| o.toggle_shortcuts(cx));
                        })
                        .child(tr.status_shortcuts),
                ),
        )
        .into_any_element()
}

/// 与 `sync_input_placeholders` 中 22 个输入框顺序一一对应的占位文案列表（纯函数便于单测）
fn workspace_placeholder_values(t: &crate::i18n::Strings) -> [&'static str; 22] {
    [
        t.ph_search_commits,
        t.ph_filter_author,
        t.ph_filter_path,
        t.ph_search_code,
        t.ph_filter_branches,
        t.ph_filter_files,
        t.ph_find_in_diff,
        t.ph_blame_search,
        t.ph_enter_name,
        t.ph_commit_summary,
        t.ph_rebase_msg,
        t.ph_stash_msg,
        t.ph_remote_name,
        t.ph_remote_url,
        t.ph_clone_url,
        t.ph_clone_name,
        t.ph_worktree_branch,
        t.ph_worktree_base,
        t.ph_worktree_folder,
        t.ph_palette,
        t.ph_branch_switcher,
        t.ph_shortcuts_search,
    ]
}

fn apply_input_placeholder(
    input: &Entity<InputState>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) {
    input.update(cx, |state, cx| state.set_placeholder(text, window, cx));
}

#[cfg(test)]
mod tests {
    use super::workspace_placeholder_values;
    use crate::i18n::Language;

    #[test]
    fn workspace_placeholder_values_cover_all_inputs_and_switch_by_language() {
        let zh = workspace_placeholder_values(Language::ZhCn.strings());
        let en = workspace_placeholder_values(Language::EnUs.strings());
        assert!(zh.iter().all(|s| !s.is_empty()));
        assert!(en.iter().all(|s| !s.is_empty()));
        assert_eq!(zh[0], "搜索提交、文件名、代码（支持 author:/path:/code:）...");
        assert_ne!(zh, en);
        assert_ne!(zh[18], en[18]);
        assert_ne!(zh[21], en[21]);
    }
}
