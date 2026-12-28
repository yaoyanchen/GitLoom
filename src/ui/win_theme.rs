use crate::config::AppThemeMode;

/// 检测 Windows 系统当前是否处于深色应用模式（读取注册表 `AppsUseLightTheme`）
///
/// - `AppsUseLightTheme == 0` -> 深色模式 (`true`)
/// - `AppsUseLightTheme != 0` -> 浅色模式 (`false`)
/// - 读取失败时默认回退深色模式 (`true`)
#[cfg(target_os = "windows")]
pub fn detect_system_dark_mode() -> bool {
    use std::ffi::c_void;

    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = -2147483647isize; // 0x8000_0001
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            hkey: Hkey,
            lp_sub_key: *const u16,
            lp_value: *const u16,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let value_name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 0;
    let mut data_size: u32 = std::mem::size_of::<u32>() as u32;

    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut data_size,
        )
    };
    if status == 0 {
        data == 0
    } else {
        true
    }
}

#[cfg(not(target_os = "windows"))]
pub fn detect_system_dark_mode() -> bool {
    true
}

/// 将应用主题配置解析为最终深浅模式（`true` 为深色，`false` 为浅色）
pub fn resolve_theme_is_dark(mode: AppThemeMode) -> bool {
    match mode {
        AppThemeMode::System => detect_system_dark_mode(),
        AppThemeMode::Dark => true,
        AppThemeMode::Light => false,
    }
}

/// 在 Windows 10/11 上同步原生标题栏的深色/浅色沉浸模式，并显式设置标题栏与任务栏图标
#[cfg(target_os = "windows")]
pub fn sync_native_window_chrome(mode: AppThemeMode) {
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTSIZE: u32 = 0x0040;
    const LR_SHARED: u32 = 0x8000;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(Hwnd, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn LoadImageW(
            hinst: Hinstance,
            name: *const u16,
            r#type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> Hicon;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: Hwnd,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    struct EnumCtx {
        pid: u32,
        is_dark: bool,
        icon_small: Hicon,
        icon_big: Hicon,
    }

    unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> i32 {
        unsafe {
            let ctx = &*(lparam as *const EnumCtx);
            let mut win_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut win_pid);
            if win_pid == ctx.pid && IsWindowVisible(hwnd) != 0 {
                let dark_val: i32 = if ctx.is_dark { 1 } else { 0 };
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&dark_val as *const i32).cast(),
                    std::mem::size_of::<i32>() as u32,
                );

                // Windows 11 同步标题栏底色（COLORREF = 0x00BBGGRR）
                let caption_color: u32 = if ctx.is_dark {
                    0x0018_1818 // 深色标题栏
                } else {
                    0x00F9_F7F6 // 浅色标题栏
                };
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CAPTION_COLOR,
                    (&caption_color as *const u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                );

                if !ctx.icon_small.is_null() {
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL, ctx.icon_small as isize);
                }
                if !ctx.icon_big.is_null() {
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG, ctx.icon_big as isize);
                }
            }
            1
        }
    }

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        // MAKEINTRESOURCEW(1) 对应 tine.rc 中 `1 ICON "assets/tine.ico"`
        let res_id = 1usize as *const u16;
        let icon_small = LoadImageW(hinst, res_id, IMAGE_ICON, 16, 16, LR_SHARED);
        let icon_big = LoadImageW(hinst, res_id, IMAGE_ICON, 32, 32, LR_DEFAULTSIZE | LR_SHARED);

        let ctx = EnumCtx {
            pid: GetCurrentProcessId(),
            is_dark: resolve_theme_is_dark(mode),
            icon_small,
            icon_big,
        };
        let _ = EnumWindows(enum_proc, (&ctx as *const EnumCtx) as isize);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn sync_native_window_chrome(_mode: AppThemeMode) {}

/// 将当前进程的主窗口还原（若处于最小化）并置顶激活，供单实例二次启动唤起使用
#[cfg(target_os = "windows")]
pub fn bring_current_window_to_front() {
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    const SW_RESTORE: i32 = 9;
    const SW_SHOW: i32 = 5;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(Hwnd, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> i32;
        fn BringWindowToTop(hwnd: Hwnd) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> i32 {
        unsafe {
            let pid = lparam as u32;
            let mut win_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut win_pid);
            if win_pid == pid && (IsWindowVisible(hwnd) != 0 || IsIconic(hwnd) != 0) {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                }
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                return 0;
            }
            1
        }
    }

    unsafe {
        let pid = GetCurrentProcessId();
        let _ = EnumWindows(enum_proc, pid as isize);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn bring_current_window_to_front() {}
