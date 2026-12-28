use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::git::types::DiffViewMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppThemeMode {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AppLanguage {
    #[default]
    System,
    ZhCn,
    EnUs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TabPosition {
    Top,
    #[default]
    Left,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub theme: AppThemeMode,
    #[serde(default)]
    pub language: AppLanguage,
    #[serde(default)]
    pub tab_position: TabPosition,
    /// 最近打开过的仓库路径历史（用于欢迎页最近列表与旧配置回退恢复，最多保留 12 条）
    #[serde(default)]
    pub recent_paths: Vec<PathBuf>,
    /// 上次实际打开着的仓库标签路径列表（`None` 表示旧配置未记录，回退按 `recent_paths` 恢复；
    /// `Some` 精确表示上次打开的标签集合，`Some(空)` 代表用户已关闭全部标签）
    #[serde(default)]
    pub open_repo_paths: Option<Vec<PathBuf>>,
    /// 上次激活的仓库路径（重启恢复标签后用于定位激活标签）
    #[serde(default)]
    pub active_repo_path: Option<PathBuf>,
    /// 后台定时自动抓取间隔（分钟，0 表示关闭）
    #[serde(default = "default_auto_fetch_minutes")]
    pub auto_fetch_interval_minutes: u64,
    /// 默认 Diff 视图模式（合并 / 分栏）
    #[serde(default)]
    pub default_diff_mode: DiffViewMode,
    /// 默认开启 Fork 风格 Diff 自动分块
    #[serde(default = "default_true")]
    pub default_auto_split_hunks: bool,
    /// 默认开启 Diff 自动换行
    #[serde(default)]
    pub default_diff_wrap_lines: bool,
    /// 默认忽略 Diff 空白字符差异
    #[serde(default)]
    pub default_ignore_whitespace: bool,
    #[serde(default = "default_window_width")]
    pub window_width: f32,
    #[serde(default = "default_window_height")]
    pub window_height: f32,
    /// 上次非最大化时的窗口左上角 X 坐标（逻辑像素）
    #[serde(default)]
    pub window_x: Option<f32>,
    /// 上次非最大化时的窗口左上角 Y 坐标（逻辑像素）
    #[serde(default)]
    pub window_y: Option<f32>,
    /// 上次退出或状态变更时窗口是否处于最大化状态
    #[serde(default)]
    pub window_maximized: bool,
    /// 命令面板最近执行过的命令 ID（按最近使用倒序排列，最多保留 12 条）
    #[serde(default)]
    pub recent_palette_commands: Vec<String>,
    /// 可选：Gravatar / Cravatar 头像 URL 模板（含 `{md5}` 占位符）
    #[serde(default = "default_avatar_gravatar_template")]
    pub avatar_gravatar_template: Option<String>,
    /// 可选：GitHub noreply 数字 ID 头像 URL 模板（含 `{id}` 占位符）
    #[serde(default = "default_avatar_github_id_template")]
    pub avatar_github_id_template: Option<String>,
    /// 可选：GitHub 用户名头像 URL 模板（含 `{user}` 占位符，仅用于 noreply 邮箱用户名；留空字符串可禁用内置地址）
    #[serde(default)]
    pub avatar_github_user_template: Option<String>,
}

fn default_avatar_gravatar_template() -> Option<String> {
    Some("https://gravatar.com/avatar/{md5}?s=64&d=404".to_string())
}

fn default_avatar_github_id_template() -> Option<String> {
    Some("https://avatars.githubusercontent.com/u/{id}?s=64&v=4".to_string())
}

fn default_auto_fetch_minutes() -> u64 {
    5
}

fn default_true() -> bool {
    true
}

fn default_window_width() -> f32 {
    1280.0
}

fn default_window_height() -> f32 {
    820.0
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: AppThemeMode::System,
            language: AppLanguage::System,
            tab_position: TabPosition::Left,
            recent_paths: Vec::new(),
            open_repo_paths: None,
            active_repo_path: None,
            auto_fetch_interval_minutes: default_auto_fetch_minutes(),
            default_diff_mode: DiffViewMode::Unified,
            default_auto_split_hunks: true,
            default_diff_wrap_lines: false,
            default_ignore_whitespace: false,
            window_width: default_window_width(),
            window_height: default_window_height(),
            window_x: None,
            window_y: None,
            window_maximized: false,
            recent_palette_commands: Vec::new(),
            avatar_gravatar_template: default_avatar_gravatar_template(),
            avatar_github_id_template: default_avatar_github_id_template(),
            avatar_github_user_template: None,
        }
    }
}

impl AppConfig {
    pub fn config_dir() -> Option<PathBuf> {
        ProjectDirs::from("io", "gitloom", "GitLoom").map(|dirs| dirs.config_dir().to_path_buf())
    }

    pub fn config_path() -> Option<PathBuf> {
        Self::config_dir().map(|dir| dir.join("config.toml"))
    }

    /// 首次从旧名称 Tine 迁移到 GitLoom 时，自动将旧版 `config.toml` 复制到新配置目录
    pub fn migrate_legacy_tine_config() {
        let Some(new_path) = Self::config_path() else {
            return;
        };
        if new_path.exists() {
            return;
        }
        let Some(legacy_path) = ProjectDirs::from("io", "tine", "Tine")
            .map(|dirs| dirs.config_dir().join("config.toml"))
        else {
            return;
        };
        if !legacy_path.is_file() {
            return;
        }
        if let Some(parent) = new_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::copy(&legacy_path, &new_path);
    }

    pub fn load() -> Self {
        Self::migrate_legacy_tine_config();
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(content) = fs::read_to_string(path) else {
            return Self::default();
        };
        toml::from_str(&content).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let Some(path) = Self::config_path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = toml::to_string_pretty(self)?;
        fs::write(path, content)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_repo_paths_toml_roundtrip() {
        // 旧版 config.toml 没有 open_repo_paths 字段时应反序列化为 None（走旧版兼容恢复）
        let legacy: AppConfig = toml::from_str(
            "recent_paths = [\"D:/work/repo_a\"]\nactive_repo_path = \"D:/work/repo_a\"\n",
        )
        .unwrap();
        assert_eq!(legacy.open_repo_paths, None);

        // 用户关闭全部标签后应持久化为空列表 Some([])，且往返序列化后不丢失、不混淆成 None
        let closed_all = AppConfig {
            open_repo_paths: Some(Vec::new()),
            ..Default::default()
        };
        let text = toml::to_string_pretty(&closed_all).unwrap();
        let restored: AppConfig = toml::from_str(&text).unwrap();
        assert_eq!(restored.open_repo_paths, Some(Vec::new()));

        let subset = AppConfig {
            open_repo_paths: Some(vec![
                PathBuf::from("D:/work/repo_b"),
                PathBuf::from("D:/work/repo_c"),
            ]),
            recent_paths: vec![
                PathBuf::from("D:/work/repo_a"),
                PathBuf::from("D:/work/repo_b"),
                PathBuf::from("D:/work/repo_c"),
            ],
            ..Default::default()
        };
        let text = toml::to_string_pretty(&subset).unwrap();
        let restored: AppConfig = toml::from_str(&text).unwrap();
        assert_eq!(restored.open_repo_paths, subset.open_repo_paths);
        assert_eq!(restored.recent_paths, subset.recent_paths);
    }

    #[test]
    fn avatar_defaults_keep_user_template_opt_in() {
        let cfg: AppConfig = toml::from_str("").unwrap();
        assert_eq!(cfg.avatar_github_user_template, None);
        assert_eq!(
            cfg.avatar_github_user_template,
            AppConfig::default().avatar_github_user_template
        );
    }

    #[test]
    fn theme_and_language_toml_defaults_and_roundtrip() {
        let empty: AppConfig = toml::from_str("").unwrap();
        assert_eq!(empty.theme, AppThemeMode::System);
        assert_eq!(empty.language, AppLanguage::System);

        let explicit: AppConfig = toml::from_str("theme = \"dark\"\nlanguage = \"en-us\"\n").unwrap();
        assert_eq!(explicit.theme, AppThemeMode::Dark);
        assert_eq!(explicit.language, AppLanguage::EnUs);

        let roundtrip_cfg = AppConfig {
            theme: AppThemeMode::System,
            language: AppLanguage::ZhCn,
            ..Default::default()
        };
        let text = toml::to_string_pretty(&roundtrip_cfg).unwrap();
        let restored: AppConfig = toml::from_str(&text).unwrap();
        assert_eq!(restored.theme, AppThemeMode::System);
        assert_eq!(restored.language, AppLanguage::ZhCn);
    }

    #[test]
    fn window_placement_and_maximized_toml_roundtrip() {
        let legacy: AppConfig = toml::from_str("window_width = 1400.0\nwindow_height = 900.0\n").unwrap();
        assert_eq!(legacy.window_x, None);
        assert_eq!(legacy.window_y, None);
        assert!(!legacy.window_maximized);

        let placed = AppConfig {
            window_width: 1440.0,
            window_height: 920.0,
            window_x: Some(120.0),
            window_y: Some(64.0),
            window_maximized: true,
            ..Default::default()
        };
        let text = toml::to_string_pretty(&placed).unwrap();
        let restored: AppConfig = toml::from_str(&text).unwrap();
        assert_eq!(restored.window_x, Some(120.0));
        assert_eq!(restored.window_y, Some(64.0));
        assert!(restored.window_maximized);
    }
}
