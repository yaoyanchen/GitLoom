use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use git2::{
    BranchType, Delta, DiffFindOptions, DiffOptions, Oid, Repository, Sort, Status, StatusOptions,
};

use crate::git::types::{
    BranchInfo, CommitDetail, CommitSummary, DiffFile, DiffHunk, DiffLine, FileChangeKind,
    RefBadge, TagInfo, WorkingTreeFile, WorkingTreeStatus,
};

/// 基于 git2 (libgit2) 的只读仓库访问器
///
/// 每次查询均可在后台线程独立打开或使用，避免阻塞 GPUI 主渲染线程。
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

        let repo = Repository::discover(path.as_ref())
            .with_context(|| format!("无法打开 Git 仓库: {}", path.as_ref().display()))?;
        let repo_path = repo
            .workdir()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| repo.path().to_path_buf());
        Ok(Self { repo_path, repo })
    }

    pub fn repo_path(&self) -> &Path {
        &self.repo_path
    }

    /// 检查仓库当前是否正处于 rebase 进行中（如发生冲突暂停等待继续/中止）
    pub fn is_rebasing(&self) -> bool {
        let git_dir = self.repo.path();
        git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists()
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
                let target_oid = branch
                    .get()
                    .peel_to_commit()
                    .map(|c| c.id().to_string())
                    .unwrap_or_default();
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
                    .with_context(|| format!("无法遍历分支引用: {ref_name}"))?;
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

    /// 读取单条提交的完整元信息、变更文件列表与结构化 Diff
    pub fn load_commit_detail(&self, oid_hex: &str) -> Result<CommitDetail> {
        let oid = Oid::from_str(oid_hex)
            .with_context(|| format!("无效的 Commit Hash: {oid_hex}"))?;
        let commit = self.repo.find_commit(oid)?;

        let commit_tree = commit.tree()?;
        let parent_tree = if commit.parent_count() > 0 {
            Some(commit.parent(0)?.tree()?)
        } else {
            None
        };

        let mut diff_opts = DiffOptions::new();
        diff_opts.context_lines(3);

        let mut diff = self.repo.diff_tree_to_tree(
            parent_tree.as_ref(),
            Some(&commit_tree),
            Some(&mut diff_opts),
        )?;

        let mut find_opts = DiffFindOptions::new();
        find_opts.renames(true);
        let _ = diff.find_similar(Some(&mut find_opts));

        let files = Self::collect_diff_files(&diff)?;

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

    fn collect_diff_files(diff: &git2::Diff<'_>) -> Result<Vec<DiffFile>> {
        let mut files: Vec<DiffFile> = Vec::with_capacity(diff.deltas().len());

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
                    hunks.push(DiffHunk { header, lines });
                }
            }

            files.push(DiffFile {
                path,
                kind,
                additions,
                deletions,
                hunks,
            });
        }

        Ok(files)
    }

    /// 读取当前工作区状态（拆分为 Staged 与 Unstaged 文件列表）
    pub fn load_working_tree_status(&self) -> Result<WorkingTreeStatus> {
        let mut opts = StatusOptions::new();
        opts.include_untracked(true)
            .recurse_untracked_dirs(true)
            .renames_head_to_index(true);

        let statuses = self.repo.statuses(Some(&mut opts))?;
        let mut staged = Vec::new();
        let mut unstaged = Vec::new();

        for entry in statuses.iter() {
            let Some(path) = entry.path().map(ToOwned::to_owned) else {
                continue;
            };
            let st = entry.status();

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
                });
            }
        }

        Ok(WorkingTreeStatus { staged, unstaged })
    }

    /// 读取工作区单个文件的 Diff（支持已暂存 Staged、未暂存 Unstaged 与未跟踪 Untracked 文件）
    pub fn load_working_tree_file_diff(&self, path: &str, staged: bool) -> Result<Option<DiffFile>> {
        let mut opts = DiffOptions::new();
        opts.pathspec(path)
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .show_untracked_content(true);

        let diff = if staged {
            let head_tree = self.repo.head().ok().and_then(|h| h.peel_to_tree().ok());
            self.repo
                .diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))?
        } else {
            self.repo.diff_index_to_workdir(None, Some(&mut opts))?
        };

        let mut files = Self::collect_diff_files(&diff)?;
        if let Some(file) = files.pop() {
            return Ok(Some(file));
        }

        // 若为未跟踪纯文本文件且 libgit2 未生成 patch，则手动构造新增行视图
        if !staged {
            if let Some(workdir) = self.repo.workdir() {
                let full_path = workdir.join(path);
                if full_path.is_file() {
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
                                    lines,
                                }],
                            }));
                        }
                    }
                }
            }
        }

        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use git2::Signature;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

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

        let _ = fs::remove_dir_all(&dir);
    }
}
