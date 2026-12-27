use std::collections::BTreeSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::BranchInfo;
use crate::i18n::s;
use crate::state::repo_state::RepoState;
use crate::ui::context_menu::UiOverlayState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullDropdownKind {
    Remote,
    Branch,
}

/// Pull 弹窗状态（选择远端、远端分支、合并目标与变基/自动暂存选项）
#[derive(Clone, Debug)]
pub struct PullDialogState {
    pub repo_branches: Vec<BranchInfo>,
    pub remotes: Vec<String>,
    pub remote_index: usize,
    pub remote_branches: Vec<String>,
    pub branch_index: usize,
    pub into_branch: Option<String>,
    pub rebase: bool,
    pub autostash: bool,
    pub open_dropdown: Option<PullDropdownKind>,
}

impl PullDialogState {
    pub fn new(
        repo_branches: Vec<BranchInfo>,
        configured_remotes: Vec<String>,
        preferred_remote: Option<String>,
        preferred_branch: Option<String>,
    ) -> Self {
        let head_branch = repo_branches
            .iter()
            .find(|b| !b.is_remote && b.is_head)
            .cloned();
        let into_branch = head_branch.as_ref().map(|b| b.name.clone());
        let upstream_pair = head_branch
            .as_ref()
            .and_then(|b| b.upstream.as_deref())
            .and_then(|u| u.split_once('/'))
            .map(|(r, b)| (r.to_string(), b.to_string()));

        let mut remotes = configured_remotes;
        for b in repo_branches.iter().filter(|b| b.is_remote) {
            if let Some((remote, _)) = b.name.split_once('/')
                && !remotes.iter().any(|r| r == remote)
            {
                remotes.push(remote.to_string());
            }
        }
        if let Some((ref up_remote, _)) = upstream_pair
            && !remotes.iter().any(|r| r == up_remote)
        {
            remotes.push(up_remote.clone());
        }
        if remotes.is_empty() {
            remotes.push("origin".to_string());
        }
        remotes.sort_by(|a, b| {
            (b == "origin")
                .cmp(&(a == "origin"))
                .then_with(|| a.cmp(b))
        });

        let remote_index = preferred_remote
            .as_deref()
            .and_then(|pr| remotes.iter().position(|r| r == pr))
            .or_else(|| {
                upstream_pair
                    .as_ref()
                    .and_then(|(ur, _)| remotes.iter().position(|r| r == ur))
            })
            .or_else(|| remotes.iter().position(|r| r == "origin"))
            .unwrap_or(0);

        let mut state = Self {
            repo_branches,
            remotes,
            remote_index,
            remote_branches: Vec::new(),
            branch_index: 0,
            into_branch,
            rebase: false,
            autostash: false,
            open_dropdown: None,
        };
        state.rebuild_remote_branches(preferred_branch.as_deref());
        state
    }

    pub fn selected_remote(&self) -> Option<&str> {
        self.remotes.get(self.remote_index).map(String::as_str)
    }

    pub fn selected_remote_branch(&self) -> Option<&str> {
        self.remote_branches
            .get(self.branch_index)
            .map(String::as_str)
    }

    pub fn selected_remote_branch_label(&self) -> String {
        match (self.selected_remote(), self.selected_remote_branch()) {
            (Some(remote), Some(branch)) => format!("{remote}/{branch}"),
            _ => "—".to_string(),
        }
    }

    pub fn set_remote_index(&mut self, index: usize) {
        if index < self.remotes.len() && index != self.remote_index {
            self.remote_index = index;
            self.rebuild_remote_branches(None);
        }
        self.open_dropdown = None;
    }

    pub fn set_branch_index(&mut self, index: usize) {
        if index < self.remote_branches.len() {
            self.branch_index = index;
        }
        self.open_dropdown = None;
    }

    pub fn toggle_dropdown(&mut self, kind: PullDropdownKind) {
        self.open_dropdown = if self.open_dropdown == Some(kind) {
            None
        } else {
            Some(kind)
        };
    }

    fn current_upstream(&self) -> Option<(String, String)> {
        self.repo_branches
            .iter()
            .find(|b| !b.is_remote && b.is_head)
            .and_then(|b| b.upstream.as_deref())
            .and_then(|u| u.split_once('/'))
            .map(|(r, b)| (r.to_string(), b.to_string()))
    }

    fn rebuild_remote_branches(&mut self, preferred_branch: Option<&str>) {
        let Some(remote) = self.selected_remote().map(ToOwned::to_owned) else {
            self.remote_branches.clear();
            self.branch_index = 0;
            return;
        };

        let mut names: BTreeSet<String> = BTreeSet::new();
        let prefix = format!("{remote}/");
        for b in self
            .repo_branches
            .iter()
            .filter(|b| b.is_remote && b.name.starts_with(&prefix))
        {
            let leaf = &b.name[prefix.len()..];
            if !leaf.is_empty() && leaf != "HEAD" {
                names.insert(leaf.to_string());
            }
        }

        let upstream = self.current_upstream();
        if let Some((ref up_remote, ref up_branch)) = upstream
            && *up_remote == remote
            && !up_branch.is_empty()
        {
            names.insert(up_branch.clone());
        }
        if let Some(pb) = preferred_branch.filter(|b| !b.is_empty()) {
            names.insert(pb.to_string());
        }
        if names.is_empty()
            && let Some(ref into) = self.into_branch
            && !into.is_empty()
        {
            names.insert(into.clone());
        }

        self.remote_branches = names.into_iter().collect();

        let find_idx = |branch: &str| self.remote_branches.iter().position(|b| b == branch);
        self.branch_index = preferred_branch
            .and_then(find_idx)
            .or_else(|| {
                upstream
                    .as_ref()
                    .filter(|(r, _)| *r == remote)
                    .and_then(|(_, b)| find_idx(b))
            })
            .or_else(|| self.into_branch.as_deref().and_then(find_idx))
            .unwrap_or(0);
    }
}

/// 提交当前 Pull 弹窗（执行后台 git pull 并关闭弹窗）
pub fn submit_pull_dialog(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &mut App,
) {
    let Some(state) = overlay.read(cx).pull.clone() else {
        return;
    };
    let (Some(remote), Some(remote_branch)) = (
        state.selected_remote().map(ToOwned::to_owned),
        state.selected_remote_branch().map(ToOwned::to_owned),
    ) else {
        return;
    };

    overlay.update(cx, |o, cx| o.close_pull(cx));
    repo.update(cx, |r, cx| {
        r.run_pull_with_options(
            remote,
            remote_branch,
            state.rebase,
            state.autostash,
            cx,
        );
    });
}

fn selector_box(
    id: &'static str,
    text: String,
    is_open: bool,
    theme: &gpui_kit::component::theme::Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .w_full()
        .h(px(30.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(if is_open { theme.primary } else { theme.input })
        .bg(theme.background)
        .items_center()
        .gap(px(6.0))
        .cursor_pointer()
        .on_click(on_click)
        .child(
            Icon::new(IconName::GitBranch)
                .size(px(14.0))
                .text_color(theme.muted_foreground),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.foreground)
                .child(text),
        )
        .child(
            Icon::new(if is_open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .size(px(14.0))
            .text_color(theme.muted_foreground),
        )
}

fn field_label(label: &'static str, theme: &gpui_kit::component::theme::Theme) -> impl IntoElement {
    h_flex()
        .w(px(64.0))
        .flex_none()
        .h(px(30.0))
        .items_center()
        .justify_end()
        .text_size(px(13.0))
        .text_color(theme.foreground)
        .child(label)
}

/// 渲染 Pull 弹窗（选择远端、远端分支、合并目标，以及变基与自动暂存选项）
pub fn render_pull_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &App,
) -> Option<AnyElement> {
    let state = overlay.read(cx).pull.clone()?;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let remote_text = state.selected_remote().unwrap_or("—").to_string();
    let branch_text = state.selected_remote_branch_label();
    let into_text = state
        .into_branch
        .clone()
        .unwrap_or_else(|| s().pull_detached_head.to_string());
    let can_submit = state.selected_remote().is_some() && state.selected_remote_branch().is_some();

    let icon_bg = if is_dark {
        rgba(0x1E3A8A88)
    } else {
        rgba(0xDBEAFEFF)
    };
    let icon_fg = if is_dark {
        rgb(0x60A5FA)
    } else {
        rgb(0x2563EB)
    };

    let ov_bg = overlay.clone();
    let ov_close = overlay.clone();
    let ov_remote_sel = overlay.clone();
    let ov_branch_sel = overlay.clone();
    let ov_rebase = overlay.clone();
    let ov_autostash = overlay.clone();
    let ov_cancel = overlay.clone();
    let ov_ok = overlay.clone();
    let repo_ok = repo.clone();

    Some(
        div()
            .id("tine-pull-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000077))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                ov_bg.update(cx, |o, cx| o.close_pull(cx));
            })
            .child(
                v_flex()
                    .id("tine-pull-card")
                    .w(px(460.0))
                    .p(px(20.0))
                    .gap(px(14.0))
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        // 顶部：圆形图标 + 标题/副标题 + 右上角关闭按钮
                        h_flex()
                            .w_full()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .w(px(40.0))
                                            .h(px(40.0))
                                            .flex_none()
                                            .rounded(px(99.0))
                                            .bg(icon_bg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(icon_fg)
                                            .child(Icon::new(IconName::ArrowDown).size(px(20.0))),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(16.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.foreground)
                                                    .child(s().toolbar_pull),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(theme.muted_foreground)
                                                    .child(s().pull_subtitle),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new("pull-modal-close")
                                    .ghost()
                                    .small()
                                    .label("×")
                                    .on_click(move |_, _, cx| {
                                        ov_close.update(cx, |o, cx| o.close_pull(cx));
                                    }),
                            ),
                    )
                    .child(
                        // 远端选择行
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap(px(8.0))
                            .child(field_label(s().field_remote, theme))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.0))
                                    .child(selector_box(
                                        "pull-remote-selector",
                                        remote_text,
                                        state.open_dropdown == Some(PullDropdownKind::Remote),
                                        theme,
                                        move |_, _, cx| {
                                            ov_remote_sel.update(cx, |o, cx| {
                                                if let Some(d) = o.pull.as_mut() {
                                                    d.toggle_dropdown(PullDropdownKind::Remote);
                                                }
                                                cx.notify();
                                            });
                                        },
                                    ))
                                    .when(
                                        state.open_dropdown == Some(PullDropdownKind::Remote),
                                        |col| {
                                            let remote_index = state.remote_index;
                                            col.child(
                                                v_flex()
                                                    .id("pull-remote-options")
                                                    .w_full()
                                                    .max_h(px(180.0))
                                                    .overflow_y_scroll()
                                                    .rounded(px(6.0))
                                                    .border_1()
                                                    .border_color(theme.border)
                                                    .bg(theme.background)
                                                    .p(px(4.0))
                                                    .gap(px(2.0))
                                                    .children(state.remotes.iter().enumerate().map(
                                                        |(idx, name)| {
                                                            let selected = idx == remote_index;
                                                            let ov = overlay.clone();
                                                            h_flex()
                                                                .id(("pull-remote-option", idx))
                                                                .w_full()
                                                                .px(px(8.0))
                                                                .py(px(5.0))
                                                                .rounded(px(4.0))
                                                                .items_center()
                                                                .justify_between()
                                                                .text_size(px(12.5))
                                                                .text_color(theme.foreground)
                                                                .cursor_pointer()
                                                                .when(selected, |r| {
                                                                    r.bg(theme.secondary)
                                                                })
                                                                .when(!selected, |r| {
                                                                    r.hover(|h| {
                                                                        h.bg(theme.secondary
                                                                            .opacity(0.6))
                                                                    })
                                                                })
                                                                .on_click(move |_, _, cx| {
                                                                    ov.update(cx, |o, cx| {
                                                                        if let Some(d) =
                                                                            o.pull.as_mut()
                                                                        {
                                                                            d.set_remote_index(idx);
                                                                        }
                                                                        cx.notify();
                                                                    });
                                                                })
                                                                .child(div().child(name.clone()))
                                                                .when(selected, |r| {
                                                                    r.child(
                                                                        div()
                                                                            .text_color(
                                                                                theme.primary,
                                                                            )
                                                                            .child("✓"),
                                                                    )
                                                                })
                                                        },
                                                    )),
                                            )
                                        },
                                    ),
                            ),
                    )
                    .child(
                        // 远端分支选择行
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap(px(8.0))
                            .child(field_label(s().field_branch, theme))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.0))
                                    .child(selector_box(
                                        "pull-branch-selector",
                                        branch_text,
                                        state.open_dropdown == Some(PullDropdownKind::Branch),
                                        theme,
                                        move |_, _, cx| {
                                            ov_branch_sel.update(cx, |o, cx| {
                                                if let Some(d) = o.pull.as_mut() {
                                                    d.toggle_dropdown(PullDropdownKind::Branch);
                                                }
                                                cx.notify();
                                            });
                                        },
                                    ))
                                    .when(
                                        state.open_dropdown == Some(PullDropdownKind::Branch),
                                        |col| {
                                            let branch_index = state.branch_index;
                                            let remote_prefix = state
                                                .selected_remote()
                                                .unwrap_or("origin")
                                                .to_string();
                                            col.child(
                                                v_flex()
                                                    .id("pull-branch-options")
                                                    .w_full()
                                                    .max_h(px(180.0))
                                                    .overflow_y_scroll()
                                                    .rounded(px(6.0))
                                                    .border_1()
                                                    .border_color(theme.border)
                                                    .bg(theme.background)
                                                    .p(px(4.0))
                                                    .gap(px(2.0))
                                                    .children(
                                                        state
                                                            .remote_branches
                                                            .iter()
                                                            .enumerate()
                                                            .map(|(idx, leaf)| {
                                                                let selected = idx == branch_index;
                                                                let ov = overlay.clone();
                                                                let label =
                                                                    format!("{remote_prefix}/{leaf}");
                                                                h_flex()
                                                                    .id(("pull-branch-option", idx))
                                                                    .w_full()
                                                                    .px(px(8.0))
                                                                    .py(px(5.0))
                                                                    .rounded(px(4.0))
                                                                    .items_center()
                                                                    .justify_between()
                                                                    .text_size(px(12.5))
                                                                    .text_color(theme.foreground)
                                                                    .cursor_pointer()
                                                                    .when(selected, |r| {
                                                                        r.bg(theme.secondary)
                                                                    })
                                                                    .when(!selected, |r| {
                                                                        r.hover(|h| {
                                                                            h.bg(theme.secondary
                                                                                .opacity(0.6))
                                                                        })
                                                                    })
                                                                    .on_click(move |_, _, cx| {
                                                                        ov.update(cx, |o, cx| {
                                                                            if let Some(d) =
                                                                                o.pull.as_mut()
                                                                            {
                                                                                d.set_branch_index(
                                                                                    idx,
                                                                                );
                                                                            }
                                                                            cx.notify();
                                                                        });
                                                                    })
                                                                    .child(div().child(label))
                                                                    .when(selected, |r| {
                                                                        r.child(
                                                                            div()
                                                                                .text_color(
                                                                                    theme.primary,
                                                                                )
                                                                                .child("✓"),
                                                                        )
                                                                    })
                                                            }),
                                                    ),
                                            )
                                        },
                                    ),
                            ),
                    )
                    .child(
                        // 合并目标本地分支（只读展示）
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(px(8.0))
                            .child(field_label(s().field_merge_into, theme))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(28.0))
                                    .px(px(4.0))
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        Icon::new(IconName::GitBranch)
                                            .size(px(14.0))
                                            .text_color(theme.muted_foreground),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.foreground)
                                            .child(into_text),
                                    ),
                            ),
                    )
                    .child(
                        // 勾选选项：变基代替合并 / 暂存并重新应用本地更改
                        v_flex()
                            .w_full()
                            .pl(px(72.0))
                            .gap(px(8.0))
                            .child(
                                Checkbox::new("pull-rebase")
                                    .small()
                                    .checked(state.rebase)
                                    .label(s().pull_rebase_instead)
                                    .on_click(move |checked, _, cx| {
                                        ov_rebase.update(cx, |o, cx| {
                                            if let Some(d) = o.pull.as_mut() {
                                                d.rebase = *checked;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                Checkbox::new("pull-autostash")
                                    .small()
                                    .checked(state.autostash)
                                    .label(s().pull_autostash)
                                    .on_click(move |checked, _, cx| {
                                        ov_autostash.update(cx, |o, cx| {
                                            if let Some(d) = o.pull.as_mut() {
                                                d.autostash = *checked;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .child(
                        // 底部操作按钮
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("pull-cancel")
                                    .ghost()
                                    .small()
                                    .label(s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        ov_cancel.update(cx, |o, cx| o.close_pull(cx));
                                    }),
                            )
                            .child(
                                Button::new("pull-confirm")
                                    .primary()
                                    .small()
                                    .label(s().toolbar_pull)
                                    .disabled(!can_submit)
                                    .on_click(move |_, _, cx| {
                                        submit_pull_dialog(&ov_ok, &repo_ok, cx);
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::PullDialogState;
    use crate::git::types::BranchInfo;

    fn branch(name: &str, is_head: bool, is_remote: bool, upstream: Option<&str>) -> BranchInfo {
        BranchInfo {
            name: name.to_string(),
            is_head,
            is_remote,
            target_oid: "abc123".to_string(),
            ahead: 0,
            behind: 0,
            upstream: upstream.map(str::to_string),
            tip_time: None,
            tip_summary: None,
        }
    }

    fn sample_branches() -> Vec<BranchInfo> {
        vec![
            branch("master", true, false, Some("origin/master")),
            branch("origin/master", false, true, None),
            branch("origin/dev", false, true, None),
            branch("upstream/main", false, true, None),
            branch("upstream/master", false, true, None),
        ]
    }

    #[test]
    fn test_pull_dialog_defaults_to_head_upstream() {
        let state = PullDialogState::new(
            sample_branches(),
            vec!["origin".into(), "upstream".into()],
            None,
            None,
        );
        assert_eq!(state.selected_remote(), Some("origin"));
        assert_eq!(state.selected_remote_branch(), Some("master"));
        assert_eq!(state.selected_remote_branch_label(), "origin/master");
        assert_eq!(state.into_branch.as_deref(), Some("master"));
        assert!(!state.rebase);
        assert!(!state.autostash);
    }

    #[test]
    fn test_pull_dialog_switching_remote_rebuilds_branch_list() {
        let mut state = PullDialogState::new(
            sample_branches(),
            vec!["origin".into(), "upstream".into()],
            None,
            None,
        );
        let upstream_idx = state.remotes.iter().position(|r| r == "upstream").unwrap();
        state.set_remote_index(upstream_idx);

        assert_eq!(state.selected_remote(), Some("upstream"));
        assert_eq!(state.remote_branches, vec!["main", "master"]);
        // 优先匹配当前本地分支名 master
        assert_eq!(state.selected_remote_branch(), Some("master"));
        assert_eq!(state.selected_remote_branch_label(), "upstream/master");
    }

    #[test]
    fn test_pull_dialog_preferred_remote_and_branch() {
        let state = PullDialogState::new(
            sample_branches(),
            vec!["origin".into(), "upstream".into()],
            Some("upstream".into()),
            Some("main".into()),
        );
        assert_eq!(state.selected_remote(), Some("upstream"));
        assert_eq!(state.selected_remote_branch(), Some("main"));
        assert_eq!(state.selected_remote_branch_label(), "upstream/main");
    }
}
