use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MainViewMode {
    #[default]
    History,
    Changes,
    Stash,
    Reflog,
    Insights,
    FileInspector,
    Compare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffViewMode {
    #[default]
    Unified,
    SideBySide,
}

/// 图片 Diff 展示模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageDiffMode {
    #[default]
    SideBySide,
    OldOnly,
    NewOnly,
}

/// Diff 加载选项（忽略空白字符、上下文行数、自动分块）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLoadOptions {
    #[serde(default)]
    pub ignore_whitespace: bool,
    #[serde(default = "default_context_lines")]
    pub context_lines: u32,
    /// 将同一 Hunk 内被未修改上下文行隔开的多处变更自动拆分为独立子块（类似 Fork）
    #[serde(default = "default_auto_split_hunks")]
    pub auto_split_hunks: bool,
}

fn default_context_lines() -> u32 {
    3
}

fn default_auto_split_hunks() -> bool {
    true
}

impl Default for DiffLoadOptions {
    fn default() -> Self {
        Self {
            ignore_whitespace: false,
            context_lines: default_context_lines(),
            auto_split_hunks: default_auto_split_hunks(),
        }
    }
}

/// 单侧图片 Diff 数据（已落盘到临时缓存目录供 GPUI img() 直接渲染）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageSide {
    pub path: std::path::PathBuf,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// 图片文件的新旧版本对比数据
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageDiffData {
    pub old: Option<ImageSide>,
    pub new: Option<ImageSide>,
}

/// 判断路径是否为支持预览的图片格式
pub fn is_image_path(path: &str) -> bool {
    let ext = path
        .rsplit('.')
        .next()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico"
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchInfo {
    pub name: String,
    pub is_head: bool,
    pub is_remote: bool,
    pub target_oid: String,
    pub ahead: usize,
    pub behind: usize,
    /// 本地分支的上游跟踪分支（如 `origin/main`），未设置时为 None
    pub upstream: Option<String>,
    /// 分支最新提交的 Unix 时间戳（秒）
    #[serde(default)]
    pub tip_time: Option<i64>,
    /// 分支最新提交的标题摘要
    #[serde(default)]
    pub tip_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagInfo {
    pub name: String,
    pub target_oid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefBadge {
    pub name: String,
    pub is_head: bool,
    pub is_remote: bool,
    pub is_tag: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitSummary {
    pub oid: String,
    pub short_oid: String,
    pub parents: Vec<String>,
    pub summary: String,
    pub author: String,
    pub author_email: String,
    pub timestamp: i64,
    pub refs: Vec<RefBadge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

/// 仓库当前正在进行的暂停式操作（常伴随合并冲突）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RepoOperationState {
    #[default]
    None,
    Merging,
    Rebasing,
    CherryPicking,
    Reverting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub old_lineno: Option<u32>,
    pub new_lineno: Option<u32>,
    pub origin: char,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

fn default_hunks_loaded() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffFile {
    pub path: String,
    pub kind: FileChangeKind,
    pub additions: usize,
    pub deletions: usize,
    pub hunks: Vec<DiffHunk>,
    #[serde(default)]
    pub image_diff: Option<ImageDiffData>,
    /// 懒加载标记：超大提交（>120 个文件）首次仅加载文件元数据，选中具体文件时再按需加载 Hunk
    #[serde(default = "default_hunks_loaded")]
    pub hunks_loaded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitDetail {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub timestamp: i64,
    pub message: String,
    pub files: Vec<DiffFile>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkingTreeFile {
    pub path: String,
    pub kind: Option<FileChangeKind>,
    #[serde(default)]
    pub additions: usize,
    #[serde(default)]
    pub deletions: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkingTreeStatus {
    pub conflicted: Vec<WorkingTreeFile>,
    pub staged: Vec<WorkingTreeFile>,
    pub unstaged: Vec<WorkingTreeFile>,
}

impl WorkingTreeStatus {
    pub fn total_count(&self) -> usize {
        self.conflicted.len() + self.staged.len() + self.unstaged.len()
    }

    /// 按路径去重后的未提交变更文件总数（避免同一文件同时在暂存/未暂存区被重复计数）
    pub fn unique_file_count(&self) -> usize {
        let mut paths = std::collections::HashSet::new();
        for f in self
            .conflicted
            .iter()
            .chain(self.staged.iter())
            .chain(self.unstaged.iter())
        {
            paths.insert(f.path.as_str());
        }
        paths.len()
    }

    pub fn has_conflicts(&self) -> bool {
        !self.conflicted.is_empty()
    }
}

/// 储藏（Stash）条目
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashEntry {
    pub index: usize,
    pub name: String,
    pub oid: String,
    pub message: String,
    pub timestamp: i64,
}

/// 提交快照中的文件树条目（扁平路径，兼容全量遍历测试）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeEntryItem {
    pub path: String,
    pub oid: String,
}

/// 提交快照中的单层目录/文件节点（用于文件树按目录懒加载）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeDirEntry {
    pub name: String,
    pub path: String,
    pub oid: String,
    pub is_dir: bool,
}

/// 文件树选中文件的只读预览内容
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilePreviewContent {
    pub path: String,
    pub content: Option<String>,
    pub is_binary: bool,
    pub size: u64,
    pub truncated: bool,
}

/// 子模块（Submodule）状态分类
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubmoduleStatusKind {
    Clean,
    Modified,
    OutOfSync,
    Uninitialized,
    Missing,
}

impl SubmoduleStatusKind {
    pub fn label(self) -> &'static str {
        let t = crate::i18n::s();
        match self {
            Self::Clean => t.submod_status_clean,
            Self::Modified => t.submod_status_modified,
            Self::OutOfSync => t.submod_status_out_of_sync,
            Self::Uninitialized => t.submod_status_uninitialized,
            Self::Missing => t.submod_status_missing,
        }
    }
}

/// 子模块（Submodule）信息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmoduleInfo {
    pub name: String,
    pub path: String,
    pub url: Option<String>,
    pub head_oid: Option<String>,
    pub workdir_oid: Option<String>,
    pub status: SubmoduleStatusKind,
}

/// Git 工作树（Worktree）信息
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo {
    /// 工作树目录绝对路径（已规范化为当前平台分隔符）
    pub path: String,
    /// 工作树展示名称（目录名）
    pub name: String,
    /// 当前 HEAD 提交完整 SHA（裸仓库时可能为 None）
    pub head_oid: Option<String>,
    /// 关联的本地分支名（如 `main`、`feat/demo`），分离头指针时为 None
    pub branch: Option<String>,
    /// 是否为主工作树（`git worktree list` 第一项）
    pub is_main: bool,
    /// 是否为裸仓库（bare）
    pub is_bare: bool,
    /// 是否为分离头指针（detached）
    pub is_detached: bool,
    /// 是否已锁定（`git worktree lock`）
    pub is_locked: bool,
    /// 锁定原因（可选）
    pub lock_reason: Option<String>,
    /// 工作树目录是否缺失并可被 prune 清理
    pub is_prunable: bool,
    /// 可清理原因（可选）
    pub prunable_reason: Option<String>,
}

/// 文件历史/Blame 检查器子标签
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FileInspectorMode {
    #[default]
    History,
    Blame,
}

/// 单文件提交历史条目
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileHistoryEntry {
    pub oid: String,
    pub short_oid: String,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: i64,
    pub summary: String,
    pub change_kind: FileChangeKind,
}

/// Git Blame 逐行追溯条目
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlameLine {
    pub lineno: usize,
    /// 归属提交版本中的原始行号（1-based，用于穿透父提交时定位锚点）
    #[serde(default)]
    pub orig_lineno: usize,
    pub oid: String,
    pub short_oid: String,
    /// 是否为工作区未提交行（全零 OID），避免靠前缀嗅探把前 7 位为 0 的真实提交误判为未提交
    #[serde(default)]
    pub is_uncommitted: bool,
    pub author: String,
    pub timestamp: i64,
    /// 预计算短日期（YYYY-MM-DD），避免渲染时每帧重复格式化
    #[serde(default)]
    pub date_str: String,
    /// 提交首行摘要（来自 `git blame --porcelain`）
    #[serde(default)]
    pub summary: String,
    /// 该提交的父提交 OID（用于「穿透到上一版 Blame」）
    #[serde(default)]
    pub previous_oid: Option<String>,
    /// 该提交在父提交中的原文件路径（支持文件重命名穿透）
    #[serde(default)]
    pub previous_path: Option<String>,
    pub content: String,
    /// 是否为连续同一提交块的起始行（用于分组视觉降噪）
    pub is_group_start: bool,
}

/// 差异对比目标（分支名、标签名或提交短 SHA）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareTarget {
    pub label: String,
    pub oid: String,
}

/// 双提交 / 双分支差异对比结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompareDetail {
    pub base: CompareTarget,
    pub head: CompareTarget,
    pub files: Vec<DiffFile>,
    pub total_additions: usize,
    pub total_deletions: usize,
}

/// HEAD Reflog 移动记录条目
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflogEntryInfo {
    pub index: usize,
    pub selector: String,
    pub oid: String,
    pub short_oid: String,
    pub action: String,
    pub message: String,
    pub committer: String,
    pub timestamp: i64,
}

/// 仓库统计时间范围
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum InsightsRange {
    Days90,
    #[default]
    Days365,
    All,
}

/// 仓库统计分支范围
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum InsightsBranchScope {
    #[default]
    AllBranches,
    CurrentBranch,
}

/// 热力图单日提交摘要（点击某天时展示并支持一键跳到该提交）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsightsDayCommit {
    pub oid: String,
    pub short_oid: String,
    pub summary: String,
    pub author: String,
    pub timestamp: i64,
}

/// 52/53 周热力图单个日期格
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsightsDayCell {
    pub date: String,
    pub month: u32,
    pub day: u32,
    /// 0 = 周日 .. 6 = 周六
    pub weekday: u32,
    pub days_ago: usize,
    pub count: usize,
    pub commits: Vec<InsightsDayCommit>,
}

/// 近 12 周提交趋势单个周柱
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsightsWeekPoint {
    pub week_index: usize,
    pub weeks_ago: usize,
    pub start_label: String,
    pub end_label: String,
    pub count: usize,
}

/// 贡献者排行条目
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsightsContributor {
    pub name: String,
    pub email: String,
    pub commits: usize,
}

/// 热点文件排行条目
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsightsHotspotFile {
    pub path: String,
    pub touches: usize,
    pub additions: usize,
    pub deletions: usize,
    pub last_timestamp: i64,
}

/// 单仓库统计总览快照（按需异步计算并按分支引用签名 + 筛选键缓存）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoInsightsData {
    pub head_oid: String,
    pub branch_name: String,
    pub range: InsightsRange,
    pub branch_scope: InsightsBranchScope,
    pub author_filter: Option<String>,
    pub total_commits: usize,
    pub active_days: usize,
    pub window_days: usize,
    pub current_streak: usize,
    pub longest_streak: usize,
    pub avg_weekly_12w: f64,
    pub velocity_delta_pct: Option<i32>,
    pub heatmap_days: Vec<InsightsDayCell>,
    pub weekly_trend: Vec<InsightsWeekPoint>,
    pub contributors: Vec<InsightsContributor>,
    /// 时间范围内全部贡献者提交总数（不受榜单截断影响，供占比分母使用）
    pub contributors_total_commits: usize,
    pub hotspots: Vec<InsightsHotspotFile>,
    pub hotspot_commits_scanned: usize,
    pub hotspot_truncated: bool,
}

/// 提交时间范围快捷过滤
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DateRangeFilter {
    #[default]
    All,
    Last7Days,
    Last30Days,
    Last90Days,
}

impl DateRangeFilter {
    pub fn label(self) -> &'static str {
        let t = crate::i18n::s();
        match self {
            Self::All => t.search_time_all,
            Self::Last7Days => t.search_time_7d,
            Self::Last30Days => t.search_time_30d,
            Self::Last90Days => t.search_time_90d,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Last7Days,
            Self::Last7Days => Self::Last30Days,
            Self::Last30Days => Self::Last90Days,
            Self::Last90Days => Self::All,
        }
    }

    pub fn days(self) -> Option<i64> {
        match self {
            Self::All => None,
            Self::Last7Days => Some(7),
            Self::Last30Days => Some(30),
            Self::Last90Days => Some(90),
        }
    }
}
