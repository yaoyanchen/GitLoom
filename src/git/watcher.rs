use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use notify_debouncer_mini::notify::{Error, RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebouncedEvent, Debouncer, new_debouncer};

/// 后台防抖文件监听器：监听仓库工作区与 `.git` 关键引用变更，避免阻塞 UI 线程
pub struct RepoWatcher {
    _debouncer: Debouncer<RecommendedWatcher>,
    dirty: Arc<AtomicBool>,
}

impl RepoWatcher {
    pub fn start(repo_path: &Path) -> Option<Self> {
        let dirty = Arc::new(AtomicBool::new(false));
        let dirty_flag = dirty.clone();

        let mut debouncer = new_debouncer(
            Duration::from_millis(800),
            move |res: Result<Vec<DebouncedEvent>, Error>| {
                if let Ok(events) = res {
                    let relevant = events.iter().any(|ev| is_relevant_path(&ev.path));
                    if relevant {
                        dirty_flag.store(true, Ordering::Relaxed);
                    }
                }
            },
        )
        .ok()?;

        debouncer
            .watcher()
            .watch(repo_path, RecursiveMode::Recursive)
            .ok()?;

        Some(Self {
            _debouncer: debouncer,
            dirty,
        })
    }

    /// 检查并消费一次脏标记（若期间发生文件变更则返回 true）
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

fn is_relevant_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    // 忽略 .git 内部高频临时对象和锁文件，保留 HEAD/refs/index 等状态变更
    if s.contains(".git\\objects")
        || s.contains(".git/objects")
        || s.contains(".git\\logs")
        || s.contains(".git/logs")
        || s.ends_with(".lock")
        || s.contains("\\target\\")
        || s.contains("/target/")
        || s.contains("\\node_modules\\")
        || s.contains("/node_modules/")
    {
        return false;
    }
    true
}
