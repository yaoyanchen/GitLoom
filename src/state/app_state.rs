use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::config::{AppConfig, AppLanguage, AppThemeMode, TabPosition};
use crate::git::reader::GitReader;
use crate::git::types::DiffViewMode;
use crate::state::repo_state::RepoState;

pub struct AppState {
    pub theme: AppThemeMode,
    pub language: AppLanguage,
    pub tab_position: TabPosition,
    pub open_repos: Vec<Entity<RepoState>>,
    pub active_repo_index: usize,
    pub active_repo_path: Option<PathBuf>,
    pub recent_paths: Vec<PathBuf>,
    /// 当前已打开标签的路径快照（由标签变更方法同步维护），用于持久化精确恢复上次实际打开的标签
    open_repo_paths: Vec<PathBuf>,
    /// 本次会话最近关闭的仓库路径栈（供 Ctrl+Shift+T 恢复）
    pub recently_closed_repos: Vec<PathBuf>,
    /// 命令面板最近执行过的命令 ID（按最近使用倒序排列）
    pub recent_palette_commands: Vec<String>,
    pub auto_fetch_interval_minutes: u64,
    pub default_diff_mode: DiffViewMode,
    pub default_auto_split_hunks: bool,
    pub default_diff_wrap_lines: bool,
    pub default_ignore_whitespace: bool,
    pub last_error: Option<String>,
    window_width: f32,
    window_height: f32,
    window_x: Option<f32>,
    window_y: Option<f32>,
    window_maximized: bool,
    _auto_fetch_task: Task<()>,
}

impl AppState {
    pub fn from_config(config: AppConfig, cx: &mut Context<Self>) -> Self {
        crate::i18n::set_language(config.language);
        let mut open_repos = Vec::new();
        let mut opened_paths: Vec<PathBuf> = Vec::new();

        // 优先按上次实际打开的标签精确恢复（已关闭的标签不再恢复）；旧配置未记录时回退最近历史前 8 个
        let d_mode = config.default_diff_mode;
        let d_split = config.default_auto_split_hunks;
        let d_wrap = config.default_diff_wrap_lines;
        let d_ws = config.default_ignore_whitespace;

        let (candidates, allow_cwd_fallback) = resolve_startup_open_paths(
            config.open_repo_paths.as_deref(),
            &config.recent_paths,
            config.active_repo_path.as_deref(),
        );

        for path in candidates {
            if path.exists() && GitReader::open(&path).is_ok() && !opened_paths.contains(&path) {
                opened_paths.push(path.clone());
                open_repos.push(cx.new(|cx| {
                    let mut r = RepoState::new(path, cx);
                    r.apply_default_diff_prefs(d_mode, d_split, d_wrap, d_ws, false, cx);
                    r
                }));
            }
        }

        // 仅旧配置或首次使用未恢复到任何标签时回退检查当前目录；用户已明确全关标签时不自动补开 cwd
        if open_repos.is_empty()
            && allow_cwd_fallback
            && let Ok(cwd) = std::env::current_dir()
            && let Ok(reader) = GitReader::open(&cwd)
        {
            let repo_path = reader.repo_path().to_path_buf();
            opened_paths.push(repo_path.clone());
            open_repos.push(cx.new(|cx| {
                let mut r = RepoState::new(repo_path, cx);
                r.apply_default_diff_prefs(d_mode, d_split, d_wrap, d_ws, false, cx);
                r
            }));
        }

        let active_repo_index = config
            .active_repo_path
            .as_ref()
            .and_then(|target| opened_paths.iter().position(|p| p == target))
            .unwrap_or(0);
        let active_repo_path = opened_paths.get(active_repo_index).cloned();

        let auto_fetch_task = cx.spawn(async move |this, cx| {
            let mut last_run = Instant::now();
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let interval_mins = this
                    .read_with(cx, |s, _| s.auto_fetch_interval_minutes)
                    .unwrap_or(0);
                if interval_mins == 0 {
                    last_run = Instant::now();
                    continue;
                }
                if last_run.elapsed() >= Duration::from_secs(interval_mins.saturating_mul(60)) {
                    last_run = Instant::now();
                    let repos = this
                        .read_with(cx, |s, _| s.open_repos.clone())
                        .unwrap_or_default();
                    for repo in repos {
                        let _ = repo.update(cx, |r, cx| r.run_silent_auto_fetch(cx));
                    }
                }
            }
        });

        Self {
            theme: config.theme,
            language: config.language,
            tab_position: config.tab_position,
            open_repos,
            active_repo_index,
            active_repo_path,
            recent_paths: config.recent_paths,
            open_repo_paths: opened_paths,
            recently_closed_repos: Vec::new(),
            recent_palette_commands: config.recent_palette_commands,
            auto_fetch_interval_minutes: config.auto_fetch_interval_minutes,
            default_diff_mode: config.default_diff_mode,
            default_auto_split_hunks: config.default_auto_split_hunks,
            default_diff_wrap_lines: config.default_diff_wrap_lines,
            default_ignore_whitespace: config.default_ignore_whitespace,
            last_error: None,
            window_width: config.window_width,
            window_height: config.window_height,
            window_x: config.window_x,
            window_y: config.window_y,
            window_maximized: config.window_maximized,
            _auto_fetch_task: auto_fetch_task,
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
            self.sync_active_repo_path(cx);
            self.persist_config();
            cx.notify();
            return Ok(());
        }

        let d_mode = self.default_diff_mode;
        let d_split = self.default_auto_split_hunks;
        let d_wrap = self.default_diff_wrap_lines;
        let d_ws = self.default_ignore_whitespace;
        let entity = cx.new(|cx| {
            let mut r = RepoState::new(normalized.clone(), cx);
            r.apply_default_diff_prefs(d_mode, d_split, d_wrap, d_ws, false, cx);
            r
        });
        self.open_repos.push(entity);
        self.active_repo_index = self.open_repos.len() - 1;
        self.sync_active_repo_path(cx);

        self.recent_paths.retain(|p| p != &normalized);
        self.recent_paths.insert(0, normalized);
        self.recent_paths.truncate(12);

        self.persist_config();
        cx.notify();
        Ok(())
    }

    fn sync_active_repo_path(&mut self, cx: &App) {
        self.open_repo_paths = self
            .open_repos
            .iter()
            .map(|r| r.read(cx).repo_path.clone())
            .collect();
        if self.open_repos.is_empty() {
            self.active_repo_index = 0;
            self.active_repo_path = None;
        } else {
            if self.active_repo_index >= self.open_repos.len() {
                self.active_repo_index = self.open_repos.len() - 1;
            }
            self.active_repo_path = Some(
                self.open_repos[self.active_repo_index]
                    .read(cx)
                    .repo_path
                    .clone(),
            );
        }
    }

    pub fn close_repo(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.open_repos.len() {
            return;
        }
        let removed = self.open_repos.remove(index);
        let closed_path = removed.read(cx).repo_path.clone();
        push_recently_closed_path(&mut self.recently_closed_repos, closed_path, 12);
        if index < self.active_repo_index {
            self.active_repo_index -= 1;
        }
        self.sync_active_repo_path(cx);
        self.persist_config();
        cx.notify();
    }

    /// 关闭指向已移除工作树的其它仓库标签页（不写入「最近关闭」列表，避免重开已删除目录）
    pub fn close_worktree_repo_tabs(&mut self, worktree_path: &str, cx: &mut Context<Self>) {
        let target = std::path::Path::new(worktree_path);
        let mut removed_any = false;
        for idx in (0..self.open_repos.len()).rev() {
            let matches = crate::git::cli::same_repo_path(
                &self.open_repos[idx].read(cx).repo_path,
                target,
            );
            if matches {
                self.open_repos.remove(idx);
                removed_any = true;
            }
        }
        if removed_any {
            self.sync_active_repo_path(cx);
            self.persist_config();
            cx.notify();
        }
    }

    /// 关闭除指定索引外的所有仓库标签页
    pub fn close_other_repos(&mut self, keep_index: usize, cx: &mut Context<Self>) {
        if keep_index >= self.open_repos.len() || self.open_repos.len() <= 1 {
            return;
        }
        let kept = self.open_repos[keep_index].clone();
        for (i, repo) in self.open_repos.drain(..).enumerate() {
            if i != keep_index {
                let p = repo.read(cx).repo_path.clone();
                push_recently_closed_path(&mut self.recently_closed_repos, p, 12);
            }
        }
        self.open_repos.push(kept);
        self.active_repo_index = 0;
        self.sync_active_repo_path(cx);
        self.persist_config();
        cx.notify();
    }

    /// 关闭指定索引右侧（或左侧栏下方）的所有仓库标签页
    pub fn close_repos_to_right(&mut self, from_index: usize, cx: &mut Context<Self>) {
        if from_index + 1 >= self.open_repos.len() {
            return;
        }
        for repo in self.open_repos.drain((from_index + 1)..) {
            let p = repo.read(cx).repo_path.clone();
            push_recently_closed_path(&mut self.recently_closed_repos, p, 12);
        }
        self.sync_active_repo_path(cx);
        self.persist_config();
        cx.notify();
    }

    /// 关闭全部已打开的仓库标签页
    pub fn close_all_repos(&mut self, cx: &mut Context<Self>) {
        if self.open_repos.is_empty() {
            return;
        }
        for repo in self.open_repos.drain(..) {
            let p = repo.read(cx).repo_path.clone();
            push_recently_closed_path(&mut self.recently_closed_repos, p, 12);
        }
        self.sync_active_repo_path(cx);
        self.persist_config();
        cx.notify();
    }

    /// 重新打开最近关闭的仓库标签页（跳过已打开或已失效路径），成功返回 true
    pub fn reopen_last_closed_repo(&mut self, cx: &mut Context<Self>) -> bool {
        while let Some(path) = self.recently_closed_repos.pop() {
            let already_open = self
                .open_repos
                .iter()
                .any(|r| r.read(cx).repo_path == path);
            if already_open {
                continue;
            }
            if path.exists() && self.open_repo(path, cx).is_ok() {
                return true;
            }
        }
        false
    }

    /// 记录命令面板最近执行的命令 ID（MRU 置顶并持久化）
    pub fn record_palette_command(&mut self, cmd_id: &str) {
        record_mru_id(&mut self.recent_palette_commands, cmd_id, 12);
        self.persist_config();
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) -> AppThemeMode {
        self.theme = match self.theme {
            AppThemeMode::System => AppThemeMode::Dark,
            AppThemeMode::Dark => AppThemeMode::Light,
            AppThemeMode::Light => AppThemeMode::System,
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

    /// 循环切换后台定时自动抓取间隔（关闭 -> 5分钟 -> 15分钟 -> 30分钟 -> 关闭）
    pub fn cycle_auto_fetch_interval(&mut self, cx: &mut Context<Self>) -> u64 {
        let next = match self.auto_fetch_interval_minutes {
            0 => 5,
            1..=5 => 15,
            6..=15 => 30,
            _ => 0,
        };
        self.set_auto_fetch_interval(next, cx);
        next
    }

    pub fn set_theme(&mut self, theme: AppThemeMode, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            self.persist_config();
            cx.notify();
        }
    }

    pub fn set_language(&mut self, language: AppLanguage, cx: &mut Context<Self>) {
        if self.language != language {
            self.language = language;
            crate::i18n::set_language(language);
            self.persist_config();
            cx.notify();
        }
    }

    /// 在「跟随系统」模式下若系统语言已变化则热刷新全局词表（不改动用户偏好、不写配置）
    pub fn refresh_system_language(&mut self, cx: &mut Context<Self>) {
        if self.language == AppLanguage::System {
            let resolved = crate::i18n::resolve_language(self.language);
            if crate::i18n::current_language() != resolved {
                crate::i18n::set_language(self.language);
                cx.notify();
            }
        }
    }

    pub fn set_tab_position(&mut self, pos: TabPosition, cx: &mut Context<Self>) {
        if self.tab_position != pos {
            self.tab_position = pos;
            self.persist_config();
            cx.notify();
        }
    }

    pub fn set_auto_fetch_interval(&mut self, minutes: u64, cx: &mut Context<Self>) {
        if self.auto_fetch_interval_minutes != minutes {
            self.auto_fetch_interval_minutes = minutes;
            self.persist_config();
            cx.notify();
        }
    }

    pub fn set_default_diff_prefs(
        &mut self,
        mode: DiffViewMode,
        auto_split_hunks: bool,
        wrap_lines: bool,
        ignore_whitespace: bool,
        cx: &mut Context<Self>,
    ) {
        self.default_diff_mode = mode;
        self.default_auto_split_hunks = auto_split_hunks;
        self.default_diff_wrap_lines = wrap_lines;
        self.default_ignore_whitespace = ignore_whitespace;
        for repo in &self.open_repos {
            repo.update(cx, |r, cx| {
                r.apply_default_diff_prefs(
                    mode,
                    auto_split_hunks,
                    wrap_lines,
                    ignore_whitespace,
                    true,
                    cx,
                );
            });
        }
        self.persist_config();
        cx.notify();
    }

    /// 记录最新窗口位置、尺寸与最大化状态并在变化超过阈值时持久化到 config.toml。
    /// 最小化时的离屏/缩略尺寸直接忽略，避免冲掉最大化标记；最大化时保留之前非最大化的宽高与坐标。
    pub fn update_window_placement(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        maximized: bool,
    ) {
        // 过滤最小化时的离屏坐标（如 Windows 的 -32000）与极小缩略尺寸，避免把最大化状态误写成 false
        let bounds_valid = width >= 640.0
            && height >= 480.0
            && x > -10000.0
            && y > -10000.0
            && x < 20000.0
            && y < 20000.0;
        if !bounds_valid {
            return;
        }
        let mut changed = false;
        if self.window_maximized != maximized {
            self.window_maximized = maximized;
            changed = true;
        }
        if !maximized {
            let size_changed = (self.window_width - width).abs() >= 4.0
                || (self.window_height - height).abs() >= 4.0;
            let pos_changed = self.window_x.is_none_or(|ox| (ox - x).abs() >= 4.0)
                || self.window_y.is_none_or(|oy| (oy - y).abs() >= 4.0);
            if size_changed {
                self.window_width = width;
                self.window_height = height;
                changed = true;
            }
            if pos_changed {
                self.window_x = Some(x);
                self.window_y = Some(y);
                changed = true;
            }
        }
        if changed {
            self.persist_config();
        }
    }

    /// 处理拖放到窗口的外部路径（目录直接打开，文件则尝试打开其所在目录的 Git 仓库）
    pub fn open_dropped_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        for raw in paths {
            let candidate = if raw.is_file() {
                raw.parent().map(PathBuf::from).unwrap_or_else(|| raw.clone())
            } else {
                raw.clone()
            };
            if self.open_repo(candidate, cx).is_ok() {
                break;
            }
        }
    }

    pub fn set_active_repo(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.open_repos.len() {
            self.active_repo_index = index;
            self.active_repo_path = Some(self.open_repos[index].read(cx).repo_path.clone());
            self.persist_config();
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
        self.open_repo_paths = open_paths;
        self.persist_config();
        cx.notify();
    }

    fn persist_config(&self) {
        let mut cfg = AppConfig::load();
        cfg.theme = self.theme;
        cfg.language = self.language;
        cfg.tab_position = self.tab_position;
        cfg.recent_paths = self.recent_paths.clone();
        cfg.open_repo_paths = Some(self.open_repo_paths.clone());
        cfg.active_repo_path = self.active_repo_path.clone();
        cfg.auto_fetch_interval_minutes = self.auto_fetch_interval_minutes;
        cfg.default_diff_mode = self.default_diff_mode;
        cfg.default_auto_split_hunks = self.default_auto_split_hunks;
        cfg.default_diff_wrap_lines = self.default_diff_wrap_lines;
        cfg.default_ignore_whitespace = self.default_ignore_whitespace;
        cfg.window_width = self.window_width;
        cfg.window_height = self.window_height;
        cfg.window_x = self.window_x;
        cfg.window_y = self.window_y;
        cfg.window_maximized = self.window_maximized;
        cfg.recent_palette_commands = self.recent_palette_commands.clone();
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

/// 向最近关闭仓库栈压入路径（去重并将最新关闭项置于栈顶，超出上限移除最旧项）
fn push_recently_closed_path(stack: &mut Vec<PathBuf>, path: PathBuf, limit: usize) {
    stack.retain(|p| p != &path);
    stack.push(path);
    if stack.len() > limit {
        let overflow = stack.len() - limit;
        stack.drain(0..overflow);
    }
}

/// 计算启动时尝试恢复的候选仓库路径（去重保序，不含文件系统有效性检查）以及是否允许 cwd 兜底。
/// - `open_repo_paths` 为 `Some`：精确恢复上次实际打开的标签路径（空列表代表已全部关闭，不额外补开其他仓库，也不回退 cwd）；
/// - `open_repo_paths` 为 `None`（旧配置）：取最近历史前 8 个去重后追加未包含的激活仓库，并保留 cwd 兜底。
fn resolve_startup_open_paths(
    open_repo_paths: Option<&[PathBuf]>,
    recent_paths: &[PathBuf],
    active_repo_path: Option<&Path>,
) -> (Vec<PathBuf>, bool) {
    if let Some(open_paths) = open_repo_paths {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for p in open_paths {
            if !candidates.contains(p) {
                candidates.push(p.clone());
            }
        }
        return (candidates, false);
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    for p in recent_paths.iter().take(8) {
        if !candidates.contains(p) {
            candidates.push(p.clone());
        }
    }
    if let Some(active) = active_repo_path
        && !candidates.iter().any(|p| p == active)
    {
        candidates.push(active.to_path_buf());
    }
    (candidates, true)
}

/// 按 MRU 顺序记录命令 ID（最新执行置于下标 0，去重并限制长度）
fn record_mru_id(list: &mut Vec<String>, id: &str, limit: usize) {
    let id = id.trim();
    if id.is_empty() {
        return;
    }
    list.retain(|x| x != id);
    list.insert(0, id.to_string());
    list.truncate(limit);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        merge_open_order_into_recent, push_recently_closed_path, record_mru_id,
        resolve_startup_open_paths,
    };

    #[test]
    fn test_startup_open_paths_excludes_closed_repo() {
        // 最近历史为 r3,r2,r1，用户关掉了 r2、r3 只留下 r1：重启只能恢复 r1
        let recent = vec![
            PathBuf::from("example/r3"),
            PathBuf::from("example/r2"),
            PathBuf::from("example/r1"),
        ];
        let open = vec![PathBuf::from("example/r1")];
        let (candidates, allow_cwd) =
            resolve_startup_open_paths(Some(&open), &recent, Some(&PathBuf::from("example/r1")));
        assert_eq!(candidates, vec![PathBuf::from("example/r1")]);
        assert!(!allow_cwd);
    }

    #[test]
    fn test_startup_open_paths_explicit_empty_means_all_closed() {
        // 用户把所有标签全叉光：重启不恢复任何历史仓库，也不能自动打开 cwd 里的仓库
        let recent = vec![PathBuf::from("example/r1"), PathBuf::from("example/r2")];
        let open: Vec<PathBuf> = Vec::new();
        let (candidates, allow_cwd) = resolve_startup_open_paths(Some(&open), &recent, None);
        assert!(candidates.is_empty());
        assert!(!allow_cwd);
    }

    #[test]
    fn test_startup_open_paths_explicit_preserves_current_tab_order_and_dedup() {
        // 关闭 r1 后又重新打开（append 到末尾），顺序应跟随当前标签顺序而非最近历史顺序
        let recent = vec![
            PathBuf::from("example/r1"),
            PathBuf::from("example/r3"),
            PathBuf::from("example/r2"),
        ];
        let open = vec![
            PathBuf::from("example/r2"),
            PathBuf::from("example/r3"),
            PathBuf::from("example/r1"),
            PathBuf::from("example/r2"),
        ];
        let (candidates, allow_cwd) = resolve_startup_open_paths(Some(&open), &recent, None);
        assert_eq!(
            candidates,
            vec![
                PathBuf::from("example/r2"),
                PathBuf::from("example/r3"),
                PathBuf::from("example/r1"),
            ]
        );
        assert!(!allow_cwd);
    }

    #[test]
    fn test_startup_open_paths_legacy_fallback_keeps_recent_and_active() {
        // 旧配置无 open_repo_paths：维持原有「前 8 个最近历史 + 不在其中的激活仓库追加末尾」与 cwd 兜底
        let recent: Vec<PathBuf> = (1..=10)
            .map(|i| PathBuf::from(format!("example/r{i}")))
            .collect();
        let active = PathBuf::from("example/r10");
        let (candidates, allow_cwd) = resolve_startup_open_paths(None, &recent, Some(&active));
        let mut expected: Vec<PathBuf> = recent.iter().take(8).cloned().collect();
        expected.push(active);
        assert_eq!(candidates, expected);
        assert!(allow_cwd);

        // 旧配置含重复项时同样去重
        let dup_recent = vec![PathBuf::from("example/r1"), PathBuf::from("example/r1")];
        let (candidates, allow_cwd) = resolve_startup_open_paths(None, &dup_recent, None);
        assert_eq!(candidates, vec![PathBuf::from("example/r1")]);
        assert!(allow_cwd);

        // 首次使用（既无标签列表也无历史）保留 cwd 兜底
        let (candidates, allow_cwd) = resolve_startup_open_paths(None, &[], None);
        assert!(candidates.is_empty());
        assert!(allow_cwd);
    }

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

    #[test]
    fn test_recently_closed_stack_and_mru_id() {
        let mut stack = Vec::new();
        push_recently_closed_path(&mut stack, PathBuf::from("r1"), 2);
        push_recently_closed_path(&mut stack, PathBuf::from("r2"), 2);
        push_recently_closed_path(&mut stack, PathBuf::from("r1"), 2);
        assert_eq!(stack, vec![PathBuf::from("r2"), PathBuf::from("r1")]);
        push_recently_closed_path(&mut stack, PathBuf::from("r3"), 2);
        assert_eq!(stack, vec![PathBuf::from("r1"), PathBuf::from("r3")]);

        let mut mru = Vec::new();
        record_mru_id(&mut mru, "git.fetch", 3);
        record_mru_id(&mut mru, "git.push", 3);
        record_mru_id(&mut mru, "git.fetch", 3);
        assert_eq!(mru, vec!["git.fetch", "git.push"]);
    }
}
