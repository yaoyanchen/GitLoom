use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::ui::context_menu::UiOverlayState;

const SHORTCUT_GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "导航与视图",
        &[
            ("Ctrl + 1 / 2 / 3", "切换「全部提交 / 本地更改 / 储藏」视图"),
            ("Ctrl + F", "聚焦提交历史搜索框"),
            ("↑ / ↓", "在提交历史或本地更改中上下切换条目"),
            ("Space", "在本地更改视图快捷暂存 / 取消暂存当前文件"),
            ("Ctrl + Tab / Shift+Tab", "切换下一个 / 上一个仓库标签页"),
            ("Ctrl + O", "打开本地 Git 仓库"),
            ("Ctrl + W", "关闭当前仓库标签页"),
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
            ("F1 / Ctrl + /", "打开或关闭本快捷键速查"),
            ("Esc", "关闭当前弹窗/菜单、清除行选区或退出检查器"),
        ],
    ),
];

/// 渲染快捷键速查弹窗
pub fn render_shortcuts_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    cx: &App,
) -> Option<AnyElement> {
    if !overlay.read(cx).show_shortcuts {
        return None;
    }
    let theme = cx.theme();
    let is_dark = theme.is_dark();
    let kbd_bg = if is_dark {
        rgba(0x1E293BFF)
    } else {
        rgba(0xF1F5F9FF)
    };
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
                    .w(px(520.0))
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
                                    .text_size(px(15.0))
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
                    .children(SHORTCUT_GROUPS.iter().map(|(group_title, items)| {
                        v_flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child(*group_title),
                            )
                            .children(items.iter().map(|(keys, desc)| {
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
                                            .child(*desc),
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
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(px(11.5))
                                            .text_color(theme.foreground)
                                            .child(*keys),
                                    )
                            }))
                    })),
            )
            .into_any_element(),
    )
}
