use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::config::AppConfig;
use crate::git::cli;
use crate::git::patch::{PatchMode, build_hunk_patch, build_lines_patch};
use crate::git::reader::GitReader;
use crate::git::types::{
    BlameLine, BranchInfo, CommitDetail, CommitSummary, CompareDetail, CompareTarget,
    DateRangeFilter, DiffFile, DiffLoadOptions, DiffViewMode, FileChangeKind, FileHistoryEntry,
    FileInspectorMode, FilePreviewContent, ImageDiffMode, InsightsBranchScope, InsightsRange,
    MainViewMode, ReflogEntryInfo, RepoInsightsData, RepoOperationState, StashEntry, SubmoduleInfo,
    TagInfo, TreeDirEntry, WorkingTreeFile, WorkingTreeStatus, WorktreeInfo,
};
use crate::git::watcher::RepoWatcher;
use crate::graph::layout::{GraphRow, compute_graph_rows};
use crate::state::app_state::AppState;
use crate::ui::avatar::prefetch_avatars;

const MAX_COMMITS_LIMIT: usize = 20_000;

type GitActionSuccessCallback = Box<dyn FnOnce(&mut RepoState, &mut Context<RepoState>) + Send>;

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
pub enum CommitSearchScope {
    #[default]
    All,
    Path,
    Code,
    Author,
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
    worktrees: Vec<WorktreeInfo>,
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

type InsightsCacheKey = (
    Option<String>,
    InsightsRange,
    InsightsBranchScope,
    Option<String>,
);

/// 提交搜索输入框需要同步到 Widget 的值（查询、作者、路径、代码）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchFilterInputValues {
    pub query: String,
    pub author: String,
    pub path: String,
    pub code: String,
}

/// 仓库统计缓存的引用签名：仅包含当前分支范围实际遍历的分支目标
pub(crate) fn insights_refs_signature(
    branches: &[BranchInfo],
    head_oid: Option<&str>,
    scope: InsightsBranchScope,
) -> Option<String> {
    match scope {
        InsightsBranchScope::CurrentBranch => head_oid.map(str::to_owned),
        InsightsBranchScope::AllBranches => {
            let mut items: Vec<(bool, &str, &str)> = branches
                .iter()
                .map(|b| (b.is_remote, b.name.as_str(), b.target_oid.as_str()))
                .collect();
            items.sort_unstable();
            let mut sig = String::from("all:");
            if let Some(h) = head_oid {
                sig.push_str("head=");
                sig.push_str(h);
                sig.push('\n');
            }
            for (is_remote, name, oid) in items {
                sig.push_str(if is_remote { "R:" } else { "L:" });
                sig.push_str(name);
                sig.push('=');
                sig.push_str(oid);
                sig.push('\n');
            }
            Some(sig)
        }
    }
}

/// 从仓库统计跳转到提交时，目标不在当前已加载提交中且列表仅含当前分支时需要切换范围重载
pub(crate) fn insights_jump_needs_branch_reload(
    target_oid: &str,
    commits: &[CommitSummary],
    branch_scope: BranchScope,
) -> bool {
    branch_scope == BranchScope::CurrentBranch && !commits.iter().any(|c| c.oid == target_oid)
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
    pub worktrees: Vec<WorktreeInfo>,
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
    /// 提交历史列表多选集合（OID）
    pub selected_commits: HashSet<String>,
    /// 提交历史 Shift 区间选择的锚点 OID
    pub commit_selection_anchor: Option<String>,
    pub selected_diff: Option<Arc<CommitDetail>>,
    pub selected_file_index: usize,
    pub is_loading_selected_file_diff: bool,
    /// 提交文件树按目录缓存：key 为目录相对路径（`""` 表示根目录）
    pub commit_tree_children: BTreeMap<String, Vec<TreeDirEntry>>,
    /// 提交文件树当前已展开的目录路径集合
    pub expanded_tree_dirs: HashSet<String>,
    /// 提交文件树正在异步加载子项的目录路径集合
    pub loading_tree_dirs: HashSet<String>,
    pub commit_tree_oid: Option<String>,
    pub selected_tree_file: Option<String>,
    pub selected_tree_preview: Option<Arc<FilePreviewContent>>,
    /// 文件树文本预览预拆行缓存，避免每帧重新 split
    pub selected_tree_preview_lines: Arc<Vec<String>>,
    pub is_loading_tree: bool,
    pub is_loading_tree_preview: bool,
    pub selected_stash_index: Option<usize>,
    pub selected_stash_detail: Option<Arc<CommitDetail>>,
    pub selected_stash_file_index: usize,
    pub is_loading_stash: bool,
    pub working_tree: WorkingTreeStatus,
    pub selected_wt_file: Option<(String, bool)>,
    /// 本地更改列表多选集合，元素为 `(相对路径, 是否在暂存区)`
    pub selected_wt_files: HashSet<(String, bool)>,
    /// 本地更改列表 Shift 区间选择锚点
    pub wt_selection_anchor: Option<(String, bool)>,
    pub selected_wt_diff: Option<Arc<DiffFile>>,
    pub cached_wt_conflicted: Arc<Vec<WorkingTreeFile>>,
    pub cached_wt_unstaged_rows: Arc<Vec<crate::ui::changes_view::FlatTreeRow>>,
    pub cached_wt_staged_rows: Arc<Vec<crate::ui::changes_view::FlatTreeRow>>,
    pub cached_wt_visible_order: Arc<Vec<(String, bool)>>,
    pub cached_wt_unstaged_stats: (usize, usize, usize),
    pub cached_wt_staged_stats: (usize, usize, usize),
    /// 本地更改 Diff 中按行选中的集合，元素为 `(hunk_idx, line_idx)`
    pub selected_diff_lines: HashSet<(usize, usize)>,
    /// 本地更改 Diff 鼠标拖拽选行锚点 `(hunk_idx, line_idx)`
    pub diff_drag_anchor: Option<(usize, usize)>,
    /// 当前是否处于鼠标拖拽选行中
    pub diff_drag_active: bool,
    /// 当前鼠标悬停的 Diff 变更块索引（用于 Fork 风格悬浮块操作按钮）
    pub hovered_diff_hunk: Option<usize>,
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
    pub selected_file_history_diff: Option<Arc<DiffFile>>,
    pub is_loading_file_history: bool,
    pub is_loading_file_history_diff: bool,
    pub file_blame_lines: Arc<Vec<BlameLine>>,
    /// Blame 有效提交时间范围 `(min_ts, max_ts)`，用于年龄热力色条计算
    pub file_blame_ts_range: (i64, i64),
    pub is_loading_file_blame: bool,
    /// Blame 当前查看的文件路径（穿透跨重命名层级时与文件历史目标 `file_inspector_path` 隔离）
    pub blame_view_path: Option<String>,
    /// Blame 当前查看的基准提交（`None` 表示工作区）
    pub blame_view_rev: Option<String>,
    /// Blame 虚拟列表滚动句柄
    pub blame_scroll_handle: UniformListScrollHandle,
    /// 当前选中的 Blame 行号（1-based）与提交 OID（用于同提交高亮及底部摘要预览）
    pub selected_blame_lineno: Option<usize>,
    pub selected_blame_oid: Option<String>,
    /// 穿透历史栈：`(文件路径, 提交 OID, 返回该层时的行号)`，支持返回上一层 Blame
    pub blame_rev_stack: Vec<(String, Option<String>, Option<usize>)>,
    /// 是否忽略空白变更（`git blame -w`）
    pub blame_ignore_whitespace: bool,
    /// Blame 页内搜索关键词（回车支持 `:行号` / `#行号` 跳转指定行）
    pub blame_search_query: String,
    /// 命中的行索引（0-based，按行号升序）
    pub blame_search_matches: Vec<usize>,
    /// 当前高亮的命中项下标
    pub blame_search_active_index: usize,
    /// 加载完成后自动滚动到的行号（1-based）
    pending_blame_scroll_line: Option<usize>,
    /// Blame 异步加载代次，用于拦截旧任务的迟到回调
    blame_load_gen: u64,
    // ---- 第二阶段 2B：双提交 / 双分支差异对比 ----
    pub compare_pin: Option<CompareTarget>,
    pub compare_detail: Option<Arc<CompareDetail>>,
    pub selected_compare_file_index: usize,
    pub is_loading_compare: bool,
    pub is_loading_compare_file_diff: bool,
    pub compare_return_view: MainViewMode,
    // ---- 第二阶段 2C：高级提交搜索 ----
    pub commit_search_open: bool,
    pub commit_search_scope: CommitSearchScope,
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
    // ---- 仓库统计 (Insights) ----
    pub insights_data: Option<Arc<RepoInsightsData>>,
    pub insights_range: InsightsRange,
    pub insights_branch_scope: InsightsBranchScope,
    pub insights_author_filter: Option<String>,
    pub insights_selected_day: Option<String>,
    pub insights_selected_week: Option<usize>,
    pub is_loading_insights: bool,
    pub is_loading_insights_hotspots: bool,
    pub insights_error: Option<String>,
    insights_cache_key: Option<InsightsCacheKey>,
    insights_load_gen: u64,
    /// 代码侧修改搜索筛选后，由 WorkspaceView 同步到搜索输入框 Widget
    pub pending_sync_search_filters: Option<SearchFilterInputValues>,
    pub is_loading: bool,
    pub is_loading_diff: bool,
    pub is_busy: bool,
    pub last_error: Option<String>,
    pub status_banner: Option<StatusBanner>,
    banner_seq: u64,
    pending_jump_to_head: bool,
    pending_jump_oid: Option<String>,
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
    pub diff_virtual_scroll_handle: UniformListScrollHandle,
    pub diff_horizontal_scroll_handle: ScrollHandle,
    pub details_files_scroll_handle: UniformListScrollHandle,
    pub changes_files_scroll_handle: UniformListScrollHandle,
    pub commit_tree_scroll_handle: UniformListScrollHandle,
    pub tree_preview_scroll_handle: UniformListScrollHandle,
    pub stash_files_scroll_handle: UniformListScrollHandle,
    /// 侧边栏分支/标签/储藏/子模块/工作树虚拟化滚动句柄
    pub sidebar_tree_scroll_handle: UniformListScrollHandle,
    pub compare_files_scroll_handle: UniformListScrollHandle,
    pub file_history_scroll_handle: UniformListScrollHandle,
    pub reflog_scroll_handle: UniformListScrollHandle,
    pub wt_unstaged_scroll_handle: UniformListScrollHandle,
    pub wt_staged_scroll_handle: UniformListScrollHandle,
    _load_task: Option<Task<()>>,
    _stale_check_task: Option<Task<()>>,
    _diff_task: Option<Task<()>>,
    _selected_file_diff_task: Option<Task<()>>,
    pending_selected_file_diff: Option<(String, usize, String)>,
    _tree_task: Option<Task<()>>,
    _tree_dir_tasks: HashMap<String, Task<()>>,
    _tree_preview_task: Option<Task<()>>,
    _stash_detail_task: Option<Task<()>>,
    _wt_diff_task: Option<Task<()>>,
    _file_history_task: Option<Task<()>>,
    _file_history_diff_task: Option<Task<()>>,
    _file_blame_task: Option<Task<()>>,
    _compare_task: Option<Task<()>>,
    _compare_file_diff_task: Option<Task<()>>,
    pending_compare_file_diff: Option<(String, String, usize, String)>,
    _reflog_task: Option<Task<()>>,
    _insights_task: Option<Task<()>>,
    _advanced_search_task: Option<Task<()>>,
    _action_task: Option<Task<()>>,
    _avatar_task: Option<Task<()>>,
    _watcher_task: Option<Task<()>>,
    _banner_clear_task: Option<Task<()>>,
}

/// 计算下一个悬停变更块状态：离开事件仅在当前仍指向该块时清空，避免跨块移动时旧块的迟到离开事件误清新块
fn next_hovered_diff_hunk(current: Option<usize>, hunk_idx: usize, hovered: bool) -> Option<usize> {
    if hovered {
        Some(hunk_idx)
    } else if current == Some(hunk_idx) {
        None
    } else {
        current
    }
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
            worktrees: Vec::new(),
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
            selected_commits: HashSet::new(),
            commit_selection_anchor: None,
            selected_diff: None,
            selected_file_index: 0,
            is_loading_selected_file_diff: false,
            commit_tree_children: BTreeMap::new(),
            expanded_tree_dirs: HashSet::new(),
            loading_tree_dirs: HashSet::new(),
            commit_tree_oid: None,
            selected_tree_file: None,
            selected_tree_preview: None,
            selected_tree_preview_lines: Arc::new(Vec::new()),
            is_loading_tree: false,
            is_loading_tree_preview: false,
            selected_stash_index: None,
            selected_stash_detail: None,
            selected_stash_file_index: 0,
            is_loading_stash: false,
            working_tree: WorkingTreeStatus::default(),
            selected_wt_file: None,
            selected_wt_files: HashSet::new(),
            wt_selection_anchor: None,
            selected_wt_diff: None,
            cached_wt_conflicted: Arc::new(Vec::new()),
            cached_wt_unstaged_rows: Arc::new(Vec::new()),
            cached_wt_staged_rows: Arc::new(Vec::new()),
            cached_wt_visible_order: Arc::new(Vec::new()),
            cached_wt_unstaged_stats: (0, 0, 0),
            cached_wt_staged_stats: (0, 0, 0),
            selected_diff_lines: HashSet::new(),
            diff_drag_anchor: None,
            diff_drag_active: false,
            hovered_diff_hunk: None,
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
            file_blame_lines: Arc::new(Vec::new()),
            file_blame_ts_range: (0, 0),
            is_loading_file_blame: false,
            blame_view_path: None,
            blame_view_rev: None,
            blame_scroll_handle: UniformListScrollHandle::new(),
            selected_blame_lineno: None,
            selected_blame_oid: None,
            blame_rev_stack: Vec::new(),
            blame_ignore_whitespace: false,
            blame_search_query: String::new(),
            blame_search_matches: Vec::new(),
            blame_search_active_index: 0,
            pending_blame_scroll_line: None,
            blame_load_gen: 0,
            compare_pin: None,
            compare_detail: None,
            selected_compare_file_index: 0,
            is_loading_compare: false,
            is_loading_compare_file_diff: false,
            compare_return_view: MainViewMode::History,
            commit_search_open: false,
            commit_search_scope: CommitSearchScope::All,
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
            insights_data: None,
            insights_range: InsightsRange::Days365,
            insights_branch_scope: InsightsBranchScope::AllBranches,
            insights_author_filter: None,
            insights_selected_day: None,
            insights_selected_week: None,
            is_loading_insights: false,
            is_loading_insights_hotspots: false,
            insights_error: None,
            insights_cache_key: None,
            insights_load_gen: 0,
            pending_sync_search_filters: None,
            is_loading: false,
            is_loading_diff: false,
            is_busy: false,
            last_error: None,
            status_banner: None,
            banner_seq: 0,
            pending_jump_to_head: false,
            pending_jump_oid: None,
            last_auto_fetch_time: None,
            pending_auto_fetch_check: None,
            pending_force_delete_branch: None,
            last_reload_at: Instant::now(),
            reload_gen: 0,
            last_repo_fingerprint: None,
            list_scroll_handle: UniformListScrollHandle::new(),
            diff_virtual_scroll_handle: UniformListScrollHandle::new(),
            diff_horizontal_scroll_handle: ScrollHandle::new(),
            details_files_scroll_handle: UniformListScrollHandle::new(),
            changes_files_scroll_handle: UniformListScrollHandle::new(),
            commit_tree_scroll_handle: UniformListScrollHandle::new(),
            tree_preview_scroll_handle: UniformListScrollHandle::new(),
            stash_files_scroll_handle: UniformListScrollHandle::new(),
            sidebar_tree_scroll_handle: UniformListScrollHandle::new(),
            compare_files_scroll_handle: UniformListScrollHandle::new(),
            file_history_scroll_handle: UniformListScrollHandle::new(),
            reflog_scroll_handle: UniformListScrollHandle::new(),
            wt_unstaged_scroll_handle: UniformListScrollHandle::new(),
            wt_staged_scroll_handle: UniformListScrollHandle::new(),
            _load_task: None,
            _stale_check_task: None,
            _diff_task: None,
            _selected_file_diff_task: None,
            pending_selected_file_diff: None,
            _tree_task: None,
            _tree_dir_tasks: HashMap::new(),
            _tree_preview_task: None,
            _stash_detail_task: None,
            _wt_diff_task: None,
            _file_history_task: None,
            _file_history_diff_task: None,
            _file_blame_task: None,
            _compare_task: None,
            _compare_file_diff_task: None,
            pending_compare_file_diff: None,
            _reflog_task: None,
            _insights_task: None,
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
                    let worktrees = cli::list_worktrees(&path).unwrap_or_default();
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
                        &worktrees,
                    ));
                    Ok((
                        RepoSnapshot {
                            branches,
                            tags,
                            remotes,
                            remote_urls,
                            stashes,
                            submodules,
                            worktrees,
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
                        state.worktrees = snapshot.worktrees;
                        state.commits = snapshot.commits;
                        state.graph_rows = snapshot.graph_rows;
                        state.head_oid = snapshot.head_oid;
                        state.head_ancestors = snapshot.head_ancestors;
                        state.repo_operation = snapshot.repo_operation;
                        state.is_rebasing = snapshot.repo_operation == RepoOperationState::Rebasing;
                        state.working_tree = snapshot.working_tree;
                        state.rebuild_changes_tree_cache();
                        state.last_repo_fingerprint = fingerprint;
                        state.last_error = None;
                        state.recompute_filtered_indices();
                        // 清理已不存在于仓库中的多选项；批量操作再按当前可见集合收敛
                        let valid_oids: HashSet<&str> =
                            state.commits.iter().map(|c| c.oid.as_str()).collect();
                        state
                            .selected_commits
                            .retain(|oid| valid_oids.contains(oid.as_str()));
                        if let Some(ref anc) = state.commit_selection_anchor
                            && !valid_oids.contains(anc.as_str())
                        {
                            state.commit_selection_anchor = None;
                        }
                        state.prune_wt_selection();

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
                                crate::i18n::fmt1(crate::i18n::s().repo_auto_fetch_new_commits_fmt, delta),
                                cx,
                            );
                        }

                        // 后台按去重邮箱预取真实头像
                        state.trigger_avatar_prefetch(cx);

                        let pending_jump_oid = state.pending_jump_oid.take();
                        let should_jump_to_head = state.pending_jump_to_head;
                        state.pending_jump_to_head = false;

                        if let Some(oid) = pending_jump_oid {
                            state.jump_to_oid(oid, cx);
                        } else if should_jump_to_head && let Some(head_oid) = state.head_oid.clone()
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
                                    if state.selected_commits.is_empty()
                                        || state.selected_commits.contains(&oid)
                                    {
                                        state.load_commit_detail_internal(oid, cx);
                                    } else {
                                        state.select_commit(oid, cx);
                                    }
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

                        // 若当前在「仓库统计」视图，按引用签名与筛选键按需重算
                        if state.active_view == MainViewMode::Insights {
                            state.ensure_insights_loaded(false, cx);
                        }
                    }
                    Err(err) => {
                        state.pending_jump_oid = None;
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

    /// 单选提交并在后台线程异步加载文件变更与 Diff（重置多选集合为当前单条）
    pub fn select_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        self.selected_commits.clear();
        self.selected_commits.insert(oid.clone());
        self.commit_selection_anchor = Some(oid.clone());
        self.load_commit_detail_internal(oid, cx);
    }

    /// 点击提交列表项：支持普通单选、Ctrl 多选切换与 Shift 区间多选
    pub fn click_commit(
        &mut self,
        oid: String,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        if shift {
            let anchor = self
                .commit_selection_anchor
                .clone()
                .or_else(|| self.selected_commit.clone());
            if let Some(anchor_oid) = anchor {
                let visible_oids: Vec<String> = self
                    .filtered_indices
                    .iter()
                    .filter_map(|&idx| self.commits.get(idx).map(|c| c.oid.clone()))
                    .collect();
                if apply_shift_range_selection(
                    &mut self.selected_commits,
                    &anchor_oid,
                    &oid,
                    &visible_oids,
                    ctrl,
                ) {
                    self.load_commit_detail_internal(oid, cx);
                    return;
                }
            }
            self.select_commit(oid, cx);
        } else if ctrl {
            if self.selected_commits.is_empty()
                && let Some(cur) = self.selected_commit.clone()
            {
                self.selected_commits.insert(cur);
            }
            if self.selected_commits.contains(&oid) {
                if self.selected_commits.len() > 1 {
                    self.selected_commits.remove(&oid);
                    if self.selected_commit.as_deref() == Some(oid.as_str()) {
                        let fallback = self
                            .commits
                            .iter()
                            .find(|c| self.selected_commits.contains(&c.oid))
                            .map(|c| c.oid.clone())
                            .unwrap_or_else(|| oid.clone());
                        self.commit_selection_anchor = Some(fallback.clone());
                        self.load_commit_detail_internal(fallback, cx);
                        return;
                    }
                }
                cx.notify();
            } else {
                self.selected_commits.insert(oid.clone());
                self.commit_selection_anchor = Some(oid.clone());
                self.load_commit_detail_internal(oid, cx);
            }
        } else {
            self.select_commit(oid, cx);
        }
    }

    /// 退出提交列表多选，仅保留当前主选中提交
    pub fn clear_commit_multi_selection(&mut self, cx: &mut Context<Self>) {
        if self.selected_commits.len() <= 1 {
            return;
        }
        self.selected_commits.clear();
        if let Some(cur) = self.selected_commit.clone() {
            self.selected_commits.insert(cur.clone());
            self.commit_selection_anchor = Some(cur);
        }
        cx.notify();
    }

    /// 按当前过滤后可见列表顺序（由新到旧）返回当前可见的多选提交摘要，批量操作只作用于可见项
    pub fn ordered_selected_commits(&self) -> Vec<&CommitSummary> {
        ordered_selected_commits_from(&self.commits, &self.filtered_indices, &self.selected_commits)
    }

    /// 当恰好选中 2 个提交时，直接进入双提交对比视图（较旧为 Base，较新为 Head）
    pub fn compare_selected_two_commits(&mut self, cx: &mut Context<Self>) {
        let ordered = self.ordered_selected_commits();
        if ordered.len() != 2 {
            return;
        }
        let newer = ordered[0];
        let older = ordered[1];
        let base_oid = older.oid.clone();
        let head_oid = newer.oid.clone();
        let base_label = format!("{} ({})", older.short_oid, older.summary);
        let head_label = format!("{} ({})", newer.short_oid, newer.summary);
        self.open_compare(base_oid, head_oid, base_label, head_label, cx);
    }

    fn load_commit_detail_internal(&mut self, oid: String, cx: &mut Context<Self>) {
        self.selected_commit = Some(oid.clone());
        self.hovered_diff_hunk = None;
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
            self.selected_tree_preview_lines = Arc::new(Vec::new());
        }
        self.is_loading_selected_file_diff = false;
        self._selected_file_diff_task = None;
        self.pending_selected_file_diff = None;
        cx.notify();

        let path = self.repo_path.clone();
        let target_oid = oid.clone();
        let diff_opts = self.diff_options;
        let bg = cx.background_executor().clone();

        self._diff_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&path)?;
                    reader.load_commit_detail_lazy(&target_oid, diff_opts)
                })
                .await;

            let _ = this.update(cx, |state, cx| {
                if state.selected_commit.as_deref() != Some(oid.as_str()) {
                    return;
                }
                state.is_loading_diff = false;
                match result {
                    Ok(detail) => {
                        state.selected_diff = Some(Arc::new(detail));
                        state.selected_file_index = 0;
                        if state.detail_tab == DetailTab::Changes {
                            state.ensure_selected_commit_file_loaded(cx);
                        }
                    }
                    Err(err) => {
                        state.last_error = Some(crate::i18n::fmt1(crate::i18n::s().repo_err_load_commit_detail_fmt, format!("{err:#}")));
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

    /// 清理已不在工作区或属于冲突区的多选项（冲突文件不进入文件级批量多选）
    fn prune_wt_selection(&mut self) {
        let is_valid = |path: &str, staged: bool| -> bool {
            if staged {
                self.working_tree.staged.iter().any(|f| f.path == path)
            } else {
                self.working_tree.unstaged.iter().any(|f| f.path == path)
            }
        };
        self.selected_wt_files
            .retain(|(p, staged)| is_valid(p, *staged));
        if let Some((ref p, staged)) = self.wt_selection_anchor
            && !is_valid(p, staged)
        {
            self.wt_selection_anchor = None;
        }
    }

    /// 单选工作区文件并在后台加载其 Diff（重置多选集合为当前单条；冲突文件仅单选预览不进批量集合）
    pub fn select_working_tree_file(
        &mut self,
        file_path: String,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        let selectable = if staged {
            self.working_tree.staged.iter().any(|f| f.path == file_path)
        } else {
            self.working_tree.unstaged.iter().any(|f| f.path == file_path)
        };
        self.selected_wt_files.clear();
        if selectable {
            self.selected_wt_files.insert((file_path.clone(), staged));
            self.wt_selection_anchor = Some((file_path.clone(), staged));
        } else {
            self.wt_selection_anchor = None;
        }
        self.load_working_tree_file_diff_internal(file_path, staged, false, cx);
    }

    /// 点击工作区文件：支持普通单选、Ctrl 多选切换与 Shift 区间多选（仅暂存/未暂存项参与批量多选）
    pub fn click_working_tree_file(
        &mut self,
        file_path: String,
        staged: bool,
        ctrl: bool,
        shift: bool,
        visible_order: &[(String, bool)],
        cx: &mut Context<Self>,
    ) {
        let mut selectable_keys: HashSet<(String, bool)> = self
            .working_tree
            .unstaged
            .iter()
            .map(|f| (f.path.clone(), false))
            .collect();
        selectable_keys.extend(self.working_tree.staged.iter().map(|f| (f.path.clone(), true)));

        let target = (file_path.clone(), staged);
        if !selectable_keys.contains(&target) {
            self.select_working_tree_file(file_path, staged, cx);
            return;
        }

        let visible_selectable: Vec<(String, bool)> = visible_order
            .iter()
            .filter(|item| selectable_keys.contains(*item))
            .cloned()
            .collect();

        if shift {
            let anchor = self
                .wt_selection_anchor
                .clone()
                .or_else(|| self.selected_wt_file.clone());
            if let Some(anc) = anchor
                && apply_shift_range_selection(
                    &mut self.selected_wt_files,
                    &anc,
                    &target,
                    &visible_selectable,
                    ctrl,
                )
            {
                self.load_working_tree_file_diff_internal(file_path, staged, false, cx);
                return;
            }
            self.select_working_tree_file(file_path, staged, cx);
        } else if ctrl {
            if self.selected_wt_files.is_empty()
                && let Some(cur) = self.selected_wt_file.clone()
                && selectable_keys.contains(&cur)
            {
                self.selected_wt_files.insert(cur);
            }
            if self.selected_wt_files.contains(&target) {
                if self.selected_wt_files.len() > 1 {
                    self.selected_wt_files.remove(&target);
                    if self.selected_wt_file.as_ref() == Some(&target) {
                        let next = visible_selectable
                            .iter()
                            .find(|item| self.selected_wt_files.contains(item))
                            .cloned()
                            .or_else(|| {
                                let mut rest: Vec<_> =
                                    self.selected_wt_files.iter().cloned().collect();
                                rest.sort();
                                rest.into_iter().next()
                            });
                        if let Some((next_p, next_s)) = next {
                            self.wt_selection_anchor = Some((next_p.clone(), next_s));
                            self.load_working_tree_file_diff_internal(next_p, next_s, false, cx);
                            return;
                        }
                    }
                }
                cx.notify();
            } else {
                self.selected_wt_files.insert(target.clone());
                self.wt_selection_anchor = Some(target);
                self.load_working_tree_file_diff_internal(file_path, staged, false, cx);
            }
        } else {
            self.select_working_tree_file(file_path, staged, cx);
        }
    }

    /// 退出本地更改列表多选，仅保留当前主选中文件
    pub fn clear_wt_multi_selection(&mut self, cx: &mut Context<Self>) {
        if self.selected_wt_files.len() <= 1 {
            return;
        }
        self.selected_wt_files.clear();
        if let Some(cur) = self.selected_wt_file.clone() {
            self.selected_wt_files.insert(cur.clone());
            self.wt_selection_anchor = Some(cur);
        }
        cx.notify();
    }

    fn visible_wt_selection(&self) -> VisibleWtSelection {
        compute_visible_wt_selection(
            &self.selected_wt_files,
            &self.filtered_wt_file_list(),
            &self.working_tree.unstaged,
            &self.working_tree.staged,
        )
    }

    /// 当前可见且可批量操作的已选工作区条目数（排除被过滤/折叠隐藏项与冲突项）
    pub fn visible_selected_wt_count(&self) -> usize {
        self.visible_wt_selection().keys.len()
    }

    /// 汇总当前可见多选工作区文件：返回 `(未暂存项(路径, 是否未跟踪), 已暂存路径, 去重后的全部路径)`
    pub fn selected_wt_items_grouped(&self) -> (Vec<(String, bool)>, Vec<String>, Vec<String>) {
        let grouped = self.visible_wt_selection();
        (grouped.unstaged_items, grouped.staged_paths, grouped.all_paths)
    }

    fn load_working_tree_file_diff_internal(
        &mut self,
        file_path: String,
        staged: bool,
        preserve_selection_if_unchanged: bool,
        cx: &mut Context<Self>,
    ) {
        let same_target = self.selected_wt_file.as_ref() == Some(&(file_path.clone(), staged));
        if !same_target {
            self.reset_diff_virtual_scroll();
        }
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
                            && match (state.selected_wt_diff.as_deref(), diff.as_ref()) {
                                (Some(old), Some(new)) => old.hunks == new.hunks,
                                (None, None) => true,
                                _ => false,
                            };
                        if !unchanged {
                            state.selected_diff_lines.clear();
                        }
                        state.selected_wt_diff = diff.map(Arc::new);
                    }
                    Err(err) => {
                        state.selected_diff_lines.clear();
                        state.selected_wt_diff = None;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt1(crate::i18n::s().repo_err_read_workdir_diff_fmt, err),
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
        self.run_git_action_inner(label, false, cx, op, None);
    }

    fn run_git_action_jump<F>(&mut self, label: impl Into<String>, cx: &mut Context<Self>, op: F)
    where
        F: FnOnce(PathBuf) -> anyhow::Result<String> + Send + 'static,
    {
        self.run_git_action_inner(label, true, cx, op, None);
    }

    fn run_git_action_with_success<F, C>(
        &mut self,
        label: impl Into<String>,
        cx: &mut Context<Self>,
        op: F,
        on_success: C,
    ) where
        F: FnOnce(PathBuf) -> anyhow::Result<String> + Send + 'static,
        C: FnOnce(&mut Self, &mut Context<Self>) + Send + 'static,
    {
        self.run_git_action_inner(label, false, cx, op, Some(Box::new(on_success)));
    }

    fn run_git_action_inner<F>(
        &mut self,
        label: impl Into<String>,
        jump_to_head: bool,
        cx: &mut Context<Self>,
        op: F,
        on_success: Option<GitActionSuccessCallback>,
    ) where
        F: FnOnce(PathBuf) -> anyhow::Result<String> + Send + 'static,
    {
        if self.is_busy {
            self.show_feedback(
                StatusBannerKind::Info,
                crate::i18n::s().repo_git_busy,
                cx,
            );
            return;
        }
        let label = label.into();
        self.pending_jump_to_head = jump_to_head;
        self.is_busy = true;
        self.show_feedback(StatusBannerKind::Info, crate::i18n::fmt1(crate::i18n::s().repo_action_running_fmt, &label), cx);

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
                            crate::i18n::fmt1(crate::i18n::s().repo_action_done_fmt, &label)
                        } else {
                            crate::i18n::fmt2(crate::i18n::s().repo_action_done_brief_fmt, &label, brief)
                        };
                        state.show_feedback(StatusBannerKind::Success, msg, cx);
                        if let Some(cb) = on_success {
                            cb(state, cx);
                        }
                        state.reload(cx);
                    }
                    Err(err) => {
                        state.pending_jump_to_head = false;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt2(crate::i18n::s().repo_action_failed_fmt, &label, err),
                            cx,
                        );
                        // 失败命令也可能已部分修改索引/工作区，或进入拣选/回滚/合并冲突暂停态；
                        // 文件监听在忙碌期间会消费脏标记，因此这里必须主动刷新。
                        state.reload(cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn run_fetch(&mut self, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_fetch, cx, |p| cli::fetch(&p));
    }

    pub fn run_fetch_with_options(
        &mut self,
        remote: Option<String>,
        fetch_all: bool,
        cx: &mut Context<Self>,
    ) {
        let label = if fetch_all {
            crate::i18n::s().repo_act_fetch_all.to_string()
        } else if let Some(ref r) = remote {
            crate::i18n::fmt1(crate::i18n::s().repo_act_fetch_remote_fmt, r)
        } else {
            crate::i18n::s().repo_act_fetch.to_string()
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
            crate::i18n::fmt2(crate::i18n::s().repo_act_pull_rebase_fmt, &remote, &remote_branch)
        } else {
            crate::i18n::fmt2(crate::i18n::s().repo_act_pull_fmt, &remote, &remote_branch)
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
        let label = crate::i18n::fmt3(crate::i18n::s().repo_act_push_fmt, &local_branch, &remote, &remote_branch);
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
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_fast_forward_fmt, &target_ref);
        self.run_git_action(label, cx, move |p| cli::fast_forward(&p, &target_ref));
    }

    pub fn run_stage_file(&mut self, file: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_stage_file_fmt, &file);
        self.run_git_action(label, cx, move |p| cli::stage_file(&p, &file));
    }

    pub fn run_stage_paths(&mut self, paths: Vec<String>, label: String, cx: &mut Context<Self>) {
        self.run_git_action(label, cx, move |p| cli::stage_paths(&p, &paths));
    }

    pub fn run_stage_all(&mut self, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_stage_all, cx, |p| cli::stage_all(&p));
    }

    pub fn run_unstage_file(&mut self, file: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_unstage_file_fmt, &file);
        self.run_git_action(label, cx, move |p| cli::unstage_file(&p, &file));
    }

    pub fn run_unstage_paths(&mut self, paths: Vec<String>, label: String, cx: &mut Context<Self>) {
        self.run_git_action(label, cx, move |p| cli::unstage_paths(&p, &paths));
    }

    pub fn run_unstage_all(&mut self, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_unstage_all, cx, |p| cli::unstage_all(&p));
    }

    pub fn run_discard_file(&mut self, file: String, is_untracked: bool, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_discard_file_fmt, &file);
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
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_ignore_fmt, &pattern);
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
                        crate::i18n::fmt1(crate::i18n::s().repo_ok_copied_file_content_fmt, &file_path),
                        cx,
                    );
                }
                Err(err) => {
                    state.show_feedback(StatusBannerKind::Error, crate::i18n::fmt1(crate::i18n::s().repo_err_copy_content_fmt, err), cx);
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
                return Err(anyhow::anyhow!("{}", crate::i18n::fmt2(crate::i18n::s().repo_err_write_tmp_file_fmt, tmp_path.display(), e)));
            }
            if let Err(e) = std::fs::rename(&tmp_path, &dest_bg) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(anyhow::anyhow!("{}", crate::i18n::fmt2(crate::i18n::s().repo_err_save_dest_file_fmt, dest_bg.display(), e)));
            }
            Ok::<_, anyhow::Error>(())
        });
        cx.spawn(async move |this, cx| {
            let res = bg.await;
            let _ = this.update(cx, |state, cx| match res {
                Ok(()) => {
                    state.show_feedback(
                        StatusBannerKind::Success,
                        crate::i18n::fmt1(crate::i18n::s().repo_ok_saved_as_fmt, dest_path.display()),
                        cx,
                    );
                }
                Err(err) => {
                    state.show_feedback(StatusBannerKind::Error, crate::i18n::fmt1(crate::i18n::s().repo_err_save_as_fmt, err), cx);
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
            (true, true) => crate::i18n::s().repo_act_amend_and_push,
            (true, false) => crate::i18n::s().repo_act_amend,
            (false, true) => crate::i18n::s().repo_act_commit_and_push,
            (false, false) => crate::i18n::s().repo_act_commit,
        };
        self.is_busy = true;
        self.show_feedback(StatusBannerKind::Info, crate::i18n::fmt1(crate::i18n::s().repo_action_running_fmt, label), cx);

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
                        Ok(crate::i18n::fmt1(crate::i18n::s().repo_ok_commit_skip_push_fmt, commit_out))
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
                            crate::i18n::fmt1(crate::i18n::s().repo_action_done_fmt, label)
                        } else {
                            crate::i18n::fmt2(crate::i18n::s().repo_action_done_brief_fmt, label, brief)
                        };
                        state.show_feedback(StatusBannerKind::Success, msg, cx);
                        state.reload(cx);
                    }
                    Err(err) => {
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt2(crate::i18n::s().repo_action_failed_fmt, label, err),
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
            self.load_commit_detail_internal(oid, cx);
        }
        if let Some((path, staged)) = self.selected_wt_file.clone() {
            self.load_working_tree_file_diff_internal(path, staged, false, cx);
        }
        if self.active_view == MainViewMode::Compare {
            if let Some(detail) = self.compare_detail.clone() {
                self.open_compare(
                    detail.base.oid.clone(),
                    detail.head.oid.clone(),
                    detail.base.label.clone(),
                    detail.head.label.clone(),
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
            MainViewMode::Changes => self.selected_wt_diff.as_deref(),
            MainViewMode::Stash => self
                .selected_stash_detail
                .as_ref()
                .and_then(|d| d.files.get(self.selected_stash_file_index)),
            MainViewMode::Compare => self
                .compare_detail
                .as_ref()
                .and_then(|d| d.files.get(self.selected_compare_file_index)),
            MainViewMode::FileInspector => self.selected_file_history_diff.as_deref(),
            MainViewMode::Reflog | MainViewMode::Insights => None,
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

    /// 将当前 Diff 滚动容器定位到 `diff_search_active_index` 对应的命中行（支持普通与大文件虚拟化双路径）
    pub fn scroll_to_active_diff_search_match(&self) {
        let Some(file) = self.active_diff_file() else {
            return;
        };
        if !self.diff_wrap_lines
            && crate::ui::diff_view::should_virtualize_diff(file)
            && let Some(row_idx) = crate::ui::diff_view::virtual_diff_search_hit_row(
                file,
                &self.diff_search_query,
                self.diff_search_active_index,
                self.diff_mode,
            )
        {
            self.diff_virtual_scroll_handle
                .scroll_to_item(row_idx, ScrollStrategy::Center);
            return;
        }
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
            crate::ui::diff_view::DIFF_VIRTUAL_ROW_HEIGHT,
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

    /// 当工作区状态、过滤词、树状/列表模式或目录折叠状态变化时重建本地更改目录树缓存，避免每帧重复建树
    pub fn rebuild_changes_tree_cache(&mut self) {
        let cache = crate::ui::changes_view::build_changes_tree_cache(
            &self.working_tree.conflicted,
            &self.working_tree.unstaged,
            &self.working_tree.staged,
            &self.changes_filter,
            self.changes_flat_mode,
            &self.collapsed_groups,
        );
        self.cached_wt_conflicted = Arc::new(cache.conflicted);
        self.cached_wt_unstaged_rows = Arc::new(cache.unstaged_rows);
        self.cached_wt_staged_rows = Arc::new(cache.staged_rows);
        self.cached_wt_visible_order = Arc::new(cache.visible_order);
        self.cached_wt_unstaged_stats = cache.unstaged_stats;
        self.cached_wt_staged_stats = cache.staged_stats;
    }

    pub fn toggle_changes_flat_mode(&mut self, cx: &mut Context<Self>) {
        self.changes_flat_mode = !self.changes_flat_mode;
        self.rebuild_changes_tree_cache();
        cx.notify();
    }

    pub fn set_changes_filter(&mut self, query: String, cx: &mut Context<Self>) {
        self.changes_filter = query;
        self.rebuild_changes_tree_cache();
        cx.notify();
    }

    /// 获取与当前渲染顺序严格一致的可见本地更改文件列表（直接复用目录树缓存）
    fn filtered_wt_file_list(&self) -> Vec<(String, bool)> {
        (*self.cached_wt_visible_order).clone()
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
        if self.is_busy {
            return;
        }
        if !self.selected_wt_files.is_empty() {
            let (unstaged_items, staged_paths, _) = self.selected_wt_items_grouped();
            if let Some((do_stage, paths)) = plan_multi_space_stage(&unstaged_items, &staged_paths) {
                let count = paths.len();
                if do_stage {
                    self.run_stage_paths(paths, crate::i18n::fmt1(crate::i18n::s().repo_act_stage_n_files_fmt, count), cx);
                } else {
                    self.run_unstage_paths(paths, crate::i18n::fmt1(crate::i18n::s().repo_act_unstage_n_files_fmt, count), cx);
                }
            }
            return;
        }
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
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_checkout_branch_fmt, &branch);
        self.run_git_action_jump(label, cx, move |p| cli::checkout_branch(&p, &branch, is_remote));
    }

    /// 先自动储藏工作区更改（含未跟踪文件），再检出目标分支；检出失败时自动尝试回滚储藏并明确告知状态
    pub fn run_stash_and_checkout_branch(
        &mut self,
        branch: String,
        is_remote: bool,
        cx: &mut Context<Self>,
    ) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_stash_checkout_branch_fmt, &branch);
        let stash_msg = crate::i18n::fmt1(crate::i18n::s().repo_auto_stash_branch_msg_fmt, &branch);
        let target_label = crate::i18n::fmt1(crate::i18n::s().repo_target_branch_fmt, &branch);
        self.run_git_action_jump(label, cx, move |p| {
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
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_create_branch_fmt, &name);
        self.run_git_action_jump(label, cx, move |p| {
            cli::create_branch(&p, &name, start_point.as_deref())
        });
    }

    pub fn run_delete_branch(&mut self, name: String, force: bool, cx: &mut Context<Self>) {
        if force {
            let label = crate::i18n::fmt1(crate::i18n::s().repo_act_force_delete_branch_fmt, &name);
            self.run_git_action(label, cx, move |p| cli::delete_branch(&p, &name, true));
            return;
        }
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_delete_branch_fmt, &name);
        self.is_busy = true;
        self.show_feedback(StatusBannerKind::Info, crate::i18n::fmt1(crate::i18n::s().repo_action_running_fmt, &label), cx);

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
                            crate::i18n::fmt1(crate::i18n::s().repo_action_done_fmt, &label)
                        } else {
                            crate::i18n::fmt2(crate::i18n::s().repo_action_done_brief_fmt, &label, brief)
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
                                crate::i18n::fmt2(crate::i18n::s().repo_action_failed_fmt, &label, err_str),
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
        let label = crate::i18n::fmt2(crate::i18n::s().repo_act_delete_remote_branch_fmt, &remote, &branch);
        self.run_git_action(label, cx, move |p| {
            cli::delete_remote_branch(&p, &remote, &branch)
        });
    }

    pub fn run_rename_branch(&mut self, old_name: String, new_name: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt2(crate::i18n::s().repo_act_rename_branch_fmt, &old_name, &new_name);
        self.run_git_action(label, cx, move |p| cli::rename_branch(&p, &old_name, &new_name));
    }

    pub fn run_merge_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_merge_branch_fmt, &branch);
        self.run_git_action(label, cx, move |p| cli::merge_branch(&p, &branch));
    }

    pub fn run_rebase_branch(&mut self, onto: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_rebase_onto_fmt, &onto);
        self.run_git_action(label, cx, move |p| cli::rebase_branch(&p, &onto));
    }

    pub fn run_interactive_rebase(
        &mut self,
        onto: Option<String>,
        onto_label: String,
        entries: Vec<cli::RebaseTodoEntry>,
        cx: &mut Context<Self>,
    ) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_interactive_rebase_fmt, &onto_label);
        self.run_git_action_jump(label, cx, move |p| {
            cli::interactive_rebase(&p, onto.as_deref(), &entries)
        });
    }

    pub fn run_rebase_continue(&mut self, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_rebase_continue, cx, |p| cli::rebase_continue(&p));
    }

    pub fn run_rebase_skip(&mut self, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_rebase_skip, cx, |p| cli::rebase_skip(&p));
    }

    pub fn run_rebase_abort(&mut self, cx: &mut Context<Self>) {
        self.run_git_action_jump(crate::i18n::s().repo_act_rebase_abort, cx, |p| cli::rebase_abort(&p));
    }

    pub fn run_merge_continue(&mut self, cx: &mut Context<Self>) {
        self.run_git_action_jump(crate::i18n::s().repo_act_merge_continue, cx, |p| cli::merge_continue(&p));
    }

    pub fn run_merge_abort(&mut self, cx: &mut Context<Self>) {
        self.run_git_action_jump(crate::i18n::s().repo_act_merge_abort, cx, |p| cli::merge_abort(&p));
    }

    pub fn run_cherry_pick_continue(&mut self, cx: &mut Context<Self>) {
        self.run_git_action_jump(crate::i18n::s().repo_act_cherry_pick_continue, cx, |p| {
            cli::cherry_pick_continue(&p)
        });
    }

    pub fn run_cherry_pick_abort(&mut self, cx: &mut Context<Self>) {
        self.run_git_action_jump(crate::i18n::s().repo_act_cherry_pick_abort, cx, |p| {
            cli::cherry_pick_abort(&p)
        });
    }

    pub fn run_revert_continue(&mut self, cx: &mut Context<Self>) {
        self.run_git_action_jump(crate::i18n::s().repo_act_revert_continue, cx, |p| {
            cli::revert_continue(&p)
        });
    }

    pub fn run_revert_abort(&mut self, cx: &mut Context<Self>) {
        self.run_git_action_jump(crate::i18n::s().repo_act_revert_abort, cx, |p| cli::revert_abort(&p));
    }

    pub fn run_resolve_conflict_ours(&mut self, path: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_resolve_ours_fmt, &path);
        self.run_git_action(label, cx, move |p| cli::resolve_conflict_ours(&p, &path));
    }

    pub fn run_resolve_conflict_theirs(&mut self, path: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_resolve_theirs_fmt, &path);
        self.run_git_action(label, cx, move |p| cli::resolve_conflict_theirs(&p, &path));
    }

    pub fn run_resolve_conflict_delete(&mut self, path: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_delete_conflict_fmt, &path);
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
            crate::i18n::fmt1(crate::i18n::s().repo_act_save_resolve_merge_fmt, &path)
        } else {
            crate::i18n::fmt1(crate::i18n::s().repo_act_save_merge_fmt, &path)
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
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_create_tag_fmt, &tag_name);
        self.run_git_action(label, cx, move |p| {
            cli::create_tag(&p, &tag_name, target.as_deref())
        });
    }

    pub fn run_delete_tag(&mut self, tag_name: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_delete_tag_fmt, &tag_name);
        self.run_git_action(label, cx, move |p| cli::delete_tag(&p, &tag_name));
    }

    pub fn run_push_tag(&mut self, remote: String, tag_name: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt2(crate::i18n::s().repo_act_push_tag_fmt, &tag_name, &remote);
        self.run_git_action(label, cx, move |p| cli::push_tag(&p, &remote, &tag_name));
    }

    pub fn run_add_remote(&mut self, name: String, url: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_add_remote_fmt, &name);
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
            crate::i18n::fmt1(crate::i18n::s().repo_act_edit_remote_fmt, &new_name)
        } else {
            crate::i18n::fmt2(crate::i18n::s().repo_act_rename_edit_remote_fmt, &old_name, &new_name)
        };
        self.run_git_action(label, cx, move |p| {
            cli::update_remote(&p, &old_name, &new_name, &new_url)
        });
    }

    pub fn run_delete_remote(&mut self, name: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_delete_remote_fmt, &name);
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
        let short: String = oid.chars().take(7).collect();
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_checkout_commit_fmt, &short);
        self.run_git_action_jump(label, cx, move |p| cli::checkout_commit(&p, &oid));
    }

    /// 先自动储藏工作区更改（含未跟踪文件），再检出目标提交；检出失败时自动尝试回滚储藏并明确告知状态
    pub fn run_stash_and_checkout_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        let short: String = oid.chars().take(7).collect();
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_stash_checkout_commit_fmt, &short);
        let stash_msg = crate::i18n::fmt1(crate::i18n::s().repo_auto_stash_commit_msg_fmt, &short);
        let target_label = crate::i18n::fmt1(crate::i18n::s().repo_target_commit_fmt, &short);
        self.run_git_action_jump(label, cx, move |p| {
            stash_then_checkout(&p, &stash_msg, &target_label, |repo| {
                cli::checkout_commit(repo, &oid)
            })
        });
    }

    pub fn run_cherry_pick(&mut self, oid: String, cx: &mut Context<Self>) {
        let short: String = oid.chars().take(7).collect();
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_cherry_pick_fmt, &short);
        self.run_git_action(label, cx, move |p| cli::cherry_pick(&p, &oid));
    }

    /// 批量 Cherry-pick 多个提交（传入的 `oids` 为从旧到新顺序）
    pub fn run_cherry_pick_commits(&mut self, oids: Vec<String>, cx: &mut Context<Self>) {
        let count = oids.len();
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_batch_cherry_pick_fmt, count);
        self.run_git_action(label, cx, move |p| cli::cherry_pick_commits(&p, &oids));
    }

    pub fn run_revert_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        let short: String = oid.chars().take(7).collect();
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_revert_fmt, &short);
        self.run_git_action(label, cx, move |p| cli::revert_commit(&p, &oid));
    }

    /// 批量撤销多个提交（传入的 `oids` 为从新到旧顺序）
    pub fn run_revert_commits(&mut self, oids: Vec<String>, cx: &mut Context<Self>) {
        let count = oids.len();
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_batch_revert_fmt, count);
        self.run_git_action(label, cx, move |p| cli::revert_commits(&p, &oids));
    }

    /// 移除指定工作树
    pub fn run_worktree_remove(
        &mut self,
        worktree_path: String,
        name: String,
        force: bool,
        app_state: WeakEntity<AppState>,
        cx: &mut Context<Self>,
    ) {
        let label = if force {
            crate::i18n::fmt1(crate::i18n::s().repo_act_force_remove_wt_fmt, &name)
        } else {
            crate::i18n::fmt1(crate::i18n::s().repo_act_remove_wt_fmt, &name)
        };
        let removed_path = worktree_path.clone();
        self.run_git_action_with_success(
            label,
            cx,
            move |p| cli::worktree_remove(&p, &worktree_path, force),
            move |_state, cx| {
                if let Some(app) = app_state.upgrade() {
                    app.update(cx, |a, cx| a.close_worktree_repo_tabs(&removed_path, cx));
                }
            },
        );
    }

    /// 锁定指定工作树
    pub fn run_worktree_lock(
        &mut self,
        worktree_path: String,
        name: String,
        reason: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_lock_wt_fmt, &name);
        self.run_git_action(label, cx, move |p| {
            cli::worktree_lock(&p, &worktree_path, reason.as_deref())
        });
    }

    /// 解锁指定工作树
    pub fn run_worktree_unlock(
        &mut self,
        worktree_path: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_unlock_wt_fmt, &name);
        self.run_git_action(label, cx, move |p| cli::worktree_unlock(&p, &worktree_path));
    }

    /// 清理已失效的工作树元数据（git worktree prune）
    pub fn run_worktree_prune(&mut self, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_prune_wt, cx, |p| cli::worktree_prune(&p));
    }

    pub fn run_reset_to_commit(&mut self, oid: String, mode: &'static str, cx: &mut Context<Self>) {
        let short: String = oid.chars().take(7).collect();
        let label = crate::i18n::fmt2(crate::i18n::s().repo_act_reset_fmt, &short, mode);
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
            self.pending_sync_search_filters = Some(self.current_search_filter_inputs());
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
            } else if view == MainViewMode::Insights {
                self.ensure_insights_loaded(false, cx);
            }
            cx.notify();
        }
    }

    pub fn set_detail_tab(&mut self, tab: DetailTab, cx: &mut Context<Self>) {
        if self.detail_tab != tab {
            self.detail_tab = tab;
            if tab == DetailTab::FileTree {
                self.ensure_commit_tree_loaded(cx);
            } else if tab == DetailTab::Changes {
                self.ensure_selected_commit_file_loaded(cx);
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
        self.selected_tree_preview_lines = Arc::new(Vec::new());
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
                            crate::i18n::fmt1(crate::i18n::s().repo_err_load_commit_tree_fmt, err),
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
                            crate::i18n::fmt1(crate::i18n::s().repo_err_load_dir_fmt, err),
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
        if self.selected_tree_file.as_deref() != Some(file_path.as_str()) {
            self.tree_preview_scroll_handle
                .scroll_to_item(0, ScrollStrategy::Top);
        }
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
                    Ok(preview) => {
                        let lines: Vec<String> = preview
                            .content
                            .as_deref()
                            .unwrap_or("")
                            .lines()
                            .take(20_000)
                            .map(ToOwned::to_owned)
                            .collect();
                        state.selected_tree_preview_lines = Arc::new(lines);
                        state.selected_tree_preview = Some(Arc::new(preview));
                    }
                    Err(err) => {
                        state.selected_tree_preview = None;
                        state.selected_tree_preview_lines = Arc::new(Vec::new());
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt1(crate::i18n::s().repo_err_read_file_content_fmt, err),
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

    pub fn set_hovered_diff_hunk(
        &mut self,
        hunk_idx: usize,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let next = next_hovered_diff_hunk(self.hovered_diff_hunk, hunk_idx, hovered);
        if self.hovered_diff_hunk != next {
            self.hovered_diff_hunk = next;
            cx.notify();
        }
    }

    pub fn clear_hovered_diff_hunk(&mut self, cx: &mut Context<Self>) {
        if self.hovered_diff_hunk.is_some() {
            self.hovered_diff_hunk = None;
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
                self.hovered_diff_hunk = None;
                self.run_git_action(crate::i18n::fmt1(crate::i18n::s().repo_act_stage_hunk_fmt, hunk_idx + 1), cx, move |p| {
                    cli::apply_patch(&p, &patch, true, false)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, crate::i18n::fmt1(crate::i18n::s().repo_err_build_patch_fmt, err), cx),
        }
    }

    pub fn run_unstage_hunk(&mut self, hunk_idx: usize, cx: &mut Context<Self>) {
        let Some(diff) = self.selected_wt_diff.clone() else {
            return;
        };
        match build_hunk_patch(&diff, hunk_idx, PatchMode::Reverse) {
            Ok(patch) => {
                self.selected_diff_lines.clear();
                self.hovered_diff_hunk = None;
                self.run_git_action(crate::i18n::fmt1(crate::i18n::s().repo_act_unstage_hunk_fmt, hunk_idx + 1), cx, move |p| {
                    cli::apply_patch(&p, &patch, true, true)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, crate::i18n::fmt1(crate::i18n::s().repo_err_build_patch_fmt, err), cx),
        }
    }

    pub fn run_discard_hunk(&mut self, hunk_idx: usize, cx: &mut Context<Self>) {
        let Some(diff) = self.selected_wt_diff.clone() else {
            return;
        };
        match build_hunk_patch(&diff, hunk_idx, PatchMode::Reverse) {
            Ok(patch) => {
                self.selected_diff_lines.clear();
                self.hovered_diff_hunk = None;
                self.run_git_action(crate::i18n::fmt1(crate::i18n::s().repo_act_discard_hunk_fmt, hunk_idx + 1), cx, move |p| {
                    cli::apply_patch(&p, &patch, false, true)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, crate::i18n::fmt1(crate::i18n::s().repo_err_build_patch_fmt, err), cx),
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
                self.hovered_diff_hunk = None;
                self.run_git_action(crate::i18n::fmt1(crate::i18n::s().repo_act_stage_lines_fmt, count), cx, move |p| {
                    cli::apply_patch(&p, &patch, true, false)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, crate::i18n::fmt1(crate::i18n::s().repo_err_build_patch_fmt, err), cx),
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
                self.hovered_diff_hunk = None;
                self.run_git_action(crate::i18n::fmt1(crate::i18n::s().repo_act_unstage_lines_fmt, count), cx, move |p| {
                    cli::apply_patch(&p, &patch, true, true)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, crate::i18n::fmt1(crate::i18n::s().repo_err_build_patch_fmt, err), cx),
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
                self.hovered_diff_hunk = None;
                self.run_git_action(crate::i18n::fmt1(crate::i18n::s().repo_act_discard_lines_fmt, count), cx, move |p| {
                    cli::apply_patch(&p, &patch, false, true)
                });
            }
            Err(err) => self.show_feedback(StatusBannerKind::Error, crate::i18n::fmt1(crate::i18n::s().repo_err_build_patch_fmt, err), cx),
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
                        state.selected_stash_detail = Some(Arc::new(detail));
                        state.selected_stash_file_index = 0;
                    }
                    Err(err) => {
                        state.selected_stash_detail = None;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt1(crate::i18n::s().repo_err_load_stash_detail_fmt, err),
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
            self.reset_diff_virtual_scroll();
            cx.notify();
        }
    }

    pub fn run_stash_save(
        &mut self,
        message: Option<String>,
        include_untracked: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_git_action(crate::i18n::s().repo_act_create_stash, cx, move |p| {
            cli::stash_save(&p, message.as_deref(), include_untracked)
        });
    }

    pub fn run_stash_apply(&mut self, index: usize, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_apply_stash_fmt, index);
        self.run_git_action(label, cx, move |p| cli::stash_apply(&p, index));
    }

    pub fn run_stash_pop(&mut self, index: usize, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_pop_stash_fmt, index);
        self.run_git_action(label, cx, move |p| cli::stash_pop(&p, index));
    }

    pub fn run_stash_drop(&mut self, index: usize, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_drop_stash_fmt, index);
        self.run_git_action(label, cx, move |p| cli::stash_drop(&p, index));
    }

    pub fn run_stash_clear(&mut self, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_clear_stashes, cx, |p| cli::stash_clear(&p));
    }

    pub fn run_stash_rename(
        &mut self,
        index: usize,
        new_message: String,
        cx: &mut Context<Self>,
    ) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_rename_stash_fmt, index);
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
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_export_stash_patch_fmt, index);
        self.run_git_action(label, cx, move |p| {
            let patch = cli::stash_show_patch(&p, index)?;
            std::fs::write(&dest_path, patch).map_err(|e| {
                anyhow::anyhow!("{}", crate::i18n::fmt2(crate::i18n::s().repo_err_write_patch_file_fmt, dest_path.display(), e))
            })?;
            Ok(crate::i18n::fmt1(crate::i18n::s().repo_ok_saved_to_fmt, dest_path.display()))
        });
    }

    // ================= Submodules 管理 =================

    pub fn run_submodule_update_all(&mut self, recursive: bool, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_submod_init_update, cx, move |p| {
            cli::submodule_update_all(&p, recursive)
        });
    }

    pub fn run_submodule_update_one(&mut self, path: String, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_submod_update_one_fmt, &path);
        self.run_git_action(label, cx, move |p| cli::submodule_update_one(&p, &path));
    }

    pub fn run_submodule_sync(&mut self, cx: &mut Context<Self>) {
        self.run_git_action(crate::i18n::s().repo_act_submod_sync, cx, |p| cli::submodule_sync(&p));
    }

    pub fn run_submodule_add(&mut self, url: String, path: Option<String>, cx: &mut Context<Self>) {
        let label = crate::i18n::fmt1(crate::i18n::s().repo_act_submod_add_fmt, &url);
        self.run_git_action(label, cx, move |p| {
            cli::submodule_add(&p, &url, path.as_deref())
        });
    }

    pub fn open_file_diff(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected_file_index = index;
        self.detail_tab = DetailTab::Changes;
        self.reset_diff_virtual_scroll();
        self.ensure_selected_commit_file_loaded(cx);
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
            self.reset_diff_virtual_scroll();
        }
        self.ensure_selected_commit_file_loaded(cx);
        cx.notify();
    }

    /// 切换被查看的 Diff 文件时，将虚拟列表的纵向位置与横向偏移一并归零，并清除旧文件的悬停块索引
    fn reset_diff_virtual_scroll(&mut self) {
        self.hovered_diff_hunk = None;
        self.diff_virtual_scroll_handle
            .scroll_to_item(0, ScrollStrategy::Top);
        self.diff_horizontal_scroll_handle
            .set_offset(point(px(0.0), px(0.0)));
    }

    /// 若当前选中的提交文件属于超大提交的懒加载占位项，则按需异步加载该单文件的 Diff Hunk
    pub fn ensure_selected_commit_file_loaded(&mut self, cx: &mut Context<Self>) {
        let idx = self.selected_file_index;
        let Some(detail) = self.selected_diff.as_ref() else {
            self.is_loading_selected_file_diff = false;
            self.pending_selected_file_diff = None;
            return;
        };
        let Some(file) = detail.files.get(idx) else {
            self.is_loading_selected_file_diff = false;
            self.pending_selected_file_diff = None;
            return;
        };
        if file.hunks_loaded {
            self._selected_file_diff_task = None;
            self.is_loading_selected_file_diff = false;
            self.pending_selected_file_diff = None;
            return;
        }
        let key = (detail.oid.clone(), idx, file.path.clone());
        if self.is_loading_selected_file_diff
            && self.pending_selected_file_diff.as_ref() == Some(&key)
        {
            return;
        }
        let oid = key.0.clone();
        let file_path = key.2.clone();
        let repo_path = self.repo_path.clone();
        let diff_opts = self.diff_options;
        self.is_loading_selected_file_diff = true;
        self.pending_selected_file_diff = Some(key.clone());
        let bg = cx.background_executor().clone();
        self._selected_file_diff_task = Some(cx.spawn(async move |this, cx| {
            let target_oid = oid.clone();
            let target_path = file_path.clone();
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_commit_single_file_diff(&target_oid, &target_path, diff_opts)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                let still_pending = state.pending_selected_file_diff.as_ref() == Some(&key);
                if still_pending {
                    state.is_loading_selected_file_diff = false;
                    state.pending_selected_file_diff = None;
                }
                match result {
                    Ok(Some(loaded_file)) => {
                        if let Some(detail_arc) = state.selected_diff.as_mut()
                            && detail_arc.oid == oid
                            && let Some(slot) = Arc::make_mut(detail_arc).files.get_mut(idx)
                            && slot.path == file_path
                        {
                            *slot = loaded_file;
                        }
                    }
                    Ok(None) => {
                        if let Some(detail_arc) = state.selected_diff.as_mut()
                            && detail_arc.oid == oid
                            && let Some(slot) = Arc::make_mut(detail_arc).files.get_mut(idx)
                            && slot.path == file_path
                        {
                            slot.hunks_loaded = true;
                        }
                    }
                    Err(err) => {
                        if still_pending {
                            state.show_feedback(
                                StatusBannerKind::Error,
                                crate::i18n::fmt1(crate::i18n::s().repo_err_load_file_diff_fmt, format!("{err:#}")),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            });
        }));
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
        self.rebuild_changes_tree_cache();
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
        let blame_view_changed = self.blame_view_path.as_deref() != Some(norm.as_str())
            || self.blame_view_rev != rev_oid;
        self.file_inspector_path = Some(norm.clone());
        self.file_inspector_rev = rev_oid.clone();
        self.file_inspector_mode = mode;
        self.active_view = MainViewMode::FileInspector;

        if !same_target {
            // 切换检查器目标时取消并复位在途任务与加载标志，避免旧回调提前返回后标志永久卡住
            self._file_history_task = None;
            self.is_loading_file_history = false;
            self._file_history_diff_task = None;
            self.is_loading_file_history_diff = false;
            self.file_history_entries.clear();
            self.selected_file_history_oid = None;
            self.selected_file_history_diff = None;
        }
        if !same_target || blame_view_changed {
            self._file_blame_task = None;
            self.is_loading_file_blame = false;
            self.blame_load_gen = self.blame_load_gen.wrapping_add(1);
            self.file_blame_lines = Arc::new(Vec::new());
            self.file_blame_ts_range = (0, 0);
            self.selected_blame_lineno = None;
            self.selected_blame_oid = None;
            self.blame_rev_stack.clear();
            self.blame_search_matches.clear();
            self.blame_search_active_index = 0;
            self.pending_blame_scroll_line = None;
        }
        self.blame_view_path = Some(norm.clone());
        self.blame_view_rev = rev_oid.clone();
        match mode {
            FileInspectorMode::History => {
                if !same_target || self.file_history_entries.is_empty() {
                    self.load_file_history_async(norm, cx);
                }
            }
            FileInspectorMode::Blame => {
                if self.file_blame_lines.is_empty() && !self.is_loading_file_blame {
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
                        let rev = self.blame_view_rev.clone();
                        let view_path = self.blame_view_path.clone().unwrap_or(path);
                        self.load_file_blame_async(view_path, rev, cx);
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
                            crate::i18n::fmt1(crate::i18n::s().repo_err_load_file_history_fmt, err),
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
        if self.selected_file_history_oid.as_deref() != Some(oid.as_str()) {
            self.reset_diff_virtual_scroll();
        }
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
                    Ok(diff) => state.selected_file_history_diff = diff.map(Arc::new),
                    Err(err) => {
                        state.selected_file_history_diff = None;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt1(crate::i18n::s().repo_err_load_file_changes_fmt, err),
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
        self.blame_load_gen = self.blame_load_gen.wrapping_add(1);
        let this_gen = self.blame_load_gen;
        self.is_loading_file_blame = true;
        let repo_path = self.repo_path.clone();
        let target_path = path.clone();
        let target_rev = rev_oid.clone();
        let ignore_ws = self.blame_ignore_whitespace;
        let bg = cx.background_executor().clone();
        self._file_blame_task = Some(cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move {
                    cli::blame_file_porcelain(
                        &repo_path,
                        &target_path,
                        target_rev.as_deref(),
                        ignore_ws,
                    )
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.blame_load_gen != this_gen
                    || state.blame_view_path.as_deref() != Some(path.as_str())
                    || state.blame_view_rev != rev_oid
                    || state.blame_ignore_whitespace != ignore_ws
                {
                    return;
                }
                state.is_loading_file_blame = false;
                match result {
                    Ok(lines) => {
                        state.file_blame_ts_range = compute_blame_ts_range(&lines);
                        state.file_blame_lines = Arc::new(lines);
                        state.recompute_blame_search_matches();
                        let pending_line = state.pending_blame_scroll_line.take();
                        if let Some(row_idx) = pending_line
                            .and_then(|line| blame_target_row_index(&state.file_blame_lines, line))
                        {
                            state.apply_blame_row_scroll(row_idx);
                        } else if pending_line.is_none()
                            && parse_blame_line_jump(&state.blame_search_query).is_none()
                            && let Some(&row_idx) = state
                                .blame_search_matches
                                .get(state.blame_search_active_index)
                        {
                            state.apply_blame_row_scroll(row_idx);
                        }
                    }
                    Err(err) => {
                        state.pending_blame_scroll_line = None;
                        state.file_blame_lines = Arc::new(Vec::new());
                        state.file_blame_ts_range = (0, 0);
                        state.blame_search_matches.clear();
                        state.blame_search_active_index = 0;
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt1(crate::i18n::s().repo_err_load_blame_fmt, err),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 选中某一行 Blame，用于同提交联动高亮及底部提交摘要预览
    pub fn select_blame_line(&mut self, lineno: usize, oid: String, cx: &mut Context<Self>) {
        self.selected_blame_lineno = Some(lineno);
        self.selected_blame_oid = Some(oid);
        cx.notify();
    }

    fn select_blame_row_index(&mut self, row_idx: usize) {
        if let Some(bl) = self.file_blame_lines.get(row_idx) {
            self.selected_blame_lineno = Some(bl.lineno);
            self.selected_blame_oid = Some(bl.oid.clone());
        }
    }

    fn apply_blame_row_scroll(&mut self, row_idx: usize) {
        self.select_blame_row_index(row_idx);
        self.blame_scroll_handle
            .scroll_to_item(row_idx, ScrollStrategy::Center);
    }

    /// 穿透到指定提交的父提交继续逐行追溯（支持跨重命名原路径并压入历史栈）
    ///
    /// `return_lineno` 为当前层返回时需恢复的行号；`target_lineno` 为父提交版本中的目标锚点行号。
    pub fn blame_previous_commit(
        &mut self,
        prev_oid: String,
        prev_path: Option<String>,
        return_lineno: usize,
        target_lineno: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(cur_path) = self
            .blame_view_path
            .clone()
            .or_else(|| self.file_inspector_path.clone())
        else {
            return;
        };
        let cur_rev = self
            .blame_view_rev
            .clone()
            .or_else(|| self.file_inspector_rev.clone());
        let (next_path, next_rev, pending_line) = push_blame_penetration(
            &mut self.blame_rev_stack,
            &cur_path,
            cur_rev.as_deref(),
            &prev_oid,
            prev_path,
            return_lineno,
            target_lineno,
        );
        self.blame_view_path = Some(next_path.clone());
        self.blame_view_rev = next_rev.clone();
        self.file_inspector_mode = FileInspectorMode::Blame;
        self.selected_blame_lineno = None;
        self.selected_blame_oid = None;
        self.blame_search_matches.clear();
        self.blame_search_active_index = 0;
        self.pending_blame_scroll_line = pending_line;
        self.load_file_blame_async(next_path, next_rev, cx);
        cx.notify();
    }

    /// 返回上一层 Blame 穿透版本
    pub fn blame_navigate_back(&mut self, cx: &mut Context<Self>) {
        let Some((prev_path, prev_rev, anchor_lineno)) = self.blame_rev_stack.pop() else {
            return;
        };
        self.blame_view_path = Some(prev_path.clone());
        self.blame_view_rev = prev_rev.clone();
        self.file_inspector_mode = FileInspectorMode::Blame;
        self.selected_blame_lineno = None;
        self.selected_blame_oid = None;
        self.blame_search_matches.clear();
        self.blame_search_active_index = 0;
        self.pending_blame_scroll_line = anchor_lineno;
        self.load_file_blame_async(prev_path, prev_rev, cx);
        cx.notify();
    }

    /// 切换是否忽略空白变更（`git blame -w`）并重新计算 Blame
    pub fn toggle_blame_ignore_whitespace(&mut self, cx: &mut Context<Self>) {
        self.blame_ignore_whitespace = !self.blame_ignore_whitespace;
        if let Some(path) = self.blame_view_path.clone() {
            let rev = self.blame_view_rev.clone();
            self.pending_blame_scroll_line = self.selected_blame_lineno;
            self.load_file_blame_async(path, rev, cx);
        }
        cx.notify();
    }

    /// 更新 Blame 页内搜索关键词（普通关键词即时匹配；`:行号` / `#行号` 在回车时跳转）
    pub fn set_blame_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.blame_search_query = query;
        if parse_blame_line_jump(&self.blame_search_query).is_some() {
            // 仅记录指令，回车时再跳转，避免输入 `:120` 过程中连续跳到第 1、12 行
            self.blame_search_matches.clear();
            self.blame_search_active_index = 0;
        } else {
            self.recompute_blame_search_matches();
            self.blame_search_active_index = 0;
            if let Some(&first_row) = self.blame_search_matches.first() {
                self.apply_blame_row_scroll(first_row);
            }
        }
        cx.notify();
    }

    /// 在 Blame 搜索命中项间前后跳转；若当前为 `:行号` / `#行号` 指令则跳转到指定行
    pub fn step_blame_search_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(lineno) = parse_blame_line_jump(&self.blame_search_query) {
            if let Some(row_idx) = blame_target_row_index(&self.file_blame_lines, lineno) {
                self.apply_blame_row_scroll(row_idx);
                cx.notify();
            } else {
                // 数据尚未加载完成时挂起跳转，待加载完成后执行
                self.pending_blame_scroll_line = Some(lineno);
            }
            return;
        }
        let total = self.blame_search_matches.len();
        if total == 0 {
            return;
        }
        if forward {
            self.blame_search_active_index = (self.blame_search_active_index + 1) % total;
        } else {
            self.blame_search_active_index = (self.blame_search_active_index + total - 1) % total;
        }
        if let Some(&row_idx) = self.blame_search_matches.get(self.blame_search_active_index) {
            self.apply_blame_row_scroll(row_idx);
        }
        cx.notify();
    }

    fn recompute_blame_search_matches(&mut self) {
        self.blame_search_matches = compute_blame_search_matches(
            self.file_blame_lines.as_slice(),
            &self.blame_search_query,
        );
        if self.blame_search_active_index >= self.blame_search_matches.len() {
            self.blame_search_active_index = 0;
        }
    }

    // =========================================================================
    // 第二阶段 2B：双提交 / 双分支差异对比
    // =========================================================================

    pub fn pin_compare_base(&mut self, target: CompareTarget, cx: &mut Context<Self>) {
        let label = target.label.clone();
        self.compare_pin = Some(target);
        self.show_feedback(
            StatusBannerKind::Info,
            crate::i18n::fmt1(crate::i18n::s().repo_compare_base_set_fmt, &label),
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
        self.is_loading_compare_file_diff = false;
        self._compare_file_diff_task = None;
        self.pending_compare_file_diff = None;
        self.selected_compare_file_index = 0;
        self.reset_diff_virtual_scroll();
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
                        state._compare_file_diff_task = None;
                        state.pending_compare_file_diff = None;
                        state.is_loading_compare_file_diff = false;
                        state.selected_compare_file_index = 0;
                        state.compare_detail = Some(Arc::new(detail));
                        if state.active_view == MainViewMode::Compare {
                            state.ensure_selected_compare_file_loaded(cx);
                        }
                    }
                    Err(err) => {
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt1(crate::i18n::s().repo_err_compare_fmt, err),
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
                detail.head.oid.clone(),
                detail.base.oid.clone(),
                detail.head.label.clone(),
                detail.base.label.clone(),
                cx,
            );
        }
    }

    pub fn select_compare_file(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.selected_compare_file_index != idx {
            self.reset_diff_virtual_scroll();
        }
        self.selected_compare_file_index = idx;
        self.ensure_selected_compare_file_loaded(cx);
        cx.notify();
    }

    /// 若双提交对比中当前选中的文件为懒加载占位项，则按需异步加载单文件 Hunk
    pub fn ensure_selected_compare_file_loaded(&mut self, cx: &mut Context<Self>) {
        let idx = self.selected_compare_file_index;
        let Some(detail) = self.compare_detail.as_ref() else {
            self.is_loading_compare_file_diff = false;
            self.pending_compare_file_diff = None;
            return;
        };
        let Some(file) = detail.files.get(idx) else {
            self.is_loading_compare_file_diff = false;
            self.pending_compare_file_diff = None;
            return;
        };
        if file.hunks_loaded {
            self._compare_file_diff_task = None;
            self.is_loading_compare_file_diff = false;
            self.pending_compare_file_diff = None;
            return;
        }
        let key = (
            detail.base.oid.clone(),
            detail.head.oid.clone(),
            idx,
            file.path.clone(),
        );
        if self.is_loading_compare_file_diff
            && self.pending_compare_file_diff.as_ref() == Some(&key)
        {
            return;
        }
        let base_oid = key.0.clone();
        let head_oid = key.1.clone();
        let file_path = key.3.clone();
        let repo_path = self.repo_path.clone();
        let diff_opts = self.diff_options;
        self.is_loading_compare_file_diff = true;
        self.pending_compare_file_diff = Some(key.clone());
        let bg = cx.background_executor().clone();
        self._compare_file_diff_task = Some(cx.spawn(async move |this, cx| {
            let b_oid = base_oid.clone();
            let h_oid = head_oid.clone();
            let t_path = file_path.clone();
            let result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_compare_single_file_diff(&b_oid, &h_oid, &t_path, diff_opts)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                let still_pending = state.pending_compare_file_diff.as_ref() == Some(&key);
                if still_pending {
                    state.is_loading_compare_file_diff = false;
                    state.pending_compare_file_diff = None;
                }
                match result {
                    Ok(Some(loaded_file)) => {
                        if let Some(detail_arc) = state.compare_detail.as_mut()
                            && detail_arc.base.oid == base_oid
                            && detail_arc.head.oid == head_oid
                            && let Some(slot) = Arc::make_mut(detail_arc).files.get_mut(idx)
                            && slot.path == file_path
                        {
                            *slot = loaded_file;
                        }
                    }
                    Ok(None) => {
                        if let Some(detail_arc) = state.compare_detail.as_mut()
                            && detail_arc.base.oid == base_oid
                            && detail_arc.head.oid == head_oid
                            && let Some(slot) = Arc::make_mut(detail_arc).files.get_mut(idx)
                            && slot.path == file_path
                        {
                            slot.hunks_loaded = true;
                        }
                    }
                    Err(err) => {
                        if still_pending {
                            state.show_feedback(
                                StatusBannerKind::Error,
                                crate::i18n::fmt1(crate::i18n::s().repo_err_load_compare_diff_fmt, format!("{err:#}")),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            });
        }));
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
                            crate::i18n::fmt1(crate::i18n::s().repo_err_load_reflog_fmt, err),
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
    // 仓库统计 (Insights)：按需异步计算并按 (引用签名, 时间范围, 分支范围, 作者) 缓存
    // =========================================================================

    pub fn ensure_insights_loaded(&mut self, force: bool, cx: &mut Context<Self>) {
        let key = (
            insights_refs_signature(
                &self.branches,
                self.head_oid.as_deref(),
                self.insights_branch_scope,
            ),
            self.insights_range,
            self.insights_branch_scope,
            self.insights_author_filter.clone(),
        );
        if !force
            && self.insights_cache_key.as_ref() == Some(&key)
            && (self.insights_data.is_some()
                || self.is_loading_insights
                || self.is_loading_insights_hotspots)
        {
            return;
        }
        let key_changed = self.insights_cache_key.as_ref() != Some(&key);
        self.insights_load_gen = self.insights_load_gen.wrapping_add(1);
        let this_gen = self.insights_load_gen;
        self.is_loading_insights = true;
        self.is_loading_insights_hotspots = true;
        self.insights_error = None;
        if key_changed {
            // 筛选条件已变，不继续展示旧筛选条件下的数字，避免与筛选按钮/chip 不一致
            self.insights_data = None;
        }
        self.insights_cache_key = Some(key);
        cx.notify();

        let repo_path = self.repo_path.clone();
        let repo_path_hotspots = self.repo_path.clone();
        let range = self.insights_range;
        let scope = self.insights_branch_scope;
        let author_filter = self.insights_author_filter.clone();
        let bg = cx.background_executor().clone();
        let bg_hotspots = bg.clone();

        self._insights_task = Some(cx.spawn(async move |this, cx| {
            // 阶段 1：快速遍历提交元数据，立即渲染 KPI、热力图、趋势与贡献者
            let base_result = bg
                .spawn(async move {
                    let reader = GitReader::open(&repo_path)?;
                    reader.load_repo_insights_base(range, scope, author_filter.as_deref())
                })
                .await;
            let mut next_candidates = None;
            let _ = this.update(cx, |state, cx| {
                if state.insights_load_gen != this_gen {
                    return;
                }
                state.is_loading_insights = false;
                match base_result {
                    Ok((data, candidates)) => {
                        state.insights_error = None;
                        if let Some(day) = state.insights_selected_day.as_deref()
                            && !data.heatmap_days.iter().any(|c| c.date == day)
                        {
                            state.insights_selected_day = None;
                        }
                        if let Some(week) = state.insights_selected_week
                            && week >= data.weekly_trend.len()
                        {
                            state.insights_selected_week = None;
                        }
                        if candidates.is_empty() {
                            state.is_loading_insights_hotspots = false;
                        } else {
                            next_candidates = Some(candidates);
                        }
                        state.insights_data = Some(Arc::new(data));
                    }
                    Err(err) => {
                        state.is_loading_insights_hotspots = false;
                        state.insights_cache_key = None;
                        let msg = err.to_string();
                        state.insights_error = Some(msg.clone());
                        state.show_feedback(
                            StatusBannerKind::Error,
                            crate::i18n::fmt1(crate::i18n::s().repo_err_load_insights_fmt, msg),
                            cx,
                        );
                    }
                }
                cx.notify();
            });

            // 阶段 2：多核并行计算热点文件排行，完成后就地刷新热点卡片
            let Some(candidates) = next_candidates else {
                return;
            };
            let scanned_count = candidates.len();
            let hotspots_result = bg_hotspots
                .spawn(async move {
                    GitReader::compute_insights_hotspots(&repo_path_hotspots, &candidates)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state.insights_load_gen != this_gen {
                    return;
                }
                state.is_loading_insights_hotspots = false;
                if let Ok(hotspots) = hotspots_result
                    && let Some(existing) = state.insights_data.as_ref()
                {
                    let mut updated = (**existing).clone();
                    updated.hotspots = hotspots;
                    updated.hotspot_commits_scanned = scanned_count;
                    state.insights_data = Some(Arc::new(updated));
                }
                cx.notify();
            });
        }));
    }

    pub fn set_insights_range(&mut self, range: InsightsRange, cx: &mut Context<Self>) {
        if self.insights_range != range {
            self.insights_range = range;
            self.insights_selected_day = None;
            self.ensure_insights_loaded(false, cx);
        }
    }

    pub fn set_insights_branch_scope(
        &mut self,
        scope: InsightsBranchScope,
        cx: &mut Context<Self>,
    ) {
        if self.insights_branch_scope != scope {
            self.insights_branch_scope = scope;
            self.insights_selected_day = None;
            self.ensure_insights_loaded(false, cx);
        }
    }

    pub fn toggle_insights_author_filter(&mut self, author: String, cx: &mut Context<Self>) {
        let trimmed = author.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if self
            .insights_author_filter
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(&trimmed))
        {
            self.insights_author_filter = None;
        } else {
            self.insights_author_filter = Some(trimmed);
        }
        self.insights_selected_day = None;
        self.ensure_insights_loaded(false, cx);
    }

    pub fn clear_insights_author_filter(&mut self, cx: &mut Context<Self>) {
        if self.insights_author_filter.is_some() {
            self.insights_author_filter = None;
            self.insights_selected_day = None;
            self.ensure_insights_loaded(false, cx);
        }
    }

    pub fn select_insights_day(&mut self, date: Option<String>, cx: &mut Context<Self>) {
        if self.insights_selected_day == date {
            self.insights_selected_day = None;
        } else {
            self.insights_selected_day = date;
        }
        cx.notify();
    }

    pub fn select_insights_week(&mut self, week_idx: Option<usize>, cx: &mut Context<Self>) {
        if self.insights_selected_week == week_idx {
            self.insights_selected_week = None;
        } else {
            self.insights_selected_week = week_idx;
        }
        cx.notify();
    }

    pub fn jump_from_insights_to_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        if oid.is_empty() {
            return;
        }
        self.clear_all_search_filters(cx);
        self.pending_sync_search_filters = Some(self.current_search_filter_inputs());
        if insights_jump_needs_branch_reload(&oid, &self.commits, self.branch_scope) {
            self.branch_scope = BranchScope::AllBranches;
            self.pending_jump_oid = Some(oid);
            self.reload(cx);
        } else {
            self.jump_to_oid(oid, cx);
        }
    }

    pub fn jump_from_insights_to_author(&mut self, author: String, cx: &mut Context<Self>) {
        let trimmed = author.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.clear_all_search_filters(cx);
        self.active_view = MainViewMode::History;
        self.search_advanced_open = true;
        self.search_author_filter = trimmed;
        self.recompute_filtered_indices();
        self.pending_sync_search_filters = Some(self.current_search_filter_inputs());
        if self.branch_scope != BranchScope::AllBranches {
            self.branch_scope = BranchScope::AllBranches;
            self.reload(cx);
        } else {
            cx.notify();
        }
    }

    fn current_search_filter_inputs(&self) -> SearchFilterInputValues {
        SearchFilterInputValues {
            query: self.search_query.clone(),
            author: self.search_author_filter.clone(),
            path: self.search_path_filter.clone(),
            code: self.search_code_filter.clone(),
        }
    }

    // =========================================================================
    // 第二阶段 2C：高级提交搜索（作者 / 路径 / 差异内容 -G / 时间范围 / 正则）
    // =========================================================================

    pub fn open_commit_search(&mut self, cx: &mut Context<Self>) {
        if !self.commit_search_open {
            self.commit_search_open = true;
            cx.notify();
        }
    }

    pub fn close_commit_search(&mut self, cx: &mut Context<Self>) {
        self.commit_search_open = false;
        self.clear_all_search_filters(cx);
    }

    pub fn set_commit_search_scope(&mut self, scope: CommitSearchScope, cx: &mut Context<Self>) {
        if self.commit_search_scope != scope {
            self.commit_search_scope = scope;
            self.trigger_search_update(cx);
        }
    }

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
        parse_commit_search_tokens(
            &self.search_query,
            self.commit_search_scope,
            &self.search_author_filter,
            &self.search_path_filter,
            &self.search_code_filter,
        )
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
        let regex_mode = self.search_regex_mode;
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
                        regex_mode,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EscapeMultiSelectionTarget {
    Commit,
    WorkingTree,
}

/// Esc 只清理当前视图可见的多选，避免被其它视图不可见的多选状态消耗掉第一次按键
pub(crate) fn escape_multi_selection_target(
    view: MainViewMode,
    commit_multi: bool,
    wt_multi: bool,
) -> Option<EscapeMultiSelectionTarget> {
    match view {
        MainViewMode::History if commit_multi => Some(EscapeMultiSelectionTarget::Commit),
        MainViewMode::Changes if wt_multi => Some(EscapeMultiSelectionTarget::WorkingTree),
        _ => None,
    }
}

fn apply_shift_range_selection<T>(
    selected: &mut HashSet<T>,
    anchor: &T,
    target: &T,
    visible: &[T],
    additive: bool,
) -> bool
where
    T: Eq + std::hash::Hash + Clone,
{
    let (Some(a_pos), Some(b_pos)) = (
        visible.iter().position(|item| item == anchor),
        visible.iter().position(|item| item == target),
    ) else {
        return false;
    };
    let (lo, hi) = if a_pos <= b_pos {
        (a_pos, b_pos)
    } else {
        (b_pos, a_pos)
    };
    if !additive {
        selected.clear();
    }
    selected.extend(visible[lo..=hi].iter().cloned());
    true
}

/// 判断 token 是否为内联搜索前缀，避免 `path:` 这类空值前缀吞掉后续的 `code:` / `author:` 前缀
fn is_search_prefix_token(tok: &str) -> bool {
    tok.starts_with("author:") || tok.starts_with("path:") || tok.starts_with("code:")
}

fn take_spaced_search_value<'a>(tokens: &[&'a str], i: &mut usize) -> &'a str {
    match tokens
        .get(*i + 1)
        .copied()
        .filter(|next| !is_search_prefix_token(next))
    {
        Some(next) => {
            *i += 1;
            next
        }
        None => "",
    }
}

/// 解析提交搜索框输入与当前搜索范围（综合 / 文件 / 代码 / 作者），支持 `author:`、`path:`、`code:` 内联前缀（允许冒号后带空格）
pub(crate) fn parse_commit_search_tokens(
    search_query: &str,
    scope: CommitSearchScope,
    author_filter: &str,
    path_filter: &str,
    code_filter: &str,
) -> (String, String, String, String) {
    let mut plain_terms: Vec<&str> = Vec::new();
    let mut author = author_filter.trim().to_string();
    let mut path = path_filter.trim().to_string();
    let mut code = code_filter.trim().to_string();
    let mut inline_author = false;
    let mut inline_path = false;
    let mut inline_code = false;

    let tokens: Vec<&str> = search_query.split_whitespace().collect();
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        if let Some(v) = tok.strip_prefix("author:") {
            let val = if !v.is_empty() {
                v
            } else {
                take_spaced_search_value(&tokens, &mut i)
            };
            if !val.is_empty() {
                author = val.to_string();
                inline_author = true;
            }
        } else if let Some(v) = tok.strip_prefix("path:") {
            let val = if !v.is_empty() {
                v
            } else {
                take_spaced_search_value(&tokens, &mut i)
            };
            if !val.is_empty() {
                path = val.to_string();
                inline_path = true;
            }
        } else if let Some(v) = tok.strip_prefix("code:") {
            let val = if !v.is_empty() {
                v
            } else {
                take_spaced_search_value(&tokens, &mut i)
            };
            if !val.is_empty() {
                code = val.to_string();
                inline_code = true;
            }
        } else {
            plain_terms.push(tok);
        }
        i += 1;
    }

    let plain = plain_terms.join(" ");
    match scope {
        CommitSearchScope::All => (plain, author, path, code),
        CommitSearchScope::Path => {
            if !plain.is_empty() && !inline_path {
                (String::new(), author, plain, code)
            } else {
                (plain, author, path, code)
            }
        }
        CommitSearchScope::Code => {
            if !plain.is_empty() && !inline_code {
                (String::new(), author, path, plain)
            } else {
                (plain, author, path, code)
            }
        }
        CommitSearchScope::Author => {
            if !plain.is_empty() && !inline_author {
                (String::new(), plain, path, code)
            } else {
                (plain, author, path, code)
            }
        }
    }
}

fn ordered_selected_commits_from<'a>(
    commits: &'a [CommitSummary],
    filtered_indices: &[usize],
    selected: &HashSet<String>,
) -> Vec<&'a CommitSummary> {
    filtered_indices
        .iter()
        .filter_map(|&idx| commits.get(idx))
        .filter(|c| selected.contains(&c.oid))
        .collect()
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct VisibleWtSelection {
    keys: Vec<(String, bool)>,
    unstaged_items: Vec<(String, bool)>,
    staged_paths: Vec<String>,
    all_paths: Vec<String>,
}

/// 按可见视觉顺序计算可批量操作的工作区多选（排除冲突项与被过滤/折叠隐藏项，保证计数与路径集合一致）
fn compute_visible_wt_selection(
    selected: &HashSet<(String, bool)>,
    visible_order: &[(String, bool)],
    unstaged: &[crate::git::types::WorkingTreeFile],
    staged: &[crate::git::types::WorkingTreeFile],
) -> VisibleWtSelection {
    let selected_refs: HashSet<(&str, bool)> = selected
        .iter()
        .map(|(p, s)| (p.as_str(), *s))
        .collect();
    let staged_set: HashSet<&str> = staged.iter().map(|f| f.path.as_str()).collect();
    let mut unstaged_untracked: HashMap<&str, bool> = HashMap::new();
    for f in unstaged {
        unstaged_untracked
            .entry(f.path.as_str())
            .or_insert(f.kind == Some(FileChangeKind::Untracked));
    }

    let mut out = VisibleWtSelection::default();
    let mut all_paths_set = BTreeSet::new();
    for (path, staged_flag) in visible_order {
        if !selected_refs.contains(&(path.as_str(), *staged_flag)) {
            continue;
        }
        if *staged_flag {
            if staged_set.contains(path.as_str()) {
                out.keys.push((path.clone(), true));
                out.staged_paths.push(path.clone());
                all_paths_set.insert(path.clone());
            }
        } else if let Some(&is_untracked) = unstaged_untracked.get(path.as_str()) {
            out.keys.push((path.clone(), false));
            out.unstaged_items.push((path.clone(), is_untracked));
            all_paths_set.insert(path.clone());
        }
    }
    out.all_paths = all_paths_set.into_iter().collect();
    out
}

/// 多选下按 Space：存在未暂存项时批量暂存未暂存项，否则批量取消暂存已暂存项（返回 `(是否暂存, 路径列表)`）
fn plan_multi_space_stage(
    unstaged: &[(String, bool)],
    staged: &[String],
) -> Option<(bool, Vec<String>)> {
    if !unstaged.is_empty() {
        Some((true, unstaged.iter().map(|(p, _)| p.clone()).collect()))
    } else if !staged.is_empty() {
        Some((false, staged.to_vec()))
    } else {
        None
    }
}

fn worktrees_fingerprint_fragment(worktrees: &[WorktreeInfo]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for wt in worktrees {
        let _ = write!(
            &mut out,
            "w:{}:{:?}:{:?}:{}:{}:{}:{:?}:{:?};",
            wt.path,
            wt.branch,
            wt.head_oid,
            wt.is_locked as u8,
            wt.is_prunable as u8,
            wt.is_detached as u8,
            wt.lock_reason,
            wt.prunable_reason
        );
    }
    out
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
        Ok(_) if stashed_new => Ok(crate::i18n::s().repo_stash_checkout_ok_stashed.to_string()),
        Ok(_) => Ok(crate::i18n::s().repo_stash_checkout_ok_clean.to_string()),
        Err(err) if !stashed_new => {
            anyhow::bail!(
                "{}",
                crate::i18n::fmt2(
                    crate::i18n::s().repo_stash_checkout_err_no_stash_fmt,
                    target_label,
                    err
                )
            )
        }
        Err(err) => {
            // 只有刚创建的储藏仍位于 stash@{0} 时才自动回滚，避免误弹用户更早的历史储藏
            if current_stash_oid(repo_path) != new_stash_oid {
                anyhow::bail!(
                    "{}",
                    crate::i18n::fmt2(
                        crate::i18n::s().repo_stash_checkout_err_stash_kept_fmt,
                        target_label,
                        err
                    )
                );
            }
            match cli::stash_pop(repo_path, 0) {
                Ok(_) => anyhow::bail!(
                    "{}",
                    crate::i18n::fmt2(
                        crate::i18n::s().repo_stash_checkout_err_restored_fmt,
                        target_label,
                        err
                    )
                ),
                Err(_) => anyhow::bail!(
                    "{}",
                    crate::i18n::fmt3(
                        crate::i18n::s().repo_stash_checkout_err_stash0_kept_fmt,
                        target_label,
                        err,
                        "stash@{0}"
                    )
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
    worktrees: &[WorktreeInfo],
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
    fp.push_str(&worktrees_fingerprint_fragment(worktrees));
    fp
}

/// 后台快速计算仓库轻量指纹（不遍历提交历史、不算泳道、不拉头像）
fn compute_repo_fingerprint(repo_path: &std::path::Path) -> Option<String> {
    let reader = GitReader::open(repo_path).ok()?;
    let branches = reader.load_branches().ok()?;
    let working_tree = reader.load_working_tree_status().ok()?;
    let operation = reader.operation_state();
    let worktrees = cli::list_worktrees(repo_path).ok()?;
    Some(build_repo_fingerprint(
        repo_path,
        &branches,
        &working_tree,
        operation,
        &worktrees,
    ))
}

/// 解析 `:123` / `#123` 形式的行号跳转指令；非正整数后缀（如 `::new`、`#include`）按普通搜索词处理
pub(crate) fn parse_blame_line_jump(query: &str) -> Option<usize> {
    let trimmed = query.trim();
    let rest = trimmed
        .strip_prefix(':')
        .or_else(|| trimmed.strip_prefix('#'))?
        .trim();
    rest.parse::<usize>().ok().filter(|&n| n > 0)
}

/// 计算 Blame 搜索命中的行索引（0-based，按行号严格升序，供渲染侧二分查找）
fn compute_blame_search_matches(lines: &[BlameLine], query: &str) -> Vec<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() || parse_blame_line_jump(trimmed).is_some() {
        return Vec::new();
    }
    let needle = trimmed.to_lowercase();
    let mut matches = Vec::new();
    for (idx, bl) in lines.iter().enumerate() {
        if bl.content.to_lowercase().contains(&needle)
            || bl.author.to_lowercase().contains(&needle)
            || bl.short_oid.to_lowercase().contains(&needle)
            || bl.summary.to_lowercase().contains(&needle)
        {
            matches.push(idx);
        }
    }
    matches
}

/// 计算 Blame 已提交行的有效时间范围（排除未提交行与非正时间戳）
fn compute_blame_ts_range(lines: &[BlameLine]) -> (i64, i64) {
    let mut min_ts = i64::MAX;
    let mut max_ts = i64::MIN;
    for bl in lines {
        if !bl.is_uncommitted && bl.timestamp > 0 {
            min_ts = min_ts.min(bl.timestamp);
            max_ts = max_ts.max(bl.timestamp);
        }
    }
    if min_ts <= max_ts {
        (min_ts, max_ts)
    } else {
        (0, 0)
    }
}

/// 将目标行号（1-based）映射为列表行下标，超出范围时收敛到首尾有效行；空列表返回 None
fn blame_target_row_index(lines: &[BlameLine], lineno: usize) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    Some(lineno.saturating_sub(1).min(lines.len() - 1))
}

fn resolve_blame_previous_path(prev_path: Option<String>, cur_path: &str) -> String {
    prev_path
        .map(|p| p.replace('\\', "/"))
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| cur_path.to_string())
}

/// 压入当前 Blame 层级并计算穿透目标：返回 `(新路径, 新提交, 父级锚点行号)`，栈中保存本层返回行号
fn push_blame_penetration(
    stack: &mut Vec<(String, Option<String>, Option<usize>)>,
    cur_path: &str,
    cur_rev: Option<&str>,
    prev_oid: &str,
    prev_path: Option<String>,
    return_lineno: usize,
    target_lineno: usize,
) -> (String, Option<String>, Option<usize>) {
    stack.push((
        cur_path.to_string(),
        cur_rev.map(str::to_string),
        (return_lineno > 0).then_some(return_lineno),
    ));
    let next_path = resolve_blame_previous_path(prev_path, cur_path);
    (
        next_path,
        Some(prev_oid.to_string()),
        (target_lineno > 0).then_some(target_lineno),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        AutoFetchBehindCheck, BranchScope, CommitSearchScope, EscapeMultiSelectionTarget,
        apply_shift_range_selection, compute_head_ancestors, compute_visible_wt_selection,
        escape_multi_selection_target, evaluate_auto_fetch_behind,
        insights_jump_needs_branch_reload, insights_refs_signature,
        is_unmerged_branch_delete_error, ordered_selected_commits_from,
        parse_commit_search_tokens, plan_multi_space_stage, should_clear_commit_draft,
        stash_then_checkout, worktrees_fingerprint_fragment,
    };
    use crate::git::cli;
    use crate::git::types::{
        BranchInfo, CommitSummary, FileChangeKind, InsightsBranchScope, MainViewMode,
        WorkingTreeFile, WorktreeInfo,
    };
    use std::collections::HashSet;

    #[test]
    fn test_parse_commit_search_tokens_scopes_and_spaced_prefixes() {
        assert_eq!(
            parse_commit_search_tokens("ExcelUtil.java", CommitSearchScope::Path, "", "", ""),
            (String::new(), String::new(), "ExcelUtil.java".to_string(), String::new())
        );
        assert_eq!(
            parse_commit_search_tokens("importData(", CommitSearchScope::Code, "", "", ""),
            (String::new(), String::new(), String::new(), "importData(".to_string())
        );
        assert_eq!(
            parse_commit_search_tokens("path: list.html code: foo", CommitSearchScope::All, "", "", ""),
            (String::new(), String::new(), "list.html".to_string(), "foo".to_string())
        );
        assert_eq!(
            parse_commit_search_tokens("path: code: foo", CommitSearchScope::All, "", "", ""),
            (String::new(), String::new(), String::new(), "foo".to_string())
        );
    }

    fn wt_file(path: &str, kind: FileChangeKind) -> WorkingTreeFile {
        WorkingTreeFile {
            path: path.to_string(),
            kind: Some(kind),
            additions: 0,
            deletions: 0,
        }
    }

    fn branch_info(name: &str, is_remote: bool, is_head: bool, oid: &str) -> BranchInfo {
        BranchInfo {
            name: name.to_string(),
            is_remote,
            is_head,
            target_oid: oid.to_string(),
            ahead: 0,
            behind: 0,
            upstream: None,
            tip_time: None,
            tip_summary: None,
        }
    }

    fn commit_summary(oid: &str) -> CommitSummary {
        CommitSummary {
            oid: oid.to_string(),
            short_oid: oid.chars().take(7).collect(),
            parents: Vec::new(),
            summary: "msg".to_string(),
            author: "Alice".to_string(),
            author_email: "alice@example.com".to_string(),
            timestamp: 1_700_000_000,
            refs: Vec::new(),
        }
    }

    #[test]
    fn test_insights_refs_signature_tracks_relevant_branch_refs() {
        let branches = vec![
            branch_info("main", false, true, "aaa"),
            branch_info("topic", false, false, "bbb"),
            branch_info("origin/topic", true, false, "ccc"),
        ];

        let cur_a =
            insights_refs_signature(&branches, Some("aaa"), InsightsBranchScope::CurrentBranch);
        let mut other_moved = branches.clone();
        other_moved[1].target_oid = "bbb2".to_string();
        other_moved[2].target_oid = "ccc2".to_string();
        assert_eq!(
            cur_a,
            insights_refs_signature(
                &other_moved,
                Some("aaa"),
                InsightsBranchScope::CurrentBranch
            ),
            "仅当前分支变化才应影响 CurrentBranch 签名"
        );

        let all_a =
            insights_refs_signature(&branches, Some("aaa"), InsightsBranchScope::AllBranches);
        assert_ne!(
            all_a,
            insights_refs_signature(&other_moved, Some("aaa"), InsightsBranchScope::AllBranches),
            "非 HEAD 本地分支或远端分支变化必须使 AllBranches 缓存失效"
        );

        let mut remote_only_moved = branches.clone();
        remote_only_moved[2].target_oid = "ccc3".to_string();
        assert_ne!(
            all_a,
            insights_refs_signature(
                &remote_only_moved,
                Some("aaa"),
                InsightsBranchScope::AllBranches
            ),
            "远端分支更新必须使 AllBranches 缓存失效"
        );
    }

    #[test]
    fn test_insights_jump_needs_branch_reload_for_unloaded_target() {
        let commits = vec![commit_summary("aaa1111")];
        assert!(insights_jump_needs_branch_reload(
            "bbb2222",
            &commits,
            BranchScope::CurrentBranch
        ));
        assert!(!insights_jump_needs_branch_reload(
            "aaa1111",
            &commits,
            BranchScope::CurrentBranch
        ));
        assert!(!insights_jump_needs_branch_reload(
            "bbb2222",
            &commits,
            BranchScope::AllBranches
        ));
    }

    fn worktree_info(path: &str, branch: &str) -> WorktreeInfo {
        WorktreeInfo {
            path: path.to_string(),
            name: path.to_string(),
            head_oid: Some("abc123".to_string()),
            branch: Some(branch.to_string()),
            is_main: false,
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prunable_reason: None,
        }
    }

    #[test]
    fn test_shift_range_selection_respects_visible_order_and_additive() {
        let visible = vec!["a", "b", "c", "d"];
        let mut selected = HashSet::new();
        assert!(apply_shift_range_selection(
            &mut selected,
            &"a",
            &"c",
            &visible,
            false
        ));
        assert_eq!(selected, HashSet::from(["a", "b", "c"]));

        selected.clear();
        assert!(apply_shift_range_selection(
            &mut selected,
            &"d",
            &"b",
            &visible,
            false
        ));
        assert_eq!(selected, HashSet::from(["b", "c", "d"]));

        selected.clear();
        selected.insert("existing");
        assert!(apply_shift_range_selection(
            &mut selected,
            &"a",
            &"b",
            &visible,
            true
        ));
        assert_eq!(selected, HashSet::from(["existing", "a", "b"]));

        let before = selected.clone();
        assert!(!apply_shift_range_selection(
            &mut selected,
            &"hidden",
            &"c",
            &visible,
            false
        ));
        assert!(!apply_shift_range_selection(
            &mut selected,
            &"a",
            &"hidden",
            &visible,
            false
        ));
        assert_eq!(selected, before, "锚点或终点不可见时不得改动原多选");
    }

    #[test]
    fn test_visible_wt_selection_excludes_hidden_and_conflicted_and_dedups_paths() {
        let unstaged = vec![
            wt_file("a.txt", FileChangeKind::Untracked),
            wt_file("b.txt", FileChangeKind::Modified),
        ];
        let staged = vec![wt_file("b.txt", FileChangeKind::Modified)];
        let visible_order = vec![
            ("c-conflict.txt".to_string(), false),
            ("a.txt".to_string(), false),
            ("b.txt".to_string(), true),
            ("b.txt".to_string(), false),
        ];
        let selected = HashSet::from([
            ("a.txt".to_string(), false),
            ("b.txt".to_string(), true),
            ("b.txt".to_string(), false),
            ("c-conflict.txt".to_string(), false),
            ("hidden.txt".to_string(), false),
        ]);

        let grouped = compute_visible_wt_selection(&selected, &visible_order, &unstaged, &staged);

        assert_eq!(
            grouped.keys,
            vec![
                ("a.txt".to_string(), false),
                ("b.txt".to_string(), true),
                ("b.txt".to_string(), false),
            ]
        );
        assert_eq!(
            grouped.unstaged_items,
            vec![("a.txt".to_string(), true), ("b.txt".to_string(), false)]
        );
        assert_eq!(grouped.staged_paths, vec!["b.txt".to_string()]);
        assert_eq!(grouped.all_paths, vec!["a.txt".to_string(), "b.txt".to_string()]);
        assert_eq!(
            grouped.keys.len(),
            grouped.unstaged_items.len() + grouped.staged_paths.len()
        );
    }

    #[test]
    fn test_ordered_selected_commits_uses_filtered_visible_order() {
        let commits = vec![
            commit("newest", &["mid"]),
            commit("hidden-selected", &["base"]),
            commit("mid", &["base"]),
            commit("base", &[]),
        ];
        let filtered_indices = vec![0, 2, 3];
        let selected = HashSet::from([
            "newest".to_string(),
            "hidden-selected".to_string(),
            "base".to_string(),
        ]);
        let ordered = ordered_selected_commits_from(&commits, &filtered_indices, &selected);
        let oids: Vec<&str> = ordered.iter().map(|c| c.oid.as_str()).collect();
        assert_eq!(oids, vec!["newest", "base"]);
    }

    #[test]
    fn test_escape_multi_selection_and_space_plan_only_target_current_view() {
        assert_eq!(
            escape_multi_selection_target(MainViewMode::History, true, true),
            Some(EscapeMultiSelectionTarget::Commit)
        );
        assert_eq!(
            escape_multi_selection_target(MainViewMode::Changes, true, true),
            Some(EscapeMultiSelectionTarget::WorkingTree)
        );
        assert_eq!(
            escape_multi_selection_target(MainViewMode::History, false, true),
            None
        );
        assert_eq!(
            escape_multi_selection_target(MainViewMode::Changes, true, false),
            None
        );
        assert_eq!(
            escape_multi_selection_target(MainViewMode::Stash, true, true),
            None
        );

        let unstaged = vec![("u1".to_string(), false), ("u2".to_string(), true)];
        let staged = vec!["s1".to_string()];
        assert_eq!(
            plan_multi_space_stage(&unstaged, &staged),
            Some((true, vec!["u1".to_string(), "u2".to_string()]))
        );
        assert_eq!(
            plan_multi_space_stage(&[], &staged),
            Some((false, vec!["s1".to_string()]))
        );
        assert_eq!(plan_multi_space_stage(&[], &[]), None);
    }

    #[test]
    fn test_worktree_fingerprint_matches_snapshot_and_external_changes() {
        let base = std::env::temp_dir().join(format!(
            "tine_wt_fp_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let main_dir = base.join("main");
        cli::init_repo(&main_dir).unwrap();
        cli::run_git(&main_dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&main_dir, &["config", "user.email", "tester@example.com"]).unwrap();
        cli::run_git(&main_dir, &["checkout", "-B", "main"]).unwrap();
        std::fs::write(main_dir.join("a.txt"), "v1\n").unwrap();
        cli::stage_all(&main_dir).unwrap();
        cli::run_git(&main_dir, &["commit", "-m", "init"]).unwrap();

        let reader = crate::git::reader::GitReader::open(&main_dir).unwrap();
        let branches = reader.load_branches().unwrap();
        let status = reader.load_working_tree_status().unwrap();
        let operation = reader.operation_state();
        drop(reader);
        let worktrees = cli::list_worktrees(&main_dir).unwrap();

        let snapshot_fp = super::build_repo_fingerprint(
            &main_dir,
            &branches,
            &status,
            operation,
            &worktrees,
        );
        let computed_fp = super::compute_repo_fingerprint(&main_dir).unwrap();
        assert_eq!(snapshot_fp, computed_fp, "快照指纹与激活时轻量指纹必须同构");

        let extra_wt = base.join("extra-wt");
        cli::worktree_add(&main_dir, &extra_wt, None, Some("feat/fp"), Some("HEAD"), false)
            .unwrap();
        let computed_with_wt = super::compute_repo_fingerprint(&main_dir).unwrap();
        assert_ne!(computed_with_wt, computed_fp);
        {
            let reader = crate::git::reader::GitReader::open(&main_dir).unwrap();
            let branches2 = reader.load_branches().unwrap();
            let status2 = reader.load_working_tree_status().unwrap();
            let operation2 = reader.operation_state();
            let worktrees2 = cli::list_worktrees(&main_dir).unwrap();
            assert_eq!(
                super::build_repo_fingerprint(
                    &main_dir,
                    &branches2,
                    &status2,
                    operation2,
                    &worktrees2,
                ),
                computed_with_wt
            );
        }

        cli::worktree_remove(&main_dir, &extra_wt.to_string_lossy(), false).unwrap();
        assert_ne!(super::compute_repo_fingerprint(&main_dir).unwrap(), computed_with_wt);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_worktrees_fingerprint_tracks_lock_branch_and_prunable() {
        let base = vec![worktree_info(r"C:\wt\one", "feat/a")];
        let base_fp = worktrees_fingerprint_fragment(&base);
        assert_eq!(base_fp, worktrees_fingerprint_fragment(&base));

        let mut locked = base.clone();
        locked[0].is_locked = true;
        assert_ne!(base_fp, worktrees_fingerprint_fragment(&locked));

        let changed_branch = vec![worktree_info(r"C:\wt\one", "feat/b")];
        assert_ne!(base_fp, worktrees_fingerprint_fragment(&changed_branch));

        let mut prunable = base.clone();
        prunable[0].is_prunable = true;
        prunable[0].prunable_reason = Some("missing".to_string());
        assert_ne!(base_fp, worktrees_fingerprint_fragment(&prunable));
    }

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

    fn blame_row(
        lineno: usize,
        oid: &str,
        content: &str,
        author: &str,
        summary: &str,
        timestamp: i64,
        is_uncommitted: bool,
    ) -> crate::git::types::BlameLine {
        crate::git::types::BlameLine {
            lineno,
            orig_lineno: lineno,
            oid: oid.to_string(),
            short_oid: if is_uncommitted {
                "未提交".to_string()
            } else {
                oid.chars().take(7).collect()
            },
            is_uncommitted,
            author: author.to_string(),
            timestamp,
            date_str: String::new(),
            summary: summary.to_string(),
            previous_oid: None,
            previous_path: None,
            content: content.to_string(),
            is_group_start: true,
        }
    }

    #[test]
    fn test_next_hovered_diff_hunk_ignores_stale_leave_events() {
        let h = super::next_hovered_diff_hunk;
        assert_eq!(h(None, 1, true), Some(1));
        assert_eq!(h(Some(1), 2, true), Some(2));
        // 鼠标从块 1 移到块 2：即使块 1 的 leave 晚于块 2 的 enter 到达，也不会误清块 2
        assert_eq!(h(Some(2), 1, false), Some(2));
        assert_eq!(h(Some(1), 1, false), None);
        assert_eq!(h(None, 1, false), None);
    }

    #[test]
    fn test_parse_blame_line_jump_only_positive_line_directives() {
        assert_eq!(super::parse_blame_line_jump(":120"), Some(120));
        assert_eq!(super::parse_blame_line_jump(" #42 "), Some(42));
        assert_eq!(super::parse_blame_line_jump(" : 33 "), Some(33));

        for q in ["::new", "#include", "#[derive", ":0", "#0", ":abc", "", "普通关键词", ":1a"] {
            assert_eq!(super::parse_blame_line_jump(q), None, "不应误判为行号指令: {q}");
        }
    }

    #[test]
    fn test_compute_blame_search_matches_symbols_and_sorted_indices() {
        let lines = vec![
            blame_row(1, "1111111aaaa", "#include <stdio.h>", "Alice", "init", 100, false),
            blame_row(2, "2222222bbbb", "let v = Foo::new();", "Bob", "feat: ctor", 200, false),
            blame_row(3, "0000000000000000000000000000000000000000", "    // indented", "本地未提交", "", 300, true),
            blame_row(4, "3333333cccc", "fn alice() {}", "Carol", "tweak Alice", 400, false),
        ];

        // 以 # / : 开头但非行号指令的关键词必须走普通子串搜索
        assert_eq!(super::compute_blame_search_matches(&lines, "#include"), vec![0]);
        assert_eq!(super::compute_blame_search_matches(&lines, "::new"), vec![1]);
        assert_eq!(super::compute_blame_search_matches(&lines, ":new"), vec![1]);

        // 行号跳转指令本身不作为文本匹配
        assert!(super::compute_blame_search_matches(&lines, ":1").is_empty());
        assert!(super::compute_blame_search_matches(&lines, "  ").is_empty());

        // 多字段命中（author + content + summary）且结果下标严格递增，供渲染侧二分查找
        let hits = super::compute_blame_search_matches(&lines, "ALICE");
        assert_eq!(hits, vec![0, 3]);
        assert!(hits.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(super::compute_blame_search_matches(&lines, "3333333"), vec![3]);
    }

    #[test]
    fn test_blame_ts_range_and_target_row_ignore_uncommitted() {
        let lines = vec![
            blame_row(1, "1111111aaaa", "a", "A", "s", 1000, false),
            blame_row(2, "0000000000000000000000000000000000000000", "u", "本地未提交", "", 9999, true),
            blame_row(3, "2222222bbbb", "b", "B", "s", 2000, false),
            // 前 7 位全零但非全零的真实提交 OID 不应被误排除
            blame_row(4, "0000000abcdef123456789012345678901234", "c", "C", "s", 1500, false),
        ];
        assert_eq!(super::compute_blame_ts_range(&lines), (1000, 2000));
        assert_eq!(super::compute_blame_ts_range(&lines[1..2]), (0, 0));
        assert_eq!(super::compute_blame_ts_range(&[]), (0, 0));

        assert_eq!(super::blame_target_row_index(&lines, 1), Some(0));
        assert_eq!(super::blame_target_row_index(&lines, 2), Some(1));
        assert_eq!(super::blame_target_row_index(&lines, 999), Some(3));
        assert_eq!(super::blame_target_row_index(&lines, 0), Some(0));
        assert_eq!(super::blame_target_row_index(&[], 1), None);
    }

    #[test]
    fn test_push_blame_penetration_preserves_independent_return_and_target_anchors() {
        let mut stack = Vec::new();
        let (p1, r1, scroll1) = super::push_blame_penetration(
            &mut stack,
            "new.rs",
            Some("rev-head"),
            "parent-1",
            Some("old\\name.rs".to_string()),
            50,
            12,
        );
        assert_eq!(p1, "old/name.rs");
        assert_eq!(r1.as_deref(), Some("parent-1"));
        assert_eq!(scroll1, Some(12));

        let (p2, r2, scroll2) = super::push_blame_penetration(
            &mut stack,
            &p1,
            r1.as_deref(),
            "parent-2",
            None,
            8,
            0,
        );
        assert_eq!(p2, "old/name.rs");
        assert_eq!(r2.as_deref(), Some("parent-2"));
        assert_eq!(scroll2, None);

        // 返回栈顶：回到第二层并恢复第二层选中行 8（不是父级目标行）
        let top = stack.pop().unwrap();
        assert_eq!(top, (p1.clone(), r1.clone(), Some(8)));
        // 再返回一层：回到最初层级并恢复行 50
        let root = stack.pop().unwrap();
        assert_eq!(root, ("new.rs".to_string(), Some("rev-head".to_string()), Some(50)));
        assert!(stack.is_empty());

        assert_eq!(
            super::resolve_blame_previous_path(Some(String::new()), "fallback.rs"),
            "fallback.rs"
        );
        assert_eq!(super::resolve_blame_previous_path(None, "fallback.rs"), "fallback.rs");
    }
}
