use gpui_kit::base::SelectableText;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::cli::{clear_git_activity_logs, recent_git_activity_logs};
use crate::i18n::{fmt1, s};
use crate::ui::context_menu::UiOverlayState;

/// 渲染底部可折叠的「Git 命令活动日志」抽屉
pub fn render_activity_log_drawer(
    overlay: &Entity<UiOverlayState>,
    cx: &App,
) -> Option<AnyElement> {
    let ov = overlay.read(cx);
    if !ov.show_activity_log {
        return None;
    }
    let only_errors = ov.activity_log_only_errors;
    let theme = cx.theme();
    let is_dark = theme.is_dark();

    let all_logs = recent_git_activity_logs();
    let total_count = all_logs.len();
    let err_count = all_logs.iter().filter(|e| !e.success).count();
    let visible_logs: Vec<_> = all_logs
        .into_iter()
        .filter(|e| !only_errors || !e.success)
        .take(80)
        .collect();

    let ov_all = overlay.clone();
    let ov_err = overlay.clone();
    let ov_clear = overlay.clone();
    let ov_close = overlay.clone();

    Some(
        v_flex()
            .id("tine-activity-log-drawer")
            .w_full()
            .h(px(192.0))
            .flex_none()
            .bg(theme.sidebar)
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .w_full()
                    .h(px(28.0))
                    .flex_none()
                    .px(px(10.0))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(fmt1(s().log_title_fmt, total_count)),
                            )
                            .child(
                                Button::new("activity-filter-all")
                                    .xsmall()
                                    .with_variant(if !only_errors {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label(s().common_all)
                                    .on_click(move |_, _, cx| {
                                        ov_all.update(cx, |o, cx| {
                                            o.set_activity_log_only_errors(false, cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("activity-filter-errors")
                                    .xsmall()
                                    .with_variant(if only_errors {
                                        ButtonVariant::Danger
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label(if err_count > 0 {
                                        fmt1(s().log_errors_only_count_fmt, err_count)
                                    } else {
                                        s().log_errors_only.to_string()
                                    })
                                    .on_click(move |_, _, cx| {
                                        ov_err.update(cx, |o, cx| {
                                            o.set_activity_log_only_errors(true, cx);
                                        });
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                Button::new("activity-clear")
                                    .ghost()
                                    .xsmall()
                                    .label(s().common_clear)
                                    .on_click(move |_, _, cx| {
                                        clear_git_activity_logs();
                                        ov_clear.update(cx, |_, cx| cx.notify());
                                    }),
                            )
                            .child(
                                Button::new("activity-close")
                                    .ghost()
                                    .xsmall()
                                    .label(s().common_collapse)
                                    .on_click(move |_, _, cx| {
                                        ov_close.update(cx, |o, cx| o.toggle_activity_log(cx));
                                    }),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("tine-activity-log-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(4.0))
                    .gap(px(2.0))
                    .when(visible_logs.is_empty(), |col| {
                        col.child(
                            div()
                                .px(px(10.0))
                                .py(px(18.0))
                                .text_size(px(11.5))
                                .text_color(theme.muted_foreground)
                                .child(if only_errors {
                                    s().log_empty_errors
                                } else {
                                    s().log_empty_all
                                }),
                        )
                    })
                    .children(visible_logs.into_iter().map(|entry| {
                        let status_color = if entry.success {
                            if is_dark {
                                Hsla::from(rgb(0x4ADE80))
                            } else {
                                Hsla::from(rgb(0x16A34A))
                            }
                        } else if is_dark {
                            Hsla::from(rgb(0xF87171))
                        } else {
                            Hsla::from(rgb(0xDC2626))
                        };
                        let one_line_output = entry
                            .output
                            .lines()
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        let copy_text = if entry.output.is_empty() {
                            entry.command.clone()
                        } else {
                            format!("{}\n{}", entry.command, entry.output)
                        };
                        let row_id = entry.id as usize;

                        h_flex()
                            .id(("activity-row", row_id))
                            .w_full()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .items_center()
                            .gap(px(6.0))
                            .hover(|h| h.bg(theme.secondary.opacity(0.6)))
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(status_color),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(10.5))
                                    .text_color(theme.muted_foreground)
                                    .child(entry.timestamp),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .px(px(4.0))
                                    .rounded(px(3.0))
                                    .bg(theme.secondary)
                                    .text_size(px(10.5))
                                    .text_color(theme.foreground)
                                    .child(entry.repo_name),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .max_w(px(360.0))
                                    .truncate()
                                    .cursor_text()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.foreground)
                                    .child(
                                        SelectableText::new(
                                            ("activity-log-cmd", row_id),
                                            entry.command,
                                        )
                                        .in_paint_order(),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .cursor_text()
                                    .text_size(px(11.0))
                                    .text_color(if entry.success {
                                        theme.muted_foreground
                                    } else {
                                        status_color
                                    })
                                    .child(
                                        SelectableText::new(
                                            ("activity-log-out", row_id),
                                            if one_line_output.is_empty() {
                                                s().done.to_string()
                                            } else {
                                                one_line_output
                                            },
                                        )
                                        .in_paint_order(),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(10.5))
                                    .text_color(theme.muted_foreground)
                                    .child(format!("{}ms", entry.duration_ms)),
                            )
                            .child(
                                div()
                                    .id(("activity-copy", row_id))
                                    .flex_none()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(3.0))
                                    .cursor_pointer()
                                    .text_size(px(10.5))
                                    .text_color(theme.muted_foreground)
                                    .hover(|h| {
                                        h.bg(theme.secondary).text_color(theme.foreground)
                                    })
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_text.clone(),
                                        ));
                                    })
                                    .child(s().common_copy),
                            )
                    })),
            )
            .into_any_element(),
    )
}
