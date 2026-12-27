use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::ui::context_menu::UiOverlayState;

const SHORTCUT_GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "导航与视图",
        &[
            ("Ctrl + 1 / 2 / 3", "切换「全部提交 / 本地更改 / 储藏」视图"),
            ("Ctrl + F", "聚焦提交历史搜索框"),
            ("Enter / Shift + Enter（Diff 查找框）", "在 Diff 查找命中项间跳转下一处 / 上一处"),
            ("↑ / ↓", "在提交历史或本地更改中上下切换条目"),
            ("PageUp / PageDown", "在提交历史或本地更改中快速翻页切换"),
            (
                "Home / End / Ctrl+Home / End",
                "跳转到提交历史或本地更改列表首条 / 末条",
            ),
            ("Space", "在本地更改视图快捷暂存 / 取消暂存当前文件"),
            ("Ctrl + Tab / Shift+Tab", "切换下一个 / 上一个仓库标签页"),
            ("Ctrl + O", "打开本地 Git 仓库"),
            ("Ctrl + W", "关闭当前仓库标签页"),
            ("Ctrl + Shift + T", "重新打开最近关闭的仓库标签页"),
        ],
    ),
    (
        "Git 高频操作",
        &[
            ("F5 / Ctrl + R", "刷新当前仓库状态"),
            ("Ctrl + Shift + F", "打开抓取 (Fetch) 弹窗"),
            ("Ctrl + Shift + L", "打开拉取 (Pull) 弹窗"),
            ("Ctrl + Shift + P", "打开推送 (Push) 弹窗"),
            ("Ctrl + Shift + S", "打开储藏 (Stash) 弹窗"),
            ("Ctrl + B", "快速切换分支（模糊搜索检出）"),
            ("Ctrl + Shift + B", "新建分支"),
            ("Ctrl + Shift + G", "新建标签"),
            ("Ctrl + Enter", "在提交输入框中快速提交"),
        ],
    ),
    (
        "通用",
        &[
            ("Ctrl + K / Ctrl + P", "打开命令面板（快速执行命令、切换视图与仓库）"),
            ("Ctrl + ,", "打开或关闭偏好设置弹窗"),
            ("F1 / Ctrl + /", "打开或关闭本快捷键速查（支持搜索过滤）"),
            ("Esc", "关闭当前弹窗/菜单、清除行选区或退出检查器"),
        ],
    ),
];

/// 将文本归一化为小写且去除所有空白字符，便于支持 `ctrl+k` / `Ctrl + K` 等无空格匹配
fn normalize_shortcut_text(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// 按关键词过滤快捷键分组（支持按分组名、快捷键按键与中文说明不区分大小写且忽略空格匹配）
fn filter_shortcut_groups(query: &str) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let q = normalize_shortcut_text(query);
    SHORTCUT_GROUPS
        .iter()
        .filter_map(|(group_title, items)| {
            if q.is_empty() || normalize_shortcut_text(group_title).contains(&q) {
                return Some((*group_title, items.to_vec()));
            }
            let matched: Vec<(&'static str, &'static str)> = items
                .iter()
                .copied()
                .filter(|(keys, desc)| {
                    normalize_shortcut_text(keys).contains(&q)
                        || normalize_shortcut_text(desc).contains(&q)
                })
                .collect();
            if matched.is_empty() {
                None
            } else {
                Some((*group_title, matched))
            }
        })
        .collect()
}

/// 渲染快捷键速查弹窗（顶部支持实时搜索过滤，高度随窗口视口自适应并支持内部滚动）
pub fn render_shortcuts_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    search_input: &Entity<InputState>,
    viewport: Size<Pixels>,
    cx: &App,
) -> Option<AnyElement> {
    let ov = overlay.read(cx);
    if !ov.show_shortcuts {
        return None;
    }
    let query = ov.shortcuts_query.clone();
    let filtered_groups = filter_shortcut_groups(&query);
    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let kbd_bg = if is_dark {
        rgba(0x1E293BFF)
    } else {
        rgba(0xF1F5F9FF)
    };
    let vp_w: f32 = viewport.width.into();
    let vp_h: f32 = viewport.height.into();
    let card_w = (vp_w - 48.0).clamp(360.0, 540.0);
    let card_max_h = (vp_h - 64.0).clamp(260.0, 560.0);
    let list_max_h = (card_max_h - 104.0).max(140.0);
    let ov_backdrop = overlay.clone();
    let ov_close = overlay.clone();

    Some(
        div()
            .id("tine-shortcuts-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                ov_backdrop.update(cx, |o, cx| o.close_shortcuts(cx));
            })
            .child(
                v_flex()
                    .id("tine-shortcuts-card")
                    .w(px(card_w))
                    .max_h(px(card_max_h))
                    .p(px(16.0))
                    .gap(px(10.0))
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
                            .flex_none()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child("快捷键速查"),
                            )
                            .child(
                                Button::new("shortcuts-close-btn")
                                    .ghost()
                                    .xsmall()
                                    .label("关闭 (Esc)")
                                    .on_click(move |_, _, cx| {
                                        ov_close.update(cx, |o, cx| o.close_shortcuts(cx));
                                    }),
                            ),
                    )
                    .child(div().flex_none().w_full().child(Input::new(search_input).small()))
                    .child(
                        v_flex()
                            .id("tine-shortcuts-list")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .max_h(px(list_max_h))
                            .pr(px(4.0))
                            .gap(px(10.0))
                            .overflow_y_scrollbar()
                            .child(if filtered_groups.is_empty() {
                                div()
                                    .w_full()
                                    .py(px(28.0))
                                    .text_center()
                                    .text_size(px(12.5))
                                    .text_color(theme.muted_foreground)
                                    .child("未找到匹配的快捷键")
                                    .into_any_element()
                            } else {
                                v_flex()
                                    .w_full()
                                    .gap(px(14.0))
                                    .children(filtered_groups.into_iter().map(
                                        |(group_title, items)| {
                                            v_flex()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.muted_foreground)
                                                        .child(group_title),
                                                )
                                                .children(items.into_iter().map(|(keys, desc)| {
                                                    h_flex()
                                                        .w_full()
                                                        .py(px(3.0))
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(12.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(12.5))
                                                                .text_color(theme.foreground)
                                                                .child(desc),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_none()
                                                                .px(px(7.0))
                                                                .py(px(2.0))
                                                                .rounded(px(4.0))
                                                                .bg(kbd_bg)
                                                                .border_1()
                                                                .border_color(theme.border)
                                                                .font_family(
                                                                    theme.mono_font_family.clone(),
                                                                )
                                                                .text_size(px(11.5))
                                                                .text_color(theme.foreground)
                                                                .child(keys),
                                                        )
                                                }))
                                        },
                                    ))
                                    .into_any_element()
                            }),
                    ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{SHORTCUT_GROUPS, filter_shortcut_groups};

    #[test]
    fn test_filter_shortcut_groups_matches_keys_and_desc() {
        let all = filter_shortcut_groups("");
        assert_eq!(all.len(), SHORTCUT_GROUPS.len());

        let page_hits = filter_shortcut_groups("  PAGEUP  ");
        assert_eq!(page_hits.len(), 1);
        assert!(page_hits[0].1.iter().any(|(k, _)| k.contains("PageUp")));

        // 无空格快捷键查询应能命中带空格的 "Ctrl + K" / "Ctrl + /" / "Ctrl + Shift + B"
        let ctrl_k = filter_shortcut_groups("ctrl+k");
        assert_eq!(ctrl_k.len(), 1);
        assert!(ctrl_k[0].1.iter().any(|(k, _)| k.contains("Ctrl + K")));

        let ctrl_slash = filter_shortcut_groups("ctrl+/");
        assert_eq!(ctrl_slash.len(), 1);
        assert!(ctrl_slash[0].1.iter().any(|(k, _)| k.contains("Ctrl + /")));

        let ctrl_shift_b = filter_shortcut_groups("ctrl+shift+b");
        assert_eq!(ctrl_shift_b.len(), 1);
        assert!(ctrl_shift_b[0].1.iter().any(|(k, _)| *k == "Ctrl + Shift + B"));

        // 分组名命中返回整组
        let nav_group = filter_shortcut_groups("导航");
        assert_eq!(nav_group.len(), 1);
        assert_eq!(nav_group[0].0, "导航与视图");
        assert_eq!(nav_group[0].1.len(), SHORTCUT_GROUPS[0].1.len());

        let zh_hits = filter_shortcut_groups("暂存");
        assert_eq!(zh_hits.len(), 1);
        assert!(zh_hits[0].1.iter().any(|(k, _)| *k == "Space"));

        assert!(filter_shortcut_groups("不存在的按键XYZ").is_empty());
    }
}
