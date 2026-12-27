use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::config::{AppConfig, AppLanguage, AppThemeMode, TabPosition};
use crate::git::types::DiffViewMode;
use crate::i18n::{self, Language, detect_system_language, fmt1};
use crate::state::app_state::AppState;
use crate::ui::context_menu::UiOverlayState;
use crate::ui::toolbar::apply_tine_theme;
use crate::ui::win_theme::detect_system_dark_mode;

/// 渲染「偏好设置」模态弹窗（Ctrl+,）
pub fn render_settings_dialog_overlay(
    overlay: &Entity<UiOverlayState>,
    app_state: &Entity<AppState>,
    cx: &App,
) -> Option<AnyElement> {
    if !overlay.read(cx).show_settings {
        return None;
    }

    let t = i18n::s();
    let theme = cx.theme();
    let app = app_state.read(cx);
    let cur_theme = app.theme;
    let cur_lang = app.language;
    let cur_tab_pos = app.tab_position;
    let cur_auto_fetch = app.auto_fetch_interval_minutes;
    let cur_diff_mode = app.default_diff_mode;
    let cur_auto_split = app.default_auto_split_hunks;
    let cur_wrap = app.default_diff_wrap_lines;
    let cur_ignore_ws = app.default_ignore_whitespace;
    let config_path_text = AppConfig::config_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| t.settings_default_config_dir.to_string());

    let theme_desc = if cur_theme == AppThemeMode::System {
        let sys_name = if detect_system_dark_mode() {
            t.dark
        } else {
            t.light
        };
        fmt1(t.settings_theme_desc_system, sys_name)
    } else {
        t.settings_theme_desc_fixed.to_string()
    };

    let lang_desc = if cur_lang == AppLanguage::System {
        let sys_lang = detect_system_language().native_name();
        fmt1(t.settings_language_desc_system, sys_lang)
    } else {
        t.settings_language_desc_fixed.to_string()
    };

    let ov_bg = overlay.clone();
    let ov_close = overlay.clone();

    let app_sys_theme = app_state.clone();
    let app_dark = app_state.clone();
    let app_light = app_state.clone();
    let app_lang_sys = app_state.clone();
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

    // 语言切换按钮组：首项为「跟随系统」，其余由 Language::ALL 动态生成，方便后续扩展更多语种
    let mut lang_buttons = h_flex().gap(px(4.0)).child(
        Button::new("set-lang-system")
            .xsmall()
            .with_variant(if cur_lang == AppLanguage::System {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            })
            .label(t.follow_system)
            .on_click(move |_, window, cx| {
                app_lang_sys.update(cx, |s, cx| s.set_language(AppLanguage::System, cx));
                window.set_window_title(i18n::s().app_window_title);
            }),
    );
    for (idx, &lang) in Language::ALL.iter().enumerate() {
        let app_lang_btn = app_state.clone();
        let target_pref = lang.to_app_language();
        lang_buttons = lang_buttons.child(
            Button::new(("set-lang", idx))
                .xsmall()
                .with_variant(if cur_lang == target_pref {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                })
                .label(lang.native_name())
                .on_click(move |_, window, cx| {
                    app_lang_btn.update(cx, |s, cx| s.set_language(target_pref, cx));
                    window.set_window_title(i18n::s().app_window_title);
                }),
        );
    }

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
                    .w(px(530.0))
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
                                    .child(t.settings_title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.muted_foreground)
                                    .child(t.settings_auto_save_hint),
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
                                    .child(t.settings_section_appearance),
                            )
                            .child(
                                setting_row(
                                    t.settings_theme_title,
                                    theme_desc,
                                    h_flex()
                                        .gap(px(4.0))
                                        .child(
                                            Button::new("set-theme-system")
                                                .xsmall()
                                                .with_variant(
                                                    if cur_theme == AppThemeMode::System {
                                                        ButtonVariant::Primary
                                                    } else {
                                                        ButtonVariant::Secondary
                                                    },
                                                )
                                                .label(t.follow_system)
                                                .on_click(move |_, window, cx| {
                                                    app_sys_theme.update(cx, |s, cx| {
                                                        s.set_theme(AppThemeMode::System, cx)
                                                    });
                                                    apply_tine_theme(
                                                        AppThemeMode::System,
                                                        Some(window),
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .child(
                                            Button::new("set-theme-dark")
                                                .xsmall()
                                                .with_variant(if cur_theme == AppThemeMode::Dark {
                                                    ButtonVariant::Primary
                                                } else {
                                                    ButtonVariant::Secondary
                                                })
                                                .label(t.dark)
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
                                                .label(t.light)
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
                            .child(setting_row(
                                t.settings_language_title,
                                lang_desc,
                                lang_buttons.into_any_element(),
                                theme,
                            ))
                            .child(
                                setting_row(
                                    t.settings_tab_pos_title,
                                    t.settings_tab_pos_desc,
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
                                                .label(t.settings_tab_left)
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
                                                .label(t.settings_tab_top)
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
                                    .child(t.settings_section_sync),
                            )
                            .child(
                                setting_row(
                                    t.settings_auto_fetch_title,
                                    t.settings_auto_fetch_desc,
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
                                                .label(t.off)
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
                                                .label(t.settings_af_5m)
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
                                                .label(t.settings_af_15m)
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
                                                .label(t.settings_af_30m)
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
                                    .child(t.settings_section_diff),
                            )
                            .child(
                                setting_row(
                                    t.settings_diff_mode_title,
                                    t.settings_diff_mode_desc,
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
                                                .label(t.settings_diff_unified)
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
                                                .label(t.settings_diff_split)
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
                                    t.settings_auto_split_title,
                                    t.settings_auto_split_desc,
                                    Button::new("set-diff-autosplit")
                                        .xsmall()
                                        .with_variant(if cur_auto_split {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(if cur_auto_split { t.on } else { t.off })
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
                                    t.settings_wrap_title,
                                    t.settings_wrap_desc,
                                    Button::new("set-diff-wrap")
                                        .xsmall()
                                        .with_variant(if cur_wrap {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(if cur_wrap { t.on } else { t.off })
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
                                    t.settings_ignore_ws_title,
                                    t.settings_ignore_ws_desc,
                                    Button::new("set-diff-ws")
                                        .xsmall()
                                        .with_variant(if cur_ignore_ws {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        })
                                        .label(if cur_ignore_ws { t.on } else { t.off })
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
                                    .child(fmt1(t.settings_config_file_fmt, config_path_text)),
                            )
                            .child(
                                Button::new("settings-close")
                                    .primary()
                                    .small()
                                    .label(t.done)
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
    desc: impl Into<SharedString>,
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
                        .child(desc.into()),
                ),
        )
        .child(control)
        .into_any_element()
}
