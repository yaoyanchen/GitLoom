#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod config;
mod git;
mod graph;
mod state;
mod ui;

use gpui_kit::*;

use crate::config::AppConfig;
use crate::state::app_state::AppState;
use crate::ui::toolbar::apply_tine_theme;
use crate::ui::workspace::WorkspaceView;

fn main() {
    let config = AppConfig::load();
    let initial_theme = config.theme;
    let initial_width = config.window_width;
    let initial_height = config.window_height;

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            apply_tine_theme(initial_theme, None, cx);

            let app_state = cx.new(|cx| AppState::from_config(config, cx));
            let bounds = Bounds::centered(None, size(px(initial_width), px(initial_height)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Tine — 轻量级 Git 客户端".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, move |window, cx| {
                // 窗口创建后立即同步 Windows 原生标题栏深浅模式与 Tine 应用图标
                crate::ui::win_theme::sync_native_window_chrome(initial_theme);
                let timer = cx.background_executor().clone();
                cx.spawn(async move |_| {
                    timer.timer(std::time::Duration::from_millis(80)).await;
                    crate::ui::win_theme::sync_native_window_chrome(initial_theme);
                })
                .detach();
                cx.new(|cx| WorkspaceView::new(app_state, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
