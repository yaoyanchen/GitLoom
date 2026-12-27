use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MainViewMode {
    #[default]
    History,
    Changes,
    Stash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffViewMode {
    #[default]
    Unified,
    SideBySide,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    pub old_lineno: Option<u32>,
    pub new_lineno: Option<u32>,
    pub origin: char,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffFile {
    pub path: String,
    pub kind: FileChangeKind,
    pub additions: usize,
    pub deletions: usize,
    pub hunks: Vec<DiffHunk>,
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
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkingTreeStatus {
    pub staged: Vec<WorkingTreeFile>,
    pub unstaged: Vec<WorkingTreeFile>,
}

impl WorkingTreeStatus {
    pub fn total_count(&self) -> usize {
        self.staged.len() + self.unstaged.len()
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

/// 提交快照中的文件树条目
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeEntryItem {
    pub path: String,
    pub oid: String,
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
        match self {
            Self::Clean => "正常",
            Self::Modified => "有修改",
            Self::OutOfSync => "提交变更",
            Self::Uninitialized => "未初始化",
            Self::Missing => "缺失",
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
