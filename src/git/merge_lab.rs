//! 三方合并冲突编辑器的可重复手工测试仓库生成器（不依赖 UI）
//!
//! 在系统临时目录下维护一个独立测试仓库，一次 `git merge` 同时制造：
//! - 标准双方修改（3 个独立冲突块）
//! - 双方新增（无 Stage 1 Base）
//! - 当前删除 / 传入修改、当前修改 / 传入删除
//! - 二进制冲突
//! - CRLF 换行与单侧为空冲突块
//!
//! 以及一个可自动合并的文本文件，便于对照验证暂存区。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};

use crate::git::cli;

const LAB_PARENT_NAME: &str = "TineMergeLab";
const LAB_DIR_NAME: &str = "merge-conflict-lab";
const LAB_MARKER: &str = ".git/tine-merge-lab.marker";
const BASE_TAG: &str = "tine-merge-lab-base";
const INCOMING_BRANCH: &str = "feature/incoming";

static DEFAULT_LAB_BUILDING: AtomicBool = AtomicBool::new(false);

struct DefaultLabBuildGuard;

impl Drop for DefaultLabBuildGuard {
    fn drop(&mut self) {
        DEFAULT_LAB_BUILDING.store(false, Ordering::SeqCst);
    }
}

/// 默认测试仓库路径（位于系统临时目录，重复执行会重置此测试仓库）
pub fn merge_conflict_lab_dir() -> PathBuf {
    std::env::temp_dir()
        .join(LAB_PARENT_NAME)
        .join(LAB_DIR_NAME)
}

/// 创建或重置默认三方合并测试仓库，并执行一次预期发生冲突的合并
pub fn create_merge_conflict_lab() -> Result<PathBuf> {
    if DEFAULT_LAB_BUILDING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        bail!("三方合并冲突测试仓库正在生成中，请稍候再试");
    }
    let _guard = DefaultLabBuildGuard;
    let dir = merge_conflict_lab_dir();
    prepare_merge_conflict_lab(&dir)?;
    Ok(dir)
}

/// 在指定空目录或已带测试标记的测试仓库中生成合并冲突
pub fn prepare_merge_conflict_lab(dir: &Path) -> Result<()> {
    prepare_empty_or_marked_dir(dir)?;
    if !dir.join(".git").is_dir() {
        cli::run_git(dir, &["init", "-b", "main"]).context("初始化冲突测试仓库失败")?;
        fs::write(
            dir.join(LAB_MARKER),
            "Tine 三方合并冲突测试专用仓库，可安全重复生成。\n",
        )
        .context("写入测试仓库标记失败")?;
    }

    for (key, value) in [
        ("user.name", "Tine Merge Lab"),
        ("user.email", "merge-lab@tine.local"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", ".git/tine-merge-lab-hooks"),
        ("merge.conflictStyle", "merge"),
    ] {
        cli::run_git(dir, &["config", key, value])
            .with_context(|| format!("配置测试仓库 {key} 失败"))?;
    }

    reset_previous_lab_state(dir)?;

    // 1. 共同祖先提交
    write_base_files(dir)?;
    commit_all(dir, "base: 共同祖先")?;
    cli::run_git(dir, &["tag", "-f", BASE_TAG])?;

    // 2. 传入分支（Theirs）修改
    cli::run_git(dir, &["checkout", "-B", INCOMING_BRANCH, "main"])?;
    write_incoming_files(dir)?;
    cli::run_git(dir, &["rm", "-f", "--", "04-deleted-by-them.txt"])?;
    commit_all(dir, "theirs: 传入分支修改")?;

    // 3. 当前分支（Ours）修改
    cli::run_git(dir, &["checkout", "-B", "main", BASE_TAG])?;
    write_ours_files(dir)?;
    cli::run_git(dir, &["rm", "-f", "--", "03-deleted-by-us.txt"])?;
    commit_all(dir, "ours: 当前分支修改")?;

    // 4. 合并并验证确实因冲突停下，而不是其他 Git 错误
    if let Ok(output) = cli::merge_branch(dir, INCOMING_BRANCH) {
        bail!("测试仓库合并未触发预期冲突：{output}");
    }
    if !dir.join(".git").join("MERGE_HEAD").is_file() {
        bail!("测试合并失败，但未进入 Git 合并冲突状态（未找到 MERGE_HEAD）");
    }

    Ok(())
}

fn prepare_empty_or_marked_dir(dir: &Path) -> Result<()> {
    if !dir.exists() {
        fs::create_dir_all(dir)
            .with_context(|| format!("创建测试仓库目录失败：{}", dir.display()))?;
        return Ok(());
    }
    if dir.join(LAB_MARKER).is_file() {
        return Ok(());
    }
    let mut entries =
        fs::read_dir(dir).with_context(|| format!("读取目录失败：{}", dir.display()))?;
    if entries.next().is_some() {
        bail!(
            "目录非空且不是 Tine 三方合并测试仓库，拒绝清理：{}",
            dir.display()
        );
    }
    Ok(())
}

fn reset_previous_lab_state(dir: &Path) -> Result<()> {
    if !dir.join(".git").is_dir() || cli::run_git(dir, &["rev-parse", "--verify", "HEAD"]).is_err()
    {
        return Ok(());
    }
    // 先清掉工作区未提交修改，避免 merge/rebase --abort 因脏工作区拒绝执行
    cli::run_git(dir, &["reset", "--hard", "HEAD"])?;
    cli::run_git(dir, &["clean", "-fdx"])?;
    for args in [
        ["merge", "--abort"].as_slice(),
        ["rebase", "--abort"].as_slice(),
        ["cherry-pick", "--abort"].as_slice(),
        ["revert", "--abort"].as_slice(),
    ] {
        let _ = cli::run_git(dir, args);
    }
    cli::run_git(dir, &["reset", "--hard", "HEAD"])?;
    cli::run_git(dir, &["clean", "-fdx"])?;
    if cli::run_git(dir, &["rev-parse", "--verify", BASE_TAG]).is_ok() {
        cli::run_git(dir, &["checkout", "-B", "main", BASE_TAG])?;
        cli::run_git(dir, &["rm", "-rf", "--ignore-unmatch", "."])?;
    }
    Ok(())
}

fn commit_all(dir: &Path, message: &str) -> Result<()> {
    cli::run_git(dir, &["add", "-A"])?;
    if cli::run_git(dir, &["diff", "--cached", "--quiet"]).is_ok() {
        return Ok(());
    }
    cli::run_git(dir, &["commit", "--no-gpg-sign", "-m", message])?;
    Ok(())
}

fn write_file(dir: &Path, rel_path: &str, content: impl AsRef<[u8]>) -> Result<()> {
    let full = dir.join(rel_path);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("创建目录失败：{}", parent.display()))?;
    }
    fs::write(&full, content.as_ref())
        .with_context(|| format!("写入测试文件失败：{}", full.display()))
}

fn multi_hunk_source(side_label: &str) -> String {
    format!(
        "// 三方合并测试文件：{side_label}\n\
         // 本文件包含 3 个相互独立的冲突块，中间保留公共上下文。\n\
         \n\
         pub fn section_one() -> &'static str {{\n\
         \x20   \"{side_label}-第一段实现\"\n\
         }}\n\
         // 公共上下文 1-1\n\
         // 公共上下文 1-2\n\
         // 公共上下文 1-3\n\
         // 公共上下文 1-4\n\
         // 公共上下文 1-5\n\
         // 公共上下文 1-6\n\
         \n\
         pub fn section_two() -> &'static str {{\n\
         \x20   \"{side_label}-第二段实现\"\n\
         }}\n\
         // 公共上下文 2-1\n\
         // 公共上下文 2-2\n\
         // 公共上下文 2-3\n\
         // 公共上下文 2-4\n\
         // 公共上下文 2-5\n\
         // 公共上下文 2-6\n\
         \n\
         pub fn section_three() -> &'static str {{\n\
         \x20   \"{side_label}-第三段实现\"\n\
         }}\n\
         // 文件末尾公共注释\n"
    )
}

const EMPTY_SIDE_BASE: &str = "// 空侧冲突测试：当前分支删除整段，传入分支修改整段\n\
fn keep_before() {\n\
    println!(\"before-1\");\n\
    println!(\"before-2\");\n\
}\n\
\n\
// 段开始\n\
let value = \"base\";\n\
// 段结束\n\
\n\
fn keep_after() {\n\
    println!(\"after-1\");\n\
    println!(\"after-2\");\n\
}\n";

const EMPTY_SIDE_BLOCK_BASE: &str = "// 段开始\nlet value = \"base\";\n// 段结束\n";
const EMPTY_SIDE_BLOCK_THEIRS: &str =
    "// 段开始\nlet value = \"theirs-1\";\nlet extra = \"theirs-2\";\n// 段结束\n";

fn auto_merge_base() -> String {
    (1..=14)
        .map(|i| format!("line-{i:02}-common"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn write_base_files(dir: &Path) -> Result<()> {
    write_file(dir, ".gitattributes", "* -text\n*.bin binary\n")?;
    write_file(
        dir,
        "MERGE_LAB.md",
        "# Tine 三方合并冲突测试仓库\n\n\
         本仓库由 Tine 命令「生成三方合并冲突测试仓库」自动创建，可反复重置。\n\n\
         - `01-multi-hunks.rs`：双方修改，3 个独立冲突块\n\
         - `02-both-added.txt`：双方新增（无 Base）\n\
         - `03-deleted-by-us.txt`：当前删除 / 传入修改\n\
         - `04-deleted-by-them.txt`：当前修改 / 传入删除\n\
         - `05-binary.bin`：二进制冲突\n\
         - `06-crlf.txt`：CRLF 换行冲突\n\
         - `07-empty-side.txt`：当前侧为空的冲突块\n\
         - `08-auto-merged.txt`：自动合并成功并进入暂存区的对照文件\n",
    )?;
    write_file(dir, "01-multi-hunks.rs", multi_hunk_source("共同祖先"))?;
    write_file(
        dir,
        "03-deleted-by-us.txt",
        "删除修改冲突文件\nvalue = base\n",
    )?;
    write_file(
        dir,
        "04-deleted-by-them.txt",
        "修改删除冲突文件\nvalue = base\n",
    )?;
    write_file(
        dir,
        "05-binary.bin",
        b"TINE-BIN\0base-payload-0001\xff\xfe" as &[u8],
    )?;
    write_file(
        dir,
        "06-crlf.txt",
        "首行注释（CRLF）\r\n共享配置项 = base\r\n末尾注释\r\n".as_bytes(),
    )?;
    write_file(dir, "07-empty-side.txt", EMPTY_SIDE_BASE)?;
    write_file(dir, "08-auto-merged.txt", auto_merge_base())?;
    Ok(())
}

fn write_incoming_files(dir: &Path) -> Result<()> {
    write_file(dir, "01-multi-hunks.rs", multi_hunk_source("传入分支"))?;
    write_file(
        dir,
        "02-both-added.txt",
        "双方同时新增的文件（传入分支）\n传入分支第 1 行\n传入分支第 2 行\n相同结尾\n",
    )?;
    write_file(
        dir,
        "03-deleted-by-us.txt",
        "删除修改冲突文件\nvalue = base\nincoming = 传入分支修改了此行\n",
    )?;
    write_file(
        dir,
        "05-binary.bin",
        b"TINE-BIN\0theirs-payload-9876543210\x00\x01" as &[u8],
    )?;
    write_file(
        dir,
        "06-crlf.txt",
        "首行注释（CRLF）\r\n共享配置项 = theirs（传入分支）\r\n传入新增行\r\n末尾注释\r\n"
            .as_bytes(),
    )?;
    write_file(
        dir,
        "07-empty-side.txt",
        EMPTY_SIDE_BASE.replace(EMPTY_SIDE_BLOCK_BASE, EMPTY_SIDE_BLOCK_THEIRS),
    )?;
    let theirs_auto = auto_merge_base().replacen("line-12-common", "line-12-theirs 修改", 1);
    write_file(dir, "08-auto-merged.txt", theirs_auto)?;
    Ok(())
}

fn write_ours_files(dir: &Path) -> Result<()> {
    write_file(dir, "01-multi-hunks.rs", multi_hunk_source("当前分支"))?;
    write_file(
        dir,
        "02-both-added.txt",
        "双方同时新增的文件（当前分支）\n当前分支第 1 行\n相同结尾\n",
    )?;
    write_file(
        dir,
        "04-deleted-by-them.txt",
        "修改删除冲突文件\nvalue = ours（当前分支修改）\n",
    )?;
    write_file(
        dir,
        "05-binary.bin",
        b"TINE-BIN\0ours-payload-42\x99" as &[u8],
    )?;
    write_file(
        dir,
        "06-crlf.txt",
        "首行注释（CRLF）\r\n共享配置项 = ours（当前分支）\r\n末尾注释\r\n".as_bytes(),
    )?;
    write_file(
        dir,
        "07-empty-side.txt",
        EMPTY_SIDE_BASE.replace(EMPTY_SIDE_BLOCK_BASE, ""),
    )?;
    let ours_auto = auto_merge_base().replacen("line-02-common", "line-02-ours 修改", 1);
    write_file(dir, "08-auto-merged.txt", ours_auto)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn unique_test_dir(name: &str) -> PathBuf {
        let seq = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tine-merge-lab-test-{name}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn find_file<'a>(
        files: &'a [crate::git::types::WorkingTreeFile],
        path: &str,
    ) -> Option<&'a crate::git::types::WorkingTreeFile> {
        files.iter().find(|f| f.path == path)
    }

    #[test]
    fn prepare_merge_conflict_lab_builds_all_conflict_kinds() {
        let dir = unique_test_dir("all-kinds");
        let _guard = TempDirGuard(dir.clone());

        prepare_merge_conflict_lab(&dir).unwrap();

        let reader = crate::git::reader::GitReader::open(&dir).unwrap();
        assert_eq!(
            reader.operation_state(),
            crate::git::types::RepoOperationState::Merging
        );

        let status = reader.load_working_tree_status().unwrap();
        let actual_paths: BTreeSet<&str> =
            status.conflicted.iter().map(|f| f.path.as_str()).collect();
        let expected_paths: BTreeSet<&str> = [
            "01-multi-hunks.rs",
            "02-both-added.txt",
            "03-deleted-by-us.txt",
            "04-deleted-by-them.txt",
            "05-binary.bin",
            "06-crlf.txt",
            "07-empty-side.txt",
        ]
        .into_iter()
        .collect();
        assert_eq!(actual_paths, expected_paths);
        assert!(
            find_file(&status.staged, "08-auto-merged.txt").is_some(),
            "不冲突的修改应自动合并并进入暂存区"
        );

        let multi = reader.load_conflict_file("01-multi-hunks.rs").unwrap();
        assert_eq!(multi.kind, crate::git::merge::ConflictKind::BothModified);
        assert_eq!(multi.conflict_count(), 3);
        assert_eq!(multi.unresolved_count(), 3);
        assert!(multi.base_content.as_deref().unwrap().contains("共同祖先"));
        assert!(multi.ours_content.as_deref().unwrap().contains("当前分支"));
        assert!(
            multi
                .theirs_content
                .as_deref()
                .unwrap()
                .contains("传入分支")
        );

        let both_added = reader.load_conflict_file("02-both-added.txt").unwrap();
        assert_eq!(both_added.kind, crate::git::merge::ConflictKind::BothAdded);
        assert!(both_added.base_content.is_none());
        assert_eq!(both_added.conflict_count(), 1);

        let deleted_by_us = reader.load_conflict_file("03-deleted-by-us.txt").unwrap();
        assert_eq!(
            deleted_by_us.kind,
            crate::git::merge::ConflictKind::DeletedByUs
        );
        assert!(deleted_by_us.ours_content.is_none());
        assert!(deleted_by_us.theirs_content.is_some());

        let deleted_by_them = reader.load_conflict_file("04-deleted-by-them.txt").unwrap();
        assert_eq!(
            deleted_by_them.kind,
            crate::git::merge::ConflictKind::DeletedByThem
        );
        assert!(deleted_by_them.ours_content.is_some());
        assert!(deleted_by_them.theirs_content.is_none());

        let binary = reader.load_conflict_file("05-binary.bin").unwrap();
        assert_eq!(binary.kind, crate::git::merge::ConflictKind::Binary);
        assert!(binary.binary_sizes.0.is_some_and(|n| n > 0));
        assert!(binary.binary_sizes.1.is_some_and(|n| n > 0));
        assert_ne!(binary.binary_sizes.0, binary.binary_sizes.1);

        let crlf = reader.load_conflict_file("06-crlf.txt").unwrap();
        assert_eq!(crlf.kind, crate::git::merge::ConflictKind::BothModified);
        assert!(crlf.use_crlf, "CRLF 测试文件应识别为 CRLF");

        let empty_side = reader.load_conflict_file("07-empty-side.txt").unwrap();
        assert_eq!(
            empty_side.kind,
            crate::git::merge::ConflictKind::BothModified
        );
        assert!(
            empty_side.segments.iter().any(|seg| matches!(
                seg,
                crate::git::merge::MergeSegment::Conflict(b)
                    if b.ours_lines.is_empty()
                        && !b.theirs_lines.is_empty()
                        && b.base_lines.as_ref().is_some_and(|l| !l.is_empty())
            )),
            "应包含当前分支侧为空、传入分支与祖先非空的冲突块"
        );

        // 确认默认目录定位函数始终位于系统临时目录下，便于说明清理位置
        let default_dir = merge_conflict_lab_dir();
        assert!(default_dir.starts_with(std::env::temp_dir()));
        assert_ne!(Path::new(&dir), default_dir.as_path());
    }

    #[test]
    fn prepare_merge_conflict_lab_refuses_unmarked_non_empty_dir() {
        let dir = unique_test_dir("unmarked");
        let _guard = TempDirGuard(dir.clone());
        fs::write(dir.join("keep-me.txt"), "重要用户文件").unwrap();

        let err = prepare_merge_conflict_lab(&dir).unwrap_err();

        assert!(err.to_string().contains("拒绝清理"));
        assert_eq!(
            fs::read_to_string(dir.join("keep-me.txt")).unwrap(),
            "重要用户文件"
        );
        assert!(!dir.join(".git").exists());
    }

    #[test]
    fn prepare_merge_conflict_lab_resets_partial_resolution_cleanly() {
        use crate::git::cli;
        use crate::git::merge::ConflictResolution;

        let dir = unique_test_dir("rerun");
        let _guard = TempDirGuard(dir.clone());
        prepare_merge_conflict_lab(&dir).unwrap();

        let reader = crate::git::reader::GitReader::open(&dir).unwrap();
        let mut first = reader.load_conflict_file("01-multi-hunks.rs").unwrap();
        first.resolve_all(ConflictResolution::Ours);
        cli::save_resolved_conflict(&dir, "01-multi-hunks.rs", &first.compose_result(), true)
            .unwrap();
        assert_eq!(
            reader.load_working_tree_status().unwrap().conflicted.len(),
            6
        );

        fs::write(dir.join("临时未跟踪草稿.txt"), "应当被清理").unwrap();
        fs::write(dir.join("MERGE_LAB.md"), "用户改乱的说明").unwrap();

        prepare_merge_conflict_lab(&dir).unwrap();

        let status = reader.load_working_tree_status().unwrap();
        assert_eq!(status.conflicted.len(), 7);
        assert!(find_file(&status.conflicted, "01-multi-hunks.rs").is_some());
        assert!(find_file(&status.staged, "01-multi-hunks.rs").is_none());
        assert!(!dir.join("临时未跟踪草稿.txt").exists());
        assert!(
            fs::read_to_string(dir.join("MERGE_LAB.md"))
                .unwrap()
                .contains("Tine 三方合并冲突测试仓库")
        );
    }

    #[test]
    fn merge_lab_can_be_fully_resolved_and_merged_to_completion() {
        use crate::git::cli;
        use crate::git::merge::{ConflictKind, ConflictResolution, MergeSegment};

        let dir = unique_test_dir("complete");
        let _guard = TempDirGuard(dir.clone());
        prepare_merge_conflict_lab(&dir).unwrap();

        let reader = crate::git::reader::GitReader::open(&dir).unwrap();
        let initial = reader.load_working_tree_status().unwrap();
        let strategies = [
            ConflictResolution::Ours,
            ConflictResolution::Theirs,
            ConflictResolution::BothOursFirst,
            ConflictResolution::BothTheirsFirst,
            ConflictResolution::Base,
            ConflictResolution::None,
        ];

        for file in &initial.conflicted {
            let mut data = reader.load_conflict_file(&file.path).unwrap();
            match data.kind {
                ConflictKind::Binary => {
                    cli::resolve_conflict_theirs(&dir, &file.path).unwrap();
                }
                ConflictKind::DeletedByUs => {
                    // 传入修改：采用传入版本保留文件
                    cli::resolve_conflict_theirs(&dir, &file.path).unwrap();
                }
                ConflictKind::DeletedByThem => {
                    // 传入删除：采用当前版本保留文件
                    cli::resolve_conflict_ours(&dir, &file.path).unwrap();
                }
                ConflictKind::BothModified | ConflictKind::BothAdded => {
                    let block_ids: Vec<(usize, bool)> = data
                        .segments
                        .iter()
                        .filter_map(|seg| match seg {
                            MergeSegment::Conflict(b) => Some((b.id, b.base_lines.is_some())),
                            MergeSegment::Common { .. } => None,
                        })
                        .collect();
                    for (block_idx, (block_id, has_base)) in block_ids.into_iter().enumerate() {
                        let mut strategy = strategies[block_idx % strategies.len()].clone();
                        if strategy == ConflictResolution::Base && !has_base {
                            strategy = ConflictResolution::BothTheirsFirst;
                        }
                        data.set_block_resolution(block_id, strategy);
                    }
                    let result = data.compose_result();
                    assert!(!crate::git::merge::has_conflict_markers(&result));
                    cli::save_resolved_conflict(&dir, &file.path, &result, true).unwrap();
                    assert_eq!(fs::read_to_string(dir.join(&file.path)).unwrap(), result);
                    if file.path == "06-crlf.txt" {
                        assert!(result.contains("\r\n"));
                        assert!(!result.replace("\r\n", "").contains('\n'));
                    }
                }
            }
        }

        let after_resolve = reader.load_working_tree_status().unwrap();
        assert!(after_resolve.conflicted.is_empty());
        assert_eq!(
            reader.operation_state(),
            crate::git::types::RepoOperationState::Merging
        );

        cli::merge_continue(&dir).unwrap();
        assert_eq!(
            reader.operation_state(),
            crate::git::types::RepoOperationState::None
        );
        cli::run_git(&dir, &["rev-parse", "--verify", "HEAD^2"]).unwrap();

        // 完成一次合并后再次生成，仍能回到全新的 7 文件冲突现场
        prepare_merge_conflict_lab(&dir).unwrap();
        assert_eq!(
            reader.load_working_tree_status().unwrap().conflicted.len(),
            7
        );
        assert_eq!(
            reader.operation_state(),
            crate::git::types::RepoOperationState::Merging
        );
    }
}
