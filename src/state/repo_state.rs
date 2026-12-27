use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::config::AppConfig;
use crate::git::cli;
use crate::git::patch::{PatchMode, build_hunk_patch, build_lines_patch};
use crate::git::reader::GitReader;
use crate::git::types::{
    BlameLine, BranchInfo, CommitDetail, CommitSummary, CompareDetail, CompareTarget,
    DateRangeFilter, DiffFile, DiffLoadOptions, DiffViewMode, FileHistoryEntry,
    FileInspectorMode, FilePreviewContent, ImageDiffMode, MainViewMode, ReflogEntryInfo,
    RepoOperationState, StashEntry, SubmoduleInfo, TagInfo, TreeDirEntry, WorkingTreeStatus,
};
use crate::git::watcher::RepoWatcher;
use crate::graph::layout::{GraphRow, compute_graph_rows};
use crate::ui::avatar::prefetch_avatars;

const MAX_COMMITS_LIMIT: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BranchScope {
    #[default]
    AllBranches,
    CurrentBranch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailTab {
    #[default]
    Details,
    Changes,
    FileTree,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    AlphaAsc,
    AlphaDesc,
    Recent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBannerKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct StatusBanner {
    pub kind: StatusBannerKind,
    pub text: String,
    pub seq: u64,
}

struct RepoSnapshot {
    branches: Vec<BranchInfo>,
    tags: Vec<TagInfo>,
    remotes: Vec<String>,
    remote_urls: BTreeMap<String, String>,
    stashes: Vec<StashEntry>,
    submodules: Vec<SubmoduleInfo>,
    commits: Vec<CommitSummary>,
    graph_rows: Vec<GraphRow>,
    head_oid: Option<String>,
    head_ancestors: HashSet<String>,
    repo_operation: RepoOperationState,
    working_tree: WorkingTreeStatus,
}

/// 从当前 HEAD 出发沿 parent 边收集所有可达祖先提交 OID，用于区分当前分支历史与其他分支提交
pub fn compute_head_ancestors(commits: &[CommitSummary], head_oid: Option<&str>) -> HashSet<String> {
    let Some(start) = head_oid.filter(|s| !s.is_empty()) else {
        return HashSet::new();
    };
    let by_oid: std::collections::HashMap<&str, &CommitSummary> = commits
        .iter()
        .map(|c| (c.oid.as_str(), c))
        .collect();
    let mut visited: HashSet<String> = HashSet::new();
    let mut stack: Vec<&str> = vec![start];
    while let Some(oid) = stack.pop() {
        if !visited.insert(oid.to_string()) {
            continue;
        }
        if let Some(commit) = by_oid.get(oid) {
            for parent in &commit.parents {
                if !visited.contains(parent.as_str()) {
                    stack.push(parent.as_str());
                }
            }
        }
    }
    visited
}

pub struct RepoState {
    pub repo_path: PathBuf,
    pub active_view: MainViewMode,
    pub detail_tab: DetailTab,
    pub diff_mode: DiffViewMode,
    pub diff_options: DiffLoadOptions,
    pub diff_wrap_lines: bool,
    pub diff_search_query: String,
    pub diff_search_active_index: usize,
    pub diff_scroll_handle: ScrollHandle,
    pub image_diff_mode: ImageDiffMode,
    pub branch_scope: BranchScope,
    pub branch_sort: SortOrder,
    pub tag_sort: SortOrder,
    pub branches: Vec<BranchInfo>,
    pub tags: Vec<TagInfo>,
    pub remotes: Vec<String>,
    pub remote_urls: BTreeMap<String, String>,
    pub stashes: Vec<StashEntry>,
    pub submodules: Vec<SubmoduleInfo>,
    pub commits: Vec<CommitSummary>,
    pub graph_rows: Vec<GraphRow>,
    pub head_oid: Option<String>,
    pub head_ancestors: HashSet<String>,
    pub repo_operation: RepoOperationState,
    pub is_rebasing: bool,
    pub search_query: String,
    pub branch_filter: String,
    pub collapsed_groups: HashSet<String>,
    pub filtered_indices: Vec<usize>,
    pub selected_commit: Option<String>,
    pub selected_diff: Option<CommitDetail>,
    pub selected_file_index: usize,
    /// 提交文件树按目录缓存：key 为目录相对路径（`""` 表示根目录）
    pub commit_tree_children: BTreeMap<String, Vec<TreeDirEntry>>,
    /// 提交文件树当前已展开的目录路径集合
    pub expanded_tree_dirs: HashSet<String>,
    /// 提交文件树正在异步加载子项的目录路径集合
    pub loading_tree_dirs: HashSet<String>,
    pub commit_tree_oid: Option<String>,
    pub selected_tree_file: Option<String>,
    pub selected_tree_preview: Option<FilePreviewContent>,
    pub is_loading_tree: bool,
    pub is_loading_tree_preview: bool,
    pub selected_stash_index: Option<usize>,
    pub selected_stash_detail: Option<CommitDetail>,
    pub selected_stash_file_index: usize,
    pub is_loading_stash: bool,
    pub working_tree: WorkingTreeStatus,
    pub selected_wt_file: Option<(String, bool)>,
    pub selected_wt_diff: Option<DiffFile>,
    /// 本地更改 Diff 中按行选中的集合，元素为 `(hunk_idx, line_idx)`
    pub selected_diff_lines: HashSet<(usize, usize)>,
    /// 本地更改 Diff 鼠标拖拽选行锚点 `(hunk_idx, line_idx)`
    pub diff_drag_anchor: Option<(usize, usize)>,
    /// 当前是否处于鼠标拖拽选行中
    pub diff_drag_active: bool,
    /// 按仓库隔离的提交标题草稿
    pub commit_draft_subject: String,
    /// 按仓库隔离的提交正文草稿
    pub commit_draft_body: String,
    /// 提交成功后待比对清空的 `(submitted_subject, submitted_body)` 快照（仅在输入框未改写时清空）
    pub pending_clear_commit_snapshot: Option<(String, String)>,
    /// 提交区「修改上次提交 (Amend)」开关
    pub amend_mode: bool,
    /// 提交区「提交并推送」开关
    pub commit_and_push: bool,
    /// 提交区「历史提交消息」下拉面板开关
    pub show_commit_history_menu: bool,
    /// 本地更改列表视图模式：false=目录树，true=扁平列表
    pub changes_flat_mode: bool,
    /// 本地更改文件搜索过滤关键字
    pub changes_filter: String,
    // ---- 第二阶段 2A：文件历史与 Git Blame ----
    pub file_inspector_path: Option<String>,
    pub file_inspector_rev: Option<String>,
    pub file_inspector_mode: FileInspectorMode,
    pub file_inspector_return_view: MainViewMode,
    pub file_history_entries: Vec<FileHistoryEntry>,
    pub selected_file_history_oid: Option<String>,
    pub selected_file_history_diff: Option<DiffFile>,
    pub is_loading_file_history: bool,
    pub is_loading_file_history_diff: bool,
    pub file_blame_lines: Vec<BlameLine>,
    pub is_loading_file_blame: bool,
    // ---- 第二阶段 2B：双提交 / 双分支差异对比 ----
    pub compare_pin: Option<CompareTarget>,
    pub compare_detail: Option<CompareDetail>,
    pub selected_compare_file_index: usize,
    pub is_loading_compare: bool,
    pub compare_return_view: MainViewMode,
    // ---- 第二阶段 2C：高级提交搜索 ----
    pub search_date_range: DateRangeFilter,
    pub search_regex_mode: bool,
    pub search_advanced_open: bool,
    pub search_author_filter: String,
    pub search_path_filter: String,
    pub search_code_filter: String,
    pub search_advanced_oids: Option<HashSet<String>>,
    pub is_searching_advanced: bool,
    search_advanced_seq: u64,
    // ---- 第二阶段 2D：Reflog 面板 ----
    pub reflog_entries: Vec<ReflogEntryInfo>,
    pub selected_reflog_index: Option<usize>,
    pub is_loading_reflog: bool,
    pub is_loading: bool,
    pub is_loading_diff: bool,
    pub is_busy: bool,
    pub last_error: Option<String>,
    pub status_banner: Option<StatusBanner>,
    banner_seq: u64,
    pending_jump_to_head: bool,
    /// 上次后台自动抓取完成时间（本地 HH:MM）
    pub last_auto_fetch_time: Option<String>,
    /// 后台自动抓取前记录的 behind 基准（绑定分支名与重载代次，避免串用或失败残留）
    pending_auto_fetch_check: Option<AutoFetchBehindCheck>,
    /// 删除未合并分支失败后，待弹出「强制删除 (-D)」确认弹窗的分支名
    pub pending_force_delete_branch: Option<String>,
    /// 上次触发 reload 的时间点（用于窗口重新激活时的防抖刷新）
    last_reload_at: Instant,
    /// 每次 reload 递增的代次，用于关联异步回调归属
    reload_gen: u64,
    /// 上次 reload 时的轻量仓库指纹（分支 tip + 工作区状态/文件修改时间 + 暂停操作态）
    last_repo_fingerprint: Option<String>,
    pub list_scroll_handle: UniformListScrollHandle,
    _load_task: Option<Task<()>>,
    _stale_check_task: Option<Task<()>>,
    _diff_task: Option<Task<()>>,
    _tree_task: Option<Task<()>>,
    _tree_dir_tasks: HashMap<String, Task<()>>,
    _tree_preview_task: Option<Task<()>>,
    _stash_detail_task: Option<Task<()>>,
    _wt_diff_task: Option<Task<()>>,
    _file_history_task: Option<Task<()>>,
    _file_history_diff_task: Option<Task<()>>,
    _file_blame_task: Option<Task<()>>,
    _compare_task: Option<Task<()>>,
    _reflog_task: Option<Task<()>>,
    _advanced_search_task: Option<Task<()>>,
    _action_task: Option<Task<()>>,
    _avatar_task: Option<Task<()>>,
    _watcher_task: Option<Task<()>>,
    _banner_clear_task: Option<Task<()>>,
}

impl RepoState {
    pub fn new(repo_path: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut state = Self {
            repo_path,
            active_view: MainViewMode::History,
            detail_tab: DetailTab::Details,
            diff_mode: DiffViewMode::Unified,
            diff_options: DiffLoadOptions::default(),
            diff_wrap_lines: false,
            diff_search_query: String::new(),
            diff_search_active_index: 0,
            diff_scroll_handle: ScrollHandle::new(),
            image_diff_mode: ImageDiffMode::SideBySide,
            branch_scope: BranchScope::AllBranches,
            branch_sort: SortOrder::AlphaAsc,
            tag_sort: SortOrder::AlphaAsc,
            branches: Vec::new(),
            tags: Vec::new(),
            remotes: Vec::new(),
            remote_urls: BTreeMap::new(),
            stashes: Vec::new(),
            submodules: Vec::new(),
            commits: Vec::new(),
            graph_rows: Vec::new(),
            head_oid: None,
            head_ancestors: HashSet::new(),
            repo_operation: RepoOperationState::None,
            is_rebasing: false,
            search_query: String::new(),
            branch_filter: String::new(),
            collapsed_groups: HashSet::new(),
            filtered_indices: Vec::new(),
            selected_commit: None,
            selected_diff: None,
            selected_file_index: 0,
            commit_tree_children: BTreeMap::new(),
            expanded_tree_dirs: HashSet::new(),
            loading_tree_dirs: HashSet::new(),
            commit_tree_oid: None,
            selected_tree_file: None,
            selected_tree_preview: None,
            is_loading_tree: false,
            is_loading_tree_preview: false,
            selected_stash_index: None,
            selected_stash_detail: None,
            selected_stash_file_index: 0,
            is_loading_stash: false,
            working_tree: WorkingTreeStatus::default(),
            selected_wt_file: None,
            selected_wt_diff: None,
            selected_diff_lines: HashSet::new(),
            diff_drag_anchor: None,
            diff_drag_active: false,
            commit_draft_subject: String::new(),
            commit_draft_body: String::new(),
            pending_clear_commit_snapshot: None,
            amend_mode: false,
            commit_and_push: false,
            show_commit_history_menu: false,
            changes_flat_mode: false,
            changes_filter: String::new(),
            file_inspector_path: None,
            file_inspector_rev: None,
            file_inspector_mode: FileInspectorMode::History,
            file_inspector_return_view: MainViewMode::History,
            file_history_entries: Vec::new(),
            selected_file_history_oid: None,
            selected_file_history_diff: None,
            is_loading_file_history: false,
            is_loading_file_history_diff: false,
            file_blame_lines: Vec::new(),
            is_loading_file_blame: false,
            compare_pin: None,
            compare_detail: None,
            selected_compare_file_index: 0,
            is_loading_compare: false,
            compare_return_view: MainViewMode::History,
            search_date_range: DateRangeFilter::All,
            search_regex_mode: false,
            search_advanced_open: false,
            search_author_filter: String::new(),
            search_path_filter: String::new(),
            search_code_filter: String::new(),
            search_advanced_oids: None,
            is_searching_advanced: false,
            search_advanced_seq: 0,
            reflog_entries: Vec::new(),
            selected_reflog_index: None,
            is_loading_reflog: false,
            is_loading: false,
            is_loading_diff: false,
            is_busy: false,
            last_error: None,
            status_banner: None,
            banner_seq: 0,
            pending_jump_to_head: false,
            last_auto_fetch_time: None,
            pending_auto_fetch_check: None,
            pending_force_delete_branch: None,
            last_reload_at: Instant::now(),
            reload_gen: 0,
            last_repo_fingerprint: None,
            list_scroll_handle: UniformListScrollHandle::new(),
            _load_task: None,
            _stale_check_task: None,
            _diff_task: None,
            _tree_task: None,
            _tree_dir_tasks: HashMap::new(),
            _tree_preview_task: None,
            _stash_detail_task: None,
            _wt_diff_task: None,
            _file_history_task: None,
            _file_history_diff_task: None,
            _file_blame_task: None,
            _compare_task: None,
            _reflog_task: None,
            _advanced_search_task: None,
            _action_task: None,
            _avatar_task: None,
            _watcher_task: None,
            _banner_clear_task: None,
        };
        state.start_watcher(cx);
        state.reload(cx);
        state
    }

    fn start_watcher(&mut self, cx: &mut Context<Self>) {
        let path = self.repo_path.clone();
        let Some(watcher) = RepoWatcher::start(&path) else {
            return;
        };
        let timer = cx.background_executor().clone();
        self._watcher_task = Some(cx.spawn(async move |this, cx| {
            loop {
                timer.timer(Duration::from_millis(1000)).await;
                if watcher.take_dirty() {
                    let ok = this.update(cx, |state, cx| {
                        if !state.is_busy && !state.is_loading {
                            state.reload(cx);
                        }
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            }
        }));
    }

    pub fn display_name(&self) -> String {
        self.repo_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.repo_path.display().to_string())
    }

    pub fn current_branch_name(&self) -> Option<&str> {
        self.branches
            .iter()
            .find(|b| !b.is_remote && b.is_head)
            .map(|b| b.name.as_str())
    }

    /// 返回当前 HEAD 分支相对上游远端的 (ahead, behind) 提交数
    pub fn head_ahead_behind(&self) -> (usize, usize) {
        self.branches
            .iter()
            .find(|b| !b.is_remote && b.is_head)
            .map(|b| (b.ahead, b.behind))
            .unwrap_or((0, 0))
    }

    /// 获取当前选中提交的引用标签列表（用于在提交详情区展示 REFS）
    pub fn selected_commit_refs(&self) -> Vec<crate::git::types::RefBadge> {
        let Some(oid) = self.selected_commit.as_deref() else {
            return Vec::new();
        };
        self.commits
            .iter()
            .find(|c| c.oid == oid)
            .map(|c| c.refs.clone())
            .unwrap_or_default()
    }

    /// 展示即时操作反馈横幅（Success 自动 4 秒后消失，Error 保持至手动关闭或下次操作）
    pub fn show_feedback(&mut self, kind: StatusBannerKind, text: impl Into<String>, cx: &mut Context<Self>) {
        self.banner_seq += 1;
        let seq = self.banner_seq;
        self.status_banner = Some(StatusBanner {
            kind,
            text: text.into(),
            seq,
        });
        cx.notify();

        if matches!(kind, StatusBannerKind::Success) {
            let timer = cx.background_executor().clone();
            self._banner_clear_task = Some(cx.spawn(async move |this, cx| {
                timer.timer(Duration::from_secs(4)).await;
                let _ = this.update(cx, |state, cx| {
                    if state.status_banner.as_ref().is_some_and(|b| b.seq == seq) {
                        state.status_banner = None;
                        cx.notify();
                    }
                });
            }));
        } else {
            self._banner_clear_task = None;
        }
    }

    pub fn clear_banner(&mut self, cx: &mut Context<Self>) {
        self.status_banner = None;
        cx.notify();
    }

    /// 窗口重新获得焦点时的轻量变更检测 + 防抖静默刷新：
    /// 先在后台快速比对仓库指纹（HEAD/分支/工作区状态与文件修改时间），无变动时直接跳过全量 reload，避免清空选区和重复扫描万级提交。
    pub fn reload_if_stale(&mut self, min_interval: Duration, cx: &mut Context<Self>) {
        if self.is_loading || self.is_busy || self.last_reload_at.elapsed() < min_interval {
            return;
        }
        let path = self.repo_path.clone();
        let prev_fp = self.last_repo_fingerprint.clone();
        let bg = cx.background_executor().clone();
        self._stale_check_task = Some(cx.spawn(async move |this, cx| {
            let current_fp = bg
                .spawn(async move { compute_repo_fingerprint(&path) })
                .await;
            let changed = match (&prev_fp, &current_fp) {
                (Some(old), Some(new)) => old != new,
                _ => true,
            };
            let _ = this.update(cx, |state, cx| {
                if changed {
                    if !state.is_loading && !state.is_busy {
                        state.reload(cx);
                    }
                } else {
                    state.last_reload_at = Instant::now();
                }
            });
        }));
    }

    /// 后台线程异步加载仓库分支、Tag、提交历史、泳道与工作区状态
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.is_loading = true;
        self.last_reload_at = Instant::now();
        self.reload_gen = self.reload_gen.wrapping_add(1);
        let this_gen = self.reload_gen;
        self.last_error = None;
        cx.notify();

        let path = self.repo_path.clone();
        let scope = self.branch_scope;
        let bg = cx.background_executor().clone();

        self._load_task = Some(cx.spawn(async move |this, cx| {
            let result: anyhow::Result<(RepoSnapshot, Option<String>)> = bg
                .spawn(async move {
                    let mut reader = GitReader::open(&path)?;
                    let branches = reader.load_branches()?;
                    let tags = reader.load_tags()?;
                    let remotes = reader.load_remotes()?;
                    let remote_urls = reader.load_remote_urls().unwrap_or_default();
                    let stashes = reader.load_stashes().unwrap_or_default();
                    let submodules = reader.load_submodules().unwrap_or_default();
                    let branch_ref = match scope {
                        BranchScope::AllBranches => None,
                        BranchScope::CurrentBranch => Some("HEAD"),
                    };
                    let commits = reader.load_commits(branch_ref, MAX_COMMITS_LIMIT)?;
                    let graph_rows = compute_graph_rows(&commits);
                    let head_oid = branches
                        .iter()
                        .find(|b| !b.is_remote && b.is_head)
                        .map(|b| b.target_oid.clone())
                        .or_else(|| {
                            commits
                                .iter()
                                .find(|c| c.refs.iter().any(|r| r.is_head))
                                .map(|c| c.oid.clone())
                        });
                    let head_ancestors = compute_head_ancestors(&commits, head_oid.as_deref());
                    let repo_operation = reader.operation_state();
                    let working_tree = reader.load_working_tree_status()?;
                    let fingerprint = Some(build_repo_fingerprint(
                        &path,
                        &branches,
                        &working_tree,
                        repo_operation,
                    ));
                    Ok((
                        RepoSnapshot {
                            branches,
                            tags,
                            remotes,
                            remote_urls,
                            stashes,
                            submodules,
                            commits,
                            graph_rows,
                            head_oid,
                            head_ancestors,
                            repo_operation,
                            working_tree,
                        },
                        fingerprint,
                    ))
                })
                .await;

            let _ = this.update(cx, |state, cx| {
                state.is_loading = false;
                match result {
                    Ok((snapshot, fingerprint)) => {
                        state.branches = snapshot.branches;
                        state.tags = snapshot.tags;
                        state.remotes = snapshot.remotes;
                        state.remote_urls = snapshot.remote_urls;
                        state.stashes = snapshot.stashes;
                        state.submodules = snapshot.submodules;
                        state.commits = snapshot.commits;
                        state.graph_rows = snapshot.graph_rows;
                        state.head_oid = snapshot.head_oid;
                        state.head_ancestors = snapshot.head_ancestors;
                        state.repo_operation = snapshot.repo_operation;
                        state.is_rebasing = snapshot.repo_operation == RepoOperationState::Rebasing;
                        state.working_tree = snapshot.working_tree;
                        state.last_repo_fingerprint = fingerprint;
                        state.last_error = None;
                        state.recompute_filtered_indices();

                        // 若本次重载源自后台自动抓取，仅在代次与分支均匹配时对比 behind 增量并提示
                        let cur_branch = state.current_branch_name().map(str::to_string);
                        let new_behind = state.head_ahead_behind().1;
                        if let Some(delta) = evaluate_auto_fetch_behind(
                            &mut state.pending_auto_fetch_check,
                            this_gen,
                            cur_branch.as_deref(),
                            new_behind,
                            true,
                        ) {
                            state.show_feedback(
                                StatusBannerKind::Success,
                                format!("↓ 远端新增 {delta} 个提交，可点击「拉取」同步"),
                                cx,
                            );
                        }

                        // 后台按去重邮箱预取真实头像
                        state.trigger_avatar_prefetch(cx);

                        let should_jump_to_head = state.pending_jump_to_head;
                        state.pending_jump_to_head = false;

                        if should_jump_to_head
                            && let Some(head_oid) = state.head_oid.clone()
                        {
                            state.jump_to_oid(head_oid, cx);
                        } else {
                            let next_oid = state
                                .selected_commit
                                .clone()
                                .filter(|oid| state.commits.iter().any(|c| &c.oid == oid))
                                .or_else(|| {
                                    state
                                        .head_oid
                                        .clone()
                                        .filter(|oid| state.commits.iter().any(|c| &c.oid == oid))
                                })
                                .or_else(|| state.commits.first().map(|c| c.oid.clone()));
                            if let Some(oid) = next_oid {
                                let same_commit_loaded = state.selected_commit.as_deref()
                                    == Some(oid.as_str())
                                    && state
                                        .selected_diff
                                        .as_ref()
                                        .is_some_and(|d| d.oid == oid);
                                if !same_commit_loaded {
                                    state.select_commit(oid, cx);
                                }
                            } else {
                                state.selected_commit = None;
                                state.selected_diff = None;
                            }
                        }

                        // 若当前在「本地更改」视图，同步刷新选中的工作区文件 Diff（内容未变时保留按行选区）
                        if let Some((wt_path, staged)) = state.selected_wt_file.clone() {
                            let still_exists = if staged {
                                state.working_tree.staged.iter().any(|f| f.path == wt_path)
                            } else {
                                state.working_tree.unstaged.iter().any(|f| f.path == wt_path)
                                    || state.working_tree.conflicted.iter().any(|f| f.path == wt_path)
                            };
                            if still_exists {
                                state.load_working_tree_file_diff_internal(wt_path, staged, true, cx);
                            } else {
                                state.selected_wt_file = None;
                                state.selected_wt_diff = None;
                                state.selected_diff_lines.clear();
                            }
                        } else {
                            state.selected_diff_lines.clear();
                        }

                        // 同步刷新当前选中的 Stash 详情
                        if let Some(stash_idx) = state.selected_stash_index {
                            if state.stashes.iter().any(|s| s.index == stash_idx) {
                                state.load_stash_detail_for(stash_idx, cx);
                            } else if let Some(first) = state.stashes.first().map(|s| s.index) {
                                state.load_stash_detail_for(first, cx);
                            } else {
                                state.selected_stash_index = None;
                                state.selected_stash_detail = None;
                                if state.active_view == MainViewMode::Stash {
                                    state.active_view = MainViewMode::History;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        let _ = evaluate_auto_fetch_behind(
                            &mut state.pending_auto_fetch_check,
                            this_gen,
                            None,
                            0,
                            false,
                        );
                        state.last_error = Some(format!("{err:#}"));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn trigger_avatar_prefetch(&mut self, cx: &mut Context<Self>) {
        let mut seen = HashSet::new();
        let mut authors = Vec::new();
        for c in self.commits.iter().take(300) {
            let email = c.author_email.trim().to_lowercase();
            if !email.is_empty() && seen.insert(email) {
                authors.push((c.author.clone(), c.author_email.clone()));
            }
        }
        if authors.is_empty() {
            return;
        }
        let cfg = AppConfig::load();
        let bg = cx.background_executor().clone();
        self._avatar_task = Some(cx.spawn(async move |this, cx| {
            let changed = bg
                .spawn(async move {
                    prefetch_avatars(
                        authors,
                        cfg.avatar_gravatar_template,
                        cfg.avatar_github_id_template,
                        cfg.avatar_github_user_template,
                    )
                })
                .await;
            if changed {
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        }));
    }

    /// 选中提交并在后台线程异步加载文件变更与 Diff
    pub fn select_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        self.selected_commit = Some(oid.clone());
        self.is_loading_diff = true;
        self.selected_file_index = 0;
        if self.commit_tree_oid.as_deref() != Some(oid.as_str()) {
            self.commit_tree_children.clear();
            self.expanded_tree_dirs.clear();
            self.loading_tree_dirs.clear();
            self._tree_dir_tasks.clear();
            self.commit_tree_oid = None;
            self.selected_tree_file = None;
            self.selected_tree_preview = None;
        }
        cx.notify();

        let path = self.repo_path.clone();
        let target_oid = oid.clone();
        let diff_opts = self.diff_options;
        let bg = cx.background_executor().clone();

        self._diff_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&path)?;
                    reader.load_commit_detail_with_options(&target_oid, diff_opts)
                })
                .await;

            let _ = this.update(cx, |state, cx| {
                if state.selected_commit.as_deref() != Some(oid.as_str()) {
                    return;
                }
                state.is_loading_diff = false;
                match result {
                    Ok(detail) => {
                        state.selected_diff = Some(detail);
                        state.selected_file_index = 0;
                    }
                    Err(err) => {
                        state.last_error = Some(format!("加载提交详情失败: {err:#}"));
                    }
                }
                cx.notify();
            });
        }));

        if self.detail_tab == DetailTab::FileTree {
            self.ensure_commit_tree_loaded(cx);
        }
    }

    /// 键盘上下方向键切换选中提交并自动滚动到可见区
    pub fn step_selected_commit(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.filtered_indices.is_empty() {
            return;
        }
        let current_pos = self.selected_commit.as_deref().and_then(|oid| {
            self.filtered_indices
                .iter()
                .position(|&idx| self.commits.get(idx).is_some_and(|c| c.oid == oid))
        });
        let next_pos = match current_pos {
            Some(pos) => {
                let target = pos as isize + delta;
                target.clamp(0, (self.filtered_indices.len() - 1) as isize) as usize
            }
            None => 0,
        };
        if let Some(oid) = self
            .filtered_indices
            .get(next_pos)
            .and_then(|&idx| self.commits.get(idx))
            .map(|c| c.oid.clone())
        {
            self.list_scroll_handle
                .scroll_to_item(next_pos, ScrollStrategy::Center);
            self.select_commit(oid, cx);
        }
    }

    /// 跳转到提交列表首条（Home）或末条（End）并自动滚动到可见区
    pub fn jump_selected_commit_edge(&mut self, to_end: bool, cx: &mut Context<Self>) {
        if self.filtered_indices.is_empty() {
            return;
        }
        let target_pos = if to_end {
            self.filtered_indices.len() - 1
        } else {
            0
        };
        if let Some(oid) = self
            .filtered_indices
            .get(target_pos)
            .and_then(|&idx| self.commits.get(idx))
            .map(|c| c.oid.clone())
        {
            self.list_scroll_handle.scroll_to_item(
                target_pos,
                if to_end {
                    ScrollStrategy::Bottom
                } else {
                    ScrollStrategy::Top
                },
            );
            self.select_commit(oid, cx);
        }
    }

    /// 选中工作区文件并在后台加载其 Diff
    pub fn select_working_tree_file(
        &mut self,
        file_path: String,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        self.load_working_tree_file_diff_internal(file_path, staged, false, cx);
    }

    fn load_working_tree_file_diff_internal(
        &mut self,
        file_path: String,
        staged: bool,
        preserve_selection_if_unchanged: bool,
        cx: &mut Context<Self>,
    ) {
        let same_target = self.selected_wt_file.as_ref() == Some(&(file_path.clone(), staged));
        self.selected_wt_file = Some((file_path.clone(), staged));
        if !(preserve_selection_if_unchanged && same_target) {
            self.selected_diff_lines.clear();
        }
        cx.notify();

        let repo_path = self.repo_path.clone();
        let target = file_path.clone();
        let diff_opts = self.diff_options;
        let bg = cx.background_executor().clone();

        self._wt_diff_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_working_tree_file_diff_with_options(&target, staged, diff_opts)
                })
                .await;

            let _ = this.update(cx, |state, cx| {
                if state.selected_wt_file.as_ref() != Some(&(file_path, staged)) {
                    return;
                }
                match result {
                    Ok(diff) => {
                        let unchanged = preserve_selection_if_unchanged
                            && match (state.selected_wt_diff.as_ref(), diff.as_ref()) {
                                (Some(old), Some(new)) => old.hunks == new.hunks,
                                (None, None) => true,
                                _ => false,
                            };
                        if !unchanged {
                            state.selected_diff_lines.clear();
                        }
                        state.selected_wt_diff = diff;
                    }
                    Err(err) => {
                        state.selected_diff_lines.clear();
                        state.selected_wt_diff = None;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("读取工作区 Diff 失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 统一异步执行 Git 写操作/网络命令并提供即时反馈
    fn run_git_action<F>(&mut self, label: impl Into<String>, cx: &mut Context<Self>, op: F)
    where
        F: FnOnce(PathBuf) -> anyhow::Result<String> + Send + 'static,
    {
        let label = label.into();
        self.is_busy = true;
        self.show_feedback(StatusBannerKind::Info, format!("正在执行 {label}..."), cx);

        let path = self.repo_path.clone();
        let bg = cx.background_executor().clone();
        self._action_task = Some(cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { op(path) }).await;
            let _ = this.update(cx, |state, cx| {
                state.is_busy = false;
                match result {
                    Ok(output) => {
                        let brief = output
                            .lines()
                            .find(|l| !l.trim().is_empty())
                            .map(|l| l.trim())
                            .unwrap_or("");
                        let msg = if brief.is_empty() || brief.len() > 80 {
                            format!("✓ {label}完成")
                        } else {
                            format!("✓ {label}完成：{brief}")
                        };
                        state.show_feedback(StatusBannerKind::Success, msg, cx);
                        state.reload(cx);
                    }
                    Err(err) => {
                        state.pending_jump_to_head = false;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("{label}失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn run_fetch(&mut self, cx: &mut Context<Self>) {
        self.run_git_action("抓取 (Fetch)", cx, |p| cli::fetch(&p));
    }

    pub fn run_fetch_with_options(
        &mut self,
        remote: Option<String>,
        fetch_all: bool,
        cx: &mut Context<Self>,
    ) {
        let label = if fetch_all {
            "抓取全部远端 (Fetch All)".to_string()
        } else if let Some(ref r) = remote {
            format!("从 {r} 抓取 (Fetch)")
        } else {
            "抓取 (Fetch)".to_string()
        };
        self.run_git_action(label, cx, move |p| {
            cli::fetch_with_options(&p, remote.as_deref(), fetch_all)
        });
    }

    /// 后台静默自动抓取（仅在存在远程仓库且当前空闲时执行，记录完成时间并在发现远端新提交时给出轻量提示）
    pub fn run_silent_auto_fetch(&mut self, cx: &mut Context<Self>) {
        if self.remotes.is_empty() || self.is_loading || self.is_busy {
            return;
        }
        let repo_path = self.repo_path.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { cli::fetch(&repo_path) })
                .await;
            if res.is_ok() {
                let now_str = chrono::Local::now().format("%H:%M").to_string();
                let _ = this.update(cx, |state, cx| {
                    state.last_auto_fetch_time = Some(now_str);
                    let expected_gen = state.reload_gen.wrapping_add(1);
                    state.pending_auto_fetch_check = Some(AutoFetchBehindCheck {
                        branch: state.current_branch_name().map(str::to_string),
                        prev_behind: state.head_ahead_behind().1,
                        expected_gen,
                    });
                    state.reload(cx);
                });
            }
        })
        .detach();
    }

    pub fn run_pull_with_options(
        &mut self,
        remote: String,
        remote_branch: String,
        rebase: bool,
        autostash: bool,
        cx: &mut Context<Self>,
    ) {
        let label = if rebase {
            format!("变基拉取 {remote}/{remote_branch}")
        } else {
            format!("拉取 {remote}/{remote_branch}")
        };
        self.run_git_action(label, cx, move |p| {
            cli::pull_with_options(&p, &remote, &remote_branch, rebase, autostash)
        });
    }

    pub fn run_push_with_options(
        &mut self,
        local_branch: String,
        remote: String,
        remote_branch: String,
        set_upstream: bool,
        all_tags: bool,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let label = format!("推送 {local_branch} 到 {remote}/{remote_branch}");
        self.run_git_action(label, cx, move |p| {
            cli::push_with_options(
                &p,
                &local_branch,
                &remote,
                &remote_branch,
                set_upstream,
                all_tags,
                force,
            )
        });
    }

    pub fn run_fast_forward(&mut self, target_ref: String, cx: &mut Context<Self>) {
        let label = format!("快进到 {target_ref}");
        self.run_git_action(label, cx, move |p| cli::fast_forward(&p, &target_ref));
    }

    pub fn run_stage_file(&mut self, file: String, cx: &mut Context<Self>) {
        let label = format!("暂存 {file}");
        self.run_git_action(label, cx, move |p| cli::stage_file(&p, &file));
    }

    pub fn run_stage_paths(&mut self, paths: Vec<String>, label: String, cx: &mut Context<Self>) {
        self.run_git_action(label, cx, move |p| cli::stage_paths(&p, &paths));
    }

    pub fn run_stage_all(&mut self, cx: &mut Context<Self>) {
        self.run_git_action("全部暂存", cx, |p| cli::stage_all(&p));
    }

    pub fn run_unstage_file(&mut self, file: String, cx: &mut Context<Self>) {
        let label = format!("取消暂存 {file}");
        self.run_git_action(label, cx, move |p| cli::unstage_file(&p, &file));
    }

    pub fn run_unstage_paths(&mut self, paths: Vec<String>, label: String, cx: &mut Context<Self>) {
        self.run_git_action(label, cx, move |p| cli::unstage_paths(&p, &paths));
    }

    pub fn run_unstage_all(&mut self, cx: &mut Context<Self>) {
        self.run_git_action("全部取消暂存", cx, |p| cli::unstage_all(&p));
    }

    pub fn run_discard_file(&mut self, file: String, is_untracked: bool, cx: &mut Context<Self>) {
        let label = format!("丢弃更改 {file}");
        self.run_git_action(label, cx, move |p| cli::discard_file(&p, &file, is_untracked));
    }

    pub fn run_discard_paths(
        &mut self,
        items: Vec<(String, bool)>,
        label: String,
        cx: &mut Context<Self>,
    ) {
        self.run_git_action(label, cx, move |p| cli::discard_paths(&p, &items));
    }

    pub fn run_stash_paths(&mut self, paths: Vec<String>, label: String, cx: &mut Context<Self>) {
        self.run_git_action(label, cx, move |p| cli::stash_paths(&p, &paths));
    }

    pub fn run_add_to_gitignore(&mut self, pattern: String, cx: &mut Context<Self>) {
        let label = format!("忽略 {pattern}");
        self.run_git_action(label, cx, move |p| cli::add_to_gitignore(&p, &pattern));
    }

    pub fn run_reveal_in_explorer(&mut self, rel_path: String, cx: &mut Context<Self>) {
        match cli::reveal_in_explorer(&self.repo_path, &rel_path) {
            Ok(msg) => self.show_feedback(StatusBannerKind::Success, format!("✓ {msg}"), cx),
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("{err}"), cx),
        }
    }

    pub fn run_open_file_in_default_app(&mut self, rel_path: String, cx: &mut Context<Self>) {
        match cli::open_file_in_default_app(&self.repo_path, &rel_path) {
            Ok(msg) => self.show_feedback(StatusBannerKind::Success, format!("✓ {msg}"), cx),
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("{err}"), cx),
        }
    }

    /// 读取指定提交中某文件的完整文本内容并复制到剪贴板（大小上限与编码解码均在后台线程完成）
    pub fn run_copy_commit_file_content(
        &mut self,
        commit_oid: String,
        file_path: String,
        cx: &mut Context<Self>,
    ) {
        const MAX_CLIPBOARD_COPY_BYTES: usize = 4 * 1024 * 1024;
        let repo_path = self.repo_path.clone();
        let oid_bg = commit_oid.clone();
        let path_bg = file_path.clone();
        let bg = cx.background_executor().spawn(async move {
            let reader = GitReader::open(&repo_path)?;
            let bytes = reader.read_commit_file_bytes(
                &oid_bg,
                &path_bg,
                Some(MAX_CLIPBOARD_COPY_BYTES),
            )?;
            crate::git::reader::decode_bytes_for_clipboard(&bytes)
        });
        cx.spawn(async move |this, cx| {
            let res = bg.await;
            let _ = this.update(cx, |state, cx| match res {
                Ok(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    state.show_feedback(
                        StatusBannerKind::Success,
                        format!("✓ 已复制文件内容：{file_path}"),
                        cx,
                    );
                }
                Err(err) => {
                    state.show_feedback(StatusBannerKind::Error, format!("复制内容失败：{err}"), cx);
                }
            });
        })
        .detach();
    }

    /// 将指定提交中某文件的快照另存为到本地磁盘路径（先写临时文件再原子替换，避免半截写入）
    pub fn run_save_commit_file_as(
        &mut self,
        commit_oid: String,
        file_path: String,
        dest_path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let repo_path = self.repo_path.clone();
        let oid_bg = commit_oid.clone();
        let path_bg = file_path.clone();
        let dest_bg = dest_path.clone();
        let bg = cx.background_executor().spawn(async move {
            let reader = GitReader::open(&repo_path)?;
            let bytes = reader.read_commit_file_bytes(&oid_bg, &path_bg, None)?;
            let tmp_name = format!(
                ".{}.tine_tmp_{}",
                dest_bg
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("export"),
                std::process::id()
            );
            let tmp_path = dest_bg.with_file_name(tmp_name);
            if let Err(e) = std::fs::write(&tmp_path, &bytes) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(anyhow::anyhow!("写入临时文件失败（{}）：{e}", tmp_path.display()));
            }
            if let Err(e) = std::fs::rename(&tmp_path, &dest_bg) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(anyhow::anyhow!("保存目标文件失败（{}）：{e}", dest_bg.display()));
            }
            Ok::<_, anyhow::Error>(())
        });
        cx.spawn(async move |this, cx| {
            let res = bg.await;
            let _ = this.update(cx, |state, cx| match res {
                Ok(()) => {
                    state.show_feedback(
                        StatusBannerKind::Success,
                        format!("✓ 已另存为：{}", dest_path.display()),
                        cx,
                    );
                }
                Err(err) => {
                    state.show_feedback(StatusBannerKind::Error, format!("另存为失败：{err}"), cx);
                }
            });
        })
        .detach();
    }

    /// 切换到提交详情的「文件树」标签并定位预览指定文件
    pub fn show_file_in_commit_tree(&mut self, file_path: String, cx: &mut Context<Self>) {
        self.set_detail_tab(DetailTab::FileTree, cx);
        self.select_tree_file(file_path, cx);
    }

    pub fn run_open_in_terminal(&mut self, cx: &mut Context<Self>) {
        match cli::open_in_terminal(&self.repo_path) {
            Ok(msg) => self.show_feedback(StatusBannerKind::Success, format!("✓ {msg}"), cx),
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("{err}"), cx),
        }
    }

    pub fn run_open_remote_in_browser(&mut self, url: String, cx: &mut Context<Self>) {
        match cli::open_url_in_browser(&url) {
            Ok(msg) => self.show_feedback(StatusBannerKind::Success, format!("✓ {msg}"), cx),
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("{err}"), cx),
        }
    }

    pub fn set_amend_mode(&mut self, amend: bool, cx: &mut Context<Self>) {
        if self.amend_mode != amend {
            self.amend_mode = amend;
            cx.notify();
        }
    }

    /// 获取当前 HEAD 提交的 (标题, 正文)，用于开启 Amend 时自动回填提交信息
    pub fn head_commit_message(&self) -> Option<(String, String)> {
        let head_oid = self.head_oid.as_deref()?;
        if let Some(detail) = &self.selected_diff
            && detail.oid == head_oid
        {
            let mut lines = detail.message.lines();
            let subject = lines.next().unwrap_or("").trim().to_string();
            let body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
            return Some((subject, body));
        }
        self.commits
            .iter()
            .find(|c| c.oid == head_oid)
            .map(|c| (c.summary.clone(), String::new()))
    }

    pub fn set_commit_draft_subject(&mut self, value: String) {
        self.commit_draft_subject = value;
    }

    pub fn set_commit_draft_body(&mut self, value: String) {
        self.commit_draft_body = value;
    }

    pub fn run_commit_with_amend(
        &mut self,
        subject: String,
        body: String,
        amend: bool,
        cx: &mut Context<Self>,
    ) {
        let push_after = self.commit_and_push;
        self.amend_mode = false;
        self.show_commit_history_menu = false;
        let submitted_subject = subject.clone();
        let submitted_body = body.clone();
        let current_branch = self.current_branch_name().map(str::to_string);
        let upstream = self
            .branches
            .iter()
            .find(|b| b.is_head && !b.is_remote)
            .and_then(|b| b.upstream.clone());
        let default_remote = self.remotes.first().cloned();
        let label = match (amend, push_after) {
            (true, true) => "修改上次提交并推送 (Amend & Push)",
            (true, false) => "修改上次提交 (Commit --amend)",
            (false, true) => "提交并推送 (Commit & Push)",
            (false, false) => "提交 (Commit)",
        };
        self.is_busy = true;
        self.show_feedback(StatusBannerKind::Info, format!("正在执行 {label}..."), cx);

        let path = self.repo_path.clone();
        let bg = cx.background_executor().clone();
        self._action_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let commit_out = cli::commit_with_amend(&path, &subject, &body, amend)?;
                    if !push_after {
                        return Ok(commit_out);
                    }
                    if let Some(up) = upstream {
                        let (remote, target) = up
                            .split_once('/')
                            .map(|(r, b)| (r.to_string(), b.to_string()))
                            .unwrap_or_else(|| ("origin".to_string(), up.clone()));
                        let local_branch = current_branch.unwrap_or_else(|| target.clone());
                        cli::push_with_options(
                            &path,
                            &local_branch,
                            &remote,
                            &target,
                            false,
                            false,
                            amend,
                        )
                    } else if let (Some(remote), Some(branch)) = (default_remote, current_branch) {
                        cli::push_with_options(&path, &branch, &remote, &branch, true, false, amend)
                    } else {
                        Ok(format!("{commit_out}（未配置远程仓库，已跳过推送）"))
                    }
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.is_busy = false;
                match result {
                    Ok(output) => {
                        let (clear_subj, clear_body) = should_clear_commit_draft(
                            &state.commit_draft_subject,
                            &state.commit_draft_body,
                            &submitted_subject,
                            &submitted_body,
                        );
                        if clear_subj {
                            state.commit_draft_subject.clear();
                        }
                        if clear_body {
                            state.commit_draft_body.clear();
                        }
                        state.pending_clear_commit_snapshot =
                            Some((submitted_subject, submitted_body));
                        let brief = output
                            .lines()
                            .find(|l| !l.trim().is_empty())
                            .map(|l| l.trim())
                            .unwrap_or("");
                        let msg = if brief.is_empty() || brief.len() > 80 {
                            format!("✓ {label}完成")
                        } else {
                            format!("✓ {label}完成：{brief}")
                        };
                        state.show_feedback(StatusBannerKind::Success, msg, cx);
                        state.reload(cx);
                    }
                    Err(err) => {
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("{label}失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 切换 Diff 忽略空白字符选项并立即重载当前 Diff
    pub fn toggle_ignore_whitespace(&mut self, cx: &mut Context<Self>) {
        self.diff_options.ignore_whitespace = !self.diff_options.ignore_whitespace;
        self.reload_active_diffs(cx);
    }

    /// 循环切换 Diff 上下文行数（3 行 -> 10 行 -> 全部 -> 3 行）
    pub fn cycle_context_lines(&mut self, cx: &mut Context<Self>) {
        self.diff_options.context_lines = match self.diff_options.context_lines {
            0..=5 => 10,
            6..=50 => 100_000,
            _ => 3,
        };
        self.reload_active_diffs(cx);
    }

    /// 切换 Fork 风格自动分块（将同一 Hunk 内被未修改上下文隔开的多处变更拆分为独立子块）
    pub fn toggle_auto_split_hunks(&mut self, cx: &mut Context<Self>) {
        self.diff_options.auto_split_hunks = !self.diff_options.auto_split_hunks;
        self.clear_selected_diff_lines(cx);
        self.reload_active_diffs(cx);
    }

    /// 应用全局默认 Diff 偏好（用于新建仓库初始化或偏好设置修改后同步）
    pub fn apply_default_diff_prefs(
        &mut self,
        mode: DiffViewMode,
        auto_split_hunks: bool,
        wrap_lines: bool,
        ignore_whitespace: bool,
        reload: bool,
        cx: &mut Context<Self>,
    ) {
        self.diff_mode = mode;
        self.diff_wrap_lines = wrap_lines;
        let opts_changed = self.diff_options.auto_split_hunks != auto_split_hunks
            || self.diff_options.ignore_whitespace != ignore_whitespace;
        self.diff_options.auto_split_hunks = auto_split_hunks;
        self.diff_options.ignore_whitespace = ignore_whitespace;
        if reload && opts_changed {
            self.clear_selected_diff_lines(cx);
            self.reload_active_diffs(cx);
        } else {
            cx.notify();
        }
    }

    fn reload_active_diffs(&mut self, cx: &mut Context<Self>) {
        if let Some(oid) = self.selected_commit.clone() {
            self.select_commit(oid, cx);
        }
        if let Some((path, staged)) = self.selected_wt_file.clone() {
            self.select_working_tree_file(path, staged, cx);
        }
        if self.active_view == MainViewMode::Compare {
            if let Some(detail) = self.compare_detail.clone() {
                self.open_compare(
                    detail.base.oid,
                    detail.head.oid,
                    detail.base.label,
                    detail.head.label,
                    cx,
                );
            }
        }
        if self.active_view == MainViewMode::FileInspector {
            if let Some(oid) = self.selected_file_history_oid.clone() {
                self.select_file_history_commit(oid, cx);
            }
        }
        cx.notify();
    }

    pub fn toggle_diff_wrap(&mut self, cx: &mut Context<Self>) {
        self.diff_wrap_lines = !self.diff_wrap_lines;
        cx.notify();
    }

    pub fn set_diff_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.diff_search_query = query;
        self.diff_search_active_index = 0;
        if !self.diff_search_query.trim().is_empty() {
            self.scroll_to_active_diff_search_match();
        }
        cx.notify();
    }

    /// 返回当前视图正在展示的 DiffFile，用于 Diff 内查找跳转与滚动定位
    pub fn active_diff_file(&self) -> Option<&DiffFile> {
        match self.active_view {
            MainViewMode::History => self
                .selected_diff
                .as_ref()
                .and_then(|d| d.files.get(self.selected_file_index)),
            MainViewMode::Changes => self.selected_wt_diff.as_ref(),
            MainViewMode::Stash => self
                .selected_stash_detail
                .as_ref()
                .and_then(|d| d.files.get(self.selected_stash_file_index)),
            MainViewMode::Compare => self
                .compare_detail
                .as_ref()
                .and_then(|d| d.files.get(self.selected_compare_file_index)),
            MainViewMode::FileInspector => self.selected_file_history_diff.as_ref(),
            MainViewMode::Reflog => None,
        }
    }

    /// 在 Diff 查找结果间跳转到下一处（`forward = true`）或上一处（`forward = false`），并滚动到可视区
    pub fn step_diff_search_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(file) = self.active_diff_file() else {
            return;
        };
        let total = crate::ui::diff_view::count_diff_search_hits(file, &self.diff_search_query);
        if total == 0 {
            self.diff_search_active_index = 0;
            cx.notify();
            return;
        }
        let current = self.diff_search_active_index.min(total - 1);
        self.diff_search_active_index = if forward {
            (current + 1) % total
        } else {
            (current + total - 1) % total
        };
        self.scroll_to_active_diff_search_match();
        cx.notify();
    }

    /// 将当前 Diff 滚动容器定位到 `diff_search_active_index` 对应的命中行（仅当不在可视区内时最小滚动露出）
    pub fn scroll_to_active_diff_search_match(&self) {
        let Some(file) = self.active_diff_file() else {
            return;
        };
        let Some(estimated_y) = crate::ui::diff_view::estimate_diff_search_hit_y(
            file,
            &self.diff_search_query,
            self.diff_search_active_index,
            self.diff_mode,
        ) else {
            return;
        };
        let raw_h = f32::from(self.diff_scroll_handle.bounds().size.height);
        let viewport_h = if raw_h > 0.0 { raw_h } else { 200.0 };
        let max_y = f32::from(self.diff_scroll_handle.max_offset().y).abs();
        let cur = self.diff_scroll_handle.offset();
        let desired_y = crate::ui::diff_view::minimal_scroll_offset_y(
            estimated_y,
            19.0,
            viewport_h,
            (-f32::from(cur.y)).max(0.0),
            max_y,
        );
        self.diff_scroll_handle
            .set_offset(point(cur.x, -px(desired_y)));
    }

    pub fn set_image_diff_mode(&mut self, mode: ImageDiffMode, cx: &mut Context<Self>) {
        self.image_diff_mode = mode;
        cx.notify();
    }

    pub fn set_commit_and_push(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.commit_and_push = enabled;
        cx.notify();
    }

    pub fn toggle_commit_history_menu(&mut self, cx: &mut Context<Self>) {
        self.show_commit_history_menu = !self.show_commit_history_menu;
        cx.notify();
    }

    pub fn close_commit_history_menu(&mut self, cx: &mut Context<Self>) {
        if self.show_commit_history_menu {
            self.show_commit_history_menu = false;
            cx.notify();
        }
    }

    /// 返回最近若干条去重后的提交标题，用于提交区历史消息快捷复用
    pub fn recent_commit_messages(&self, limit: usize) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(limit);
        for c in &self.commits {
            let s = c.summary.trim();
            if !s.is_empty() && seen.insert(s.to_string()) {
                out.push(s.to_string());
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }

    pub fn toggle_changes_flat_mode(&mut self, cx: &mut Context<Self>) {
        self.changes_flat_mode = !self.changes_flat_mode;
        cx.notify();
    }

    pub fn set_changes_filter(&mut self, query: String, cx: &mut Context<Self>) {
        self.changes_filter = query;
        cx.notify();
    }

    /// 获取与当前渲染顺序严格一致的可见本地更改文件列表（尊重树状/列表模式、折叠目录与过滤关键字）
    fn filtered_wt_file_list(&self) -> Vec<(String, bool)> {
        crate::ui::changes_view::visible_wt_file_order(
            &self.working_tree.conflicted,
            &self.working_tree.unstaged,
            &self.working_tree.staged,
            &self.changes_filter,
            self.changes_flat_mode,
            &self.collapsed_groups,
        )
    }

    /// 本地更改视图下使用 ↑ / ↓ / PageUp / PageDown 键盘切换选中文件（自动遵循文件过滤条件）
    pub fn step_selected_wt_file(&mut self, delta: isize, cx: &mut Context<Self>) {
        let items = self.filtered_wt_file_list();
        if items.is_empty() {
            return;
        }
        let cur = self
            .selected_wt_file
            .as_ref()
            .and_then(|sel| items.iter().position(|item| item == sel));
        let next_idx = match cur {
            Some(i) => (i as isize + delta).clamp(0, (items.len() - 1) as isize) as usize,
            None => 0,
        };
        let (path, staged) = items[next_idx].clone();
        self.select_working_tree_file(path, staged, cx);
    }

    /// 本地更改视图下跳转到首条（Home）或末条（End）文件
    pub fn jump_selected_wt_file_edge(&mut self, to_end: bool, cx: &mut Context<Self>) {
        let items = self.filtered_wt_file_list();
        if items.is_empty() {
            return;
        }
        let target_idx = if to_end { items.len() - 1 } else { 0 };
        let (path, staged) = items[target_idx].clone();
        self.select_working_tree_file(path, staged, cx);
    }

    /// 本地更改视图下按 Space 快捷暂存或取消暂存当前选中文件
    pub fn toggle_stage_selected_wt_file(&mut self, cx: &mut Context<Self>) {
        let Some((path, staged)) = self.selected_wt_file.clone() else {
            return;
        };
        if staged {
            self.run_unstage_file(path, cx);
        } else {
            self.run_stage_file(path, cx);
        }
    }

    pub fn run_checkout_branch(&mut self, branch: String, is_remote: bool, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        let label = format!("检出分支 {branch}");
        self.run_git_action(label, cx, move |p| cli::checkout_branch(&p, &branch, is_remote));
    }

    /// 先自动储藏工作区更改（含未跟踪文件），再检出目标分支；检出失败时自动尝试回滚储藏并明确告知状态
    pub fn run_stash_and_checkout_branch(
        &mut self,
        branch: String,
        is_remote: bool,
        cx: &mut Context<Self>,
    ) {
        self.pending_jump_to_head = true;
        let label = format!("储藏并检出分支 {branch}");
        let stash_msg = format!("切换至 {branch} 前自动储藏");
        let target_label = format!("分支 {branch}");
        self.run_git_action(label, cx, move |p| {
            stash_then_checkout(&p, &stash_msg, &target_label, |repo| {
                cli::checkout_branch(repo, &branch, is_remote)
            })
        });
    }

    pub fn run_create_branch(
        &mut self,
        name: String,
        start_point: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.pending_jump_to_head = true;
        let label = format!("新建分支 {name}");
        self.run_git_action(label, cx, move |p| {
            cli::create_branch(&p, &name, start_point.as_deref())
        });
    }

    pub fn run_delete_branch(&mut self, name: String, force: bool, cx: &mut Context<Self>) {
        if force {
            let label = format!("强制删除分支 {name}");
            self.run_git_action(label, cx, move |p| cli::delete_branch(&p, &name, true));
            return;
        }
        let label = format!("删除分支 {name}");
        self.is_busy = true;
        self.show_feedback(StatusBannerKind::Info, format!("正在执行 {label}..."), cx);

        let path = self.repo_path.clone();
        let branch_name = name.clone();
        let bg = cx.background_executor().clone();
        self._action_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    match cli::delete_branch(&path, &branch_name, false) {
                        Ok(out) => Ok(out),
                        Err(err) => {
                            let err_str = format!("{err}");
                            let is_unmerged = is_unmerged_branch_delete_error(
                                &err_str,
                                cli::is_branch_merged_into_head(&path, &branch_name),
                            );
                            Err((err_str, is_unmerged))
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.is_busy = false;
                match result {
                    Ok(output) => {
                        let brief = output
                            .lines()
                            .find(|l| !l.trim().is_empty())
                            .map(|l| l.trim())
                            .unwrap_or("");
                        let msg = if brief.is_empty() || brief.len() > 80 {
                            format!("✓ {label}完成")
                        } else {
                            format!("✓ {label}完成：{brief}")
                        };
                        state.show_feedback(StatusBannerKind::Success, msg, cx);
                        state.reload(cx);
                    }
                    Err((err_str, is_unmerged)) => {
                        if is_unmerged {
                            state.clear_banner(cx);
                            state.pending_force_delete_branch = Some(name);
                        } else {
                            state.show_feedback(
                                StatusBannerKind::Error,
                                format!("{label}失败：{err_str}"),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn run_delete_remote_branch(
        &mut self,
        remote: String,
        branch: String,
        cx: &mut Context<Self>,
    ) {
        let label = format!("删除远端分支 {remote}/{branch}");
        self.run_git_action(label, cx, move |p| {
            cli::delete_remote_branch(&p, &remote, &branch)
        });
    }

    pub fn run_rename_branch(&mut self, old_name: String, new_name: String, cx: &mut Context<Self>) {
        let label = format!("重命名分支 {old_name} → {new_name}");
        self.run_git_action(label, cx, move |p| cli::rename_branch(&p, &old_name, &new_name));
    }

    pub fn run_merge_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        let label = format!("合并分支 {branch}");
        self.run_git_action(label, cx, move |p| cli::merge_branch(&p, &branch));
    }

    pub fn run_rebase_branch(&mut self, onto: String, cx: &mut Context<Self>) {
        let label = format!("变基到 {onto}");
        self.run_git_action(label, cx, move |p| cli::rebase_branch(&p, &onto));
    }

    pub fn run_interactive_rebase(
        &mut self,
        onto: Option<String>,
        onto_label: String,
        entries: Vec<cli::RebaseTodoEntry>,
        cx: &mut Context<Self>,
    ) {
        self.pending_jump_to_head = true;
        let label = format!("交互式变基到 {onto_label}");
        self.run_git_action(label, cx, move |p| {
            cli::interactive_rebase(&p, onto.as_deref(), &entries)
        });
    }

    pub fn run_rebase_continue(&mut self, cx: &mut Context<Self>) {
        self.run_git_action("继续变基 (Rebase Continue)", cx, |p| cli::rebase_continue(&p));
    }

    pub fn run_rebase_skip(&mut self, cx: &mut Context<Self>) {
        self.run_git_action("跳过当前提交 (Rebase Skip)", cx, |p| cli::rebase_skip(&p));
    }

    pub fn run_rebase_abort(&mut self, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        self.run_git_action("中止变基 (Rebase Abort)", cx, |p| cli::rebase_abort(&p));
    }

    pub fn run_merge_continue(&mut self, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        self.run_git_action("完成合并 (Merge Continue)", cx, |p| cli::merge_continue(&p));
    }

    pub fn run_merge_abort(&mut self, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        self.run_git_action("中止合并 (Merge Abort)", cx, |p| cli::merge_abort(&p));
    }

    pub fn run_cherry_pick_continue(&mut self, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        self.run_git_action("继续拣选 (Cherry-pick Continue)", cx, |p| {
            cli::cherry_pick_continue(&p)
        });
    }

    pub fn run_cherry_pick_abort(&mut self, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        self.run_git_action("中止拣选 (Cherry-pick Abort)", cx, |p| {
            cli::cherry_pick_abort(&p)
        });
    }

    pub fn run_revert_continue(&mut self, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        self.run_git_action("继续回滚 (Revert Continue)", cx, |p| {
            cli::revert_continue(&p)
        });
    }

    pub fn run_revert_abort(&mut self, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        self.run_git_action("中止回滚 (Revert Abort)", cx, |p| cli::revert_abort(&p));
    }

    pub fn run_resolve_conflict_ours(&mut self, path: String, cx: &mut Context<Self>) {
        let label = format!("采用当前版本解决冲突 {path}");
        self.run_git_action(label, cx, move |p| cli::resolve_conflict_ours(&p, &path));
    }

    pub fn run_resolve_conflict_theirs(&mut self, path: String, cx: &mut Context<Self>) {
        let label = format!("采用传入版本解决冲突 {path}");
        self.run_git_action(label, cx, move |p| cli::resolve_conflict_theirs(&p, &path));
    }

    pub fn run_resolve_conflict_delete(&mut self, path: String, cx: &mut Context<Self>) {
        let label = format!("删除冲突文件 {path}");
        self.run_git_action(label, cx, move |p| cli::resolve_conflict_delete(&p, &path));
    }

    pub fn run_save_resolved_conflict(
        &mut self,
        path: String,
        content: String,
        stage_after: bool,
        cx: &mut Context<Self>,
    ) {
        let label = if stage_after {
            format!("保存并标记已解决 {path}")
        } else {
            format!("保存合并结果 {path}")
        };
        self.run_git_action(label, cx, move |p| {
            cli::save_resolved_conflict(&p, &path, &content, stage_after)
        });
    }

    pub fn run_create_tag(
        &mut self,
        tag_name: String,
        target: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let label = format!("创建标签 {tag_name}");
        self.run_git_action(label, cx, move |p| {
            cli::create_tag(&p, &tag_name, target.as_deref())
        });
    }

    pub fn run_delete_tag(&mut self, tag_name: String, cx: &mut Context<Self>) {
        let label = format!("删除标签 {tag_name}");
        self.run_git_action(label, cx, move |p| cli::delete_tag(&p, &tag_name));
    }

    pub fn run_push_tag(&mut self, remote: String, tag_name: String, cx: &mut Context<Self>) {
        let label = format!("推送标签 {tag_name} 到 {remote}");
        self.run_git_action(label, cx, move |p| cli::push_tag(&p, &remote, &tag_name));
    }

    pub fn run_add_remote(&mut self, name: String, url: String, cx: &mut Context<Self>) {
        let label = format!("添加远程仓库 {name}");
        self.run_git_action(label, cx, move |p| cli::add_remote(&p, &name, &url));
    }

    pub fn run_update_remote(
        &mut self,
        old_name: String,
        new_name: String,
        new_url: String,
        cx: &mut Context<Self>,
    ) {
        let label = if old_name == new_name {
            format!("编辑远程仓库 {new_name}")
        } else {
            format!("重命名并编辑远程仓库 {old_name} → {new_name}")
        };
        self.run_git_action(label, cx, move |p| {
            cli::update_remote(&p, &old_name, &new_name, &new_url)
        });
    }

    pub fn run_delete_remote(&mut self, name: String, cx: &mut Context<Self>) {
        let label = format!("删除远程仓库 {name}");
        self.run_git_action(label, cx, move |p| cli::delete_remote(&p, &name));
    }

    /// 快速定位并滚动到当前 HEAD 提交
    pub fn jump_to_head(&mut self, cx: &mut Context<Self>) {
        if let Some(oid) = self.head_oid.clone() {
            self.jump_to_oid(oid, cx);
        }
    }

    pub fn set_branch_sort(&mut self, order: SortOrder, cx: &mut Context<Self>) {
        self.branch_sort = order;
        cx.notify();
    }

    pub fn set_tag_sort(&mut self, order: SortOrder, cx: &mut Context<Self>) {
        self.tag_sort = order;
        cx.notify();
    }

    pub fn run_checkout_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        let short: String = oid.chars().take(7).collect();
        let label = format!("检出提交 {short}");
        self.run_git_action(label, cx, move |p| cli::checkout_commit(&p, &oid));
    }

    /// 先自动储藏工作区更改（含未跟踪文件），再检出目标提交；检出失败时自动尝试回滚储藏并明确告知状态
    pub fn run_stash_and_checkout_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        self.pending_jump_to_head = true;
        let short: String = oid.chars().take(7).collect();
        let label = format!("储藏并检出提交 {short}");
        let stash_msg = format!("检出 {short} 前自动储藏");
        let target_label = format!("提交 {short}");
        self.run_git_action(label, cx, move |p| {
            stash_then_checkout(&p, &stash_msg, &target_label, |repo| {
                cli::checkout_commit(repo, &oid)
            })
        });
    }

    pub fn run_cherry_pick(&mut self, oid: String, cx: &mut Context<Self>) {
        let short: String = oid.chars().take(7).collect();
        let label = format!("遴选提交 {short}");
        self.run_git_action(label, cx, move |p| cli::cherry_pick(&p, &oid));
    }

    pub fn run_revert_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        let short: String = oid.chars().take(7).collect();
        let label = format!("撤销提交 {short}");
        self.run_git_action(label, cx, move |p| cli::revert_commit(&p, &oid));
    }

    pub fn run_reset_to_commit(&mut self, oid: String, mode: &'static str, cx: &mut Context<Self>) {
        let short: String = oid.chars().take(7).collect();
        let label = format!("重置到 {short} (--{mode})");
        self.run_git_action(label, cx, move |p| cli::reset_to_commit(&p, &oid, mode));
    }

    /// 点击左侧分支、标签或父提交 Hash 时，在主提交历史列表中快速定位并滚动到该提交
    pub fn jump_to_oid(&mut self, oid: String, cx: &mut Context<Self>) {
        self.active_view = MainViewMode::History;
        if oid.is_empty() {
            cx.notify();
            return;
        }
        let mut target_row = self
            .filtered_indices
            .iter()
            .position(|&idx| self.commits.get(idx).is_some_and(|c| c.oid == oid));

        if target_row.is_none() && !self.search_query.is_empty() {
            self.search_query.clear();
            self.recompute_filtered_indices();
            target_row = self
                .filtered_indices
                .iter()
                .position(|&idx| self.commits.get(idx).is_some_and(|c| c.oid == oid));
        }

        if let Some(row_idx) = target_row {
            self.list_scroll_handle
                .scroll_to_item(row_idx, ScrollStrategy::Center);
        }
        self.select_commit(oid, cx);
    }

    pub fn set_active_view(&mut self, view: MainViewMode, cx: &mut Context<Self>) {
        if self.active_view != view {
            self.active_view = view;
            if view == MainViewMode::Reflog {
                self.load_reflog(cx);
            }
            cx.notify();
        }
    }

    pub fn set_detail_tab(&mut self, tab: DetailTab, cx: &mut Context<Self>) {
        if self.detail_tab != tab {
            self.detail_tab = tab;
            if tab == DetailTab::FileTree {
                self.ensure_commit_tree_loaded(cx);
            }
            cx.notify();
        }
    }

    /// 按需异步加载当前选中提交的初始文件树（仅加载第 1~2 层，深层目录点击时再懒加载）
    pub fn ensure_commit_tree_loaded(&mut self, cx: &mut Context<Self>) {
        let Some(oid) = self.selected_commit.clone() else {
            return;
        };
        if self.commit_tree_oid.as_deref() == Some(oid.as_str()) && !self.is_loading_tree {
            return;
        }
        self.is_loading_tree = true;
        self.commit_tree_oid = Some(oid.clone());
        self.commit_tree_children.clear();
        self.expanded_tree_dirs.clear();
        self.loading_tree_dirs.clear();
        self._tree_dir_tasks.clear();
        self.selected_tree_file = None;
        self.selected_tree_preview = None;
        cx.notify();

        let repo_path = self.repo_path.clone();
        let target_oid = oid.clone();
        let bg = cx.background_executor().clone();
        self._tree_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_commit_tree_initial(&target_oid)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.selected_commit.as_deref() != Some(oid.as_str()) {
                    return;
                }
                state.is_loading_tree = false;
                match result {
                    Ok((children_map, expanded_dirs)) => {
                        state.commit_tree_children = children_map;
                        state.expanded_tree_dirs = expanded_dirs;
                    }
                    Err(err) => {
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("加载提交文件树失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 展开或折叠提交文件树中的某个目录；首次展开未加载目录时在后台按需读取单层子项
    pub fn toggle_tree_dir(&mut self, dir_path: String, cx: &mut Context<Self>) {
        if self.expanded_tree_dirs.remove(&dir_path) {
            cx.notify();
            return;
        }
        if self.commit_tree_children.contains_key(&dir_path) {
            self.expanded_tree_dirs.insert(dir_path);
            cx.notify();
            return;
        }
        if self.loading_tree_dirs.contains(&dir_path) {
            return;
        }
        let Some(oid) = self.selected_commit.clone() else {
            return;
        };
        self.loading_tree_dirs.insert(dir_path.clone());
        cx.notify();

        let repo_path = self.repo_path.clone();
        let target_oid = oid.clone();
        let target_dir = dir_path.clone();
        let task_key = dir_path.clone();
        let bg = cx.background_executor().clone();
        let task = cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_commit_tree_dir(&target_oid, &target_dir)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                state._tree_dir_tasks.remove(&dir_path);
                if state.selected_commit.as_deref() != Some(oid.as_str()) {
                    return;
                }
                state.loading_tree_dirs.remove(&dir_path);
                match result {
                    Ok(entries) => {
                        state.commit_tree_children.insert(dir_path.clone(), entries);
                        state.expanded_tree_dirs.insert(dir_path);
                    }
                    Err(err) => {
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("加载目录失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        });
        self._tree_dir_tasks.insert(task_key, task);
    }

    /// 选中文件树中的某个文件并异步加载其内容预览
    pub fn select_tree_file(&mut self, file_path: String, cx: &mut Context<Self>) {
        let Some(commit_oid) = self.selected_commit.clone() else {
            return;
        };
        self.selected_tree_file = Some(file_path.clone());
        self.is_loading_tree_preview = true;
        cx.notify();

        let repo_path = self.repo_path.clone();
        let target_oid = commit_oid.clone();
        let target_path = file_path.clone();
        let bg = cx.background_executor().clone();
        self._tree_preview_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_blob_preview(&target_oid, &target_path)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.selected_commit.as_deref() != Some(commit_oid.as_str())
                    || state.selected_tree_file.as_deref() != Some(file_path.as_str())
                {
                    return;
                }
                state.is_loading_tree_preview = false;
                match result {
                    Ok(preview) => state.selected_tree_preview = Some(preview),
                    Err(err) => {
                        state.selected_tree_preview = None;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("读取文件内容失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    // ================= 按行 / 按块暂存 =================

    pub fn clear_selected_diff_lines(&mut self, cx: &mut Context<Self>) {
        if !self.selected_diff_lines.is_empty() {
            self.selected_diff_lines.clear();
            cx.notify();
        }
    }

    pub fn run_stage_hunk(&mut self, hunk_idx: usize, cx: &mut Context<Self>) {
        let Some(diff) = self.selected_wt_diff.clone() else {
            return;
        };
        match build_hunk_patch(&diff, hunk_idx, PatchMode::Forward) {
            Ok(patch) => {
                self.selected_diff_lines.clear();
                self.run_git_action(format!("暂存变更块 #{}", hunk_idx + 1), cx, move |p| {
                    cli::apply_patch(&p, &patch, true, false)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("构造补丁失败：{err}"), cx),
        }
    }

    pub fn run_unstage_hunk(&mut self, hunk_idx: usize, cx: &mut Context<Self>) {
        let Some(diff) = self.selected_wt_diff.clone() else {
            return;
        };
        match build_hunk_patch(&diff, hunk_idx, PatchMode::Reverse) {
            Ok(patch) => {
                self.selected_diff_lines.clear();
                self.run_git_action(format!("取消暂存变更块 #{}", hunk_idx + 1), cx, move |p| {
                    cli::apply_patch(&p, &patch, true, true)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("构造补丁失败：{err}"), cx),
        }
    }

    pub fn run_discard_hunk(&mut self, hunk_idx: usize, cx: &mut Context<Self>) {
        let Some(diff) = self.selected_wt_diff.clone() else {
            return;
        };
        match build_hunk_patch(&diff, hunk_idx, PatchMode::Reverse) {
            Ok(patch) => {
                self.selected_diff_lines.clear();
                self.run_git_action(format!("丢弃变更块 #{}", hunk_idx + 1), cx, move |p| {
                    cli::apply_patch(&p, &patch, false, true)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("构造补丁失败：{err}"), cx),
        }
    }

    fn grouped_selected_lines(&self) -> BTreeMap<usize, BTreeSet<usize>> {
        let mut map: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for &(h, l) in &self.selected_diff_lines {
            map.entry(h).or_default().insert(l);
        }
        map
    }

    pub fn run_stage_selected_lines(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.selected_wt_diff.clone() else {
            return;
        };
        let count = self.selected_diff_lines.len();
        let grouped = self.grouped_selected_lines();
        match build_lines_patch(&diff, &grouped, PatchMode::Forward) {
            Ok(patch) => {
                self.selected_diff_lines.clear();
                self.run_git_action(format!("暂存选中的 {count} 行"), cx, move |p| {
                    cli::apply_patch(&p, &patch, true, false)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("构造补丁失败：{err}"), cx),
        }
    }

    pub fn run_unstage_selected_lines(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.selected_wt_diff.clone() else {
            return;
        };
        let count = self.selected_diff_lines.len();
        let grouped = self.grouped_selected_lines();
        match build_lines_patch(&diff, &grouped, PatchMode::Reverse) {
            Ok(patch) => {
                self.selected_diff_lines.clear();
                self.run_git_action(format!("取消暂存选中的 {count} 行"), cx, move |p| {
                    cli::apply_patch(&p, &patch, true, true)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("构造补丁失败：{err}"), cx),
        }
    }

    pub fn run_discard_selected_lines(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.selected_wt_diff.clone() else {
            return;
        };
        let count = self.selected_diff_lines.len();
        let grouped = self.grouped_selected_lines();
        match build_lines_patch(&diff, &grouped, PatchMode::Reverse) {
            Ok(patch) => {
                self.selected_diff_lines.clear();
                self.run_git_action(format!("丢弃选中的 {count} 行"), cx, move |p| {
                    cli::apply_patch(&p, &patch, false, true)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, format!("构造补丁失败：{err}"), cx),
        }
    }

    // ================= Stash 管理 =================

    pub fn select_stash(&mut self, index: usize, cx: &mut Context<Self>) {
        self.active_view = MainViewMode::Stash;
        self.load_stash_detail_for(index, cx);
    }

    fn load_stash_detail_for(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected_stash_index = Some(index);
        self.selected_stash_file_index = 0;
        let Some(oid) = self
            .stashes
            .iter()
            .find(|s| s.index == index)
            .map(|s| s.oid.clone())
        else {
            self.selected_stash_detail = None;
            cx.notify();
            return;
        };

        self.is_loading_stash = true;
        cx.notify();

        let repo_path = self.repo_path.clone();
        let bg = cx.background_executor().clone();
        self._stash_detail_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_stash_detail(&oid)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.selected_stash_index != Some(index) {
                    return;
                }
                state.is_loading_stash = false;
                match result {
                    Ok(detail) => {
                        state.selected_stash_detail = Some(detail);
                        state.selected_stash_file_index = 0;
                    }
                    Err(err) => {
                        state.selected_stash_detail = None;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("加载储藏详情失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn select_stash_file(&mut self, file_index: usize, cx: &mut Context<Self>) {
        if self.selected_stash_file_index != file_index {
            self.selected_stash_file_index = file_index;
            cx.notify();
        }
    }

    pub fn run_stash_save(
        &mut self,
        message: Option<String>,
        include_untracked: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_git_action("创建储藏 (Stash)", cx, move |p| {
            cli::stash_save(&p, message.as_deref(), include_untracked)
        });
    }

    pub fn run_stash_apply(&mut self, index: usize, cx: &mut Context<Self>) {
        let label = format!("应用储藏 stash@{{{index}}}");
        self.run_git_action(label, cx, move |p| cli::stash_apply(&p, index));
    }

    pub fn run_stash_pop(&mut self, index: usize, cx: &mut Context<Self>) {
        let label = format!("弹出储藏 stash@{{{index}}}");
        self.run_git_action(label, cx, move |p| cli::stash_pop(&p, index));
    }

    pub fn run_stash_drop(&mut self, index: usize, cx: &mut Context<Self>) {
        let label = format!("删除储藏 stash@{{{index}}}");
        self.run_git_action(label, cx, move |p| cli::stash_drop(&p, index));
    }

    pub fn run_stash_clear(&mut self, cx: &mut Context<Self>) {
        self.run_git_action("清空全部储藏", cx, |p| cli::stash_clear(&p));
    }

    pub fn run_stash_rename(
        &mut self,
        index: usize,
        new_message: String,
        cx: &mut Context<Self>,
    ) {
        let label = format!("重命名储藏 stash@{{{index}}}");
        self.run_git_action(label, cx, move |p| {
            cli::stash_rename(&p, index, &new_message)
        });
    }

    pub fn run_stash_save_patch(
        &mut self,
        index: usize,
        dest_path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let label = format!("导出储藏补丁 stash@{{{index}}}");
        self.run_git_action(label, cx, move |p| {
            let patch = cli::stash_show_patch(&p, index)?;
            std::fs::write(&dest_path, patch).map_err(|e| {
                anyhow::anyhow!("写入补丁文件失败 ({}): {e}", dest_path.display())
            })?;
            Ok(format!("已保存到 {}", dest_path.display()))
        });
    }

    // ================= Submodules 管理 =================

    pub fn run_submodule_update_all(&mut self, recursive: bool, cx: &mut Context<Self>) {
        self.run_git_action("初始化并更新子模块", cx, move |p| {
            cli::submodule_update_all(&p, recursive)
        });
    }

    pub fn run_submodule_update_one(&mut self, path: String, cx: &mut Context<Self>) {
        let label = format!("更新子模块 {path}");
        self.run_git_action(label, cx, move |p| cli::submodule_update_one(&p, &path));
    }

    pub fn run_submodule_sync(&mut self, cx: &mut Context<Self>) {
        self.run_git_action("同步子模块配置 (Sync)", cx, |p| cli::submodule_sync(&p));
    }

    pub fn run_submodule_add(&mut self, url: String, path: Option<String>, cx: &mut Context<Self>) {
        let label = format!("添加子模块 {url}");
        self.run_git_action(label, cx, move |p| {
            cli::submodule_add(&p, &url, path.as_deref())
        });
    }

    pub fn open_file_diff(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected_file_index = index;
        self.detail_tab = DetailTab::Changes;
        cx.notify();
    }

    pub fn set_diff_mode(&mut self, mode: DiffViewMode, cx: &mut Context<Self>) {
        if self.diff_mode != mode {
            self.diff_mode = mode;
            cx.notify();
        }
    }

    pub fn toggle_branch_scope(&mut self, cx: &mut Context<Self>) {
        self.branch_scope = match self.branch_scope {
            BranchScope::AllBranches => BranchScope::CurrentBranch,
            BranchScope::CurrentBranch => BranchScope::AllBranches,
        };
        self.reload(cx);
    }

    pub fn select_file(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.selected_file_index != index {
            self.selected_file_index = index;
            cx.notify();
        }
    }

    pub fn set_branch_filter(&mut self, query: String, cx: &mut Context<Self>) {
        if self.branch_filter != query {
            self.branch_filter = query;
            cx.notify();
        }
    }

    pub fn toggle_group(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.collapsed_groups.remove(&key) {
            self.collapsed_groups.insert(key);
        }
        cx.notify();
    }

    /// 本地更改 Diff 鼠标拖拽选行：按下时启动（支持 Shift 区间选与 Ctrl 多选）
    pub fn begin_diff_line_drag(
        &mut self,
        hunk_idx: usize,
        line_idx: usize,
        shift: bool,
        ctrl: bool,
        cx: &mut Context<Self>,
    ) {
        if shift {
            if let Some((a_hunk, a_line)) = self.diff_drag_anchor {
                if a_hunk == hunk_idx {
                    self.select_hunk_line_range(hunk_idx, a_line, line_idx);
                    self.diff_drag_active = true;
                    cx.notify();
                    return;
                }
            }
        }
        if ctrl {
            let key = (hunk_idx, line_idx);
            if !self.selected_diff_lines.remove(&key) {
                self.selected_diff_lines.insert(key);
            }
            self.diff_drag_anchor = Some(key);
            self.diff_drag_active = false;
            cx.notify();
            return;
        }
        let key = (hunk_idx, line_idx);
        if self.selected_diff_lines.len() == 1 && self.selected_diff_lines.contains(&key) {
            self.selected_diff_lines.clear();
            self.diff_drag_anchor = None;
            self.diff_drag_active = false;
        } else {
            self.selected_diff_lines.clear();
            self.selected_diff_lines.insert(key);
            self.diff_drag_anchor = Some(key);
            self.diff_drag_active = true;
        }
        cx.notify();
    }

    /// 本地更改 Diff 鼠标拖拽选行：拖动经过目标行时实时更新选中区间
    pub fn update_diff_line_drag(
        &mut self,
        hunk_idx: usize,
        line_idx: usize,
        cx: &mut Context<Self>,
    ) {
        if !self.diff_drag_active {
            return;
        }
        let Some((a_hunk, a_line)) = self.diff_drag_anchor else {
            return;
        };
        if a_hunk != hunk_idx {
            return;
        }
        self.select_hunk_line_range(hunk_idx, a_line, line_idx);
        cx.notify();
    }

    /// 本地更改 Diff 鼠标拖拽选行：松开鼠标结束拖拽
    pub fn end_diff_line_drag(&mut self) {
        self.diff_drag_active = false;
    }

    fn select_hunk_line_range(&mut self, hunk_idx: usize, a: usize, b: usize) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        self.selected_diff_lines.clear();
        if let Some(diff) = &self.selected_wt_diff {
            if let Some(hunk) = diff.hunks.get(hunk_idx) {
                for idx in lo..=hi {
                    if let Some(line) = hunk.lines.get(idx) {
                        if matches!(line.origin, '+' | '-') {
                            self.selected_diff_lines.insert((hunk_idx, idx));
                        }
                    }
                }
            }
        }
    }

    // =========================================================================
    // 第二阶段 2A：文件历史与 Git Blame
    // =========================================================================

    pub fn open_file_inspector(
        &mut self,
        path: String,
        rev_oid: Option<String>,
        mode: FileInspectorMode,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.active_view, MainViewMode::FileInspector) {
            self.file_inspector_return_view = self.active_view;
        }
        let norm = path.replace('\\', "/");
        let same_target = self.file_inspector_path.as_deref() == Some(norm.as_str())
            && self.file_inspector_rev == rev_oid;
        self.file_inspector_path = Some(norm.clone());
        self.file_inspector_rev = rev_oid.clone();
        self.file_inspector_mode = mode;
        self.active_view = MainViewMode::FileInspector;

        if !same_target {
            self.file_history_entries.clear();
            self.selected_file_history_oid = None;
            self.selected_file_history_diff = None;
            self.file_blame_lines.clear();
        }
        match mode {
            FileInspectorMode::History => {
                if !same_target || self.file_history_entries.is_empty() {
                    self.load_file_history_async(norm, cx);
                }
            }
            FileInspectorMode::Blame => {
                if !same_target || self.file_blame_lines.is_empty() {
                    self.load_file_blame_async(norm, rev_oid, cx);
                }
            }
        }
        cx.notify();
    }

    pub fn set_file_inspector_mode(&mut self, mode: FileInspectorMode, cx: &mut Context<Self>) {
        if self.file_inspector_mode == mode {
            return;
        }
        self.file_inspector_mode = mode;
        if let Some(path) = self.file_inspector_path.clone() {
            match mode {
                FileInspectorMode::History => {
                    if self.file_history_entries.is_empty() && !self.is_loading_file_history {
                        self.load_file_history_async(path, cx);
                    }
                }
                FileInspectorMode::Blame => {
                    if self.file_blame_lines.is_empty() && !self.is_loading_file_blame {
                        let rev = self.file_inspector_rev.clone();
                        self.load_file_blame_async(path, rev, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn close_file_inspector(&mut self, cx: &mut Context<Self>) {
        self.active_view = self.file_inspector_return_view;
        cx.notify();
    }

    fn load_file_history_async(&mut self, path: String, cx: &mut Context<Self>) {
        self.is_loading_file_history = true;
        let repo_path = self.repo_path.clone();
        let target_path = path.clone();
        let bg = cx.background_executor().clone();
        self._file_history_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_file_history(&target_path, 500)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.file_inspector_path.as_deref() != Some(path.as_str()) {
                    return;
                }
                state.is_loading_file_history = false;
                match result {
                    Ok(entries) => {
                        let first_oid = entries.first().map(|e| e.oid.clone());
                        state.file_history_entries = entries;
                        if let Some(oid) = first_oid {
                            state.select_file_history_commit(oid, cx);
                        }
                    }
                    Err(err) => {
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("加载文件历史失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn select_file_history_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        let Some(path) = self.file_inspector_path.clone() else {
            return;
        };
        self.selected_file_history_oid = Some(oid.clone());
        self.is_loading_file_history_diff = true;
        cx.notify();

        let repo_path = self.repo_path.clone();
        let diff_opts = self.diff_options;
        let target_oid = oid.clone();
        let target_path = path.clone();
        let bg = cx.background_executor().clone();
        self._file_history_diff_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_file_history_diff(&target_oid, &target_path, diff_opts)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.selected_file_history_oid.as_deref() != Some(oid.as_str()) {
                    return;
                }
                state.is_loading_file_history_diff = false;
                match result {
                    Ok(diff) => state.selected_file_history_diff = diff,
                    Err(err) => {
                        state.selected_file_history_diff = None;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("加载文件差异失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    fn load_file_blame_async(
        &mut self,
        path: String,
        rev_oid: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.is_loading_file_blame = true;
        let repo_path = self.repo_path.clone();
        let target_path = path.clone();
        let bg = cx.background_executor().clone();
        self._file_blame_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_file_blame(&target_path, rev_oid.as_deref())
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.file_inspector_path.as_deref() != Some(path.as_str()) {
                    return;
                }
                state.is_loading_file_blame = false;
                match result {
                    Ok(lines) => state.file_blame_lines = lines,
                    Err(err) => {
                        state.file_blame_lines.clear();
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("加载 Git Blame 失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    // =========================================================================
    // 第二阶段 2B：双提交 / 双分支差异对比
    // =========================================================================

    pub fn pin_compare_base(&mut self, target: CompareTarget, cx: &mut Context<Self>) {
        let label = target.label.clone();
        self.compare_pin = Some(target);
        self.show_feedback(
            StatusBannerKind::Info,
            format!("已将 {label} 设为对比基准，右键任意其他提交即可对比差异"),
            cx,
        );
    }

    pub fn open_compare(
        &mut self,
        base_spec: String,
        head_spec: String,
        base_label: String,
        head_label: String,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.active_view, MainViewMode::Compare) {
            self.compare_return_view = self.active_view;
        }
        self.active_view = MainViewMode::Compare;
        self.is_loading_compare = true;
        self.selected_compare_file_index = 0;
        cx.notify();

        let repo_path = self.repo_path.clone();
        let diff_opts = self.diff_options;
        let bg = cx.background_executor().clone();
        self._compare_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_compare_diff(&base_spec, &head_spec, base_label, head_label, diff_opts)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.is_loading_compare = false;
                match result {
                    Ok(detail) => {
                        state.selected_compare_file_index = 0;
                        state.compare_detail = Some(detail);
                    }
                    Err(err) => {
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("对比差异失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn swap_compare_direction(&mut self, cx: &mut Context<Self>) {
        if let Some(detail) = self.compare_detail.clone() {
            self.open_compare(
                detail.head.oid,
                detail.base.oid,
                detail.head.label,
                detail.base.label,
                cx,
            );
        }
    }

    pub fn select_compare_file(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.selected_compare_file_index = idx;
        cx.notify();
    }

    pub fn close_compare(&mut self, cx: &mut Context<Self>) {
        self.active_view = self.compare_return_view;
        cx.notify();
    }

    // =========================================================================
    // 第二阶段 2D：Reflog 面板
    // =========================================================================

    pub fn load_reflog(&mut self, cx: &mut Context<Self>) {
        self.is_loading_reflog = true;
        cx.notify();
        let repo_path = self.repo_path.clone();
        let bg = cx.background_executor().clone();
        self._reflog_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_reflog(300)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.is_loading_reflog = false;
                match result {
                    Ok(entries) => {
                        state.reflog_entries = entries;
                        if state.selected_reflog_index.is_none() && !state.reflog_entries.is_empty()
                        {
                            state.selected_reflog_index = Some(0);
                        }
                    }
                    Err(err) => {
                        state.show_feedback(
                            StatusBannerKind::Error,
                            format!("加载 Reflog 失败：{err}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn select_reflog_index(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.selected_reflog_index = Some(idx);
        cx.notify();
    }

    // =========================================================================
    // 第二阶段 2C：高级提交搜索（作者 / 路径 / 差异内容 -S / 时间范围 / 正则）
    // =========================================================================

    pub fn set_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.search_query != query {
            self.search_query = query;
            self.trigger_search_update(cx);
        }
    }

    pub fn cycle_search_date_range(&mut self, cx: &mut Context<Self>) {
        self.search_date_range = self.search_date_range.next();
        self.recompute_filtered_indices();
        cx.notify();
    }

    pub fn toggle_search_regex_mode(&mut self, cx: &mut Context<Self>) {
        self.search_regex_mode = !self.search_regex_mode;
        self.trigger_search_update(cx);
    }

    pub fn toggle_search_advanced_bar(&mut self, cx: &mut Context<Self>) {
        self.search_advanced_open = !self.search_advanced_open;
        cx.notify();
    }

    pub fn set_search_author_filter(&mut self, author: String, cx: &mut Context<Self>) {
        if self.search_author_filter != author {
            self.search_author_filter = author;
            self.recompute_filtered_indices();
            cx.notify();
        }
    }

    pub fn set_search_path_filter(&mut self, path: String, cx: &mut Context<Self>) {
        if self.search_path_filter != path {
            self.search_path_filter = path;
            self.trigger_search_update(cx);
        }
    }

    pub fn set_search_code_filter(&mut self, code: String, cx: &mut Context<Self>) {
        if self.search_code_filter != code {
            self.search_code_filter = code;
            self.trigger_search_update(cx);
        }
    }

    pub fn has_any_search_filter(&self) -> bool {
        !self.search_query.trim().is_empty()
            || !self.search_author_filter.trim().is_empty()
            || !self.search_path_filter.trim().is_empty()
            || !self.search_code_filter.trim().is_empty()
            || self.search_date_range != DateRangeFilter::All
            || self.search_regex_mode
    }

    pub fn clear_all_search_filters(&mut self, cx: &mut Context<Self>) {
        self.search_query.clear();
        self.search_author_filter.clear();
        self.search_path_filter.clear();
        self.search_code_filter.clear();
        self.search_date_range = DateRangeFilter::All;
        self.search_regex_mode = false;
        self.search_advanced_oids = None;
        self.is_searching_advanced = false;
        self._advanced_search_task = None;
        self.recompute_filtered_indices();
        cx.notify();
    }

    fn parse_inline_search_tokens(&self) -> (String, String, String, String) {
        let mut plain_terms = Vec::new();
        let mut author = self.search_author_filter.trim().to_string();
        let mut path = self.search_path_filter.trim().to_string();
        let mut code = self.search_code_filter.trim().to_string();
        for tok in self.search_query.split_whitespace() {
            if let Some(v) = tok.strip_prefix("author:") {
                if !v.is_empty() {
                    author = v.to_string();
                }
            } else if let Some(v) = tok.strip_prefix("path:") {
                if !v.is_empty() {
                    path = v.to_string();
                }
            } else if let Some(v) = tok.strip_prefix("code:") {
                if !v.is_empty() {
                    code = v.to_string();
                }
            } else {
                plain_terms.push(tok);
            }
        }
        (plain_terms.join(" "), author, path, code)
    }

    fn trigger_search_update(&mut self, cx: &mut Context<Self>) {
        let (plain, _author, path, code) = self.parse_inline_search_tokens();
        let needs_git_log = !path.is_empty()
            || !code.is_empty()
            || (self.search_regex_mode && !plain.is_empty());
        if !needs_git_log {
            self.search_advanced_oids = None;
            self.is_searching_advanced = false;
            self._advanced_search_task = None;
            self.recompute_filtered_indices();
            cx.notify();
            return;
        }
        self.search_advanced_seq = self.search_advanced_seq.wrapping_add(1);
        let seq = self.search_advanced_seq;
        self.is_searching_advanced = true;
        self.recompute_filtered_indices();
        cx.notify();

        let repo_path = self.repo_path.clone();
        let path_opt = (!path.is_empty()).then_some(path);
        let code_opt = (!code.is_empty()).then_some(code);
        let grep_opt = (self.search_regex_mode && !plain.is_empty()).then_some(plain);
        let bg = cx.background_executor().clone();
        self._advanced_search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let result = bg
                .spawn(async move {
                    cli::search_commits_advanced(
                        &repo_path,
                        path_opt.as_deref(),
                        code_opt.as_deref(),
                        grep_opt.as_deref(),
                        5000,
                    )
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.search_advanced_seq != seq {
                    return;
                }
                state.is_searching_advanced = false;
                match result {
                    Ok(oids) => {
                        state.search_advanced_oids = Some(oids.into_iter().collect());
                    }
                    Err(_) => {
                        state.search_advanced_oids = Some(HashSet::new());
                    }
                }
                state.recompute_filtered_indices();
                cx.notify();
            });
        }));
    }

    fn recompute_filtered_indices(&mut self) {
        let (plain_raw, author_raw, _path, _code) = self.parse_inline_search_tokens();
        let q = plain_raw.trim().to_lowercase();
        let author_q = author_raw.trim().to_lowercase();
        let min_ts = self
            .search_date_range
            .days()
            .map(|d| chrono::Utc::now().timestamp() - d * 86_400);
        let advanced_set = self.search_advanced_oids.as_ref();
        let regex_mode = self.search_regex_mode;

        if q.is_empty() && author_q.is_empty() && min_ts.is_none() && advanced_set.is_none() {
            self.filtered_indices = (0..self.commits.len()).collect();
            return;
        }
        self.filtered_indices = self
            .commits
            .iter()
            .enumerate()
            .filter_map(|(idx, c)| {
                if let Some(ts_floor) = min_ts {
                    if c.timestamp < ts_floor {
                        return None;
                    }
                }
                if !author_q.is_empty() {
                    let author_ok = c.author.to_lowercase().contains(&author_q)
                        || c.author_email.to_lowercase().contains(&author_q);
                    if !author_ok {
                        return None;
                    }
                }
                if let Some(oid_set) = advanced_set {
                    if !oid_set.contains(&c.oid) {
                        return None;
                    }
                }
                if !q.is_empty() && !regex_mode {
                    let text_ok = c.summary.to_lowercase().contains(&q)
                        || c.author.to_lowercase().contains(&q)
                        || c.author_email.to_lowercase().contains(&q)
                        || c.oid.to_lowercase().starts_with(&q)
                        || c.refs.iter().any(|r| r.name.to_lowercase().contains(&q));
                    if !text_ok {
                        return None;
                    }
                }
                Some(idx)
            })
            .collect();
    }
}

/// 后台自动抓取前记录的 behind 基准（绑定分支与重载代次，避免串用或失败残留）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoFetchBehindCheck {
    pub branch: Option<String>,
    pub prev_behind: usize,
    pub expected_gen: u64,
}

/// 判定异步提交完成后是否应清空草稿/输入框：仅当当前内容仍等于本次提交的快照时才清空，
/// 防止用户在提交/推送耗时期间已开始编写下一笔提交信息时被静默吞掉。
/// 两侧统一按 `.trim()` 比较，因为提交传给 git 的是 trim 后的值而输入框保留原文（正文末尾常带换行）。
pub fn should_clear_commit_draft(
    current_subject: &str,
    current_body: &str,
    submitted_subject: &str,
    submitted_body: &str,
) -> (bool, bool) {
    (
        current_subject.trim() == submitted_subject.trim(),
        current_body.trim() == submitted_body.trim(),
    )
}

/// 消费并评估自动抓取后的 behind 增量；无论 reload 成功与否都会清除 pending 标记，
/// 仅在重载成功、代次匹配、当前分支未切换且 behind 确实增长时返回增量值。
pub fn evaluate_auto_fetch_behind(
    pending: &mut Option<AutoFetchBehindCheck>,
    reload_gen: u64,
    current_branch: Option<&str>,
    new_behind: usize,
    reload_ok: bool,
) -> Option<usize> {
    let check = pending.take()?;
    if !reload_ok || check.expected_gen != reload_gen {
        return None;
    }
    if check.branch.as_deref() != current_branch {
        return None;
    }
    if new_behind > check.prev_behind {
        Some(new_behind - check.prev_behind)
    } else {
        None
    }
}

/// 判定 `git branch -d` 失败是否源于分支尚未完全合并（优先信任语言无关的 `merge-base --is-ancestor` 结果）
pub fn is_unmerged_branch_delete_error(err_str: &str, merged_into_head: Option<bool>) -> bool {
    let lower = err_str.to_lowercase();
    // 分支正被其他 worktree 检出时即使 -D 也会被 git 拒绝，不引导强删
    if lower.contains("used by worktree") {
        return false;
    }
    // merged_into_head 为 None（如分支不存在）时不因字符串误判以外的因素报错；
    // 已合并到 HEAD 但未合并到上游分支时 git branch -d 同样以 not fully merged 拒绝。
    merged_into_head == Some(false)
        || lower.contains("not fully merged")
        || lower.contains("is not merged")
        || err_str.contains("尚未完全合并")
}

/// 先自动储藏工作区更改再执行检出；若检出失败，自动尝试 `stash pop` 回滚，回滚失败时显式告知储藏位置。
fn stash_then_checkout<F>(
    repo_path: &std::path::Path,
    stash_msg: &str,
    target_label: &str,
    checkout_op: F,
) -> anyhow::Result<String>
where
    F: FnOnce(&std::path::Path) -> anyhow::Result<String>,
{
    let prev_stash_oid = current_stash_oid(repo_path);
    cli::stash_save(repo_path, Some(stash_msg), true)?;
    let new_stash_oid = current_stash_oid(repo_path);
    // git stash push 在无可储藏内容时返回成功但不创建记录，必须校验 refs/stash 确实变化
    let stashed_new = new_stash_oid.is_some() && new_stash_oid != prev_stash_oid;
    match checkout_op(repo_path) {
        Ok(_) if stashed_new => Ok("已储藏原更改，可在「储藏列表」恢复".to_string()),
        Ok(_) => Ok("已切换分支（工作区没有需要自动储藏的新更改）".to_string()),
        Err(err) if !stashed_new => {
            anyhow::bail!("检出{target_label}失败：{err}（未产生新的储藏记录，工作区状态未变）")
        }
        Err(err) => {
            // 只有刚创建的储藏仍位于 stash@{0} 时才自动回滚，避免误弹用户更早的历史储藏
            if current_stash_oid(repo_path) != new_stash_oid {
                anyhow::bail!(
                    "检出{target_label}失败：{err}；原本地更改已保存在储藏列表最新一条中，请前往「储藏列表」恢复"
                );
            }
            match cli::stash_pop(repo_path, 0) {
                Ok(_) => anyhow::bail!(
                    "检出{target_label}失败：{err}（已自动恢复刚才储藏的本地更改）"
                ),
                Err(_) => anyhow::bail!(
                    "检出{target_label}失败：{err}；原本地更改已保存在 stash@{{0}}，请前往「储藏列表」恢复"
                ),
            }
        }
    }
}

/// 只读查询当前 `refs/stash` 的 OID（不走 git.exe，避免污染活动日志的错误计数）
fn current_stash_oid(repo_path: &std::path::Path) -> Option<String> {
    crate::git::reader::GitReader::open(repo_path)
        .ok()
        .and_then(|r| r.stash_ref_oid())
}

/// 从已读取的分支、工作区状态（含文件 mtime/size）与仓库操作态构造轻量指纹
fn build_repo_fingerprint(
    repo_path: &std::path::Path,
    branches: &[BranchInfo],
    working_tree: &WorkingTreeStatus,
    operation: RepoOperationState,
) -> String {
    use std::fmt::Write as _;
    let mut fp = String::with_capacity(512);
    let _ = write!(&mut fp, "op={:?};", operation);
    for b in branches {
        let _ = write!(
            &mut fp,
            "b:{}:{}:{}:{}:{}:{};",
            b.name, b.is_head as u8, b.is_remote as u8, b.target_oid, b.ahead, b.behind
        );
    }
    for (tag, list) in [
        ("c", &working_tree.conflicted),
        ("s", &working_tree.staged),
        ("u", &working_tree.unstaged),
    ] {
        for f in list {
            let meta = std::fs::metadata(repo_path.join(&f.path)).ok();
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let mtime = meta
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let _ = write!(&mut fp, "{tag}:{}:{:?}:{size}:{mtime};", f.path, f.kind);
        }
    }
    fp
}

/// 后台快速计算仓库轻量指纹（不遍历提交历史、不算泳道、不拉头像）
fn compute_repo_fingerprint(repo_path: &std::path::Path) -> Option<String> {
    let reader = GitReader::open(repo_path).ok()?;
    let branches = reader.load_branches().ok()?;
    let working_tree = reader.load_working_tree_status().ok()?;
    let operation = reader.operation_state();
    Some(build_repo_fingerprint(
        repo_path,
        &branches,
        &working_tree,
        operation,
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        AutoFetchBehindCheck, compute_head_ancestors, evaluate_auto_fetch_behind,
        is_unmerged_branch_delete_error, should_clear_commit_draft, stash_then_checkout,
    };
    use crate::git::cli;
    use crate::git::types::CommitSummary;

    fn commit(oid: &str, parents: &[&str]) -> CommitSummary {
        CommitSummary {
            oid: oid.to_string(),
            short_oid: oid.chars().take(7).collect(),
            summary: oid.to_string(),
            author: "tester".to_string(),
            author_email: "tester@example.com".to_string(),
            timestamp: 0,
            parents: parents.iter().map(|s| s.to_string()).collect(),
            refs: Vec::new(),
        }
    }

    #[test]
    fn test_compute_head_ancestors_excludes_other_branches() {
        // DAG:
        // c_other -> c_base
        // c_head  -> c_mid -> c_base
        let commits = vec![
            commit("c_other", &["c_base"]),
            commit("c_head", &["c_mid"]),
            commit("c_mid", &["c_base"]),
            commit("c_base", &[]),
        ];
        let ancestors = compute_head_ancestors(&commits, Some("c_head"));
        assert!(ancestors.contains("c_head"));
        assert!(ancestors.contains("c_mid"));
        assert!(ancestors.contains("c_base"));
        assert!(!ancestors.contains("c_other"));
    }

    #[test]
    fn test_should_clear_commit_draft_preserves_new_input() {
        // 未改写：标题与正文均清空
        assert_eq!(
            should_clear_commit_draft("feat: init", "body1", "feat: init", "body1"),
            (true, true)
        );
        // 提交耗时期间用户已开始写下一笔标题：仅保留新标题，未改动的正文清空
        assert_eq!(
            should_clear_commit_draft("fix: next commit", "body1", "feat: init", "body1"),
            (false, true)
        );
        // 两者均已改写：都不清空
        assert_eq!(
            should_clear_commit_draft("fix: next", "new body", "feat: init", "body1"),
            (false, false)
        );
        // 正文末尾带换行 / 首尾空白（与 trim 后提交快照一致）仍应正常清空
        assert_eq!(
            should_clear_commit_draft("feat: init\n", "body1\n\n", "feat: init", "body1"),
            (true, true)
        );
    }

    #[test]
    fn test_evaluate_auto_fetch_behind_gen_branch_and_error_cleanup() {
        // 正常增长：返回增量且消费标记
        let mut pending = Some(AutoFetchBehindCheck {
            branch: Some("main".to_string()),
            prev_behind: 1,
            expected_gen: 5,
        });
        assert_eq!(
            evaluate_auto_fetch_behind(&mut pending, 5, Some("main"), 4, true),
            Some(3)
        );
        assert!(pending.is_none());

        // 无增长：返回 None
        let mut pending = Some(AutoFetchBehindCheck {
            branch: Some("main".to_string()),
            prev_behind: 2,
            expected_gen: 6,
        });
        assert_eq!(
            evaluate_auto_fetch_behind(&mut pending, 6, Some("main"), 2, true),
            None
        );

        // reload 失败：清除残留标记并返回 None
        let mut pending = Some(AutoFetchBehindCheck {
            branch: Some("main".to_string()),
            prev_behind: 0,
            expected_gen: 7,
        });
        assert_eq!(
            evaluate_auto_fetch_behind(&mut pending, 7, None, 0, false),
            None
        );
        assert!(pending.is_none());

        // 中途切换了分支或代次不匹配：不误报
        let mut pending = Some(AutoFetchBehindCheck {
            branch: Some("main".to_string()),
            prev_behind: 0,
            expected_gen: 8,
        });
        assert_eq!(
            evaluate_auto_fetch_behind(&mut pending, 8, Some("dev"), 5, true),
            None
        );
    }

    #[test]
    fn test_unmerged_branch_delete_detection_and_real_git_flow() {
        assert!(is_unmerged_branch_delete_error("error: localized msg", Some(false)));
        // 已合并到 HEAD 但未推送到上游分支时，git branch -d 同样报 not fully merged
        assert!(is_unmerged_branch_delete_error("not fully merged", Some(true)));
        assert!(is_unmerged_branch_delete_error("error: branch 'x' is not fully merged", None));
        // 被其他 worktree 占用时不引导强删
        assert!(!is_unmerged_branch_delete_error(
            "error: cannot delete branch 'x' used by worktree at '/tmp/wt'",
            Some(false),
        ));

        // 真实临时仓库端到端验证：-d 拒绝未合并分支 -> is_branch_merged_into_head 返回 Some(false) -> -D 成功删除
        let dir = std::env::temp_dir().join(format!(
            "tine_test_unmerged_del_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Tine Test"]);
        run(&["config", "user.email", "test@tine.local"]);
        std::fs::write(dir.join("a.txt"), "base\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "base"]);

        run(&["checkout", "-b", "feature/unmerged"]);
        std::fs::write(dir.join("b.txt"), "wip\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "wip"]);
        run(&["checkout", "main"]);

        // -d 应当失败且语言无关判定为未合并
        let del_err = cli::delete_branch(&dir, "feature/unmerged", false).unwrap_err();
        let merged = cli::is_branch_merged_into_head(&dir, "feature/unmerged");
        assert_eq!(merged, Some(false));
        assert!(is_unmerged_branch_delete_error(&format!("{del_err}"), merged));

        // 强删 -D 应当成功
        assert!(cli::delete_branch(&dir, "feature/unmerged", true).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_stash_then_checkout_rollback_never_pops_preexisting_stash() {
        let dir = std::env::temp_dir().join(format!(
            "tine_test_stash_checkout_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Tine Test"]);
        run(&["config", "user.email", "test@tine.local"]);
        std::fs::write(dir.join("a.txt"), "base\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "base"]);

        // 预先制造一条历史 stash，工作区保持干净
        std::fs::write(dir.join("a.txt"), "old-stash\n").unwrap();
        cli::stash_save(&dir, Some("历史储藏"), true).unwrap();
        let read_txt = || {
            std::fs::read_to_string(dir.join("a.txt"))
                .unwrap()
                .replace("\r\n", "\n")
        };
        assert_eq!(read_txt(), "base\n");

        // 场景 1：工作区干净（stash push 不会产生新记录）且 checkout 失败 → 绝不能弹出历史 stash
        let err1 = stash_then_checkout(&dir, "自动储藏", "分支不存在分支", |p| {
            cli::checkout_branch(p, "no_such_branch_xyz_123", false)
        })
        .unwrap_err();
        assert!(format!("{err1}").contains("未产生新的储藏记录"));
        assert_eq!(read_txt(), "base\n");
        {
            let mut reader = crate::git::reader::GitReader::open(&dir).unwrap();
            assert_eq!(reader.load_stashes().unwrap().len(), 1);
        }

        // 场景 2：工作区有改动但 checkout 失败 → 自动回滚本次储藏恢复工作区，且保留历史 stash
        std::fs::write(dir.join("a.txt"), "local-wip\n").unwrap();
        let err2 = stash_then_checkout(&dir, "自动储藏", "分支不存在分支", |p| {
            cli::checkout_branch(p, "no_such_branch_xyz_123", false)
        })
        .unwrap_err();
        assert!(format!("{err2}").contains("已自动恢复刚才储藏的本地更改"));
        assert_eq!(read_txt(), "local-wip\n");
        {
            let mut reader = crate::git::reader::GitReader::open(&dir).unwrap();
            let stashes = reader.load_stashes().unwrap();
            assert_eq!(stashes.len(), 1);
            assert!(stashes[0].message.contains("历史储藏"));
        }

        // 场景 3：工作区有改动且 checkout 成功 → 新建目标分支，改动保留在最新 stash 中
        std::fs::write(dir.join("a.txt"), "to-be-stashed\n").unwrap();
        let ok3 = stash_then_checkout(&dir, "切换自动储藏", "分支 feature/ok", |p| {
            cli::create_branch(p, "feature/ok", None)
        })
        .unwrap();
        assert!(ok3.contains("已储藏原更改"));
        assert_eq!(read_txt(), "base\n");
        {
            let mut reader = crate::git::reader::GitReader::open(&dir).unwrap();
            assert_eq!(reader.load_stashes().unwrap().len(), 2);
            assert_eq!(reader.load_branches().unwrap().iter().filter(|b| b.is_head).count(), 1);
            assert!(reader.load_branches().unwrap().iter().any(|b| b.is_head && b.name == "feature/ok"));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
