use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_ACTIVITY_LOG_ENTRIES: usize = 200;

/// 单条 Git 命令执行活动日志
#[derive(Clone, Debug)]
pub struct GitCommandLogEntry {
    pub id: u64,
    pub timestamp: String,
    pub repo_name: String,
    pub command: String,
    pub duration_ms: u64,
    pub success: bool,
    pub output: String,
}

static ACTIVITY_LOGS: OnceLock<Mutex<VecDeque<GitCommandLogEntry>>> = OnceLock::new();
static ACTIVITY_SEQ: AtomicU64 = AtomicU64::new(1);

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn record_git_activity(
    repo_path: Option<&Path>,
    command: String,
    duration_ms: u64,
    success: bool,
    output: &str,
) {
    let repo_name = repo_path
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| crate::i18n::s().cli_repo_global.to_string());
    let entry = GitCommandLogEntry {
        id: ACTIVITY_SEQ.fetch_add(1, Ordering::Relaxed),
        timestamp: Local::now().format("%H:%M:%S").to_string(),
        repo_name,
        command,
        duration_ms,
        success,
        output: truncate_chars(output.trim(), 600),
    };
    let buf = ACTIVITY_LOGS.get_or_init(|| Mutex::new(VecDeque::with_capacity(64)));
    if let Ok(mut guard) = buf.lock() {
        if guard.len() >= MAX_ACTIVITY_LOG_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(entry);
    }
}

/// 读取最近的 Git 命令活动日志（按时间倒序，最新在前）
pub fn recent_git_activity_logs() -> Vec<GitCommandLogEntry> {
    let buf = ACTIVITY_LOGS.get_or_init(|| Mutex::new(VecDeque::new()));
    buf.lock()
        .map(|g| g.iter().rev().cloned().collect())
        .unwrap_or_default()
}

/// 返回活动日志的（总数, 失败数）
pub fn git_activity_log_counts() -> (usize, usize) {
    let buf = ACTIVITY_LOGS.get_or_init(|| Mutex::new(VecDeque::new()));
    buf.lock()
        .map(|g| {
            let total = g.len();
            let errs = g.iter().filter(|e| !e.success).count();
            (total, errs)
        })
        .unwrap_or((0, 0))
}

/// 清空内存中的 Git 活动日志
pub fn clear_git_activity_logs() {
    let buf = ACTIVITY_LOGS.get_or_init(|| Mutex::new(VecDeque::new()));
    if let Ok(mut guard) = buf.lock() {
        guard.clear();
    }
}

/// 统一调用本机 `git.exe`（Windows 下附加 CREATE_NO_WINDOW 避免黑框闪烁，强制关闭路径八进制转义）
pub fn run_git(repo_path: &Path, args: &[&str]) -> Result<String> {
    let started = Instant::now();
    let cmd_str = format!("git {}", args.join(" "));
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = match cmd.output() {
        Ok(out) => out,
        Err(err) => {
            let msg = crate::i18n::fmt2(crate::i18n::s().cli_err_exec_cmd_fmt, &cmd_str, &err);
            record_git_activity(Some(repo_path), cmd_str, started.elapsed().as_millis() as u64, false, &msg);
            return Err(err).with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_exec_git_fmt, args.join(" ")));
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let elapsed_ms = started.elapsed().as_millis() as u64;

    if output.status.success() {
        let text = if stdout.is_empty() { stderr } else { stdout };
        record_git_activity(Some(repo_path), cmd_str, elapsed_ms, true, &text);
        Ok(text)
    } else {
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            crate::i18n::fmt1(crate::i18n::s().cli_err_exit_code_fmt, format!("{:?}", output.status.code()))
        };
        record_git_activity(Some(repo_path), cmd_str, elapsed_ms, false, &detail);
        bail!("{detail}");
    }
}

/// 通过标准输入向 `git.exe` 传入数据（如 `git apply -` 补丁内容）
pub fn run_git_with_stdin(repo_path: &Path, args: &[&str], stdin_data: &str) -> Result<String> {
    let started = Instant::now();
    let cmd_str = format!("git {}", args.join(" "));
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_start_git_fmt, args.join(" ")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_data.as_bytes())
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_write_stdin_fmt, args.join(" ")))?;
    }

    let output = child
        .wait_with_output()
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_wait_git_fmt, args.join(" ")))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let elapsed_ms = started.elapsed().as_millis() as u64;

    if output.status.success() {
        let text = if stdout.is_empty() { stderr } else { stdout };
        record_git_activity(Some(repo_path), cmd_str, elapsed_ms, true, &text);
        Ok(text)
    } else {
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            crate::i18n::fmt1(crate::i18n::s().cli_err_exit_code_fmt, format!("{:?}", output.status.code()))
        };
        record_git_activity(Some(repo_path), cmd_str, elapsed_ms, false, &detail);
        bail!("{detail}");
    }
}

/// 应用 Unified Patch（支持按块/按行暂存、取消暂存与丢弃工作区变更）
pub fn apply_patch(repo_path: &Path, patch: &str, cached: bool, reverse: bool) -> Result<String> {
    let mut args = vec!["apply", "--unidiff-zero", "--whitespace=nowarn"];
    if cached {
        args.push("--cached");
    }
    if reverse {
        args.push("--reverse");
    }
    args.push("-");
    run_git_with_stdin(repo_path, &args, patch)
}

fn fetch_args(remote: Option<&str>, fetch_all: bool) -> Vec<String> {
    if fetch_all {
        vec!["fetch".to_string(), "--all".to_string(), "--prune".to_string()]
    } else if let Some(remote) = remote.map(str::trim).filter(|r| !r.is_empty()) {
        vec!["fetch".to_string(), "--prune".to_string(), remote.to_string()]
    } else {
        vec!["fetch".to_string(), "--all".to_string(), "--prune".to_string()]
    }
}

pub fn fetch(repo_path: &Path) -> Result<String> {
    fetch_with_options(repo_path, None, true)
}

pub fn fetch_with_options(
    repo_path: &Path,
    remote: Option<&str>,
    fetch_all: bool,
) -> Result<String> {
    let args = fetch_args(remote, fetch_all);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_git(repo_path, &arg_refs)
}

fn pull_args(remote: &str, remote_branch: &str, rebase: bool, autostash: bool) -> Vec<String> {
    let mut args = vec!["pull".to_string()];
    if rebase {
        args.push("--rebase".to_string());
    }
    if autostash {
        args.push("--autostash".to_string());
    }
    args.push(remote.to_string());
    args.push(remote_branch.to_string());
    args
}

pub fn pull_with_options(
    repo_path: &Path,
    remote: &str,
    remote_branch: &str,
    rebase: bool,
    autostash: bool,
) -> Result<String> {
    let args = pull_args(remote, remote_branch, rebase, autostash);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_git(repo_path, &arg_refs)
}

fn push_args(
    local_branch: &str,
    remote: &str,
    remote_branch: &str,
    set_upstream: bool,
    all_tags: bool,
    force: bool,
) -> Vec<String> {
    let mut args = vec!["push".to_string()];
    if set_upstream {
        args.push("-u".to_string());
    }
    if all_tags {
        args.push("--tags".to_string());
    }
    if force {
        // 比 --force 更安全：远端已被他人更新时拒绝覆盖
        args.push("--force-with-lease".to_string());
    }
    args.push(remote.to_string());
    args.push(format!("{local_branch}:{remote_branch}"));
    args
}

pub fn push_with_options(
    repo_path: &Path,
    local_branch: &str,
    remote: &str,
    remote_branch: &str,
    set_upstream: bool,
    all_tags: bool,
    force: bool,
) -> Result<String> {
    let args = push_args(
        local_branch,
        remote,
        remote_branch,
        set_upstream,
        all_tags,
        force,
    );
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_git(repo_path, &arg_refs)
}

pub fn fast_forward(repo_path: &Path, target_ref: &str) -> Result<String> {
    run_git(repo_path, &["merge", "--ff-only", target_ref])
}

pub fn stage_file(repo_path: &Path, path: &str) -> Result<String> {
    run_git(repo_path, &["add", "--", path])
}

pub fn stage_paths(repo_path: &Path, paths: &[String]) -> Result<String> {
    if paths.is_empty() {
        return Ok(String::new());
    }
    let mut args = Vec::with_capacity(paths.len() + 2);
    args.push("add");
    args.push("--");
    for p in paths {
        args.push(p.as_str());
    }
    run_git(repo_path, &args)
}

pub fn stage_all(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["add", "-A"])
}

pub fn unstage_file(repo_path: &Path, path: &str) -> Result<String> {
    // 兼容首次提交（尚未有 HEAD）的场景
    match run_git(repo_path, &["reset", "HEAD", "--", path]) {
        Ok(out) => Ok(out),
        Err(_) => run_git(repo_path, &["rm", "--cached", "--", path]),
    }
}

pub fn unstage_paths(repo_path: &Path, paths: &[String]) -> Result<String> {
    if paths.is_empty() {
        return Ok(String::new());
    }
    let mut reset_args = Vec::with_capacity(paths.len() + 3);
    reset_args.push("reset");
    reset_args.push("HEAD");
    reset_args.push("--");
    for p in paths {
        reset_args.push(p.as_str());
    }
    match run_git(repo_path, &reset_args) {
        Ok(out) => Ok(out),
        Err(_) => {
            let mut rm_args = Vec::with_capacity(paths.len() + 3);
            rm_args.push("rm");
            rm_args.push("--cached");
            rm_args.push("--");
            for p in paths {
                rm_args.push(p.as_str());
            }
            run_git(repo_path, &rm_args)
        }
    }
}

pub fn unstage_all(repo_path: &Path) -> Result<String> {
    match run_git(repo_path, &["reset", "HEAD"]) {
        Ok(out) => Ok(out),
        Err(_) => run_git(repo_path, &["rm", "-r", "--cached", "."]),
    }
}

pub fn discard_file(repo_path: &Path, path: &str, is_untracked: bool) -> Result<String> {
    if is_untracked {
        let full = repo_path.join(path);
        if full.is_dir() {
            std::fs::remove_dir_all(&full)
                .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_remove_untracked_dir_fmt, full.display()))?;
        } else if full.exists() {
            std::fs::remove_file(&full)
                .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_remove_untracked_file_fmt, full.display()))?;
        }
        Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_removed_untracked_file_fmt, path))
    } else {
        run_git(repo_path, &["checkout", "--", path])
    }
}

pub fn discard_paths(repo_path: &Path, items: &[(String, bool)]) -> Result<String> {
    let mut tracked: Vec<&str> = Vec::new();
    let mut removed_untracked = 0usize;
    for (path, is_untracked) in items {
        if *is_untracked {
            let full = repo_path.join(path);
            if full.is_dir() {
                std::fs::remove_dir_all(&full)
                    .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_remove_untracked_dir_fmt, full.display()))?;
                removed_untracked += 1;
            } else if full.exists() {
                std::fs::remove_file(&full)
                    .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_remove_untracked_file_fmt, full.display()))?;
                removed_untracked += 1;
            }
        } else {
            tracked.push(path.as_str());
        }
    }
    if !tracked.is_empty() {
        let mut args = Vec::with_capacity(tracked.len() + 2);
        args.push("checkout");
        args.push("--");
        args.extend(tracked.iter().copied());
        run_git(repo_path, &args)?;
    }
    Ok(crate::i18n::fmt2(
        crate::i18n::s().cli_ok_discarded_tracked_and_untracked_fmt,
        tracked.len(),
        removed_untracked,
    ))
}

pub fn stash_paths(repo_path: &Path, paths: &[String]) -> Result<String> {
    if paths.is_empty() {
        return Ok(String::new());
    }
    let mut args = Vec::with_capacity(paths.len() + 6);
    args.push("stash");
    args.push("push");
    args.push("-u");
    args.push("-m");
    args.push("GitLoom stash");
    args.push("--");
    for p in paths {
        args.push(p.as_str());
    }
    run_git(repo_path, &args)
}

pub fn stash_save(repo_path: &Path, message: Option<&str>, include_untracked: bool) -> Result<String> {
    let mut args = vec!["stash", "push"];
    if include_untracked {
        args.push("-u");
    }
    let trimmed = message.map(str::trim).filter(|m| !m.is_empty());
    if let Some(msg) = trimmed {
        args.push("-m");
        args.push(msg);
    }
    run_git(repo_path, &args)
}

pub fn stash_apply(repo_path: &Path, index: usize) -> Result<String> {
    let target = format!("stash@{{{index}}}");
    run_git(repo_path, &["stash", "apply", &target])
}

pub fn stash_pop(repo_path: &Path, index: usize) -> Result<String> {
    let target = format!("stash@{{{index}}}");
    run_git(repo_path, &["stash", "pop", &target])
}

pub fn stash_drop(repo_path: &Path, index: usize) -> Result<String> {
    let target = format!("stash@{{{index}}}");
    run_git(repo_path, &["stash", "drop", &target])
}

pub fn stash_clear(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["stash", "clear"])
}

pub fn stash_rename(repo_path: &Path, index: usize, new_message: &str) -> Result<String> {
    let new_message = new_message.trim();
    if new_message.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_stash_msg_empty);
    }
    let target = format!("stash@{{{index}}}");
    let oid = run_git(repo_path, &["rev-parse", &target])?;
    let oid = oid.trim();
    if oid.is_empty() {
        bail!("{}", crate::i18n::fmt1(crate::i18n::s().cli_err_stash_not_found_fmt, target));
    }
    run_git(repo_path, &["stash", "drop", &target])?;
    run_git(repo_path, &["stash", "store", "-m", new_message, oid])?;
    Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_stash_renamed_fmt, new_message))
}

pub fn stash_show_patch(repo_path: &Path, index: usize) -> Result<String> {
    let target = format!("stash@{{{index}}}");
    match run_git(
        repo_path,
        &["stash", "show", "-p", "--include-untracked", &target],
    ) {
        Ok(out) => Ok(out),
        Err(_) => run_git(repo_path, &["stash", "show", "-p", &target]),
    }
}

pub fn submodule_update_all(repo_path: &Path, recursive: bool) -> Result<String> {
    if recursive {
        run_git(repo_path, &["submodule", "update", "--init", "--recursive"])
    } else {
        run_git(repo_path, &["submodule", "update", "--init"])
    }
}

pub fn submodule_update_one(repo_path: &Path, path: &str) -> Result<String> {
    run_git(repo_path, &["submodule", "update", "--init", "--", path])
}

pub fn submodule_sync(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["submodule", "sync", "--recursive"])
}

pub fn submodule_add(repo_path: &Path, url: &str, path: Option<&str>) -> Result<String> {
    let url = url.trim();
    if url.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_submod_url_empty);
    }
    match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => run_git(repo_path, &["submodule", "add", url, p]),
        None => run_git(repo_path, &["submodule", "add", url]),
    }
}

pub fn add_to_gitignore(repo_path: &Path, pattern: &str) -> Result<String> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_ignore_pattern_empty);
    }
    let gitignore_path = repo_path.join(".gitignore");
    let mut content = if gitignore_path.exists() {
        std::fs::read_to_string(&gitignore_path)
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_read_file_fmt, gitignore_path.display()))?
    } else {
        String::new()
    };

    if content.lines().any(|line| line.trim() == pattern) {
        return Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_gitignore_exists_fmt, pattern));
    }

    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(pattern);
    content.push('\n');

    std::fs::write(&gitignore_path, content)
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_write_file_fmt, gitignore_path.display()))?;
    Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_gitignore_added_fmt, pattern))
}

fn normalize_explorer_path(path: &str) -> String {
    let mut s = path.replace('/', "\\");
    // Explorer 不支持 `\\?\` 扩展长度路径前缀，需还原为普通盘符/UNC 路径
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        if let Some(unc) = rest.strip_prefix("UNC\\") {
            s = format!("\\\\{unc}");
        } else {
            s = rest.to_string();
        }
    }
    while s.ends_with('\\') && s.len() > 3 {
        s.pop();
    }
    s
}

fn explorer_full_path(repo_path: &Path, rel_path: &str) -> String {
    let root = normalize_explorer_path(&repo_path.to_string_lossy());
    let rel = rel_path.replace('/', "\\");
    let full = format!("{}\\{}", root.trim_end_matches('\\'), rel.trim_start_matches('\\'));
    normalize_explorer_path(&full)
}

fn explorer_select_arg(full_path: &str) -> String {
    format!("/select,\"{full_path}\"")
}

pub fn reveal_in_explorer(repo_path: &Path, rel_path: &str) -> Result<String> {
    let full_path_text = explorer_full_path(repo_path, rel_path);
    let full_path = PathBuf::from(&full_path_text);
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("explorer.exe");
        if full_path.exists() {
            // raw_arg 避免 Command 把 "/select,..." 整体包进引号导致 Explorer 解析失败而回退到桌面
            cmd.raw_arg(explorer_select_arg(&full_path_text));
        } else {
            // 已删除的文件不存在，回退到其父目录（或仓库根目录）
            let root = normalize_explorer_path(&repo_path.to_string_lossy());
            let fallback = full_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty() && p.exists())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(root));
            cmd.arg(fallback);
        }
        cmd.spawn().with_context(|| crate::i18n::s().cli_err_open_explorer)?;
    }
    Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_opened_explorer_fmt, full_path.display()))
}

/// 通过 Windows 原生 `ShellExecuteW` 直接打开本地文件或 HTTP(S) 链接，完全绕过 `cmd.exe` 避免元字符注入
#[cfg(target_os = "windows")]
fn shell_execute_open(target: &str) -> Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    const SW_SHOWNORMAL: i32 = 1;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    let op: Vec<u16> = std::ffi::OsStr::new("open")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let file: Vec<u16> = std::ffi::OsStr::new(target)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if res <= 32 {
        bail!("{}", crate::i18n::fmt1(crate::i18n::s().cli_err_shell_execute_fmt, res));
    }
    Ok(())
}

/// 使用系统默认关联程序打开仓库工作区中的指定文件
pub fn open_file_in_default_app(repo_path: &Path, rel_path: &str) -> Result<String> {
    let full_path_text = explorer_full_path(repo_path, rel_path);
    let full_path = PathBuf::from(&full_path_text);
    if !full_path.exists() {
        bail!("{}", crate::i18n::fmt1(crate::i18n::s().cli_err_file_missing_in_workdir_fmt, rel_path));
    }
    #[cfg(target_os = "windows")]
    {
        shell_execute_open(&full_path_text)
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_open_file_default_fmt, rel_path))?;
    }
    Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_opened_file_fmt, rel_path))
}

pub fn open_in_terminal(repo_path: &Path) -> Result<String> {
    let root = normalize_explorer_path(&repo_path.to_string_lossy());
    #[cfg(target_os = "windows")]
    {
        // 优先启动 Windows Terminal，未安装时回退到 PowerShell
        let wt = Command::new("wt.exe").args(["-d", &root]).spawn();
        if wt.is_err() {
            Command::new("powershell.exe")
                .args(["-NoExit", "-Command", &format!("Set-Location -LiteralPath '{}'", root.replace('\'', "''"))])
                .spawn()
                .with_context(|| crate::i18n::s().cli_err_launch_terminal)?;
        }
    }
    Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_opened_terminal_fmt, root))
}

pub fn open_url_in_browser(url: &str) -> Result<String> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!("{}", crate::i18n::fmt1(crate::i18n::s().cli_err_only_http_url_fmt, url));
    }
    #[cfg(target_os = "windows")]
    {
        shell_execute_open(url).with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_open_browser_fmt, url))?;
    }
    Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_opened_browser_fmt, url))
}

/// 在文件资源管理器中打开指定本地目录（可选自动创建不存在的配置目录）
pub fn open_dir_in_explorer(dir: &Path, create_if_missing: bool) -> Result<String> {
    if create_if_missing && !dir.exists() {
        std::fs::create_dir_all(dir)
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_create_dir_fmt, dir.display()))?;
    }
    let normalized = normalize_explorer_path(&dir.to_string_lossy());
    if !dir.exists() {
        bail!("{}", crate::i18n::fmt1(crate::i18n::s().cli_err_dir_not_found_fmt, normalized));
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe")
            .arg(&normalized)
            .spawn()
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_open_explorer_path_fmt, &normalized))?;
    }
    Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_opened_explorer_fmt, normalized))
}

pub fn commit_with_amend(
    repo_path: &Path,
    subject: &str,
    body: &str,
    amend: bool,
) -> Result<String> {
    let subject = subject.trim();
    if subject.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_commit_title_empty);
    }
    let body = body.trim();
    let mut args = vec!["commit"];
    if amend {
        args.push("--amend");
    }
    args.push("-m");
    args.push(subject);
    if !body.is_empty() {
        args.push("-m");
        args.push(body);
    }
    run_git(repo_path, &args)
}

pub fn checkout_branch(repo_path: &Path, branch_name: &str, is_remote: bool) -> Result<String> {
    if is_remote {
        if let Some((_, local_name)) = branch_name.split_once('/') {
            // 优先检出并跟踪远端分支；若本地同名分支已存在则直接切换
            match run_git(repo_path, &["checkout", "-t", branch_name]) {
                Ok(out) => Ok(out),
                Err(_) => run_git(repo_path, &["checkout", local_name]),
            }
        } else {
            run_git(repo_path, &["checkout", branch_name])
        }
    } else {
        run_git(repo_path, &["checkout", branch_name])
    }
}

pub fn create_branch(repo_path: &Path, name: &str, start_point: Option<&str>) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_branch_name_empty);
    }
    match start_point {
        Some(target) if !target.is_empty() => run_git(repo_path, &["checkout", "-b", name, target]),
        _ => run_git(repo_path, &["checkout", "-b", name]),
    }
}

pub fn delete_branch(repo_path: &Path, name: &str, force: bool) -> Result<String> {
    let flag = if force { "-D" } else { "-d" };
    run_git(repo_path, &["branch", flag, name])
}

/// 语言无关地检查某本地分支是否已合并到 HEAD（`git merge-base --is-ancestor <branch> HEAD`）
/// 返回 `Some(true)` 表示已合并，`Some(false)` 表示存在未合并提交，`None` 表示分支不存在或无法判定
pub fn is_branch_merged_into_head(repo_path: &Path, name: &str) -> Option<bool> {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .args(["merge-base", "--is-ancestor", name, "HEAD"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let status = cmd.status().ok()?;
    match status.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

fn delete_remote_branch_args(remote: &str, branch: &str) -> Vec<String> {
    vec![
        "push".to_string(),
        remote.to_string(),
        "--delete".to_string(),
        branch.to_string(),
    ]
}

pub fn delete_remote_branch(repo_path: &Path, remote: &str, branch: &str) -> Result<String> {
    let args = delete_remote_branch_args(remote, branch);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_git(repo_path, &arg_refs)
}

pub fn rename_branch(repo_path: &Path, old_name: &str, new_name: &str) -> Result<String> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_new_branch_name_empty);
    }
    run_git(repo_path, &["branch", "-m", old_name, new_name])
}

pub fn merge_branch(repo_path: &Path, branch: &str) -> Result<String> {
    run_git(repo_path, &["merge", branch])
}

pub fn rebase_branch(repo_path: &Path, onto: &str) -> Result<String> {
    run_git(repo_path, &["rebase", onto])
}

/// 交互式变基（Interactive Rebase）中单条提交的动作
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RebaseTodoAction {
    #[default]
    Pick,
    Reword,
    Squash,
    Fixup,
    Drop,
}

impl RebaseTodoAction {
    pub fn short_label(self) -> &'static str {
        let t = crate::i18n::s();
        match self {
            Self::Pick => t.rebase_action_pick,
            Self::Reword => t.rebase_action_reword,
            Self::Squash => t.rebase_action_squash,
            Self::Fixup => t.rebase_action_fixup,
            Self::Drop => t.rebase_action_drop,
        }
    }
}

/// 交互式变基列表中的一条提交项
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebaseTodoEntry {
    pub oid: String,
    pub short_oid: String,
    pub author: String,
    pub original_message: String,
    pub action: RebaseTodoAction,
    pub new_message: Option<String>,
}

impl RebaseTodoEntry {
    pub fn display_summary(&self) -> String {
        let src = self
            .new_message
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(&self.original_message);
        src.lines().next().unwrap_or("").trim().to_string()
    }
}

fn parse_rebase_commits_output(raw: &str) -> Vec<RebaseTodoEntry> {
    raw.split('\x1e')
        .filter_map(|rec| {
            let rec = rec.trim_matches(|c| c == '\r' || c == '\n');
            if rec.is_empty() {
                return None;
            }
            let mut parts = rec.splitn(4, '\x1f');
            let oid = parts.next()?.trim().to_string();
            let short_oid = parts.next()?.trim().to_string();
            let author = parts.next()?.trim().to_string();
            let original_message = parts.next().unwrap_or("").trim().to_string();
            if oid.is_empty() {
                return None;
            }
            Some(RebaseTodoEntry {
                oid,
                short_oid,
                author,
                original_message,
                action: RebaseTodoAction::Pick,
                new_message: None,
            })
        })
        .collect()
}

/// 列出交互式变基范围内的提交（按执行顺序：最早 → 最新）
pub fn list_rebase_commits(repo_path: &Path, onto: Option<&str>) -> Result<Vec<RebaseTodoEntry>> {
    let range = match onto.map(str::trim).filter(|s| !s.is_empty()) {
        Some(base) => format!("{base}..HEAD"),
        None => "HEAD".to_string(),
    };
    let output = run_git(
        repo_path,
        &[
            "log",
            "--reverse",
            "--no-merges",
            "--format=%H%x1f%h%x1f%an%x1f%B%x1e",
            &range,
        ],
    )?;
    Ok(parse_rebase_commits_output(&output))
}

fn to_git_sh_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn escape_sh_single_quoted(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// 根据用户编排的 todo 列表生成 git-rebase-todo 脚本，并将自定义提交说明写入临时目录
fn build_rebase_todo_script(entries: &[RebaseTodoEntry], msg_dir: &Path) -> Result<String> {
    let mut lines = Vec::new();
    for (idx, entry) in entries.iter().enumerate() {
        let first_line = entry
            .original_message
            .lines()
            .next()
            .unwrap_or("")
            .trim();
        let custom_msg = entry
            .new_message
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty() && *m != entry.original_message.trim());

        match entry.action {
            RebaseTodoAction::Pick => {
                lines.push(format!("pick {} {first_line}", entry.oid));
            }
            RebaseTodoAction::Reword => {
                lines.push(format!("pick {} {first_line}", entry.oid));
                if let Some(msg) = custom_msg {
                    let msg_file = msg_dir.join(format!("msg_{idx}.txt"));
                    std::fs::write(&msg_file, msg)
                        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_write_rebase_msg_fmt, msg_file.display()))?;
                    let escaped = escape_sh_single_quoted(&to_git_sh_path(&msg_file));
                    lines.push(format!("exec git commit --amend -F '{escaped}'"));
                }
            }
            RebaseTodoAction::Squash => {
                lines.push(format!("squash {} {first_line}", entry.oid));
                if let Some(msg) = custom_msg {
                    let msg_file = msg_dir.join(format!("msg_{idx}.txt"));
                    std::fs::write(&msg_file, msg)
                        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_write_squash_msg_fmt, msg_file.display()))?;
                    let escaped = escape_sh_single_quoted(&to_git_sh_path(&msg_file));
                    lines.push(format!("exec git commit --amend -F '{escaped}'"));
                }
            }
            RebaseTodoAction::Fixup => {
                lines.push(format!("fixup {} {first_line}", entry.oid));
            }
            RebaseTodoAction::Drop => {
                lines.push(format!("drop {} {first_line}", entry.oid));
            }
        }
    }
    lines.push(String::new());
    Ok(lines.join("\n"))
}

fn run_git_with_env(repo_path: &Path, args: &[&str], envs: &[(&str, String)]) -> Result<String> {
    let started = Instant::now();
    let cmd_str = format!("git {}", args.join(" "));
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");
    for (k, v) in envs {
        cmd.env(k, v);
    }

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_exec_git_fmt, args.join(" ")))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let elapsed_ms = started.elapsed().as_millis() as u64;

    if output.status.success() {
        let text = if stdout.is_empty() { stderr } else { stdout };
        record_git_activity(Some(repo_path), cmd_str, elapsed_ms, true, &text);
        Ok(text)
    } else {
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            crate::i18n::fmt1(crate::i18n::s().cli_err_exit_code_fmt, format!("{:?}", output.status.code()))
        };
        record_git_activity(Some(repo_path), cmd_str, elapsed_ms, false, &detail);
        bail!("{detail}");
    }
}

fn self_editor_cmd(subcmd: &str, extra_path: Option<&Path>) -> Result<String> {
    let exe = std::env::current_exe().with_context(|| crate::i18n::s().cli_err_get_exe_path)?;
    let exe_escaped = escape_sh_single_quoted(&to_git_sh_path(&exe));
    match extra_path {
        Some(p) => {
            let path_escaped = escape_sh_single_quoted(&to_git_sh_path(p));
            Ok(format!("'{exe_escaped}' --gitloom-git-editor {subcmd} '{path_escaped}'"))
        }
        None => Ok(format!("'{exe_escaped}' --gitloom-git-editor {subcmd}")),
    }
}

/// 执行交互式变基（使用 Tine 自身作为非交互式 GIT_SEQUENCE_EDITOR / GIT_EDITOR，避免终端弹窗与挂起）
pub fn interactive_rebase(
    repo_path: &Path,
    onto: Option<&str>,
    entries: &[RebaseTodoEntry],
) -> Result<String> {
    if entries.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_rebase_no_commits);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir().join(format!("tine_rebase_{}_{stamp}", std::process::id()));
    std::fs::create_dir_all(&temp_dir)
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_create_rebase_tmp_fmt, temp_dir.display()))?;

    let todo_script = build_rebase_todo_script(entries, &temp_dir)?;
    let todo_file = temp_dir.join("git-rebase-todo");
    std::fs::write(&todo_file, todo_script)
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_write_rebase_plan_fmt, todo_file.display()))?;

    let seq_editor = self_editor_cmd("sequence", Some(&todo_file))?;
    let msg_editor = self_editor_cmd("noop", None)?;
    let envs = [
        ("GIT_SEQUENCE_EDITOR", seq_editor),
        ("GIT_EDITOR", msg_editor),
    ];

    let result = match onto.map(str::trim).filter(|s| !s.is_empty()) {
        Some(base) => run_git_with_env(repo_path, &["rebase", "-i", base], &envs),
        None => run_git_with_env(repo_path, &["rebase", "-i", "--root"], &envs),
    };
    if result.is_ok() {
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
    result
}

pub fn rebase_continue(repo_path: &Path) -> Result<String> {
    let msg_editor = self_editor_cmd("noop", None)?;
    run_git_with_env(repo_path, &["rebase", "--continue"], &[("GIT_EDITOR", msg_editor)])
}

pub fn rebase_skip(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["rebase", "--skip"])
}

pub fn rebase_abort(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["rebase", "--abort"])
}

/// 完成当前暂停的合并（直接使用 MERGE_MSG 提交，无需拉起外部编辑器）
pub fn merge_continue(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["commit", "--no-edit"])
}

/// 中止当前进行中的合并并还原工作区
pub fn merge_abort(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["merge", "--abort"])
}

/// 继续当前暂停的 Cherry-pick
pub fn cherry_pick_continue(repo_path: &Path) -> Result<String> {
    let msg_editor = self_editor_cmd("noop", None)?;
    run_git_with_env(
        repo_path,
        &["cherry-pick", "--continue"],
        &[("GIT_EDITOR", msg_editor)],
    )
}

/// 中止当前进行中的 Cherry-pick
pub fn cherry_pick_abort(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["cherry-pick", "--abort"])
}

/// 继续当前暂停的 Revert
pub fn revert_continue(repo_path: &Path) -> Result<String> {
    let msg_editor = self_editor_cmd("noop", None)?;
    run_git_with_env(repo_path, &["revert", "--continue"], &[("GIT_EDITOR", msg_editor)])
}

/// 中止当前进行中的 Revert
pub fn revert_abort(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["revert", "--abort"])
}

/// 冲突快速解决：采用当前分支版本（Ours）并暂存
pub fn resolve_conflict_ours(repo_path: &Path, path: &str) -> Result<String> {
    match run_git(repo_path, &["checkout", "--ours", "--", path]) {
        Ok(_) => run_git(repo_path, &["add", "--", path]),
        Err(_) => {
            // 若当前分支删除了该文件（DeletedByUs），--ours 检出会失败，此时应执行 git rm
            run_git(repo_path, &["rm", "-f", "--", path])
        }
    }
}

/// 冲突快速解决：采用传入分支版本（Theirs）并暂存
pub fn resolve_conflict_theirs(repo_path: &Path, path: &str) -> Result<String> {
    match run_git(repo_path, &["checkout", "--theirs", "--", path]) {
        Ok(_) => run_git(repo_path, &["add", "--", path]),
        Err(_) => {
            // 若传入分支删除了该文件（DeletedByThem），--theirs 检出会失败，此时应执行 git rm
            run_git(repo_path, &["rm", "-f", "--", path])
        }
    }
}

/// 冲突快速解决：删除该冲突文件并暂存删除结果
pub fn resolve_conflict_delete(repo_path: &Path, path: &str) -> Result<String> {
    run_git(repo_path, &["rm", "-f", "--", path])
}

/// 保存三方合并编辑器产出的文件内容，并按需执行 `git add` 标记为已解决
pub fn save_resolved_conflict(
    repo_path: &Path,
    path: &str,
    content: &str,
    stage_after: bool,
) -> Result<String> {
    let full = repo_path.join(path);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_create_dir_fmt, parent.display()))?;
    }
    std::fs::write(&full, content)
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_write_merge_result_fmt, full.display()))?;
    if stage_after {
        run_git(repo_path, &["add", "--", path])?;
        Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_merge_saved_resolved_fmt, path))
    } else {
        Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_merge_saved_fmt, path))
    }
}

pub fn create_tag(repo_path: &Path, tag_name: &str, target: Option<&str>) -> Result<String> {
    let tag_name = tag_name.trim();
    if tag_name.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_tag_name_empty);
    }
    match target {
        Some(t) if !t.is_empty() => run_git(repo_path, &["tag", tag_name, t]),
        _ => run_git(repo_path, &["tag", tag_name]),
    }
}

pub fn delete_tag(repo_path: &Path, tag_name: &str) -> Result<String> {
    run_git(repo_path, &["tag", "-d", tag_name])
}

pub fn push_tag(repo_path: &Path, remote: &str, tag_name: &str) -> Result<String> {
    run_git(repo_path, &["push", remote, tag_name])
}

pub fn add_remote(repo_path: &Path, name: &str, url: &str) -> Result<String> {
    let name = name.trim();
    let url = url.trim();
    if name.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_remote_name_empty);
    }
    if url.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_remote_url_empty);
    }
    run_git(repo_path, &["remote", "add", name, url])
}

/// 更新远程仓库的名称与/或地址（支持同时重命名与修改 URL）
pub fn update_remote(
    repo_path: &Path,
    old_name: &str,
    new_name: &str,
    new_url: &str,
) -> Result<String> {
    let old_name = old_name.trim();
    let new_name = new_name.trim();
    let new_url = new_url.trim();
    if new_name.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_remote_name_empty);
    }
    if new_url.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_remote_url_empty);
    }
    if old_name != new_name {
        run_git(repo_path, &["remote", "rename", old_name, new_name])?;
    }
    run_git(repo_path, &["remote", "set-url", new_name, new_url])?;
    if old_name != new_name {
        Ok(crate::i18n::fmt2(crate::i18n::s().cli_ok_remote_renamed_fmt, old_name, new_name))
    } else {
        Ok(crate::i18n::fmt1(crate::i18n::s().cli_ok_remote_url_updated_fmt, new_name))
    }
}

pub fn delete_remote(repo_path: &Path, name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_remote_name_empty);
    }
    run_git(repo_path, &["remote", "remove", name])
}

/// 测试指定远端仓库 URL 是否可连通，返回检测到的远端分支数量
pub fn test_remote_connection(repo_path: &Path, url: &str) -> Result<usize> {
    let url = url.trim();
    if url.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_remote_url_required);
    }
    let output = run_git(repo_path, &["ls-remote", "--heads", url])?;
    let count = output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    Ok(count)
}

/// 检测远程地址协议类型（HTTPS / SSH）
pub fn detect_remote_protocol(url: &str) -> Option<&'static str> {
    let u = url.trim();
    if u.starts_with("https://") || u.starts_with("http://") {
        Some("HTTPS")
    } else if u.starts_with("git@") || u.starts_with("ssh://") {
        Some("SSH")
    } else {
        None
    }
}

/// 将常见 Git 远程 URL（HTTP / HTTPS / SSH）转换为可在浏览器打开的网页地址（保留原有 http:// 或 https:// 协议）
pub fn remote_url_to_web_url(url: &str) -> Option<String> {
    let u = url.trim().trim_end_matches('/');
    if let Some((scheme, rest)) = u
        .strip_prefix("https://")
        .map(|r| ("https", r))
        .or_else(|| u.strip_prefix("http://").map(|r| ("http", r)))
    {
        let cleaned = rest.strip_suffix(".git").unwrap_or(rest);
        let without_auth = cleaned.split('@').next_back().unwrap_or(cleaned);
        if without_auth.contains('/') {
            return Some(format!("{scheme}://{without_auth}"));
        }
        return None;
    }
    if let Some(rest) = u.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        if host.eq_ignore_ascii_case("ssh.dev.azure.com") {
            return None;
        }
        let cleaned = path
            .trim_start_matches('/')
            .strip_suffix(".git")
            .unwrap_or(path.trim_start_matches('/'));
        if !host.is_empty() && !cleaned.is_empty() {
            return Some(format!("https://{host}/{cleaned}"));
        }
        return None;
    }
    if let Some(rest) = u.strip_prefix("ssh://") {
        let without_user = rest.split('@').next_back().unwrap_or(rest);
        let cleaned = without_user.strip_suffix(".git").unwrap_or(without_user);
        if let Some((host_port, path)) = cleaned.split_once('/') {
            let host = host_port.split(':').next().unwrap_or(host_port);
            if host.eq_ignore_ascii_case("ssh.dev.azure.com") {
                return None;
            }
            if !host.is_empty() && !path.is_empty() {
                return Some(format!("https://{host}/{path}"));
            }
        }
    }
    None
}

/// 根据远程 URL 与提交哈希拼接各托管平台（GitHub / GitLab / Gitea / Bitbucket 等）的网页提交链接
pub fn remote_commit_web_url(url: &str, oid: &str) -> Option<String> {
    let oid = oid.trim();
    if oid.is_empty() {
        return None;
    }
    let web = remote_url_to_web_url(url)?;
    let base = web.trim_end_matches('/');
    let host = base
        .strip_prefix("https://")
        .or_else(|| base.strip_prefix("http://"))
        .unwrap_or(base)
        .split('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.contains("bitbucket") {
        Some(format!("{base}/commits/{oid}"))
    } else {
        Some(format!("{base}/commit/{oid}"))
    }
}

/// 从仓库远端地址映射中优先选择 `origin`（其次 `upstream` 或首个有效远端）转换为仓库主页网页链接
pub fn preferred_remote_web_url(
    remote_urls: &std::collections::BTreeMap<String, String>,
) -> Option<String> {
    for preferred in ["origin", "upstream"] {
        if let Some(url) = remote_urls.get(preferred)
            && let Some(link) = remote_url_to_web_url(url)
        {
            return Some(link);
        }
    }
    remote_urls.values().find_map(|url| remote_url_to_web_url(url))
}

/// 从仓库远端地址映射中优先选择 `origin`（其次 `upstream` 或首个有效远端）拼接提交网页链接
pub fn preferred_commit_web_url(
    remote_urls: &std::collections::BTreeMap<String, String>,
    oid: &str,
) -> Option<String> {
    for preferred in ["origin", "upstream"] {
        if let Some(url) = remote_urls.get(preferred)
            && let Some(link) = remote_commit_web_url(url, oid)
        {
            return Some(link);
        }
    }
    remote_urls
        .values()
        .find_map(|url| remote_commit_web_url(url, oid))
}

/// 在 HTTPS 与 SSH（SCP 风格 `git@host:owner/repo.git`）协议间一键互转
pub fn toggle_remote_url_protocol(url: &str) -> Option<(String, &'static str)> {
    let u = url.trim().trim_end_matches('/');
    if let Some(rest) = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")) {
        let without_auth = rest.split('@').next_back().unwrap_or(rest);
        let (host, path) = without_auth.split_once('/')?;
        if host.is_empty() || path.is_empty() {
            return None;
        }
        let path_with_git = if path.ends_with(".git") {
            path.to_string()
        } else {
            format!("{path}.git")
        };
        return Some((format!("git@{host}:{path_with_git}"), "SSH"));
    }
    if let Some(rest) = u.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        let cleaned = path.trim_start_matches('/').strip_suffix(".git").unwrap_or(path.trim_start_matches('/'));
        if host.is_empty() || cleaned.is_empty() {
            return None;
        }
        return Some((format!("https://{host}/{cleaned}"), "HTTPS"));
    }
    if let Some(rest) = u.strip_prefix("ssh://") {
        let without_user = rest.split('@').next_back().unwrap_or(rest);
        let (host_port, path) = without_user.split_once('/')?;
        let host = host_port.split(':').next().unwrap_or(host_port);
        let cleaned = path.trim_start_matches('/').strip_suffix(".git").unwrap_or(path.trim_start_matches('/'));
        if host.is_empty() || cleaned.is_empty() {
            return None;
        }
        return Some((format!("https://{host}/{cleaned}"), "HTTPS"));
    }
    None
}

pub fn checkout_commit(repo_path: &Path, oid: &str) -> Result<String> {
    run_git(repo_path, &["checkout", "--detach", oid])
}

pub fn cherry_pick(repo_path: &Path, oid: &str) -> Result<String> {
    run_git(repo_path, &["cherry-pick", oid])
}

/// 批量 Cherry-pick 多个提交（调用方应按从旧到新的顺序传入 OID）
pub fn cherry_pick_commits(repo_path: &Path, oids: &[String]) -> Result<String> {
    if oids.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_cherry_pick_empty);
    }
    let mut args = vec!["cherry-pick"];
    for oid in oids {
        args.push(oid.as_str());
    }
    run_git(repo_path, &args)
}

pub fn revert_commit(repo_path: &Path, oid: &str) -> Result<String> {
    run_git(repo_path, &["revert", "--no-edit", oid])
}

/// 批量还原多个提交（调用方应按从新到旧的顺序传入 OID）
pub fn revert_commits(repo_path: &Path, oids: &[String]) -> Result<String> {
    if oids.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_revert_empty);
    }
    let mut args = vec!["revert", "--no-edit"];
    for oid in oids {
        args.push(oid.as_str());
    }
    run_git(repo_path, &args)
}

pub fn reset_to_commit(repo_path: &Path, oid: &str, mode: &str) -> Result<String> {
    let flag = match mode {
        "soft" => "--soft",
        "hard" => "--hard",
        _ => "--mixed",
    };
    run_git(repo_path, &["reset", flag, oid])
}

/// 将用户输入的文件名或局部路径规范化为大小写不敏感的 Git pathspec，支持根目录与任意子目录匹配
pub fn build_git_pathspec(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with(":(") {
        return trimmed.to_string();
    }
    let normalized = trimmed
        .replace('\\', "/")
        .trim_start_matches('/')
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string();
    if normalized.is_empty() || normalized == "." {
        return String::new();
    }
    if normalized.contains('*') || normalized.contains('?') {
        // glob magic 下 `*` 不跨目录，必须补 `**/` 才能覆盖根目录与任意子目录
        if normalized.starts_with("**/") {
            format!(":(icase,glob){normalized}")
        } else {
            format!(":(icase,glob)**/{normalized}")
        }
    } else {
        // 默认 wildmatch 的 `*` 可跨 `/`，可同时命中文件名、局部路径与目录前缀
        format!(":(icase)*{normalized}*")
    }
}

/// 将普通字面量转义为 Git 扩展正则（ERE），避免 `.`、`()`、`[]` 等字符导致 `-G` 语法报错或误匹配
pub fn escape_extended_regex(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        if matches!(
            ch,
            '\\' | '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// 高级搜索：按路径模式（大小写不敏感）、变更代码内容（-G 忽略大小写）或正则提交说明（--extended-regexp --grep）筛选匹配的提交 OID 列表
pub fn search_commits_advanced(
    repo_path: &Path,
    path_filter: Option<&str>,
    code_filter: Option<&str>,
    grep_regex: Option<&str>,
    regex_mode: bool,
    max_count: usize,
) -> Result<Vec<String>> {
    let limit_arg = format!("-n{max_count}");
    let mut args: Vec<String> = vec![
        "log".to_string(),
        "--all".to_string(),
        limit_arg,
        "--format=%H".to_string(),
    ];
    let has_grep = grep_regex.map(str::trim).is_some_and(|s| !s.is_empty());
    let has_code = code_filter.map(str::trim).is_some_and(|s| !s.is_empty());
    if has_grep || has_code {
        args.push("--regexp-ignore-case".to_string());
    }
    if let Some(pattern) = grep_regex.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--extended-regexp".to_string());
        args.push(format!("--grep={pattern}"));
    }
    if let Some(code) = code_filter.map(str::trim).filter(|s| !s.is_empty()) {
        let pattern = if regex_mode {
            code.to_string()
        } else {
            escape_extended_regex(code)
        };
        args.push(format!("-G{pattern}"));
    }
    if let Some(path) = path_filter.map(str::trim).filter(|s| !s.is_empty()) {
        let spec = build_git_pathspec(path);
        if !spec.is_empty() {
            args.push("--".to_string());
            args.push(spec);
        }
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = run_git(repo_path, &arg_refs)?;
    Ok(out
        .lines()
        .map(str::trim)
        .filter(|l| l.len() >= 7)
        .map(ToOwned::to_owned)
        .collect())
}

/// 从远程 Git URL 推断默认仓库目录名（支持 HTTPS / SSH / 本地路径）
pub fn infer_repo_name_from_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/').trim_end_matches('\\');
    if trimmed.is_empty() {
        return String::new();
    }
    let last_seg = trimmed
        .rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or("")
        .trim();
    let cleaned = last_seg.strip_suffix(".git").unwrap_or(last_seg).trim();
    cleaned.to_string()
}

/// 克隆远程仓库到指定目标目录（不依赖已有仓库路径）
pub fn clone_repo(url: &str, dest_dir: &Path) -> Result<String> {
    let url = url.trim();
    if url.is_empty() {
        bail!("{}", crate::i18n::s().cli_err_clone_url_empty);
    }
    if dest_dir.exists()
        && std::fs::read_dir(dest_dir)
            .map(|mut it| it.next().is_some())
            .unwrap_or(false)
    {
        bail!("{}", crate::i18n::fmt1(crate::i18n::s().cli_err_clone_dest_non_empty_fmt, dest_dir.display()));
    }
    if let Some(parent) = dest_dir.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_create_parent_dir_fmt, parent.display()))?;
    }

    let started = Instant::now();
    let cmd_str = format!("git clone {url} {}", dest_dir.display());
    let mut cmd = Command::new("git");
    cmd.arg("-c")
        .arg("core.quotepath=false")
        .arg("clone")
        .arg(url)
        .arg(dest_dir)
        .env("GIT_TERMINAL_PROMPT", "0");

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .with_context(|| crate::i18n::s().cli_err_exec_git_clone.to_string())?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let elapsed_ms = started.elapsed().as_millis() as u64;

    if output.status.success() {
        let text = if stdout.is_empty() { stderr } else { stdout };
        record_git_activity(Some(dest_dir), cmd_str, elapsed_ms, true, &text);
        Ok(text)
    } else {
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            crate::i18n::fmt1(crate::i18n::s().cli_err_exit_code_fmt, format!("{:?}", output.status.code()))
        };
        record_git_activity(Some(dest_dir), cmd_str, elapsed_ms, false, &detail);
        bail!("{detail}");
    }
}

/// 在指定目录初始化新的 Git 仓库（`git init`）
pub fn init_repo(dir: &Path) -> Result<String> {
    std::fs::create_dir_all(dir)
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_create_dir_fmt, dir.display()))?;
    run_git(dir, &["init"])
}

/// 静默执行只读 git 子命令（不写入 Git 活动日志，避免自动刷新刷屏）
fn run_git_quiet(repo_path: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().with_context(|| {
        crate::i18n::fmt1(crate::i18n::s().cli_err_exec_git_fmt, args.join(" "))
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        Ok(stdout)
    } else {
        let detail = if !stderr.is_empty() {
            stderr
        } else {
            crate::i18n::fmt1(crate::i18n::s().cli_err_exit_code_fmt, format!("{:?}", output.status.code()))
        };
        bail!("{detail}");
    }
}

/// 规范化工作树目录路径（Windows 下统一反斜杠、去除 `\\?\` 前缀及尾部多余分隔符）
pub fn normalize_worktree_path(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = if let Some(rest) = trimmed
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| trimmed.strip_prefix(r"\\?\unc\"))
    {
        format!(r"\\{rest}")
    } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        trimmed.to_string()
    };
    #[cfg(target_os = "windows")]
    let normalized = stripped.replace('/', "\\");
    #[cfg(not(target_os = "windows"))]
    let normalized = stripped;
    let trimmed_sep = normalized.trim_end_matches(['\\', '/']);
    #[cfg(target_os = "windows")]
    if trimmed_sep.len() == 2 && trimmed_sep.ends_with(':') {
        return format!("{trimmed_sep}\\");
    }
    if trimmed_sep.is_empty() {
        normalized
    } else {
        trimmed_sep.to_string()
    }
}

/// 比较两个本地仓库/工作树路径是否指向同一目录（Windows 下忽略大小写与斜杠差异）
pub fn same_repo_path(a: &Path, b: &Path) -> bool {
    let na = normalize_worktree_path(&a.to_string_lossy());
    let nb = normalize_worktree_path(&b.to_string_lossy());
    #[cfg(target_os = "windows")]
    {
        na.to_lowercase() == nb.to_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        na == nb
    }
}

/// 解析 `git worktree list --porcelain` 输出为结构化工作树列表
pub fn parse_worktree_list_porcelain(raw: &str) -> Vec<crate::git::types::WorktreeInfo> {
    use crate::git::types::WorktreeInfo;

    let mut out = Vec::new();
    let mut current: Option<WorktreeInfo> = None;

    let flush = |cur: &mut Option<WorktreeInfo>, out: &mut Vec<WorktreeInfo>| {
        if let Some(mut item) = cur.take() {
            item.is_main = out.is_empty();
            out.push(item);
        }
    };

    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            flush(&mut current, &mut out);
            continue;
        }
        if let Some(path_raw) = trimmed.strip_prefix("worktree ") {
            flush(&mut current, &mut out);
            let path = normalize_worktree_path(path_raw);
            let name = Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| path.clone());
            current = Some(WorktreeInfo {
                path,
                name,
                head_oid: None,
                branch: None,
                is_main: false,
                is_bare: false,
                is_detached: false,
                is_locked: false,
                lock_reason: None,
                is_prunable: false,
                prunable_reason: None,
            });
        } else if let Some(item) = current.as_mut() {
            if let Some(oid) = trimmed.strip_prefix("HEAD ") {
                let oid = oid.trim();
                if !oid.is_empty() {
                    item.head_oid = Some(oid.to_string());
                }
            } else if let Some(branch_ref) = trimmed.strip_prefix("branch ") {
                let name = branch_ref
                    .trim()
                    .strip_prefix("refs/heads/")
                    .unwrap_or(branch_ref.trim());
                if !name.is_empty() {
                    item.branch = Some(name.to_string());
                }
            } else if trimmed == "bare" {
                item.is_bare = true;
            } else if trimmed == "detached" {
                item.is_detached = true;
            } else if trimmed == "locked" {
                item.is_locked = true;
            } else if let Some(reason) = trimmed.strip_prefix("locked ") {
                item.is_locked = true;
                let r = reason.trim();
                if !r.is_empty() {
                    item.lock_reason = Some(r.to_string());
                }
            } else if trimmed == "prunable" {
                item.is_prunable = true;
            } else if let Some(reason) = trimmed.strip_prefix("prunable ") {
                item.is_prunable = true;
                let r = reason.trim();
                if !r.is_empty() {
                    item.prunable_reason = Some(r.to_string());
                }
            }
        }
    }
    flush(&mut current, &mut out);
    out
}

/// 列出当前仓库关联的全部工作树（`git worktree list --porcelain`）
pub fn list_worktrees(repo_path: &Path) -> Result<Vec<crate::git::types::WorktreeInfo>> {
    let raw = run_git_quiet(repo_path, &["worktree", "list", "--porcelain"])?;
    Ok(parse_worktree_list_porcelain(&raw))
}

/// 新建 Git 工作树（支持：新建分支 / 检出已有分支 / 分离头指针）
pub fn worktree_add(
    repo_path: &Path,
    target_path: &Path,
    existing_branch: Option<&str>,
    new_branch: Option<&str>,
    start_point: Option<&str>,
    detach: bool,
) -> Result<String> {
    let target_str = target_path.to_string_lossy().to_string();
    if target_str.trim().is_empty() {
        bail!("{}", crate::i18n::s().cli_err_worktree_path_empty);
    }

    // 先完成模式与参数校验，避免非法参数在磁盘留下父目录
    let mut args: Vec<String> = vec!["worktree".to_string(), "add".to_string()];
    if detach {
        args.push("--detach".to_string());
        args.push(target_str);
        if let Some(sp) = start_point.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(sp.to_string());
        }
    } else if let Some(new_br) = new_branch.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("-b".to_string());
        args.push(new_br.to_string());
        args.push(target_str);
        if let Some(sp) = start_point.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(sp.to_string());
        }
    } else if let Some(br) = existing_branch.map(str::trim).filter(|s| !s.is_empty()) {
        args.push(target_str);
        args.push(br.to_string());
    } else {
        bail!("{}", crate::i18n::s().cli_err_worktree_target_required);
    }

    let target_existed = target_path.exists();
    let parent_missing = target_path.parent().is_some_and(|p| !p.exists());
    if let Some(parent) = target_path.parent()
        && !parent.exists()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_create_parent_dir_fmt, parent.display()))?;
    }

    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match run_git(repo_path, &arg_refs) {
        Ok(out) => Ok(out),
        Err(err) => {
            // 仅回滚本次新建且仍为空的目录，绝不删除非空目录或其中文件
            if !target_existed {
                let _ = std::fs::remove_dir(target_path);
            }
            if parent_missing
                && let Some(parent) = target_path.parent()
            {
                let _ = std::fs::remove_dir(parent);
            }
            Err(err)
        }
    }
}

/// 移除指定工作树（`git worktree remove [--force] <path>`）
pub fn worktree_remove(repo_path: &Path, worktree_path: &str, force: bool) -> Result<String> {
    if force {
        run_git(repo_path, &["worktree", "remove", "--force", worktree_path])
    } else {
        run_git(repo_path, &["worktree", "remove", worktree_path])
    }
}

/// 锁定指定工作树，防止被 prune 或误删（`git worktree lock [--reason ...] <path>`）
pub fn worktree_lock(
    repo_path: &Path,
    worktree_path: &str,
    reason: Option<&str>,
) -> Result<String> {
    if let Some(r) = reason.map(str::trim).filter(|s| !s.is_empty()) {
        run_git(repo_path, &["worktree", "lock", "--reason", r, worktree_path])
    } else {
        run_git(repo_path, &["worktree", "lock", worktree_path])
    }
}

/// 解锁指定工作树（`git worktree unlock <path>`）
pub fn worktree_unlock(repo_path: &Path, worktree_path: &str) -> Result<String> {
    run_git(repo_path, &["worktree", "unlock", worktree_path])
}

/// 清理已缺失目录的失效工作树元数据（`git worktree prune`）
pub fn worktree_prune(repo_path: &Path) -> Result<String> {
    run_git(repo_path, &["worktree", "prune"])
}

/// 格式化 Blame 行短日期（YYYY-MM-DD），加载时一次性预计算避免渲染热路径重复分配
fn format_blame_date(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    DateTime::from_timestamp(ts, 0)
        .map(|utc| {
            let local: DateTime<Local> = utc.with_timezone(&Local);
            local.format("%Y-%m-%d").to_string()
        })
        .unwrap_or_default()
}

/// 解析 `git blame --porcelain` 输出为结构化逐行追溯列表
pub fn parse_blame_porcelain(raw: &str) -> Vec<crate::git::types::BlameLine> {
    #[derive(Clone, Default)]
    struct CommitMeta {
        author: String,
        timestamp: i64,
        date_str: String,
        summary: String,
        previous_oid: Option<String>,
        previous_path: Option<String>,
        is_boundary: bool,
    }

    let mut meta_cache: HashMap<String, CommitMeta> = HashMap::new();
    let mut lines: Vec<crate::git::types::BlameLine> = Vec::new();
    let mut prev_line_oid: Option<String> = None;

    let mut cur_oid = String::new();
    let mut cur_orig_lineno: usize = 0;
    let mut cur_lineno: usize = 0;

    for raw_line in raw.lines() {
        if let Some(code) = raw_line.strip_prefix('\t') {
            if cur_oid.is_empty() {
                continue;
            }
            let is_uncommitted = cur_oid.chars().all(|c| c == '0');
            let t = crate::i18n::s();
            let short_oid = if is_uncommitted {
                t.cli_blame_uncommitted_short.to_string()
            } else {
                cur_oid.chars().take(7).collect()
            };
            let meta = meta_cache.get(&cur_oid).cloned().unwrap_or_default();
            let lineno = if cur_lineno > 0 {
                cur_lineno
            } else {
                lines.len() + 1
            };
            let orig_lineno = if cur_orig_lineno > 0 {
                cur_orig_lineno
            } else {
                lineno
            };
            let is_group_start = prev_line_oid.as_deref() != Some(cur_oid.as_str());
            prev_line_oid = Some(cur_oid.clone());
            // 未提交行与 boundary 边界提交不提供「穿透上一版」，避免伪 previous 指向后继提交
            let (previous_oid, previous_path) = if is_uncommitted || meta.is_boundary {
                (None, None)
            } else {
                (meta.previous_oid, meta.previous_path)
            };
            lines.push(crate::git::types::BlameLine {
                lineno,
                orig_lineno,
                oid: cur_oid.clone(),
                short_oid,
                is_uncommitted,
                author: if is_uncommitted {
                    t.cli_blame_uncommitted_author.to_string()
                } else {
                    meta.author
                },
                timestamp: meta.timestamp,
                date_str: meta.date_str,
                summary: if is_uncommitted {
                    String::new()
                } else {
                    meta.summary
                },
                previous_oid,
                previous_path,
                content: code.strip_suffix('\r').unwrap_or(code).to_string(),
                is_group_start,
            });
            cur_oid.clear();
            cur_orig_lineno = 0;
            cur_lineno = 0;
            continue;
        }

        if cur_oid.is_empty() {
            let mut parts = raw_line.split_whitespace();
            if let (Some(oid), Some(orig_ln), Some(final_ln)) =
                (parts.next(), parts.next(), parts.next())
                && (oid.len() == 40 || oid.len() == 64)
                && oid.bytes().all(|b| b.is_ascii_hexdigit())
                && let Ok(orig_lineno) = orig_ln.parse::<usize>()
                && let Ok(final_lineno) = final_ln.parse::<usize>()
            {
                cur_oid = oid.to_string();
                cur_orig_lineno = orig_lineno;
                cur_lineno = final_lineno;
                meta_cache.entry(cur_oid.clone()).or_default();
            }
            continue;
        }

        if let Some(meta) = meta_cache.get_mut(&cur_oid) {
            if let Some(v) = raw_line.strip_prefix("author ") {
                meta.author = v.to_string();
            } else if let Some(v) = raw_line.strip_prefix("author-time ")
                && let Ok(ts) = v.trim().parse::<i64>()
            {
                meta.timestamp = ts;
                meta.date_str = format_blame_date(ts);
            } else if let Some(v) = raw_line.strip_prefix("summary ") {
                meta.summary = v.to_string();
            } else if let Some(v) = raw_line.strip_prefix("previous ")
                && let Some((prev_oid, prev_path)) = v.split_once(' ')
            {
                meta.previous_oid = Some(prev_oid.to_string());
                meta.previous_path = Some(prev_path.to_string());
            } else if raw_line == "boundary" {
                meta.is_boundary = true;
            }
        }
    }

    lines
}

/// 使用原生 `git blame --porcelain` 计算逐行追溯（比 libgit2 更快，且包含提交摘要与父提交信息）
pub fn blame_file_porcelain(
    repo_path: &Path,
    file_path: &str,
    rev_oid: Option<&str>,
    ignore_whitespace: bool,
) -> Result<Vec<crate::git::types::BlameLine>> {
    let norm = file_path.replace('\\', "/");
    let mut args: Vec<&str> = vec!["blame", "--porcelain"];
    if ignore_whitespace {
        args.push("-w");
    }
    if let Some(rev) = rev_oid.map(str::trim).filter(|s| !s.is_empty()) {
        args.push(rev);
    }
    args.push("--");
    args.push(&norm);

    let out = run_git_quiet(repo_path, &args)
        .with_context(|| crate::i18n::fmt1(crate::i18n::s().cli_err_blame_failed_fmt, &norm))?;
    // 原生 blame 会把二进制文件按字节当文本输出；含 NUL 时按二进制处理并返回空列表
    if out.as_bytes().contains(&0) {
        return Ok(Vec::new());
    }
    Ok(parse_blame_porcelain(&out))
}

/// 以原始字节执行 `git.exe`（用于导出 Patch 等需要严格保留换行符与原始编码的场景）
fn run_git_raw_bytes(repo_path: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let started = Instant::now();
    let cmd_str = format!("git {}", args.join(" "));
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = match cmd.output() {
        Ok(out) => out,
        Err(err) => {
            let msg = format!("{err}");
            record_git_activity(
                Some(repo_path),
                cmd_str.clone(),
                started.elapsed().as_millis() as u64,
                false,
                &msg,
            );
            return Err(err).with_context(|| {
                crate::i18n::fmt1(crate::i18n::s().cli_err_exec_cmd_fmt, &cmd_str)
            });
        }
    };

    let duration_ms = started.elapsed().as_millis() as u64;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            crate::i18n::fmt1(
                crate::i18n::s().cli_err_exit_code_fmt,
                &format!("{:?}", output.status.code()),
            )
        };
        record_git_activity(Some(repo_path), cmd_str, duration_ms, false, &detail);
        bail!("{detail}");
    }

    record_git_activity(
        Some(repo_path),
        cmd_str,
        duration_ms,
        true,
        &format!("{} bytes", output.stdout.len()),
    );
    Ok(output.stdout)
}

/// 为导出的提交 Patch 生成安全的文件名（如 `a1b2c3d-fix-login.patch`）
pub fn suggest_commit_patch_filename(short_oid: &str, summary: &str) -> String {
    let slug: String = summary
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else if c.is_whitespace() || matches!(c, '/' | '\\' | ':' | '.' | '(' | ')') {
                '-'
            } else {
                '_'
            }
        })
        .collect();
    let compact: String = slug
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let trimmed: String = compact.chars().take(48).collect();
    let trimmed = trimmed.trim_matches(|c| c == '-' || c == '_');
    if trimmed.is_empty() {
        format!("{short_oid}.patch")
    } else {
        format!("{short_oid}-{trimmed}.patch")
    }
}

/// 将指定提交导出为标准邮箱格式补丁文件（`git format-patch -1 <oid> --stdout`）
pub fn export_commit_patch(repo_path: &Path, oid: &str, output_path: &Path) -> Result<usize> {
    let bytes = run_git_raw_bytes(repo_path, &["format-patch", "-1", oid, "--stdout"])?;
    if bytes.is_empty() {
        bail!("{}", crate::i18n::s().patch_err_empty_export);
    }
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).with_context(|| {
            crate::i18n::fmt1(
                crate::i18n::s().cli_err_create_dir_fmt,
                &parent.display().to_string(),
            )
        })?;
    }
    std::fs::write(output_path, &bytes).with_context(|| {
        crate::i18n::fmt1(
            crate::i18n::s().cli_err_write_file_fmt,
            &output_path.display().to_string(),
        )
    })?;
    Ok(bytes.len())
}

/// 将当前工作区更改（全部已跟踪更改或仅暂存区）导出为 `.patch` 文件
pub fn export_working_tree_patch(
    repo_path: &Path,
    staged_only: bool,
    output_path: &Path,
) -> Result<usize> {
    let bytes = if staged_only {
        run_git_raw_bytes(repo_path, &["diff", "--cached", "--binary"])?
    } else {
        // 优先相对 HEAD 导出（包含已暂存 + 未暂存更改）；若仓库尚未首次提交则回退为 git diff
        match run_git_raw_bytes(repo_path, &["diff", "HEAD", "--binary"]) {
            Ok(b) => b,
            Err(_) => run_git_raw_bytes(repo_path, &["diff", "--binary"])?,
        }
    };
    if bytes.is_empty() {
        bail!("{}", crate::i18n::s().patch_err_empty_export);
    }
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).with_context(|| {
            crate::i18n::fmt1(
                crate::i18n::s().cli_err_create_dir_fmt,
                &parent.display().to_string(),
            )
        })?;
    }
    std::fs::write(output_path, &bytes).with_context(|| {
        crate::i18n::fmt1(
            crate::i18n::s().cli_err_write_file_fmt,
            &output_path.display().to_string(),
        )
    })?;
    Ok(bytes.len())
}

/// 从外部 `.patch` / `.diff` 文件应用补丁（`git apply`），支持预检、三方合并回退与仅暂存区应用
pub fn apply_patch_file(
    repo_path: &Path,
    patch_path: &Path,
    check_only: bool,
    three_way: bool,
    cached: bool,
) -> Result<String> {
    let path_str = patch_path.to_string_lossy();
    let mut args: Vec<&str> = vec!["apply"];
    if check_only {
        args.push("--check");
    }
    if three_way {
        args.push("--3way");
    }
    if cached {
        args.push("--cached");
    }
    args.push(path_str.as_ref());
    run_git(repo_path, &args)
}

/// 使用 `git am` 将邮箱格式 `.patch` 文件作为提交直接导入（保留原作者与提交说明）
pub fn am_patch_file(repo_path: &Path, patch_path: &Path, three_way: bool) -> Result<String> {
    let path_str = patch_path.to_string_lossy();
    let mut args: Vec<&str> = vec!["am"];
    if three_way {
        args.push("--3way");
    }
    args.push(path_str.as_ref());
    run_git(repo_path, &args)
}

/// 仓库级 Git 配置快照（区分本地覆写值与全局继承值，附带对象库占用摘要）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoConfigSnapshot {
    pub local_user_name: Option<String>,
    pub global_user_name: Option<String>,
    pub local_user_email: Option<String>,
    pub global_user_email: Option<String>,
    pub local_autocrlf: Option<String>,
    pub global_autocrlf: Option<String>,
    pub local_pull_rebase: Option<String>,
    pub global_pull_rebase: Option<String>,
    pub local_fetch_prune: Option<String>,
    pub global_fetch_prune: Option<String>,
    pub local_gpgsign: Option<String>,
    pub global_gpgsign: Option<String>,
    pub objects_summary: String,
}

fn read_git_config_value(repo_path: &Path, scope_flag: &str, key: &str) -> Option<String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .args(["config", scope_flag, "--get", key])
        .env("GIT_TERMINAL_PROMPT", "0");

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if val.is_empty() { None } else { Some(val) }
}

/// 读取当前仓库的本地配置与全局继承值，以及 `git count-objects -vH` 空间摘要
pub fn read_repo_config_snapshot(repo_path: &Path) -> Result<RepoConfigSnapshot> {
    let objects_raw = run_git_quiet(repo_path, &["count-objects", "-vH"]).unwrap_or_default();
    let objects_summary = format_count_objects_summary(&objects_raw);

    Ok(RepoConfigSnapshot {
        local_user_name: read_git_config_value(repo_path, "--local", "user.name"),
        global_user_name: read_git_config_value(repo_path, "--global", "user.name"),
        local_user_email: read_git_config_value(repo_path, "--local", "user.email"),
        global_user_email: read_git_config_value(repo_path, "--global", "user.email"),
        local_autocrlf: read_git_config_value(repo_path, "--local", "core.autocrlf"),
        global_autocrlf: read_git_config_value(repo_path, "--global", "core.autocrlf"),
        local_pull_rebase: read_git_config_value(repo_path, "--local", "pull.rebase"),
        global_pull_rebase: read_git_config_value(repo_path, "--global", "pull.rebase"),
        local_fetch_prune: read_git_config_value(repo_path, "--local", "fetch.prune"),
        global_fetch_prune: read_git_config_value(repo_path, "--global", "fetch.prune"),
        local_gpgsign: read_git_config_value(repo_path, "--local", "commit.gpgsign"),
        global_gpgsign: read_git_config_value(repo_path, "--global", "commit.gpgsign"),
        objects_summary,
    })
}

fn format_count_objects_summary(raw: &str) -> String {
    let mut map: HashMap<&str, &str> = HashMap::new();
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once(':') {
            map.insert(k.trim(), v.trim());
        }
    }
    let loose = map.get("count").copied().unwrap_or("0");
    let loose_size = map.get("size").copied().unwrap_or("0 bytes");
    let packs = map.get("packs").copied().unwrap_or("0");
    let pack_size = map.get("size-pack").copied().unwrap_or("0 bytes");
    crate::i18n::fmt4(
        crate::i18n::s().repo_cfg_objects_summary_fmt,
        loose,
        loose_size,
        packs,
        pack_size,
    )
}

/// 写入或清除仓库级（`--local`）Git 配置项；`value` 为 `None` 或空白时执行 `--unset-all` 以回退全局继承
pub fn set_or_unset_local_config(repo_path: &Path, key: &str, value: Option<&str>) -> Result<()> {
    let cleaned = value.map(str::trim).filter(|s| !s.is_empty());
    if let Some(val) = cleaned {
        run_git(repo_path, &["config", "--local", key, val])?;
        return Ok(());
    }

    // 清除本地覆写：若原本未设置（git 返回退出码 5），视为成功无需报错
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .args(["config", "--local", "--unset-all", key])
        .env("GIT_TERMINAL_PROMPT", "0");

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().with_context(|| {
        crate::i18n::fmt1(crate::i18n::s().cli_err_exec_git_fmt, "config --unset-all")
    })?;
    if out.status.success() || out.status.code() == Some(5) {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    bail!("{stderr}");
}

/// 执行 `git gc` 清理松散对象与压缩仓库体积
pub fn run_git_gc(repo_path: &Path, prune_now: bool) -> Result<String> {
    if prune_now {
        run_git(repo_path, &["gc", "--prune=now"])
    } else {
        run_git(repo_path, &["gc"])
    }
}

#[cfg(test)]
mod tests {
    use super::{
        RebaseTodoAction, build_git_pathspec, build_rebase_todo_script, delete_remote_branch_args,
        escape_extended_regex, explorer_full_path, explorer_select_arg, fetch_args,
        infer_repo_name_from_url, parse_rebase_commits_output, pull_args, push_args,
    };
    use std::path::Path;

    #[test]
    fn test_build_git_pathspec_supports_filename_subpath_and_case_insensitive() {
        assert_eq!(
            build_git_pathspec("ExcelUtil.java"),
            ":(icase)*ExcelUtil.java*"
        );
        assert_eq!(
            build_git_pathspec(r"workorder\list.html"),
            ":(icase)*workorder/list.html*"
        );
        assert_eq!(build_git_pathspec("src/ui"), ":(icase)*src/ui*");
        assert_eq!(
            build_git_pathspec("*.java"),
            ":(icase,glob)**/*.java"
        );
        assert_eq!(
            build_git_pathspec("src/*.rs"),
            ":(icase,glob)**/src/*.rs"
        );
        assert_eq!(
            build_git_pathspec(":(icase)foo.rs"),
            ":(icase)foo.rs"
        );
        assert_eq!(build_git_pathspec("./"), "");
        assert_eq!(build_git_pathspec("."), "");
    }

    #[test]
    fn test_search_commits_advanced_matches_nested_paths_and_literal_code() {
        let base = std::env::temp_dir().join(format!(
            "tine_search_adv_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        super::init_repo(&repo).unwrap();
        super::run_git(&repo, &["config", "user.name", "Tester"]).unwrap();
        super::run_git(&repo, &["config", "user.email", "tester@example.com"]).unwrap();
        super::run_git(&repo, &["checkout", "-B", "main"]).unwrap();
        let commit_file = |rel: &str, content: &str, msg: &str| {
            let path = repo.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, content).unwrap();
            super::run_git(&repo, &["add", rel]).unwrap();
            super::run_git(&repo, &["commit", "-m", msg]).unwrap();
            super::run_git(&repo, &["rev-parse", "HEAD"])
                .unwrap()
                .trim()
                .to_string()
        };
        let root_java = commit_file("ExcelUtil.java", "class ExcelUtil {}\n", "root java");
        let nested_java = commit_file("a/ExcelUtil.java", "class Nested {}\n", "nested java");
        let nested_html = commit_file(
            "src/workorder/list.html",
            "<html></html>\n",
            "nested html",
        );
        let nested_ui = commit_file("src/ui/main.rs", "fn main() {}\n", "nested ui");
        let code_commit = commit_file(
            "code.txt",
            "call importData(list.html) here\n",
            "call literal",
        );

        // 通配符 *.java 应同时覆盖根目录与任意子目录
        let java_hits = super::search_commits_advanced(
            &repo,
            Some("*.java"),
            None,
            None,
            false,
            50,
        )
        .unwrap();
        assert!(java_hits.contains(&root_java));
        assert!(java_hits.contains(&nested_java));
        assert!(!java_hits.contains(&code_commit));

        // 文件名大小写不敏感
        let name_hits = super::search_commits_advanced(
            &repo,
            Some("excelutil.java"),
            None,
            None,
            false,
            50,
        )
        .unwrap();
        assert!(name_hits.contains(&root_java));
        assert!(name_hits.contains(&nested_java));
        assert!(!name_hits.contains(&nested_html));

        // 目录前缀路径应命中该目录下所有文件，而非要求文件名以目录名开头
        let dir_hits = super::search_commits_advanced(
            &repo,
            Some("src/ui"),
            None,
            None,
            false,
            50,
        )
        .unwrap();
        assert_eq!(dir_hits, vec![nested_ui]);

        // 代码字面量中的 . 与 () 需转义，且忽略大小写
        let code_hits = super::search_commits_advanced(
            &repo,
            None,
            Some("importData(list.html)"),
            None,
            false,
            50,
        )
        .unwrap();
        assert_eq!(code_hits, vec![code_commit.clone()]);

        // 正则模式原样传递
        let regex_hits = super::search_commits_advanced(
            &repo,
            None,
            Some("importdata\\(list\\.html\\)"),
            None,
            true,
            50,
        )
        .unwrap();
        assert_eq!(regex_hits, vec![code_commit]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_escape_extended_regex_escapes_literal_code_symbols() {
        assert_eq!(
            escape_extended_regex("importData(list.html)"),
            r"importData\(list\.html\)"
        );
        assert_eq!(escape_extended_regex("a[0]+b?"), r"a\[0\]\+b\?");
    }

    #[test]
    fn test_infer_repo_name_from_url() {
        assert_eq!(infer_repo_name_from_url("git@host:org/my-repo.git"), "my-repo");
        assert_eq!(infer_repo_name_from_url("ssh://host/org/tine.git"), "tine");
        assert_eq!(infer_repo_name_from_url("D:\\Code\\demo-repo\\"), "demo-repo");
        assert_eq!(infer_repo_name_from_url("   "), "");
    }

    #[test]
    fn test_git_activity_log_recording() {
        super::record_git_activity(
            Some(Path::new("D:\\Code\\Tine")),
            "git status --short".to_string(),
            12,
            true,
            "M src/main.rs",
        );
        let logs = super::recent_git_activity_logs();
        assert!(logs
            .iter()
            .any(|e| e.repo_name == "Tine" && e.command == "git status --short" && e.success));
    }

    #[test]
    fn test_explorer_full_path_normalizes_git2_forward_slashes() {
        let full = explorer_full_path(Path::new("D:/Code/my repo/"), "src/ui/main.rs");
        assert_eq!(full, r"D:\Code\my repo\src\ui\main.rs");
        assert!(!full.contains('/'));
    }

    #[test]
    fn test_explorer_full_path_strips_verbatim_prefix() {
        let full = explorer_full_path(Path::new(r"\\?\D:\Code\repo\"), "src/a.rs");
        assert_eq!(full, r"D:\Code\repo\src\a.rs");
    }

    #[test]
    fn test_explorer_select_arg_quotes_only_path_after_comma() {
        let arg = explorer_select_arg(r"D:\Code\my repo\src\a b.txt");
        assert_eq!(arg, r#"/select,"D:\Code\my repo\src\a b.txt""#);
        assert!(!arg.starts_with('"'));
    }

    #[test]
    fn test_push_args_sets_tracking_for_branch_mapping() {
        assert_eq!(
            push_args("feature/a", "origin", "feature/a", true, false, false),
            vec!["push", "-u", "origin", "feature/a:feature/a"]
        );
    }

    #[test]
    fn test_push_args_supports_renamed_target_tags_and_force_with_lease() {
        assert_eq!(
            push_args("main", "upstream", "trunk", false, true, true),
            vec![
                "push",
                "--tags",
                "--force-with-lease",
                "upstream",
                "main:trunk"
            ]
        );
    }

    #[test]
    fn test_fetch_args_single_remote_and_all() {
        assert_eq!(
            fetch_args(Some("origin"), false),
            vec!["fetch", "--prune", "origin"]
        );
        assert_eq!(
            fetch_args(Some("origin"), true),
            vec!["fetch", "--all", "--prune"]
        );
        assert_eq!(fetch_args(None, false), vec!["fetch", "--all", "--prune"]);
    }

    #[test]
    fn test_pull_args_with_rebase_and_autostash() {
        assert_eq!(
            pull_args("origin", "master", false, false),
            vec!["pull", "origin", "master"]
        );
        assert_eq!(
            pull_args("origin", "master", true, true),
            vec!["pull", "--rebase", "--autostash", "origin", "master"]
        );
        assert_eq!(
            pull_args("upstream", "dev", false, true),
            vec!["pull", "--autostash", "upstream", "dev"]
        );
    }

    #[test]
    fn test_delete_remote_branch_args() {
        assert_eq!(
            delete_remote_branch_args("origin", "feature/old"),
            vec!["push", "origin", "--delete", "feature/old"]
        );
    }

    #[test]
    fn test_parse_rebase_commits_and_build_todo_script() {
        let raw = "aaa1111\x1faaa1111\x1fAlice\x1ffeat: first commit\n\nbody line\x1ebbb2222\x1fbbb2222\x1fBob\x1ffix: second\x1e";
        let mut entries = parse_rebase_commits_output(raw);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].oid, "aaa1111");
        assert_eq!(entries[0].author, "Alice");
        assert!(entries[0].original_message.contains("body line"));

        entries[0].action = RebaseTodoAction::Reword;
        entries[0].new_message = Some("feat: 改写后的说明".to_string());
        entries[1].action = RebaseTodoAction::Squash;

        let tmp = std::env::temp_dir().join(format!("tine_test_rebase_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let script = build_rebase_todo_script(&entries, &tmp).unwrap();
        assert!(script.contains("pick aaa1111 feat: first commit"));
        assert!(script.contains("exec git commit --amend -F '"));
        assert!(script.contains("squash bbb2222 fix: second"));
        let saved = std::fs::read_to_string(tmp.join("msg_0.txt")).unwrap();
        assert_eq!(saved, "feat: 改写后的说明");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_remote_url_web_and_protocol_conversion() {
        let https_url = concat!("https://", "example.com/owner/repo");
        let https_git = concat!("https://", "example.com/owner/repo.git");
        let ssh_url = "git@example.com:owner/repo.git";
        assert_eq!(super::remote_url_to_web_url(ssh_url).as_deref(), Some(https_url));
        assert_eq!(super::remote_url_to_web_url(https_git).as_deref(), Some(https_url));
        let expected_commit = format!("{https_url}/commit/abc1234");
        assert_eq!(
            super::remote_commit_web_url(ssh_url, "abc1234").as_deref(),
            Some(expected_commit.as_str())
        );
        assert_eq!(
            super::remote_commit_web_url(https_git, "abc1234").as_deref(),
            Some(expected_commit.as_str())
        );
        let bb_ssh = "git@bitbucket.local:owner/repo.git";
        let bb_expected = concat!("https://", "bitbucket.local", "/owner/repo/commits/abc1234");
        assert_eq!(
            super::remote_commit_web_url(bb_ssh, "abc1234").as_deref(),
            Some(bb_expected)
        );
        let ssh_with_port = "ssh://git@example.com:2222/owner/repo.git";
        assert_eq!(
            super::remote_commit_web_url(ssh_with_port, "abc1234").as_deref(),
            Some(expected_commit.as_str())
        );
        // 自建 HTTP 纯 IP / 带端口 Gitea 仓库应保留 http 协议，不可强转 https
        let http_ip_url = concat!("http://", "192.0.2.10", "/gitea/demo.git");
        let http_ip_web = concat!("http://", "192.0.2.10", "/gitea/demo");
        let http_ip_commit = concat!("http://", "192.0.2.10", "/gitea/demo/commit/8248e7f");
        assert_eq!(
            super::remote_url_to_web_url(http_ip_url).as_deref(),
            Some(http_ip_web)
        );
        assert_eq!(
            super::remote_commit_web_url(http_ip_url, "8248e7f").as_deref(),
            Some(http_ip_commit)
        );
        let http_ip_port_url = concat!("http://", "user:pass@192.0.2.10:3000", "/team/app.git");
        let http_ip_port_commit = concat!("http://", "192.0.2.10:3000", "/team/app/commit/deadbeef");
        assert_eq!(
            super::remote_commit_web_url(http_ip_port_url, "deadbeef").as_deref(),
            Some(http_ip_port_commit)
        );
        assert_eq!(
            super::remote_commit_web_url("git@ssh.dev.azure.com:v3/org/proj/repo", "abc1234"),
            None
        );
        assert_eq!(super::remote_commit_web_url(ssh_url, "  "), None);
        let mut remotes = std::collections::BTreeMap::new();
        remotes.insert("backup".to_string(), bb_ssh.to_string());
        remotes.insert("upstream".to_string(), ssh_url.to_string());
        let expected_preferred = format!("{https_url}/commit/deadbeef");
        assert_eq!(
            super::preferred_commit_web_url(&remotes, "deadbeef").as_deref(),
            Some(expected_preferred.as_str())
        );
        remotes.insert("origin".to_string(), bb_ssh.to_string());
        let bb_deadbeef = concat!("https://", "bitbucket.local", "/owner/repo/commits/deadbeef");
        assert_eq!(
            super::preferred_commit_web_url(&remotes, "deadbeef").as_deref(),
            Some(bb_deadbeef)
        );
        assert_eq!(
            super::toggle_remote_url_protocol(https_url),
            Some((ssh_url.to_string(), "SSH"))
        );
        assert_eq!(
            super::toggle_remote_url_protocol(ssh_url),
            Some((https_url.to_string(), "HTTPS"))
        );
        assert_eq!(super::detect_remote_protocol(https_url), Some("HTTPS"));
        assert_eq!(super::detect_remote_protocol(ssh_url), Some("SSH"));
    }

    #[test]
    fn test_parse_worktree_list_porcelain() {
        let sample = "worktree D:/Code/Tine\nHEAD aaaa1111bbbb2222\nbranch refs/heads/main\n\nworktree D:/Code/Tine-feat\nHEAD cccc3333dddd4444\nbranch refs/heads/feat/worktree\nlocked 正在开发中\n\nworktree D:/Code/Tine-detached\nHEAD eeee5555ffff6666\ndetached\nprunable gitdir file points to non-existent location\n";
        let list = super::parse_worktree_list_porcelain(sample);
        assert_eq!(list.len(), 3);

        assert!(list[0].is_main);
        assert_eq!(list[0].name, "Tine");
        assert_eq!(list[0].branch.as_deref(), Some("main"));
        assert_eq!(list[0].head_oid.as_deref(), Some("aaaa1111bbbb2222"));
        assert!(!list[0].is_locked);

        assert!(!list[1].is_main);
        assert_eq!(list[1].name, "Tine-feat");
        assert_eq!(list[1].branch.as_deref(), Some("feat/worktree"));
        assert!(list[1].is_locked);
        assert_eq!(list[1].lock_reason.as_deref(), Some("正在开发中"));

        assert!(!list[2].is_main);
        assert!(list[2].is_detached);
        assert!(list[2].branch.is_none());
        assert!(list[2].is_prunable);
        assert_eq!(
            list[2].prunable_reason.as_deref(),
            Some("gitdir file points to non-existent location")
        );
    }

    #[test]
    fn test_worktree_and_batch_commit_lifecycle() {
        let base = std::env::temp_dir().join(format!("tine_wt_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let main_dir = base.join("repo");
        let wt_dir = base.join("repo-wt");
        super::init_repo(&main_dir).unwrap();
        super::run_git(&main_dir, &["config", "user.name", "Tester"]).unwrap();
        super::run_git(&main_dir, &["config", "user.email", "tester@example.com"]).unwrap();
        std::fs::write(main_dir.join("a.txt"), "v1\n").unwrap();
        super::stage_all(&main_dir).unwrap();
        super::run_git(&main_dir, &["commit", "-m", "init"]).unwrap();

        // 创建新分支工作树 -> 列表 -> 锁定 -> 解锁 -> 移除
        super::worktree_add(&main_dir, &wt_dir, None, Some("feat/wt"), Some("HEAD"), false).unwrap();
        let list = super::list_worktrees(&main_dir).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].is_main);
        assert_eq!(list[1].branch.as_deref(), Some("feat/wt"));

        let wt_str = wt_dir.to_string_lossy().to_string();
        super::worktree_lock(&main_dir, &wt_str, Some("测试锁定")).unwrap();
        let locked_list = super::list_worktrees(&main_dir).unwrap();
        assert!(locked_list[1].is_locked);
        assert_eq!(locked_list[1].lock_reason.as_deref(), Some("测试锁定"));

        super::worktree_unlock(&main_dir, &wt_str).unwrap();
        super::worktree_remove(&main_dir, &wt_str, false).unwrap();
        let after_rm = super::list_worktrees(&main_dir).unwrap();
        assert_eq!(after_rm.len(), 1);

        // 批量 cherry-pick & revert 验证
        super::run_git(&main_dir, &["checkout", "-b", "topic"]).unwrap();
        std::fs::write(main_dir.join("b.txt"), "b\n").unwrap();
        super::stage_all(&main_dir).unwrap();
        super::run_git(&main_dir, &["commit", "-m", "add b"]).unwrap();
        let oid1 = super::run_git(&main_dir, &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(main_dir.join("c.txt"), "c\n").unwrap();
        super::stage_all(&main_dir).unwrap();
        super::run_git(&main_dir, &["commit", "-m", "add c"]).unwrap();
        let oid2 = super::run_git(&main_dir, &["rev-parse", "HEAD"]).unwrap();

        let default_branch = list[0].branch.clone().unwrap();
        super::run_git(&main_dir, &["checkout", &default_branch]).unwrap();
        super::cherry_pick_commits(&main_dir, &[oid1, oid2]).unwrap();
        assert!(main_dir.join("b.txt").exists());
        assert!(main_dir.join("c.txt").exists());

        let cp2 = super::run_git(&main_dir, &["rev-parse", "HEAD"]).unwrap();
        let cp1 = super::run_git(&main_dir, &["rev-parse", "HEAD~1"]).unwrap();
        super::revert_commits(&main_dir, &[cp2, cp1]).unwrap();
        assert!(!main_dir.join("b.txt").exists());
        assert!(!main_dir.join("c.txt").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_parse_worktree_porcelain_bare_locked_no_reason_and_no_trailing_blank() {
        let raw = "worktree /srv/repo.git\nbare\n\nworktree D:/wt locked-dir\nHEAD 1111222233334444\ndetached\nlocked";
        let list = super::parse_worktree_list_porcelain(raw);
        assert_eq!(list.len(), 2);
        assert!(list[0].is_bare);
        assert!(list[0].is_main);
        assert!(list[0].head_oid.is_none());
        assert!(list[1].is_locked);
        assert!(list[1].lock_reason.is_none());
        assert!(list[1].is_detached);
        assert_eq!(list[1].name, "wt locked-dir");
    }

    #[test]
    fn test_worktree_existing_branch_detach_and_prune_modes() {
        let base = std::env::temp_dir().join(format!(
            "tine_wt_modes_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let main_dir = base.join("main");
        super::init_repo(&main_dir).unwrap();
        super::run_git(&main_dir, &["config", "user.name", "Tester"]).unwrap();
        super::run_git(&main_dir, &["config", "user.email", "tester@example.com"]).unwrap();
        super::run_git(&main_dir, &["checkout", "-B", "main"]).unwrap();
        std::fs::write(main_dir.join("a.txt"), "init\n").unwrap();
        super::stage_all(&main_dir).unwrap();
        super::run_git(&main_dir, &["commit", "-m", "init"]).unwrap();
        super::run_git(&main_dir, &["branch", "feat/existing"]).unwrap();

        let existing_wt = base.join("wt-existing");
        super::worktree_add(
            &main_dir,
            &existing_wt,
            Some("feat/existing"),
            None,
            None,
            false,
        )
        .unwrap();
        let list = super::list_worktrees(&main_dir).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].branch.as_deref(), Some("feat/existing"));

        // 已被其它工作树检出的分支再次检出会失败，且本次新建的目标目录会被回收
        let dup_target = base.join("wt-dup");
        let dup_res = super::worktree_add(
            &main_dir,
            &dup_target,
            Some("feat/existing"),
            None,
            None,
            false,
        );
        assert!(dup_res.is_err());
        assert!(!dup_target.exists(), "失败创建的残留空目标目录应被清理");

        let det_wt = base.join("wt-detached");
        super::worktree_add(&main_dir, &det_wt, None, None, Some("HEAD"), true).unwrap();
        let with_det = super::list_worktrees(&main_dir).unwrap();
        let det_info = with_det.iter().find(|w| w.is_detached).unwrap();
        assert!(det_info.branch.is_none());
        assert!(det_info.head_oid.is_some());

        super::worktree_remove(&main_dir, &existing_wt.to_string_lossy(), false).unwrap();
        super::worktree_remove(&main_dir, &det_wt.to_string_lossy(), false).unwrap();
        assert_eq!(super::list_worktrees(&main_dir).unwrap().len(), 1);

        let prune_wt = base.join("wt-prune");
        super::worktree_add(&main_dir, &prune_wt, None, Some("feat/prune"), Some("HEAD"), false)
            .unwrap();
        std::fs::remove_dir_all(&prune_wt).unwrap();
        let missing_list = super::list_worktrees(&main_dir).unwrap();
        assert!(missing_list.iter().any(|w| w.is_prunable));
        super::worktree_prune(&main_dir).unwrap();
        let pruned = super::list_worktrees(&main_dir).unwrap();
        assert_eq!(pruned.len(), 1);
        assert!(!pruned.iter().any(|w| w.is_prunable));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_batch_cherry_pick_conflict_leaves_partial_state_for_reload() {
        let base = std::env::temp_dir().join(format!(
            "tine_cp_conflict_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let main_dir = base.join("main");
        super::init_repo(&main_dir).unwrap();
        super::run_git(&main_dir, &["config", "user.name", "Tester"]).unwrap();
        super::run_git(&main_dir, &["config", "user.email", "tester@example.com"]).unwrap();
        super::run_git(&main_dir, &["checkout", "-B", "main"]).unwrap();
        std::fs::write(main_dir.join("f.txt"), "base\n").unwrap();
        super::stage_all(&main_dir).unwrap();
        super::run_git(&main_dir, &["commit", "-m", "base"]).unwrap();

        super::run_git(&main_dir, &["checkout", "-b", "topic"]).unwrap();
        std::fs::write(main_dir.join("g.txt"), "clean first\n").unwrap();
        super::stage_all(&main_dir).unwrap();
        super::run_git(&main_dir, &["commit", "-m", "add g"]).unwrap();
        let oid1 = super::run_git(&main_dir, &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(main_dir.join("f.txt"), "topic\n").unwrap();
        super::stage_all(&main_dir).unwrap();
        super::run_git(&main_dir, &["commit", "-m", "topic f"]).unwrap();
        let oid2 = super::run_git(&main_dir, &["rev-parse", "HEAD"]).unwrap();

        super::run_git(&main_dir, &["checkout", "main"]).unwrap();
        std::fs::write(main_dir.join("f.txt"), "main\n").unwrap();
        super::stage_all(&main_dir).unwrap();
        super::run_git(&main_dir, &["commit", "-m", "main f"]).unwrap();

        assert!(super::cherry_pick_commits(&main_dir, &[oid1, oid2]).is_err());
        assert!(main_dir.join("g.txt").exists(), "首个提交已先被部分应用");

        let reader = crate::git::reader::GitReader::open(&main_dir).unwrap();
        assert_eq!(
            reader.operation_state(),
            crate::git::types::RepoOperationState::CherryPicking
        );
        let status = reader.load_working_tree_status().unwrap();
        assert!(status.conflicted.iter().any(|f| f.path == "f.txt"));
        drop(reader);

        super::cherry_pick_abort(&main_dir).unwrap();
        assert!(!main_dir.join("g.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_worktree_boundary_normalize_unc_and_root_paths() {
        assert_eq!(
            super::normalize_worktree_path(r"\\?\UNC\Server\Share\dir\"),
            r"\\Server\Share\dir"
        );
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                super::normalize_worktree_path(r"\\?\C:\Code\Tine\"),
                r"C:\Code\Tine"
            );
            assert_eq!(super::normalize_worktree_path(r"C:\"), r"C:\");
            assert!(super::same_repo_path(
                std::path::Path::new(r"c:\Code\Tine\"),
                std::path::Path::new("C:/Code/Tine")
            ));
        }
    }

    #[test]
    fn test_worktree_boundary_add_invalid_mode_has_no_fs_side_effect() {
        let base = std::env::temp_dir().join(format!(
            "tine_wt_invalid_mode_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let target = base.join("new-parent").join("wt");

        let res = super::worktree_add(&base, &target, None, None, None, false);

        assert!(res.is_err(), "缺少分支/分离模式参数时必须报错");
        assert!(
            !base.exists(),
            "参数校验失败时不应在磁盘创建父目录：{}",
            base.display()
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_parse_blame_porcelain_and_previous_tracking() {
        let sample = concat!(
            "1111111111111111111111111111111111111111 1 1 2\n",
            "author Alice\n",
            "author-time 1700000000\n",
            "summary feat: initial logic\n",
            "previous 00000000000000000000000000000000000000aa old name.rs\n",
            "filename new name.rs\n",
            "\tfn main() {\n",
            "1111111111111111111111111111111111111111 2 2\n",
            "\t    println!(\"hi\");\n",
            "0000000000000000000000000000000000000000 3 3 1\n",
            "author Not Committed Yet\n",
            "author-time 1700000100\n",
            "summary Version of new name.rs from index\n",
            "filename new name.rs\n",
            "\t}\n"
        );
        let parsed = super::parse_blame_porcelain(sample);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].lineno, 1);
        assert_eq!(parsed[0].short_oid, "1111111");
        assert_eq!(parsed[0].author, "Alice");
        assert_eq!(parsed[0].summary, "feat: initial logic");
        assert_eq!(
            parsed[0].previous_oid.as_deref(),
            Some("00000000000000000000000000000000000000aa")
        );
        assert_eq!(parsed[0].previous_path.as_deref(), Some("old name.rs"));
        assert!(parsed[0].is_group_start);
        assert!(!parsed[0].date_str.is_empty());
        assert_eq!(parsed[0].content, "fn main() {");

        // 第二行复用同一提交缓存元数据且 is_group_start 为 false
        assert_eq!(parsed[1].author, "Alice");
        assert_eq!(parsed[1].summary, "feat: initial logic");
        assert!(!parsed[1].is_group_start);
        assert_eq!(parsed[1].content, "    println!(\"hi\");");

        // 第三行为未提交更改
        assert_eq!(parsed[2].short_oid, crate::i18n::s().cli_blame_uncommitted_short);
        assert!(parsed[2].is_group_start);
    }

    #[test]
    fn test_parse_blame_porcelain_uncommitted_boundary_and_sha256() {
        let sha256_oid = "a".repeat(64);
        let sample = format!(
            "{sha256_oid} 5 1 1\n\
             author Bob\n\
             author-time 1700000000\n\
             summary sha256 commit\n\
             filename 中文 文件.rs\n\
             \t内容行\n\
             bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb 8 2 1\n\
             author Boundary Author\n\
             author-time 1700000000\n\
             summary boundary commit\n\
             previous cccccccccccccccccccccccccccccccccccccccc parent.rs\n\
             boundary\n\
             filename old parent.rs\n\
             \t\n\
             0000000000000000000000000000000000000000 1 3 1\n\
             author Not Committed Yet\n\
             author-time 1700000100\n\
             summary Version of 中文 文件.rs from 中文 文件.rs\n\
             previous dddddddddddddddddddddddddddddddddddddddd 中文 文件.rs\n\
             filename 中文 文件.rs\n\
             \t本地修改\n"
        );
        let parsed = super::parse_blame_porcelain(&sample);
        assert_eq!(parsed.len(), 3);

        // 64 位 SHA-256 OID 应被识别，短 SHA 仍取前 7 位
        assert_eq!(parsed[0].oid, sha256_oid);
        assert_eq!(parsed[0].short_oid, "aaaaaaa");
        assert_eq!(parsed[0].orig_lineno, 5);
        assert!(!parsed[0].is_uncommitted);
        assert_eq!(parsed[0].author, "Bob");
        assert_eq!(parsed[0].content, "内容行");

        // 边界提交不提供「穿透上一版」，空行内容保持为空字符串
        assert!(parsed[1].previous_oid.is_none());
        assert!(parsed[1].previous_path.is_none());
        assert_eq!(parsed[1].content, "");

        // 未提交行使用中文归属文案，且不暴露 git 内部英文占位摘要与伪 previous
        assert_eq!(parsed[2].short_oid, crate::i18n::s().cli_blame_uncommitted_short);
        assert!(parsed[2].is_uncommitted);
        assert_eq!(parsed[2].author, crate::i18n::s().cli_blame_uncommitted_author);
        assert!(parsed[2].summary.is_empty());
        assert!(parsed[2].previous_oid.is_none());
        assert!(parsed[2].previous_path.is_none());
        assert_eq!(parsed[2].lineno, 3);
        assert_eq!(parsed[2].content, "本地修改");
    }

    #[test]
    fn test_blame_file_porcelain_real_git_and_binary_guard() {
        let base = std::env::temp_dir().join(format!("tine_blame_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo_dir = base.join("repo");
        super::init_repo(&repo_dir).unwrap();
        super::run_git(&repo_dir, &["config", "user.name", "Tester"]).unwrap();
        super::run_git(&repo_dir, &["config", "user.email", "tester@example.com"]).unwrap();
        super::run_git(&repo_dir, &["config", "core.autocrlf", "false"]).unwrap();

        let rel = "dir 子/中文 文件.rs";
        let abs = repo_dir.join("dir 子").join("中文 文件.rs");
        std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
        std::fs::write(&abs, "one\ntwo\nthree\n").unwrap();
        std::fs::write(repo_dir.join("bin.dat"), b"\x00\x01\xffbin\nline\n").unwrap();
        super::stage_all(&repo_dir).unwrap();
        super::run_git(&repo_dir, &["commit", "-m", "init"]).unwrap();
        let head_oid = super::run_git(&repo_dir, &["rev-parse", "HEAD"]).unwrap();
        let head_oid = head_oid.trim().to_string();

        // 工作区未提交修改：rev 为 None 时包含未提交行
        std::fs::write(&abs, "one\ntwo\nthree local\n").unwrap();
        let wt_blame = super::blame_file_porcelain(&repo_dir, rel, None, false).unwrap();
        assert_eq!(wt_blame.len(), 3);
        assert_eq!(wt_blame[0].content, "one");
        assert_eq!(wt_blame[2].author, crate::i18n::s().cli_blame_uncommitted_author);
        assert_eq!(wt_blame[2].content, "three local");

        // 指定提交时读取该提交版本内容，不受工作区修改影响
        let rev_blame =
            super::blame_file_porcelain(&repo_dir, rel, Some(head_oid.as_str()), true).unwrap();
        assert_eq!(rev_blame.len(), 3);
        assert_eq!(rev_blame[2].content, "three");
        assert_eq!(rev_blame[2].author, "Tester");

        // 二进制文件直接返回空列表，不把 NUL/控制字节送进文本视图
        let bin_wt = super::blame_file_porcelain(&repo_dir, "bin.dat", None, false).unwrap();
        assert!(bin_wt.is_empty(), "工作区二进制文件不应产生文本 Blame 行");
        let bin_rev =
            super::blame_file_porcelain(&repo_dir, "bin.dat", Some(head_oid.as_str()), false)
                .unwrap();
        assert!(bin_rev.is_empty(), "提交中的二进制文件不应产生文本 Blame 行");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_patch_export_import_and_repo_config_roundtrip() {
        assert_eq!(
            super::suggest_commit_patch_filename("a1b2c3d", "feat(ui): add patch dialog"),
            "a1b2c3d-feat-ui-add-patch-dialog.patch"
        );

        let base = std::env::temp_dir().join(format!(
            "gitloom_patch_cfg_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let repo_dir = base.join("repo");
        std::fs::create_dir_all(&repo_dir).unwrap();

        super::run_git(&repo_dir, &["init"]).unwrap();
        super::set_or_unset_local_config(&repo_dir, "user.name", Some("Alice Demo")).unwrap();
        super::set_or_unset_local_config(&repo_dir, "user.email", Some("alice@example.com"))
            .unwrap();
        super::set_or_unset_local_config(&repo_dir, "pull.rebase", Some("true")).unwrap();

        let snap = super::read_repo_config_snapshot(&repo_dir).unwrap();
        assert_eq!(snap.local_user_name.as_deref(), Some("Alice Demo"));
        assert_eq!(snap.local_user_email.as_deref(), Some("alice@example.com"));
        assert_eq!(snap.local_pull_rebase.as_deref(), Some("true"));

        // 清除本地覆写后应回到 None，再次清除（退出码 5）不应报错
        super::set_or_unset_local_config(&repo_dir, "pull.rebase", None).unwrap();
        super::set_or_unset_local_config(&repo_dir, "pull.rebase", None).unwrap();
        let snap2 = super::read_repo_config_snapshot(&repo_dir).unwrap();
        assert_eq!(snap2.local_pull_rebase, None);

        // 创建两次提交并导出第二次提交的 Patch
        std::fs::write(repo_dir.join("hello.txt"), "v1\n").unwrap();
        super::stage_all(&repo_dir).unwrap();
        super::run_git(&repo_dir, &["commit", "-m", "init"]).unwrap();

        std::fs::write(repo_dir.join("hello.txt"), "v1\nv2\n").unwrap();
        super::stage_all(&repo_dir).unwrap();
        super::run_git(&repo_dir, &["commit", "-m", "feat: add v2"]).unwrap();
        let head_oid = super::run_git(&repo_dir, &["rev-parse", "HEAD"])
            .unwrap()
            .trim()
            .to_string();

        let commit_patch = base.join("commit.patch");
        let n_bytes = super::export_commit_patch(&repo_dir, &head_oid, &commit_patch).unwrap();
        assert!(n_bytes > 0 && commit_patch.is_file());

        // 回退到父提交并用 git apply --check 与 git am 重新导入
        super::run_git(&repo_dir, &["reset", "--hard", "HEAD~1"]).unwrap();
        super::apply_patch_file(&repo_dir, &commit_patch, true, true, false).unwrap();
        super::am_patch_file(&repo_dir, &commit_patch, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(repo_dir.join("hello.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "v1\nv2\n"
        );

        // 工作区未提交更改导出 Patch -> 丢弃 -> git apply 恢复
        std::fs::write(repo_dir.join("hello.txt"), "v1\nv2\nv3\n").unwrap();
        let wt_patch = base.join("wt.patch");
        super::export_working_tree_patch(&repo_dir, false, &wt_patch).unwrap();
        super::run_git(&repo_dir, &["checkout", "--", "hello.txt"]).unwrap();
        super::apply_patch_file(&repo_dir, &wt_patch, false, true, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(repo_dir.join("hello.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "v1\nv2\nv3\n"
        );

        // 运行 git gc
        super::run_git_gc(&repo_dir, false).unwrap();

        let _ = std::fs::remove_dir_all(&base);
    }
}
