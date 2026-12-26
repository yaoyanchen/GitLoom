use crate::git::types::CommitSummary;

/// 泳道连线类型
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EdgeKind {
    /// 上下贯通的竖直泳道线（某活跃列在本行保持不变）
    Straight,
    /// 从其他活跃列汇入当前提交节点（多条路径指向同一提交）
    MergeLeft,
    MergeRight,
    /// 从当前提交节点分叉到父提交所在的另一列（常规合并或分叉汇聚）
    BranchLeft,
    BranchRight,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphEdge {
    pub from_lane: usize,
    pub to_lane: usize,
    pub color_index: usize,
    pub kind: EdgeKind,
}

/// 与 commits 列表一一对应的单行泳道绘制指令
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphRow {
    pub commit_lane: usize,
    pub color_index: usize,
    /// 当前提交节点上方是否有直通泳道线连入（用于平滑衔接上一行）
    pub has_incoming_straight: bool,
    pub edges: Vec<GraphEdge>,
    pub max_lanes: usize,
}

/// 供纯算法使用的最小提交节点视图（解耦 UI 与 git2）
#[derive(Debug, Clone)]
pub struct CommitNode<'a> {
    pub oid: &'a str,
    pub parents: Vec<&'a str>,
}

#[derive(Debug, Clone)]
struct ActiveLane {
    expected_oid: String,
    color_index: usize,
}

/// 对拓扑排序后的 `CommitSummary` 列表计算每一行的泳道绘制数据
pub fn compute_graph_rows(commits: &[CommitSummary]) -> Vec<GraphRow> {
    let nodes: Vec<CommitNode<'_>> = commits
        .iter()
        .map(|c| CommitNode {
            oid: c.oid.as_str(),
            parents: c.parents.iter().map(String::as_str).collect(),
        })
        .collect();
    compute_graph_layout(&nodes)
}

/// 贪心活跃列分配算法（纯 Rust，零 UI 依赖）
///
/// 输入：按 `TOPOLOGICAL | TIME` 排序的提交节点列表
/// 输出：与输入等长的 `Vec<GraphRow>`
pub fn compute_graph_layout(commits: &[CommitNode<'_>]) -> Vec<GraphRow> {
    let mut rows = Vec::with_capacity(commits.len());
    let mut active_lanes: Vec<Option<ActiveLane>> = Vec::new();
    let mut next_color: usize = 0;

    for commit in commits {
        let mut edges = Vec::new();

        // 1. 查找所有正在等待当前 commit.oid 的活跃列
        let matching_lanes: Vec<usize> = active_lanes
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                slot.as_ref()
                    .filter(|lane| lane.expected_oid == commit.oid)
                    .map(|_| idx)
            })
            .collect();

        // 2. 确定当前提交圆点所在的列与颜色
        let (commit_lane, commit_color) = if let Some(&primary) = matching_lanes.first() {
            let color = active_lanes[primary]
                .as_ref()
                .map(|l| l.color_index)
                .unwrap_or(0);

            // 其余也在等待同一 oid 的列汇入 primary 列并释放
            for &other_lane in matching_lanes.iter().skip(1) {
                let other_color = active_lanes[other_lane]
                    .as_ref()
                    .map(|l| l.color_index)
                    .unwrap_or(color);
                let kind = if other_lane > primary {
                    EdgeKind::MergeLeft
                } else {
                    EdgeKind::MergeRight
                };
                edges.push(GraphEdge {
                    from_lane: other_lane,
                    to_lane: primary,
                    color_index: other_color,
                    kind,
                });
                active_lanes[other_lane] = None;
            }

            (primary, color)
        } else {
            // 新分支顶端：优先复用最左侧空槽，否则追加新列
            let color = next_color;
            next_color = next_color.wrapping_add(1);
            let lane_idx = allocate_lane(&mut active_lanes, commit.oid.to_string(), color);
            (lane_idx, color)
        };

        // 3. 记录所有非当前提交的活跃列的直通竖线
        for (lane_idx, slot) in active_lanes.iter().enumerate() {
            if lane_idx == commit_lane {
                continue;
            }
            if let Some(lane) = slot {
                edges.push(GraphEdge {
                    from_lane: lane_idx,
                    to_lane: lane_idx,
                    color_index: lane.color_index,
                    kind: EdgeKind::Straight,
                });
            }
        }

        // 记录本行更新父提交前的最大列宽
        let width_before = active_lanes.len();

        // 4. 将当前提交的父提交分配到活跃列
        if commit.parents.is_empty() {
            // 根提交：结束当前泳道
            active_lanes[commit_lane] = None;
        } else {
            // 第一父提交：尽量沿用当前列，若已有其他列在等它则连过去并释放当前列
            let first_parent = commit.parents[0];
            if let Some(existing_lane) = find_lane_waiting_for(&active_lanes, first_parent, Some(commit_lane)) {
                let kind = if existing_lane < commit_lane {
                    EdgeKind::BranchLeft
                } else {
                    EdgeKind::BranchRight
                };
                edges.push(GraphEdge {
                    from_lane: commit_lane,
                    to_lane: existing_lane,
                    color_index: commit_color,
                    kind,
                });
                active_lanes[commit_lane] = None;
            } else {
                active_lanes[commit_lane] = Some(ActiveLane {
                    expected_oid: first_parent.to_string(),
                    color_index: commit_color,
                });
                edges.push(GraphEdge {
                    from_lane: commit_lane,
                    to_lane: commit_lane,
                    color_index: commit_color,
                    kind: EdgeKind::Straight,
                });
            }

            // 其余父提交（常规双亲合并 / Octopus 多父合并）
            for &extra_parent in commit.parents.iter().skip(1) {
                if let Some(existing_lane) = find_lane_waiting_for(&active_lanes, extra_parent, None) {
                    let target_color = active_lanes[existing_lane]
                        .as_ref()
                        .map(|l| l.color_index)
                        .unwrap_or(commit_color);
                    let kind = if existing_lane < commit_lane {
                        EdgeKind::BranchLeft
                    } else {
                        EdgeKind::BranchRight
                    };
                    edges.push(GraphEdge {
                        from_lane: commit_lane,
                        to_lane: existing_lane,
                        color_index: target_color,
                        kind,
                    });
                } else {
                    let branch_color = next_color;
                    next_color = next_color.wrapping_add(1);
                    let new_lane =
                        allocate_lane(&mut active_lanes, extra_parent.to_string(), branch_color);
                    let kind = if new_lane < commit_lane {
                        EdgeKind::BranchLeft
                    } else {
                        EdgeKind::BranchRight
                    };
                    edges.push(GraphEdge {
                        from_lane: commit_lane,
                        to_lane: new_lane,
                        color_index: branch_color,
                        kind,
                    });
                }
            }
        }

        let width_after = active_lanes.len();
        let max_lanes = width_before.max(width_after).max(commit_lane + 1);
        let has_incoming_straight = !matching_lanes.is_empty();

        rows.push(GraphRow {
            commit_lane,
            color_index: commit_color,
            has_incoming_straight,
            edges,
            max_lanes,
        });

        // 5. 裁剪尾部空列，保持列宽紧凑
        while matches!(active_lanes.last(), Some(None)) {
            active_lanes.pop();
        }
    }

    rows
}

fn find_lane_waiting_for(
    lanes: &[Option<ActiveLane>],
    oid: &str,
    skip_lane: Option<usize>,
) -> Option<usize> {
    lanes.iter().enumerate().find_map(|(idx, slot)| {
        if Some(idx) == skip_lane {
            return None;
        }
        slot.as_ref()
            .filter(|lane| lane.expected_oid == oid)
            .map(|_| idx)
    })
}

fn allocate_lane(lanes: &mut Vec<Option<ActiveLane>>, expected_oid: String, color_index: usize) -> usize {
    if let Some(free_idx) = lanes.iter().position(Option::is_none) {
        lanes[free_idx] = Some(ActiveLane {
            expected_oid,
            color_index,
        });
        free_idx
    } else {
        lanes.push(Some(ActiveLane {
            expected_oid,
            color_index,
        }));
        lanes.len() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node<'a>(oid: &'a str, parents: Vec<&'a str>) -> CommitNode<'a> {
        CommitNode { oid, parents }
    }

    #[test]
    fn test_empty_history() {
        let rows = compute_graph_layout(&[]);
        assert!(rows.is_empty());
    }

    #[test]
    fn test_linear_history() {
        // C3 -> C2 -> C1
        let commits = vec![
            node("c3", vec!["c2"]),
            node("c2", vec!["c1"]),
            node("c1", vec![]),
        ];
        let rows = compute_graph_layout(&commits);
        assert_eq!(rows.len(), 3);

        // 所有提交都在第 0 列且保持相同颜色
        for row in &rows {
            assert_eq!(row.commit_lane, 0);
            assert_eq!(row.color_index, 0);
            assert_eq!(row.max_lanes, 1);
        }
        // 根提交没有向下连线
        assert!(rows[2].edges.is_empty());
    }

    #[test]
    fn test_branch_fork() {
        // 两个分支顶端 B1、A1 共同指向底座 BASE：
        // B1 -> BASE
        // A1 -> BASE
        // BASE -> []
        let commits = vec![
            node("b1", vec!["base"]),
            node("a1", vec!["base"]),
            node("base", vec![]),
        ];
        let rows = compute_graph_layout(&commits);
        assert_eq!(rows.len(), 3);

        // b1 在列 0
        assert_eq!(rows[0].commit_lane, 0);
        // a1 是独立分支顶端，分配到列 1，并且连向已有等待 base 的列 0
        assert_eq!(rows[1].commit_lane, 1);
        assert!(rows[1]
            .edges
            .iter()
            .any(|e| e.from_lane == 1 && e.to_lane == 0 && e.kind == EdgeKind::BranchLeft));
        // base 回到列 0
        assert_eq!(rows[2].commit_lane, 0);
    }

    #[test]
    fn test_standard_merge() {
        // M(c2, f1) -> c2 -> c1
        //           \-> f1 -> c1
        let commits = vec![
            node("m", vec!["c2", "f1"]),
            node("f1", vec!["c1"]),
            node("c2", vec!["c1"]),
            node("c1", vec![]),
        ];
        let rows = compute_graph_layout(&commits);
        assert_eq!(rows.len(), 4);

        // Merge 提交 M 在列 0，分出一条连向列 1 (f1) 的 BranchRight
        assert_eq!(rows[0].commit_lane, 0);
        assert!(rows[0]
            .edges
            .iter()
            .any(|e| e.from_lane == 0 && e.to_lane == 1 && e.kind == EdgeKind::BranchRight));

        // f1 在列 1，并保持列 0 直通
        assert_eq!(rows[1].commit_lane, 1);
        assert!(rows[1]
            .edges
            .iter()
            .any(|e| e.from_lane == 0 && e.to_lane == 0 && e.kind == EdgeKind::Straight));

        // c2 在列 0，因为列 1 也在等 c1，c2 连向列 1 或 c1 汇入列 0
        assert_eq!(rows[2].commit_lane, 0);

        // 最终 c1 位于有效泳道且无向下悬空边
        assert!(rows[3].edges.iter().all(|e| e.kind != EdgeKind::Straight));
    }

    #[test]
    fn test_octopus_multi_parent_merge() {
        // Octopus merge: M 有 3 个父提交 (p1, p2, p3)，共同祖先 root
        let commits = vec![
            node("m", vec!["p1", "p2", "p3"]),
            node("p3", vec!["root"]),
            node("p2", vec!["root"]),
            node("p1", vec!["root"]),
            node("root", vec![]),
        ];
        let rows = compute_graph_layout(&commits);
        assert_eq!(rows.len(), 5);

        // M 在列 0，至少扩展出 3 条活跃列（0: p1, 1: p2, 2: p3）
        assert_eq!(rows[0].commit_lane, 0);
        assert_eq!(rows[0].max_lanes, 3);
        let branch_edges: Vec<&GraphEdge> = rows[0]
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::BranchRight)
            .collect();
        assert_eq!(branch_edges.len(), 2);

        // p3, p2, p1 分别命中对应泳道
        assert_eq!(rows[1].commit_lane, 2);
        assert_eq!(rows[2].commit_lane, 1);
        assert_eq!(rows[3].commit_lane, 0);
    }
}
