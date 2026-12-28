use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

/// 单实例二次启动转发过来的激活请求（可能携带命令行传入的仓库或文件路径）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationRequest {
    pub paths: Vec<PathBuf>,
}

/// 单实例持有句柄：存活期间保持内核互斥体，同时提供异步/轮询接收通道
pub struct SingleInstanceGuard {
    pub receiver: Receiver<ActivationRequest>,
    #[cfg(target_os = "windows")]
    _mutex_handle: isize,
}

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if self._mutex_handle != 0 {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
            }
            unsafe {
                let _ = CloseHandle(self._mutex_handle as *mut std::ffi::c_void);
            }
        }
    }
}

/// 剥离 Windows `std::fs::canonicalize` 产生的 `\\?\` 前缀，避免与普通路径重复打开标签或干扰 `git.exe`
fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path
}

/// 解析命令行参数中的仓库/文件路径（跳过 `-` 开头的内部标志），相对路径基于 `base_dir` 转为规范绝对路径
pub fn parse_cli_paths<I, S>(args: I, base_dir: &Path) -> Vec<PathBuf>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut paths = Vec::new();
    for raw in args {
        let s = raw.as_ref().trim();
        if s.is_empty() || s.starts_with('-') {
            continue;
        }
        let p = PathBuf::from(s);
        let abs = if p.is_absolute() {
            p
        } else {
            base_dir.join(p)
        };
        let normalized = strip_windows_verbatim_prefix(std::fs::canonicalize(&abs).unwrap_or(abs));
        if !paths.contains(&normalized) {
            paths.push(normalized);
        }
    }
    paths
}

/// 将路径列表编码为命名管道传输载荷（UTF-8 行协议）
fn encode_activation_payload(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = String::from("ACTIVATE\n");
    for p in paths {
        let line = p.to_string_lossy().replace(['\r', '\n'], "");
        if !line.is_empty() {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out.into_bytes()
}

/// 解析命名管道收到的激活载荷
fn decode_activation_payload(bytes: &[u8]) -> Option<ActivationRequest> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines();
    let header = lines.next()?.trim();
    if header != "ACTIVATE" {
        return None;
    }
    let paths = lines
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    Some(ActivationRequest { paths })
}

/// 尝试获取单实例锁：
/// - 若当前是首个实例，启动后台命名管道监听线程并返回 `Some(SingleInstanceGuard)`；
/// - 若已有 GitLoom 实例在运行，则将 `paths` 转发给主实例并返回 `None`（调用方应立即退出）。
#[cfg(target_os = "windows")]
pub fn try_acquire_or_forward(paths: &[PathBuf]) -> Option<SingleInstanceGuard> {
    use std::ffi::c_void;
    use std::thread;
    use std::time::Duration;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const ERROR_PIPE_CONNECTED: u32 = 535;
    const ERROR_PIPE_BUSY: u32 = 231;

    const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;

    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: *const c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> Handle;
        fn GetLastError() -> u32;
        fn CreateNamedPipeW(
            lp_name: *const u16,
            dw_open_mode: u32,
            dw_pipe_mode: u32,
            n_max_instances: u32,
            n_out_buffer_size: u32,
            n_in_buffer_size: u32,
            n_default_time_out: u32,
            lp_security_attributes: *const c_void,
        ) -> Handle;
        fn ConnectNamedPipe(h_named_pipe: Handle, lp_overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(h_named_pipe: Handle) -> i32;
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: Handle,
        ) -> Handle;
        fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;
        fn ReadFile(
            h_file: Handle,
            lp_buffer: *mut u8,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            h_file: Handle,
            lp_buffer: *const u8,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn FlushFileBuffers(h_file: Handle) -> i32;
        fn CloseHandle(h_object: Handle) -> i32;
    }

    let mutex_name: Vec<u16> = "Local\\GitLoom_SingleInstance_v1\0".encode_utf16().collect();
    let pipe_name: Vec<u16> = "\\\\.\\pipe\\GitLoom_SingleInstance_v1\0"
        .encode_utf16()
        .collect();

    let mutex_handle = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
    let last_err = unsafe { GetLastError() };

    if !mutex_handle.is_null() && last_err == ERROR_ALREADY_EXISTS {
        // 已有实例运行：通过命名管道把激活信号与命令行路径转发给主实例
        let payload = encode_activation_payload(paths);
        for _ in 0..10 {
            let h_pipe = unsafe {
                CreateFileW(
                    pipe_name.as_ptr(),
                    GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if h_pipe != INVALID_HANDLE_VALUE && !h_pipe.is_null() {
                let mut written: u32 = 0;
                unsafe {
                    let _ = WriteFile(
                        h_pipe,
                        payload.as_ptr(),
                        payload.len() as u32,
                        &mut written,
                        std::ptr::null_mut(),
                    );
                    let _ = FlushFileBuffers(h_pipe);
                    let _ = CloseHandle(h_pipe);
                }
                break;
            }
            let err = unsafe { GetLastError() };
            if err == ERROR_PIPE_BUSY {
                unsafe {
                    let _ = WaitNamedPipeW(pipe_name.as_ptr(), 300);
                }
            } else {
                thread::sleep(Duration::from_millis(50));
            }
        }
        unsafe {
            let _ = CloseHandle(mutex_handle);
        }
        return None;
    }

    let (tx, rx) = mpsc::channel();
    let pipe_name_bg = pipe_name;
    thread::Builder::new()
        .name("gitloom-single-instance".to_string())
        .spawn(move || loop {
            let h_pipe = unsafe {
                CreateNamedPipeW(
                    pipe_name_bg.as_ptr(),
                    PIPE_ACCESS_INBOUND,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    PIPE_UNLIMITED_INSTANCES,
                    4096,
                    4096,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if h_pipe == INVALID_HANDLE_VALUE || h_pipe.is_null() {
                thread::sleep(Duration::from_millis(500));
                continue;
            }

            let connected = unsafe { ConnectNamedPipe(h_pipe, std::ptr::null_mut()) } != 0
                || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;

            if connected {
                let mut data = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    let mut read_bytes: u32 = 0;
                    let ok = unsafe {
                        ReadFile(
                            h_pipe,
                            buf.as_mut_ptr(),
                            buf.len() as u32,
                            &mut read_bytes,
                            std::ptr::null_mut(),
                        )
                    };
                    if ok == 0 || read_bytes == 0 {
                        break;
                    }
                    data.extend_from_slice(&buf[..read_bytes as usize]);
                    if data.len() >= 64 * 1024 {
                        break;
                    }
                }
                if let Some(req) = decode_activation_payload(&data)
                    && tx.send(req).is_err()
                {
                    unsafe {
                        let _ = DisconnectNamedPipe(h_pipe);
                        let _ = CloseHandle(h_pipe);
                    }
                    break;
                }
            }

            unsafe {
                let _ = DisconnectNamedPipe(h_pipe);
                let _ = CloseHandle(h_pipe);
            }
        })
        .ok();

    Some(SingleInstanceGuard {
        receiver: rx,
        _mutex_handle: mutex_handle as isize,
    })
}

#[cfg(not(target_os = "windows"))]
pub fn try_acquire_or_forward(_paths: &[PathBuf]) -> Option<SingleInstanceGuard> {
    let (_tx, rx) = mpsc::channel();
    Some(SingleInstanceGuard { receiver: rx })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_payload_roundtrip() {
        let paths = vec![
            PathBuf::from("C:/Projects/demo-a"),
            PathBuf::from("C:/Projects/demo b"),
        ];
        let bytes = encode_activation_payload(&paths);
        let decoded = decode_activation_payload(&bytes).expect("应成功解析激活载荷");
        assert_eq!(decoded.paths, paths);

        let empty_bytes = encode_activation_payload(&[]);
        let decoded_empty = decode_activation_payload(&empty_bytes).expect("空路径也应视为有效激活");
        assert!(decoded_empty.paths.is_empty());

        assert!(decode_activation_payload(b"INVALID\nfoo").is_none());
    }

    #[test]
    fn parse_cli_paths_skips_flags_and_deduplicates() {
        let base = std::env::temp_dir();
        let args = [
            "--some-flag",
            "-v",
            "   ",
            "sub_a",
            "sub_a",
            "sub_b",
        ];
        let parsed = parse_cli_paths(args, &base);
        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].ends_with("sub_a"));
        assert!(parsed[1].ends_with("sub_b"));

        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"\\?\C:\Projects\demo")),
            PathBuf::from(r"C:\Projects\demo")
        );
    }
}
