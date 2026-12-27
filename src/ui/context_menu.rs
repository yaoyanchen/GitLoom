use chrono::{DateTime, Local};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::TabPosition;
use crate::git::cli::{open_dir_in_explorer, preferred_commit_web_url, remote_url_to_web_url};
use crate::git::types::{BranchInfo, CompareTarget, FileInspectorMode};
use crate::state::app_state::AppState;
use crate::state::repo_state::{RepoState, SortOrder, StatusBannerKind};
use std::path::PathBuf;

use crate::ui::branch_switcher::BranchSwitcherState;
use crate::ui::clone_dialog::CloneDialogState;
use crate::ui::command_palette::CommandPaletteState;
use crate::ui::fetch_dialog::FetchDialogState;
use crate::ui::merge_editor::{MergeEditorState, open_merge_conflict_editor};
use crate::ui::pull_dialog::PullDialogState;
use crate::ui::push_dialog::PushDialogState;
use crate::ui::rebase_dialog::{RebaseDialogState, open_interactive_rebase_dialog};
use crate::ui::remote_dialog::RemoteDialogState;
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
            Self::Branch { name, .. } => format!("分支「{name}」"),
            Self::Commit { short_oid, .. } => format!("提交 {short_oid}"),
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
                        "检出 (Checkout)..."
                    } else {
                        "检出分支 (Checkout)..."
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
                        format!("与当前分支 '{current_label}' 对比差异"),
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
                        format!("快进到 '{upstream_ref}'"),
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
                        format!("拉取到 '{current_label}'...")
                    } else {
                        format!("拉取 '{upstream_ref}'...")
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
                        format!("推送到 '{remote_name}'..."),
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
                    format!("合并到 '{current_label}'..."),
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
                    format!("将 '{current_label}' 变基到 '{branch_name}'..."),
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
                    format!("将 '{current_label}' 交互式变基到 '{branch_name}'..."),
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
                    "新建分支...",
                    Some("Ctrl+Shift+B"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o7.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewBranch {
                                    start_point: Some(bn7.clone()),
                                    base_label: format!("基于分支 {bn7} 创建新分支"),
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
                    "新建标签...",
                    Some("Ctrl+Shift+G"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o8.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewTag {
                                    target: Some(bn8.clone()),
                                    base_label: format!("在分支 {bn8} 上创建标签"),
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
                        "重命名...",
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
                        "删除分支...",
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
                        "删除远端分支...",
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
                    "复制分支名",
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
                                format!("✓ 已复制分支名：{bn11}"),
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
                    format!("设为对比基准 ({short_oid})"),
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
                            format!("与基准 {pin_label} 对比差异"),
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
                    format!("与当前 {current_label} 对比差异"),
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
                    "新建分支...",
                    Some("Ctrl+Shift+B"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewBranch {
                                    start_point: Some(oid1.clone()),
                                    base_label: format!("基于提交 {short1} 创建新分支"),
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
                    "新建标签...",
                    Some("Ctrl+Shift+G"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o2.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewTag {
                                    target: Some(oid2.clone()),
                                    base_label: format!("在提交 {short2} 上创建标签"),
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
                    format!("重置 '{current_label}' 到此处 (Mixed)..."),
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
                    format!("交互式变基 (Interactive Rebase，含 {short_oid})..."),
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
                            format!("{short3i}^ (含 {short3i})")
                        } else {
                            format!("根提交 (含 {short3i})")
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
                    "检出此提交 (Detached HEAD)",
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
                    "遴选此提交 (Cherry-pick)",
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
                    "撤销此提交 (Revert)",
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
                    "复制 Commit SHA",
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
                                format!("✓ 已复制 SHA：{short7}"),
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
                    "复制提交信息",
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
                                "✓ 已复制完整提交信息到剪贴板",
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
                        "在浏览器中打开提交",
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
                        "复制提交链接",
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
                                    "✓ 已复制提交链接到剪贴板",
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
                    "新建分支...",
                    Some("Ctrl+Shift+B"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewBranch {
                                    start_point: None,
                                    base_label: "基于当前 HEAD 创建新分支".to_string(),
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
                    .child("分支排序方式：")
                    .into_any_element(),
            );
            for (id, label, ord) in [
                ("ctx-bsort-asc", "按字母升序 (A-Z)", SortOrder::AlphaAsc),
                ("ctx-bsort-desc", "按字母降序 (Z-A)", SortOrder::AlphaDesc),
                ("ctx-bsort-recent", "按最近提交", SortOrder::Recent),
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
                                    format!("✓ 分支已切换为「{label}」"),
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
                    "添加远程仓库...",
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
                    "抓取全部远端 (Fetch All)",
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
                    .child("分支排序方式：")
                    .into_any_element(),
            );
            for (id, label, ord) in [
                ("ctx-rsort-asc", "按字母升序 (A-Z)", SortOrder::AlphaAsc),
                ("ctx-rsort-desc", "按字母降序 (Z-A)", SortOrder::AlphaDesc),
                ("ctx-rsort-recent", "按最近提交", SortOrder::Recent),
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
                                    format!("✓ 分支已切换为「{label}」"),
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
                    format!("抓取 '{remote_name}'..."),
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
                    format!("编辑 '{remote_name}'..."),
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
                    format!("删除 '{remote_name}'..."),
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
                        "在浏览器中查看",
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
                    "添加远程仓库...",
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
                    "复制远程地址",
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
                                format!("✓ 已复制远程地址：{url6}"),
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
                    "新建标签...",
                    Some("Ctrl+Shift+G"),
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o1.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewTag {
                                    target: None,
                                    base_label: "在当前 HEAD 上创建标签".to_string(),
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
                    .child("标签排序方式：")
                    .into_any_element(),
            );
            for (id, label, ord) in [
                ("ctx-tsort-asc", "按字母升序 (A-Z)", SortOrder::AlphaAsc),
                ("ctx-tsort-desc", "按字母降序 (Z-A)", SortOrder::AlphaDesc),
                ("ctx-tsort-recent", "按最近提交", SortOrder::Recent),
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
                                    format!("✓ 标签已切换为「{label}」"),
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
                    "检出此标签 (Detached HEAD)",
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
                    "基于此标签新建分支...",
                    None,
                    false,
                    false,
                    theme,
                    move |_, window, cx| {
                        o2.update(cx, |s, cx| {
                            s.open_modal(
                                InputModalKind::NewBranch {
                                    start_point: Some(tn2.clone()),
                                    base_label: format!("基于标签 {tn2} 创建新分支"),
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
                    "推送标签到 'origin'",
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
                    "删除本地标签...",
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
                    "复制标签名",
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
                                format!("✓ 已复制标签名：{tn5}"),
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
                    "打开三方合并编辑器",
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
                    "采用当前分支 (Ours) 并暂存",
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
                    "采用传入分支 (Theirs) 并暂存",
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
                    "删除冲突文件并暂存",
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
                    "用默认程序打开",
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
                    "在文件资源管理器中显示",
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
                    "打开文件",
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
                    "在文件资源管理器中显示",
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
                    "查看文件历史 (History)...",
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
                    "逐行追溯 (Blame)...",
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
                        "在文件树中显示",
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
                    "复制相对路径",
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
                                format!("✓ 已复制路径：{p_cp}"),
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
                    "复制完整路径",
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
                                format!("✓ 已复制完整路径：{full_path}"),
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
                        "复制删除前文件内容"
                    } else {
                        "复制文件内容"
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
                        "另存删除前版本..."
                    } else {
                        "另存为..."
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
                        "用默认程序打开",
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
                    "在文件资源管理器中显示",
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
                        "查看文件历史",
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
                        "查看 Git Blame",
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
                    format!("取消暂存此文件夹 ({file_count} 个文件)")
                } else {
                    "取消暂存".to_string()
                }
            } else if is_dir {
                format!("暂存此文件夹 ({file_count} 个文件)")
            } else {
                "暂存".to_string()
            };
            list.push(
                menu_item(
                    "ctx-wt-toggle-stage",
                    stg_label,
                    Some("双击"),
                    target_paths.is_empty(),
                    false,
                    theme,
                    move |_, _, cx| {
                        o_stg.update(cx, |s, cx| s.close_menu(cx));
                        if staged {
                            let lbl = format!("取消暂存 {rp_stg}");
                            r_stg.update(cx, |r, cx| r.run_unstage_paths(paths_stg.clone(), lbl, cx));
                        } else {
                            let lbl = format!("暂存 {rp_stg}");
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
                    format!("丢弃此文件夹更改 ({file_count} 个文件)...")
                } else {
                    "丢弃更改...".to_string()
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
                    if staged { "全部取消暂存" } else { "全部暂存" },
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
                        format!("忽略文件夹「{leaf_name}/」(.gitignore)")
                    } else {
                        format!("忽略文件「{leaf_name}」(.gitignore)")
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
                                format!("忽略所有 {ext_pat} 文件 (.gitignore)"),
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
                    format!("储藏 {file_count} 个文件 (Stash)..."),
                    None,
                    target_paths.is_empty(),
                    false,
                    theme,
                    move |_, _, cx| {
                        o_stash.update(cx, |s, cx| s.close_menu(cx));
                        let lbl = format!("储藏 {rp_stash} ({file_count} 个文件)");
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
                    "复制相对路径",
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
                                format!("✓ 已复制路径：{rp_cp1}"),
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
                    "复制完整路径",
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
                                format!("✓ 已复制完整路径：{full_cp2}"),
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
                    "保存储藏 (Save Stash)...",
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
                        format!("清空全部储藏 ({stash_count} 条)..."),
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
                    "应用 (Apply)",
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
                    "弹出 (Pop)",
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
                    "重命名...",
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
                    "另存为补丁...",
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
                    "删除...",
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
                    "初始化并更新全部子模块 (Recursive)",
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
                    "同步子模块配置 (Sync)",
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
                    "添加子模块...",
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
                    format!("在新标签页中打开「{name}」"),
                    Some("双击"),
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
                    "初始化并更新此子模块",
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
                    "在文件资源管理器中显示",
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
                        "复制子模块地址",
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
                                    format!("✓ 已复制地址：{u}"),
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
                        format!("跳转到提交 {short_oid}"),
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
                            format!("穿透到此提交之前（Blame {prev_short}）"),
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
                        "复制完整 SHA",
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
                                    format!("✓ 已复制 SHA：{short_cp}"),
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
                        format!("复制作者（{author}）"),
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
                                    format!("✓ 已复制作者：{au_cp}"),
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
                        format!("复制日期（{date}）"),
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
                                    format!("✓ 已复制日期：{dt_cp}"),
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
                    "复制该行完整信息",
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
                                format!("✓ 已复制第 {lineno} 行 Blame 信息"),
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
                TabPosition::Top => "关闭右侧标签页",
                TabPosition::Left => "关闭下方标签页",
            };

            let (app_c, o_c) = (app_state.clone(), overlay.clone());
            list.push(
                menu_item(
                    "ctx-tab-close",
                    format!("关闭「{repo_name}」"),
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
                    "关闭其他标签页",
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
                    "关闭全部标签页",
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
                    "复制仓库路径",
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
                                format!("✓ 已复制路径：{path_text}"),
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
                    "在文件资源管理器中打开",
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
                        "重新打开最近关闭的仓库",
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
                        format!("暂存选中的 {cnt} 个未暂存文件"),
                        None,
                        is_busy,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            let lbl = format!("批量暂存 {cnt} 个文件");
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
                        format!("取消暂存选中的 {cnt} 个已暂存文件"),
                        None,
                        is_busy,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            let lbl = format!("批量取消暂存 {cnt} 个文件");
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
                        format!("储藏选中的 {cnt} 个文件"),
                        None,
                        is_busy,
                        false,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| s.close_menu(cx));
                            let lbl = format!("储藏选中的 {cnt} 个文件");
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
                        format!("丢弃选中的 {cnt} 个未暂存文件…"),
                        None,
                        is_busy,
                        true,
                        theme,
                        move |_, _, cx| {
                            o.update(cx, |s, cx| {
                                s.open_confirm(
                                    ConfirmModalKind::DiscardPaths {
                                        label: format!("选中的 {cnt} 个文件"),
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
                        format!("复制选中的 {cnt} 个文件路径"),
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
                                    format!("✓ 已复制 {cnt} 个文件路径"),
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
                    format!("取消多选（当前已选 {total} 项）"),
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
                        "对比这 2 个提交的差异",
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
                    format!("批量 Cherry-pick（{count} 个提交，按从旧到新）"),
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
                    format!("批量 Revert 撤销（{count} 个提交，按从新到旧）"),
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
                    format!("复制 {count} 个提交短 SHA"),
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
                                format!("✓ 已复制 {count} 个提交 SHA"),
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
                    format!("复制 {count} 个提交摘要"),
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
                                format!("✓ 已复制 {count} 个提交摘要"),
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
                    "取消多选",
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
                    "添加工作树（Worktree）…",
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
                        "清理失效工作树（发现缺失项）"
                    } else {
                        "清理失效工作树（Prune）"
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
                        "在新标签页中打开",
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
                        "在资源管理器中显示",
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
                        "在终端中打开",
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
                    "复制工作树路径",
                    None,
                    false,
                    false,
                    theme,
                    move |_, _, cx| {
                        o_cp.update(cx, |s, cx| s.close_menu(cx));
                        cx.write_to_clipboard(ClipboardItem::new_string(path_copy.clone()));
                        r_cp.update(cx, |s, cx| {
                            s.show_feedback(StatusBannerKind::Success, "✓ 已复制工作树路径", cx);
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
                            "解锁工作树",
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
                            "锁定工作树…",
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
                            "移除工作树…",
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
                            "强制移除工作树（忽略未提交更改）…",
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
                        "清理失效工作树（Prune）",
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
            r.show_feedback(StatusBannerKind::Error, "输入内容不能为空", cx);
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
            ("新建分支", base_label.clone(), "创建并检出")
        }
        InputModalKind::NewTag { base_label, .. } => ("新建标签", base_label.clone(), "创建标签"),
        InputModalKind::RenameBranch { old_name } => (
            "重命名分支",
            format!("将本地分支 {old_name} 重命名为："),
            "确认重命名",
        ),
        InputModalKind::RenameStash { name, .. } => (
            "重命名储藏",
            format!("为储藏 {name} 输入新的备注名称："),
            "确认重命名",
        ),
        InputModalKind::AddSubmodule => (
            "添加子模块 (Submodule)",
            "输入「仓库地址 [本地路径]」（空格分隔，路径可省略）".to_string(),
            "添加子模块",
        ),
        InputModalKind::LockWorktree { name, .. } => (
            "锁定工作树",
            format!("锁定工作树「{name}」防止被误删或清理（锁定原因可选，留空直接确认）："),
            "确认锁定",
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
                                    .label("取消")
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
                "确认删除未跟踪文件"
            } else {
                "确认丢弃文件更改"
            },
            if *is_untracked {
                format!("将永久删除未跟踪文件「{path}」，此操作不可撤销。")
            } else {
                format!("将丢弃「{path}」中所有未暂存的修改并还原至上次提交状态，此操作不可撤销。")
            },
            if *is_untracked { "确认删除" } else { "确认丢弃" },
        ),
        ConfirmModalKind::DiscardPaths { label, items } => (
            "确认丢弃文件夹更改",
            format!(
                "将丢弃「{label}」下的 {} 个文件修改（未跟踪文件将被永久删除），此操作不可撤销。",
                items.len()
            ),
            "确认丢弃",
        ),
        ConfirmModalKind::DiscardHunk { hunk_idx, file_path } => (
            "确认丢弃变更块",
            format!(
                "将丢弃「{file_path}」中的第 {} 个变更块（Hunk），此操作不可撤销。",
                hunk_idx + 1
            ),
            "丢弃此块",
        ),
        ConfirmModalKind::DiscardSelectedLines { count, file_path } => (
            "确认丢弃选中行",
            format!(
                "将丢弃「{file_path}」中选中的 {count} 行更改，此操作不可撤销。"
            ),
            "丢弃选中行",
        ),
        ConfirmModalKind::DropStash { name, message, .. } => (
            "确认删除储藏",
            format!("确定永久删除储藏「{name}」（{message}）吗？此操作不可撤销。"),
            "删除储藏",
        ),
        ConfirmModalKind::ClearStashes { count } => (
            "确认清空全部储藏",
            format!("确定永久清空全部 {count} 条储藏记录吗？此操作不可撤销。"),
            "全部清空",
        ),
        ConfirmModalKind::DeleteBranch { branch_name } => (
            "确认删除本地分支",
            format!("确定删除本地分支「{branch_name}」吗？"),
            "删除分支",
        ),
        ConfirmModalKind::ForceDeleteBranch { branch_name, .. } => (
            "分支尚未完全合并",
            format!("分支「{branch_name}」包含尚未合并到当前分支的提交。是否强制删除 (-D)？强制删除后可尝试在 Reflog 中找回。"),
            "强制删除 (-D)",
        ),
        ConfirmModalKind::DirtyCheckout {
            target,
            changed_count,
            has_conflicts,
        } => {
            if *has_conflicts {
                (
                    "工作区存在未解决的合并冲突",
                    format!(
                        "当前工作区存在未解决的合并冲突（共 {changed_count} 个变更文件），无法自动储藏。请先解决冲突后再切换到{}。",
                        target.display_label()
                    ),
                    "直接切换",
                )
            } else {
                (
                    "工作区存在未提交更改",
                    format!(
                        "当前工作区有 {changed_count} 个未提交的文件更改，直接切换到{}可能产生冲突。推荐先自动储藏再切换（切换后可在「储藏列表」恢复）。",
                        target.display_label()
                    ),
                    "储藏并切换",
                )
            }
        }
        ConfirmModalKind::DeleteRemoteBranch { full_name, .. } => (
            "确认删除远端分支",
            format!("确定删除远端分支「{full_name}」吗？此操作将直接删除远程仓库上的分支。"),
            "删除远端分支",
        ),
        ConfirmModalKind::DeleteRemote { name } => (
            "确认删除远程仓库",
            format!("确定移除本地配置的远程仓库「{name}」吗？（不会影响远端服务器上的数据）"),
            "删除远端",
        ),
        ConfirmModalKind::DeleteTag { tag_name } => (
            "确认删除本地标签",
            format!("确定删除本地标签「{tag_name}」吗？"),
            "删除标签",
        ),
        ConfirmModalKind::ResetCommit {
            short_oid,
            branch_label,
            ..
        } => (
            "确认重置当前分支",
            format!("将分支「{branch_label}」重置（Mixed）到提交 {short_oid}，当前之后的提交将变为工作区未暂存更改。"),
            "确认重置",
        ),
        ConfirmModalKind::RemoveWorktree { name, path, force } => {
            if *force {
                (
                    "确认强制移除工作树",
                    format!("强制移除工作树「{name}」（{path}）？该目录下所有未提交更改将被直接丢弃，无法恢复。"),
                    "强制移除",
                )
            } else {
                (
                    "确认移除工作树",
                    format!("确定移除工作树「{name}」（{path}）吗？（关联分支本身不会被删除）"),
                    "确认移除",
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
                                    .label("取消")
                                    .on_click(move |_, _, cx| {
                                        overlay_cancel.update(cx, |s, cx| s.close_confirm(cx));
                                    }),
                            )
                            .when_some(dirty_target_for_direct, |row, target| {
                                row.child(
                                    Button::new("confirm-dirty-direct")
                                        .outline()
                                        .small()
                                        .label("直接切换")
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
                                                let lbl = format!("丢弃 {label}");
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
