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

/// 图片 Diff 展示模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageDiffMode {
    #[default]
    SideBySide,
    OldOnly,
    NewOnly,
}

/// Diff 加载选项（忽略空白字符、上下文行数）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLoadOptions {
    #[serde(default)]
    pub ignore_whitespace: bool,
    #[serde(default = "default_context_lines")]
    pub context_lines: u32,
}

fn default_context_lines() -> u32 {
    3
}

impl Default for DiffLoadOptions {
    fn default() -> Self {
        Self {
            ignore_whitespace: false,
            context_lines: default_context_lines(),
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
    #[serde(default)]
    pub image_diff: Option<ImageDiffData>,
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
    pub conflicted: Vec<WorkingTreeFile>,
    pub staged: Vec<WorkingTreeFile>,
    pub unstaged: Vec<WorkingTreeFile>,
}

impl WorkingTreeStatus {
    pub fn total_count(&self) -> usize {
        self.conflicted.len() + self.staged.len() + self.unstaged.len()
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
