use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use directories::ProjectDirs;
use gpui_kit::*;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const DEFAULT_GITHUB_USER_AVATAR_TEMPLATE: &str = "https://github.com/{user}.png?size=64";
/// 下载失败后的冷却时间，避免每次 reload 重复请求无头像邮箱，同时允许临时网络故障后恢复
const MISSING_RETRY_INTERVAL: Duration = Duration::from_secs(10 * 60);

/// 8 种高辨识度、深浅主题下都清晰的柔和头像底色（用于网络头像尚未就绪或无头像时的回退）
const AVATAR_PALETTE: [u32; 8] = [
    0x3B82F6, // 蓝
    0x10B981, // 翠绿
    0xF59E0B, // 琥珀
    0x8B5CF6, // 紫罗兰
    0xEC4899, // 玫红
    0x06B6D4, // 青
    0xEF4444, // 珊瑚红
    0x6366F1, // 靛蓝
];

#[derive(Clone, Debug)]
enum AvatarEntry {
    Loading,
    Ready(PathBuf),
    Missing(Instant),
}

fn is_missing_stale(failed_at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(failed_at) >= MISSING_RETRY_INTERVAL
}

static AVATAR_CACHE: OnceLock<Mutex<HashMap<String, AvatarEntry>>> = OnceLock::new();

fn cache_map() -> &'static Mutex<HashMap<String, AvatarEntry>> {
    AVATAR_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 头像本地磁盘缓存目录：`%LOCALAPPDATA%\gitloom\GitLoom\cache\avatars`
pub fn avatar_cache_dir() -> Option<PathBuf> {
    let dirs = ProjectDirs::from("io", "gitloom", "GitLoom")?;
    Some(dirs.cache_dir().join("avatars"))
}

/// 按邮箱/用户名解析并缓存作者真实头像（支持 config.toml 配置的 Gravatar / GitHub 头像模板，以及本地缓存目录直接命中）
pub fn prefetch_avatars(
    authors: Vec<(String, String)>,
    gravatar_template: Option<String>,
    github_id_template: Option<String>,
    github_user_template: Option<String>,
) -> bool {
    let Some(cache_dir) = avatar_cache_dir() else {
        return false;
    };
    let _ = std::fs::create_dir_all(&cache_dir);

    let mut updated = false;
    for (_, email) in authors {
        let norm_email = email.trim().to_lowercase();
        if norm_email.is_empty() {
            continue;
        }
        let hash = md5_hex(norm_email.as_bytes());

        {
            let mut guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
            match guard.get(&hash) {
                Some(AvatarEntry::Ready(_)) | Some(AvatarEntry::Loading) => {
                    continue;
                }
                Some(AvatarEntry::Missing(failed_at)) => {
                    if !is_missing_stale(*failed_at, Instant::now()) {
                        continue;
                    }
                    guard.insert(hash.clone(), AvatarEntry::Loading);
                }
                None => {
                    if let Some(existing) = find_cached_image(&cache_dir, &hash) {
                        guard.insert(hash.clone(), AvatarEntry::Ready(existing));
                        updated = true;
                        continue;
                    }
                    guard.insert(hash.clone(), AvatarEntry::Loading);
                }
            }
        }

        let downloaded = fetch_avatar_to_disk(
            &cache_dir,
            &hash,
            &norm_email,
            gravatar_template.as_deref(),
            github_id_template.as_deref(),
            github_user_template.as_deref(),
        );
        let mut guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(path) = downloaded {
            guard.insert(hash, AvatarEntry::Ready(path));
            updated = true;
        } else {
            guard.insert(hash, AvatarEntry::Missing(Instant::now()));
        }
    }
    updated
}

/// 查询当前邮箱是否已有已缓存的真实头像路径
pub fn lookup_cached_avatar(email: &str) -> Option<PathBuf> {
    let norm = email.trim().to_lowercase();
    if norm.is_empty() {
        return None;
    }
    let hash = md5_hex(norm.as_bytes());
    let mut guard = cache_map().lock().unwrap_or_else(|e| e.into_inner());
    match guard.get(&hash) {
        Some(AvatarEntry::Ready(path)) => Some(path.clone()),
        Some(AvatarEntry::Loading) | Some(AvatarEntry::Missing(_)) => None,
        None => {
            if let Some(dir) = avatar_cache_dir() {
                if let Some(existing) = find_cached_image(&dir, &hash) {
                    guard.insert(hash, AvatarEntry::Ready(existing.clone()));
                    return Some(existing);
                }
            }
            None
        }
    }
}

/// 渲染作者头像：优先展示根据邮箱缓存的真实图片头像，未命中时回退为彩色首字母头像
pub fn render_author_avatar(name: &str, email: &str, size_px: f32) -> AnyElement {
    let radius = (size_px * 0.25).clamp(3.0, 8.0);
    if let Some(path) = lookup_cached_avatar(email) {
        return img(path)
            .w(px(size_px))
            .h(px(size_px))
            .flex_none()
            .rounded(px(radius))
            .object_fit(ObjectFit::Cover)
            .into_any_element();
    }

    let key = if email.is_empty() { name } else { email };
    let hash = key
        .bytes()
        .fold(5381u64, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u64));
    let bg = rgb(AVATAR_PALETTE[(hash as usize) % AVATAR_PALETTE.len()]);
    let initials = extract_initials(name);
    let font_px = (size_px * 0.5).clamp(9.0, 16.0);

    div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_none()
        .rounded(px(radius))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(0xFFFFFF))
        .text_size(px(font_px))
        .font_weight(FontWeight::SEMIBOLD)
        .child(initials)
        .into_any_element()
}

fn find_cached_image(cache_dir: &Path, hash: &str) -> Option<PathBuf> {
    for ext in ["png", "jpg", "webp", "gif"] {
        let p = cache_dir.join(format!("{hash}.{ext}"));
        if p.is_file() && std::fs::metadata(&p).is_ok_and(|m| m.len() > 100) {
            return Some(p);
        }
    }
    None
}

fn candidate_avatar_urls(
    hash: &str,
    norm_email: &str,
    gravatar_template: Option<&str>,
    github_id_template: Option<&str>,
    github_user_template: Option<&str>,
) -> Vec<String> {
    let mut candidate_urls: Vec<String> = Vec::new();

    // 1. GitHub noreply 邮箱直连（ID+USERNAME@users.noreply.github.com 或 USERNAME@users.noreply.github.com）
    //    未显式配置 github_user_template 时，noreply 用户名仍可使用内置地址；显式留空则禁用。
    //    不再按 Git 作者显示名猜 GitHub 用户名，避免同名账号导致张冠李戴。
    if let Some(local_part) = norm_email.strip_suffix("@users.noreply.github.com") {
        if let Some((id_str, _user)) = local_part.split_once('+') {
            if id_str.chars().all(|c| c.is_ascii_digit()) && !id_str.is_empty() {
                if let Some(tpl) = github_id_template.filter(|t| !t.trim().is_empty()) {
                    candidate_urls.push(tpl.replace("{id}", id_str));
                }
            }
        } else if !local_part.is_empty() {
            match github_user_template {
                Some(tpl) if tpl.trim().is_empty() => {}
                Some(tpl) => candidate_urls.push(tpl.replace("{user}", local_part)),
                None => candidate_urls
                    .push(DEFAULT_GITHUB_USER_AVATAR_TEMPLATE.replace("{user}", local_part)),
            }
        }
    }

    // 2. Gravatar 邮箱 MD5 模板（支持 Gmail 及绑定 Gravatar 的各类邮箱）
    if let Some(tpl) = gravatar_template.filter(|t| !t.trim().is_empty()) {
        candidate_urls.push(tpl.replace("{md5}", hash));
    }

    candidate_urls
}

fn fetch_avatar_to_disk(
    cache_dir: &Path,
    hash: &str,
    norm_email: &str,
    gravatar_template: Option<&str>,
    github_id_template: Option<&str>,
    github_user_template: Option<&str>,
) -> Option<PathBuf> {
    let candidate_urls = candidate_avatar_urls(
        hash,
        norm_email,
        gravatar_template,
        github_id_template,
        github_user_template,
    );

    let tmp_path = cache_dir.join(format!("{hash}.tmp"));
    for url in candidate_urls {
        if curl_download(&url, &tmp_path) {
            if let Some(ext) = detect_image_ext(&tmp_path) {
                let final_path = cache_dir.join(format!("{hash}.{ext}"));
                if std::fs::rename(&tmp_path, &final_path).is_ok() {
                    return Some(final_path);
                }
            }
            let _ = std::fs::remove_file(&tmp_path);
        }
    }
    None
}

fn curl_download(url: &str, dest: &Path) -> bool {
    let mut cmd = Command::new("curl.exe");
    cmd.args([
        "--silent",
        "--fail",
        "--location",
        "--max-time",
        "6",
        "-H",
        "User-Agent: GitLoom-Git-Client",
        "-o",
    ])
    .arg(dest)
    .arg(url);

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.status().is_ok_and(|s| s.success())
}

fn detect_image_ext(path: &Path) -> Option<&'static str> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 12 {
        return None;
    }
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

fn extract_initials(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "?".to_string();
    }
    let first = trimmed.chars().next().unwrap_or('?');
    if !first.is_ascii() {
        return first.to_string();
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() >= 2 {
        let a = parts[0].chars().next().unwrap_or('?');
        let b = parts[1].chars().next().unwrap_or('?');
        format!("{}{}", a.to_ascii_uppercase(), b.to_ascii_uppercase())
    } else {
        let uppers: Vec<char> = trimmed.chars().filter(|c| c.is_ascii_uppercase()).collect();
        if uppers.len() >= 2 {
            format!("{}{}", uppers[0], uppers[1])
        } else {
            trimmed
                .chars()
                .take(2)
                .collect::<String>()
                .to_ascii_uppercase()
        }
    }
}

/// 纯 Rust RFC 1321 MD5（用于计算 Gravatar 邮箱哈希与本地头像缓存文件名，零额外依赖）
pub fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20,
        5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }

        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }

        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut digest = [0u8; 16];
    digest[0..4].copy_from_slice(&a0.to_le_bytes());
    digest[4..8].copy_from_slice(&b0.to_le_bytes());
    digest[8..12].copy_from_slice(&c0.to_le_bytes());
    digest[12..16].copy_from_slice(&d0.to_le_bytes());

    let mut out = String::with_capacity(32);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{MISSING_RETRY_INTERVAL, candidate_avatar_urls, is_missing_stale, md5_hex};
    use std::time::Instant;

    #[test]
    fn test_missing_avatar_retry_respects_cooldown() {
        let failed_at = Instant::now();
        assert!(!is_missing_stale(failed_at, failed_at));
        assert!(is_missing_stale(failed_at, failed_at + MISSING_RETRY_INTERVAL));
    }

    #[test]
    fn test_md5_rfc1321() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(
            md5_hex(b"test@example.com"),
            "55502f40dc8b7c769880b10874abc9d0"
        );
    }

    #[test]
    fn test_candidate_urls_noreply_uses_builtin_user_template_by_default() {
        let urls = candidate_avatar_urls(
            "abc123",
            "yaoyanchen@users.noreply.github.com",
            Some("https://gravatar.com/avatar/{md5}?d=404"),
            Some("https://avatars.githubusercontent.com/u/{id}"),
            None,
        );
        assert_eq!(
            urls,
            vec![
                "https://github.com/yaoyanchen.png?size=64".to_string(),
                "https://gravatar.com/avatar/abc123?d=404".to_string(),
            ]
        );
    }

    #[test]
    fn test_candidate_urls_do_not_guess_author_name_and_honor_opt_out() {
        let gravatar = Some("https://gravatar.com/avatar/{md5}");
        assert_eq!(
            candidate_avatar_urls("abc", "tom@example.com", gravatar, None, None),
            vec!["https://gravatar.com/avatar/abc".to_string()]
        );
        assert_eq!(
            candidate_avatar_urls(
                "abc",
                "yaoyanchen@users.noreply.github.com",
                gravatar,
                None,
                Some("")
            ),
            vec!["https://gravatar.com/avatar/abc".to_string()]
        );
        assert_eq!(
            candidate_avatar_urls(
                "abc",
                "123+yaoyanchen@users.noreply.github.com",
                gravatar,
                Some(""),
                None
            ),
            vec!["https://gravatar.com/avatar/abc".to_string()]
        );
    }
}

