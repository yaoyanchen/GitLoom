use std::path::PathBuf;

use gpui_kit::*;

use crate::config::{AppConfig, AppThemeMode, TabPosition};
use crate::git::reader::GitReader;
use crate::state::repo_state::RepoState;

pub struct AppState {
    pub theme: AppThemeMode,
    pub tab_position: TabPosition,
    pub open_repos: Vec<Entity<RepoState>>,
    pub active_repo_index: usize,
    pub recent_paths: Vec<PathBuf>,
    pub last_error: Option<String>,
    window_width: f32,
    window_height: f32,
}

impl AppState {
    pub fn from_config(config: AppConfig, cx: &mut Context<Self>) -> Self {
        let mut open_repos = Vec::new();

        // 优先恢复最近打开过的有效 Git 仓库（最多恢复 5 个标签页）
        for path in config.recent_paths.iter().take(5) {
            if path.exists() && GitReader::open(path).is_ok() {
                let path = path.clone();
                open_repos.push(cx.new(|cx| RepoState::new(path, cx)));
            }
        }

        // 如果历史记录为空，检查当前工作目录是否为有效 Git 仓库
        if open_repos.is_empty()
            && let Ok(cwd) = std::env::current_dir()
            && let Ok(reader) = GitReader::open(&cwd)
        {
            let repo_path = reader.repo_path().to_path_buf();
            open_repos.push(cx.new(|cx| RepoState::new(repo_path, cx)));
        }

        Self {
            theme: config.theme,
            tab_position: config.tab_position,
            open_repos,
            active_repo_index: 0,
            recent_paths: config.recent_paths,
            last_error: None,
            window_width: config.window_width,
            window_height: config.window_height,
        }
    }

    pub fn active_repo(&self) -> Option<Entity<RepoState>> {
        self.open_repos.get(self.active_repo_index).cloned()
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.last_error = None;
        cx.notify();
    }

    /// 打开本地 Git 仓库目录（已打开则直接切换到对应标签页）
    pub fn open_repo(&mut self, raw_path: PathBuf, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let reader = match GitReader::open(&raw_path) {
            Ok(r) => r,
            Err(err) => {
                self.last_error = Some(format!("{err:#}"));
                cx.notify();
                return Err(err);
            }
        };
        self.last_error = None;
        let normalized = reader.repo_path().to_path_buf();

        if let Some(existing_idx) = self
            .open_repos
            .iter()
            .position(|repo| repo.read(cx).repo_path == normalized)
        {
            self.active_repo_index = existing_idx;
            cx.notify();
            return Ok(());
        }

        let entity = cx.new(|cx| RepoState::new(normalized.clone(), cx));
        self.open_repos.push(entity);
        self.active_repo_index = self.open_repos.len() - 1;

        self.recent_paths.retain(|p| p != &normalized);
        self.recent_paths.insert(0, normalized);
        self.recent_paths.truncate(12);

        self.persist_config();
        cx.notify();
        Ok(())
    }

    pub fn close_repo(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.open_repos.len() {
            return;
        }
        self.open_repos.remove(index);
        if self.open_repos.is_empty() {
            self.active_repo_index = 0;
        } else if self.active_repo_index >= self.open_repos.len() {
            self.active_repo_index = self.open_repos.len() - 1;
        }
        cx.notify();
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) -> AppThemeMode {
        self.theme = match self.theme {
            AppThemeMode::Dark => AppThemeMode::Light,
            AppThemeMode::Light => AppThemeMode::Dark,
        };
        self.persist_config();
        cx.notify();
        self.theme
    }

    pub fn toggle_tab_position(&mut self, cx: &mut Context<Self>) -> TabPosition {
        self.tab_position = match self.tab_position {
            TabPosition::Top => TabPosition::Left,
            TabPosition::Left => TabPosition::Top,
        };
        self.persist_config();
        cx.notify();
        self.tab_position
    }

    pub fn set_active_repo(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.open_repos.len() {
            self.active_repo_index = index;
            cx.notify();
        }
    }

    /// 拖拽调整已打开仓库的顺序，保持当前激活仓库不变，并同步持久化到最近列表
    pub fn reorder_repo(
        &mut self,
        from_index: usize,
        to_index: usize,
        cx: &mut Context<Self>,
    ) {
        if from_index == to_index
            || from_index >= self.open_repos.len()
            || to_index >= self.open_repos.len()
        {
            return;
        }
        let active_id = self
            .open_repos
            .get(self.active_repo_index)
            .map(|r| r.entity_id());
        let moved = self.open_repos.remove(from_index);
        self.open_repos.insert(to_index, moved);
        if let Some(id) = active_id
            && let Some(new_active) = self.open_repos.iter().position(|r| r.entity_id() == id)
        {
            self.active_repo_index = new_active;
        }

        let open_paths: Vec<PathBuf> = self
            .open_repos
            .iter()
            .map(|r| r.read(cx).repo_path.clone())
            .collect();
        self.recent_paths = merge_open_order_into_recent(&open_paths, &self.recent_paths, 12);
        self.persist_config();
        cx.notify();
    }

    fn persist_config(&self) {
        let mut cfg = AppConfig::load();
        cfg.theme = self.theme;
        cfg.tab_position = self.tab_position;
        cfg.recent_paths = self.recent_paths.clone();
        cfg.window_width = self.window_width;
        cfg.window_height = self.window_height;
        let _ = cfg.save();
    }
}

fn merge_open_order_into_recent(
    open_paths: &[PathBuf],
    existing_recent: &[PathBuf],
    limit: usize,
) -> Vec<PathBuf> {
    let mut merged = Vec::with_capacity(open_paths.len() + existing_recent.len());
    for p in open_paths {
        if !merged.contains(p) {
            merged.push(p.clone());
        }
    }
    for p in existing_recent {
        if !merged.contains(p) {
            merged.push(p.clone());
        }
    }
    merged.truncate(limit);
    merged
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::merge_open_order_into_recent;

    #[test]
    fn test_merge_open_order_into_recent_preserves_drag_order() {
        let open = vec![
            PathBuf::from("example/repo-beta"),
            PathBuf::from("example/repo-alpha"),
            PathBuf::from("example/repo-gamma"),
        ];
        let existing = vec![
            PathBuf::from("example/repo-alpha"),
            PathBuf::from("example/repo-beta"),
            PathBuf::from("example/repo-archived"),
        ];
        let merged = merge_open_order_into_recent(&open, &existing, 12);
        assert_eq!(
            merged,
            vec![
                PathBuf::from("example/repo-beta"),
                PathBuf::from("example/repo-alpha"),
                PathBuf::from("example/repo-gamma"),
                PathBuf::from("example/repo-archived"),
            ]
        );
    }
}
