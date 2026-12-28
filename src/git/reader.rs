use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDate};
use git2::{
    BranchType, Delta, DiffFindOptions, DiffOptions, ObjectType, Oid, Repository, Sort, Status,
    StatusOptions, SubmoduleIgnore, SubmoduleStatus, TreeWalkMode, TreeWalkResult,
};

use crate::git::merge::{
    ConflictFileData, ConflictKind, build_whole_file_conflict, has_conflict_markers,
    parse_conflict_segments,
};
use crate::git::types::{
    BranchInfo, CommitDetail, CommitSummary, CompareDetail, CompareTarget, DiffFile, DiffHunk,
    DiffLine, DiffLoadOptions, FileChangeKind, FileHistoryEntry, FilePreviewContent, ImageDiffData,
    ImageSide, InsightsBranchScope, InsightsContributor, InsightsDayCell, InsightsDayCommit,
    InsightsHotspotFile, InsightsRange, InsightsWeekPoint, RefBadge, ReflogEntryInfo,
    RepoInsightsData, RepoOperationState, StashEntry, SubmoduleInfo, SubmoduleStatusKind, TagInfo,
    TreeDirEntry, TreeEntryItem, WorkingTreeFile, WorkingTreeStatus, is_image_path,
};

/// 提交/对比文件数超过该阈值时启用按需加载 Hunk（仅用于支持按需加载调度的入口）
const LAZY_DIFF_FILE_THRESHOLD: usize = 120;

/// 按 DiffFile 展示路径规则（优先新路径，回退旧路径）精确匹配 delta 下标，避免 pathspec 通配符或目录前缀误命中
fn find_delta_index_by_path(diff: &git2::Diff<'_>, norm_path: &str) -> Option<usize> {
    (0..diff.deltas().len()).find(|&idx| {
        let Some(delta) = diff.get_delta(idx) else {
            return false;
        };
        let path = delta
            .new_file()
            .path()
            .or_else(|| delta.old_file().path())
            .map(|p| p.to_string_lossy());
        path.as_deref() == Some(norm_path)
    })
}

/// 基于 git2 (libgit2) 的只读仓库访问器
///
/// 每次查询均可在后台线程独立打开或使用，避免阻塞 GPUI 主渲染线程。
/// 将提交快照原始字节解码为可安全复制到剪贴板的文本。
/// 支持无 BOM / 带 BOM 的 UTF-8 以及带 BOM 的 UTF-16LE / UTF-16BE；
/// 对包含 NUL 的二进制内容或非 UTF-8 本地编码（如 GBK）返回明确中文错误，避免静默乱码。
pub fn decode_bytes_for_clipboard(bytes: &[u8]) -> Result<String> {
    let t = crate::i18n::s();
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(rest)
            .map(ToOwned::to_owned)
            .map_err(|_| anyhow::anyhow!("{}", t.reader_err_invalid_utf8));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        if rest.len() % 2 != 0 {
            anyhow::bail!("{}", t.reader_err_utf16le_len);
        }
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16(&units)
            .map_err(|_| anyhow::anyhow!("{}", t.reader_err_utf16le_surrogate));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        if rest.len() % 2 != 0 {
            anyhow::bail!("{}", t.reader_err_utf16be_len);
        }
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16(&units)
            .map_err(|_| anyhow::anyhow!("{}", t.reader_err_utf16be_surrogate));
    }
    if bytes.contains(&0) {
        anyhow::bail!("{}", t.reader_err_binary_file);
    }
    std::str::from_utf8(bytes)
        .map(ToOwned::to_owned)
        .map_err(|_| anyhow::anyhow!("{}", t.reader_err_unsupported_encoding))
}

pub struct GitReader {
    repo_path: PathBuf,
    repo: Repository,
}

impl GitReader {
    /// 打开指定路径对应的 Git 仓库（支持子目录自动向上发现）
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        // Windows 下不同盘符或目录 ACL 容易触发 libgit2 的 owner 校验误报，关闭以兼容本地所有仓库
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            let _ = unsafe { git2::opts::set_verify_owner_validation(false) };
        });

        let repo = Repository::discover(path.as_ref()).with_context(|| {
            crate::i18n::fmt1(crate::i18n::s().reader_err_open_repo_fmt, path.as_ref().display())
        })?;
        let repo_path = repo
            .workdir()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| repo.path().to_path_buf());
        Ok(Self { repo_path, repo })
    }

    pub fn repo_path(&self) -> &Path {
        &self.repo_path
    }

    /// 检查仓库当前是否正处于合并/变基/拣选/回滚等暂停状态
    pub fn operation_state(&self) -> RepoOperationState {
        let git_dir = self.repo.path();
        if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
            RepoOperationState::Rebasing
        } else if git_dir.join("MERGE_HEAD").exists() {
            RepoOperationState::Merging
        } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
            RepoOperationState::CherryPicking
        } else if git_dir.join("REVERT_HEAD").exists() {
            RepoOperationState::Reverting
        } else {
            RepoOperationState::None
        }
    }

    /// 读取全部本地分支与远端分支（含 HEAD 标记及 ahead/behind 计数）
    pub fn load_branches(&self) -> Result<Vec<BranchInfo>> {
        let mut result = Vec::new();

        for branch_type in [BranchType::Local, BranchType::Remote] {
            let branches = self.repo.branches(Some(branch_type))?;
            for entry in branches {
                let (branch, kind) = entry?;
                let Some(name) = branch.name()?.map(ToOwned::to_owned) else {
                    continue;
                };
                // 跳过 origin/HEAD 这类符号引用
                if kind == BranchType::Remote && name.ends_with("/HEAD") {
                    continue;
                }
                let (target_oid, tip_time, tip_summary) = match branch.get().peel_to_commit() {
                    Ok(c) => (
                        c.id().to_string(),
                        Some(c.time().seconds()),
                        c.summary().map(ToOwned::to_owned),
                    ),
                    Err(_) => (String::new(), None, None),
                };
                let is_head = kind == BranchType::Local && branch.is_head();

                let (ahead, behind) = if kind == BranchType::Local {
                    Self::compute_ahead_behind(&self.repo, &branch)
                } else {
                    (0, 0)
                };

                let upstream = if kind == BranchType::Local {
                    branch
                        .upstream()
                        .ok()
                        .and_then(|u| u.name().ok().flatten().map(ToOwned::to_owned))
                } else {
                    None
                };

                result.push(BranchInfo {
                    name,
                    is_head,
                    is_remote: kind == BranchType::Remote,
                    target_oid,
                    ahead,
                    behind,
                    upstream,
                    tip_time,
                    tip_summary,
                });
            }
        }

        // 本地分支按 HEAD 优先 + 名称排序；远端分支按名称排序
        result.sort_by(|a, b| {
            a.is_remote
                .cmp(&b.is_remote)
                .then_with(|| b.is_head.cmp(&a.is_head))
                .then_with(|| a.name.cmp(&b.name))
        });

        Ok(result)
    }

    fn compute_ahead_behind(repo: &Repository, branch: &git2::Branch<'_>) -> (usize, usize) {
        let Ok(local_oid) = branch.get().peel_to_commit().map(|c| c.id()) else {
            return (0, 0);
        };
        let Ok(upstream) = branch.upstream() else {
            return (0, 0);
        };
        let Ok(upstream_oid) = upstream.get().peel_to_commit().map(|c| c.id()) else {
            return (0, 0);
        };
        repo.graph_ahead_behind(local_oid, upstream_oid)
            .unwrap_or((0, 0))
    }

    /// 读取全部标签（同时兼容轻量标签与附注标签）
    pub fn load_tags(&self) -> Result<Vec<TagInfo>> {
        let mut tags = Vec::new();
        let names = self.repo.tag_names(None)?;
        for name in names.iter().flatten() {
            let ref_name = format!("refs/tags/{name}");
            let target_oid = self
                .repo
                .find_reference(&ref_name)
                .and_then(|r| r.peel_to_commit())
                .map(|c| c.id().to_string())
                .unwrap_or_default();
            if !target_oid.is_empty() {
                tags.push(TagInfo {
                    name: name.to_string(),
                    target_oid,
                });
            }
        }
        tags.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(tags)
    }

    /// 读取所有已配置的远端仓库名称（即使尚无远端跟踪分支引用）
    pub fn load_remotes(&self) -> Result<Vec<String>> {
        let mut remotes: Vec<String> = self
            .repo
            .remotes()?
            .iter()
            .flatten()
            .map(ToOwned::to_owned)
            .collect();
        remotes.sort();
        Ok(remotes)
    }

    /// 读取所有已配置远端仓库的 fetch URL 映射（name -> url）
    pub fn load_remote_urls(&self) -> Result<BTreeMap<String, String>> {
        let mut urls = BTreeMap::new();
        for name in self.repo.remotes()?.iter().flatten() {
            if let Ok(remote) = self.repo.find_remote(name)
                && let Some(url) = remote.url()
            {
                urls.insert(name.to_string(), url.to_string());
            }
        }
        Ok(urls)
    }

    /// 收集所有引用（HEAD / 本地分支 / 远端分支 / Tag）到 Commit OID 的映射
    fn build_ref_map(&self) -> Result<HashMap<Oid, Vec<RefBadge>>> {
        let mut map: HashMap<Oid, Vec<RefBadge>> = HashMap::new();

        for branch_type in [BranchType::Local, BranchType::Remote] {
            for entry in self.repo.branches(Some(branch_type))? {
                let (branch, kind) = entry?;
                let Some(name) = branch.name()?.map(ToOwned::to_owned) else {
                    continue;
                };
                if kind == BranchType::Remote && name.ends_with("/HEAD") {
                    continue;
                }
                if let Ok(commit) = branch.get().peel_to_commit() {
                    map.entry(commit.id()).or_default().push(RefBadge {
                        name,
                        is_head: kind == BranchType::Local && branch.is_head(),
                        is_remote: kind == BranchType::Remote,
                        is_tag: false,
                    });
                }
            }
        }

        let tag_names = self.repo.tag_names(None)?;
        for name in tag_names.iter().flatten() {
            let ref_name = format!("refs/tags/{name}");
            if let Ok(commit) = self
                .repo
                .find_reference(&ref_name)
                .and_then(|r| r.peel_to_commit())
            {
                map.entry(commit.id()).or_default().push(RefBadge {
                    name: name.to_string(),
                    is_head: false,
                    is_remote: false,
                    is_tag: true,
                });
            }
        }

        // 确保 HEAD 标签排在最前，其次本地分支、远端分支、Tag
        for badges in map.values_mut() {
            badges.sort_by(|a, b| {
                b.is_head
                    .cmp(&a.is_head)
                    .then_with(|| a.is_tag.cmp(&b.is_tag))
                    .then_with(|| a.is_remote.cmp(&b.is_remote))
                    .then_with(|| a.name.cmp(&b.name))
            });
        }

        Ok(map)
    }

    /// 按 `TOPOLOGICAL | TIME` 顺序读取提交列表
    ///
    /// - `branch_ref`: `None` 表示全部分支与标签；`Some("refs/heads/main")` 等表示仅遍历指定分支
    /// - `limit`: 最大返回条数（防止超大仓库一次性爆内存，默认可传如 20_000）
    pub fn load_commits(
        &self,
        branch_ref: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CommitSummary>> {
        let mut revwalk = self.repo.revwalk()?;
        revwalk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;

        match branch_ref {
            Some(ref_name) => {
                revwalk
                    .push_ref(ref_name)
                    .with_context(|| crate::i18n::fmt1(crate::i18n::s().reader_err_walk_ref_fmt, ref_name))?;
            }
            None => {
                let _ = revwalk.push_head();
                let _ = revwalk.push_glob("refs/heads/*");
                let _ = revwalk.push_glob("refs/remotes/*");
                let _ = revwalk.push_glob("refs/tags/*");
            }
        }

        let ref_map = self.build_ref_map()?;
        let mut commits = Vec::new();

        for oid_res in revwalk.take(limit) {
            let oid = oid_res?;
            let commit = self.repo.find_commit(oid)?;
            let oid_str = oid.to_string();
            let short_oid = oid_str.chars().take(7).collect();
            let parents = commit.parent_ids().map(|p| p.to_string()).collect();
            let summary = commit.summary().unwrap_or("").to_string();
            let author_sig = commit.author();
            let author = author_sig.name().unwrap_or("Unknown").to_string();
            let author_email = author_sig.email().unwrap_or("").to_string();
            let timestamp = commit.time().seconds();
            let refs = ref_map.get(&oid).cloned().unwrap_or_default();

            commits.push(CommitSummary {
                oid: oid_str,
                short_oid,
                parents,
                summary,
                author,
                author_email,
                timestamp,
                refs,
            });
        }

        Ok(commits)
    }

    /// 读取单条提交的完整元信息、变更文件列表与结构化 Diff（默认选项）
    pub fn load_commit_detail(&self, oid_hex: &str) -> Result<CommitDetail> {
        self.load_commit_detail_with_options(oid_hex, DiffLoadOptions::default())
    }

    /// 按指定 Diff 选项读取单条提交的完整元信息、变更文件列表与结构化 Diff
    pub fn load_commit_detail_with_options(
        &self,
        oid_hex: &str,
        load_opts: DiffLoadOptions,
    ) -> Result<CommitDetail> {
        self.load_commit_detail_inner(oid_hex, load_opts, false)
    }

    /// 读取提交详情的懒加载版本：文件数超过阈值时先返回文件元数据，Hunk 由 `load_commit_single_file_diff` 按需补齐。
    /// 仅供实现了按需加载调度的视图调用；需要完整 Diff 的调用方应使用 `load_commit_detail_with_options`。
    pub fn load_commit_detail_lazy(
        &self,
        oid_hex: &str,
        load_opts: DiffLoadOptions,
    ) -> Result<CommitDetail> {
        self.load_commit_detail_inner(oid_hex, load_opts, true)
    }

    fn load_commit_detail_inner(
        &self,
        oid_hex: &str,
        load_opts: DiffLoadOptions,
        lazy_large: bool,
    ) -> Result<CommitDetail> {
        let oid = Oid::from_str(oid_hex)
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().reader_err_invalid_commit_hash_fmt, oid_hex))?;
        let commit = self.repo.find_commit(oid)?;

        let commit_tree = commit.tree()?;
        let parent_tree = if commit.parent_count() > 0 {
            Some(commit.parent(0)?.tree()?)
        } else {
            None
        };

        let mut diff_opts = DiffOptions::new();
        diff_opts.context_lines(load_opts.context_lines);
        if load_opts.ignore_whitespace {
            diff_opts.ignore_whitespace(true);
        }

        let mut diff = self.repo.diff_tree_to_tree(
            parent_tree.as_ref(),
            Some(&commit_tree),
            Some(&mut diff_opts),
        )?;

        let mut find_opts = DiffFindOptions::new();
        find_opts.renames(true);
        let _ = diff.find_similar(Some(&mut find_opts));
        let delta_count = diff.deltas().len();
        let files = if lazy_large && delta_count > LAZY_DIFF_FILE_THRESHOLD {
            self.collect_diff_files_metadata_only(&diff)
        } else {
            self.collect_diff_files(&diff, false, load_opts.auto_split_hunks)?
        };

        let author_sig = commit.author();
        Ok(CommitDetail {
            oid: oid.to_string(),
            parents: commit.parent_ids().map(|p| p.to_string()).collect(),
            author: author_sig.name().unwrap_or("Unknown").to_string(),
            email: author_sig.email().unwrap_or("").to_string(),
            timestamp: commit.time().seconds(),
            message: commit.message().unwrap_or("").trim_end().to_string(),
            files,
        })
    }

    /// 按需加载超大提交中单个文件的完整 Diff Hunk（通过 pathspec 仅解析目标文件）
    pub fn load_commit_single_file_diff(
        &self,
        oid_hex: &str,
        file_path: &str,
        load_opts: DiffLoadOptions,
    ) -> Result<Option<DiffFile>> {
        let oid = Oid::from_str(oid_hex)
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().reader_err_invalid_commit_hash_fmt, oid_hex))?;
        let commit = self.repo.find_commit(oid)?;
        let commit_tree = commit.tree()?;
        let parent_tree = if commit.parent_count() > 0 {
            Some(commit.parent(0)?.tree()?)
        } else {
            None
        };
        let mut diff_opts = DiffOptions::new();
        diff_opts.context_lines(load_opts.context_lines);
        if load_opts.ignore_whitespace {
            diff_opts.ignore_whitespace(true);
        }
        let mut diff = self.repo.diff_tree_to_tree(
            parent_tree.as_ref(),
            Some(&commit_tree),
            Some(&mut diff_opts),
        )?;
        let mut find_opts = DiffFindOptions::new();
        find_opts.renames(true);
        let _ = diff.find_similar(Some(&mut find_opts));
        let norm_path = file_path.replace('\\', "/");
        Ok(find_delta_index_by_path(&diff, &norm_path)
            .and_then(|idx| self.collect_diff_file_at(&diff, idx, false, load_opts.auto_split_hunks)))
    }

    /// 仅收集文件清单、变更类型与行增删统计，不构建 Hunk 字符串与图片缓存（用于超大提交/大对比快速打开）
    fn collect_diff_files_metadata_only(&self, diff: &git2::Diff<'_>) -> Vec<DiffFile> {
        let stats = Self::collect_diff_file_line_stats(diff);
        let mut files = Vec::with_capacity(diff.deltas().len());
        for delta_idx in 0..diff.deltas().len() {
            let Some(delta) = diff.get_delta(delta_idx) else {
                continue;
            };
            let path = delta
                .new_file()
                .path()
                .or_else(|| delta.old_file().path())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "<unknown>".to_string());
            let kind = match delta.status() {
                Delta::Added => FileChangeKind::Added,
                Delta::Deleted => FileChangeKind::Deleted,
                Delta::Renamed => FileChangeKind::Renamed,
                Delta::Untracked => FileChangeKind::Untracked,
                _ => FileChangeKind::Modified,
            };
            let (additions, deletions) = stats.get(&path).copied().unwrap_or((0, 0));
            files.push(DiffFile {
                path,
                kind,
                additions,
                deletions,
                hunks: Vec::new(),
                image_diff: None,
                hunks_loaded: false,
            });
        }
        files
    }

    fn collect_diff_files(
        &self,
        diff: &git2::Diff<'_>,
        new_from_workdir: bool,
        auto_split_hunks: bool,
    ) -> Result<Vec<DiffFile>> {
        Ok((0..diff.deltas().len())
            .filter_map(|delta_idx| {
                self.collect_diff_file_at(diff, delta_idx, new_from_workdir, auto_split_hunks)
            })
            .collect())
    }

    /// 提取单个 delta 的结构化 Hunk / 行增删统计与图片对比数据（供全量列表与单文件按需加载复用）
    fn collect_diff_file_at(
        &self,
        diff: &git2::Diff<'_>,
        delta_idx: usize,
        new_from_workdir: bool,
        auto_split_hunks: bool,
    ) -> Option<DiffFile> {
        let delta = diff.get_delta(delta_idx)?;
        let path = delta
            .new_file()
            .path()
            .or_else(|| delta.old_file().path())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "<unknown>".to_string());
        let kind = match delta.status() {
            Delta::Added => FileChangeKind::Added,
            Delta::Deleted => FileChangeKind::Deleted,
            Delta::Renamed => FileChangeKind::Renamed,
            Delta::Untracked => FileChangeKind::Untracked,
            _ => FileChangeKind::Modified,
        };

        let mut additions = 0usize;
        let mut deletions = 0usize;
        let mut hunks = Vec::new();

        if let Ok(Some(patch)) = git2::Patch::from_diff(diff, delta_idx) {
            for hunk_idx in 0..patch.num_hunks() {
                let Ok((hunk, num_lines)) = patch.hunk(hunk_idx) else {
                    continue;
                };
                let header = String::from_utf8_lossy(hunk.header())
                    .trim_end_matches(&['\r', '\n'][..])
                    .to_string();
                let mut lines = Vec::with_capacity(num_lines);
                for line_idx in 0..num_lines {
                    if let Ok(line) = patch.line_in_hunk(hunk_idx, line_idx) {
                        let origin = line.origin();
                        if origin == '+' {
                            additions += 1;
                        } else if origin == '-' {
                            deletions += 1;
                        }
                        let content = String::from_utf8_lossy(line.content())
                            .trim_end_matches(&['\r', '\n'][..])
                            .to_string();
                        lines.push(DiffLine {
                            old_lineno: line.old_lineno(),
                            new_lineno: line.new_lineno(),
                            origin,
                            content,
                        });
                    }
                }
                hunks.push(DiffHunk {
                    header,
                    old_start: hunk.old_start(),
                    old_lines: hunk.old_lines(),
                    new_start: hunk.new_start(),
                    new_lines: hunk.new_lines(),
                    lines,
                });
            }
        }

        if auto_split_hunks {
            hunks = crate::git::patch::split_hunks_by_context(hunks);
        }

        let image_diff = if is_image_path(&path) {
            let old_side = (!delta.old_file().id().is_zero())
                .then(|| self.materialize_blob_image(delta.old_file().id(), &path))
                .flatten();
            let new_side = if new_from_workdir {
                self.repo
                    .workdir()
                    .and_then(|wd| materialize_workdir_image(&wd.join(&path), &path))
            } else {
                (!delta.new_file().id().is_zero())
                    .then(|| self.materialize_blob_image(delta.new_file().id(), &path))
                    .flatten()
            };
            if old_side.is_some() || new_side.is_some() {
                Some(ImageDiffData {
                    old: old_side,
                    new: new_side,
                })
            } else {
                None
            }
        } else {
            None
        };

        Some(DiffFile {
            path,
            kind,
            additions,
            deletions,
            hunks,
            image_diff,
            hunks_loaded: true,
        })
    }

    fn materialize_blob_image(&self, oid: Oid, rel_path: &str) -> Option<ImageSide> {
        let blob = self.repo.find_blob(oid).ok()?;
        let bytes = blob.content();
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_PREVIEW_BYTES {
            return None;
        }
        cache_image_bytes(bytes, rel_path)
    }

    fn add_line_stat(
        stats: &mut HashMap<String, (usize, usize)>,
        path: &Path,
        origin: char,
    ) {
        let key = path.to_string_lossy().replace('\\', "/");
        let entry = stats.entry(key).or_insert((0, 0));
        if origin == '+' {
            entry.0 += 1;
        } else {
            entry.1 += 1;
        }
    }

    /// 统计 `git2::Diff` 中每个文件的新增/删除行数（二进制文件自然跳过为 0/0）
    fn collect_diff_file_line_stats(diff: &git2::Diff<'_>) -> HashMap<String, (usize, usize)> {
        let mut stats: HashMap<String, (usize, usize)> = HashMap::new();
        let _ = diff.foreach(
            &mut |_, _| true,
            None,
            None,
            Some(&mut |delta, _hunk, line| {
                let origin = line.origin();
                if origin != '+' && origin != '-' {
                    return true;
                }
                let new_path = delta.new_file().path();
                let old_path = delta.old_file().path();
                if let Some(new_p) = new_path {
                    Self::add_line_stat(&mut stats, new_p, origin);
                    // StatusEntry::path() 对重命名返回旧路径，重命名 delta 需同时记录旧路径键
                    if old_path != Some(new_p)
                        && let Some(old_p) = old_path
                    {
                        Self::add_line_stat(&mut stats, old_p, origin);
                    }
                } else if let Some(old_p) = old_path {
                    Self::add_line_stat(&mut stats, old_p, origin);
                }
                true
            }),
        );
        stats
    }

    /// 计算未跟踪文本文件的行数（二进制或超过 2 MB 上限返回 0，避免大文件拖慢刷新）
    fn count_untracked_file_lines(&self, rel_path: &str) -> usize {
        const MAX_UNTRACKED_STAT_BYTES: u64 = 2 * 1024 * 1024;
        let full_path = self.repo_path.join(rel_path);
        let Ok(meta) = std::fs::metadata(&full_path) else {
            return 0;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_UNTRACKED_STAT_BYTES {
            return 0;
        }
        let Ok(bytes) = std::fs::read(&full_path) else {
            return 0;
        };
        if Self::is_binary_bytes(&bytes) {
            return 0;
        }
        count_text_lines(&bytes)
    }

    /// 读取当前工作区状态（拆分为 Conflicted、Staged 与 Unstaged 文件列表，并附带各文件 +N/-M 行数统计）
    pub fn load_working_tree_status(&self) -> Result<WorkingTreeStatus> {
        let mut opts = StatusOptions::new();
        opts.include_untracked(true)
            .recurse_untracked_dirs(true)
            .renames_head_to_index(true);

        let statuses = self.repo.statuses(Some(&mut opts))?;
        let mut conflicted = Vec::new();
        let mut staged = Vec::new();
        let mut unstaged = Vec::new();

        for entry in statuses.iter() {
            let Some(path) = entry.path().map(ToOwned::to_owned) else {
                continue;
            };
            let st = entry.status();

            if st.contains(Status::CONFLICTED) {
                conflicted.push(WorkingTreeFile {
                    path,
                    kind: Some(FileChangeKind::Conflicted),
                    additions: 0,
                    deletions: 0,
                });
                continue;
            }

            if st.intersects(
                Status::INDEX_NEW
                    | Status::INDEX_MODIFIED
                    | Status::INDEX_DELETED
                    | Status::INDEX_RENAMED
                    | Status::INDEX_TYPECHANGE,
            ) {
                let kind = if st.contains(Status::INDEX_NEW) {
                    FileChangeKind::Added
                } else if st.contains(Status::INDEX_DELETED) {
                    FileChangeKind::Deleted
                } else if st.contains(Status::INDEX_RENAMED) {
                    FileChangeKind::Renamed
                } else {
                    FileChangeKind::Modified
                };
                staged.push(WorkingTreeFile {
                    path: path.clone(),
                    kind: Some(kind),
                    additions: 0,
                    deletions: 0,
                });
            }

            if st.intersects(
                Status::WT_NEW
                    | Status::WT_MODIFIED
                    | Status::WT_DELETED
                    | Status::WT_RENAMED
                    | Status::WT_TYPECHANGE,
            ) {
                let kind = if st.contains(Status::WT_NEW) {
                    FileChangeKind::Untracked
                } else if st.contains(Status::WT_DELETED) {
                    FileChangeKind::Deleted
                } else if st.contains(Status::WT_RENAMED) {
                    FileChangeKind::Renamed
                } else {
                    FileChangeKind::Modified
                };
                unstaged.push(WorkingTreeFile {
                    path,
                    kind: Some(kind),
                    additions: 0,
                    deletions: 0,
                });
            }
        }

        // 计算已暂存文件（HEAD -> Index）的逐文件 +N/-M 统计
        if !staged.is_empty() {
            let head_tree = self.repo.head().ok().and_then(|h| h.peel_to_tree().ok());
            let mut diff_opts = DiffOptions::new();
            diff_opts.context_lines(0);
            if let Ok(mut diff) =
                self.repo
                    .diff_tree_to_index(head_tree.as_ref(), None, Some(&mut diff_opts))
            {
                // 与提交详情一致识别重命名，避免把纯重命名误算为整文件新增或删除
                let mut find_opts = DiffFindOptions::new();
                find_opts.renames(true);
                let _ = diff.find_similar(Some(&mut find_opts));
                let staged_stats = Self::collect_diff_file_line_stats(&diff);
                for f in &mut staged {
                    if let Some(&(add, del)) = staged_stats.get(&f.path) {
                        f.additions = add;
                        f.deletions = del;
                    }
                }
            }
        }

        // 计算未暂存文件（Index -> Workdir）的逐文件 +N/-M 统计；未跟踪文件直接按文本行数计入新增
        if !unstaged.is_empty() {
            let has_tracked_unstaged = unstaged
                .iter()
                .any(|f| f.kind != Some(FileChangeKind::Untracked));
            let tracked_stats = if has_tracked_unstaged {
                let mut diff_opts = DiffOptions::new();
                diff_opts.context_lines(0);
                self.repo
                    .diff_index_to_workdir(None, Some(&mut diff_opts))
                    .ok()
                    .map(|diff| Self::collect_diff_file_line_stats(&diff))
                    .unwrap_or_default()
            } else {
                HashMap::new()
            };

            for f in &mut unstaged {
                if f.kind == Some(FileChangeKind::Untracked) {
                    f.additions = self.count_untracked_file_lines(&f.path);
                    f.deletions = 0;
                } else if let Some(&(add, del)) = tracked_stats.get(&f.path) {
                    f.additions = add;
                    f.deletions = del;
                }
            }
        }

        Ok(WorkingTreeStatus {
            conflicted,
            staged,
            unstaged,
        })
    }

    fn read_index_stage_bytes(&self, index: &git2::Index, path: &str, stage: i32) -> Option<Vec<u8>> {
        let entry = index.get_path(Path::new(path), stage)?;
        let blob = self.repo.find_blob(entry.id).ok()?;
        Some(blob.content().to_vec())
    }

    fn is_binary_bytes(bytes: &[u8]) -> bool {
        let check_len = bytes.len().min(8192);
        bytes[..check_len].contains(&0)
    }

    fn infer_conflict_labels(&self) -> (String, String) {
        let ours_label = self
            .repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().map(ToOwned::to_owned))
            .unwrap_or_else(|| "HEAD".to_string());

        let git_dir = self.repo.path();
        let theirs_label = ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"]
            .iter()
            .find_map(|f| {
                let raw = std::fs::read_to_string(git_dir.join(f)).ok()?;
                let sha = raw.lines().next()?.trim();
                if sha.len() >= 7 {
                    Some(sha[..7].to_string())
                } else if !sha.is_empty() {
                    Some(sha.to_string())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| crate::i18n::s().merge_incoming_branch.to_string());

        (ours_label, theirs_label)
    }

    /// 读取单个冲突文件的三方内容（Stage 1 Base / Stage 2 Ours / Stage 3 Theirs）与工作区冲突标记
    pub fn load_conflict_file(&self, path: &str) -> Result<ConflictFileData> {
        let index = self.repo.index()?;
        let base_bytes = self.read_index_stage_bytes(&index, path, 1);
        let ours_bytes = self.read_index_stage_bytes(&index, path, 2);
        let theirs_bytes = self.read_index_stage_bytes(&index, path, 3);

        let full_path = self.repo_path.join(path);
        let workdir_bytes = std::fs::read(&full_path).ok();

        let any_binary = base_bytes.as_deref().is_some_and(Self::is_binary_bytes)
            || ours_bytes.as_deref().is_some_and(Self::is_binary_bytes)
            || theirs_bytes.as_deref().is_some_and(Self::is_binary_bytes)
            || workdir_bytes.as_deref().is_some_and(Self::is_binary_bytes);

        let (ours_label, theirs_label) = self.infer_conflict_labels();
        let binary_sizes = (
            ours_bytes.as_ref().map(|b| b.len() as u64),
            theirs_bytes.as_ref().map(|b| b.len() as u64),
        );

        if any_binary {
            return Ok(ConflictFileData {
                path: path.to_string(),
                kind: ConflictKind::Binary,
                ours_label,
                theirs_label,
                base_content: None,
                ours_content: None,
                theirs_content: None,
                workdir_content: String::new(),
                use_crlf: false,
                trailing_newline: false,
                binary_sizes,
                segments: Vec::new(),
            });
        }

        let base_content = base_bytes
            .as_deref()
            .map(|b| String::from_utf8_lossy(b).into_owned());
        let ours_content = ours_bytes
            .as_deref()
            .map(|b| String::from_utf8_lossy(b).into_owned());
        let theirs_content = theirs_bytes
            .as_deref()
            .map(|b| String::from_utf8_lossy(b).into_owned());
        let workdir_content = workdir_bytes
            .as_deref()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();

        let kind = match (&base_content, &ours_content, &theirs_content) {
            (_, None, Some(_)) => ConflictKind::DeletedByUs,
            (_, Some(_), None) => ConflictKind::DeletedByThem,
            (None, Some(_), Some(_)) => ConflictKind::BothAdded,
            _ => ConflictKind::BothModified,
        };

        let sample = if !workdir_content.is_empty() {
            workdir_content.as_str()
        } else if let Some(s) = ours_content.as_deref() {
            s
        } else {
            theirs_content.as_deref().unwrap_or("")
        };
        let use_crlf = sample.contains("\r\n");
        let trailing_newline = sample.ends_with('\n');

        let segments = if has_conflict_markers(&workdir_content) {
            parse_conflict_segments(
                &workdir_content,
                base_content.as_deref(),
                &ours_label,
                &theirs_label,
            )
        } else if ours_content.is_some() || theirs_content.is_some() {
            build_whole_file_conflict(
                base_content.as_deref(),
                ours_content.as_deref(),
                theirs_content.as_deref(),
                &ours_label,
                &theirs_label,
            )
        } else {
            Vec::new()
        };

        Ok(ConflictFileData {
            path: path.to_string(),
            kind,
            ours_label,
            theirs_label,
            base_content,
            ours_content,
            theirs_content,
            workdir_content,
            use_crlf,
            trailing_newline,
            binary_sizes,
            segments,
        })
    }

    /// 读取工作区单个文件的 Diff（默认选项，供测试复用）
    #[cfg(test)]
    pub fn load_working_tree_file_diff(&self, path: &str, staged: bool) -> Result<Option<DiffFile>> {
        self.load_working_tree_file_diff_with_options(path, staged, DiffLoadOptions::default())
    }

    /// 按指定 Diff 选项读取工作区单个文件的 Diff（支持 Staged / Unstaged / Untracked 与图片预览）
    pub fn load_working_tree_file_diff_with_options(
        &self,
        path: &str,
        staged: bool,
        load_opts: DiffLoadOptions,
    ) -> Result<Option<DiffFile>> {
        let mut opts = DiffOptions::new();
        opts.pathspec(path)
            .context_lines(load_opts.context_lines)
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .show_untracked_content(true);
        if load_opts.ignore_whitespace {
            opts.ignore_whitespace(true);
        }

        let diff = if staged {
            let head_tree = self.repo.head().ok().and_then(|h| h.peel_to_tree().ok());
            self.repo
                .diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))?
        } else {
            self.repo.diff_index_to_workdir(None, Some(&mut opts))?
        };

        let mut files = self.collect_diff_files(&diff, !staged, load_opts.auto_split_hunks)?;
        if let Some(file) = files.pop() {
            return Ok(Some(file));
        }

        // 若为未跟踪文件且 libgit2 未生成 patch，分别处理图片预览或纯文本新增视图
        if !staged {
            if let Some(workdir) = self.repo.workdir() {
                let full_path = workdir.join(path);
                if full_path.is_file() {
                    if is_image_path(path) {
                        if let Some(side) = materialize_workdir_image(&full_path, path) {
                            return Ok(Some(DiffFile {
                                path: path.to_string(),
                                kind: FileChangeKind::Untracked,
                                additions: 0,
                                deletions: 0,
                                hunks: Vec::new(),
                                image_diff: Some(ImageDiffData {
                                    old: None,
                                    new: Some(side),
                                }),
                                hunks_loaded: true,
                            }));
                        }
                    }
                    if let Ok(bytes) = std::fs::read(&full_path) {
                        if !bytes.contains(&0) {
                            let text = String::from_utf8_lossy(&bytes);
                            let lines: Vec<DiffLine> = text
                                .lines()
                                .take(2000)
                                .enumerate()
                                .map(|(idx, line)| DiffLine {
                                    old_lineno: None,
                                    new_lineno: Some((idx + 1) as u32),
                                    origin: '+',
                                    content: line.to_string(),
                                })
                                .collect();
                            let additions = lines.len();
                            return Ok(Some(DiffFile {
                                path: path.to_string(),
                                kind: FileChangeKind::Untracked,
                                additions,
                                deletions: 0,
                                hunks: vec![DiffHunk {
                                    header: format!("@@ -0,0 +1,{additions} @@ (新文件)"),
                                    old_start: 0,
                                    old_lines: 0,
                                    new_start: 1,
                                    new_lines: additions as u32,
                                    lines,
                                }],
                                image_diff: None,
                                hunks_loaded: true,
                            }));
                        }
                    }
                }
            }
        }

        Ok(None)
    }

    /// 读取仓库全部储藏（Stash）列表（按 stash@{0}, stash@{1}... 顺序）
    /// 只读获取 `refs/stash` 指向的提交 OID（仓库无储藏时为 None），用于判断本次是否新建了储藏
    pub fn stash_ref_oid(&self) -> Option<String> {
        self.repo
            .find_reference("refs/stash")
            .ok()
            .and_then(|r| r.target())
            .map(|oid| oid.to_string())
    }

    pub fn load_stashes(&mut self) -> Result<Vec<StashEntry>> {
        let mut raw: Vec<(usize, String, Oid)> = Vec::new();
        self.repo.stash_foreach(|index, message, oid| {
            raw.push((index, message.to_string(), *oid));
            true
        })?;

        let mut entries = Vec::with_capacity(raw.len());
        for (index, message, oid) in raw {
            let timestamp = self
                .repo
                .find_commit(oid)
                .map(|c| c.time().seconds())
                .unwrap_or(0);
            entries.push(StashEntry {
                index,
                name: format!("stash@{{{index}}}"),
                oid: oid.to_string(),
                message,
                timestamp,
            });
        }
        Ok(entries)
    }

    /// 读取单条 Stash 的详情与完整文件 Diff（同时包含 `-u` 储藏的未跟踪文件）
    pub fn load_stash_detail(&self, oid_hex: &str) -> Result<CommitDetail> {
        let mut detail = self.load_commit_detail(oid_hex)?;
        let oid = Oid::from_str(oid_hex)?;
        let commit = self.repo.find_commit(oid)?;
        // git stash push -u 会在第 3 个父提交（index 2）保存未跟踪文件树
        if commit.parent_count() >= 3 {
            if let Ok(untracked_commit) = commit.parent(2) {
                if let Ok(untracked_tree) = untracked_commit.tree() {
                    let mut diff_opts = DiffOptions::new();
                    diff_opts.context_lines(3);
                    if let Ok(untracked_diff) = self.repo.diff_tree_to_tree(
                        None,
                        Some(&untracked_tree),
                        Some(&mut diff_opts),
                    ) {
                        if let Ok(mut extra_files) = self.collect_diff_files(&untracked_diff, false, true) {
                            for f in &mut extra_files {
                                f.kind = FileChangeKind::Untracked;
                            }
                            detail.files.extend(extra_files);
                        }
                    }
                }
            }
        }
        Ok(detail)
    }

    /// 读取指定提交快照下的完整文件树路径列表（最多 50,000 条）
    #[allow(dead_code)]
    pub fn load_commit_tree(&self, oid_hex: &str) -> Result<Vec<TreeEntryItem>> {
        const MAX_TREE_ENTRIES: usize = 50_000;
        let oid = Oid::from_str(oid_hex)
            .with_context(|| format!("无效的 Commit Hash: {oid_hex}"))?;
        let commit = self.repo.find_commit(oid)?;
        let tree = commit.tree()?;
        let mut items = Vec::new();

        tree.walk(TreeWalkMode::PreOrder, |root, entry| {
            if items.len() >= MAX_TREE_ENTRIES {
                return TreeWalkResult::Abort;
            }
            if entry.kind() == Some(ObjectType::Blob) {
                if let Some(name) = entry.name() {
                    let path = if root.is_empty() {
                        name.to_string()
                    } else {
                        format!("{root}{name}")
                    };
                    items.push(TreeEntryItem {
                        path,
                        oid: entry.id().to_string(),
                    });
                }
            }
            TreeWalkResult::Ok
        })?;

        Ok(items)
    }

    fn list_tree_children(tree: &git2::Tree<'_>, dir_path: &str) -> Vec<TreeDirEntry> {
        let prefix = dir_path.trim_matches('/');
        let mut entries = Vec::new();
        for entry in tree.iter() {
            let Some(name) = entry.name() else {
                continue;
            };
            let is_dir = match entry.kind() {
                Some(ObjectType::Tree) => true,
                Some(ObjectType::Blob) => false,
                _ => continue,
            };
            let path = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            entries.push(TreeDirEntry {
                name: name.to_string(),
                path,
                oid: entry.id().to_string(),
                is_dir,
            });
        }
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.name.cmp(&b.name))
        });
        entries
    }

    /// 按目录懒加载指定提交快照中的单层目录内容（`dir_path` 为空表示根目录）
    pub fn load_commit_tree_dir(&self, oid_hex: &str, dir_path: &str) -> Result<Vec<TreeDirEntry>> {
        let oid = Oid::from_str(oid_hex)
            .with_context(|| format!("无效的 Commit Hash: {oid_hex}"))?;
        let commit = self.repo.find_commit(oid)?;
        let root_tree = commit.tree()?;
        let normalized = dir_path.trim_matches('/');
        if normalized.is_empty() {
            return Ok(Self::list_tree_children(&root_tree, ""));
        }
        let entry = root_tree
            .get_path(Path::new(normalized))
            .with_context(|| format!("提交中找不到目录: {normalized}"))?;
        let obj = entry.to_object(&self.repo)?;
        let sub_tree = obj
            .peel_to_tree()
            .with_context(|| format!("路径不是目录: {normalized}"))?;
        Ok(Self::list_tree_children(&sub_tree, normalized))
    }

    /// 初始化加载提交文件树：仅读取根目录（第 1 层）并在规模适中时预展开第 2 层，深层目录按需点击懒加载
    pub fn load_commit_tree_initial(
        &self,
        oid_hex: &str,
    ) -> Result<(BTreeMap<String, Vec<TreeDirEntry>>, HashSet<String>)> {
        const MAX_AUTO_EXPAND_TOP_DIRS: usize = 8;
        const MAX_INITIAL_VISIBLE_ROWS: usize = 100;

        let oid = Oid::from_str(oid_hex)
            .with_context(|| format!("无效的 Commit Hash: {oid_hex}"))?;
        let commit = self.repo.find_commit(oid)?;
        let root_tree = commit.tree()?;

        let root_entries = Self::list_tree_children(&root_tree, "");
        let mut children_map = BTreeMap::new();
        let mut expanded_dirs = HashSet::new();

        let top_dirs: Vec<String> = root_entries
            .iter()
            .filter(|e| e.is_dir)
            .map(|e| e.path.clone())
            .collect();
        let mut visible_rows = root_entries.len();
        children_map.insert(String::new(), root_entries);

        if top_dirs.len() <= MAX_AUTO_EXPAND_TOP_DIRS {
            for dir_path in top_dirs {
                if let Ok(entry) = root_tree.get_path(Path::new(&dir_path))
                    && let Ok(obj) = entry.to_object(&self.repo)
                    && let Ok(sub_tree) = obj.peel_to_tree()
                {
                    let sub_entries = Self::list_tree_children(&sub_tree, &dir_path);
                    let sub_len = sub_entries.len();
                    children_map.insert(dir_path.clone(), sub_entries);
                    if visible_rows + sub_len <= MAX_INITIAL_VISIBLE_ROWS {
                        expanded_dirs.insert(dir_path);
                        visible_rows += sub_len;
                    }
                }
            }
        }

        Ok((children_map, expanded_dirs))
    }

    /// 读取指定提交中单个文件的完整原始字节（供「复制内容 / 另存为」使用）。
    /// 若该文件在当前提交中被删除，自动回退读取首个父提交中的删除前快照；
    /// 若传入 `max_bytes`，在分配字节前先按 `blob.size()` 做大小上限预检。
    pub fn read_commit_file_bytes(
        &self,
        commit_oid: &str,
        file_path: &str,
        max_bytes: Option<usize>,
    ) -> Result<Vec<u8>> {
        let oid = Oid::from_str(commit_oid)
            .with_context(|| format!("无效的 Commit Hash: {commit_oid}"))?;
        let commit = self.repo.find_commit(oid)?;
        let tree = commit.tree()?;
        let entry = match tree.get_path(Path::new(file_path)) {
            Ok(e) => e,
            Err(_) => {
                if let Ok(parent) = commit.parent(0)
                    && let Ok(parent_tree) = parent.tree()
                    && let Ok(parent_entry) = parent_tree.get_path(Path::new(file_path))
                {
                    parent_entry
                } else {
                    anyhow::bail!("该提交及其父提交中均找不到文件: {file_path}");
                }
            }
        };
        let obj = entry.to_object(&self.repo)?;
        let Some(blob) = obj.as_blob() else {
            anyhow::bail!("目标路径不是文件内容: {file_path}");
        };
        if let Some(limit) = max_bytes
            && blob.size() > limit
        {
            let size_mb = blob.size() as f64 / (1024.0 * 1024.0);
            let limit_mb = limit as f64 / (1024.0 * 1024.0);
            anyhow::bail!(
                "文件过大（{size_mb:.1} MB），超过复制上限（{limit_mb:.0} MB），请改用「另存为...」"
            );
        }
        Ok(blob.content().to_vec())
    }

    /// 读取指定提交中单个文件的内容预览（自动检测二进制并限制大文件预览大小）
    pub fn load_blob_preview(
        &self,
        commit_oid: &str,
        file_path: &str,
    ) -> Result<FilePreviewContent> {
        const MAX_PREVIEW_BYTES: usize = 256 * 1024;
        let oid = Oid::from_str(commit_oid)
            .with_context(|| format!("无效的 Commit Hash: {commit_oid}"))?;
        let commit = self.repo.find_commit(oid)?;
        let tree = commit.tree()?;
        let entry = tree
            .get_path(Path::new(file_path))
            .with_context(|| format!("提交中找不到文件: {file_path}"))?;
        let obj = entry.to_object(&self.repo)?;
        let Some(blob) = obj.as_blob() else {
            return Ok(FilePreviewContent {
                path: file_path.to_string(),
                content: None,
                is_binary: true,
                size: 0,
                truncated: false,
            });
        };

        let bytes = blob.content();
        let size = bytes.len() as u64;
        let check_len = bytes.len().min(8192);
        if bytes[..check_len].contains(&0) {
            return Ok(FilePreviewContent {
                path: file_path.to_string(),
                content: None,
                is_binary: true,
                size,
                truncated: false,
            });
        }

        let truncated = bytes.len() > MAX_PREVIEW_BYTES;
        let slice = if truncated {
            &bytes[..MAX_PREVIEW_BYTES]
        } else {
            bytes
        };
        let text = String::from_utf8_lossy(slice).into_owned();
        Ok(FilePreviewContent {
            path: file_path.to_string(),
            content: Some(text),
            is_binary: false,
            size,
            truncated,
        })
    }

    /// 读取仓库中所有已配置的子模块（Submodules）及其当前状态
    pub fn load_submodules(&self) -> Result<Vec<SubmoduleInfo>> {
        let Ok(submodules) = self.repo.submodules() else {
            return Ok(Vec::new());
        };
        let mut list = Vec::with_capacity(submodules.len());
        for sm in submodules {
            let name = sm.name().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let path = sm.path().to_string_lossy().replace('\\', "/");
            let url = sm.url().map(ToOwned::to_owned);
            let head_oid = sm.head_id().map(|id| id.to_string());
            let workdir_oid = sm.workdir_id().map(|id| id.to_string());
            let status = match self.repo.submodule_status(&name, SubmoduleIgnore::Unspecified) {
                Ok(st) => {
                    if st.contains(SubmoduleStatus::WD_UNINITIALIZED) {
                        SubmoduleStatusKind::Uninitialized
                    } else if !st.contains(SubmoduleStatus::IN_WD) {
                        SubmoduleStatusKind::Missing
                    } else if st.intersects(
                        SubmoduleStatus::WD_INDEX_MODIFIED
                            | SubmoduleStatus::WD_WD_MODIFIED
                            | SubmoduleStatus::WD_UNTRACKED,
                    ) {
                        SubmoduleStatusKind::Modified
                    } else if st.contains(SubmoduleStatus::WD_MODIFIED) {
                        SubmoduleStatusKind::OutOfSync
                    } else {
                        SubmoduleStatusKind::Clean
                    }
                }
                Err(_) => SubmoduleStatusKind::Uninitialized,
            };
            list.push(SubmoduleInfo {
                name,
                path,
                url,
                head_oid,
                workdir_oid,
                status,
            });
        }
        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(list)
    }

    /// 读取单个文件的提交历史（从 HEAD 沿拓扑+时间顺序遍历，最多扫描 10000 条提交）
    pub fn load_file_history(&self, path: &str, max_commits: usize) -> Result<Vec<FileHistoryEntry>> {
        let norm = path.replace('\\', "/");
        let target_path = Path::new(&norm);
        let mut revwalk = self.repo.revwalk()?;
        revwalk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
        if revwalk.push_head().is_err() {
            return Ok(Vec::new());
        }

        let mut entries = Vec::new();
        let mut scanned = 0usize;
        for oid_res in revwalk {
            if entries.len() >= max_commits || scanned >= 10_000 {
                break;
            }
            scanned += 1;
            let Ok(oid) = oid_res else { continue };
            let Ok(commit) = self.repo.find_commit(oid) else {
                continue;
            };
            let Ok(tree) = commit.tree() else { continue };
            let curr_id = tree.get_path(target_path).ok().map(|e| e.id());

            let change_kind = if commit.parent_count() == 0 {
                if curr_id.is_some() {
                    Some(FileChangeKind::Added)
                } else {
                    None
                }
            } else if commit.parent_count() == 1 {
                let prev_id = commit
                    .parent(0)
                    .ok()
                    .and_then(|p| p.tree().ok())
                    .and_then(|t| t.get_path(target_path).ok())
                    .map(|e| e.id());
                if curr_id != prev_id {
                    Some(match (prev_id, curr_id) {
                        (None, Some(_)) => FileChangeKind::Added,
                        (Some(_), None) => FileChangeKind::Deleted,
                        _ => FileChangeKind::Modified,
                    })
                } else {
                    None
                }
            } else {
                // 合并提交仅当该文件与所有父提交均不同时记录（等价 git log 默认简化）
                let mut differs_from_all = true;
                let mut any_parent_had = false;
                for i in 0..commit.parent_count() {
                    let p_id = commit
                        .parent(i)
                        .ok()
                        .and_then(|p| p.tree().ok())
                        .and_then(|t| t.get_path(target_path).ok())
                        .map(|e| e.id());
                    if p_id.is_some() {
                        any_parent_had = true;
                    }
                    if p_id == curr_id {
                        differs_from_all = false;
                        break;
                    }
                }
                if differs_from_all {
                    Some(match (any_parent_had, curr_id) {
                        (false, Some(_)) => FileChangeKind::Added,
                        (true, None) => FileChangeKind::Deleted,
                        _ => FileChangeKind::Modified,
                    })
                } else {
                    None
                }
            };

            if let Some(kind) = change_kind {
                let oid_str = oid.to_string();
                let short_oid = oid_str.chars().take(7).collect();
                let sig = commit.author();
                entries.push(FileHistoryEntry {
                    oid: oid_str,
                    short_oid,
                    author_name: sig.name().unwrap_or("Unknown").to_string(),
                    author_email: sig.email().unwrap_or("").to_string(),
                    timestamp: commit.time().seconds(),
                    summary: commit.summary().unwrap_or("(无提交说明)").to_string(),
                    change_kind: kind,
                });
            }
        }
        Ok(entries)
    }

    /// 读取指定提交中单个文件的 Diff（用于文件历史视图右侧对比）
    pub fn load_file_history_diff(
        &self,
        commit_oid: &str,
        path: &str,
        load_opts: DiffLoadOptions,
    ) -> Result<Option<DiffFile>> {
        let oid = Oid::from_str(commit_oid)
            .with_context(|| format!("无效的 Commit Hash: {commit_oid}"))?;
        let commit = self.repo.find_commit(oid)?;
        let commit_tree = commit.tree()?;
        let parent_tree = if commit.parent_count() > 0 {
            Some(commit.parent(0)?.tree()?)
        } else {
            None
        };

        let norm = path.replace('\\', "/");
        let mut diff_opts = DiffOptions::new();
        diff_opts
            .pathspec(&norm)
            .context_lines(load_opts.context_lines);
        if load_opts.ignore_whitespace {
            diff_opts.ignore_whitespace(true);
        }

        let diff = self.repo.diff_tree_to_tree(
            parent_tree.as_ref(),
            Some(&commit_tree),
            Some(&mut diff_opts),
        )?;
        let files = self.collect_diff_files(&diff, false, load_opts.auto_split_hunks)?;
        Ok(files.into_iter().next())
    }
    /// 对比任意两个提交或分支的树差异
    pub fn load_compare_diff(
        &self,
        base_spec: &str,
        head_spec: &str,
        base_label: String,
        head_label: String,
        load_opts: DiffLoadOptions,
    ) -> Result<CompareDetail> {
        let base_commit = self
            .repo
            .revparse_single(base_spec)
            .with_context(|| format!("无法解析基准提交: {base_spec}"))?
            .peel_to_commit()?;
        let head_commit = self
            .repo
            .revparse_single(head_spec)
            .with_context(|| format!("无法解析目标提交: {head_spec}"))?
            .peel_to_commit()?;

        let base_tree = base_commit.tree()?;
        let head_tree = head_commit.tree()?;

        let mut diff_opts = DiffOptions::new();
        diff_opts.context_lines(load_opts.context_lines);
        if load_opts.ignore_whitespace {
            diff_opts.ignore_whitespace(true);
        }

        let mut diff = self.repo.diff_tree_to_tree(
            Some(&base_tree),
            Some(&head_tree),
            Some(&mut diff_opts),
        )?;
        let mut find_opts = DiffFindOptions::new();
        find_opts.renames(true);
        let _ = diff.find_similar(Some(&mut find_opts));
        let files = if diff.deltas().len() > LAZY_DIFF_FILE_THRESHOLD {
            self.collect_diff_files_metadata_only(&diff)
        } else {
            self.collect_diff_files(&diff, false, load_opts.auto_split_hunks)?
        };
        let total_additions = files.iter().map(|f| f.additions).sum();
        let total_deletions = files.iter().map(|f| f.deletions).sum();

        Ok(CompareDetail {
            base: CompareTarget {
                label: base_label,
                oid: base_commit.id().to_string(),
            },
            head: CompareTarget {
                label: head_label,
                oid: head_commit.id().to_string(),
            },
            files,
            total_additions,
            total_deletions,
        })
    }

    /// 按需加载大对比中单个文件的完整 Diff Hunk
    pub fn load_compare_single_file_diff(
        &self,
        base_oid: &str,
        head_oid: &str,
        file_path: &str,
        load_opts: DiffLoadOptions,
    ) -> Result<Option<DiffFile>> {
        let base_commit = self.repo.find_commit(Oid::from_str(base_oid)?)?;
        let head_commit = self.repo.find_commit(Oid::from_str(head_oid)?)?;
        let base_tree = base_commit.tree()?;
        let head_tree = head_commit.tree()?;
        let mut diff_opts = DiffOptions::new();
        diff_opts.context_lines(load_opts.context_lines);
        if load_opts.ignore_whitespace {
            diff_opts.ignore_whitespace(true);
        }
        let mut diff = self.repo.diff_tree_to_tree(
            Some(&base_tree),
            Some(&head_tree),
            Some(&mut diff_opts),
        )?;
        let mut find_opts = DiffFindOptions::new();
        find_opts.renames(true);
        let _ = diff.find_similar(Some(&mut find_opts));
        let norm_path = file_path.replace('\\', "/");
        Ok(find_delta_index_by_path(&diff, &norm_path)
            .and_then(|idx| self.collect_diff_file_at(&diff, idx, false, load_opts.auto_split_hunks)))
    }

    /// 读取 HEAD 的 Reflog 移动历史记录
    pub fn load_reflog(&self, max_entries: usize) -> Result<Vec<ReflogEntryInfo>> {
        let Ok(reflog) = self.repo.reflog("HEAD") else {
            return Ok(Vec::new());
        };
        let count = reflog.len().min(max_entries);
        let mut entries = Vec::with_capacity(count);
        for idx in 0..count {
            let Some(entry) = reflog.get(idx) else {
                continue;
            };
            let oid_str = entry.id_new().to_string();
            let short_oid: String = oid_str.chars().take(7).collect();
            let raw_msg = entry.message().unwrap_or("").trim();
            let (action, message) = if let Some((act, rest)) = raw_msg.split_once(':') {
                (act.trim().to_string(), rest.trim().to_string())
            } else {
                ("other".to_string(), raw_msg.to_string())
            };
            let sig = entry.committer();
            entries.push(ReflogEntryInfo {
                index: idx,
                selector: format!("HEAD@{{{idx}}}"),
                oid: oid_str,
                short_oid,
                action,
                message,
                committer: sig.name().unwrap_or("Unknown").to_string(),
                timestamp: sig.when().seconds(),
            });
        }
        Ok(entries)
    }
}

const MAX_IMAGE_PREVIEW_BYTES: usize = 10 * 1024 * 1024;

fn image_diff_cache_dir() -> PathBuf {
    if let Some(dirs) = directories::ProjectDirs::from("io", "gitloom", "GitLoom") {
        dirs.cache_dir().join("image_diff")
    } else {
        std::env::temp_dir().join("gitloom_image_diff")
    }
}

fn fnv1a_64_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}_{}", bytes.len())
}

fn cache_image_bytes(bytes: &[u8], rel_path: &str) -> Option<ImageSide> {
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_PREVIEW_BYTES {
        return None;
    }
    let ext = rel_path
        .rsplit('.')
        .next()
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "png".to_string());
    let dir = image_diff_cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    let file_path = dir.join(format!("{}.{ext}", fnv1a_64_hex(bytes)));
    if !file_path.exists() {
        std::fs::write(&file_path, bytes).ok()?;
    }
    let (width, height) = parse_image_dimensions(bytes)
        .map(|(w, h)| (Some(w), Some(h)))
        .unwrap_or((None, None));
    Some(ImageSide {
        path: file_path,
        size: bytes.len() as u64,
        width,
        height,
    })
}

fn materialize_workdir_image(full_path: &Path, rel_path: &str) -> Option<ImageSide> {
    let meta = std::fs::metadata(full_path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_IMAGE_PREVIEW_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(full_path).ok()?;
    cache_image_bytes(&bytes, rel_path)
}

/// 零依赖解析常见图片格式（PNG / GIF / BMP / JPEG / WebP）的像素尺寸
pub(crate) fn parse_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8 字节签名 + IHDR 宽高
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }
    // GIF87a / GIF89a
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
        let h = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        return Some((w, h));
    }
    // BMP
    if bytes.len() >= 26 && &bytes[0..2] == b"BM" {
        let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
        let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return Some((w, h));
    }
    // WebP (RIFF....WEBP)
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        if &bytes[12..16] == b"VP8X" {
            let w = 1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
            let h = 1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
            return Some((w, h));
        }
        if &bytes[12..16] == b"VP8 " && bytes.len() >= 30 {
            let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
            return Some((w, h));
        }
        if &bytes[12..16] == b"VP8L" && bytes.len() >= 25 {
            let b0 = u32::from(bytes[21]);
            let b1 = u32::from(bytes[22]);
            let b2 = u32::from(bytes[23]);
            let b3 = u32::from(bytes[24]);
            let bits = b0 | (b1 << 8) | (b2 << 16) | (b3 << 24);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            return Some((w, h));
        }
    }
    // JPEG: 扫描 SOF0/SOF1/SOF2 段
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if matches!(marker, 0xC0 | 0xC1 | 0xC2) {
                if i + 7 <= bytes.len() {
                    let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
                    let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
                    return Some((w, h));
                }
                break;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
            if seg_len < 2 {
                break;
            }
            i += seg_len;
        }
    }
    None
}

/// 统计字节切片中的文本行数（末尾是否带换行符均按自然行数计算）
fn count_text_lines(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    if bytes.last() == Some(&b'\n') {
        newlines
    } else {
        newlines + 1
    }
}

/// 热点文件与增删行数统计最多采样的非合并提交数（保障超大仓库也能在后台快速返回）
const MAX_INSIGHTS_HOTSPOT_COMMITS: usize = 800;
/// 单个文件体积超过该阈值（512 KB）时跳过逐行 diff 统计，仅计入修改次数（避免 lockfile / 打包产物拖慢热点分析）
const MAX_INSIGHTS_HOTSPOT_BLOB_BYTES: i64 = 512 * 1024;
/// 热点文件扫描启用多线程并行的最小提交数阈值
const INSIGHTS_HOTSPOT_PARALLEL_THRESHOLD: usize = 16;
/// 热点文件并行扫描最大工作线程数（平衡多核吞吐与磁盘/packfile 锁竞争）
const MAX_INSIGHTS_HOTSPOT_WORKERS: usize = 6;

/// 根据按时间升序排列的每日提交次数（末尾元素为今天），计算当前连续提交天数与最长连续天数。
/// 若今天尚未提交但昨天有提交，当前连续天数从昨天起算，避免清晨尚未提交时归零。
pub(crate) fn compute_streaks_from_daily_counts(daily_counts: &[usize]) -> (usize, usize) {
    let mut longest = 0usize;
    let mut run = 0usize;
    for &c in daily_counts {
        if c > 0 {
            run += 1;
            if run > longest {
                longest = run;
            }
        } else {
            run = 0;
        }
    }

    let mut current = 0usize;
    if let Some(&last) = daily_counts.last() {
        let mut idx = daily_counts.len();
        if last == 0 && daily_counts.len() >= 2 && daily_counts[daily_counts.len() - 2] > 0 {
            idx = daily_counts.len() - 1;
        }
        while idx > 0 {
            idx -= 1;
            if daily_counts[idx] > 0 {
                current += 1;
            } else {
                break;
            }
        }
    }
    (current, longest)
}

/// 计算活跃天数占比（百分比整数）
pub(crate) fn compute_insights_active_rate_pct(active_days: usize, window_days: usize) -> usize {
    if window_days > 0 {
        (((active_days as f64 / window_days as f64) * 100.0).round() as usize).min(100)
    } else {
        0
    }
}

/// 计算近 12 周周均提交数与近 4 周较前 4 周的环比百分比
pub(crate) fn compute_12w_velocity(week_counts: &[usize]) -> (f64, Option<i32>) {
    if week_counts.is_empty() {
        return (0.0, None);
    }
    let sum: usize = week_counts.iter().sum();
    let avg = sum as f64 / week_counts.len() as f64;
    if week_counts.len() < 8 {
        return (avg, None);
    }
    let n = week_counts.len();
    let last4: usize = week_counts[n - 4..n].iter().sum();
    let prev4: usize = week_counts[n - 8..n - 4].iter().sum();
    let delta = if prev4 == 0 {
        if last4 == 0 { Some(0) } else { Some(100) }
    } else {
        Some((((last4 as f64 - prev4 as f64) / prev4 as f64) * 100.0).round() as i32)
    };
    (avg, delta)
}

impl GitReader {
    /// 按需计算单仓库 52/53 周热力图、连续提交天数、近 12 周趋势、贡献者与热点文件排行
    #[cfg(test)]
    pub fn load_repo_insights(
        &self,
        range: InsightsRange,
        branch_scope: InsightsBranchScope,
        author_filter: Option<&str>,
    ) -> Result<RepoInsightsData> {
        self.load_repo_insights_with_hotspot_limit(
            range,
            branch_scope,
            author_filter,
            MAX_INSIGHTS_HOTSPOT_COMMITS,
        )
    }

    /// 阶段 1（快速路径）：仅遍历提交元数据，计算 KPI、52/53 周热力图、近 12 周趋势与贡献者，
    /// 同时收集待扫描热点文件的 `(commit_oid, timestamp)` 列表，不执行任何 tree/blob diff。
    pub fn load_repo_insights_base(
        &self,
        range: InsightsRange,
        branch_scope: InsightsBranchScope,
        author_filter: Option<&str>,
    ) -> Result<(RepoInsightsData, Vec<(Oid, i64)>)> {
        self.load_repo_insights_base_with_hotspot_limit(
            range,
            branch_scope,
            author_filter,
            MAX_INSIGHTS_HOTSPOT_COMMITS,
        )
    }

    /// 阶段 2（多核并行热点扫描）：对阶段 1 收集的非合并提交列表并行执行 tree diff 与 C 层 `Patch::line_stats()`，
    /// 自动跳过二进制文件与超过 512 KB 的大文件行统计（仍保留触达次数）。
    pub fn compute_insights_hotspots(
        repo_path: &Path,
        commits: &[(Oid, i64)],
    ) -> Result<Vec<InsightsHotspotFile>> {
        if commits.is_empty() {
            return Ok(Vec::new());
        }
        let git_dir = Repository::open(repo_path)
            .or_else(|_| Repository::discover(repo_path))
            .with_context(|| format!("无法打开 Git 仓库以统计热点文件: {}", repo_path.display()))?
            .path()
            .to_path_buf();
        compute_insights_hotspots_from_git_dir(&git_dir, commits)
    }

    #[cfg(test)]
    fn load_repo_insights_with_hotspot_limit(
        &self,
        range: InsightsRange,
        branch_scope: InsightsBranchScope,
        author_filter: Option<&str>,
        hotspot_limit: usize,
    ) -> Result<RepoInsightsData> {
        let (mut data, hotspot_candidates) = self.load_repo_insights_base_with_hotspot_limit(
            range,
            branch_scope,
            author_filter,
            hotspot_limit,
        )?;
        data.hotspot_commits_scanned = hotspot_candidates.len();
        data.hotspots =
            compute_insights_hotspots_from_git_dir(self.repo.path(), &hotspot_candidates)?;
        Ok(data)
    }

    fn load_repo_insights_base_with_hotspot_limit(
        &self,
        range: InsightsRange,
        branch_scope: InsightsBranchScope,
        author_filter: Option<&str>,
        hotspot_limit: usize,
    ) -> Result<(RepoInsightsData, Vec<(Oid, i64)>)> {
        let head_oid = self
            .repo
            .head()
            .ok()
            .and_then(|h| h.target())
            .map(|o| o.to_string())
            .unwrap_or_default();
        let branch_name = self
            .repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().map(ToOwned::to_owned))
            .unwrap_or_else(|| "HEAD".to_string());

        let today = Local::now().date_naive();
        let end_dow = today.weekday().num_days_from_sunday() as usize;
        let grid_days = 52 * 7 + end_dow + 1;
        let grid_start = today - ChronoDuration::days((grid_days - 1) as i64);

        let mut heatmap_days: Vec<InsightsDayCell> = (0..grid_days)
            .map(|i| {
                let d = grid_start + ChronoDuration::days(i as i64);
                InsightsDayCell {
                    date: d.format("%Y-%m-%d").to_string(),
                    month: d.month(),
                    day: d.day(),
                    weekday: d.weekday().num_days_from_sunday(),
                    days_ago: grid_days - 1 - i,
                    count: 0,
                    commits: Vec::new(),
                }
            })
            .collect();

        let range_cutoff_days: Option<usize> = match range {
            InsightsRange::Days90 => Some(90),
            InsightsRange::Days365 => Some(365),
            InsightsRange::All => None,
        };

        let mut revwalk = self.repo.revwalk()?;
        revwalk.set_sorting(Sort::TIME)?;
        match branch_scope {
            InsightsBranchScope::AllBranches => {
                let _ = revwalk.push_glob("refs/heads/*");
                let _ = revwalk.push_glob("refs/remotes/*");
                let _ = revwalk.push_head();
            }
            InsightsBranchScope::CurrentBranch => {
                let _ = revwalk.push_head();
            }
        }

        let mut total_commits = 0usize;
        let mut active_dates: HashSet<NaiveDate> = HashSet::new();
        let mut earliest_days_ago = 0usize;
        let mut contributors_map: HashMap<String, InsightsContributor> = HashMap::new();
        let mut hotspot_candidates: Vec<(Oid, i64)> =
            Vec::with_capacity(hotspot_limit.min(MAX_INSIGHTS_HOTSPOT_COMMITS));
        let mut hotspot_truncated = false;
        let author_filter_lower = author_filter.map(|f| f.trim().to_lowercase());

        for oid_res in revwalk {
            let oid = oid_res?;
            let commit = self.repo.find_commit(oid)?;
            let ts = commit.time().seconds();
            let commit_date = DateTime::from_timestamp(ts, 0)
                .map(|dt| dt.with_timezone(&Local).date_naive())
                .unwrap_or(today);
            let days_ago_signed = (today - commit_date).num_days();
            let in_grid = days_ago_signed >= 0 && (days_ago_signed as usize) < grid_days;
            let in_range = match range_cutoff_days {
                Some(limit) => days_ago_signed >= 0 && (days_ago_signed as usize) < limit,
                None => true,
            };

            if !in_grid && !in_range {
                if range_cutoff_days.is_some() && days_ago_signed > (grid_days as i64 + 14) {
                    break;
                }
                continue;
            }

            let author_sig = commit.author();
            let author_name = author_sig.name().unwrap_or("Unknown").to_string();
            let author_email = author_sig.email().unwrap_or("").to_string();
            let author_key = author_name.to_lowercase();
            let author_matches =
                author_filter_lower.as_deref().is_none_or(|f| author_key == f);

            if in_range {
                let entry = contributors_map
                    .entry(author_key)
                    .or_insert_with(|| InsightsContributor {
                        name: author_name.clone(),
                        email: author_email.clone(),
                        commits: 0,
                    });
                entry.commits += 1;
            }

            if author_matches {
                if in_range {
                    total_commits += 1;
                    if days_ago_signed >= 0 {
                        active_dates.insert(commit_date);
                        earliest_days_ago = earliest_days_ago.max(days_ago_signed as usize);
                    }
                }
                if in_grid {
                    let idx = grid_days - 1 - (days_ago_signed as usize);
                    let cell = &mut heatmap_days[idx];
                    cell.count += 1;
                    if cell.commits.len() < 20 {
                        let oid_str = oid.to_string();
                        let short_oid: String = oid_str.chars().take(7).collect();
                        let summary = commit.summary().unwrap_or("").to_string();
                        cell.commits.push(InsightsDayCommit {
                            oid: oid_str,
                            short_oid,
                            summary,
                            author: author_name.clone(),
                            timestamp: ts,
                        });
                    }
                }
            }

            // 热点文件采样预算只消耗在当前作者筛选命中的非合并提交上，避免他人提交挤占名额
            if in_range && author_matches && commit.parent_count() <= 1 {
                if hotspot_candidates.len() < hotspot_limit {
                    hotspot_candidates.push((oid, ts));
                } else {
                    hotspot_truncated = true;
                }
            }
        }

        let daily_counts: Vec<usize> = heatmap_days.iter().map(|d| d.count).collect();
        let (current_streak, longest_streak) = compute_streaks_from_daily_counts(&daily_counts);

        let mut weekly_trend = Vec::with_capacity(12);
        for w in (0..12usize).rev() {
            let start_offset = w * 7;
            let end_offset = start_offset + 6;
            let mut sum = 0usize;
            let start_d = today - ChronoDuration::days(end_offset as i64);
            let end_d = today - ChronoDuration::days(start_offset as i64);
            for cell in &heatmap_days {
                if cell.days_ago >= start_offset && cell.days_ago <= end_offset {
                    sum += cell.count;
                }
            }
            weekly_trend.push(InsightsWeekPoint {
                week_index: 11 - w,
                weeks_ago: w,
                start_label: start_d.format("%m-%d").to_string(),
                end_label: end_d.format("%m-%d").to_string(),
                count: sum,
            });
        }
        let week_counts: Vec<usize> = weekly_trend.iter().map(|w| w.count).collect();
        let (avg_weekly_12w, velocity_delta_pct) = compute_12w_velocity(&week_counts);

        let mut contributors: Vec<InsightsContributor> = contributors_map.into_values().collect();
        contributors.sort_by(|a, b| b.commits.cmp(&a.commits).then_with(|| a.name.cmp(&b.name)));
        let contributors_total_commits = contributors.iter().map(|c| c.commits).sum();
        contributors.truncate(12);

        let window_days = match range {
            InsightsRange::Days90 => 90,
            InsightsRange::Days365 => 365,
            InsightsRange::All => earliest_days_ago.saturating_add(1).max(1),
        };

        let data = RepoInsightsData {
            head_oid,
            branch_name,
            range,
            branch_scope,
            author_filter: author_filter.map(ToOwned::to_owned),
            total_commits,
            active_days: active_dates.len(),
            window_days,
            current_streak,
            longest_streak,
            avg_weekly_12w,
            velocity_delta_pct,
            heatmap_days,
            weekly_trend,
            contributors,
            contributors_total_commits,
            hotspots: Vec::new(),
            hotspot_commits_scanned: 0,
            hotspot_truncated,
        };
        Ok((data, hotspot_candidates))
    }
}

/// 使用单仓库实例扫描一批提交的热点文件与增删行数。
/// 通过 `DiffOptions::max_size` + `Patch::from_diff` + `Patch::line_stats()` 在 C 层完成行统计，
/// 避免 Rust 侧每行回调与路径重复分配。
fn scan_hotspot_commits_batch(
    repo: &Repository,
    commits: &[(Oid, i64)],
) -> Result<HashMap<String, InsightsHotspotFile>> {
    let mut hotspots_map: HashMap<String, InsightsHotspotFile> = HashMap::new();
    let mut touched_in_commit: HashSet<String> = HashSet::new();

    for &(oid, ts) in commits {
        let commit = repo.find_commit(oid)?;
        let commit_tree = commit.tree()?;
        let parent_tree = if commit.parent_count() == 1 {
            Some(commit.parent(0)?.tree()?)
        } else {
            None
        };
        let mut opts = DiffOptions::new();
        opts.context_lines(0)
            .disable_pathspec_match(true)
            .max_size(MAX_INSIGHTS_HOTSPOT_BLOB_BYTES);
        let diff = repo.diff_tree_to_tree(
            parent_tree.as_ref(),
            Some(&commit_tree),
            Some(&mut opts),
        )?;

        touched_in_commit.clear();
        for (idx, delta) in diff.deltas().enumerate() {
            let Some(p) = delta.new_file().path().or_else(|| delta.old_file().path()) else {
                continue;
            };
            let path_str = p.to_string_lossy().replace('\\', "/");

            let (file_add, file_del) = if delta.flags().is_binary() {
                (0, 0)
            } else if let Ok(Some(patch)) = git2::Patch::from_diff(&diff, idx) {
                if patch.delta().flags().is_binary() {
                    (0, 0)
                } else {
                    patch
                        .line_stats()
                        .map(|(_, add, del)| (add, del))
                        .unwrap_or((0, 0))
                }
            } else {
                (0, 0)
            };

            let is_new_touch = touched_in_commit.insert(path_str.clone());
            let h = hotspots_map
                .entry(path_str.clone())
                .or_insert_with(|| InsightsHotspotFile {
                    path: path_str,
                    touches: 0,
                    additions: 0,
                    deletions: 0,
                    last_timestamp: ts,
                });
            if is_new_touch {
                h.touches += 1;
            }
            h.additions += file_add;
            h.deletions += file_del;
            if ts > h.last_timestamp {
                h.last_timestamp = ts;
            }
        }
    }

    Ok(hotspots_map)
}

fn merge_hotspots_maps(
    target: &mut HashMap<String, InsightsHotspotFile>,
    incoming: HashMap<String, InsightsHotspotFile>,
) {
    for (path, item) in incoming {
        match target.get_mut(&path) {
            Some(existing) => {
                existing.touches += item.touches;
                existing.additions += item.additions;
                existing.deletions += item.deletions;
                if item.last_timestamp > existing.last_timestamp {
                    existing.last_timestamp = item.last_timestamp;
                }
            }
            None => {
                target.insert(path, item);
            }
        }
    }
}

fn compute_insights_hotspots_from_git_dir(
    git_dir: &Path,
    commits: &[(Oid, i64)],
) -> Result<Vec<InsightsHotspotFile>> {
    if commits.is_empty() {
        return Ok(Vec::new());
    }

    let worker_count = if commits.len() < INSIGHTS_HOTSPOT_PARALLEL_THRESHOLD {
        1
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, MAX_INSIGHTS_HOTSPOT_WORKERS)
            .min(commits.len().div_ceil(8))
            .max(1)
    };

    let merged: HashMap<String, InsightsHotspotFile> = if worker_count <= 1 {
        let repo = Repository::open(git_dir)?;
        scan_hotspot_commits_batch(&repo, commits)?
    } else {
        let chunk_size = commits.len().div_ceil(worker_count);
        let mut combined = HashMap::new();
        std::thread::scope(|scope| -> Result<()> {
            let mut handles = Vec::with_capacity(worker_count);
            for chunk in commits.chunks(chunk_size) {
                handles.push(scope.spawn(move || -> Result<HashMap<String, InsightsHotspotFile>> {
                    let worker_repo = Repository::open(git_dir)?;
                    scan_hotspot_commits_batch(&worker_repo, chunk)
                }));
            }
            for handle in handles {
                let partial = handle
                    .join()
                    .map_err(|_| anyhow::anyhow!("热点文件并行统计线程异常退出"))??;
                merge_hotspots_maps(&mut combined, partial);
            }
            Ok(())
        })?;
        combined
    };

    let mut hotspots: Vec<InsightsHotspotFile> = merged.into_values().collect();
    hotspots.sort_by(|a, b| {
        b.touches
            .cmp(&a.touches)
            .then_with(|| (b.additions + b.deletions).cmp(&(a.additions + a.deletions)))
            .then_with(|| a.path.cmp(&b.path))
    });
    hotspots.truncate(15);
    Ok(hotspots)
}

#[cfg(test)]
mod tests {
    use super::*;
    use git2::Signature;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn test_count_text_lines() {
        assert_eq!(count_text_lines(b""), 0);
        assert_eq!(count_text_lines(b"hello"), 1);
        assert_eq!(count_text_lines(b"hello\n"), 1);
        assert_eq!(count_text_lines(b"a\nb\nc"), 3);
        assert_eq!(count_text_lines(b"a\r\nb\r\n"), 2);
    }

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tine_test_{prefix}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn commit_file(
        repo: &Repository,
        rel_path: &str,
        content: &str,
        message: &str,
        parents: &[&git2::Commit<'_>],
        time_secs: i64,
    ) -> Oid {
        let full_path = repo.workdir().unwrap().join(rel_path);
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full_path, content).unwrap();

        let mut index = repo.index().unwrap();
        index.add_path(Path::new(rel_path)).unwrap();
        index.write().unwrap();
        let tree_id = index.write_tree().unwrap();
        let tree = repo.find_tree(tree_id).unwrap();

        let sig = Signature::new("Alice", "alice@example.com", &git2::Time::new(time_secs, 0))
            .unwrap();
        repo.commit(Some("HEAD"), &sig, &sig, message, &tree, parents)
            .unwrap()
    }

    #[test]
    fn test_working_tree_line_stats_and_staged_rename() {
        let dir = make_temp_dir("wt_stats_rename");
        let repo = Repository::init(&dir).unwrap();

        let ten_lines: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let c1_oid = commit_file(
            &repo,
            "rename_src.rs",
            &ten_lines,
            "init: rename_src",
            &[],
            1_700_000_000,
        );
        let c1 = repo.find_commit(c1_oid).unwrap();
        let c2_oid = commit_file(
            &repo,
            "staged_mod.rs",
            "s1\ns2\ns3\n",
            "init: staged_mod",
            &[&c1],
            1_700_000_010,
        );
        drop(c1);
        let c2 = repo.find_commit(c2_oid).unwrap();
        commit_file(
            &repo,
            "unstaged_mod.rs",
            "u1\nu2\nu3\n",
            "init: unstaged_mod",
            &[&c2],
            1_700_000_020,
        );
        drop(c2);

        // 纯重命名（内容不变）并暂存
        fs::rename(dir.join("rename_src.rs"), dir.join("rename_dst.rs")).unwrap();
        // 已暂存修改：1 行替换 + 1 行新增 -> +2/-1
        fs::write(dir.join("staged_mod.rs"), "s1\nchanged\ns3\ns4\n").unwrap();
        {
            let mut index = repo.index().unwrap();
            index.remove_path(Path::new("rename_src.rs")).unwrap();
            index.add_path(Path::new("rename_dst.rs")).unwrap();
            index.add_path(Path::new("staged_mod.rs")).unwrap();
            index.write().unwrap();
        }

        // 未暂存修改：1 行替换 + 1 行新增 -> +2/-1
        fs::write(dir.join("unstaged_mod.rs"), "u1\nchanged\nu3\nu4\n").unwrap();
        // 未跟踪文本（末行无换行 -> 3 行）与二进制文件
        fs::write(dir.join("untracked.txt"), "a\nb\nc").unwrap();
        fs::write(dir.join("binary.bin"), [0u8, 1, 2, 0]).unwrap();

        {
            let reader = GitReader::open(&dir).unwrap();
            let status = reader.load_working_tree_status().unwrap();

            let renamed = status
                .staged
                .iter()
                .find(|f| f.kind == Some(FileChangeKind::Renamed))
                .expect("应识别出一个已暂存重命名文件");
            assert_eq!(renamed.path, "rename_src.rs");
            assert_eq!(
                (renamed.additions, renamed.deletions),
                (0, 0),
                "纯重命名不应产生增删行统计"
            );

            let staged_mod = status
                .staged
                .iter()
                .find(|f| f.path == "staged_mod.rs")
                .expect("应包含已暂存的 staged_mod.rs");
            assert_eq!((staged_mod.additions, staged_mod.deletions), (2, 1));

            let unstaged_mod = status
                .unstaged
                .iter()
                .find(|f| f.path == "unstaged_mod.rs")
                .expect("应包含未暂存的 unstaged_mod.rs");
            assert_eq!((unstaged_mod.additions, unstaged_mod.deletions), (2, 1));

            let untracked = status
                .unstaged
                .iter()
                .find(|f| f.path == "untracked.txt")
                .expect("应包含未跟踪的 untracked.txt");
            assert_eq!((untracked.additions, untracked.deletions), (3, 0));

            let bin = status
                .unstaged
                .iter()
                .find(|f| f.path == "binary.bin")
                .expect("应包含未跟踪的 binary.bin");
            assert_eq!((bin.additions, bin.deletions), (0, 0));
        }

        // 重命名并附带 1 行内容修改后暂存：应统计实际内容差异（+1/-1）而非整文件
        fs::write(
            dir.join("rename_dst.rs"),
            ten_lines.replacen("line 0\n", "line ZERO\n", 1),
        )
        .unwrap();
        {
            let mut index = repo.index().unwrap();
            index.add_path(Path::new("rename_dst.rs")).unwrap();
            index.write().unwrap();
        }
        {
            let reader = GitReader::open(&dir).unwrap();
            let status = reader.load_working_tree_status().unwrap();
            let renamed = status
                .staged
                .iter()
                .find(|f| f.kind == Some(FileChangeKind::Renamed))
                .expect("重命名并修改后仍应识别为已暂存重命名");
            assert_eq!(
                (renamed.additions, renamed.deletions),
                (1, 1),
                "带修改的重命名只应统计实际改动的行数"
            );
        }

        drop(repo);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_reader_branches_tags_commits_diff_and_status() {
        let dir = make_temp_dir("reader");
        let repo = Repository::init(&dir).unwrap();

        // 1. Root commit
        let c1_oid = commit_file(&repo, "hello.txt", "line1\n", "init: 首次提交", &[], 1_700_000_000);
        let c1 = repo.find_commit(c1_oid).unwrap();

        // 2. Second commit modifying hello.txt and adding 中文文件
        let c2_oid = commit_file(
            &repo,
            "hello.txt",
            "line1\nline2\n",
            "feat: 增加第二行",
            &[&c1],
            1_700_000_100,
        );
        let c2 = repo.find_commit(c2_oid).unwrap();

        // 3. Create lightweight tag & secondary branch
        repo.tag_lightweight("v0.1.0", c2.as_object(), false)
            .unwrap();
        repo.branch("feat/ui", &c1, false).unwrap();

        // 设置 feat/ui 的上游跟踪分支为 origin/main
        repo.remote("origin", "https://example.com/test.git")
            .unwrap();
        repo.reference("refs/remotes/origin/main", c2_oid, true, "remote ref")
            .unwrap();
        let mut feature_branch = repo.find_branch("feat/ui", BranchType::Local).unwrap();
        feature_branch.set_upstream(Some("origin/main")).unwrap();

        // 4. Create unstaged untracked file
        fs::write(dir.join("notes.md"), "draft").unwrap();

        let reader = GitReader::open(&dir).unwrap();

        // Branches
        let branches = reader.load_branches().unwrap();
        assert_eq!(branches.len(), 3);
        assert!(branches.iter().any(|b| b.is_head));
        assert!(branches.iter().any(|b| b.name == "feat/ui" && !b.is_head));
        assert_eq!(
            branches
                .iter()
                .find(|b| b.name == "feat/ui")
                .and_then(|b| b.upstream.as_deref()),
            Some("origin/main")
        );
        assert_eq!(
            branches
                .iter()
                .find(|b| b.is_head)
                .and_then(|b| b.upstream.as_deref()),
            None
        );

        // Configured remotes
        assert_eq!(reader.load_remotes().unwrap(), vec!["origin".to_string()]);

        // Tags
        let tags = reader.load_tags().unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].name, "v0.1.0");
        assert_eq!(tags[0].target_oid, c2_oid.to_string());

        // Commits
        let commits = reader.load_commits(None, 100).unwrap();
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].oid, c2_oid.to_string());
        assert_eq!(commits[0].author, "Alice");
        assert_eq!(commits[0].author_email, "alice@example.com");
        assert!(commits[0].refs.iter().any(|r| r.is_tag && r.name == "v0.1.0"));
        assert_eq!(commits[1].oid, c1_oid.to_string());

        // Commit Detail & Diff
        let detail = reader.load_commit_detail(&c2_oid.to_string()).unwrap();
        assert_eq!(detail.files.len(), 1);
        assert_eq!(detail.files[0].path, "hello.txt");
        assert_eq!(detail.files[0].kind, FileChangeKind::Modified);
        assert_eq!(detail.files[0].additions, 1);
        assert_eq!(detail.files[0].deletions, 0);
        assert!(!detail.files[0].hunks.is_empty());

        // Working tree status
        let status = reader.load_working_tree_status().unwrap();
        assert_eq!(status.staged.len(), 0);
        assert_eq!(status.unstaged.len(), 1);
        assert_eq!(status.unstaged[0].path, "notes.md");
        assert_eq!(status.unstaged[0].kind, Some(FileChangeKind::Untracked));

        // Commit tree & blob preview
        let tree_items = reader.load_commit_tree(&c2_oid.to_string()).unwrap();
        assert_eq!(tree_items.len(), 1);
        assert_eq!(tree_items[0].path, "hello.txt");
        let preview = reader
            .load_blob_preview(&c2_oid.to_string(), "hello.txt")
            .unwrap();
        assert!(!preview.is_binary);
        assert_eq!(preview.content.as_deref(), Some("line1\nline2\n"));

        // Submodules (empty by default)
        assert!(reader.load_submodules().unwrap().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_stash_save_list_detail_rename_patch_and_drop() {
        use crate::git::cli;

        let dir = make_temp_dir("stash_e2e");
        cli::run_git(&dir, &["init"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        fs::write(dir.join("base.txt"), "v1\n").unwrap();
        cli::run_git(&dir, &["add", "base.txt"]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "init"]).unwrap();

        // 修改已跟踪文件并新增未跟踪文件
        fs::write(dir.join("base.txt"), "v1\nv2\n").unwrap();
        fs::write(dir.join("new_file.txt"), "hello untracked\n").unwrap();

        cli::stash_save(&dir, Some("临时保存"), true).unwrap();

        let mut reader = GitReader::open(&dir).unwrap();
        let stashes = reader.load_stashes().unwrap();
        assert_eq!(stashes.len(), 1);
        assert_eq!(stashes[0].index, 0);
        assert!(stashes[0].message.contains("临时保存"));

        // 详情中应包含已跟踪改动与未跟踪新文件
        let detail = reader.load_stash_detail(&stashes[0].oid).unwrap();
        assert!(detail.files.iter().any(|f| f.path == "base.txt"));
        assert!(detail.files.iter().any(|f| f.path == "new_file.txt"));

        // 导出补丁文本
        let patch_text = cli::stash_show_patch(&dir, 0).unwrap();
        assert!(patch_text.contains("base.txt"));
        assert!(patch_text.contains("+v2"));

        // 重命名储藏
        cli::stash_rename(&dir, 0, "重命名后的储藏").unwrap();
        let renamed = reader.load_stashes().unwrap();
        assert_eq!(renamed.len(), 1);
        assert!(renamed[0].message.contains("重命名后的储藏"));

        // 应用并删除储藏
        cli::stash_apply(&dir, 0).unwrap();
        let restored = fs::read_to_string(dir.join("base.txt"))
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(restored, "v1\nv2\n");
        assert!(dir.join("new_file.txt").exists());

        cli::stash_drop(&dir, 0).unwrap();
        assert!(reader.load_stashes().unwrap().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_lazy_commit_tree_initial_and_subdir() {
        use crate::git::cli;

        let dir = make_temp_dir("lazy_tree");
        cli::run_git(&dir, &["init"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        fs::create_dir_all(dir.join("src/deep/nested")).unwrap();
        fs::write(dir.join("README.md"), "hello\n").unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.join("src/deep/nested/leaf.rs"), "pub const X: i32 = 1;\n").unwrap();

        cli::run_git(&dir, &["add", "-A"]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "init nested tree"]).unwrap();

        let reader = GitReader::open(&dir).unwrap();
        let commits = reader.load_commits(None, 10).unwrap();
        let oid = &commits[0].oid;

        // 初始加载：根目录与第 1 层目录（src）已加载，深层目录（src/deep）未提前加载
        let (children_map, expanded_dirs) = reader.load_commit_tree_initial(oid).unwrap();
        let root_items = children_map.get("").expect("应包含根目录项");
        assert_eq!(root_items.len(), 2);
        // 目录排在文件前面
        assert!(root_items[0].is_dir);
        assert_eq!(root_items[0].name, "src");
        assert!(!root_items[1].is_dir);
        assert_eq!(root_items[1].name, "README.md");

        assert!(expanded_dirs.contains("src"));
        assert!(!expanded_dirs.contains("src/deep"));
        assert!(!children_map.contains_key("src/deep"));

        // 按需懒加载深层子目录
        let deep_items = reader.load_commit_tree_dir(oid, "src/deep").unwrap();
        assert_eq!(deep_items.len(), 1);
        assert!(deep_items[0].is_dir);
        assert_eq!(deep_items[0].path, "src/deep/nested");

        let nested_items = reader.load_commit_tree_dir(oid, "src/deep/nested").unwrap();
        assert_eq!(nested_items.len(), 1);
        assert!(!nested_items[0].is_dir);
        assert_eq!(nested_items[0].path, "src/deep/nested/leaf.rs");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_three_way_merge_conflict_load_resolve_and_continue() {
        use crate::git::cli;
        use crate::git::merge::{ConflictKind, ConflictResolution};

        let dir = make_temp_dir("merge_conflict_e2e");
        cli::run_git(&dir, &["init", "-b", "main"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        // 基础提交（共同祖先）
        fs::write(dir.join("app.txt"), "header\nvalue = base\nfooter\n").unwrap();
        cli::run_git(&dir, &["add", "app.txt"]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "base"]).unwrap();

        // 创建特性分支并修改同一行
        cli::run_git(&dir, &["checkout", "-b", "feat/conflict"]).unwrap();
        fs::write(dir.join("app.txt"), "header\nvalue = theirs\nfooter\n").unwrap();
        cli::run_git(&dir, &["add", "app.txt"]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "theirs change"]).unwrap();

        // 切回 main 并修改同一行
        cli::run_git(&dir, &["checkout", "main"]).unwrap();
        fs::write(dir.join("app.txt"), "header\nvalue = ours\nfooter\n").unwrap();
        cli::run_git(&dir, &["add", "app.txt"]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "ours change"]).unwrap();

        // 执行合并，预期发生冲突
        let merge_res = cli::merge_branch(&dir, "feat/conflict");
        assert!(merge_res.is_err(), "合并应触发冲突");

        let reader = GitReader::open(&dir).unwrap();
        assert_eq!(reader.operation_state(), RepoOperationState::Merging);

        let status = reader.load_working_tree_status().unwrap();
        assert_eq!(status.conflicted.len(), 1);
        assert_eq!(status.conflicted[0].path, "app.txt");

        // 加载三方冲突详情并验证 Stage 1/2/3 与冲突块解析
        let mut data = reader.load_conflict_file("app.txt").unwrap();
        assert_eq!(data.kind, ConflictKind::BothModified);
        assert!(data.base_content.as_deref().unwrap().contains("value = base"));
        assert!(data.ours_content.as_deref().unwrap().contains("value = ours"));
        assert!(data.theirs_content.as_deref().unwrap().contains("value = theirs"));
        assert_eq!(data.conflict_count(), 1);

        // 选择保留双方（Ours 在前）并保存 + 暂存
        data.resolve_all(ConflictResolution::BothOursFirst);
        let resolved = data.compose_result();
        assert!(resolved.contains("value = ours"));
        assert!(resolved.contains("value = theirs"));
        assert!(!resolved.contains("<<<<<<<"));

        cli::save_resolved_conflict(&dir, "app.txt", &resolved, true).unwrap();

        let status_after = reader.load_working_tree_status().unwrap();
        assert!(status_after.conflicted.is_empty());
        assert!(status_after.staged.iter().any(|f| f.path == "app.txt"));

        // 继续完成合并提交
        cli::merge_continue(&dir).unwrap();
        assert_eq!(reader.operation_state(), RepoOperationState::None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_decode_bytes_for_clipboard_encodings_and_binary() {
        assert_eq!(decode_bytes_for_clipboard("你好 Tine".as_bytes()).unwrap(), "你好 Tine");
        let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
        utf8_bom.extend_from_slice("带 BOM 的中文".as_bytes());
        assert_eq!(decode_bytes_for_clipboard(&utf8_bom).unwrap(), "带 BOM 的中文");

        let mut utf16_le = vec![0xFF, 0xFE];
        for unit in "你好A".encode_utf16() {
            utf16_le.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_bytes_for_clipboard(&utf16_le).unwrap(), "你好A");

        let mut utf16_be = vec![0xFE, 0xFF];
        for unit in "你好B".encode_utf16() {
            utf16_be.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(decode_bytes_for_clipboard(&utf16_be).unwrap(), "你好B");

        let gbk_bytes = vec![0xC4, 0xE3, 0xBA, 0xC3];
        let gbk_err = decode_bytes_for_clipboard(&gbk_bytes).unwrap_err().to_string();
        assert!(gbk_err.contains("UTF-8"));

        let mut late_nul = vec![b'a'; 9000];
        late_nul.push(0);
        let bin_err = decode_bytes_for_clipboard(&late_nul).unwrap_err().to_string();
        assert!(bin_err.contains("二进制"));
    }

    #[test]
    fn test_read_commit_file_bytes_normal_deleted_limit_and_dir() {
        use crate::git::cli;

        let dir = make_temp_dir("read_commit_file_bytes");
        cli::run_git(&dir, &["init", "-b", "main"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/hello.txt"), "hello snapshot").unwrap();
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "add file"]).unwrap();
        let add_oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        fs::remove_file(dir.join("sub/hello.txt")).unwrap();
        cli::run_git(&dir, &["add", "-A"]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "delete file"]).unwrap();
        let del_oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        let reader = GitReader::open(&dir).unwrap();
        let bytes = reader.read_commit_file_bytes(&add_oid, "sub/hello.txt", None).unwrap();
        assert_eq!(bytes, b"hello snapshot");
        assert!(reader.read_commit_file_bytes(&add_oid, "sub/hello.txt", Some(4)).is_err());
        assert!(reader.read_commit_file_bytes(&add_oid, "sub", None).is_err());
        let recovered = reader.read_commit_file_bytes(&del_oid, "sub/hello.txt", None).unwrap();
        assert_eq!(recovered, b"hello snapshot");
        assert!(reader.read_commit_file_bytes(&del_oid, "missing.txt", None).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_large_commit_lazy_diff_and_single_file_load() {
        use crate::git::cli;

        let dir = make_temp_dir("large_commit_lazy_diff");
        cli::run_git(&dir, &["init", "-b", "main"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        // 创建超过 LAZY_DIFF_FILE_THRESHOLD (120) 个文件的提交
        for i in 0..125 {
            fs::write(
                dir.join(format!("file_{i:03}.txt")),
                format!("line 1 of {i}\nline 2 of {i}\n"),
            )
            .unwrap();
        }
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "initial large commit"]).unwrap();
        let oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        let reader = GitReader::open(&dir).unwrap();
        let detail = reader
            .load_commit_detail_lazy(&oid, DiffLoadOptions::default())
            .unwrap();
        assert_eq!(detail.files.len(), 125);
        assert!(detail.files.iter().all(|f| !f.hunks_loaded && f.hunks.is_empty()));

        // 按需加载单个文件 Diff
        let single = reader
            .load_commit_single_file_diff(&oid, "file_042.txt", DiffLoadOptions::default())
            .unwrap()
            .expect("应能按需加载单文件 Diff");
        assert_eq!(single.path, "file_042.txt");
        assert!(single.hunks_loaded);
        assert_eq!(single.additions, 2);
        assert!(!single.hunks.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_large_commit_and_stash_default_apis_keep_full_diff_contract() {
        use crate::git::cli;

        let dir = make_temp_dir("large_commit_stash_full_diff");
        cli::run_git(&dir, &["init", "-b", "main"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        for i in 0..125 {
            fs::write(
                dir.join(format!("file_{i:03}.txt")),
                format!("line 1 of {i}\nline 2 of {i}\n"),
            )
            .unwrap();
        }
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "initial large commit"]).unwrap();
        let oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        let reader = GitReader::open(&dir).unwrap();
        let detail = reader.load_commit_detail(&oid).unwrap();
        assert_eq!(detail.files.len(), 125);
        assert!(
            detail
                .files
                .iter()
                .all(|f| f.hunks_loaded && !f.hunks.is_empty()),
            "load_commit_detail 按文档契约应返回完整 Diff，而非懒加载占位项"
        );

        let by_opts = reader
            .load_commit_detail_with_options(&oid, DiffLoadOptions::default())
            .unwrap();
        assert!(
            by_opts
                .files
                .iter()
                .all(|f| f.hunks_loaded && !f.hunks.is_empty())
        );

        for i in 0..125 {
            fs::write(
                dir.join(format!("file_{i:03}.txt")),
                format!("changed line 1 of {i}\nline 2 of {i}\n"),
            )
            .unwrap();
        }
        cli::run_git(&dir, &["stash", "push", "-m", "large stash"]).unwrap();
        let stash_oid = cli::run_git(&dir, &["rev-parse", "refs/stash"])
            .unwrap()
            .trim()
            .to_string();
        let stash_detail = reader.load_stash_detail(&stash_oid).unwrap();
        assert_eq!(stash_detail.files.len(), 125);
        assert!(
            stash_detail
                .files
                .iter()
                .all(|f| f.hunks_loaded && !f.hunks.is_empty()),
            "Stash 视图没有按需加载逻辑，详情必须包含完整 Hunk"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_lazy_single_file_diff_matches_exact_literal_path() {
        use crate::git::cli;

        let dir = make_temp_dir("lazy_single_exact_path");
        cli::run_git(&dir, &["init", "-b", "main"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        fs::write(dir.join("a1.txt"), "alpha one\n").unwrap();
        fs::write(dir.join("a[1].txt"), "bracket one\nbracket two\nbracket three\n").unwrap();
        fs::write(dir.join("dir"), "top level dir file\n").unwrap();
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "initial"]).unwrap();
        let root_oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        cli::run_git(&dir, &["rm", "dir"]).unwrap();
        fs::create_dir_all(dir.join("dir")).unwrap();
        fs::write(dir.join("dir/nested.txt"), "nested one\nnested two\n").unwrap();
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "file to dir transition"]).unwrap();
        let head_oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        let reader = GitReader::open(&dir).unwrap();
        let bracket = reader
            .load_commit_single_file_diff(&root_oid, "a[1].txt", DiffLoadOptions::default())
            .unwrap()
            .expect("应找到含方括号文件名的文件");
        assert_eq!(bracket.path, "a[1].txt", "通配符路径不可误匹配到 a1.txt");
        assert_eq!(bracket.additions, 3);

        let top_dir = reader
            .load_commit_single_file_diff(&head_oid, "dir", DiffLoadOptions::default())
            .unwrap()
            .expect("应找到已删除的 dir 文件");
        assert_eq!(top_dir.path, "dir");
        assert_eq!(top_dir.kind, FileChangeKind::Deleted);

        let nested = reader
            .load_commit_single_file_diff(&head_oid, "dir/nested.txt", DiffLoadOptions::default())
            .unwrap()
            .expect("应找到新增的 dir/nested.txt");
        assert_eq!(nested.path, "dir/nested.txt");
        assert_eq!(nested.kind, FileChangeKind::Added);
        assert_eq!(nested.additions, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_large_lazy_diff_and_compare_preserve_renames() {
        use crate::git::cli;

        let dir = make_temp_dir("lazy_large_rename");
        cli::run_git(&dir, &["init", "-b", "main"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        for i in 0..130 {
            let body: String = (1..=6).map(|n| format!("file {i} line {n}\n")).collect();
            fs::write(dir.join(format!("file_{i:03}.txt")), body).unwrap();
        }
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "base"]).unwrap();
        let base_oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        cli::run_git(&dir, &["mv", "file_000.txt", "renamed_000.txt"]).unwrap();
        fs::write(
            dir.join("renamed_000.txt"),
            "file 0 line 1 changed\nfile 0 line 2\nfile 0 line 3\nfile 0 line 4\nfile 0 line 5\nfile 0 line 6\n",
        )
        .unwrap();
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "rename one file"]).unwrap();
        let head_oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        let reader = GitReader::open(&dir).unwrap();
        let lazy = reader
            .load_commit_detail_lazy(&head_oid, DiffLoadOptions::default())
            .unwrap();
        let meta = lazy
            .files
            .iter()
            .find(|f| f.path == "renamed_000.txt")
            .expect("懒加载列表应包含重命名后的路径");
        assert_eq!(meta.kind, FileChangeKind::Renamed, "元数据列表应保留重命名类型");
        assert!(!lazy.files.iter().any(|f| f.path == "file_000.txt"));

        let single = reader
            .load_commit_single_file_diff(&head_oid, "renamed_000.txt", DiffLoadOptions::default())
            .unwrap()
            .expect("应按需加载重命名文件");
        assert_eq!(single.path, "renamed_000.txt");
        assert_eq!(single.kind, FileChangeKind::Renamed);
        assert_eq!(single.additions, 1);
        assert_eq!(single.deletions, 1);

        let cmp = reader
            .load_compare_diff(
                &base_oid,
                &head_oid,
                "base".to_string(),
                "head".to_string(),
                DiffLoadOptions::default(),
            )
            .unwrap();
        assert!(cmp.files.iter().any(|f| f.kind == FileChangeKind::Renamed && f.path == "renamed_000.txt"));

        let cmp_single = reader
            .load_compare_single_file_diff(
                &base_oid,
                &head_oid,
                "renamed_000.txt",
                DiffLoadOptions::default(),
            )
            .unwrap()
            .expect("对比视图应按需加载重命名文件");
        assert_eq!(cmp_single.kind, FileChangeKind::Renamed);
        assert_eq!(cmp_single.additions, 1);
        assert_eq!(cmp_single.deletions, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_large_lazy_metadata_and_compare_line_stats() {
        use crate::git::cli;

        let dir = make_temp_dir("lazy_large_line_stats");
        cli::run_git(&dir, &["init", "-b", "main"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();

        for i in 0..128 {
            fs::write(dir.join(format!("file_{i:03}.txt")), "l1\nl2\nl3\n").unwrap();
        }
        fs::write(dir.join("a[1].txt"), "old\n").unwrap();
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "base"]).unwrap();
        let base_oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        for i in 0..128 {
            fs::write(
                dir.join(format!("file_{i:03}.txt")),
                "l1\nchanged l2\nadded l2b\nl3\n",
            )
            .unwrap();
        }
        fs::write(dir.join("a[1].txt"), "new1\nnew2\nnew3\n").unwrap();
        cli::run_git(&dir, &["add", "."]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "modify 129 files"]).unwrap();
        let head_oid = cli::run_git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        let reader = GitReader::open(&dir).unwrap();
        let lazy = reader
            .load_commit_detail_lazy(&head_oid, DiffLoadOptions::default())
            .unwrap();
        assert_eq!(lazy.files.len(), 129);
        for f in &lazy.files {
            assert!(!f.hunks_loaded && f.hunks.is_empty());
            let expected = if f.path == "a[1].txt" { (3, 1) } else { (2, 1) };
            assert_eq!((f.additions, f.deletions), expected, "{}", f.path);
        }

        let cmp = reader
            .load_compare_diff(
                &base_oid,
                &head_oid,
                "base".to_string(),
                "head".to_string(),
                DiffLoadOptions::default(),
            )
            .unwrap();
        assert_eq!(cmp.files.len(), 129);
        assert_eq!(cmp.total_additions, 128 * 2 + 3);
        assert_eq!(cmp.total_deletions, 128 + 1);

        let bracket_cmp = reader
            .load_compare_single_file_diff(
                &base_oid,
                &head_oid,
                "a[1].txt",
                DiffLoadOptions::default(),
            )
            .unwrap()
            .expect("对比按需加载含方括号文件名");
        assert_eq!(bracket_cmp.path, "a[1].txt");
        assert_eq!((bracket_cmp.additions, bracket_cmp.deletions), (3, 1));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_insights_streaks_and_12w_velocity_helpers() {
        // 今天有提交：连续 3 天；历史最长连续 4 天
        let counts_today_active = [1, 1, 1, 1, 0, 2, 1, 3];
        assert_eq!(
            compute_streaks_from_daily_counts(&counts_today_active),
            (3, 4)
        );

        // 今天未提交但昨天与前天连续：当前连续 2 天，历史最长 2 天
        let counts_yesterday_active = [0, 1, 0, 2, 1, 0];
        assert_eq!(
            compute_streaks_from_daily_counts(&counts_yesterday_active),
            (2, 2)
        );

        // 今天和昨天都为 0：当前连续断档为 0，历史最长 3 天
        let counts_broken = [1, 2, 1, 0, 0];
        assert_eq!(compute_streaks_from_daily_counts(&counts_broken), (0, 3));

        // 近 12 周周均与最近 4 周对比前 4 周趋势（前 4 周共 8，最近 4 周共 12 => +50%）
        let weekly = [0, 0, 0, 0, 2, 2, 2, 2, 3, 3, 3, 3];
        let (avg, delta) = compute_12w_velocity(&weekly);
        assert!((avg - (20.0 / 12.0)).abs() < 1e-6);
        assert_eq!(delta, Some(50));

        // 前 4 周为 0 且最近 4 周有提交 => +100%；双 0 => 0%；不足 8 周 => None
        let weekly_zero_prev = [0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 0, 1];
        assert_eq!(compute_12w_velocity(&weekly_zero_prev).1, Some(100));
        assert_eq!(compute_12w_velocity(&[0; 12]).1, Some(0));
        assert_eq!(compute_12w_velocity(&[1, 2, 3]).1, None);
    }

    #[test]
    fn test_load_repo_insights_heatmap_contributors_hotspots_and_author_filter() {
        let dir = make_temp_dir("repo_insights");
        let repo = Repository::init(&dir).unwrap();

        let now = chrono::Utc::now().timestamp();
        let day_secs = 86_400;

        let commit_as = |file: &str,
                         content: &str,
                         msg: &str,
                         author_name: &str,
                         author_email: &str,
                         parents: &[&git2::Commit],
                         ts: i64|
         -> Oid {
            let full = dir.join(file);
            if let Some(p) = full.parent() {
                fs::create_dir_all(p).unwrap();
            }
            fs::write(&full, content).unwrap();
            let mut index = repo.index().unwrap();
            index.add_path(Path::new(file)).unwrap();
            index.write().unwrap();
            let tree_oid = index.write_tree().unwrap();
            let tree = repo.find_tree(tree_oid).unwrap();
            let sig =
                git2::Signature::new(author_name, author_email, &git2::Time::new(ts, 0)).unwrap();
            repo.commit(Some("HEAD"), &sig, &sig, msg, &tree, parents)
                .unwrap()
        };

        let c1_oid = commit_as(
            "src/core.rs",
            "fn a() {}\n",
            "feat: init core",
            "Alice",
            "alice@example.com",
            &[],
            now - 2 * day_secs,
        );
        let c1 = repo.find_commit(c1_oid).unwrap();

        let c2_oid = commit_as(
            "src/core.rs",
            "fn a() {}\nfn b() {}\n",
            "feat: extend core",
            "Bob",
            "bob@example.com",
            &[&c1],
            now - day_secs,
        );
        let c2 = repo.find_commit(c2_oid).unwrap();

        let c3_oid = commit_as(
            "src/core.rs",
            "fn a() {}\nfn b() {}\nfn c() {}\n",
            "fix: polish core",
            "Alice",
            "alice@example.com",
            &[&c2],
            now - 60,
        );
        let c3 = repo.find_commit(c3_oid).unwrap();

        let _c4_oid = commit_as(
            "README.md",
            "# Demo\n",
            "docs: add readme",
            "Alice",
            "alice@example.com",
            &[&c3],
            now - 30,
        );

        let reader = GitReader::open(&dir).unwrap();
        let data = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::AllBranches,
                None,
            )
            .unwrap();

        assert_eq!(data.total_commits, 4);
        assert_eq!(data.weekly_trend.len(), 12);
        assert!(data.heatmap_days.len() >= 365);
        assert!(data.current_streak >= 1);
        assert_eq!(data.contributors.len(), 2);
        assert_eq!(data.contributors[0].name, "Alice");
        assert_eq!(data.contributors[0].commits, 3);
        assert_eq!(data.contributors[1].name, "Bob");
        assert_eq!(data.contributors[1].commits, 1);
        assert_eq!(data.hotspots[0].path, "src/core.rs");
        assert_eq!(data.hotspots[0].touches, 3);

        // 按作者筛选 Bob：总提交为 1，但贡献者榜单仍保留全量用于切换
        let filtered = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::AllBranches,
                Some("Bob"),
            )
            .unwrap();
        assert_eq!(filtered.total_commits, 1);
        assert_eq!(filtered.contributors.len(), 2);
        assert_eq!(filtered.hotspots.len(), 1);
        assert_eq!(filtered.hotspots[0].path, "src/core.rs");
        assert_eq!(filtered.hotspots[0].touches, 1);

        drop(c1);
        drop(c2);
        drop(c3);
        drop(repo);
        let _ = fs::remove_dir_all(&dir);
    }

    fn insights_local_ts_days_ago(days_ago: i64) -> i64 {
        let date = chrono::Local::now().date_naive() - chrono::Duration::days(days_ago);
        <chrono::Local as chrono::TimeZone>::from_local_datetime(
            &chrono::Local,
            &date.and_hms_opt(12, 0, 0).unwrap(),
        )
        .single()
        .unwrap()
        .timestamp()
    }

    #[allow(clippy::too_many_arguments)]
    fn insights_commit_on_ref<'repo>(
        repo: &'repo Repository,
        dir: &Path,
        ref_name: Option<&str>,
        path: &str,
        bytes: &[u8],
        msg: &str,
        author: &str,
        email: &str,
        parent: Option<&git2::Commit<'_>>,
        ts: i64,
    ) -> git2::Commit<'repo> {
        let full = dir.join(path);
        if let Some(p) = full.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(&full, bytes).unwrap();
        let mut index = repo.index().unwrap();
        if let Some(p) = parent {
            let parent_tree = p.tree().unwrap();
            index.read_tree(&parent_tree).unwrap();
        } else {
            index.clear().unwrap();
        }
        index.add_path(Path::new(path)).unwrap();
        index.write().unwrap();
        let tree_oid = index.write_tree().unwrap();
        let tree = repo.find_tree(tree_oid).unwrap();
        let sig = git2::Signature::new(author, email, &git2::Time::new(ts, 0)).unwrap();
        let parents: Vec<&git2::Commit> = parent.into_iter().collect();
        let oid = repo
            .commit(ref_name, &sig, &sig, msg, &tree, &parents)
            .unwrap();
        repo.find_commit(oid).unwrap()
    }

    #[test]
    fn test_load_repo_insights_year_window_is_exact_365_days() {
        let dir = make_temp_dir("repo_insights_year_window");
        let repo = Repository::init(&dir).unwrap();

        let c_old = insights_commit_on_ref(
            &repo,
            &dir,
            Some("HEAD"),
            "old.txt",
            b"old\n",
            "old",
            "Alice",
            "alice@example.com",
            None,
            insights_local_ts_days_ago(365),
        );
        let c_edge = insights_commit_on_ref(
            &repo,
            &dir,
            Some("HEAD"),
            "edge.txt",
            b"edge\n",
            "edge",
            "Alice",
            "alice@example.com",
            Some(&c_old),
            insights_local_ts_days_ago(364),
        );

        drop(c_edge);
        drop(c_old);
        drop(repo);

        let reader = GitReader::open(&dir).unwrap();
        let data = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                None,
            )
            .unwrap();
        assert_eq!(data.window_days, 365, "近 1 年窗口应为固定 365 天");
        assert_eq!(data.total_commits, 1, "365 天前应排除，364 天前应计入");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_repo_insights_all_branches_includes_remote_branches() {
        let dir = make_temp_dir("repo_insights_branch_scope");
        let repo = Repository::init(&dir).unwrap();

        let base = insights_commit_on_ref(
            &repo,
            &dir,
            Some("HEAD"),
            "base.txt",
            b"base\n",
            "base",
            "Alice",
            "alice@example.com",
            None,
            insights_local_ts_days_ago(3),
        );
        let local = insights_commit_on_ref(
            &repo,
            &dir,
            None,
            "local.txt",
            b"local\n",
            "local branch",
            "Alice",
            "alice@example.com",
            Some(&base),
            insights_local_ts_days_ago(2),
        );
        let remote = insights_commit_on_ref(
            &repo,
            &dir,
            None,
            "remote.txt",
            b"remote\n",
            "remote branch",
            "Bob",
            "bob@example.com",
            Some(&base),
            insights_local_ts_days_ago(1),
        );
        repo.reference("refs/heads/topic-local", local.id(), true, "local")
            .unwrap();
        repo.reference("refs/remotes/origin/topic", remote.id(), true, "remote")
            .unwrap();
        drop(base);
        drop(local);
        drop(remote);
        drop(repo);

        let reader = GitReader::open(&dir).unwrap();
        let current = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                None,
            )
            .unwrap();
        assert_eq!(current.total_commits, 1);

        let all = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::AllBranches,
                None,
            )
            .unwrap();
        assert_eq!(all.total_commits, 3, "全部分支应包含本地其他分支与远端分支");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_repo_insights_author_case_insensitive_filter_and_grouping() {
        let dir = make_temp_dir("repo_insights_author_binary");
        let repo = Repository::init(&dir).unwrap();

        let c1 = insights_commit_on_ref(
            &repo,
            &dir,
            Some("HEAD"),
            "src/a.txt",
            b"a\nb\nc\n",
            "first",
            "alice",
            "alice@example.com",
            None,
            insights_local_ts_days_ago(2),
        );
        let c2 = insights_commit_on_ref(
            &repo,
            &dir,
            Some("HEAD"),
            "src/a.txt",
            b"a\nb\nc\nd\n",
            "second",
            "Alice",
            "alice@example.com",
            Some(&c1),
            insights_local_ts_days_ago(1),
        );

        drop(c2);
        drop(c1);
        drop(repo);

        let reader = GitReader::open(&dir).unwrap();
        let all = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                None,
            )
            .unwrap();
        assert_eq!(all.contributors.len(), 1, "大小写不同的同一作者名应合并");
        assert_eq!(all.contributors[0].commits, 2);

        let filtered = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                Some("ALICE"),
            )
            .unwrap();
        assert_eq!(
            filtered.total_commits, 2,
            "作者筛选应与 UI 一样不区分大小写"
        );
        assert_eq!(filtered.hotspots.len(), 1);
        assert_eq!(filtered.hotspots[0].path, "src/a.txt");
        assert_eq!(filtered.hotspots[0].touches, 2);

        let _ = fs::remove_dir_all(&dir);

        // 非 ASCII 作者名的大小写分组与筛选归一化也必须一致
        let dir2 = make_temp_dir("repo_insights_unicode_case");
        let repo2 = Repository::init(&dir2).unwrap();
        let u1 = insights_commit_on_ref(
            &repo2,
            &dir2,
            Some("HEAD"),
            "u.txt",
            b"1\n",
            "u1",
            "Анна",
            "anna@example.com",
            None,
            insights_local_ts_days_ago(2),
        );
        let u2 = insights_commit_on_ref(
            &repo2,
            &dir2,
            Some("HEAD"),
            "u.txt",
            b"1\n2\n",
            "u2",
            "анна",
            "anna@example.com",
            Some(&u1),
            insights_local_ts_days_ago(1),
        );
        drop(u2);
        drop(u1);
        drop(repo2);

        let reader2 = GitReader::open(&dir2).unwrap();
        let all_u = reader2
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                None,
            )
            .unwrap();
        assert_eq!(all_u.contributors.len(), 1);
        assert_eq!(all_u.contributors[0].commits, 2);
        let filtered_u = reader2
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                all_u.contributors.first().map(|c| c.name.as_str()),
            )
            .unwrap();
        assert_eq!(filtered_u.total_commits, all_u.contributors[0].commits);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn test_load_repo_insights_hotspot_skips_binary_line_counts() {
        let dir = make_temp_dir("repo_insights_binary_hotspot");
        let repo = Repository::init(&dir).unwrap();

        let c1 = insights_commit_on_ref(
            &repo,
            &dir,
            Some("HEAD"),
            "src/a.txt",
            b"a\nb\n",
            "text",
            "Alice",
            "alice@example.com",
            None,
            insights_local_ts_days_ago(1),
        );
        let mut binary = Vec::new();
        for i in 0..200u8 {
            binary.extend_from_slice(&[0, b'\n', i]);
        }
        let c2 = insights_commit_on_ref(
            &repo,
            &dir,
            Some("HEAD"),
            "bin.dat",
            &binary,
            "binary",
            "Bob",
            "bob@example.com",
            Some(&c1),
            insights_local_ts_days_ago(0),
        );
        drop(c2);
        drop(c1);
        drop(repo);

        let reader = GitReader::open(&dir).unwrap();
        let bob = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                Some("Bob"),
            )
            .unwrap();
        assert_eq!(bob.hotspots.len(), 1);
        assert_eq!(bob.hotspots[0].touches, 1);
        assert_eq!(
            (bob.hotspots[0].additions, bob.hotspots[0].deletions),
            (0, 0),
            "二进制文件不应计入文本增删行"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_repo_insights_hotspot_budget_respects_author_filter() {
        let dir = make_temp_dir("repo_insights_hotspot_budget");
        let repo = Repository::init(&dir).unwrap();

        let mut prev: Option<git2::Commit<'_>> = None;
        for i in 0..6 {
            let is_alice = i % 2 == 0;
            let author = if is_alice { "Alice" } else { "Bob" };
            let email = if is_alice {
                "alice@example.com"
            } else {
                "bob@example.com"
            };
            let path = format!("file_{i}.txt");
            let commit = insights_commit_on_ref(
                &repo,
                &dir,
                Some("HEAD"),
                &path,
                format!("line {i}\n").as_bytes(),
                &format!("commit {i}"),
                author,
                email,
                prev.as_ref(),
                insights_local_ts_days_ago(10 - i),
            );
            prev = Some(commit);
        }
        drop(prev);
        drop(repo);

        let reader = GitReader::open(&dir).unwrap();
        let alice_limited = reader
            .load_repo_insights_with_hotspot_limit(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                Some("Alice"),
                2,
            )
            .unwrap();
        assert_eq!(alice_limited.hotspot_commits_scanned, 2);
        assert!(alice_limited.hotspot_truncated);
        let mut alice_paths: Vec<&str> = alice_limited
            .hotspots
            .iter()
            .map(|h| h.path.as_str())
            .collect();
        alice_paths.sort_unstable();
        assert_eq!(alice_paths, vec!["file_2.txt", "file_4.txt"]);

        let all_limited = reader
            .load_repo_insights_with_hotspot_limit(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                None,
                2,
            )
            .unwrap();
        assert_eq!(all_limited.hotspot_commits_scanned, 2);
        assert!(all_limited.hotspot_truncated);
        let mut all_paths: Vec<&str> = all_limited
            .hotspots
            .iter()
            .map(|h| h.path.as_str())
            .collect();
        all_paths.sort_unstable();
        assert_eq!(all_paths, vec!["file_4.txt", "file_5.txt"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_repo_insights_contributor_total_commits_before_truncation() {
        let dir = make_temp_dir("repo_insights_share_total");
        let repo = Repository::init(&dir).unwrap();

        let mut prev: Option<git2::Commit<'_>> = None;
        for i in 0..16 {
            let path = format!("u_{i}.txt");
            let commit = insights_commit_on_ref(
                &repo,
                &dir,
                Some("HEAD"),
                &path,
                b"x\n",
                &format!("author {i}"),
                &format!("user{i:02}"),
                &format!("user{i}@example.com"),
                prev.as_ref(),
                insights_local_ts_days_ago(40 - i),
            );
            prev = Some(commit);
        }
        drop(prev);
        drop(repo);

        let reader = GitReader::open(&dir).unwrap();
        let data = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                None,
            )
            .unwrap();
        assert_eq!(data.contributors.len(), 12);
        assert_eq!(data.contributors_total_commits, 16);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_repo_insights_unborn_head_returns_empty_head_oid() {
        let dir = make_temp_dir("repo_insights_unborn");
        let repo = Repository::init(&dir).unwrap();
        drop(repo);

        let reader = GitReader::open(&dir).unwrap();
        let data = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::AllBranches,
                None,
            )
            .unwrap();
        assert!(data.head_oid.is_empty());
        assert_eq!(data.total_commits, 0);
        assert!(data.contributors.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_compute_insights_active_rate_pct_clamps_to_window() {
        assert_eq!(compute_insights_active_rate_pct(0, 0), 0);
        assert_eq!(compute_insights_active_rate_pct(45, 90), 50);
        assert_eq!(compute_insights_active_rate_pct(3, 2), 100);
    }

    #[test]
    fn test_load_repo_insights_two_stage_parallel_matches_full_and_skips_huge_blob_lines() {
        let dir = make_temp_dir("repo_insights_two_stage_parallel");
        let repo = Repository::init(&dir).unwrap();

        let mut prev: Option<git2::Commit<'_>> = None;
        // 超过并行阈值（>= 16）以覆盖多线程分片合并路径
        for i in 0..18 {
            let content = format!("line {i}\ncommon\n");
            let commit = insights_commit_on_ref(
                &repo,
                &dir,
                Some("HEAD"),
                "hot.rs",
                content.as_bytes(),
                &format!("touch hot {i}"),
                "Alice",
                "alice@example.com",
                prev.as_ref(),
                insights_local_ts_days_ago(20 - i),
            );
            prev = Some(commit);
        }
        // 写入一个 > 512 KB 的大文本文件：应计入 touches = 1，但跳过逐行 diff（additions/deletions 均为 0）
        let huge_payload = vec![b'a'; (MAX_INSIGHTS_HOTSPOT_BLOB_BYTES as usize) + 4096];
        let last_commit = insights_commit_on_ref(
            &repo,
            &dir,
            Some("HEAD"),
            "bundle.min.js",
            &huge_payload,
            "add huge bundle",
            "Alice",
            "alice@example.com",
            prev.as_ref(),
            insights_local_ts_days_ago(1),
        );
        drop(last_commit);
        drop(prev);
        drop(repo);

        let reader = GitReader::open(&dir).unwrap();
        let (base, candidates) = reader
            .load_repo_insights_base(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                None,
            )
            .unwrap();
        assert_eq!(base.total_commits, 19);
        assert!(base.hotspots.is_empty());
        assert_eq!(candidates.len(), 19);

        let hotspots = GitReader::compute_insights_hotspots(&dir, &candidates).unwrap();
        let full = reader
            .load_repo_insights(
                InsightsRange::Days365,
                InsightsBranchScope::CurrentBranch,
                None,
            )
            .unwrap();
        assert_eq!(hotspots.len(), full.hotspots.len());
        assert_eq!(hotspots[0].path, "hot.rs");
        assert_eq!(hotspots[0].touches, 18);
        assert_eq!(hotspots[0].additions, full.hotspots[0].additions);
        assert_eq!(hotspots[0].deletions, full.hotspots[0].deletions);

        let huge_entry = hotspots
            .iter()
            .find(|h| h.path == "bundle.min.js")
            .expect("大文件仍应计入热点触达次数");
        assert_eq!(huge_entry.touches, 1);
        assert_eq!(huge_entry.additions, 0);
        assert_eq!(huge_entry.deletions, 0);

        let _ = fs::remove_dir_all(&dir);
    }
}
