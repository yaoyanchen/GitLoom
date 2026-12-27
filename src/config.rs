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
    Dark,
    Light,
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
    pub tab_position: TabPosition,
    #[serde(default)]
    pub recent_paths: Vec<PathBuf>,
    /// 上次退出或切换时当前激活的仓库路径（重启后直接定位到该仓库）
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
            theme: AppThemeMode::Dark,
            tab_position: TabPosition::Left,
            recent_paths: Vec::new(),
            active_repo_path: None,
            auto_fetch_interval_minutes: default_auto_fetch_minutes(),
            default_diff_mode: DiffViewMode::Unified,
            default_auto_split_hunks: true,
            default_diff_wrap_lines: false,
            default_ignore_whitespace: false,
            window_width: default_window_width(),
            window_height: default_window_height(),
            recent_palette_commands: Vec::new(),
            avatar_gravatar_template: default_avatar_gravatar_template(),
            avatar_github_id_template: default_avatar_github_id_template(),
            avatar_github_user_template: None,
        }
    }
}

impl AppConfig {
    pub fn config_dir() -> Option<PathBuf> {
        ProjectDirs::from("io", "tine", "Tine").map(|dirs| dirs.config_dir().to_path_buf())
    }

    pub fn config_path() -> Option<PathBuf> {
        Self::config_dir().map(|dir| dir.join("config.toml"))
    }

    pub fn load() -> Self {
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
    fn avatar_defaults_keep_user_template_opt_in() {
        let cfg: AppConfig = toml::from_str("").unwrap();
        assert_eq!(cfg.avatar_github_user_template, None);
        assert_eq!(
            cfg.avatar_github_user_template,
            AppConfig::default().avatar_github_user_template
        );
    }
}
