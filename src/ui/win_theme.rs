use crate::config::AppThemeMode;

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
            is_dark: matches!(mode, AppThemeMode::Dark),
            icon_small,
            icon_big,
        };
        let _ = EnumWindows(enum_proc, (&ctx as *const EnumCtx) as isize);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn sync_native_window_chrome(_mode: AppThemeMode) {}
