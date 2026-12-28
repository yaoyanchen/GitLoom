#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod config;
mod git;
mod graph;
mod i18n;
mod single_instance;
mod state;
mod ui;

use std::time::Duration;

use gpui_kit::*;

use crate::config::AppConfig;
use crate::state::app_state::AppState;
use crate::ui::toolbar::apply_tine_theme;
use crate::ui::workspace::WorkspaceView;

fn maybe_run_internal_git_editor() {
    let args: Vec<String> = std::env::args().collect();
    let flag = args.get(1).map(String::as_str);
    if flag != Some("--gitloom-git-editor") && flag != Some("--tine-git-editor") {
        return;
    }
    let code = match args.get(2).map(String::as_str) {
        Some("noop") => 0,
        Some("sequence") => match (args.get(3), args.get(4)) {
            (Some(src), Some(dst)) => match std::fs::read(src).and_then(|bytes| std::fs::write(dst, bytes)) {
                Ok(()) => 0,
                Err(_) => 1,
            },
            _ => 1,
        },
        _ => 1,
    };
    std::process::exit(code);
}

fn build_initial_window_bounds(config: &AppConfig, cx: &App) -> WindowBounds {
    let w = config.window_width.clamp(640.0, 10000.0);
    let h = config.window_height.clamp(480.0, 10000.0);
    let normal_bounds = match (config.window_x, config.window_y) {
        (Some(x), Some(y)) if x > -10000.0 && y > -10000.0 && x < 20000.0 && y < 20000.0 => {
            Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
        }
        _ => Bounds::centered(None, size(px(w), px(h)), cx),
    };
    if config.window_maximized {
        WindowBounds::Maximized(normal_bounds)
    } else {
        WindowBounds::Windowed(normal_bounds)
    }
}

/// 安装全局 panic 钩子：Windows GUI 子系统默认隐藏 stderr，将异常信息与调用栈落盘到 crash.log 便于排查闪退
fn install_crash_log_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dirs) = directories::ProjectDirs::from("io", "gitloom", "GitLoom") {
            let log_dir = dirs.config_dir();
            let _ = std::fs::create_dir_all(log_dir);
            let log_path = log_dir.join("crash.log");
            let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let bt = std::backtrace::Backtrace::force_capture();
            let entry = format!("=== GitLoom Panic [{ts}] ===\n{info}\n\nBacktrace:\n{bt}\n\n");
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
            {
                use std::io::Write;
                let _ = f.write_all(entry.as_bytes());
            }
        }
        default_hook(info);
    }));
}

fn main() {
    maybe_run_internal_git_editor();
    install_crash_log_hook();

    let cwd = std::env::current_dir().unwrap_or_default();
    let cli_paths = single_instance::parse_cli_paths(std::env::args().skip(1), &cwd);

    // 单实例检查：已有 GitLoom 运行时转发路径并激活已有窗口，本进程直接退出
    let Some(instance_guard) = single_instance::try_acquire_or_forward(&cli_paths) else {
        return;
    };

    let config = AppConfig::load();
    crate::i18n::set_language(config.language);
    let initial_theme = config.theme;

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            apply_tine_theme(initial_theme, None, cx);

            let initial_window_bounds = build_initial_window_bounds(&config, cx);
            let app_state = cx.new(|cx| {
                let mut state = AppState::from_config(config, cx);
                if !cli_paths.is_empty() {
                    state.open_dropped_paths(&cli_paths, cx);
                }
                state
            });
            let options = WindowOptions {
                window_bounds: Some(initial_window_bounds),
                titlebar: Some(TitlebarOptions {
                    title: Some(crate::i18n::s().app_window_title.into()),
                    ..Default::default()
                }),
                ..Default::default()
            };

            let app_for_ipc = app_state.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                // 窗口创建后立即同步 Windows 原生标题栏深浅模式与 GitLoom 应用图标
                crate::ui::win_theme::sync_native_window_chrome(initial_theme);
                let timer = cx.background_executor().clone();
                cx.spawn(async move |_| {
                    timer.timer(Duration::from_millis(80)).await;
                    crate::ui::win_theme::sync_native_window_chrome(initial_theme);
                })
                .detach();

                // 后台轮询单实例命名管道消息，保持 guard 在整个应用生命周期内有效
                let ipc_timer = cx.background_executor().clone();
                window
                    .spawn(cx, async move |cx| {
                        let guard = instance_guard;
                        loop {
                            ipc_timer.timer(Duration::from_millis(120)).await;
                            while let Ok(req) = guard.receiver.try_recv() {
                                crate::ui::win_theme::bring_current_window_to_front();
                                let _ = cx.update(|window, cx| {
                                    window.activate_window();
                                    if !req.paths.is_empty() {
                                        app_for_ipc.update(cx, |s, cx| {
                                            s.open_dropped_paths(&req.paths, cx);
                                        });
                                    }
                                });
                            }
                        }
                    })
                    .detach();

                cx.new(|cx| WorkspaceView::new(app_state, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
