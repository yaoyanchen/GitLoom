use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 统一调用本机 `git.exe`（Windows 下附加 CREATE_NO_WINDOW 避免黑框闪烁，强制关闭路径八进制转义）
pub fn run_git(repo_path: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .with_context(|| format!("执行 git {} 失败，请确认本机已安装 git.exe", args.join(" ")))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if output.status.success() {
        Ok(if stdout.is_empty() { stderr } else { stdout })
    } else {
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("退出码 {:?}", output.status.code())
        };
        bail!("{detail}");
    }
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
                .with_context(|| format!("删除未跟踪目录失败: {}", full.display()))?;
        } else if full.exists() {
            std::fs::remove_file(&full)
                .with_context(|| format!("删除未跟踪文件失败: {}", full.display()))?;
        }
        Ok(format!("已删除未跟踪文件 {path}"))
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
                    .with_context(|| format!("删除未跟踪目录失败: {}", full.display()))?;
                removed_untracked += 1;
            } else if full.exists() {
                std::fs::remove_file(&full)
                    .with_context(|| format!("删除未跟踪文件失败: {}", full.display()))?;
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
    Ok(format!(
        "已还原 {} 个已跟踪文件，删除 {} 个未跟踪文件",
        tracked.len(),
        removed_untracked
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
    args.push("Tine stash");
    args.push("--");
    for p in paths {
        args.push(p.as_str());
    }
    run_git(repo_path, &args)
}

pub fn add_to_gitignore(repo_path: &Path, pattern: &str) -> Result<String> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        bail!("忽略规则不能为空");
    }
    let gitignore_path = repo_path.join(".gitignore");
    let mut content = if gitignore_path.exists() {
        std::fs::read_to_string(&gitignore_path)
            .with_context(|| format!("读取 {} 失败", gitignore_path.display()))?
    } else {
        String::new()
    };

    if content.lines().any(|line| line.trim() == pattern) {
        return Ok(format!("规则「{pattern}」已存在于 .gitignore"));
    }

    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(pattern);
    content.push('\n');

    std::fs::write(&gitignore_path, content)
        .with_context(|| format!("写入 {} 失败", gitignore_path.display()))?;
    Ok(format!("已添加到 .gitignore：{pattern}"))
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
        cmd.spawn().with_context(|| "打开资源管理器失败")?;
    }
    Ok(format!("已在资源管理器中打开 {}", full_path.display()))
}

pub fn commit(repo_path: &Path, subject: &str, body: &str) -> Result<String> {
    let subject = subject.trim();
    if subject.is_empty() {
        bail!("提交标题不能为空");
    }
    let body = body.trim();
    if body.is_empty() {
        run_git(repo_path, &["commit", "-m", subject])
    } else {
        run_git(repo_path, &["commit", "-m", subject, "-m", body])
    }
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
        bail!("分支名称不能为空");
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
        bail!("新分支名称不能为空");
    }
    run_git(repo_path, &["branch", "-m", old_name, new_name])
}

pub fn merge_branch(repo_path: &Path, branch: &str) -> Result<String> {
    run_git(repo_path, &["merge", branch])
}

pub fn rebase_branch(repo_path: &Path, onto: &str) -> Result<String> {
    run_git(repo_path, &["rebase", onto])
}

pub fn create_tag(repo_path: &Path, tag_name: &str, target: Option<&str>) -> Result<String> {
    let tag_name = tag_name.trim();
    if tag_name.is_empty() {
        bail!("标签名称不能为空");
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
    if name.is_empty() || url.is_empty() {
        bail!("请按「名称 地址」格式填写远程仓库（如 origin git@github.com:user/repo.git）");
    }
    run_git(repo_path, &["remote", "add", name, url])
}

pub fn checkout_commit(repo_path: &Path, oid: &str) -> Result<String> {
    run_git(repo_path, &["checkout", "--detach", oid])
}

pub fn cherry_pick(repo_path: &Path, oid: &str) -> Result<String> {
    run_git(repo_path, &["cherry-pick", oid])
}

pub fn revert_commit(repo_path: &Path, oid: &str) -> Result<String> {
    run_git(repo_path, &["revert", "--no-edit", oid])
}

pub fn reset_to_commit(repo_path: &Path, oid: &str, mode: &str) -> Result<String> {
    let flag = match mode {
        "soft" => "--soft",
        "hard" => "--hard",
        _ => "--mixed",
    };
    run_git(repo_path, &["reset", flag, oid])
}

#[cfg(test)]
mod tests {
    use super::{
        delete_remote_branch_args, explorer_full_path, explorer_select_arg, fetch_args, pull_args,
        push_args,
    };
    use std::path::Path;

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
}
