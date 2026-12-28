use chrono::{DateTime, Local};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::TabPosition;
use crate::git::cli::{open_dir_in_explorer, preferred_commit_web_url, remote_url_to_web_url};
use crate::git::types::{BranchInfo, CompareTarget, FileInspectorMode};
use crate::i18n::{self, fmt1, fmt2};
use crate::state::app_state::AppState;
use crate::state::repo_state::{RepoState, SortOrder, StatusBannerKind};
use std::path::PathBuf;

use crate::ui::branch_switcher::BranchSwitcherState;
use crate::ui::clone_dialog::CloneDialogState;
use crate::ui::command_palette::CommandPaletteState;
use crate::ui::fetch_dialog::FetchDialogState;
use crate::ui::merge_editor::{MergeEditorState, open_merge_conflict_editor};
use crate::ui::patch_dialog::{PatchDialogState, trigger_export_commit_patch};
use crate::ui::pull_dialog::PullDialogState;
use crate::ui::push_dialog::PushDialogState;
use crate::ui::rebase_dialog::{RebaseDialogState, open_interactive_rebase_dialog};
use crate::ui::remote_dialog::RemoteDialogState;
use crate::ui::repo_settings_dialog::RepoSettingsDialogState;
use crate::ui::stash_view::StashDialogState;
use crate::ui::worktree_dialog::{WorktreeCreateMode, WorktreeDialogState};

#[derive(Clone, Debug)]
pub enum ContextMenuKind {
    Branch {
        position: Point<Pixels>,
        branch_name: String,
        is_remote: bool,
        is_head: bool,
        upstream: Option<String>,
        current_branch: Option<String>,
    },
    BranchesHeader {
        position: Point<Pixels>,
    },
    RemotesHeader {
        position: Point<Pixels>,
    },
    RemoteItem {
        position: Point<Pixels>,
        remote_name: String,
        url: String,
    },
    TagsHeader {
        position: Point<Pixels>,
    },
    TagItem {
        position: Point<Pixels>,
        tag_name: String,
        oid: String,
    },
    Commit {
        position: Point<Pixels>,
        oid: String,
        short_oid: String,
        summary: String,
        author: String,
        timestamp: i64,
        current_branch: Option<String>,
    },
    CommitFile {
        position: Point<Pixels>,
        path: String,
        commit_oid: String,
        in_file_tree: bool,
        is_deleted: bool,
    },
    WorkingTreeItem {
        position: Point<Pixels>,
        rel_path: String,
        is_dir: bool,
        staged: bool,
        items: Vec<(String, bool)>,
    },
    ConflictedFile {
        position: Point<Pixels>,
        path: String,
    },
    StashesHeader {
        position: Point<Pixels>,
    },
    StashItem {
        position: Point<Pixels>,
        index: usize,
        name: String,
        message: String,
    },
    SubmodulesHeader {
        position: Point<Pixels>,
    },
    SubmoduleItem {
        position: Point<Pixels>,
        name: String,
        path: String,
        url: Option<String>,
        initialized: bool,
    },
    BlameLine {
        position: Point<Pixels>,
        oid: String,
        short_oid: String,
        author: String,
        date: String,
        lineno: usize,
        orig_lineno: usize,
        content: String,
        previous_oid: Option<String>,
        previous_path: Option<String>,
    },
    RepoTab {
        position: Point<Pixels>,
        index: usize,
        repo_name: String,
        repo_path: PathBuf,
        total_count: usize,
    },
    WorkingTreeMultiSelection {
        position: Point<Pixels>,
        unstaged_items: Vec<(String, bool)>,
        staged_paths: Vec<String>,
        all_paths: Vec<String>,
    },
    MultiCommits {
        position: Point<Pixels>,
        oids: Vec<String>,
        short_oids: Vec<String>,
        summaries: Vec<String>,
    },
    WorktreesHeader {
        position: Point<Pixels>,
        has_prunable: bool,
    },
    WorktreeItem {
        position: Point<Pixels>,
        path: String,
        name: String,
        is_main: bool,
        is_current: bool,
        is_locked: bool,
        is_prunable: bool,
    },
}

#[derive(Clone, Debug)]
pub enum InputModalKind {
    NewBranch {
        start_point: Option<String>,
        base_label: String,
    },
    NewTag {
        target: Option<String>,
        base_label: String,
    },
    RenameBranch {
        old_name: String,
    },
    RenameStash {
        index: usize,
        name: String,
    },
    AddSubmodule,
    LockWorktree {
        path: String,
        name: String,
    },
}

#[derive(Clone, Debug)]
pub enum CheckoutTarget {
    Branch { name: String, is_remote: bool },
    Commit { oid: String, short_oid: String },
}

impl CheckoutTarget {
    pub fn display_label(&self) -> String {
        match self {
            Self::Branch { name, .. } => fmt1(i18n::s().ctx_target_branch_fmt, name),
            Self::Commit { short_oid, .. } => fmt1(i18n::s().ctx_target_commit_fmt, short_oid),
        }
    }
}

#[derive(Clone, Debug)]
pub enum ConfirmModalKind {
    DiscardFile {
        path: String,
        is_untracked: bool,
    },
    DiscardPaths {
        label: String,
        items: Vec<(String, bool)>,
    },
    DiscardHunk {
        hunk_idx: usize,
        file_path: String,
    },
    DiscardSelectedLines {
        count: usize,
        file_path: String,
    },
    DropStash {
        index: usize,
        name: String,
        message: String,
    },
    ClearStashes {
        count: usize,
    },
    DeleteBranch {
        branch_name: String,
    },
    ForceDeleteBranch {
        branch_name: String,
    },
    DirtyCheckout {
        target: CheckoutTarget,
        changed_count: usize,
        has_conflicts: bool,
    },
    DeleteRemoteBranch {
        remote: String,
        branch: String,
        full_name: String,
    },
    DeleteRemote {
        name: String,
    },
    DeleteTag {
        tag_name: String,
    },
    ResetCommit {
        oid: String,
        short_oid: String,
        branch_label: String,
    },
    RemoveWorktree {
        path: String,
        name: String,
        force: bool,
    },
}

/// 统一管理全局右键菜单、轻量级输入弹窗、二次确认弹窗及 Fetch/Pull/Push/Rebase 弹窗
#[derive(Default)]
pub struct UiOverlayState {
    pub menu: Option<ContextMenuKind>,
    pub modal: Option<InputModalKind>,
    pub confirm: Option<ConfirmModalKind>,
    pub fetch: Option<FetchDialogState>,
    pub pull: Option<PullDialogState>,
    pub push: Option<PushDialogState>,
    pub rebase: Option<RebaseDialogState>,
    pub stash: Option<StashDialogState>,
    pub merge_editor: Option<MergeEditorState>,
    pub remote: Option<RemoteDialogState>,
    pub clone_dialog: Option<CloneDialogState>,
    pub worktree_dialog: Option<WorktreeDialogState>,
    pub patch_dialog: Option<PatchDialogState>,
    pub repo_settings_dialog: Option<RepoSettingsDialogState>,
    pub command_palette: Option<CommandPaletteState>,
    pub branch_switcher: Option<BranchSwitcherState>,
    pub show_settings: bool,
    pub show_activity_log: bool,
    pub activity_log_only_errors: bool,
    pub show_shortcuts: bool,
    pub shortcuts_query: String,
    pub shortcuts_needs_focus: bool,
    pub shortcuts_needs_blur: bool,
    pub(crate) _remote_test_task: Option<Task<()>>,
}

impl UiOverlayState {
    pub fn has_any_open(&self) -> bool {
        self.menu.is_some()
            || self.modal.is_some()
            || self.confirm.is_some()
            || self.fetch.is_some()
            || self.pull.is_some()
            || self.push.is_some()
            || self.rebase.is_some()
            || self.stash.is_some()
            || self.merge_editor.is_some()
            || self.remote.is_some()
            || self.clone_dialog.is_some()
            || self.worktree_dialog.is_some()
            || self.patch_dialog.is_some()
            || self.repo_settings_dialog.is_some()
            || self.command_palette.is_some()
            || self.branch_switcher.is_some()
            || self.show_settings
            || self.show_shortcuts
    }

    /// 是否存在正在交互的模态业务弹窗（用于避免异步回调自动弹出确认框顶掉用户正在填写的弹窗）
    pub fn has_blocking_modal(&self) -> bool {
        self.modal.is_some()
            || self.confirm.is_some()
            || self.fetch.is_some()
            || self.pull.is_some()
            || self.push.is_some()
            || self.rebase.is_some()
            || self.stash.is_some()
            || self.merge_editor.is_some()
            || self.remote.is_some()
            || self.clone_dialog.is_some()
            || self.worktree_dialog.is_some()
            || self.patch_dialog.is_some()
            || self.repo_settings_dialog.is_some()
            || self.show_settings
            || self.show_shortcuts
    }

    /// 快捷键是否允许打开/切换命令面板或分支切换弹窗（其它模态弹窗打开时禁止顶掉）
    pub fn can_open_overlay_from_shortcut(&self) -> bool {
        !self.has_any_open()
            || self.command_palette.is_some()
            || self.branch_switcher.is_some()
    }

    /// 快捷键是否允许打开或关闭快捷键说明弹窗（避免叠加到业务模态弹窗上）
    pub fn can_toggle_shortcuts(&self) -> bool {
        !self.has_any_open() || self.show_shortcuts
    }

    /// 是否允许接收窗口外部拖放打开仓库（弹窗打开期间禁止切换底层活动仓库）
    pub fn can_accept_external_drop(&self) -> bool {
        !self.has_any_open()
    }

    pub fn open_menu(&mut self, menu: ContextMenuKind, cx: &mut Context<Self>) {
        self.menu = Some(menu);
        cx.notify();
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.menu = None;
            cx.notify();
        }
    }

    pub fn open_modal(
        &mut self,
        modal: InputModalKind,
        initial_value: &str,
        modal_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.confirm = None;
        self.fetch = None;
        self.pull = None;
        self.push = None;
        self.rebase = None;
        self.stash = None;
        self.modal = Some(modal);
        modal_input.update(cx, |input, cx| {
            input.set_value(initial_value.to_string(), window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            self.modal = None;
            cx.notify();
        }
    }

    pub fn open_confirm(&mut self, confirm: ConfirmModalKind, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal = None;
        self.fetch = None;
        self.pull = None;
        self.push = None;
        self.rebase = None;
        self.stash = None;
        self.confirm = Some(confirm);
        cx.notify();
    }

    pub fn close_confirm(&mut self, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            self.confirm = None;
            cx.notify();
        }
    }

    pub fn open_fetch_dialog(&mut self, fetch: FetchDialogState, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal = None;
        self.confirm = None;
        self.pull = None;
        self.push = None;
        self.rebase = None;
        self.fetch = Some(fetch);
        cx.notify();
    }

    pub fn close_fetch(&mut self, cx: &mut Context<Self>) {
        if self.fetch.is_some() {
            self.fetch = None;
            cx.notify();
        }
    }

    pub fn open_pull_dialog(&mut self, pull: PullDialogState, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal = None;
        self.confirm = None;
        self.fetch = None;
        self.push = None;
        self.rebase = None;
        self.pull = Some(pull);
        cx.notify();
    }

    pub fn close_pull(&mut self, cx: &mut Context<Self>) {
        if self.pull.is_some() {
            self.pull = None;
            cx.notify();
        }
    }

    pub fn open_push_dialog(&mut self, push: PushDialogState, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal = None;
        self.confirm = None;
        self.fetch = None;
        self.pull = None;
        self.rebase = None;
        self.push = Some(push);
        cx.notify();
    }

    pub fn close_push(&mut self, cx: &mut Context<Self>) {
        if self.push.is_some() {
            self.push = None;
            cx.notify();
        }
    }

    pub fn open_rebase_dialog(&mut self, rebase: RebaseDialogState, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal = None;
        self.confirm = None;
        self.fetch = None;
        self.pull = None;
        self.push = None;
        self.stash = None;
        self.rebase = Some(rebase);
        cx.notify();
    }

    pub fn close_rebase(&mut self, cx: &mut Context<Self>) {
        if self.rebase.is_some() {
            self.rebase = None;
            cx.notify();
        }
    }

    pub fn open_stash_dialog(
        &mut self,
        stash_msg_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.modal = None;
        self.confirm = None;
        self.fetch = None;
        self.pull = None;
        self.push = None;
        self.rebase = None;
        self.stash = Some(StashDialogState::default());
        stash_msg_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    pub fn close_stash(&mut self, cx: &mut Context<Self>) {
        if self.stash.is_some() {
            self.stash = None;
            cx.notify();
        }
    }

    pub fn open_merge_editor(&mut self, editor: MergeEditorState, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal = None;
        self.confirm = None;
        self.fetch = None;
        self.pull = None;
        self.push = None;
        self.rebase = None;
        self.stash = None;
        self.merge_editor = Some(editor);
        cx.notify();
    }

    pub fn close_merge_editor(&mut self, cx: &mut Context<Self>) {
        if self.merge_editor.is_some() {
            self.merge_editor = None;
            cx.notify();
        }
    }

    pub fn open_remote_dialog(
        &mut self,
        dialog: RemoteDialogState,
        name_input: &Entity<InputState>,
        url_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.modal = None;
        self.confirm = None;
        self.fetch = None;
        self.pull = None;
        self.push = None;
        self.rebase = None;
        self.stash = None;
        self.show_shortcuts = false;
        self._remote_test_task = None;
        let init_name = dialog.name.clone();
        let init_url = dialog.url.clone();
        let focus_url = dialog.is_edit();
        self.remote = Some(dialog);
        name_input.update(cx, |inp, cx| {
            inp.set_value(init_name, window, cx);
            if !focus_url {
                inp.focus_handle(cx).focus(window, cx);
            }
        });
        url_input.update(cx, |inp, cx| {
            inp.set_value(init_url, window, cx);
            if focus_url {
                inp.focus_handle(cx).focus(window, cx);
            }
        });
        cx.notify();
    }

    pub fn close_remote(&mut self, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            self.remote = None;
            self._remote_test_task = None;
            cx.notify();
        }
    }

    pub fn toggle_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self.show_shortcuts {
            self.show_shortcuts = false;
            self.shortcuts_query.clear();
            self.shortcuts_needs_focus = false;
            self.shortcuts_needs_blur = true;
        } else if self.can_toggle_shortcuts() {
            self.menu = None;
            self.show_shortcuts = true;
            self.shortcuts_query.clear();
            self.shortcuts_needs_focus = true;
            self.shortcuts_needs_blur = false;
        }
        cx.notify();
    }

    pub fn close_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self.show_shortcuts {
            self.show_shortcuts = false;
            self.shortcuts_query.clear();
            self.shortcuts_needs_focus = false;
            self.shortcuts_needs_blur = true;
            cx.notify();
        }
    }

    pub fn set_shortcuts_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.shortcuts_query = query;
        cx.notify();
    }

    pub fn open_clone_dialog(
        &mut self,
        default_parent: Option<PathBuf>,
        url_input: &Entity<InputState>,
        name_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_all(cx);
        self.clone_dialog = Some(CloneDialogState::new(default_parent));
        url_input.update(cx, |inp, cx| {
            inp.set_value(String::new(), window, cx);
            inp.focus_handle(cx).focus(window, cx);
        });
        name_input.update(cx, |inp, cx| {
            inp.set_value(String::new(), window, cx);
        });
        cx.notify();
    }

    pub fn close_clone_dialog(&mut self, cx: &mut Context<Self>) {
        if self.clone_dialog.is_some() {
            self.clone_dialog = None;
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_worktree_dialog(
        &mut self,
        state: WorktreeDialogState,
        initial_base: &str,
        branch_input: &Entity<InputState>,
        base_input: &Entity<InputState>,
        folder_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = state.mode;
        self.close_all(cx);
        self.worktree_dialog = Some(state);
        branch_input.update(cx, |inp, cx| {
            inp.set_value(String::new(), window, cx);
            if mode == WorktreeCreateMode::NewBranch {
                inp.focus_handle(cx).focus(window, cx);
            }
        });
        base_input.update(cx, |inp, cx| {
            inp.set_value(initial_base.to_string(), window, cx);
            if mode == WorktreeCreateMode::Detached {
                inp.focus_handle(cx).focus(window, cx);
            }
        });
        folder_input.update(cx, |inp, cx| {
            inp.set_value(String::new(), window, cx);
        });
        cx.notify();
    }

    pub fn close_worktree_dialog(&mut self, cx: &mut Context<Self>) {
        if self.worktree_dialog.is_some() {
            self.worktree_dialog = None;
            cx.notify();
        }
    }

    pub fn open_command_palette(
        &mut self,
        palette_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_all(cx);
        self.command_palette = Some(CommandPaletteState::default());
        palette_input.update(cx, |inp, cx| {
            inp.set_value(String::new(), window, cx);
            inp.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    pub fn close_command_palette(&mut self, cx: &mut Context<Self>) {
        if self.command_palette.is_some() {
            self.command_palette = None;
            cx.notify();
        }
    }

    pub fn open_branch_switcher(
        &mut self,
        switcher_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_all(cx);
        self.branch_switcher = Some(BranchSwitcherState::default());
        switcher_input.update(cx, |inp, cx| {
            inp.set_value(String::new(), window, cx);
            inp.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    pub fn close_branch_switcher(&mut self, cx: &mut Context<Self>) {
        if self.branch_switcher.is_some() {
            self.branch_switcher = None;
            cx.notify();
        }
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.close_all(cx);
        self.show_settings = true;
        cx.notify();
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        if self.show_settings {
            self.show_settings = false;
            cx.notify();
        }
    }

    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        if self.show_settings {
            self.close_settings(cx);
        } else {
            self.open_settings(cx);
        }
    }

    pub fn toggle_activity_log(&mut self, cx: &mut Context<Self>) {
        self.show_activity_log = !self.show_activity_log;
        cx.notify();
    }

    pub fn set_activity_log_only_errors(&mut self, only_errors: bool, cx: &mut Context<Self>) {
        if self.activity_log_only_errors != only_errors {
            self.activity_log_only_errors = only_errors;
            cx.notify();
        }
    }

    pub fn open_patch_dialog(
        &mut self,
        repo_path: std::path::PathBuf,
        repo_name: String,
        cx: &mut Context<Self>,
    ) {
        self.close_all(cx);
        self.patch_dialog = Some(PatchDialogState::new(repo_path, repo_name));
        cx.notify();
    }

    pub fn close_patch_dialog(&mut self, cx: &mut Context<Self>) {
        if self.patch_dialog.is_some() {
            self.patch_dialog = None;
            cx.notify();
        }
    }

    pub fn open_repo_settings_dialog(
        &mut self,
        repo_path: std::path::PathBuf,
        repo_name: String,
        cx: &mut Context<Self>,
    ) {
        self.close_all(cx);
        self.repo_settings_dialog = Some(RepoSettingsDialogState::new_loading(repo_path, repo_name));
        cx.notify();
    }

    pub fn close_repo_settings_dialog(&mut self, cx: &mut Context<Self>) {
        if self.repo_settings_dialog.is_some() {
            self.repo_settings_dialog = None;
            cx.notify();
        }
    }

    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        if self.has_any_open() {
            self.menu = None;
            self.modal = None;
            self.confirm = None;
            self.fetch = None;
            self.pull = None;
            self.push = None;
            self.rebase = None;
            self.stash = None;
            self.merge_editor = None;
            self.remote = None;
            self.clone_dialog = None;
            self.worktree_dialog = None;
            self.patch_dialog = None;
            self.repo_settings_dialog = None;
            self.command_palette = None;
            self.branch_switcher = None;
            self.show_settings = false;
            if self.show_shortcuts {
                self.show_shortcuts = false;
                self.shortcuts_query.clear();
                self.shortcuts_needs_focus = false;
                self.shortcuts_needs_blur = true;
            }
            self._remote_test_task = None;
            cx.notify();
        }
    }
}

/// 检出分支前的脏工作区检测：按路径去重统计变更文件，有未提交更改时弹出引导弹窗
pub fn request_checkout_branch(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    branch_name: String,
    is_remote: bool,
    cx: &mut App,
) {
    let (changed_count, has_conflicts) = {
        let wt = &repo.read(cx).working_tree;
        (wt.unique_file_count(), wt.has_conflicts())
    };
    if changed_count > 0 {
        overlay.update(cx, |o, cx| {
            o.open_confirm(
                ConfirmModalKind::DirtyCheckout {
                    target: CheckoutTarget::Branch {
                        name: branch_name,
                        is_remote,
                    },
                    changed_count,
                    has_conflicts,
                },
                cx,
            );
        });
    } else {
        repo.update(cx, |r, cx| {
            r.run_checkout_branch(branch_name, is_remote, cx);
        });
    }
}

/// 检出提交前的脏工作区检测：按路径去重统计变更文件，有未提交更改时弹出引导弹窗
pub fn request_checkout_commit(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    oid: String,
    cx: &mut App,
) {
    let (changed_count, has_conflicts) = {
        let wt = &repo.read(cx).working_tree;
        (wt.unique_file_count(), wt.has_conflicts())
    };
    if changed_count > 0 {
        let short_oid: String = oid.chars().take(7).collect();
        overlay.update(cx, |o, cx| {
            o.open_confirm(
                ConfirmModalKind::DirtyCheckout {
                    target: CheckoutTarget::Commit { oid, short_oid },
                    changed_count,
                    has_conflicts,
                },
                cx,
            );
        });
    } else {
        repo.update(cx, |r, cx| r.run_checkout_commit(oid, cx));
    }
}

fn menu_divider(theme: &gpui_kit::component::theme::Theme) -> impl IntoElement {
    div().w_full().h(px(1.0)).my(px(2.5)).bg(theme.border)
}

fn menu_item(
    id: &'static str,
    label: impl Into<SharedString>,
    shortcut: Option<&'static str>,
    disabled: bool,
    danger: bool,
    theme: &gpui_kit::component::theme::Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fg = if disabled {
        theme.muted_foreground.opacity(0.45)
    } else if danger {
        rgb(0xEF4444).into()
    } else {
        theme.foreground
    };

    h_flex()
        .id(id)
        .w_full()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(4.0))
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .text_size(px(12.0))
        .text_color(fg)
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|h| h.bg(theme.secondary))
                .on_click(on_click)
        })
        .child(div().child(label.into()))
        .when_some(shortcut, |el, sc| {
            el.child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.muted_foreground)
                    .child(sc),
            )
        })
}

fn resolve_branch_upstream_ref(
    branch_name: &str,
    is_remote: bool,
    upstream: Option<&str>,
    branches: &[BranchInfo],
    remotes: &[String],
) -> (String, String, String) {
    let resolved_upstream = branches
        .iter()
        .find(|b| !b.is_remote && b.name == branch_name)
        .and_then(|b| b.upstream.clone())
        .or_else(|| upstream.map(str::to_string));
    let fallback_remote = if remotes.iter().any(|r| r == "origin") {
        "origin".to_string()
    } else {
        remotes
            .first()
            .cloned()
            .unwrap_or_else(|| "origin".to_string())
    };
    let upstream_ref = resolved_upstream.unwrap_or_else(|| {
        if is_remote {
            branch_name.to_string()
        } else {
            format!("{fallback_remote}/{branch_name}")
        }
    });
    let (remote_name, remote_branch) = upstream_ref
        .split_once('/')
        .map(|(r, b)| (r.to_string(), b.to_string()))
        .unwrap_or_else(|| (fallback_remote, branch_name.to_string()));
    (upstream_ref, remote_name, remote_branch)
}

/// 渲染浮动右键菜单（点击菜单外区域自动关闭，并自动夹紧在视口内避免裁切）
#[allow(clippy::too_many_arguments)]
pub fn render_context_menu_overlay(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    repo: &Entity<RepoState>,
    modal_input: &Entity<InputState>,
    stash_msg_input: &Entity<InputState>,
    remote_name_input: &Entity<InputState>,
    remote_url_input: &Entity<InputState>,
    worktree_branch_input: &Entity<InputState>,
    worktree_base_input: &Entity<InputState>,
    worktree_folder_input: &Entity<InputState>,
    viewport: Size<Pixels>,
    cx: &App,
) -> Option<AnyElement> {
    let menu = overlay.read(cx).menu.clone()?;
    let theme = cx.theme();
    let is_busy = repo.read(cx).is_busy;
    let overlay_bg = overlay.clone();

    let (pos, items): (Point<Pixels>, Vec<AnyElement>) = match menu {
        ContextMenuKind::Branch {
            position,
            branch_name,
            is_remote,
            is_head,
            upstream,
            current_branch,
        } => {
            let current_label = current_branch.clone().unwrap_or_else(|| "HEAD".to_string());
            let (branches, remotes, head_oid) = {
                let r = repo.read(cx);
                (r.branches.clone(), r.remotes.clone(), r.head_oid.clone())
            };
            let (upstream_ref, remote_name, remote_branch) = resolve_branch_upstream_ref(
                &branch_name,
                is_remote,
                upstream.as_deref(),
                &branches,
                &remotes,
            );
            let same_as_head = is_remote
                && head_oid.as_deref().is_some_and(|h| {
                    branches
                        .iter()
                        .find(|b| b.is_remote && b.name == branch_name)
                        .is_some_and(|b| b.target_oid == h)
                });

            let mut list: Vec<AnyElement> = Vec::new();

            // 检出分支
            let (r1, o1, bn1) = (repo.clone(), overlay.clone(), branch_name.clone());
            list.push(
                menu_item(
                    "ctx-branch-checkout",
                    if is_remote {
                        i18n::s().ctx_checkout
                    } else {
                        i18n::s().ctx_checkout_branch
                    },
                    None,
                    is_head,
                    false,
                    theme,
                    move |_, _, cx| {
                        o1.update(cx, |s, cx| s.close_menu(cx));
                        request_checkout_branch(&o1, &r1, bn1.clone(), is_remote, cx);
                    },
                )
                .into_any_element(),
            );

            if !is_head {
                let (r_cmp, o_cmp, bn_cmp, cur_lbl) = (
                    repo.clone(),
                    overlay.clone(),
                    branch_name.clone(),
                    current_label.clone(),
                );
                list.push(
                    menu_item(
                        "ctx-branch-compare-head",
                        fmt1(i18n::s().ctx_compare_with_branch_fmt, &current_label),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_cmp.update(cx, |s, cx| s.close_menu(cx));
                            r_cmp.update(cx, |r, cx| {
                                r.open_compare(
                                    "HEAD".to_string(),
                                    bn_cmp.clone(),
                                    cur_lbl.clone(),
                                    bn_cmp.clone(),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            list.push(menu_divider(theme).into_any_element());

            if !is_remote {
                // 快进到远端（仅本地分支）
                let (r2, o2, up2) = (repo.clone(), overlay.clone(), upstream_ref.clone());
                list.push(
                    menu_item(
                        "ctx-branch-ff",
                        fmt1(i18n::s().ctx_fast_forward_fmt, &upstream_ref),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o2.update(cx, |s, cx| s.close_menu(cx));
                            r2.update(cx, |r, cx| r.run_fast_forward(up2.clone(), cx));
                        },
                    )
                    .into_any_element(),
                );
            }

            // 拉取远端分支（弹出 Pull 弹窗并预填当前远端与分支）
            let (r3, o3, rn3, rb3) = (
                repo.clone(),
                overlay.clone(),
                remote_name.clone(),
                remote_branch.clone(),
            );
            list.push(
                menu_item(
                    "ctx-branch-pull",
                    if is_remote {
                        fmt1(i18n::s().ctx_pull_into_fmt, &current_label)
                    } else {
                        fmt1(i18n::s().ctx_pull_ref_fmt, &upstream_ref)
                    },
                    if is_remote { Some("Ctrl+Shift+L") } else { None },
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        let (branches, remotes) = {
                            let r = r3.read(cx);
                            (r.branches.clone(), r.remotes.clone())
                        };
                        let dialog = PullDialogState::new(
                            branches,
                            remotes,
                            Some(rn3.clone()),
                            Some(rb3.clone()),
                        );
                        o3.update(cx, |s, cx| s.open_pull_dialog(dialog, cx));
                    },
                )
                .into_any_element(),
            );

            if !is_remote {
                // 推送到远端（仅本地分支）
                let (r4, o4, rn4, bn4) = (
                    repo.clone(),
                    overlay.clone(),
                    remote_name.clone(),
                    branch_name.clone(),
                );
                list.push(
                    menu_item(
                        "ctx-branch-push",
                        fmt1(i18n::s().ctx_push_to_remote_fmt, &remote_name),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            let (branches, remotes) = {
                                let r = r4.read(cx);
                                (r.branches.clone(), r.remotes.clone())
                            };
                            let dialog = PushDialogState::new(
                                branches,
                                remotes,
                                Some(bn4.clone()),
                                Some(rn4.clone()),
                            );
                            o4.update(cx, |s, cx| s.open_push_dialog(dialog, cx));
                        },
                    )
                    .into_any_element(),
                );
            }

            list.push(menu_divider(theme).into_any_element());

            // 合并到当前分支
            let (r5, o5, bn5) = (repo.clone(), overlay.clone(), branch_name.clone());
            list.push(
                menu_item(
                    "ctx-branch-merge",
                    fmt1(i18n::s().ctx_merge_into_fmt, &current_label),
                    None,
                    is_head || same_as_head,
                    false,
                    theme,
                    move |_, _, cx| {
                        o5.update(cx, |s, cx| s.close_menu(cx));
                        r5.update(cx, |r, cx| r.run_merge_branch(bn5.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            // 变基到该分支
            let (r6, o6, bn6) = (repo.clone(), overlay.clone(), branch_name.clone());
            list.push(
                menu_item(
                    "ctx-branch-rebase",
                    fmt2(i18n::s().ctx_rebase_onto_fmt, &current_label, &branch_name),
                    None,
                    is_head || same_as_head,
                    false,
                    theme,
                    move |_, _, cx| {
                        o6.update(cx, |s, cx| s.close_menu(cx));
                        r6.update(cx, |r, cx| r.run_rebase_branch(bn6.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            // 交互式变基到该分支
            let (r6i, o6i, bn6i, cur6i) = (
                repo.clone(),
                overlay.clone(),
                branch_name.clone(),
                current_label.clone(),
            );
            list.push(
                menu_item(
                    "ctx-branch-interactive-rebase",
                    fmt2(i18n::s().ctx_interactive_rebase_onto_fmt, &current_label, &branch_name),
                    None,
                    is_head || same_as_head,
                    false,
                    theme,
                    move |_, _, cx| {
                        let repo_path = r6i.read(cx).repo_path.clone();
                        open_interactive_rebase_dialog(
                            o6i.clone(),
                            repo_path,
                            Some(bn6i.clone()),
                            bn6i.clone(),
                            cur6i.clone(),
                            cx,
                        );
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            // 新建分支
            let (o7, mi7, bn7) = (overlay.clone(), modal_input.clone(), branch_name.clone());
            list.push(
                menu_item(
                    "ctx-branch-new",
                    i18n::s().ctx_new_branch_dots,
                    Some("Ctrl+Shift+B"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o7.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewBranch {
                                    start_point: Some(bn7.clone()),
                                    base_label: fmt1(i18n::s().ctx_new_branch_from_branch_fmt, &bn7),
                                },
                                "",
                                &mi7,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            // 新建标签
            let (o8, mi8, bn8) = (overlay.clone(), modal_input.clone(), branch_name.clone());
            list.push(
                menu_item(
                    "ctx-branch-tag",
                    i18n::s().ctx_new_tag_dots,
                    Some("Ctrl+Shift+G"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o8.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewTag {
                                    target: Some(bn8.clone()),
                                    base_label: fmt1(i18n::s().ctx_new_tag_on_branch_fmt, &bn8),
                                },
                                "",
                                &mi8,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            if !is_remote {
                // 重命名（仅本地分支）
                let (o9, mi9, bn9) = (overlay.clone(), modal_input.clone(), branch_name.clone());
                list.push(
                    menu_item(
                        "ctx-branch-rename",
                        i18n::s().ctx_rename_dots,
                        Some("F2"),
                        false,
                        false,
                        theme,
                        move |_, window, cx| {
                            o9.update(cx, |s, cx| {
                                s.open_modal(
                                    InputModalKind::RenameBranch {
                                        old_name: bn9.clone(),
                                    },
                                    &bn9,
                                    &mi9,
                                    window,
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );

                // 删除本地分支（非 HEAD，弹二次确认防误删）
                let (o10, bn10) = (overlay.clone(), branch_name.clone());
                list.push(
                    menu_item(
                        "ctx-branch-delete",
                        i18n::s().ctx_delete_branch_dots,
                        Some("Delete"),
                        is_head,
                        true,
                        theme,
                        move |_, _, cx| {
                            o10.update(cx, |s, cx| {
                                s.open_confirm(
                                    ConfirmModalKind::DeleteBranch {
                                        branch_name: bn10.clone(),
                                    },
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            } else {
                // 删除远端分支（弹二次确认防误删）
                let (o10, rn10, rb10, full10) = (
                    overlay.clone(),
                    remote_name.clone(),
                    remote_branch.clone(),
                    branch_name.clone(),
                );
                list.push(
                    menu_item(
                        "ctx-branch-delete-remote",
                        i18n::s().ctx_delete_remote_branch_dots,
                        Some("Delete"),
                        false,
                        true,
                        theme,
                        move |_, _, cx| {
                            o10.update(cx, |s, cx| {
                                s.open_confirm(
                                    ConfirmModalKind::DeleteRemoteBranch {
                                        remote: rn10.clone(),
                                        branch: rb10.clone(),
                                        full_name: full10.clone(),
                                    },
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            list.push(menu_divider(theme).into_any_element());

            // 复制分支名
            let (r11, o11, bn11) = (repo.clone(), overlay.clone(), branch_name.clone());
            list.push(
                menu_item(
                    "ctx-branch-copy",
                    i18n::s().ctx_copy_branch_name,
                    Some("Ctrl+C"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o11.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(bn11.clone()));
                        r11.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().ctx_copied_branch_name_fmt, &bn11),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            (position, list)
        }
        ContextMenuKind::Commit {
            position,
            oid,
            short_oid,
            summary,
            author,
            timestamp,
            current_branch,
        } => {
            let current_label = current_branch.unwrap_or_else(|| "HEAD".to_string());
            let pinned_compare = repo.read(cx).compare_pin.clone();
            let mut list: Vec<AnyElement> = Vec::new();

            // 对比差异（设为对比基准 / 与已固定基准对比 / 与当前 HEAD 对比）
            let (r_pin, o_pin, oid_pin, short_pin) =
                (repo.clone(), overlay.clone(), oid.clone(), short_oid.clone());
            list.push(
                menu_item(
                    "ctx-commit-pin-compare",
                    fmt1(i18n::s().ctx_pin_compare_base_fmt, &short_oid),
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_pin.update(cx, |s, cx| s.close_menu(cx));
                        r_pin.update(cx, |r, cx| {
                            r.pin_compare_base(
                                CompareTarget {
                                    label: short_pin.clone(),
                                    oid: oid_pin.clone(),
                                },
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            if let Some(pin) = pinned_compare {
                if pin.oid != oid {
                    let (r_cmp2, o_cmp2, oid_cmp2, short_cmp2) =
                        (repo.clone(), overlay.clone(), oid.clone(), short_oid.clone());
                    let pin_label = pin.label.clone();
                    let pin_oid = pin.oid.clone();
                    list.push(
                        menu_item(
                            "ctx-commit-compare-pinned",
                            fmt1(i18n::s().ctx_compare_with_base_fmt, &pin_label),
                            None,
                            false,
                            false,
                            theme,
                            move |_, _, cx| {
                                o_cmp2.update(cx, |s, cx| s.close_menu(cx));
                                r_cmp2.update(cx, |r, cx| {
                                    r.open_compare(
                                        pin_oid.clone(),
                                        oid_cmp2.clone(),
                                        pin_label.clone(),
                                        short_cmp2.clone(),
                                        cx,
                                    );
                                });
                            },
                        )
                        .into_any_element(),
                    );
                }
            }
            let (r_cmph, o_cmph, oid_cmph, short_cmph, cur_lbl_h) = (
                repo.clone(),
                overlay.clone(),
                oid.clone(),
                short_oid.clone(),
                current_label.clone(),
            );
            list.push(
                menu_item(
                    "ctx-commit-compare-head",
                    fmt1(i18n::s().ctx_compare_with_cur_fmt, &current_label),
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cmph.update(cx, |s, cx| s.close_menu(cx));
                        r_cmph.update(cx, |r, cx| {
                            r.open_compare(
                                oid_cmph.clone(),
                                "HEAD".to_string(),
                                short_cmph.clone(),
                                cur_lbl_h.clone(),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());

            // 基于此提交新建分支
            let (o1, mi1, oid1, short1) = (
                overlay.clone(),
                modal_input.clone(),
                oid.clone(),
                short_oid.clone(),
            );
            list.push(
                menu_item(
                    "ctx-commit-new-branch",
                    i18n::s().ctx_new_branch_dots,
                    Some("Ctrl+Shift+B"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewBranch {
                                    start_point: Some(oid1.clone()),
                                    base_label: fmt1(i18n::s().ctx_new_branch_from_commit_fmt, &short1),
                                },
                                "",
                                &mi1,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            // 新建标签
            let (o2, mi2, oid2, short2) = (
                overlay.clone(),
                modal_input.clone(),
                oid.clone(),
                short_oid.clone(),
            );
            list.push(
                menu_item(
                    "ctx-commit-new-tag",
                    i18n::s().ctx_new_tag_dots,
                    Some("Ctrl+Shift+G"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o2.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewTag {
                                    target: Some(oid2.clone()),
                                    base_label: fmt1(i18n::s().ctx_new_tag_on_commit_fmt, &short2),
                                },
                                "",
                                &mi2,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            // 重置当前分支到此提交（弹二次确认防误操作）
            let (o3, oid3, short3, br3) = (
                overlay.clone(),
                oid.clone(),
                short_oid.clone(),
                current_label.clone(),
            );
            list.push(
                menu_item(
                    "ctx-commit-reset",
                    fmt1(i18n::s().ctx_reset_mixed_here_fmt, &current_label),
                    None,
                    false,
                    true,
                    theme,
                    move |_, _, cx| {
                        o3.update(cx, |s, cx| {
                            s.open_confirm(
                                ConfirmModalKind::ResetCommit {
                                    oid: oid3.clone(),
                                    short_oid: short3.clone(),
                                    branch_label: br3.clone(),
                                },
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            // 交互式变基（从该提交的父提交起，包含该提交本身）
            let (r3i, o3i, oid3i, short3i, br3i) = (
                repo.clone(),
                overlay.clone(),
                oid.clone(),
                short_oid.clone(),
                current_label.clone(),
            );
            list.push(
                menu_item(
                    "ctx-commit-interactive-rebase",
                    fmt1(i18n::s().ctx_interactive_rebase_commit_fmt, &short_oid),
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        let (repo_path, first_parent) = {
                            let r = r3i.read(cx);
                            let parent = r
                                .commits
                                .iter()
                                .find(|c| c.oid == oid3i)
                                .and_then(|c| c.parents.first().cloned());
                            (r.repo_path.clone(), parent)
                        };
                        let onto_label = if first_parent.is_some() {
                            fmt1(i18n::s().ctx_rebase_onto_parent_fmt, &short3i)
                        } else {
                            fmt1(i18n::s().ctx_rebase_onto_root_fmt, &short3i)
                        };
                        open_interactive_rebase_dialog(
                            o3i.clone(),
                            repo_path,
                            first_parent,
                            onto_label,
                            br3i.clone(),
                            cx,
                        );
                    },
                )
                .into_any_element(),
            );

            // 检出此提交
            let (r4, o4, oid4) = (repo.clone(), overlay.clone(), oid.clone());
            list.push(
                menu_item(
                    "ctx-commit-checkout",
                    i18n::s().ctx_checkout_commit_detached,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o4.update(cx, |s, cx| s.close_menu(cx));
                        request_checkout_commit(&o4, &r4, oid4.clone(), cx);
                    },
                )
                .into_any_element(),
            );

            // 遴选此提交 (Cherry-pick)
            let (r5, o5, oid5) = (repo.clone(), overlay.clone(), oid.clone());
            list.push(
                menu_item(
                    "ctx-commit-cherry-pick",
                    i18n::s().ctx_cherry_pick_commit,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o5.update(cx, |s, cx| s.close_menu(cx));
                        r5.update(cx, |r, cx| r.run_cherry_pick(oid5.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            // 撤销此提交 (Revert)
            let (r6, o6, oid6) = (repo.clone(), overlay.clone(), oid.clone());
            list.push(
                menu_item(
                    "ctx-commit-revert",
                    i18n::s().ctx_revert_commit,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o6.update(cx, |s, cx| s.close_menu(cx));
                        r6.update(cx, |r, cx| r.run_revert_commit(oid6.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            // 导出为 Patch 文件
            let (r_ep, o_ep, oid_ep, short_ep, sum_ep) = (
                repo.clone(),
                overlay.clone(),
                oid.clone(),
                short_oid.clone(),
                summary.clone(),
            );
            list.push(
                menu_item(
                    "ctx-commit-export-patch",
                    i18n::s().ctx_export_commit_patch,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_ep.update(cx, |s, cx| s.close_menu(cx));
                        trigger_export_commit_patch(
                            r_ep.clone(),
                            oid_ep.clone(),
                            short_ep.clone(),
                            sum_ep.clone(),
                            cx,
                        );
                    },
                )
                .into_any_element(),
            );

            // 复制 Commit SHA
            let (r7, o7, oid7, short7) = (
                repo.clone(),
                overlay.clone(),
                oid.clone(),
                short_oid.clone(),
            );
            list.push(
                menu_item(
                    "ctx-commit-copy-sha",
                    i18n::s().ctx_copy_commit_sha,
                    Some("Ctrl+C"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o7.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(oid7.clone()));
                        r7.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().diff_copied_sha_fmt, &short7),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            // 复制提交信息
            let (r8, o8) = (repo.clone(), overlay.clone());
            let dt = DateTime::from_timestamp(timestamp, 0)
                .map(|utc| {
                    let local: DateTime<Local> = utc.with_timezone(&Local);
                    local.format("%Y-%m-%d %H:%M:%S").to_string()
                })
                .unwrap_or_default();
            let info_text = format!("{oid}\nAuthor: {author}\nDate: {dt}\n\n{summary}");
            list.push(
                menu_item(
                    "ctx-commit-copy-info",
                    i18n::s().diff_copy_commit_msg,
                    Some("Ctrl+Shift+C"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o8.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(info_text.clone()));
                        r8.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                i18n::s().ctx_copied_commit_msg_clipboard,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            if let Some(web_url) = preferred_commit_web_url(&repo.read(cx).remote_urls, &oid) {
                list.push(menu_divider(theme).into_any_element());
                let (r_web, o_web, u_web) = (repo.clone(), overlay.clone(), web_url.clone());
                list.push(
                    menu_item(
                        "ctx-commit-open-browser",
                        i18n::s().ctx_open_commit_in_browser,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_web.update(cx, |s, cx| s.close_menu(cx));
                            r_web.update(cx, |r, cx| {
                                r.run_open_remote_in_browser(u_web.clone(), cx);
                            });
                        },
                    )
                    .into_any_element(),
                );
                let (r_link, o_link, u_link) = (repo.clone(), overlay.clone(), web_url);
                list.push(
                    menu_item(
                        "ctx-commit-copy-link",
                        i18n::s().ctx_copy_commit_link,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_link.update(cx, |s, cx| s.close_menu(cx));
                            cx.write_to_clipboard(ClipboardItem::new_string(u_link.clone()));
                            r_link.update(cx, |r, cx| {
                                r.show_feedback(
                                    StatusBannerKind::Success,
                                    i18n::s().diff_copied_link,
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            (position, list)
        }
        ContextMenuKind::BranchesHeader { position } => {
            let current_sort = repo.read(cx).branch_sort;
            let mut list: Vec<AnyElement> = Vec::new();
            let (o1, mi1) = (overlay.clone(), modal_input.clone());
            list.push(
                menu_item(
                    "ctx-hdr-new-branch",
                    i18n::s().ctx_new_branch_dots,
                    Some("Ctrl+Shift+B"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewBranch {
                                    start_point: None,
                                    base_label: i18n::s().toolbar_new_branch_base.to_string(),
                                },
                                "",
                                &mi1,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());
            list.push(
                div()
                    .px(px(12.0))
                    .py(px(3.0))
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .child(i18n::s().ctx_sort_branches_label)
                    .into_any_element(),
            );
            for (id, label, ord) in [
                ("ctx-bsort-asc", i18n::s().ctx_sort_alpha_asc, SortOrder::AlphaAsc),
                ("ctx-bsort-desc", i18n::s().ctx_sort_alpha_desc, SortOrder::AlphaDesc),
                ("ctx-bsort-recent", i18n::s().ctx_sort_recent, SortOrder::Recent),
            ] {
                let (r, o) = (repo.clone(), overlay.clone());
                let prefix = if current_sort == ord { "✓ " } else { "   " };
                list.push(
                    menu_item(
                        id,
                        format!("{prefix}{label}"),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            r.update(cx, |r, cx| {
                                r.set_branch_sort(ord, cx);
                                r.show_feedback(
                                    StatusBannerKind::Success,
                                    fmt1(i18n::s().ctx_sorted_branches_fmt, label),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
            (position, list)
        }
        ContextMenuKind::RemotesHeader { position } => {
            let current_sort = repo.read(cx).branch_sort;
            let mut list: Vec<AnyElement> = Vec::new();
            let (o1, rni1, rui1) = (
                overlay.clone(),
                remote_name_input.clone(),
                remote_url_input.clone(),
            );
            list.push(
                menu_item(
                    "ctx-hdr-add-remote",
                    i18n::s().ctx_add_remote_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_remote_dialog(
                                RemoteDialogState::new_add(),
                                &rni1,
                                &rui1,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            let (r2, o2) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-hdr-fetch-all",
                    i18n::s().ctx_fetch_all_remotes,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o2.update(cx, |s, cx| s.close_menu(cx));
                        r2.update(cx, |r, cx| r.run_fetch(cx));
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());
            list.push(
                div()
                    .px(px(12.0))
                    .py(px(3.0))
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .child(i18n::s().ctx_sort_branches_label)
                    .into_any_element(),
            );
            for (id, label, ord) in [
                ("ctx-rsort-asc", i18n::s().ctx_sort_alpha_asc, SortOrder::AlphaAsc),
                ("ctx-rsort-desc", i18n::s().ctx_sort_alpha_desc, SortOrder::AlphaDesc),
                ("ctx-rsort-recent", i18n::s().ctx_sort_recent, SortOrder::Recent),
            ] {
                let (r, o) = (repo.clone(), overlay.clone());
                let prefix = if current_sort == ord { "✓ " } else { "   " };
                list.push(
                    menu_item(
                        id,
                        format!("{prefix}{label}"),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            r.update(cx, |r, cx| {
                                r.set_branch_sort(ord, cx);
                                r.show_feedback(
                                    StatusBannerKind::Success,
                                    fmt1(i18n::s().ctx_sorted_branches_fmt, label),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
            (position, list)
        }
        ContextMenuKind::RemoteItem {
            position,
            remote_name,
            url,
        } => {
            let (branches, remotes) = {
                let r = repo.read(cx);
                (r.branches.clone(), r.remotes.clone())
            };
            let web_url = remote_url_to_web_url(&url);
            let mut list: Vec<AnyElement> = Vec::new();

            let (o1, rn1) = (overlay.clone(), remote_name.clone());
            list.push(
                menu_item(
                    "ctx-remote-fetch",
                    fmt1(i18n::s().ctx_fetch_remote_fmt, &remote_name),
                    Some("Ctrl+Shift+F"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_fetch_dialog(
                                FetchDialogState::new(
                                    branches.clone(),
                                    remotes.clone(),
                                    Some(rn1.clone()),
                                ),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());

            let (o2, rni2, rui2, rn2, url2) = (
                overlay.clone(),
                remote_name_input.clone(),
                remote_url_input.clone(),
                remote_name.clone(),
                url.clone(),
            );
            list.push(
                menu_item(
                    "ctx-remote-edit",
                    fmt1(i18n::s().ctx_edit_remote_fmt, &remote_name),
                    None,
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o2.update(cx, |s, cx| {
                            s.open_remote_dialog(
                                RemoteDialogState::new_edit(rn2.clone(), url2.clone()),
                                &rni2,
                                &rui2,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            let (o3, rn3) = (overlay.clone(), remote_name.clone());
            list.push(
                menu_item(
                    "ctx-remote-delete",
                    fmt1(i18n::s().ctx_delete_remote_fmt, &remote_name),
                    None,
                    false,
                    true,
                    theme,
                    move |_, _, cx| {
                        o3.update(cx, |s, cx| {
                            s.open_confirm(
                                ConfirmModalKind::DeleteRemote { name: rn3.clone() },
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            if let Some(web) = web_url {
                let (o4, r4) = (overlay.clone(), repo.clone());
                list.push(
                    menu_item(
                        "ctx-remote-open-browser",
                        i18n::s().ctx_view_in_browser,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o4.update(cx, |s, cx| s.close_menu(cx));
                            r4.update(cx, |r, cx| r.run_open_remote_in_browser(web.clone(), cx));
                        },
                    )
                    .into_any_element(),
                );
            }

            let (o5, rni5, rui5) = (
                overlay.clone(),
                remote_name_input.clone(),
                remote_url_input.clone(),
            );
            list.push(
                menu_item(
                    "ctx-remote-add-new",
                    i18n::s().ctx_add_remote_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o5.update(cx, |s, cx| {
                            s.open_remote_dialog(
                                RemoteDialogState::new_add(),
                                &rni5,
                                &rui5,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            let (o6, r6, url6) = (overlay.clone(), repo.clone(), url.clone());
            list.push(
                menu_item(
                    "ctx-remote-copy-url",
                    i18n::s().ctx_copy_remote_url,
                    None,
                    url.trim().is_empty(),
                    false,
                    theme,
                    move |_, _, cx| {
                        o6.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(url6.clone()));
                        r6.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().ctx_copied_remote_url_fmt, &url6),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            (position, list)
        }
        ContextMenuKind::TagsHeader { position } => {
            let current_sort = repo.read(cx).tag_sort;
            let mut list: Vec<AnyElement> = Vec::new();
            let (o1, mi1) = (overlay.clone(), modal_input.clone());
            list.push(
                menu_item(
                    "ctx-hdr-new-tag",
                    i18n::s().ctx_new_tag_dots,
                    Some("Ctrl+Shift+G"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewTag {
                                    target: None,
                                    base_label: i18n::s().ctx_new_tag_on_head.to_string(),
                                },
                                "",
                                &mi1,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());
            list.push(
                div()
                    .px(px(12.0))
                    .py(px(3.0))
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .child(i18n::s().ctx_sort_tags_label)
                    .into_any_element(),
            );
            for (id, label, ord) in [
                ("ctx-tsort-asc", i18n::s().ctx_sort_alpha_asc, SortOrder::AlphaAsc),
                ("ctx-tsort-desc", i18n::s().ctx_sort_alpha_desc, SortOrder::AlphaDesc),
                ("ctx-tsort-recent", i18n::s().ctx_sort_recent, SortOrder::Recent),
            ] {
                let (r, o) = (repo.clone(), overlay.clone());
                let prefix = if current_sort == ord { "✓ " } else { "   " };
                list.push(
                    menu_item(
                        id,
                        format!("{prefix}{label}"),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            r.update(cx, |r, cx| {
                                r.set_tag_sort(ord, cx);
                                r.show_feedback(
                                    StatusBannerKind::Success,
                                    fmt1(i18n::s().ctx_sorted_tags_fmt, label),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
            (position, list)
        }
        ContextMenuKind::TagItem {
            position,
            tag_name,
            oid,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let (r1, o1, oid1) = (repo.clone(), overlay.clone(), oid.clone());
            list.push(
                menu_item(
                    "ctx-tag-checkout",
                    i18n::s().ctx_checkout_tag_detached,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o1.update(cx, |s, cx| s.close_menu(cx));
                        request_checkout_commit(&o1, &r1, oid1.clone(), cx);
                    },
                )
                .into_any_element(),
            );
            let (o2, mi2, tn2) = (overlay.clone(), modal_input.clone(), tag_name.clone());
            list.push(
                menu_item(
                    "ctx-tag-new-branch",
                    i18n::s().ctx_new_branch_from_tag_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o2.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewBranch {
                                    start_point: Some(tn2.clone()),
                                    base_label: fmt1(i18n::s().ctx_new_branch_from_tag_fmt, &tn2),
                                },
                                "",
                                &mi2,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            let (r3, o3, tn3) = (repo.clone(), overlay.clone(), tag_name.clone());
            list.push(
                menu_item(
                    "ctx-tag-push",
                    i18n::s().ctx_push_tag_origin,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o3.update(cx, |s, cx| s.close_menu(cx));
                        r3.update(cx, |r, cx| {
                            r.run_push_tag("origin".to_string(), tn3.clone(), cx)
                        });
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());
            let (o4, tn4) = (overlay.clone(), tag_name.clone());
            list.push(
                menu_item(
                    "ctx-tag-delete",
                    i18n::s().ctx_delete_local_tag_dots,
                    Some("Delete"),
                    false,
                    true,
                    theme,
                    move |_, _, cx| {
                        o4.update(cx, |s, cx| {
                            s.open_confirm(
                                ConfirmModalKind::DeleteTag {
                                    tag_name: tn4.clone(),
                                },
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            let (r5, o5, tn5) = (repo.clone(), overlay.clone(), tag_name.clone());
            list.push(
                menu_item(
                    "ctx-tag-copy",
                    i18n::s().ctx_copy_tag_name,
                    Some("Ctrl+C"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o5.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(tn5.clone()));
                        r5.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().ctx_copied_tag_name_fmt, &tn5),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            (position, list)
        }
        ContextMenuKind::ConflictedFile { position, path } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let (r_open, o_open, p_open) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-conflict-open-editor",
                    i18n::s().ctx_open_3way_editor,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_open.update(cx, |s, cx| s.close_menu(cx));
                        open_merge_conflict_editor(&o_open, &r_open, p_open.clone(), cx);
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());

            let (r_ours, o_ours, p_ours) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-conflict-ours",
                    i18n::s().ctx_use_ours_and_stage,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_ours.update(cx, |s, cx| s.close_menu(cx));
                        r_ours.update(cx, |r, cx| r.run_resolve_conflict_ours(p_ours.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            let (r_theirs, o_theirs, p_theirs) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-conflict-theirs",
                    i18n::s().ctx_use_theirs_and_stage,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_theirs.update(cx, |s, cx| s.close_menu(cx));
                        r_theirs.update(cx, |r, cx| {
                            r.run_resolve_conflict_theirs(p_theirs.clone(), cx)
                        });
                    },
                )
                .into_any_element(),
            );

            let (r_del, o_del, p_del) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-conflict-delete",
                    i18n::s().ctx_delete_conflict_and_stage,
                    None,
                    false,
                    true,
                    theme,
                    move |_, _, cx| {
                        o_del.update(cx, |s, cx| s.close_menu(cx));
                        r_del.update(cx, |r, cx| r.run_resolve_conflict_delete(p_del.clone(), cx));
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());

            let (r_open_def, o_open_def, p_open_def) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-conflict-open-default",
                    i18n::s().ctx_open_default_app,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_open_def.update(cx, |s, cx| s.close_menu(cx));
                        r_open_def.update(cx, |r, cx| {
                            r.run_open_file_in_default_app(p_open_def.clone(), cx);
                        });
                    },
                )
                .into_any_element(),
            );

            let (r_exp, o_exp, p_exp) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-conflict-explorer",
                    i18n::s().ctx_reveal_in_file_explorer,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_exp.update(cx, |s, cx| s.close_menu(cx));
                        r_exp.update(cx, |r, cx| r.run_reveal_in_explorer(p_exp.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            (position, list)
        }
        ContextMenuKind::CommitFile {
            position,
            path,
            commit_oid,
            in_file_tree,
            is_deleted,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let repo_root = repo.read(cx).repo_path.clone();

            // 打开文件（使用系统默认程序）
            let (r_open, o_open, p_open) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-cf-open",
                    i18n::s().ctx_open_file,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_open.update(cx, |s, cx| s.close_menu(cx));
                        r_open.update(cx, |r, cx| r.run_open_file_in_default_app(p_open.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            // 在文件资源管理器中显示
            let (r_exp, o_exp, p_exp) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-cf-explorer",
                    i18n::s().ctx_reveal_in_file_explorer,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_exp.update(cx, |s, cx| s.close_menu(cx));
                        r_exp.update(cx, |r, cx| r.run_reveal_in_explorer(p_exp.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            // 查看文件历史
            let (r_fh, o_fh, p_fh) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-cf-history",
                    i18n::s().ctx_view_file_history_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_fh.update(cx, |s, cx| s.close_menu(cx));
                        r_fh.update(cx, |r, cx| {
                            r.open_file_inspector(p_fh.clone(), None, FileInspectorMode::History, cx);
                        });
                    },
                )
                .into_any_element(),
            );

            // 逐行追溯 (Git Blame)
            let (r_bl, o_bl, p_bl, oid_bl) = (
                repo.clone(),
                overlay.clone(),
                path.clone(),
                commit_oid.clone(),
            );
            list.push(
                menu_item(
                    "ctx-cf-blame",
                    i18n::s().ctx_view_blame_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_bl.update(cx, |s, cx| s.close_menu(cx));
                        r_bl.update(cx, |r, cx| {
                            r.open_file_inspector(
                                p_bl.clone(),
                                Some(oid_bl.clone()),
                                FileInspectorMode::Blame,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            if !in_file_tree {
                let (r_tree, o_tree, p_tree) = (repo.clone(), overlay.clone(), path.clone());
                list.push(
                    menu_item(
                        "ctx-cf-tree",
                        i18n::s().ctx_show_in_file_tree,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_tree.update(cx, |s, cx| s.close_menu(cx));
                            r_tree.update(cx, |r, cx| r.show_file_in_commit_tree(p_tree.clone(), cx));
                        },
                    )
                    .into_any_element(),
                );
            }

            list.push(menu_divider(theme).into_any_element());

            // 复制相对路径
            let (r_cp, o_cp, p_cp) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-cf-copy-rel",
                    i18n::s().ctx_copy_rel_path,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cp.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(p_cp.clone()));
                        r_cp.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().feedback_copied_path_fmt, &p_cp),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            // 复制完整路径
            let full_path = repo_root
                .join(path.replace('/', "\\"))
                .display()
                .to_string();
            let (r_cf, o_cf) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-cf-copy-full",
                    i18n::s().ctx_copy_full_path,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cf.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(full_path.clone()));
                        r_cf.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().ctx_copied_full_path_fmt, &full_path),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            // 复制该提交快照中的文件文本内容
            let (r_cc, o_cc, oid_cc, p_cc) = (
                repo.clone(),
                overlay.clone(),
                commit_oid.clone(),
                path.clone(),
            );
            list.push(
                menu_item(
                    "ctx-cf-copy-content",
                    if is_deleted {
                        i18n::s().ctx_copy_deleted_file_content
                    } else {
                        i18n::s().ctx_copy_file_content
                    },
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cc.update(cx, |s, cx| s.close_menu(cx));
                        r_cc.update(cx, |r, cx| {
                            r.run_copy_commit_file_content(oid_cc.clone(), p_cc.clone(), cx);
                        });
                    },
                )
                .into_any_element(),
            );

            // 将该提交快照中的文件另存为（已删除文件自动读取删除前父提交版本）
            let (r_sa, o_sa, oid_sa, p_sa) = (
                repo.clone(),
                overlay.clone(),
                commit_oid.clone(),
                path.clone(),
            );
            let suggested_name = path.rsplit('/').next().unwrap_or(&path).to_string();
            list.push(
                menu_item(
                    "ctx-cf-save-as",
                    if is_deleted {
                        i18n::s().ctx_save_deleted_as_dots
                    } else {
                        i18n::s().ctx_save_as_dots
                    },
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_sa.update(cx, |s, cx| s.close_menu(cx));
                        let repo_dir = r_sa.read(cx).repo_path.clone();
                        let receiver = cx.prompt_for_new_path(&repo_dir, Some(&suggested_name));
                        let repo_handle = r_sa.clone();
                        let oid_save = oid_sa.clone();
                        let path_save = p_sa.clone();
                        cx.spawn(async move |cx| {
                            if let Ok(Ok(Some(dest))) = receiver.await {
                                let _ = repo_handle.update(cx, |r, cx| {
                                    r.run_save_commit_file_as(
                                        oid_save.clone(),
                                        path_save.clone(),
                                        dest,
                                        cx,
                                    );
                                });
                            }
                        })
                        .detach();
                    },
                )
                .into_any_element(),
            );

            (position, list)
        }
        ContextMenuKind::WorkingTreeItem {
            position,
            rel_path,
            is_dir,
            staged,
            items: target_items,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let file_count = target_items.len();
            let target_paths: Vec<String> = target_items.iter().map(|(p, _)| p.clone()).collect();
            let leaf_name = rel_path.rsplit('/').next().unwrap_or(&rel_path).to_string();
            let repo_root = repo.read(cx).repo_path.clone();

            if !is_dir {
                let (r_open, o_open, rp_open) = (repo.clone(), overlay.clone(), rel_path.clone());
                list.push(
                    menu_item(
                        "ctx-wt-open-default",
                        i18n::s().ctx_open_default_app,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_open.update(cx, |s, cx| s.close_menu(cx));
                            r_open.update(cx, |r, cx| {
                                r.run_open_file_in_default_app(rp_open.clone(), cx);
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            // 在文件资源管理器中显示
            let (r_exp, o_exp, rp_exp) = (repo.clone(), overlay.clone(), rel_path.clone());
            list.push(
                menu_item(
                    "ctx-wt-explorer",
                    i18n::s().ctx_reveal_in_file_explorer,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_exp.update(cx, |s, cx| s.close_menu(cx));
                        r_exp.update(cx, |r, cx| r.run_reveal_in_explorer(rp_exp.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            if !is_dir {
                let (r_fh, o_fh, rp_fh) = (repo.clone(), overlay.clone(), rel_path.clone());
                list.push(
                    menu_item(
                        "ctx-wt-file-history",
                        i18n::s().ctx_view_file_history,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_fh.update(cx, |s, cx| s.close_menu(cx));
                            r_fh.update(cx, |r, cx| {
                                r.open_file_inspector(
                                    rp_fh.clone(),
                                    None,
                                    FileInspectorMode::History,
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
                let (r_bl, o_bl, rp_bl) = (repo.clone(), overlay.clone(), rel_path.clone());
                list.push(
                    menu_item(
                        "ctx-wt-file-blame",
                        i18n::s().ctx_view_git_blame,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_bl.update(cx, |s, cx| s.close_menu(cx));
                            r_bl.update(cx, |r, cx| {
                                r.open_file_inspector(
                                    rp_bl.clone(),
                                    None,
                                    FileInspectorMode::Blame,
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            list.push(menu_divider(theme).into_any_element());

            // 暂存 / 取消暂存（单文件或整个文件夹）
            let (r_stg, o_stg, paths_stg, rp_stg) = (
                repo.clone(),
                overlay.clone(),
                target_paths.clone(),
                rel_path.clone(),
            );
            let stg_label = if staged {
                if is_dir {
                    fmt1(i18n::s().ctx_unstage_folder_fmt, file_count)
                } else {
                    i18n::s().diff_hunk_unstage.to_string()
                }
            } else if is_dir {
                fmt1(i18n::s().ctx_stage_folder_fmt, file_count)
            } else {
                i18n::s().ctx_stage_short.to_string()
            };
            list.push(
                menu_item(
                    "ctx-wt-toggle-stage",
                    stg_label,
                    Some(i18n::s().ctx_dblclick_shortcut),
                    target_paths.is_empty(),
                    false,
                    theme,
                    move |_, _, cx| {
                        o_stg.update(cx, |s, cx| s.close_menu(cx));
                        if staged {
                            let lbl = fmt1(i18n::s().changes_unstage_file_fmt, &rp_stg);
                            r_stg.update(cx, |r, cx| r.run_unstage_paths(paths_stg.clone(), lbl, cx));
                        } else {
                            let lbl = fmt1(i18n::s().changes_stage_file_fmt, &rp_stg);
                            r_stg.update(cx, |r, cx| r.run_stage_paths(paths_stg.clone(), lbl, cx));
                        }
                    },
                )
                .into_any_element(),
            );

            // 丢弃更改（未暂存项，弹二次确认防误删）
            if !staged {
                let (o_dis, items_dis, rp_dis) =
                    (overlay.clone(), target_items.clone(), rel_path.clone());
                let dis_label = if is_dir {
                    fmt1(i18n::s().ctx_discard_folder_fmt, file_count)
                } else {
                    i18n::s().ctx_discard_changes_dots.to_string()
                };
                list.push(
                    menu_item(
                        "ctx-wt-discard",
                        dis_label,
                        Some("Delete"),
                        target_items.is_empty(),
                        true,
                        theme,
                        move |_, _, cx| {
                            o_dis.update(cx, |s, cx| {
                                if items_dis.len() == 1 && !is_dir {
                                    let (p, u) = items_dis[0].clone();
                                    s.open_confirm(
                                        ConfirmModalKind::DiscardFile {
                                            path: p,
                                            is_untracked: u,
                                        },
                                        cx,
                                    );
                                } else {
                                    s.open_confirm(
                                        ConfirmModalKind::DiscardPaths {
                                            label: rp_dis.clone(),
                                            items: items_dis.clone(),
                                        },
                                        cx,
                                    );
                                }
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            // 全部暂存 / 全部取消暂存
            let (r_all, o_all) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-wt-stage-all",
                    if staged { i18n::s().ctx_unstage_all_full } else { i18n::s().changes_stage_all },
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_all.update(cx, |s, cx| s.close_menu(cx));
                        if staged {
                            r_all.update(cx, |r, cx| r.run_unstage_all(cx));
                        } else {
                            r_all.update(cx, |r, cx| r.run_stage_all(cx));
                        }
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            // 忽略文件或文件夹（写入 .gitignore）
            let ignore_pattern = if is_dir {
                format!("{rel_path}/")
            } else {
                rel_path.clone()
            };
            let (r_ign, o_ign, pat_ign) = (repo.clone(), overlay.clone(), ignore_pattern.clone());
            list.push(
                menu_item(
                    "ctx-wt-ignore-exact",
                    if is_dir {
                        fmt1(i18n::s().ctx_ignore_folder_fmt, &leaf_name)
                    } else {
                        fmt1(i18n::s().ctx_ignore_file_fmt, &leaf_name)
                    },
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_ign.update(cx, |s, cx| s.close_menu(cx));
                        r_ign.update(cx, |r, cx| r.run_add_to_gitignore(pat_ign.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            if !is_dir {
                if let Some((_, ext)) = leaf_name.rsplit_once('.') {
                    if !ext.is_empty() && ext != leaf_name {
                        let ext_pat = format!("*.{ext}");
                        let (r_ext, o_ext, pat_ext) =
                            (repo.clone(), overlay.clone(), ext_pat.clone());
                        list.push(
                            menu_item(
                                "ctx-wt-ignore-ext",
                                fmt1(i18n::s().ctx_ignore_ext_fmt, &ext_pat),
                                None,
                                false,
                                false,
                                theme,
                                move |_, _, cx| {
                                    o_ext.update(cx, |s, cx| s.close_menu(cx));
                                    r_ext.update(cx, |r, cx| {
                                        r.run_add_to_gitignore(pat_ext.clone(), cx)
                                    });
                                },
                            )
                            .into_any_element(),
                        );
                    }
                }
            }

            list.push(menu_divider(theme).into_any_element());

            // 储藏此文件 / 此文件夹
            let (r_stash, o_stash, paths_stash, rp_stash) = (
                repo.clone(),
                overlay.clone(),
                target_paths.clone(),
                rel_path.clone(),
            );
            list.push(
                menu_item(
                    "ctx-wt-stash",
                    fmt1(i18n::s().ctx_stash_files_fmt, file_count),
                    None,
                    target_paths.is_empty(),
                    false,
                    theme,
                    move |_, _, cx| {
                        o_stash.update(cx, |s, cx| s.close_menu(cx));
                        let lbl = fmt2(i18n::s().ctx_stash_folder_lbl_fmt, &rp_stash, file_count);
                        r_stash.update(cx, |r, cx| r.run_stash_paths(paths_stash.clone(), lbl, cx));
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            // 复制相对路径
            let (r_cp1, o_cp1, rp_cp1) = (repo.clone(), overlay.clone(), rel_path.clone());
            list.push(
                menu_item(
                    "ctx-wt-copy-rel",
                    i18n::s().ctx_copy_rel_path,
                    Some("Ctrl+C"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cp1.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(rp_cp1.clone()));
                        r_cp1.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().feedback_copied_path_fmt, &rp_cp1),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            // 复制完整路径
            let full_str = repo_root
                .join(rel_path.replace('/', "\\"))
                .display()
                .to_string();
            let (r_cp2, o_cp2, full_cp2) = (repo.clone(), overlay.clone(), full_str);
            list.push(
                menu_item(
                    "ctx-wt-copy-full",
                    i18n::s().ctx_copy_full_path,
                    Some("Ctrl+Shift+C"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cp2.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(full_cp2.clone()));
                        r_cp2.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().ctx_copied_full_path_fmt, &full_cp2),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            (position, list)
        }
        ContextMenuKind::StashesHeader { position } => {
            let stash_count = repo.read(cx).stashes.len();
            let mut list: Vec<AnyElement> = Vec::new();
            let (o1, si1) = (overlay.clone(), stash_msg_input.clone());
            list.push(
                menu_item(
                    "ctx-stash-hdr-new",
                    i18n::s().ctx_save_stash_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_stash_dialog(&si1, window, cx);
                        });
                    },
                )
                .into_any_element(),
            );
            if stash_count > 0 {
                list.push(menu_divider(theme).into_any_element());
                let o2 = overlay.clone();
                list.push(
                    menu_item(
                        "ctx-stash-hdr-clear",
                        fmt1(i18n::s().ctx_clear_all_stashes_fmt, stash_count),
                        None,
                        false,
                        true,
                        theme,
                        move |_, _, cx| {
                            o2.update(cx, |s, cx| {
                                s.open_confirm(
                                    ConfirmModalKind::ClearStashes { count: stash_count },
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
            (position, list)
        }
        ContextMenuKind::StashItem {
            position,
            index,
            name,
            message,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let (r1, o1) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-stash-apply",
                    i18n::s().stash_apply_btn,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o1.update(cx, |s, cx| s.close_menu(cx));
                        r1.update(cx, |r, cx| r.run_stash_apply(index, cx));
                    },
                )
                .into_any_element(),
            );
            let (r2, o2) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-stash-pop",
                    i18n::s().stash_pop_btn,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o2.update(cx, |s, cx| s.close_menu(cx));
                        r2.update(cx, |r, cx| r.run_stash_pop(index, cx));
                    },
                )
                .into_any_element(),
            );
            let initial_msg = message
                .split_once(": ")
                .map(|(_, rest)| rest.to_string())
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| message.clone());
            let (o_ren, mi_ren, n_ren) = (overlay.clone(), modal_input.clone(), name.clone());
            list.push(
                menu_item(
                    "ctx-stash-rename",
                    i18n::s().ctx_rename_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o_ren.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::RenameStash {
                                    index,
                                    name: n_ren.clone(),
                                },
                                &initial_msg,
                                &mi_ren,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            let (r_patch, o_patch) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-stash-save-patch",
                    i18n::s().ctx_save_as_patch_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_patch.update(cx, |s, cx| s.close_menu(cx));
                        let repo_dir = r_patch.read(cx).repo_path.clone();
                        let suggested = format!("stash-{index}.patch");
                        let receiver = cx.prompt_for_new_path(&repo_dir, Some(&suggested));
                        let repo_handle = r_patch.clone();
                        cx.spawn(async move |cx| {
                            if let Ok(Ok(Some(dest))) = receiver.await {
                                let _ = repo_handle.update(cx, |r, cx| {
                                    r.run_stash_save_patch(index, dest, cx);
                                });
                            }
                        })
                        .detach();
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());
            let (o3, n3, m3) = (overlay.clone(), name.clone(), message.clone());
            list.push(
                menu_item(
                    "ctx-stash-drop",
                    i18n::s().ctx_delete_dots,
                    Some("Delete"),
                    false,
                    true,
                    theme,
                    move |_, _, cx| {
                        o3.update(cx, |s, cx| {
                            s.open_confirm(
                                ConfirmModalKind::DropStash {
                                    index,
                                    name: n3.clone(),
                                    message: m3.clone(),
                                },
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            (position, list)
        }
        ContextMenuKind::SubmodulesHeader { position } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let (r1, o1) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-sm-hdr-update-all",
                    i18n::s().ctx_submod_init_update_all,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o1.update(cx, |s, cx| s.close_menu(cx));
                        r1.update(cx, |r, cx| r.run_submodule_update_all(true, cx));
                    },
                )
                .into_any_element(),
            );
            let (r2, o2) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-sm-hdr-sync",
                    i18n::s().ctx_submod_sync,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o2.update(cx, |s, cx| s.close_menu(cx));
                        r2.update(cx, |r, cx| r.run_submodule_sync(cx));
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());
            let (o3, mi3) = (overlay.clone(), modal_input.clone());
            list.push(
                menu_item(
                    "ctx-sm-hdr-add",
                    i18n::s().ctx_submod_add_dots,
                    None,
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o3.update(cx, |s, cx| {
                            s.open_modal(InputModalKind::AddSubmodule, "", &mi3, window, cx);
                        });
                    },
                )
                .into_any_element(),
            );
            (position, list)
        }
        ContextMenuKind::SubmoduleItem {
            position,
            name,
            path,
            url,
            initialized,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let repo_root = repo.read(cx).repo_path.clone();
            let full_sub_path = repo_root.join(path.replace('/', "\\"));

            let (app_open, o_open, sp_open) = (app_state.clone(), overlay.clone(), full_sub_path);
            list.push(
                menu_item(
                    "ctx-sm-open-tab",
                    fmt1(i18n::s().ctx_open_in_new_tab_fmt, &name),
                    Some(i18n::s().ctx_dblclick_shortcut),
                    !initialized,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_open.update(cx, |s, cx| s.close_menu(cx));
                        app_open.update(cx, |s, cx| {
                            let _ = s.open_repo(sp_open.clone(), cx);
                        });
                    },
                )
                .into_any_element(),
            );
            let (r_upd, o_upd, p_upd) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-sm-update",
                    i18n::s().ctx_submod_init_update_one,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_upd.update(cx, |s, cx| s.close_menu(cx));
                        r_upd.update(cx, |r, cx| r.run_submodule_update_one(p_upd.clone(), cx));
                    },
                )
                .into_any_element(),
            );
            list.push(menu_divider(theme).into_any_element());
            let (r_exp, o_exp, p_exp) = (repo.clone(), overlay.clone(), path.clone());
            list.push(
                menu_item(
                    "ctx-sm-explorer",
                    i18n::s().ctx_reveal_in_file_explorer,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_exp.update(cx, |s, cx| s.close_menu(cx));
                        r_exp.update(cx, |r, cx| r.run_reveal_in_explorer(p_exp.clone(), cx));
                    },
                )
                .into_any_element(),
            );
            if let Some(u) = url {
                let (r_url, o_url) = (repo.clone(), overlay.clone());
                list.push(
                    menu_item(
                        "ctx-sm-copy-url",
                        i18n::s().ctx_copy_submod_url,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_url.update(cx, |s, cx| s.close_menu(cx));
                            cx.write_to_clipboard(ClipboardItem::new_string(u.clone()));
                            r_url.update(cx, |r, cx| {
                                r.show_feedback(
                                    StatusBannerKind::Success,
                                    fmt1(i18n::s().ctx_copied_url_fmt, &u),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
            (position, list)
        }
        ContextMenuKind::BlameLine {
            position,
            oid,
            short_oid,
            author,
            date,
            lineno,
            orig_lineno,
            content,
            previous_oid,
            previous_path,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let can_jump = !oid.is_empty() && !oid.bytes().all(|b| b == b'0');
            if can_jump {
                let (r_jmp, o_jmp, oid_jmp) = (repo.clone(), overlay.clone(), oid.clone());
                list.push(
                    menu_item(
                        "ctx-blame-jump",
                        fmt1(i18n::s().ctx_jump_to_commit_fmt, &short_oid),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_jmp.update(cx, |s, cx| s.close_menu(cx));
                            r_jmp.update(cx, |r, cx| r.jump_to_oid(oid_jmp.clone(), cx));
                        },
                    )
                    .into_any_element(),
                );
                if let Some(prev_oid) = previous_oid {
                    let prev_short: String = prev_oid.chars().take(7).collect();
                    let (r_prev, o_prev) = (repo.clone(), overlay.clone());
                    list.push(
                        menu_item(
                            "ctx-blame-prev",
                            fmt1(i18n::s().ctx_blame_parent_fmt, &prev_short),
                            None,
                            false,
                            false,
                            theme,
                            move |_, _, cx| {
                                o_prev.update(cx, |s, cx| s.close_menu(cx));
                                r_prev.update(cx, |r, cx| {
                                    r.blame_previous_commit(
                                        prev_oid.clone(),
                                        previous_path.clone(),
                                        lineno,
                                        orig_lineno,
                                        cx,
                                    );
                                });
                            },
                        )
                        .into_any_element(),
                    );
                }
                list.push(menu_divider(theme).into_any_element());
            }

            if can_jump {
                let (r_sha, o_sha, oid_cp, short_cp) = (
                    repo.clone(),
                    overlay.clone(),
                    oid.clone(),
                    short_oid.clone(),
                );
                list.push(
                    menu_item(
                        "ctx-blame-copy-sha",
                        i18n::s().ctx_copy_full_sha,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_sha.update(cx, |s, cx| s.close_menu(cx));
                            cx.write_to_clipboard(ClipboardItem::new_string(oid_cp.clone()));
                            r_sha.update(cx, |r, cx| {
                                r.show_feedback(
                                    StatusBannerKind::Success,
                                    fmt1(i18n::s().diff_copied_sha_fmt, &short_cp),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            if !author.trim().is_empty() {
                let (r_au, o_au, au_cp) = (repo.clone(), overlay.clone(), author.clone());
                list.push(
                    menu_item(
                        "ctx-blame-copy-author",
                        fmt1(i18n::s().ctx_copy_author_fmt, &author),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_au.update(cx, |s, cx| s.close_menu(cx));
                            cx.write_to_clipboard(ClipboardItem::new_string(au_cp.clone()));
                            r_au.update(cx, |r, cx| {
                                r.show_feedback(
                                    StatusBannerKind::Success,
                                    fmt1(i18n::s().ctx_copied_author_fmt, &au_cp),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            if !date.trim().is_empty() {
                let (r_dt, o_dt, dt_cp) = (repo.clone(), overlay.clone(), date.clone());
                list.push(
                    menu_item(
                        "ctx-blame-copy-date",
                        fmt1(i18n::s().ctx_copy_date_fmt, &date),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_dt.update(cx, |s, cx| s.close_menu(cx));
                            cx.write_to_clipboard(ClipboardItem::new_string(dt_cp.clone()));
                            r_dt.update(cx, |r, cx| {
                                r.show_feedback(
                                    StatusBannerKind::Success,
                                    fmt1(i18n::s().ctx_copied_date_fmt, &dt_cp),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            let line_info = format!("{short_oid} | {author} | {date} | L{lineno}: {content}");
            let (r_all, o_all) = (repo.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-blame-copy-line",
                    i18n::s().ctx_copy_blame_line,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_all.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(line_info.clone()));
                        r_all.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().ctx_copied_blame_line_fmt, lineno),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            (position, list)
        }
        ContextMenuKind::RepoTab {
            position,
            index,
            repo_name,
            repo_path,
            total_count,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let (tab_pos, has_closed) = {
                let s = app_state.read(cx);
                (s.tab_position, !s.recently_closed_repos.is_empty())
            };
            let close_after_label = match tab_pos {
                TabPosition::Top => i18n::s().ctx_close_tabs_right,
                TabPosition::Left => i18n::s().ctx_close_tabs_below,
            };

            let (app_c, o_c) = (app_state.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-tab-close",
                    fmt1(i18n::s().ctx_close_repo_fmt, &repo_name),
                    Some("Ctrl+W"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_c.update(cx, |s, cx| s.close_menu(cx));
                        app_c.update(cx, |s, cx| s.close_repo(index, cx));
                    },
                )
                .into_any_element(),
            );

            let (app_o, o_o) = (app_state.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-tab-close-others",
                    i18n::s().ctx_close_other_tabs,
                    None,
                    total_count <= 1,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_o.update(cx, |s, cx| s.close_menu(cx));
                        app_o.update(cx, |s, cx| s.close_other_repos(index, cx));
                    },
                )
                .into_any_element(),
            );

            let (app_r, o_r) = (app_state.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-tab-close-right",
                    close_after_label,
                    None,
                    index + 1 >= total_count,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_r.update(cx, |s, cx| s.close_menu(cx));
                        app_r.update(cx, |s, cx| s.close_repos_to_right(index, cx));
                    },
                )
                .into_any_element(),
            );

            let (app_a, o_a) = (app_state.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-tab-close-all",
                    i18n::s().ctx_close_all_tabs,
                    None,
                    false,
                    true,
                    theme,
                    move |_, _, cx| {
                        o_a.update(cx, |s, cx| s.close_menu(cx));
                        app_a.update(cx, |s, cx| s.close_all_repos(cx));
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            let (r_cp, o_cp, p_cp) = (repo.clone(), overlay.clone(), repo_path.clone());
            list.push(
                menu_item(
                    "ctx-tab-copy-path",
                    i18n::s().ctx_copy_repo_path,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cp.update(cx, |s, cx| s.close_menu(cx));
                        let path_text = p_cp.to_string_lossy().to_string();
                        cx.write_to_clipboard(ClipboardItem::new_string(path_text.clone()));
                        r_cp.update(cx, |r, cx| {
                            r.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().feedback_copied_path_fmt, &path_text),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            let (r_exp, o_exp, p_exp) = (repo.clone(), overlay.clone(), repo_path);
            list.push(
                menu_item(
                    "ctx-tab-open-explorer",
                    i18n::s().ctx_open_in_file_explorer,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_exp.update(cx, |s, cx| s.close_menu(cx));
                        match open_dir_in_explorer(&p_exp, false) {
                            Ok(msg) => {
                                r_exp.update(cx, |r, cx| {
                                    r.show_feedback(StatusBannerKind::Info, msg, cx);
                                });
                            }
                            Err(err) => {
                                r_exp.update(cx, |r, cx| {
                                    r.show_feedback(StatusBannerKind::Error, err.to_string(), cx);
                                });
                            }
                        }
                    },
                )
                .into_any_element(),
            );

            if has_closed {
                list.push(menu_divider(theme).into_any_element());
                let (app_re, o_re) = (app_state.clone(), overlay.clone());
                list.push(
                    menu_item(
                        "ctx-tab-reopen-closed",
                        i18n::s().palette_reopen_closed,
                        Some("Ctrl+Shift+T"),
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_re.update(cx, |s, cx| s.close_menu(cx));
                            app_re.update(cx, |s, cx| {
                                s.reopen_last_closed_repo(cx);
                            });
                        },
                    )
                    .into_any_element(),
                );
            }

            (position, list)
        }
        ContextMenuKind::WorkingTreeMultiSelection {
            position,
            unstaged_items,
            staged_paths,
            all_paths,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let total = unstaged_items.len() + staged_paths.len();

            if !unstaged_items.is_empty() {
                let cnt = unstaged_items.len();
                let paths: Vec<String> = unstaged_items.iter().map(|(p, _)| p.clone()).collect();
                let o = overlay.clone();
                let r = repo.clone();
                list.push(
                    menu_item(
                        "ctx-wt-multi-stage",
                        fmt1(i18n::s().ctx_stage_selected_fmt, cnt),
                        None,
                        is_busy,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            let lbl = fmt1(i18n::s().changes_batch_stage_fmt, cnt);
                            r.update(cx, |s, cx| s.run_stage_paths(paths.clone(), lbl, cx));
                        },
                    )
                    .into_any_element(),
                );
            }
            if !staged_paths.is_empty() {
                let cnt = staged_paths.len();
                let paths = staged_paths.clone();
                let o = overlay.clone();
                let r = repo.clone();
                list.push(
                    menu_item(
                        "ctx-wt-multi-unstage",
                        fmt1(i18n::s().ctx_unstage_selected_fmt, cnt),
                        None,
                        is_busy,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            let lbl = fmt1(i18n::s().changes_batch_unstage_fmt, cnt);
                            r.update(cx, |s, cx| s.run_unstage_paths(paths.clone(), lbl, cx));
                        },
                    )
                    .into_any_element(),
                );
            }
            if !all_paths.is_empty() {
                let cnt = all_paths.len();
                let paths = all_paths.clone();
                let o = overlay.clone();
                let r = repo.clone();
                list.push(
                    menu_item(
                        "ctx-wt-multi-stash",
                        fmt1(i18n::s().changes_stash_selected_fmt, cnt),
                        None,
                        is_busy,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            let lbl = fmt1(i18n::s().changes_stash_selected_fmt, cnt);
                            r.update(cx, |s, cx| s.run_stash_paths(paths.clone(), lbl, cx));
                        },
                    )
                    .into_any_element(),
                );
            }
            if !unstaged_items.is_empty() {
                let cnt = unstaged_items.len();
                let items = unstaged_items.clone();
                let o = overlay.clone();
                list.push(menu_divider(theme).into_any_element());
                list.push(
                    menu_item(
                        "ctx-wt-multi-discard",
                        fmt1(i18n::s().ctx_discard_selected_dots_fmt, cnt),
                        None,
                        is_busy,
                        true,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| {
                                s.open_confirm(
                                    ConfirmModalKind::DiscardPaths {
                                        label: fmt1(i18n::s().changes_discard_selected_fmt, cnt),
                                        items: items.clone(),
                                    },
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
            if !all_paths.is_empty() {
                let joined = all_paths.join("\n");
                let cnt = all_paths.len();
                let o = overlay.clone();
                let r = repo.clone();
                list.push(menu_divider(theme).into_any_element());
                list.push(
                    menu_item(
                        "ctx-wt-multi-copy-paths",
                        fmt1(i18n::s().ctx_copy_selected_paths_fmt, cnt),
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            cx.write_to_clipboard(ClipboardItem::new_string(joined.clone()));
                            r.update(cx, |s, cx| {
                                s.show_feedback(
                                    StatusBannerKind::Success,
                                    fmt1(i18n::s().ctx_copied_selected_paths_fmt, cnt),
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
            let o_clr = overlay.clone();
            let r_clr = repo.clone();
            list.push(
                menu_item(
                    "ctx-wt-multi-clear",
                    fmt1(i18n::s().ctx_clear_multi_select_fmt, total),
                    Some("Esc"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_clr.update(cx, |s, cx| s.close_menu(cx));
                        r_clr.update(cx, |s, cx| s.clear_wt_multi_selection(cx));
                    },
                )
                .into_any_element(),
            );
            (position, list)
        }
        ContextMenuKind::MultiCommits {
            position,
            oids,
            short_oids,
            summaries,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let count = oids.len();
            let mut oldest_first = oids.clone();
            oldest_first.reverse();

            if count == 2 {
                let o_cmp = overlay.clone();
                let r_cmp = repo.clone();
                list.push(
                    menu_item(
                        "ctx-mc-compare",
                        i18n::s().ctx_compare_two_commits,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_cmp.update(cx, |s, cx| s.close_menu(cx));
                            r_cmp.update(cx, |s, cx| s.compare_selected_two_commits(cx));
                        },
                    )
                    .into_any_element(),
                );
                list.push(menu_divider(theme).into_any_element());
            }

            let o_cp = overlay.clone();
            let r_cp = repo.clone();
            let oids_cp = oldest_first;
            list.push(
                menu_item(
                    "ctx-mc-cherry-pick",
                    fmt1(i18n::s().ctx_batch_cherry_pick_menu_fmt, count),
                    None,
                    is_busy,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cp.update(cx, |s, cx| s.close_menu(cx));
                        r_cp.update(cx, |s, cx| s.run_cherry_pick_commits(oids_cp.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            let o_rv = overlay.clone();
            let r_rv = repo.clone();
            let oids_rv = oids.clone();
            list.push(
                menu_item(
                    "ctx-mc-revert",
                    fmt1(i18n::s().ctx_batch_revert_menu_fmt, count),
                    None,
                    is_busy,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_rv.update(cx, |s, cx| s.close_menu(cx));
                        r_rv.update(cx, |s, cx| s.run_revert_commits(oids_rv.clone(), cx));
                    },
                )
                .into_any_element(),
            );

            list.push(menu_divider(theme).into_any_element());

            let o_sha = overlay.clone();
            let r_sha = repo.clone();
            let sha_text = short_oids.join("\n");
            list.push(
                menu_item(
                    "ctx-mc-copy-shas",
                    fmt1(i18n::s().ctx_copy_n_short_shas_fmt, count),
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_sha.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(sha_text.clone()));
                        r_sha.update(cx, |s, cx| {
                            s.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().graph_copied_shas_fmt, count),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            let o_sum = overlay.clone();
            let r_sum = repo.clone();
            let sum_text = short_oids
                .iter()
                .zip(summaries.iter())
                .map(|(s, t)| format!("{s} {t}"))
                .collect::<Vec<_>>()
                .join("\n");
            list.push(
                menu_item(
                    "ctx-mc-copy-summaries",
                    fmt1(i18n::s().ctx_copy_n_summaries_fmt, count),
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_sum.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(sum_text.clone()));
                        r_sum.update(cx, |s, cx| {
                            s.show_feedback(
                                StatusBannerKind::Success,
                                fmt1(i18n::s().ctx_copied_n_summaries_fmt, count),
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );

            let o_clr = overlay.clone();
            let r_clr = repo.clone();
            list.push(
                menu_item(
                    "ctx-mc-clear",
                    i18n::s().graph_clear_selection,
                    Some("Esc"),
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_clr.update(cx, |s, cx| s.close_menu(cx));
                        r_clr.update(cx, |s, cx| s.clear_commit_multi_selection(cx));
                    },
                )
                .into_any_element(),
            );
            (position, list)
        }
        ContextMenuKind::WorktreesHeader {
            position,
            has_prunable,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            let o_add = overlay.clone();
            let r_add = repo.clone();
            let br_inp = worktree_branch_input.clone();
            let base_inp = worktree_base_input.clone();
            let folder_inp = worktree_folder_input.clone();
            list.push(
                menu_item(
                    "ctx-wt-hdr-add",
                    i18n::s().ctx_add_worktree_dots,
                    None,
                    is_busy,
                    false,
                    theme,
                    move |_, window, cx| {
                        let wt_state = WorktreeDialogState::from_repo(
                            r_add.read(cx),
                            WorktreeCreateMode::NewBranch,
                        );
                        o_add.update(cx, |s, cx| {
                            s.open_worktree_dialog(
                                wt_state,
                                "HEAD",
                                &br_inp,
                                &base_inp,
                                &folder_inp,
                                window,
                                cx,
                            );
                        });
                    },
                )
                .into_any_element(),
            );
            let o_prune = overlay.clone();
            let r_prune = repo.clone();
            list.push(
                menu_item(
                    "ctx-wt-hdr-prune",
                    if has_prunable {
                        i18n::s().ctx_prune_worktree_missing
                    } else {
                        i18n::s().ctx_prune_worktree
                    },
                    None,
                    is_busy,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_prune.update(cx, |s, cx| s.close_menu(cx));
                        r_prune.update(cx, |s, cx| s.run_worktree_prune(cx));
                    },
                )
                .into_any_element(),
            );
            (position, list)
        }
        ContextMenuKind::WorktreeItem {
            position,
            path,
            name,
            is_main,
            is_current,
            is_locked,
            is_prunable,
        } => {
            let mut list: Vec<AnyElement> = Vec::new();
            if !is_current && !is_prunable {
                let o_open = overlay.clone();
                let app_open = app_state.clone();
                let open_path = PathBuf::from(&path);
                list.push(
                    menu_item(
                        "ctx-wt-open-tab",
                        i18n::s().ctx_open_in_new_tab,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_open.update(cx, |s, cx| s.close_menu(cx));
                            app_open.update(cx, |a, cx| {
                                let _ = a.open_repo(open_path.clone(), cx);
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
            if !is_prunable {
                let o_exp = overlay.clone();
                let r_exp = repo.clone();
                let exp_path = PathBuf::from(&path);
                list.push(
                    menu_item(
                        "ctx-wt-open-explorer",
                        i18n::s().diff_reveal_in_explorer,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_exp.update(cx, |s, cx| s.close_menu(cx));
                            match open_dir_in_explorer(&exp_path, false) {
                                Ok(msg) => r_exp.update(cx, |s, cx| {
                                    s.show_feedback(StatusBannerKind::Success, format!("✓ {msg}"), cx);
                                }),
                                Err(err) => r_exp.update(cx, |s, cx| {
                                    s.show_feedback(StatusBannerKind::Error, format!("{err}"), cx);
                                }),
                            }
                        },
                    )
                    .into_any_element(),
                );
                let o_term = overlay.clone();
                let r_term = repo.clone();
                let term_path = PathBuf::from(&path);
                list.push(
                    menu_item(
                        "ctx-wt-open-terminal",
                        i18n::s().ctx_open_in_terminal,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_term.update(cx, |s, cx| s.close_menu(cx));
                            match crate::git::cli::open_in_terminal(&term_path) {
                                Ok(msg) => r_term.update(cx, |s, cx| {
                                    s.show_feedback(StatusBannerKind::Success, format!("✓ {msg}"), cx);
                                }),
                                Err(err) => r_term.update(cx, |s, cx| {
                                    s.show_feedback(StatusBannerKind::Error, format!("{err}"), cx);
                                }),
                            }
                        },
                    )
                    .into_any_element(),
                );
            }
            let o_cp = overlay.clone();
            let r_cp = repo.clone();
            let path_copy = path.clone();
            list.push(
                menu_item(
                    "ctx-wt-copy-path",
                    i18n::s().ctx_copy_worktree_path,
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cp.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(path_copy.clone()));
                        r_cp.update(cx, |s, cx| {
                            s.show_feedback(StatusBannerKind::Success, i18n::s().ctx_copied_worktree_path, cx);
                        });
                    },
                )
                .into_any_element(),
            );

            if !is_main {
                list.push(menu_divider(theme).into_any_element());
                if is_locked {
                    let o_ul = overlay.clone();
                    let r_ul = repo.clone();
                    let p_ul = path.clone();
                    let n_ul = name.clone();
                    list.push(
                        menu_item(
                            "ctx-wt-unlock",
                            i18n::s().ctx_unlock_worktree,
                            None,
                            is_busy,
                            false,
                            theme,
                            move |_, _, cx| {
                                o_ul.update(cx, |s, cx| s.close_menu(cx));
                                r_ul.update(cx, |s, cx| {
                                    s.run_worktree_unlock(p_ul.clone(), n_ul.clone(), cx);
                                });
                            },
                        )
                        .into_any_element(),
                    );
                } else {
                    let o_lk = overlay.clone();
                    let inp_lk = modal_input.clone();
                    let p_lk = path.clone();
                    let n_lk = name.clone();
                    list.push(
                        menu_item(
                            "ctx-wt-lock",
                            i18n::s().ctx_lock_worktree_dots,
                            None,
                            is_busy,
                            false,
                            theme,
                            move |_, window, cx| {
                                o_lk.update(cx, |s, cx| {
                                    s.open_modal(
                                        InputModalKind::LockWorktree {
                                            path: p_lk.clone(),
                                            name: n_lk.clone(),
                                        },
                                        "",
                                        &inp_lk,
                                        window,
                                        cx,
                                    );
                                });
                            },
                        )
                        .into_any_element(),
                    );
                }

                if !is_current {
                    let o_rm = overlay.clone();
                    let p_rm = path.clone();
                    let n_rm = name.clone();
                    list.push(
                        menu_item(
                            "ctx-wt-remove",
                            i18n::s().ctx_remove_worktree_dots,
                            None,
                            is_busy || is_locked,
                            true,
                            theme,
                            move |_, _, cx| {
                                o_rm.update(cx, |s, cx| {
                                    s.open_confirm(
                                        ConfirmModalKind::RemoveWorktree {
                                            path: p_rm.clone(),
                                            name: n_rm.clone(),
                                            force: false,
                                        },
                                        cx,
                                    );
                                });
                            },
                        )
                        .into_any_element(),
                    );
                    let o_rmf = overlay.clone();
                    let p_rmf = path.clone();
                    let n_rmf = name.clone();
                    list.push(
                        menu_item(
                            "ctx-wt-remove-force",
                            i18n::s().ctx_force_remove_worktree_dots,
                            None,
                            is_busy || is_locked,
                            true,
                            theme,
                            move |_, _, cx| {
                                o_rmf.update(cx, |s, cx| {
                                    s.open_confirm(
                                        ConfirmModalKind::RemoveWorktree {
                                            path: p_rmf.clone(),
                                            name: n_rmf.clone(),
                                            force: true,
                                        },
                                        cx,
                                    );
                                });
                            },
                        )
                        .into_any_element(),
                    );
                }
            }
            if is_prunable {
                list.push(menu_divider(theme).into_any_element());
                let o_pr = overlay.clone();
                let r_pr = repo.clone();
                list.push(
                    menu_item(
                        "ctx-wt-prune-item",
                        i18n::s().ctx_prune_worktree,
                        None,
                        false,
                        false,
                        theme,
                        move |_, _, cx| {
                            o_pr.update(cx, |s, cx| s.close_menu(cx));
                            r_pr.update(cx, |s, cx| s.run_worktree_prune(cx));
                        },
                    )
                    .into_any_element(),
                );
            }
            (position, list)
        }
    };

    // 按窗口实际视口尺寸夹紧坐标，避免右键靠近右侧/底部边缘时菜单被裁切
    let est_w = px(280.0);
    let est_h = px((items.len() as f32) * 24.0 + 48.0);
    let max_left = (viewport.width - est_w - px(8.0)).max(px(8.0));
    let max_top = (viewport.height - est_h - px(8.0)).max(px(8.0));
    let menu_left = (pos.x - px(4.0)).clamp(px(8.0), max_left);
    let menu_top = (pos.y - px(4.0)).clamp(px(8.0), max_top);

    Some(
        div()
            .id("tine-context-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                overlay_bg.update(cx, |s, cx| s.close_menu(cx));
            })
            .on_mouse_down(MouseButton::Right, {
                let overlay_r = overlay.clone();
                move |_, _, cx| {
                    overlay_r.update(cx, |s, cx| s.close_menu(cx));
                }
            })
            .child(
                v_flex()
                    .id("tine-context-menu-card")
                    .absolute()
                    .left(menu_left)
                    .top(menu_top)
                    .min_w(px(188.0))
                    .p(px(3.0))
                    .rounded(px(6.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .children(items),
            )
            .into_any_element(),
    )
}

/// 提交当前打开的输入弹窗（供确认按钮与回车键共用）
pub fn submit_input_modal(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    modal_input: &Entity<InputState>,
    cx: &mut App,
) {
    let Some(modal) = overlay.read(cx).modal.clone() else {
        return;
    };
    let value = modal_input.read(cx).value().trim().to_string();
    if value.is_empty() && !matches!(modal, InputModalKind::LockWorktree { .. }) {
        repo.update(cx, |r, cx| {
            r.show_feedback(StatusBannerKind::Error, i18n::s().modal_err_empty_input, cx);
        });
        return;
    }
    overlay.update(cx, |s, cx| s.close_modal(cx));
    match modal {
        InputModalKind::NewBranch { start_point, .. } => {
            repo.update(cx, |r, cx| r.run_create_branch(value, start_point, cx));
        }
        InputModalKind::NewTag { target, .. } => {
            repo.update(cx, |r, cx| r.run_create_tag(value, target, cx));
        }
        InputModalKind::RenameBranch { old_name } => {
            repo.update(cx, |r, cx| r.run_rename_branch(old_name, value, cx));
        }
        InputModalKind::RenameStash { index, .. } => {
            repo.update(cx, |r, cx| r.run_stash_rename(index, value, cx));
        }
        InputModalKind::AddSubmodule => {
            let mut parts = value.splitn(2, char::is_whitespace);
            let url = parts.next().unwrap_or("").trim().to_string();
            let sub_path = parts
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            repo.update(cx, |r, cx| r.run_submodule_add(url, sub_path, cx));
        }
        InputModalKind::LockWorktree { path, name } => {
            let reason = if value.is_empty() { None } else { Some(value) };
            repo.update(cx, |r, cx| r.run_worktree_lock(path, name, reason, cx));
        }
    }
}

/// 渲染居中轻量输入弹窗（新建分支 / 新建标签 / 重命名分支 / 添加远端 / 储藏 / 子模块）
pub fn render_input_modal_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    modal_input: &Entity<InputState>,
    cx: &App,
) -> Option<AnyElement> {
    let modal = overlay.read(cx).modal.clone()?;
    let theme = cx.theme();

    let (title, subtitle, confirm_label) = match &modal {
        InputModalKind::NewBranch { base_label, .. } => {
            (i18n::s().modal_new_branch_title, base_label.clone(), i18n::s().modal_create_and_checkout)
        }
        InputModalKind::NewTag { base_label, .. } => (i18n::s().modal_new_tag_title, base_label.clone(), i18n::s().modal_create_tag),
        InputModalKind::RenameBranch { old_name } => (
            i18n::s().modal_rename_branch_title,
            fmt1(i18n::s().modal_rename_branch_desc_fmt, old_name),
            i18n::s().modal_confirm_rename,
        ),
        InputModalKind::RenameStash { name, .. } => (
            i18n::s().modal_rename_stash_title,
            fmt1(i18n::s().modal_rename_stash_desc_fmt, name),
            i18n::s().modal_confirm_rename,
        ),
        InputModalKind::AddSubmodule => (
            i18n::s().modal_add_submod_title,
            i18n::s().modal_add_submod_desc.to_string(),
            i18n::s().modal_add_submod_btn,
        ),
        InputModalKind::LockWorktree { name, .. } => (
            i18n::s().modal_lock_wt_title,
            fmt1(i18n::s().modal_lock_wt_desc_fmt, name),
            i18n::s().modal_confirm_lock,
        ),
    };

    let overlay_cancel = overlay.clone();
    let overlay_bg = overlay.clone();
    let overlay_ok = overlay.clone();
    let repo_ok = repo.clone();
    let input_ok = modal_input.clone();

    Some(
        div()
            .id("tine-modal-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000077))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                overlay_bg.update(cx, |s, cx| s.close_modal(cx));
            })
            .child(
                v_flex()
                    .id("tine-modal-card")
                    .w(px(380.0))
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
                        v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme.muted_foreground)
                                    .child(subtitle),
                            ),
                    )
                    .child(Input::new(modal_input).small())
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("modal-cancel")
                                    .ghost()
                                    .small()
                                    .label(i18n::s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        overlay_cancel.update(cx, |s, cx| s.close_modal(cx));
                                    }),
                            )
                            .child(
                                Button::new("modal-confirm")
                                    .primary()
                                    .small()
                                    .label(confirm_label)
                                    .on_click(move |_, _, cx| {
                                        submit_input_modal(&overlay_ok, &repo_ok, &input_ok, cx);
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

/// 渲染危险操作二次确认弹窗（丢弃工作区更改 / 删除分支 / 删除标签 / 重置分支）
pub fn render_confirm_modal_overlay(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    repo: &Entity<RepoState>,
    cx: &App,
) -> Option<AnyElement> {
    let confirm = overlay.read(cx).confirm.clone()?;
    let app_ok = app_state.clone();
    let theme = cx.theme();

    let (title, message, confirm_label) = match &confirm {
        ConfirmModalKind::DiscardFile { path, is_untracked } => (
            if *is_untracked {
                i18n::s().confirm_del_untracked_title
            } else {
                i18n::s().confirm_discard_file_title
            },
            if *is_untracked {
                fmt1(i18n::s().confirm_del_untracked_desc_fmt, path)
            } else {
                fmt1(i18n::s().confirm_discard_file_desc_fmt, path)
            },
            if *is_untracked { i18n::s().confirm_del_btn } else { i18n::s().confirm_discard_btn },
        ),
        ConfirmModalKind::DiscardPaths { label, items } => (
            i18n::s().confirm_discard_folder_title,
            fmt2(i18n::s().confirm_discard_folder_desc_fmt, label, items.len()),
            i18n::s().confirm_discard_btn,
        ),
        ConfirmModalKind::DiscardHunk { hunk_idx, file_path } => (
            i18n::s().confirm_discard_hunk_title,
            fmt2(i18n::s().confirm_discard_hunk_desc_fmt, file_path, hunk_idx + 1),
            i18n::s().confirm_discard_hunk_btn,
        ),
        ConfirmModalKind::DiscardSelectedLines { count, file_path } => (
            i18n::s().confirm_discard_lines_title,
            fmt2(i18n::s().confirm_discard_lines_desc_fmt, file_path, count),
            i18n::s().confirm_discard_lines_btn,
        ),
        ConfirmModalKind::DropStash { name, message, .. } => (
            i18n::s().confirm_del_stash_title,
            fmt2(i18n::s().confirm_del_stash_desc_fmt, name, message),
            i18n::s().confirm_del_stash_btn,
        ),
        ConfirmModalKind::ClearStashes { count } => (
            i18n::s().confirm_clear_stashes_title,
            fmt1(i18n::s().confirm_clear_stashes_desc_fmt, count),
            i18n::s().confirm_clear_all_btn,
        ),
        ConfirmModalKind::DeleteBranch { branch_name } => (
            i18n::s().confirm_del_branch_title,
            fmt1(i18n::s().confirm_del_branch_desc_fmt, branch_name),
            i18n::s().confirm_del_branch_btn,
        ),
        ConfirmModalKind::ForceDeleteBranch { branch_name, .. } => (
            i18n::s().confirm_force_del_branch_title,
            fmt1(i18n::s().confirm_force_del_branch_desc_fmt, branch_name),
            i18n::s().confirm_force_del_branch_btn,
        ),
        ConfirmModalKind::DirtyCheckout {
            target,
            changed_count,
            has_conflicts,
        } => {
            if *has_conflicts {
                (
                    i18n::s().confirm_dirty_conflict_title,
                    fmt2(i18n::s().confirm_dirty_conflict_desc_fmt, changed_count, target.display_label()),
                    i18n::s().confirm_switch_directly_btn,
                )
            } else {
                (
                    i18n::s().confirm_dirty_checkout_title,
                    fmt2(i18n::s().confirm_dirty_checkout_desc_fmt, changed_count, target.display_label()),
                    i18n::s().confirm_stash_and_switch_btn,
                )
            }
        }
        ConfirmModalKind::DeleteRemoteBranch { full_name, .. } => (
            i18n::s().confirm_del_remote_branch_title,
            fmt1(i18n::s().confirm_del_remote_branch_desc_fmt, full_name),
            i18n::s().confirm_del_remote_branch_btn,
        ),
        ConfirmModalKind::DeleteRemote { name } => (
            i18n::s().confirm_del_remote_title,
            fmt1(i18n::s().confirm_del_remote_desc_fmt, name),
            i18n::s().confirm_del_remote_btn,
        ),
        ConfirmModalKind::DeleteTag { tag_name } => (
            i18n::s().confirm_del_tag_title,
            fmt1(i18n::s().confirm_del_tag_desc_fmt, tag_name),
            i18n::s().confirm_del_tag_btn,
        ),
        ConfirmModalKind::ResetCommit {
            short_oid,
            branch_label,
            ..
        } => (
            i18n::s().confirm_reset_branch_title,
            fmt2(i18n::s().confirm_reset_branch_desc_fmt, branch_label, short_oid),
            i18n::s().confirm_reset_btn,
        ),
        ConfirmModalKind::RemoveWorktree { name, path, force } => {
            if *force {
                (
                    i18n::s().confirm_force_rm_wt_title,
                    fmt2(i18n::s().confirm_force_rm_wt_desc_fmt, name, path),
                    i18n::s().confirm_force_rm_btn,
                )
            } else {
                (
                    i18n::s().confirm_rm_wt_title,
                    fmt2(i18n::s().confirm_rm_wt_desc_fmt, name, path),
                    i18n::s().confirm_rm_btn,
                )
            }
        }
    };

    let overlay_bg = overlay.clone();
    let overlay_cancel = overlay.clone();
    let overlay_ok = overlay.clone();
    let repo_ok = repo.clone();

    Some(
        div()
            .id("tine-confirm-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000077))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                overlay_bg.update(cx, |s, cx| s.close_confirm(cx));
            })
            .child(
                v_flex()
                    .id("tine-confirm-card")
                    .w(px(400.0))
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
                        v_flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(theme.muted_foreground)
                                    .child(message),
                            ),
                    )
                    .child({
                        let is_dirty_stash_primary = matches!(
                            confirm,
                            ConfirmModalKind::DirtyCheckout {
                                has_conflicts: false,
                                ..
                            }
                        );
                        let dirty_target_for_direct = match &confirm {
                            ConfirmModalKind::DirtyCheckout {
                                target,
                                has_conflicts: false,
                                ..
                            } => Some(target.clone()),
                            _ => None,
                        };
                        let overlay_direct = overlay.clone();
                        let repo_direct = repo.clone();
                        let ok_btn = if is_dirty_stash_primary {
                            Button::new("confirm-danger-ok").primary()
                        } else {
                            Button::new("confirm-danger-ok").danger()
                        };
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("confirm-cancel")
                                    .ghost()
                                    .small()
                                    .label(i18n::s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        overlay_cancel.update(cx, |s, cx| s.close_confirm(cx));
                                    }),
                            )
                            .when_some(dirty_target_for_direct, |row, target| {
                                row.child(
                                    Button::new("confirm-dirty-direct")
                                        .outline()
                                        .small()
                                        .label(i18n::s().confirm_switch_directly_btn)
                                        .on_click(move |_, _, cx| {
                                            overlay_direct.update(cx, |s, cx| s.close_confirm(cx));
                                            match &target {
                                                CheckoutTarget::Branch { name, is_remote } => {
                                                    let n = name.clone();
                                                    let rem = *is_remote;
                                                    repo_direct.update(cx, |r, cx| {
                                                        r.run_checkout_branch(n, rem, cx)
                                                    });
                                                }
                                                CheckoutTarget::Commit { oid, .. } => {
                                                    let o = oid.clone();
                                                    repo_direct.update(cx, |r, cx| {
                                                        r.run_checkout_commit(o, cx)
                                                    });
                                                }
                                            }
                                        }),
                                )
                            })
                            .child(
                                ok_btn
                                    .small()
                                    .label(confirm_label)
                                    .on_click(move |_, _, cx| {
                                        overlay_ok.update(cx, |s, cx| s.close_confirm(cx));
                                        match &confirm {
                                            ConfirmModalKind::DiscardFile {
                                                path,
                                                is_untracked,
                                            } => {
                                                let p = path.clone();
                                                let u = *is_untracked;
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_discard_file(p, u, cx)
                                                });
                                            }
                                            ConfirmModalKind::DiscardPaths { label, items } => {
                                                let lbl = fmt1(i18n::s().confirm_discard_label_fmt, &label);
                                                let its = items.clone();
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_discard_paths(its, lbl, cx)
                                                });
                                            }
                                            ConfirmModalKind::DiscardHunk { hunk_idx, .. } => {
                                                let hi = *hunk_idx;
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_discard_hunk(hi, cx)
                                                });
                                            }
                                            ConfirmModalKind::DiscardSelectedLines { .. } => {
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_discard_selected_lines(cx)
                                                });
                                            }
                                            ConfirmModalKind::DropStash { index, .. } => {
                                                let idx = *index;
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_stash_drop(idx, cx)
                                                });
                                            }
                                            ConfirmModalKind::ClearStashes { .. } => {
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_stash_clear(cx)
                                                });
                                            }
                                            ConfirmModalKind::DeleteBranch { branch_name } => {
                                                let b = branch_name.clone();
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_delete_branch(b, false, cx)
                                                });
                                            }
                                            ConfirmModalKind::ForceDeleteBranch {
                                                branch_name,
                                                ..
                                            } => {
                                                let b = branch_name.clone();
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_delete_branch(b, true, cx)
                                                });
                                            }
                                            ConfirmModalKind::DirtyCheckout {
                                                target,
                                                has_conflicts,
                                                ..
                                            } => {
                                                match target {
                                                    CheckoutTarget::Branch { name, is_remote } => {
                                                        let n = name.clone();
                                                        let rem = *is_remote;
                                                        let conflict = *has_conflicts;
                                                        repo_ok.update(cx, |r, cx| {
                                                            if conflict {
                                                                r.run_checkout_branch(n, rem, cx);
                                                            } else {
                                                                r.run_stash_and_checkout_branch(
                                                                    n, rem, cx,
                                                                );
                                                            }
                                                        });
                                                    }
                                                    CheckoutTarget::Commit { oid, .. } => {
                                                        let o = oid.clone();
                                                        let conflict = *has_conflicts;
                                                        repo_ok.update(cx, |r, cx| {
                                                            if conflict {
                                                                r.run_checkout_commit(o, cx);
                                                            } else {
                                                                r.run_stash_and_checkout_commit(
                                                                    o, cx,
                                                                );
                                                            }
                                                        });
                                                    }
                                                }
                                            }
                                            ConfirmModalKind::DeleteRemoteBranch {
                                                remote,
                                                branch,
                                                ..
                                            } => {
                                                let r_name = remote.clone();
                                                let b_name = branch.clone();
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_delete_remote_branch(r_name, b_name, cx)
                                                });
                                            }
                                            ConfirmModalKind::DeleteRemote { name } => {
                                                let r_name = name.clone();
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_delete_remote(r_name, cx)
                                                });
                                            }
                                            ConfirmModalKind::DeleteTag { tag_name } => {
                                                let t = tag_name.clone();
                                                repo_ok.update(cx, |r, cx| r.run_delete_tag(t, cx));
                                            }
                                            ConfirmModalKind::ResetCommit { oid, .. } => {
                                                let o = oid.clone();
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_reset_to_commit(o, "mixed", cx)
                                                });
                                            }
                                            ConfirmModalKind::RemoveWorktree { path, name, force } => {
                                                let p = path.clone();
                                                let n = name.clone();
                                                let f = *force;
                                                repo_ok.update(cx, |r, cx| {
                                                    r.run_worktree_remove(
                                                        p,
                                                        n,
                                                        f,
                                                        app_ok.downgrade(),
                                                        cx,
                                                    )
                                                });
                                            }
                                        }
                                    }),
                            )
                    }),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{CommandPaletteState, UiOverlayState, resolve_branch_upstream_ref};
    use crate::git::types::BranchInfo;
    use crate::ui::worktree_dialog::{WorktreeCreateMode, WorktreeDialogState};

    fn sample_worktree_dialog(is_creating: bool) -> WorktreeDialogState {
        WorktreeDialogState {
            mode: WorktreeCreateMode::NewBranch,
            dest_parent: None,
            repo_name: "Tine".to_string(),
            available_branches: Vec::new(),
            selected_existing_branch: None,
            open_after_create: true,
            is_creating,
            error: None,
        }
    }

    #[test]
    fn test_overlay_shortcut_guards_prevent_stacking_over_worktree_dialog() {
        let mut overlay = UiOverlayState::default();
        assert!(overlay.can_open_overlay_from_shortcut());
        assert!(overlay.can_toggle_shortcuts());
        assert!(overlay.can_accept_external_drop());

        for is_creating in [false, true] {
            overlay.worktree_dialog = Some(sample_worktree_dialog(is_creating));
            assert!(!overlay.can_open_overlay_from_shortcut());
            assert!(!overlay.can_toggle_shortcuts());
            assert!(!overlay.can_accept_external_drop());
        }

        overlay.worktree_dialog = None;
        overlay.show_settings = true;
        assert!(!overlay.can_open_overlay_from_shortcut());
        assert!(!overlay.can_toggle_shortcuts());

        overlay.show_settings = false;
        overlay.show_shortcuts = true;
        assert!(!overlay.can_open_overlay_from_shortcut());
        assert!(overlay.can_toggle_shortcuts());

        overlay.show_shortcuts = false;
        overlay.command_palette = Some(CommandPaletteState::default());
        assert!(overlay.can_open_overlay_from_shortcut());
        assert!(!overlay.can_toggle_shortcuts());
    }

    fn local_branch(name: &str, upstream: Option<&str>) -> BranchInfo {
        BranchInfo {
            name: name.to_string(),
            is_head: false,
            is_remote: false,
            target_oid: "abc".to_string(),
            ahead: 0,
            behind: 0,
            upstream: upstream.map(str::to_string),
            tip_time: None,
            tip_summary: None,
        }
    }

    #[test]
    fn test_branch_menu_target_prefers_real_upstream_over_origin() {
        let branches = vec![local_branch("feature", Some("gitlab/feature"))];
        let remotes = vec!["origin".to_string(), "gitlab".to_string()];
        assert_eq!(
            resolve_branch_upstream_ref("feature", false, None, &branches, &remotes),
            ("gitlab/feature".to_string(), "gitlab".to_string(), "feature".to_string())
        );
    }

    #[test]
    fn test_branch_menu_target_fallback_uses_configured_remote_when_no_origin() {
        let branches = vec![local_branch("feature", None)];
        let remotes = vec!["gitlab".to_string(), "mirror".to_string()];
        assert_eq!(
            resolve_branch_upstream_ref("feature", false, None, &branches, &remotes),
            ("gitlab/feature".to_string(), "gitlab".to_string(), "feature".to_string())
        );
        let with_origin = vec!["gitlab".to_string(), "origin".to_string()];
        assert_eq!(
            resolve_branch_upstream_ref("feature", false, None, &branches, &with_origin),
            ("origin/feature".to_string(), "origin".to_string(), "feature".to_string())
        );
    }
}
