use std::collections::BTreeSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::types::BranchInfo;
use crate::i18n::{Strings, fmt1, s};
use crate::state::repo_state::RepoState;
use crate::ui::context_menu::UiOverlayState;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushTarget {
    pub remote: String,
    pub branch: String,
    pub exists: bool,
}

impl PushTarget {
    pub fn label(&self, t: &Strings) -> String {
        let base = format!("{}/{}", self.remote, self.branch);
        if self.exists {
            base
        } else {
            fmt1(t.push_new_target_fmt, &base)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushDropdownKind {
    Branch,
    Target,
}

#[derive(Clone, Debug)]
pub struct PushDialogState {
    pub repo_branches: Vec<BranchInfo>,
    pub configured_remotes: Vec<String>,
    pub branch: String,
    pub targets: Vec<PushTarget>,
    pub target_index: usize,
    pub create_tracking: bool,
    pub push_all_tags: bool,
    pub force_push: bool,
    pub open_dropdown: Option<PushDropdownKind>,
}

impl PushDialogState {
    pub fn new(
        repo_branches: Vec<BranchInfo>,
        configured_remotes: Vec<String>,
        initial_branch: Option<String>,
        preferred_remote: Option<String>,
    ) -> Self {
        let mut state = Self {
            repo_branches,
            configured_remotes,
            branch: String::new(),
            targets: Vec::new(),
            target_index: 0,
            create_tracking: false,
            push_all_tags: false,
            force_push: false,
            open_dropdown: None,
        };

        let locals = state.local_branch_names();
        let default_branch = initial_branch
            .filter(|b| locals.contains(b))
            .or_else(|| {
                state
                    .repo_branches
                    .iter()
                    .find(|b| !b.is_remote && b.is_head)
                    .map(|b| b.name.clone())
            })
            .or_else(|| locals.first().cloned())
            .unwrap_or_default();

        state.branch = default_branch;
        state.rebuild_targets(preferred_remote.as_deref());
        state
    }

    pub fn local_branch_names(&self) -> Vec<String> {
        self.repo_branches
            .iter()
            .filter(|b| !b.is_remote)
            .map(|b| b.name.clone())
            .collect()
    }

    pub fn selected_target(&self) -> Option<&PushTarget> {
        self.targets.get(self.target_index)
    }

    pub fn set_branch(&mut self, branch: String) {
        if self.branch != branch {
            self.branch = branch;
            self.rebuild_targets(None);
        }
        self.open_dropdown = None;
    }

    pub fn set_target_index(&mut self, index: usize) {
        if index < self.targets.len() {
            self.target_index = index;
            self.refresh_tracking_for_target();
        }
        self.open_dropdown = None;
    }

    pub fn toggle_dropdown(&mut self, kind: PushDropdownKind) {
        self.open_dropdown = if self.open_dropdown == Some(kind) {
            None
        } else {
            Some(kind)
        };
    }

    fn current_upstream(&self) -> Option<String> {
        self.repo_branches
            .iter()
            .find(|b| !b.is_remote && b.name == self.branch)
            .and_then(|b| b.upstream.clone())
    }

    fn refresh_tracking_for_target(&mut self) {
        self.create_tracking = match self.selected_target() {
            Some(target) => {
                let target_ref = format!("{}/{}", target.remote, target.branch);
                self.current_upstream().as_deref() != Some(target_ref.as_str())
            }
            None => false,
        };
    }

    fn rebuild_targets(&mut self, preferred_remote: Option<&str>) {
        let upstream_ref = self.current_upstream();
        let mut remotes: Vec<String> = self.configured_remotes.clone();
        for b in self.repo_branches.iter().filter(|b| b.is_remote) {
            if let Some((remote, _)) = b.name.split_once('/') {
                if !remotes.iter().any(|r| r == remote) {
                    remotes.push(remote.to_string());
                }
            }
        }
        if let Some(up) = upstream_ref.as_deref() {
            if let Some((remote, _)) = up.split_once('/') {
                if !remotes.iter().any(|r| r == remote) {
                    remotes.push(remote.to_string());
                }
            }
        }
        if remotes.is_empty() {
            remotes.push("origin".to_string());
        }
        remotes.sort_by(|a, b| {
            (b == "origin")
                .cmp(&(a == "origin"))
                .then_with(|| a.cmp(b))
        });

        let mut targets = Vec::new();
        for remote in remotes {
            let mut branch_names: BTreeSet<String> = BTreeSet::new();
            let prefix = format!("{remote}/");
            for b in self
                .repo_branches
                .iter()
                .filter(|b| b.is_remote && b.name.starts_with(&prefix))
            {
                let leaf = &b.name[prefix.len()..];
                if !leaf.is_empty() && leaf != "HEAD" {
                    branch_names.insert(leaf.to_string());
                }
            }
            if !self.branch.is_empty() {
                branch_names.insert(self.branch.clone());
            }
            if let Some(up) = upstream_ref.as_deref() {
                if let Some((up_remote, up_branch)) = up.split_once('/') {
                    if up_remote == remote && !up_branch.is_empty() {
                        branch_names.insert(up_branch.to_string());
                    }
                }
            }

            for branch_name in branch_names {
                let full_ref = format!("{remote}/{branch_name}");
                let exists = self
                    .repo_branches
                    .iter()
                    .any(|b| b.is_remote && b.name == full_ref);
                targets.push(PushTarget {
                    remote: remote.clone(),
                    branch: branch_name,
                    exists,
                });
            }
        }
        self.targets = targets;

        let find_matching = |remote: &str, branch: &str| {
            self.targets
                .iter()
                .position(|t| t.remote == remote && t.branch == branch)
        };
        self.target_index = if let Some(pr) = preferred_remote {
            find_matching(pr, &self.branch)
                .or_else(|| self.targets.iter().position(|t| t.remote == pr))
                .unwrap_or(0)
        } else if let Some((r, b)) = upstream_ref.as_deref().and_then(|u| u.split_once('/')) {
            find_matching(r, b).unwrap_or(0)
        } else {
            find_matching("origin", &self.branch).unwrap_or(0)
        };

        self.refresh_tracking_for_target();
    }
}

/// 提交当前 Push 弹窗（执行后台 git push 并关闭弹窗）
pub fn submit_push_dialog(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &mut App,
) {
    let Some(state) = overlay.read(cx).push.clone() else {
        return;
    };
    if state.branch.is_empty() {
        return;
    }
    let Some(target) = state.selected_target().cloned() else {
        return;
    };

    overlay.update(cx, |o, cx| o.close_push(cx));
    repo.update(cx, |r, cx| {
        r.run_push_with_options(
            state.branch,
            target.remote,
            target.branch,
            state.create_tracking,
            state.push_all_tags,
            state.force_push,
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
        .w(px(68.0))
        .flex_none()
        .h(px(30.0))
        .items_center()
        .text_size(px(13.0))
        .text_color(theme.foreground)
        .child(label)
}

/// 渲染 Push 弹窗（选择本地分支、远端目标分支、跟踪引用/标签/强制推送选项）
pub fn render_push_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &App,
) -> Option<AnyElement> {
    let state = overlay.read(cx).push.clone()?;
    let theme = cx.theme();

    let local_names = state.local_branch_names();
    let branch_text = if state.branch.is_empty() {
        s().push_no_local_branches.to_string()
    } else {
        state.branch.clone()
    };
    let target_text = state
        .selected_target()
        .map(|t| t.label(s()))
        .unwrap_or_else(|| "—".to_string());
    let can_submit = !state.branch.is_empty() && state.selected_target().is_some();

    let ov_bg = overlay.clone();
    let ov_close = overlay.clone();
    let ov_branch_sel = overlay.clone();
    let ov_target_sel = overlay.clone();
    let ov_tracking = overlay.clone();
    let ov_tags = overlay.clone();
    let ov_force = overlay.clone();
    let ov_cancel = overlay.clone();
    let ov_ok = overlay.clone();
    let repo_ok = repo.clone();

    Some(
        div()
            .id("tine-push-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000077))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                ov_bg.update(cx, |o, cx| o.close_push(cx));
            })
            .child(
                v_flex()
                    .id("tine-push-card")
                    .w(px(440.0))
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
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(s().toolbar_push),
                            )
                            .child(
                                Button::new("push-modal-close")
                                    .ghost()
                                    .small()
                                    .label("×")
                                    .on_click(move |_, _, cx| {
                                        ov_close.update(cx, |o, cx| o.close_push(cx));
                                    }),
                            ),
                    )
                    .child(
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
                                        "push-branch-selector",
                                        branch_text,
                                        state.open_dropdown == Some(PushDropdownKind::Branch),
                                        theme,
                                        move |_, _, cx| {
                                            ov_branch_sel.update(cx, |o, cx| {
                                                if let Some(d) = o.push.as_mut() {
                                                    d.toggle_dropdown(PushDropdownKind::Branch);
                                                }
                                                cx.notify();
                                            });
                                        },
                                    ))
                                    .when(
                                        state.open_dropdown == Some(PushDropdownKind::Branch),
                                        |col| {
                                            let selected_branch = state.branch.clone();
                                            col.child(
                                                v_flex()
                                                    .id("push-branch-options")
                                                    .w_full()
                                                    .max_h(px(180.0))
                                                    .overflow_y_scroll()
                                                    .rounded(px(6.0))
                                                    .border_1()
                                                    .border_color(theme.border)
                                                    .bg(theme.background)
                                                    .p(px(4.0))
                                                    .gap(px(2.0))
                                                    .children(local_names.iter().enumerate().map(
                                                        |(idx, name)| {
                                                            let selected = *name == selected_branch;
                                                            let ov = overlay.clone();
                                                            let value = name.clone();
                                                            h_flex()
                                                                .id(("push-branch-option", idx))
                                                                .w_full()
                                                                .px(px(8.0))
                                                                .py(px(5.0))
                                                                .rounded(px(4.0))
                                                                .items_center()
                                                                .justify_between()
                                                                .text_size(px(12.5))
                                                                .text_color(theme.foreground)
                                                                .cursor_pointer()
                                                                .when(selected, |r| r.bg(theme.secondary))
                                                                .when(!selected, |r| {
                                                                    r.hover(|h| {
                                                                        h.bg(theme.secondary.opacity(0.6))
                                                                    })
                                                                })
                                                                .on_click(move |_, _, cx| {
                                                                    ov.update(cx, |o, cx| {
                                                                        if let Some(d) = o.push.as_mut() {
                                                                            d.set_branch(value.clone());
                                                                        }
                                                                        cx.notify();
                                                                    });
                                                                })
                                                                .child(div().child(name.clone()))
                                                                .when(selected, |r| {
                                                                    r.child(
                                                                        div()
                                                                            .text_color(theme.primary)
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
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap(px(8.0))
                            .child(field_label(s().field_push_to, theme))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.0))
                                    .child(selector_box(
                                        "push-target-selector",
                                        target_text,
                                        state.open_dropdown == Some(PushDropdownKind::Target),
                                        theme,
                                        move |_, _, cx| {
                                            ov_target_sel.update(cx, |o, cx| {
                                                if let Some(d) = o.push.as_mut() {
                                                    d.toggle_dropdown(PushDropdownKind::Target);
                                                }
                                                cx.notify();
                                            });
                                        },
                                    ))
                                    .when(
                                        state.open_dropdown == Some(PushDropdownKind::Target),
                                        |col| {
                                            let target_index = state.target_index;
                                            col.child(
                                                v_flex()
                                                    .id("push-target-options")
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
                                                        state.targets.iter().enumerate().map(
                                                            |(idx, target)| {
                                                                let selected = idx == target_index;
                                                                let ov = overlay.clone();
                                                                h_flex()
                                                                    .id(("push-target-option", idx))
                                                                    .w_full()
                                                                    .px(px(8.0))
                                                                    .py(px(5.0))
                                                                    .rounded(px(4.0))
                                                                    .items_center()
                                                                    .justify_between()
                                                                    .text_size(px(12.5))
                                                                    .text_color(theme.foreground)
                                                                    .cursor_pointer()
                                                                    .when(selected, |r| r.bg(theme.secondary))
                                                                    .when(!selected, |r| {
                                                                        r.hover(|h| {
                                                                            h.bg(theme.secondary.opacity(0.6))
                                                                        })
                                                                    })
                                                                    .on_click(move |_, _, cx| {
                                                                        ov.update(cx, |o, cx| {
                                                                            if let Some(d) = o.push.as_mut() {
                                                                                d.set_target_index(idx);
                                                                            }
                                                                            cx.notify();
                                                                        });
                                                                    })
                                                                    .child(div().child(target.label(s())))
                                                                    .when(selected, |r| {
                                                                        r.child(
                                                                            div()
                                                                                .text_color(theme.primary)
                                                                                .child("✓"),
                                                                        )
                                                                    })
                                                            },
                                                        ),
                                                    ),
                                            )
                                        },
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .pl(px(76.0))
                            .gap(px(8.0))
                            .child(
                                Checkbox::new("push-create-tracking")
                                    .small()
                                    .checked(state.create_tracking)
                                    .label(s().push_set_upstream)
                                    .on_click(move |checked, _, cx| {
                                        ov_tracking.update(cx, |o, cx| {
                                            if let Some(d) = o.push.as_mut() {
                                                d.create_tracking = *checked;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                Checkbox::new("push-all-tags")
                                    .small()
                                    .checked(state.push_all_tags)
                                    .label(s().push_all_tags)
                                    .on_click(move |checked, _, cx| {
                                        ov_tags.update(cx, |o, cx| {
                                            if let Some(d) = o.push.as_mut() {
                                                d.push_all_tags = *checked;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                Checkbox::new("push-force")
                                    .small()
                                    .checked(state.force_push)
                                    .label(s().push_force)
                                    .on_click(move |checked, _, cx| {
                                        ov_force.update(cx, |o, cx| {
                                            if let Some(d) = o.push.as_mut() {
                                                d.force_push = *checked;
                                            }
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("push-cancel")
                                    .ghost()
                                    .small()
                                    .label(s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        ov_cancel.update(cx, |o, cx| o.close_push(cx));
                                    }),
                            )
                            .child(
                                Button::new("push-confirm")
                                    .primary()
                                    .small()
                                    .label(s().toolbar_push)
                                    .disabled(!can_submit)
                                    .on_click(move |_, _, cx| {
                                        submit_push_dialog(&ov_ok, &repo_ok, cx);
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::PushDialogState;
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
            branch("feature", false, false, None),
            branch("origin/master", false, true, None),
            branch("origin/dev", false, true, None),
            branch("upstream/master", false, true, None),
        ]
    }

    #[test]
    fn test_push_dialog_defaults_to_head_upstream_target() {
        let state = PushDialogState::new(
            sample_branches(),
            vec!["origin".into(), "upstream".into()],
            None,
            None,
        );
        assert_eq!(state.branch, "master");
        let target = state.selected_target().unwrap();
        assert_eq!((target.remote.as_str(), target.branch.as_str()), ("origin", "master"));
        assert!(target.exists);
        assert_eq!(target.label(crate::i18n::Language::ZhCn.strings()), "origin/master");
        assert!(!state.create_tracking);
    }

    #[test]
    fn test_push_dialog_untracked_branch_targets_new_remote_branch_with_tracking() {
        let mut state = PushDialogState::new(
            sample_branches(),
            vec!["origin".into(), "upstream".into()],
            None,
            None,
        );
        state.set_branch("feature".to_string());

        assert_eq!(state.branch, "feature");
        let origin_new = state
            .targets
            .iter()
            .find(|t| t.remote == "origin" && t.branch == "feature")
            .unwrap();
        assert!(!origin_new.exists);
        assert!(state.targets.iter().any(|t| t.remote == "upstream" && t.branch == "feature"));

        let target = state.selected_target().unwrap();
        assert_eq!((target.remote.as_str(), target.branch.as_str()), ("origin", "feature"));
        assert_eq!(
            target.label(crate::i18n::Language::ZhCn.strings()),
            "origin/feature (新建)"
        );
        assert_eq!(
            target.label(crate::i18n::Language::EnUs.strings()),
            "origin/feature (new)"
        );
        assert!(state.create_tracking);
    }

    #[test]
    fn test_push_dialog_preferred_remote_and_target_switch_updates_tracking() {
        let mut state = PushDialogState::new(
            sample_branches(),
            vec!["origin".into(), "upstream".into()],
            Some("feature".to_string()),
            Some("upstream".to_string()),
        );
        assert_eq!(state.branch, "feature");
        assert_eq!(state.selected_target().unwrap().remote, "upstream");
        assert!(state.create_tracking);

        state.set_branch("master".to_string());
        let dev_idx = state
            .targets
            .iter()
            .position(|t| t.remote == "origin" && t.branch == "dev")
            .unwrap();
        state.set_target_index(dev_idx);
        assert!(state.create_tracking);

        let master_idx = state
            .targets
            .iter()
            .position(|t| t.remote == "origin" && t.branch == "master")
            .unwrap();
        state.set_target_index(master_idx);
        assert!(!state.create_tracking);
    }

    #[test]
    fn test_push_dialog_without_remote_refs_falls_back_to_origin() {
        let state = PushDialogState::new(
            vec![branch("main", true, false, None)],
            Vec::new(),
            None,
            None,
        );
        let target = state.selected_target().unwrap();
        assert_eq!((target.remote.as_str(), target.branch.as_str()), ("origin", "main"));
        assert!(state.create_tracking);
    }

    #[test]
    fn test_push_dialog_includes_configured_remote_without_remote_refs() {
        let state = PushDialogState::new(
            sample_branches(),
            vec!["origin".into(), "upstream".into(), "mirror".into()],
            None,
            None,
        );
        assert!(
            state
                .targets
                .iter()
                .any(|t| t.remote == "mirror" && t.branch == "master" && !t.exists)
        );
    }
}
