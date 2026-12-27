//! 三方合并冲突（3-Way Merge Conflict）纯解析与解决引擎（无 UI 依赖，便于单测）
//!
//! 负责：
//! - 描述单个冲突文件的三方内容（Base / Ours / Theirs）与工作区标记文本
//! - 解析工作区中的标准 Git 冲突标记（2-way `<<<<<<< / ======= / >>>>>>>` 与 diff3 `|||||||`）
//! - 支持按块选择解决策略（当前 / 传入 / 保留双方 / 共同祖先 / 清空 / 自定义）
//! - 合成最终文件内容并检测残留冲突标记

/// 冲突类型分类
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    /// 双方同时修改了同一文本文件（标准三方合并）
    BothModified,
    /// 双方同时新增了同名文件（无共同祖先 Base）
    BothAdded,
    /// 当前分支删除了该文件，传入分支修改了它
    DeletedByUs,
    /// 传入分支删除了该文件，当前分支修改了它
    DeletedByThem,
    /// 二进制文件冲突（无法按行文本合并）
    Binary,
}

impl ConflictKind {
    pub fn label(self) -> &'static str {
        let t = crate::i18n::s();
        match self {
            Self::BothModified => t.conflict_kind_both_modified,
            Self::BothAdded => t.conflict_kind_both_added,
            Self::DeletedByUs => t.conflict_kind_deleted_by_us,
            Self::DeletedByThem => t.conflict_kind_deleted_by_them,
            Self::Binary => t.conflict_kind_binary,
        }
    }
}

/// 单个冲突块的解决策略
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ConflictResolution {
    /// 尚未解决（输出中保留原冲突标记）
    #[default]
    Unresolved,
    /// 采用当前分支（Ours / HEAD）
    Ours,
    /// 采用传入变更（Theirs / Incoming）
    Theirs,
    /// 保留双方：当前在前，传入在后
    BothOursFirst,
    /// 保留双方：传入在前，当前在后
    BothTheirsFirst,
    /// 恢复共同祖先（Base）
    Base,
    /// 删除该冲突块（置空）
    None,
}

impl ConflictResolution {
    pub fn is_resolved(&self) -> bool {
        !matches!(self, Self::Unresolved)
    }

    pub fn label(&self) -> &'static str {
        let t = crate::i18n::s();
        match self {
            Self::Unresolved => t.conflict_res_unresolved,
            Self::Ours => t.conflict_res_ours,
            Self::Theirs => t.conflict_res_theirs,
            Self::BothOursFirst => t.conflict_res_both_ours_first,
            Self::BothTheirsFirst => t.conflict_res_both_theirs_first,
            Self::Base => t.conflict_res_base,
            Self::None => t.conflict_res_none,
        }
    }
}

/// 单个冲突块的结构化信息
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictBlock {
    pub id: usize,
    pub ours_label: String,
    pub base_label: Option<String>,
    pub theirs_label: String,
    pub ours_lines: Vec<String>,
    pub base_lines: Option<Vec<String>>,
    pub theirs_lines: Vec<String>,
    pub resolution: ConflictResolution,
}

impl ConflictBlock {
    /// 根据当前解决策略输出该冲突块对应的结果行
    pub fn resolved_lines(&self) -> Vec<String> {
        match &self.resolution {
            ConflictResolution::Unresolved => {
                let mut out = Vec::new();
                if self.ours_label.is_empty() {
                    out.push("<<<<<<< HEAD".to_string());
                } else {
                    out.push(format!("<<<<<<< {}", self.ours_label));
                }
                out.extend(self.ours_lines.iter().cloned());
                if let Some(base) = &self.base_lines {
                    let lbl = self.base_label.as_deref().unwrap_or("base");
                    out.push(format!("||||||| {lbl}"));
                    out.extend(base.iter().cloned());
                }
                out.push("=======".to_string());
                out.extend(self.theirs_lines.iter().cloned());
                if self.theirs_label.is_empty() {
                    out.push(">>>>>>> incoming".to_string());
                } else {
                    out.push(format!(">>>>>>> {}", self.theirs_label));
                }
                out
            }
            ConflictResolution::Ours => self.ours_lines.clone(),
            ConflictResolution::Theirs => self.theirs_lines.clone(),
            ConflictResolution::BothOursFirst => {
                let mut out = self.ours_lines.clone();
                out.extend(self.theirs_lines.iter().cloned());
                out
            }
            ConflictResolution::BothTheirsFirst => {
                let mut out = self.theirs_lines.clone();
                out.extend(self.ours_lines.iter().cloned());
                out
            }
            ConflictResolution::Base => self.base_lines.clone().unwrap_or_default(),
            ConflictResolution::None => Vec::new(),
        }
    }
}

/// 文件按顺序拆分的合并片段（公共上下文块 + 冲突块交替）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeSegment {
    Common {
        /// 在工作区中的起始行号（1-based，仅用于展示）
        start_line: usize,
        lines: Vec<String>,
    },
    Conflict(ConflictBlock),
}

/// 从 Git Index（stage 1/2/3）与工作区读取到的完整三方冲突文件数据
#[derive(Debug, Clone)]
pub struct ConflictFileData {
    pub path: String,
    pub kind: ConflictKind,
    pub ours_label: String,
    pub theirs_label: String,
    /// Stage 1: 共同祖先内容（BothAdded 或缺失时为 None）
    #[allow(dead_code)]
    pub base_content: Option<String>,
    /// Stage 2: 当前分支内容（DeletedByUs 时为 None）
    #[allow(dead_code)]
    pub ours_content: Option<String>,
    /// Stage 3: 传入分支内容（DeletedByThem 时为 None）
    #[allow(dead_code)]
    pub theirs_content: Option<String>,
    /// 工作区当前文件内容（含冲突标记）
    pub workdir_content: String,
    /// 原始文件是否采用 CRLF 换行
    pub use_crlf: bool,
    /// 原始文件末尾是否有换行符
    pub trailing_newline: bool,
    /// 二进制文件大小信息 (ours_bytes, theirs_bytes)
    pub binary_sizes: (Option<u64>, Option<u64>),
    /// 解析后的合并片段列表
    pub segments: Vec<MergeSegment>,
}

impl ConflictFileData {
    /// 冲突块总数
    pub fn conflict_count(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, MergeSegment::Conflict(_)))
            .count()
    }

    /// 尚未解决的冲突块数量
    pub fn unresolved_count(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, MergeSegment::Conflict(b) if !b.resolution.is_resolved()))
            .count()
    }

    /// 设置指定冲突块的解决策略
    pub fn set_block_resolution(&mut self, block_id: usize, resolution: ConflictResolution) -> bool {
        for seg in &mut self.segments {
            if let MergeSegment::Conflict(block) = seg
                && block.id == block_id
            {
                block.resolution = resolution;
                return true;
            }
        }
        false
    }

    /// 对全部冲突块批量应用同一种解决策略
    pub fn resolve_all(&mut self, resolution: ConflictResolution) {
        for seg in &mut self.segments {
            if let MergeSegment::Conflict(block) = seg {
                if resolution == ConflictResolution::Base && block.base_lines.is_none() {
                    continue;
                }
                block.resolution = resolution.clone();
            }
        }
    }

    /// 根据所有片段的当前选择，合成完整的输出文本
    pub fn compose_result(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        for seg in &self.segments {
            match seg {
                MergeSegment::Common { lines: common, .. } => {
                    lines.extend(common.iter().cloned());
                }
                MergeSegment::Conflict(block) => {
                    lines.extend(block.resolved_lines());
                }
            }
        }
        let sep = if self.use_crlf { "\r\n" } else { "\n" };
        let mut out = lines.join(sep);
        if self.trailing_newline && !out.is_empty() {
            out.push_str(sep);
        }
        out
    }
}

/// 检测文本中是否仍残留未解决的 Git 冲突标记行
pub fn has_conflict_markers(text: &str) -> bool {
    text.lines().any(|line| {
        let l = line.trim_end_matches('\r');
        l.starts_with("<<<<<<<") || l == "=======" || l.starts_with(">>>>>>>")
    })
}

/// 将工作区文本解析为 `MergeSegment` 列表（支持标准 2-way 与 diff3 `|||||||` 标记）
///
/// 若 `base_content` 存在且某个冲突块未自带 `|||||||` 段落，会尽量通过上下锚点行从 `base_content`
/// 中对齐提取对应的共同祖先片段，以便在三方视图中直观对照 Base。
pub fn parse_conflict_segments(
    workdir_text: &str,
    base_content: Option<&str>,
    default_ours_label: &str,
    default_theirs_label: &str,
) -> Vec<MergeSegment> {
    let raw_lines: Vec<String> = split_lines_preserve(workdir_text);
    let mut segments: Vec<MergeSegment> = Vec::new();
    let mut common_buf: Vec<String> = Vec::new();
    let mut common_start = 1usize;
    let mut next_block_id = 0usize;

    let mut i = 0usize;
    while i < raw_lines.len() {
        let line = &raw_lines[i];
        if let Some(rest) = line.strip_prefix("<<<<<<<") {
            // 尝试向前扫描找到匹配的 ======= 与 >>>>>>>
            let ours_label = rest.trim().to_string();
            let mut j = i + 1;
            let mut base_start_idx: Option<usize> = None;
            let mut base_label: Option<String> = None;
            let mut sep_idx: Option<usize> = None;
            let mut end_idx: Option<usize> = None;
            let mut theirs_label = String::new();

            while j < raw_lines.len() {
                let probe = &raw_lines[j];
                if sep_idx.is_none() && base_start_idx.is_none() && probe.starts_with("|||||||") {
                    base_start_idx = Some(j);
                    let lbl = probe.trim_start_matches("|||||||").trim();
                    base_label = Some(if lbl.is_empty() {
                        "base".to_string()
                    } else {
                        lbl.to_string()
                    });
                } else if sep_idx.is_none() && probe == "=======" {
                    sep_idx = Some(j);
                } else if sep_idx.is_some() && probe.starts_with(">>>>>>>") {
                    end_idx = Some(j);
                    theirs_label = probe.trim_start_matches(">>>>>>>").trim().to_string();
                    break;
                }
                j += 1;
            }

            if let (Some(sep), Some(end)) = (sep_idx, end_idx) {
                if !common_buf.is_empty() {
                    segments.push(MergeSegment::Common {
                        start_line: common_start,
                        lines: std::mem::take(&mut common_buf),
                    });
                }

                let (ours_lines, base_lines) = match base_start_idx {
                    Some(b_idx) => (
                        raw_lines[i + 1..b_idx].to_vec(),
                        Some(raw_lines[b_idx + 1..sep].to_vec()),
                    ),
                    None => (raw_lines[i + 1..sep].to_vec(), None),
                };
                let theirs_lines = raw_lines[sep + 1..end].to_vec();

                segments.push(MergeSegment::Conflict(ConflictBlock {
                    id: next_block_id,
                    ours_label: if ours_label.is_empty() {
                        default_ours_label.to_string()
                    } else {
                        ours_label
                    },
                    base_label,
                    theirs_label: if theirs_label.is_empty() {
                        default_theirs_label.to_string()
                    } else {
                        theirs_label
                    },
                    ours_lines,
                    base_lines,
                    theirs_lines,
                    resolution: ConflictResolution::Unresolved,
                }));
                next_block_id += 1;
                i = end + 1;
                common_start = i + 1;
                continue;
            }
        }

        if common_buf.is_empty() {
            common_start = i + 1;
        }
        common_buf.push(line.clone());
        i += 1;
    }

    if !common_buf.is_empty() {
        segments.push(MergeSegment::Common {
            start_line: common_start,
            lines: common_buf,
        });
    }

    // 若工作区使用标准 2-way 冲突标记（不含 |||||||），尝试利用 Stage 1 Base 文本按前后锚点补齐 base_lines
    if let Some(base_text) = base_content {
        fill_missing_base_lines(&mut segments, base_text);
    }

    segments
}

/// 当工作区文件缺少冲突标记（例如 delete/modify 或已手动移除标记），基于 Stage 1/2/3 构造单块冲突供用户对照
pub fn build_whole_file_conflict(
    base_content: Option<&str>,
    ours_content: Option<&str>,
    theirs_content: Option<&str>,
    ours_label: &str,
    theirs_label: &str,
) -> Vec<MergeSegment> {
    vec![MergeSegment::Conflict(ConflictBlock {
        id: 0,
        ours_label: ours_label.to_string(),
        base_label: base_content.map(|_| "base".to_string()),
        theirs_label: theirs_label.to_string(),
        ours_lines: ours_content.map(split_lines_preserve).unwrap_or_default(),
        base_lines: base_content.map(split_lines_preserve),
        theirs_lines: theirs_content.map(split_lines_preserve).unwrap_or_default(),
        resolution: ConflictResolution::Unresolved,
    })]
}

/// 将文本按行拆分为 Vec<String>（统一去除末尾 `\r`）
pub fn split_lines_preserve(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let normalized = text.replace("\r\n", "\n");
    let trimmed = normalized.strip_suffix('\n').unwrap_or(&normalized);
    if trimmed.is_empty() && normalized == "\n" {
        return vec![String::new()];
    }
    trimmed.split('\n').map(ToOwned::to_owned).collect()
}

/// 利用每个冲突块前后的 Common 锚点行，在 Stage 1 `base_text` 中定位对应的共同祖先片段
fn fill_missing_base_lines(segments: &mut [MergeSegment], base_text: &str) {
    let base_lines = split_lines_preserve(base_text);
    let mut search_cursor = 0usize;
    let total = segments.len();

    for idx in 0..total {
        let needs_base = matches!(
            &segments[idx],
            MergeSegment::Conflict(b) if b.base_lines.is_none()
        );
        if !needs_base {
            continue;
        }

        // 前锚点：取紧邻前一个 Common 段的最后最多 3 行
        let before_anchor: Vec<String> = if idx > 0 {
            if let MergeSegment::Common { lines, .. } = &segments[idx - 1] {
                let take = lines.len().min(3);
                lines[lines.len() - take..].to_vec()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        // 后锚点：取紧邻后一个 Common 段的最前最多 3 行
        let after_anchor: Vec<String> = if idx + 1 < total {
            if let MergeSegment::Common { lines, .. } = &segments[idx + 1] {
                let take = lines.len().min(3);
                lines[..take].to_vec()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let start = if before_anchor.is_empty() {
            search_cursor
        } else if let Some(pos) = find_subslice(&base_lines, &before_anchor, search_cursor) {
            pos + before_anchor.len()
        } else {
            // 退化为单行末尾锚点匹配
            let last_line = &before_anchor[before_anchor.len() - 1..];
            if let Some(pos) = find_subslice(&base_lines, last_line, search_cursor) {
                pos + 1
            } else {
                continue;
            }
        };

        let end = if after_anchor.is_empty() {
            base_lines.len()
        } else if let Some(pos) = find_subslice(&base_lines, &after_anchor, start) {
            pos
        } else {
            let first_line = &after_anchor[..1];
            if let Some(pos) = find_subslice(&base_lines, first_line, start) {
                pos
            } else {
                continue;
            }
        };

        if start <= end && end <= base_lines.len() {
            if let MergeSegment::Conflict(block) = &mut segments[idx] {
                block.base_lines = Some(base_lines[start..end].to_vec());
                block.base_label = Some(crate::i18n::s().merge_base_label.to_string());
            }
            search_cursor = end;
        }
    }
}

fn find_subslice(haystack: &[String], needle: &[String], start_from: usize) -> Option<usize> {
    if needle.is_empty() || start_from >= haystack.len() || needle.len() > haystack.len() - start_from
    {
        return None;
    }
    (start_from..=haystack.len() - needle.len()).find(|&i| haystack[i..i + needle.len()] == *needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_standard_two_way_markers_and_align_base() {
        let base = "line1\norig_a\norig_b\nline4\n";
        let workdir = "line1\n<<<<<<< HEAD\nours_a\n=======\ntheirs_a\ntheirs_b\n>>>>>>> feature\nline4\n";
        let segments = parse_conflict_segments(workdir, Some(base), "HEAD", "feature");
        assert_eq!(segments.len(), 3);

        match &segments[0] {
            MergeSegment::Common { lines, .. } => assert_eq!(lines, &["line1"]),
            _ => panic!("第一段应为 Common"),
        }
        match &segments[1] {
            MergeSegment::Conflict(b) => {
                assert_eq!(b.id, 0);
                assert_eq!(b.ours_label, "HEAD");
                assert_eq!(b.theirs_label, "feature");
                assert_eq!(b.ours_lines, vec!["ours_a"]);
                assert_eq!(b.theirs_lines, vec!["theirs_a", "theirs_b"]);
                assert_eq!(
                    b.base_lines.as_deref(),
                    Some(&["orig_a".to_string(), "orig_b".to_string()][..])
                );
            }
            _ => panic!("第二段应为 Conflict"),
        }
        match &segments[2] {
            MergeSegment::Common { lines, .. } => assert_eq!(lines, &["line4"]),
            _ => panic!("第三段应为 Common"),
        }
    }

    #[test]
    fn test_parse_diff3_markers_and_compose_resolutions() {
        let workdir = "head\n<<<<<<< main\na1\n||||||| base\norig\n=======\nb1\nb2\n>>>>>>> dev\ntail\n";
        let segments = parse_conflict_segments(workdir, None, "main", "dev");
        let mut data = ConflictFileData {
            path: "demo.rs".to_string(),
            kind: ConflictKind::BothModified,
            ours_label: "main".to_string(),
            theirs_label: "dev".to_string(),
            base_content: Some("head\norig\ntail\n".to_string()),
            ours_content: Some("head\na1\ntail\n".to_string()),
            theirs_content: Some("head\nb1\nb2\ntail\n".to_string()),
            workdir_content: workdir.to_string(),
            use_crlf: false,
            trailing_newline: true,
            binary_sizes: (None, None),
            segments,
        };

        assert_eq!(data.conflict_count(), 1);
        assert_eq!(data.unresolved_count(), 1);
        assert!(has_conflict_markers(&data.compose_result()));

        // 采用当前
        data.set_block_resolution(0, ConflictResolution::Ours);
        assert_eq!(data.unresolved_count(), 0);
        assert_eq!(data.compose_result(), "head\na1\ntail\n");
        assert!(!has_conflict_markers(&data.compose_result()));

        // 采用传入
        data.set_block_resolution(0, ConflictResolution::Theirs);
        assert_eq!(data.compose_result(), "head\nb1\nb2\ntail\n");

        // 保留双方（当前在前）
        data.set_block_resolution(0, ConflictResolution::BothOursFirst);
        assert_eq!(data.compose_result(), "head\na1\nb1\nb2\ntail\n");

        // 保留双方（传入在前）
        data.set_block_resolution(0, ConflictResolution::BothTheirsFirst);
        assert_eq!(data.compose_result(), "head\nb1\nb2\na1\ntail\n");

        // 恢复祖先
        data.set_block_resolution(0, ConflictResolution::Base);
        assert_eq!(data.compose_result(), "head\norig\ntail\n");

        // 忽略清空
        data.set_block_resolution(0, ConflictResolution::None);
        assert_eq!(data.compose_result(), "head\ntail\n");
    }

    #[test]
    fn test_crlf_preservation_and_multiple_blocks() {
        let workdir = "top\r\n<<<<<<< HEAD\r\nA\r\n=======\r\nB\r\n>>>>>>> br\r\nmid\r\n<<<<<<< HEAD\r\nC\r\n=======\r\nD\r\n>>>>>>> br\r\nend\r\n";
        let segments = parse_conflict_segments(workdir, None, "HEAD", "br");
        let mut data = ConflictFileData {
            path: "win.txt".to_string(),
            kind: ConflictKind::BothModified,
            ours_label: "HEAD".to_string(),
            theirs_label: "br".to_string(),
            base_content: None,
            ours_content: None,
            theirs_content: None,
            workdir_content: workdir.to_string(),
            use_crlf: true,
            trailing_newline: true,
            binary_sizes: (None, None),
            segments,
        };
        assert_eq!(data.conflict_count(), 2);
        data.set_block_resolution(0, ConflictResolution::Ours);
        data.set_block_resolution(1, ConflictResolution::Theirs);
        assert_eq!(data.compose_result(), "top\r\nA\r\nmid\r\nD\r\nend\r\n");
    }
}
