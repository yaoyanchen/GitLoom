use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::config::{AppConfig, AppThemeMode, TabPosition};
use crate::git::types::DiffViewMode;
use crate::state::app_state::AppState;
use crate::ui::context_menu::UiOverlayState;
use crate::ui::toolbar::apply_tine_theme;

/// 渲染「偏好设置」模态弹窗（Ctrl+,）
pub fn render_settings_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    cx: &App,
) -> Option<AnyElement> {
    if !overlay.read(cx).show_settings {
        return None;
    }

    let theme = cx.theme();
    let app = app_state.read(cx);
    let cur_theme = app.theme;
    let cur_tab_pos = app.tab_position;
    let cur_auto_fetch = app.auto_fetch_interval_minutes;
    let cur_diff_mode = app.default_diff_mode;
    let cur_auto_split = app.default_auto_split_hunks;
    let cur_wrap = app.default_diff_wrap_lines;
    let cur_ignore_ws = app.default_ignore_whitespace;
    let config_path_text = AppConfig::config_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "默认配置目录".to_string());

    let ov_bg = overlay.clone();
    let ov_close = overlay.clone();

    let app_dark = app_state.clone();
    let app_light = app_state.clone();
    let app_tab_left = app_state.clone();
    let app_tab_top = app_state.clone();
    let app_af_0 = app_state.clone();
    let app_af_5 = app_state.clone();
    let app_af_15 = app_state.clone();
    let app_af_30 = app_state.clone();
    let app_diff_unified = app_state.clone();
    let app_diff_split = app_state.clone();
    let app_auto_split = app_state.clone();
    let app_wrap = app_state.clone();
    let app_ws = app_state.clone();

    Some(
        div()
            .id("tine-settings-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                ov_bg.update(cx, |o, cx| o.close_settings(cx));
            })
            .child(
                v_flex()
                    .id("tine-settings-card")
                    .w(px(500.0))
                    .p(px(16.0))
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
                                    .child("偏好设置"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.muted_foreground)
                                    .child("修改后立即生效并自动保存"),
                            ),
                    )
                    // 外观与布局
                    .child(
                        v_flex()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child("外观与工作区"),
                            )
                            .child(
                                setting_row(
                                    "主题外观",
                                    "深色与浅色模式同步适配 Windows 标题栏",
                                    h_flex()
                                        .gap(px(4.0))
                                        .child(
                                            Button::new("set-theme-dark")
                                                .xsmall()
                                                .with_variant(if cur_theme == AppThemeMode::Dark {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label("深色")
                                                .on_click(move |_, window, cx| {
                                                    app_dark.update(cx, |s, cx| {
                                                        s.set_theme(AppThemeMode::Dark, cx)
                                                    });
                                                    apply_tine_theme(
                                                        AppThemeMode::Dark,
                                                        Some(window),
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .child(
                                            Button::new("set-theme-light")
                                                .xsmall()
                                                .with_variant(if cur_theme == AppThemeMode::Light {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label("浅色")
                                                .on_click(move |_, window, cx| {
                                                    app_light.update(cx, |s, cx| {
                                                        s.set_theme(AppThemeMode::Light, cx)
                                                    });
                                                    apply_tine_theme(
                                                        AppThemeMode::Light,
                                                        Some(window),
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .into_any_element(),
                                    theme,
                                ),
                            )
                            .child(
                                setting_row(
                                    "工作区标签位置",
                                    "多仓库切换栏显示在窗口左侧或顶部",
                                    h_flex()
                                        .gap(px(4.0))
                                        .child(
                                            Button::new("set-tab-left")
                                                .xsmall()
                                                .with_variant(if cur_tab_pos == TabPosition::Left {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label("左侧")
                                                .on_click(move |_, _, cx| {
                                                    app_tab_left.update(cx, |s, cx| {
                                                        s.set_tab_position(TabPosition::Left, cx)
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("set-tab-top")
                                                .xsmall()
                                                .with_variant(if cur_tab_pos == TabPosition::Top {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label("顶部")
                                                .on_click(move |_, _, cx| {
                                                    app_tab_top.update(cx, |s, cx| {
                                                        s.set_tab_position(TabPosition::Top, cx)
                                                    });
                                                }),
                                        )
                                        .into_any_element(),
                                    theme,
                                ),
                            ),
                    )
                    // 后台同步
                    .child(
                        v_flex()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child("后台同步"),
                            )
                            .child(
                                setting_row(
                                    "定时静默自动抓取",
                                    "定期对所有已打开仓库静默执行 git fetch",
                                    h_flex()
                                        .gap(px(4.0))
                                        .child(
                                            Button::new("set-af-0")
                                                .xsmall()
                                                .with_variant(if cur_auto_fetch == 0 {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label("关闭")
                                                .on_click(move |_, _, cx| {
                                                    app_af_0.update(cx, |s, cx| {
                                                        s.set_auto_fetch_interval(0, cx)
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("set-af-5")
                                                .xsmall()
                                                .with_variant(if cur_auto_fetch == 5 {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label("5分钟")
                                                .on_click(move |_, _, cx| {
                                                    app_af_5.update(cx, |s, cx| {
                                                        s.set_auto_fetch_interval(5, cx)
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("set-af-15")
                                                .xsmall()
                                                .with_variant(if cur_auto_fetch == 15 {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label("15分钟")
                                                .on_click(move |_, _, cx| {
                                                    app_af_15.update(cx, |s, cx| {
                                                        s.set_auto_fetch_interval(15, cx)
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("set-af-30")
                                                .xsmall()
                                                .with_variant(if cur_auto_fetch == 30 {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label("30分钟")
                                                .on_click(move |_, _, cx| {
                                                    app_af_30.update(cx, |s, cx| {
                                                        s.set_auto_fetch_interval(30, cx)
                                                    });
                                                }),
                                        )
                                        .into_any_element(),
                                    theme,
                                ),
                            ),
                    )
                    // Diff 默认行为
                    .child(
                        v_flex()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child("Diff 对比默认选项"),
                            )
                            .child(
                                setting_row(
                                    "默认对比视图",
                                    "打开仓库时默认采用的 Diff 排版方式",
                                    h_flex()
                                        .gap(px(4.0))
                                        .child(
                                            Button::new("set-diff-unified")
                                                .xsmall()
                                                .with_variant(
                                                    if cur_diff_mode == DiffViewMode::Unified {
                                                        ButtonVariant::Primary
                                                    } else {
                                                        ButtonVariant::Secondary
                                                    },
                                                )
                                                .label("合并视图")
                                                .on_click(move |_, _, cx| {
                                                    app_diff_unified.update(cx, |s, cx| {
                                                        s.set_default_diff_prefs(
                                                            DiffViewMode::Unified,
                                                            s.default_auto_split_hunks,
                                                            s.default_diff_wrap_lines,
                                                            s.default_ignore_whitespace,
                                                            cx,
                                                        )
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("set-diff-split")
                                                .xsmall()
                                                .with_variant(
                                                    if cur_diff_mode == DiffViewMode::SideBySide {
                                                        ButtonVariant::Primary
                                                    } else {
                                                        ButtonVariant::Secondary
                                                    },
                                                )
                                                .label("分栏视图")
                                                .on_click(move |_, _, cx| {
                                                    app_diff_split.update(cx, |s, cx| {
                                                        s.set_default_diff_prefs(
                                                            DiffViewMode::SideBySide,
                                                            s.default_auto_split_hunks,
                                                            s.default_diff_wrap_lines,
                                                            s.default_ignore_whitespace,
                                                            cx,
                                                        )
                                                    });
                                                }),
                                        )
                                        .into_any_element(),
                                    theme,
                                ),
                            )
                            .child(
                                setting_row(
                                    "默认开启自动分块",
                                    "将同一 Hunk 内被未修改行隔开的变更拆分为独立子块",
                                    Button::new("set-diff-autosplit")
                                        .xsmall()
                                        .with_variant(if cur_auto_split {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(if cur_auto_split { "已开启" } else { "已关闭" })
                                        .on_click(move |_, _, cx| {
                                            app_auto_split.update(cx, |s, cx| {
                                                s.set_default_diff_prefs(
                                                    s.default_diff_mode,
                                                    !s.default_auto_split_hunks,
                                                    s.default_diff_wrap_lines,
                                                    s.default_ignore_whitespace,
                                                    cx,
                                                )
                                            });
                                        })
                                        .into_any_element(),
                                    theme,
                                ),
                            )
                            .child(
                                setting_row(
                                    "默认开启长行换行",
                                    "超长代码行在 Diff 区域内自动折行显示",
                                    Button::new("set-diff-wrap")
                                        .xsmall()
                                        .with_variant(if cur_wrap {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(if cur_wrap { "已开启" } else { "已关闭" })
                                        .on_click(move |_, _, cx| {
                                            app_wrap.update(cx, |s, cx| {
                                                s.set_default_diff_prefs(
                                                    s.default_diff_mode,
                                                    s.default_auto_split_hunks,
                                                    !s.default_diff_wrap_lines,
                                                    s.default_ignore_whitespace,
                                                    cx,
                                                )
                                            });
                                        })
                                        .into_any_element(),
                                    theme,
                                ),
                            )
                            .child(
                                setting_row(
                                    "默认忽略空白字符",
                                    "对比代码时忽略缩进与空格变化",
                                    Button::new("set-diff-ws")
                                        .xsmall()
                                        .with_variant(if cur_ignore_ws {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(if cur_ignore_ws { "已开启" } else { "已关闭" })
                                        .on_click(move |_, _, cx| {
                                            app_ws.update(cx, |s, cx| {
                                                s.set_default_diff_prefs(
                                                    s.default_diff_mode,
                                                    s.default_auto_split_hunks,
                                                    s.default_diff_wrap_lines,
                                                    !s.default_ignore_whitespace,
                                                    cx,
                                                )
                                            });
                                        })
                                        .into_any_element(),
                                    theme,
                                ),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(theme.border)
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .text_color(theme.muted_foreground)
                                    .child(format!("配置文件：{config_path_text}")),
                            )
                            .child(
                                Button::new("settings-close")
                                    .primary()
                                    .small()
                                    .label("完成")
                                    .on_click(move |_, _, cx| {
                                        ov_close.update(cx, |o, cx| o.close_settings(cx));
                                    }),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

fn setting_row(
    title: &'static str,
    desc: &'static str,
    control: AnyElement,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(1.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.muted_foreground)
                        .child(desc),
                ),
        )
        .child(control)
        .into_any_element()
}
