use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail};

use crate::git::types::{DiffFile, DiffHunk, FileChangeKind};

/// 构造补丁的方向：
/// - `Forward`：用于正向应用到暂存区（从未暂存 Diff 暂存指定块/行）
/// - `Reverse`：用于反向应用（从已暂存 Diff 取消暂存，或从未暂存 Diff 丢弃工作区更改）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchMode {
    Forward,
    Reverse,
}

struct RenderedHunk {
    old_start: u32,
    old_count: usize,
    new_start: u32,
    new_count: usize,
    body_lines: Vec<String>,
    has_changes: bool,
}

fn render_hunk(
    hunk: &DiffHunk,
    selected_lines: Option<&BTreeSet<usize>>,
    mode: PatchMode,
) -> RenderedHunk {
    let mut body_lines = Vec::new();
    let mut old_count = 0usize;
    let mut new_count = 0usize;
    let mut has_changes = false;
    let mut last_line_emitted = false;

    for (idx, line) in hunk.lines.iter().enumerate() {
        let is_selected = selected_lines.is_none_or(|set| set.contains(&idx));
        match line.origin {
            ' ' => {
                body_lines.push(format!(" {}", line.content));
                old_count += 1;
                new_count += 1;
                last_line_emitted = true;
            }
            '+' => match mode {
                PatchMode::Forward => {
                    if is_selected {
                        body_lines.push(format!("+{}", line.content));
                        new_count += 1;
                        has_changes = true;
                        last_line_emitted = true;
                    } else {
                        // 未选中的新增行在正向暂存时直接省略（尚未进入暂存区）
                        last_line_emitted = false;
                    }
                }
                PatchMode::Reverse => {
                    if is_selected {
                        body_lines.push(format!("+{}", line.content));
                        new_count += 1;
                        has_changes = true;
                        last_line_emitted = true;
                    } else {
                        // 反向应用时未选中的新增行需保留为上下文行，避免被 --reverse 移除
                        body_lines.push(format!(" {}", line.content));
                        old_count += 1;
                        new_count += 1;
                        last_line_emitted = true;
                    }
                }
            },
            '-' => match mode {
                PatchMode::Forward => {
                    if is_selected {
                        body_lines.push(format!("-{}", line.content));
                        old_count += 1;
                        has_changes = true;
                        last_line_emitted = true;
                    } else {
                        // 未选中的删除行在正向暂存时保留为上下文行（仍在暂存区中）
                        body_lines.push(format!(" {}", line.content));
                        old_count += 1;
                        new_count += 1;
                        last_line_emitted = true;
                    }
                }
                PatchMode::Reverse => {
                    if is_selected {
                        body_lines.push(format!("-{}", line.content));
                        old_count += 1;
                        has_changes = true;
                        last_line_emitted = true;
                    } else {
                        // 反向应用时未选中的删除行直接省略（保持删除状态）
                        last_line_emitted = false;
                    }
                }
            },
            '=' | '>' | '<' => {
                if last_line_emitted {
                    body_lines.push("\\ No newline at end of file".to_string());
                }
            }
            _ => {}
        }
    }

    let old_start = if old_count == 0 { hunk.old_start } else { hunk.old_start.max(1) };
    let new_start = if new_count == 0 { hunk.new_start } else { hunk.new_start.max(1) };

    RenderedHunk {
        old_start,
        old_count,
        new_start,
        new_count,
        body_lines,
        has_changes,
    }
}

fn assemble_patch(file: &DiffFile, hunks: &[RenderedHunk]) -> Result<String> {
    if hunks.is_empty() {
        bail!("{}", crate::i18n::s().patch_err_no_selected_lines);
    }

    let total_old: usize = hunks.iter().map(|h| h.old_count).sum();
    let total_new: usize = hunks.iter().map(|h| h.new_count).sum();
    let p = file.path.replace('\\', "/");

    let is_new_file = matches!(file.kind, FileChangeKind::Untracked | FileChangeKind::Added)
        && total_old == 0;
    let is_deleted_file = file.kind == FileChangeKind::Deleted && total_new == 0;

    let mut out = String::new();
    out.push_str(&format!("diff --git a/{p} b/{p}\n"));
    if is_new_file {
        out.push_str("new file mode 100644\n");
        out.push_str("--- /dev/null\n");
        out.push_str(&format!("+++ b/{p}\n"));
    } else if is_deleted_file {
        out.push_str("deleted file mode 100644\n");
        out.push_str(&format!("--- a/{p}\n"));
        out.push_str("+++ /dev/null\n");
    } else {
        out.push_str(&format!("--- a/{p}\n"));
        out.push_str(&format!("+++ b/{p}\n"));
    }

    for h in hunks {
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            h.old_start, h.old_count, h.new_start, h.new_count
        ));
        for line in &h.body_lines {
            out.push_str(line);
            out.push('\n');
        }
    }

    Ok(out)
}

/// 构造单个 Diff Hunk 的完整 Unified Patch（用于按块暂存 / 取消暂存 / 丢弃）
pub fn build_hunk_patch(file: &DiffFile, hunk_idx: usize, mode: PatchMode) -> Result<String> {
    let Some(hunk) = file.hunks.get(hunk_idx) else {
        bail!("{}", crate::i18n::fmt1(crate::i18n::s().patch_err_hunk_not_found_fmt, hunk_idx));
    };
    let rendered = render_hunk(hunk, None, mode);
    if !rendered.has_changes {
        bail!("{}", crate::i18n::s().patch_err_hunk_no_changes);
    }
    assemble_patch(file, &[rendered])
}

/// 构造跨一个或多个 Hunk 的选中行 Unified Patch（用于按行暂存 / 取消暂存 / 丢弃）
pub fn build_lines_patch(
    file: &DiffFile,
    selected_by_hunk: &BTreeMap<usize, BTreeSet<usize>>,
    mode: PatchMode,
) -> Result<String> {
    let mut rendered_hunks = Vec::new();
    for (&hunk_idx, line_set) in selected_by_hunk {
        if line_set.is_empty() {
            continue;
        }
        let Some(hunk) = file.hunks.get(hunk_idx) else {
            continue;
        };
        let rendered = render_hunk(hunk, Some(line_set), mode);
        if rendered.has_changes {
            rendered_hunks.push(rendered);
        }
    }
    assemble_patch(file, &rendered_hunks)
}

/// 提取 `@@ -a,b +c,d @@ suffix` 中的函数上下文后缀（如 ` mod tests {`）
fn extract_hunk_header_suffix(header: &str) -> &str {
    if let Some(rest) = header.strip_prefix("@@") {
        if let Some(end_idx) = rest.find("@@") {
            return &rest[end_idx + 2..];
        }
    }
    ""
}

/// 将包含多处被未修改上下文行隔开的变更簇的 DiffHunk 自动拆分为独立子块（类似 Fork）
pub fn split_hunks_by_context(hunks: Vec<DiffHunk>) -> Vec<DiffHunk> {
    let mut out = Vec::with_capacity(hunks.len());
    for hunk in hunks {
        // 找出所有连续变更簇（'+' 或 '-' 及其紧随的 EOF 换行标记 '=' / '>' / '<'）
        let mut clusters: Vec<(usize, usize)> = Vec::new(); // [start, end)
        let mut i = 0usize;
        let len = hunk.lines.len();
        while i < len {
            let origin = hunk.lines[i].origin;
            if origin == '+' || origin == '-' {
                let start = i;
                i += 1;
                while i < len
                    && matches!(hunk.lines[i].origin, '+' | '-' | '=' | '>' | '<')
                {
                    i += 1;
                }
                clusters.push((start, i));
            } else {
                i += 1;
            }
        }

        if clusters.len() <= 1 {
            out.push(hunk);
            continue;
        }

        let suffix = extract_hunk_header_suffix(&hunk.header);
        let mut boundaries: Vec<usize> = Vec::with_capacity(clusters.len() + 1);
        boundaries.push(0);
        for pair in clusters.windows(2) {
            let prev_end = pair[0].1;
            let next_start = pair[1].0;
            let gap = next_start.saturating_sub(prev_end);
            let mut cut = prev_end + gap / 2;
            // 避免将行尾换行标记（=, >, <）拆到下一个子块开头
            while cut < next_start && matches!(hunk.lines[cut].origin, '=' | '>' | '<') {
                cut += 1;
            }
            boundaries.push(cut);
        }
        boundaries.push(len);

        let mut last_old_lineno: u32 = hunk.old_start.saturating_sub(1);
        let mut last_new_lineno: u32 = hunk.new_start.saturating_sub(1);

        for seg in boundaries.windows(2) {
            let seg_start = seg[0];
            let seg_end = seg[1];
            if seg_start >= seg_end {
                continue;
            }
            let slice = &hunk.lines[seg_start..seg_end];
            let mut old_lines = 0u32;
            let mut new_lines = 0u32;
            let mut first_old: Option<u32> = None;
            let mut first_new: Option<u32> = None;

            for line in slice {
                match line.origin {
                    ' ' => {
                        old_lines += 1;
                        new_lines += 1;
                        if first_old.is_none() {
                            first_old = line.old_lineno;
                        }
                        if first_new.is_none() {
                            first_new = line.new_lineno;
                        }
                    }
                    '-' => {
                        old_lines += 1;
                        if first_old.is_none() {
                            first_old = line.old_lineno;
                        }
                    }
                    '+' => {
                        new_lines += 1;
                        if first_new.is_none() {
                            first_new = line.new_lineno;
                        }
                    }
                    _ => {}
                }
            }

            let old_start = if old_lines > 0 {
                first_old.unwrap_or(last_old_lineno + 1)
            } else {
                last_old_lineno
            };
            let new_start = if new_lines > 0 {
                first_new.unwrap_or(last_new_lineno + 1)
            } else {
                last_new_lineno
            };

            for line in slice {
                if let Some(n) = line.old_lineno {
                    last_old_lineno = n;
                }
                if let Some(n) = line.new_lineno {
                    last_new_lineno = n;
                }
            }

            let header = format!("@@ -{old_start},{old_lines} +{new_start},{new_lines} @@{suffix}");
            out.push(DiffHunk {
                header,
                old_start,
                old_lines,
                new_start,
                new_lines,
                lines: slice.to_vec(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::cli;
    use crate::git::reader::GitReader;
    use crate::git::types::DiffLine;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_repo(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tine_patch_{prefix}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        cli::run_git(&dir, &["init"]).unwrap();
        cli::run_git(&dir, &["config", "user.name", "Tester"]).unwrap();
        cli::run_git(&dir, &["config", "user.email", "tester@example.com"]).unwrap();
        dir
    }

    #[test]
    fn test_build_lines_patch_forward_and_reverse() {
        let file = DiffFile {
            path: "demo.txt".to_string(),
            kind: FileChangeKind::Modified,
            additions: 2,
            deletions: 1,
            image_diff: None,
            hunks_loaded: true,
            hunks: vec![DiffHunk {
                header: "@@ -1,3 +1,4 @@".to_string(),
                old_start: 1,
                old_lines: 3,
                new_start: 1,
                new_lines: 4,
                lines: vec![
                    DiffLine {
                        old_lineno: Some(1),
                        new_lineno: Some(1),
                        origin: ' ',
                        content: "a".to_string(),
                    },
                    DiffLine {
                        old_lineno: Some(2),
                        new_lineno: None,
                        origin: '-',
                        content: "b".to_string(),
                    },
                    DiffLine {
                        old_lineno: None,
                        new_lineno: Some(2),
                        origin: '+',
                        content: "b_new".to_string(),
                    },
                    DiffLine {
                        old_lineno: None,
                        new_lineno: Some(3),
                        origin: '+',
                        content: "c_new".to_string(),
                    },
                    DiffLine {
                        old_lineno: Some(3),
                        new_lineno: Some(4),
                        origin: ' ',
                        content: "d".to_string(),
                    },
                ],
            }],
        };

        // 仅正向暂存第 2 行 (+b_new)，未选中 -b（应转为上下文）与 +c_new（应省略）
        let mut sel = BTreeMap::new();
        sel.insert(0, BTreeSet::from([2usize]));
        let patch = build_lines_patch(&file, &sel, PatchMode::Forward).unwrap();
        assert!(patch.contains("@@ -1,3 +1,4 @@\n"));
        assert!(patch.contains(" a\n b\n+b_new\n d\n"));

        // 仅反向取消暂存第 2 行 (+b_new)，未选中 -b（应省略）与 +c_new（应转为上下文）
        let rev_patch = build_lines_patch(&file, &sel, PatchMode::Reverse).unwrap();
        assert!(rev_patch.contains("@@ -1,3 +1,4 @@\n"));
        assert!(rev_patch.contains(" a\n+b_new\n c_new\n d\n"));
    }

    #[test]
    fn test_real_git_apply_stage_unstage_discard_hunk_and_line() {
        let dir = make_temp_repo("real_apply");
        let file_path = dir.join("sample.txt");
        fs::write(
            &file_path,
            "line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\nline11\nline12\n",
        )
        .unwrap();
        cli::run_git(&dir, &["add", "sample.txt"]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "init"]).unwrap();

        // 修改两个独立区域（间隔 > 6 行，形成 2 个独立 hunk）
        fs::write(
            &file_path,
            "line1\nline2_mod\nline2_extra\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\nline11_mod\nline12\n",
        )
        .unwrap();

        let reader = GitReader::open(&dir).unwrap();
        let diff = reader
            .load_working_tree_file_diff("sample.txt", false)
            .unwrap()
            .unwrap();
        assert_eq!(diff.hunks.len(), 2);

        // 1. 仅按行暂存第一个 hunk 中的 +line2_mod（跳过 -line2 和 +line2_extra）
        let mod_idx = diff.hunks[0]
            .lines
            .iter()
            .position(|l| l.origin == '+' && l.content == "line2_mod")
            .unwrap();
        let mut sel = BTreeMap::new();
        sel.insert(0, BTreeSet::from([mod_idx]));
        let line_patch = build_lines_patch(&diff, &sel, PatchMode::Forward).unwrap();
        cli::apply_patch(&dir, &line_patch, true, false).unwrap();

        let staged_text = cli::run_git(&dir, &["show", ":sample.txt"]).unwrap();
        assert!(staged_text.contains("line2\nline2_mod\nline3"));
        assert!(!staged_text.contains("line2_extra"));
        assert!(!staged_text.contains("line11_mod"));

        // 2. 暂存第二个 hunk 整块
        let diff2 = reader
            .load_working_tree_file_diff("sample.txt", false)
            .unwrap()
            .unwrap();
        let hunk_idx = diff2
            .hunks
            .iter()
            .position(|h| h.lines.iter().any(|l| l.content == "line11_mod"))
            .unwrap();
        let hunk_patch = build_hunk_patch(&diff2, hunk_idx, PatchMode::Forward).unwrap();
        cli::apply_patch(&dir, &hunk_patch, true, false).unwrap();

        let staged_text2 = cli::run_git(&dir, &["show", ":sample.txt"]).unwrap();
        assert!(staged_text2.contains("line11_mod"));

        // 3. 从暂存区反向取消暂存第二个 hunk
        let staged_diff = reader
            .load_working_tree_file_diff("sample.txt", true)
            .unwrap()
            .unwrap();
        let staged_hunk_idx = staged_diff
            .hunks
            .iter()
            .position(|h| h.lines.iter().any(|l| l.content == "line11_mod"))
            .unwrap();
        let unstage_patch =
            build_hunk_patch(&staged_diff, staged_hunk_idx, PatchMode::Reverse).unwrap();
        cli::apply_patch(&dir, &unstage_patch, true, true).unwrap();

        let staged_text3 = cli::run_git(&dir, &["show", ":sample.txt"]).unwrap();
        assert!(!staged_text3.contains("line11_mod"));
        assert!(staged_text3.contains("line2_mod"));

        // 4. 丢弃工作区中未暂存的 line11_mod 块
        let unstaged_diff = reader
            .load_working_tree_file_diff("sample.txt", false)
            .unwrap()
            .unwrap();
        let discard_hunk_idx = unstaged_diff
            .hunks
            .iter()
            .position(|h| h.lines.iter().any(|l| l.content == "line11_mod"))
            .unwrap();
        let discard_patch =
            build_hunk_patch(&unstaged_diff, discard_hunk_idx, PatchMode::Reverse).unwrap();
        cli::apply_patch(&dir, &discard_patch, false, true).unwrap();

        let worktree_text = fs::read_to_string(&file_path)
            .unwrap()
            .replace("\r\n", "\n");
        assert!(!worktree_text.contains("line11_mod"));
        assert!(worktree_text.contains("line11\nline12"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_split_hunks_by_context_and_real_git_apply() {
        let dir = make_temp_repo("auto_split");
        let file_path = dir.join("code.rs");
        // 相距仅 2 行上下文的两处修改，git 默认会合并为单个 hunk
        fs::write(
            &file_path,
            "fn demo() {\n    let a = 1;\n    let keep1 = 10;\n    let keep2 = 20;\n    let b = 2;\n}\n",
        )
        .unwrap();
        cli::run_git(&dir, &["add", "code.rs"]).unwrap();
        cli::run_git(&dir, &["commit", "-m", "init"]).unwrap();

        fs::write(
            &file_path,
            "fn demo() {\n    let a = 100;\n    let keep1 = 10;\n    let keep2 = 20;\n    let b = 200;\n    let c = 300;\n}\n",
        )
        .unwrap();

        let reader = GitReader::open(&dir).unwrap();
        // 关闭自动分块时应为单个 hunk
        let merged = reader
            .load_working_tree_file_diff_with_options(
                "code.rs",
                false,
                crate::git::types::DiffLoadOptions {
                    auto_split_hunks: false,
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(merged.hunks.len(), 1);

        // 开启自动分块时应自动拆分为 2 个独立子块
        let split = reader
            .load_working_tree_file_diff_with_options(
                "code.rs",
                false,
                crate::git::types::DiffLoadOptions {
                    auto_split_hunks: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(split.hunks.len(), 2);
        assert!(split.hunks[0].lines.iter().any(|l| l.content.contains("a = 100")));
        assert!(split.hunks[1].lines.iter().any(|l| l.content.contains("b = 200")));

        // 仅暂存第 2 个拆分出来的子块，验证 git apply 精确生效且不影响第 1 个子块
        let patch2 = build_hunk_patch(&split, 1, PatchMode::Forward).unwrap();
        cli::apply_patch(&dir, &patch2, true, false).unwrap();

        let staged_text = cli::run_git(&dir, &["show", ":code.rs"]).unwrap();
        assert!(staged_text.contains("let a = 1;"));
        assert!(!staged_text.contains("let a = 100;"));
        assert!(staged_text.contains("let b = 200;"));
        assert!(staged_text.contains("let c = 300;"));

        let _ = fs::remove_dir_all(&dir);
    }
}
