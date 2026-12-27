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

/// Fetch 弹窗状态（选择远端或抓取所有远端）
#[derive(Clone, Debug)]
pub struct FetchDialogState {
    pub remotes: Vec<String>,
    pub remote_index: usize,
    pub fetch_all: bool,
    pub open_dropdown: bool,
}

impl FetchDialogState {
    pub fn new(
        repo_branches: Vec<BranchInfo>,
        configured_remotes: Vec<String>,
        preferred_remote: Option<String>,
    ) -> Self {
        let head_upstream_remote = repo_branches
            .iter()
            .find(|b| !b.is_remote && b.is_head)
            .and_then(|b| b.upstream.as_deref())
            .and_then(|u| u.split_once('/').map(|(r, _)| r.to_string()));

        let mut remotes = configured_remotes;
        for b in repo_branches.iter().filter(|b| b.is_remote) {
            if let Some((remote, _)) = b.name.split_once('/')
                && !remotes.iter().any(|r| r == remote)
            {
                remotes.push(remote.to_string());
            }
        }
        if let Some(ref up_remote) = head_upstream_remote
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
                head_upstream_remote
                    .as_deref()
                    .and_then(|ur| remotes.iter().position(|r| r == ur))
            })
            .or_else(|| remotes.iter().position(|r| r == "origin"))
            .unwrap_or(0);

        Self {
            remotes,
            remote_index,
            fetch_all: false,
            open_dropdown: false,
        }
    }

    pub fn selected_remote(&self) -> Option<&str> {
        self.remotes.get(self.remote_index).map(String::as_str)
    }

    pub fn set_remote_index(&mut self, index: usize) {
        if index < self.remotes.len() {
            self.remote_index = index;
        }
        self.open_dropdown = false;
    }

    pub fn set_fetch_all(&mut self, fetch_all: bool) {
        self.fetch_all = fetch_all;
        if fetch_all {
            self.open_dropdown = false;
        }
    }

    pub fn toggle_dropdown(&mut self) {
        if !self.fetch_all {
            self.open_dropdown = !self.open_dropdown;
        }
    }
}

/// 提交当前 Fetch 弹窗（执行后台 git fetch 并关闭弹窗）
pub fn submit_fetch_dialog(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &mut App,
) {
    let Some(state) = overlay.read(cx).fetch.clone() else {
        return;
    };
    let remote = state.selected_remote().map(ToOwned::to_owned);
    if !state.fetch_all && remote.is_none() {
        return;
    }

    overlay.update(cx, |o, cx| o.close_fetch(cx));
    repo.update(cx, |r, cx| {
        r.run_fetch_with_options(remote, state.fetch_all, cx);
    });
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

/// 渲染 Fetch 弹窗（选择远端仓库或勾选抓取所有远端）
pub fn render_fetch_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    repo: &Entity<RepoState>,
    cx: &App,
) -> Option<AnyElement> {
    let state = overlay.read(cx).fetch.clone()?;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let remote_text = state.selected_remote().unwrap_or("—").to_string();
    let can_submit = state.fetch_all || state.selected_remote().is_some();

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
    let ov_fetch_all = overlay.clone();
    let ov_cancel = overlay.clone();
    let ov_ok = overlay.clone();
    let repo_ok = repo.clone();

    Some(
        div()
            .id("tine-fetch-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000077))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                ov_bg.update(cx, |o, cx| o.close_fetch(cx));
            })
            .child(
                v_flex()
                    .id("tine-fetch-card")
                    .w(px(450.0))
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
                                            .child(Icon::new(IconName::Download).size(px(20.0))),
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
                                                    .child(s().toolbar_fetch),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(theme.muted_foreground)
                                                    .child(s().fetch_subtitle),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new("fetch-modal-close")
                                    .ghost()
                                    .small()
                                    .label("×")
                                    .on_click(move |_, _, cx| {
                                        ov_close.update(cx, |o, cx| o.close_fetch(cx));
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
                                    .child(
                                        h_flex()
                                            .id("fetch-remote-selector")
                                            .w_full()
                                            .h(px(30.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .border_1()
                                            .border_color(if state.open_dropdown {
                                                theme.primary
                                            } else {
                                                theme.input
                                            })
                                            .bg(theme.background)
                                            .items_center()
                                            .gap(px(6.0))
                                            .when(state.fetch_all, |el| el.opacity(0.5))
                                            .when(!state.fetch_all, |el| {
                                                el.cursor_pointer().on_click(move |_, _, cx| {
                                                    ov_remote_sel.update(cx, |o, cx| {
                                                        if let Some(d) = o.fetch.as_mut() {
                                                            d.toggle_dropdown();
                                                        }
                                                        cx.notify();
                                                    });
                                                })
                                            })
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
                                                    .child(remote_text),
                                            )
                                            .child(
                                                Icon::new(if state.open_dropdown {
                                                    IconName::ChevronUp
                                                } else {
                                                    IconName::ChevronDown
                                                })
                                                .size(px(14.0))
                                                .text_color(theme.muted_foreground),
                                            ),
                                    )
                                    .when(state.open_dropdown && !state.fetch_all, |col| {
                                        let remote_index = state.remote_index;
                                        col.child(
                                            v_flex()
                                                .id("fetch-remote-options")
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
                                                            .id(("fetch-remote-option", idx))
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
                                                                        o.fetch.as_mut()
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
                                                                        .text_color(theme.primary)
                                                                        .child("✓"),
                                                                )
                                                            })
                                                    },
                                                )),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        // 勾选框：抓取所有远端
                        v_flex().w_full().pl(px(72.0)).gap(px(8.0)).child(
                            Checkbox::new("fetch-all-remotes")
                                .small()
                                .checked(state.fetch_all)
                                .label(s().fetch_all_remotes)
                                .on_click(move |checked, _, cx| {
                                    ov_fetch_all.update(cx, |o, cx| {
                                        if let Some(d) = o.fetch.as_mut() {
                                            d.set_fetch_all(*checked);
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
                                Button::new("fetch-cancel")
                                    .ghost()
                                    .small()
                                    .label(s().common_cancel)
                                    .on_click(move |_, _, cx| {
                                        ov_cancel.update(cx, |o, cx| o.close_fetch(cx));
                                    }),
                            )
                            .child(
                                Button::new("fetch-confirm")
                                    .primary()
                                    .small()
                                    .label(s().toolbar_fetch)
                                    .disabled(!can_submit)
                                    .on_click(move |_, _, cx| {
                                        submit_fetch_dialog(&ov_ok, &repo_ok, cx);
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::FetchDialogState;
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

    #[test]
    fn test_fetch_dialog_defaults_to_head_upstream_remote() {
        let state = FetchDialogState::new(
            vec![
                branch("main", true, false, Some("upstream/main")),
                branch("origin/main", false, true, None),
                branch("upstream/main", false, true, None),
            ],
            vec!["origin".into(), "upstream".into()],
            None,
        );
        assert_eq!(state.selected_remote(), Some("upstream"));
        assert!(!state.fetch_all);
        assert_eq!(state.remotes[0], "origin");
    }

    #[test]
    fn test_fetch_dialog_falls_back_to_origin_and_disables_dropdown_on_fetch_all() {
        let mut state = FetchDialogState::new(Vec::new(), Vec::new(), None);
        assert_eq!(state.selected_remote(), Some("origin"));
        state.toggle_dropdown();
        assert!(state.open_dropdown);

        state.set_fetch_all(true);
        assert!(state.fetch_all);
        assert!(!state.open_dropdown);

        state.toggle_dropdown();
        assert!(!state.open_dropdown);
    }
}
