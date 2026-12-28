mod en_us;
mod zh_cn;

use std::sync::atomic::{AtomicU8, Ordering};

use crate::config::AppLanguage;

/// 已内置支持的界面语言（未来扩展新语言只需在此新增变体、加入 `ALL` 并在下方提供对应 `Strings` 词表）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    ZhCn,
    EnUs,
}

impl Language {
    /// 所有内置语言列表（供设置页动态生成切换按钮，避免硬编码二选一）
    pub const ALL: &'static [Self] = &[Self::ZhCn, Self::EnUs];

    /// 语言标准代码（BCP-47）
    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// 语言的原生自称（在任何界面语言下都保持可读，便于用户随时切回）
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::EnUs => "English",
        }
    }

    /// 转换为持久化配置枚举
    pub const fn to_app_language(self) -> AppLanguage {
        match self {
            Self::ZhCn => AppLanguage::ZhCn,
            Self::EnUs => AppLanguage::EnUs,
        }
    }

    const fn to_u8(self) -> u8 {
        match self {
            Self::ZhCn => 0,
            Self::EnUs => 1,
        }
    }

    const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::ZhCn,
            1 => Self::EnUs,
            _ => Self::EnUs,
        }
    }

    /// 获取该语言对应的静态词表（纯查找、不读写全局状态，单测可直接指定语言避免并行竞争）
    pub fn strings(self) -> &'static Strings {
        match self {
            Self::ZhCn => &zh_cn::STRINGS,
            Self::EnUs => &en_us::STRINGS,
        }
    }
}

/// 全局当前激活的语言（原子读写，零锁开销，支持 UI 线程与后台 Git 线程共享与热切换）
static ACTIVE_LANG: AtomicU8 = AtomicU8::new(Language::ZhCn.to_u8());

/// 解析 BCP-47 / POSIX 区域标签为最匹配的内置语言；未覆盖语言回退到 `Language::EnUs`
pub fn parse_locale_tag(tag: &str) -> Language {
    let normalized = tag.trim().to_ascii_lowercase().replace('_', "-");
    if normalized.is_empty() {
        return Language::EnUs;
    }
    // 去掉 POSIX 编码后缀（如 zh-cn.utf-8 -> zh-cn）
    let base = normalized.split('.').next().unwrap_or(&normalized);

    // 优先精确匹配已注册语言的 BCP-47 代码
    for &lang in Language::ALL {
        if base == lang.code().to_ascii_lowercase() {
            return lang;
        }
    }

    // 再按主语言子标签前缀匹配（后续扩展 ja / ko / zh-tw 等只需在此补充对应映射）
    let primary = base.split('-').next().unwrap_or("");
    match primary {
        "zh" => Language::ZhCn,
        "en" => Language::EnUs,
        _ => Language::EnUs,
    }
}

/// 检测操作系统当前默认语言
#[cfg(target_os = "windows")]
pub fn detect_system_language() -> Language {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }

    // LOCALE_NAME_MAX_LENGTH = 85
    let mut buf = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len > 1 {
        let slice = &buf[..(len as usize - 1)];
        let name = String::from_utf16_lossy(slice);
        return parse_locale_tag(&name);
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key)
            && !val.trim().is_empty()
        {
            return parse_locale_tag(&val);
        }
    }
    Language::EnUs
}

/// 检测操作系统当前默认语言（非 Windows 平台）
#[cfg(not(target_os = "windows"))]
pub fn detect_system_language() -> Language {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key)
            && !val.trim().is_empty()
        {
            return parse_locale_tag(&val);
        }
    }
    Language::EnUs
}

/// 将配置语言偏好解析为实际生效的语言
pub fn resolve_language(pref: AppLanguage) -> Language {
    match pref {
        AppLanguage::System => detect_system_language(),
        AppLanguage::ZhCn => Language::ZhCn,
        AppLanguage::EnUs => Language::EnUs,
    }
}

/// 设置全局生效语言（支持启动初始化与设置页热切换）
pub fn set_language(pref: AppLanguage) -> Language {
    let resolved = resolve_language(pref);
    ACTIVE_LANG.store(resolved.to_u8(), Ordering::Relaxed);
    resolved
}

/// 获取当前全局生效语言
#[inline]
pub fn current_language() -> Language {
    Language::from_u8(ACTIVE_LANG.load(Ordering::Relaxed))
}

/// 获取当前激活语言的静态词表（零分配、O(1) 字段访问，新增语言时编译期强制补全所有文案）
#[inline]
pub fn s() -> &'static Strings {
    current_language().strings()
}

/// 单遍扫描替换 `{0}`..`{4}` 位置占位符：不会二次扫描已替换入的参数内容，
/// 避免参数文本（如分支名 `feature/{1}`）被后续参数误替换；未知占位符原样保留。
fn fmt_template(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(pos) = rest.find('{') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let bytes = after.as_bytes();
        if bytes.len() >= 3
            && (b'0'..=b'4').contains(&bytes[1])
            && bytes[2] == b'}'
            && let Some(arg) = args.get((bytes[1] - b'0') as usize)
        {
            out.push_str(&arg.to_string());
            rest = &after[3..];
        } else {
            out.push('{');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

/// 模板单参数替换（将 `{0}` 替换为指定值）
pub fn fmt1(template: &str, a: impl std::fmt::Display) -> String {
    fmt_template(template, &[&a])
}

/// 模板双参数替换（将 `{0}`、`{1}` 替换为指定值）
pub fn fmt2(
    template: &str,
    a: impl std::fmt::Display,
    b: impl std::fmt::Display,
) -> String {
    fmt_template(template, &[&a, &b])
}

/// 模板三参数替换（将 `{0}`、`{1}`、`{2}` 替换为指定值）
pub fn fmt3(
    template: &str,
    a: impl std::fmt::Display,
    b: impl std::fmt::Display,
    c: impl std::fmt::Display,
) -> String {
    fmt_template(template, &[&a, &b, &c])
}

/// 模板四参数替换（将 `{0}`..`{3}` 替换为指定值）
pub fn fmt4(
    template: &str,
    a: impl std::fmt::Display,
    b: impl std::fmt::Display,
    c: impl std::fmt::Display,
    d: impl std::fmt::Display,
) -> String {
    fmt_template(template, &[&a, &b, &c, &d])
}

/// 模板五参数替换（将 `{0}`..`{4}` 替换为指定值）
pub fn fmt5(
    template: &str,
    a: impl std::fmt::Display,
    b: impl std::fmt::Display,
    c: impl std::fmt::Display,
    d: impl std::fmt::Display,
    e: impl std::fmt::Display,
) -> String {
    fmt_template(template, &[&a, &b, &c, &d, &e])
}

/// 全量界面词表结构体（新增第 3+ 种语言只需新增一份 `const XXX: Strings` 实例，调用方零改动）
pub struct Strings {
    // 应用标题与通用词
    pub app_window_title: &'static str,
    pub follow_system: &'static str,
    pub dark: &'static str,
    pub light: &'static str,
    pub theme_auto_short: &'static str,
    pub on: &'static str,
    pub off: &'static str,
    pub done: &'static str,

    // 偏好设置弹窗
    pub settings_title: &'static str,
    pub settings_auto_save_hint: &'static str,
    pub settings_section_appearance: &'static str,
    pub settings_theme_title: &'static str,
    pub settings_theme_desc_fixed: &'static str,
    pub settings_theme_desc_system: &'static str,
    pub settings_language_title: &'static str,
    pub settings_language_desc_fixed: &'static str,
    pub settings_language_desc_system: &'static str,
    pub settings_tab_pos_title: &'static str,
    pub settings_tab_pos_desc: &'static str,
    pub settings_tab_left: &'static str,
    pub settings_tab_top: &'static str,
    pub settings_section_sync: &'static str,
    pub settings_auto_fetch_title: &'static str,
    pub settings_auto_fetch_desc: &'static str,
    pub settings_af_5m: &'static str,
    pub settings_af_15m: &'static str,
    pub settings_af_30m: &'static str,
    pub settings_section_diff: &'static str,
    pub settings_diff_mode_title: &'static str,
    pub settings_diff_mode_desc: &'static str,
    pub settings_diff_unified: &'static str,
    pub settings_diff_split: &'static str,
    pub settings_auto_split_title: &'static str,
    pub settings_auto_split_desc: &'static str,
    pub settings_wrap_title: &'static str,
    pub settings_wrap_desc: &'static str,
    pub settings_ignore_ws_title: &'static str,
    pub settings_ignore_ws_desc: &'static str,
    pub settings_config_file_fmt: &'static str,
    pub settings_default_config_dir: &'static str,

    // 工具栏与仓库标签栏
    pub prompt_open_repo: &'static str,
    pub prompt_init_repo: &'static str,
    pub err_init_repo_fmt: &'static str,
    pub toolbar_workspace: &'static str,
    pub toolbar_tabs: &'static str,
    pub toolbar_open_plus: &'static str,
    pub toolbar_clone: &'static str,
    pub toolbar_init: &'static str,
    pub toolbar_fetch: &'static str,
    pub toolbar_pull: &'static str,
    pub toolbar_push: &'static str,
    pub toolbar_stash: &'static str,
    pub toolbar_new_branch: &'static str,
    pub toolbar_new_branch_base: &'static str,
    pub toolbar_refresh: &'static str,
    pub feedback_refresh_triggered: &'static str,
    pub toolbar_terminal: &'static str,
    pub toolbar_folder: &'static str,

    // 侧边栏
    pub sidebar_local_changes: &'static str,
    pub sidebar_all_commits: &'static str,
    pub sidebar_local_branches: &'static str,
    pub sidebar_remote_branches: &'static str,
    pub sidebar_no_remotes_hint: &'static str,
    pub sidebar_tags: &'static str,
    pub sidebar_no_tags: &'static str,
    pub sidebar_stashes: &'static str,
    pub sidebar_no_stashes: &'static str,
    pub sidebar_submodules: &'static str,
    pub sidebar_no_submodules: &'static str,
    pub sidebar_worktrees: &'static str,
    pub sidebar_no_worktrees_hint: &'static str,
    pub sidebar_worktree_detached_fmt: &'static str,
    pub sidebar_badge_missing: &'static str,
    pub sidebar_badge_locked: &'static str,
    pub sidebar_badge_active: &'static str,
    pub sidebar_badge_main: &'static str,

    // 提交图视图
    pub graph_col_graph: &'static str,
    pub graph_col_commits_fmt: &'static str,
    pub graph_col_author: &'static str,
    pub graph_col_date: &'static str,
    pub graph_scope_all: &'static str,
    pub graph_scope_current: &'static str,
    pub graph_jump_head: &'static str,
    pub graph_filters: &'static str,
    pub graph_search_scope_all: &'static str,
    pub graph_search_scope_path: &'static str,
    pub graph_search_scope_code: &'static str,
    pub graph_search_scope_author: &'static str,
    pub graph_searching: &'static str,
    pub graph_clear_filters: &'static str,
    pub graph_multi_selected_fmt: &'static str,
    pub graph_compare_two: &'static str,
    pub graph_batch_cherry_pick_fmt: &'static str,
    pub graph_batch_revert_fmt: &'static str,
    pub graph_copy_short_sha: &'static str,
    pub graph_copied_shas_fmt: &'static str,
    pub graph_clear_selection: &'static str,
    pub graph_read_error: &'static str,
    pub graph_loading: &'static str,
    pub graph_no_matching: &'static str,
    pub graph_no_commits: &'static str,
    pub graph_clear_search_filters: &'static str,

    // 工作区、欢迎页、状态栏与占位符
    pub ph_search_commits: &'static str,
    pub ph_filter_author: &'static str,
    pub ph_filter_path: &'static str,
    pub ph_search_code: &'static str,
    pub ph_filter_branches: &'static str,
    pub ph_filter_files: &'static str,
    pub ph_find_in_diff: &'static str,
    pub ph_blame_search: &'static str,
    pub ph_enter_name: &'static str,
    pub ph_commit_summary: &'static str,
    pub ph_rebase_msg: &'static str,
    pub ph_stash_msg: &'static str,
    pub ph_remote_name: &'static str,
    pub ph_remote_url: &'static str,
    pub ph_clone_url: &'static str,
    pub ph_clone_name: &'static str,
    pub ph_worktree_branch: &'static str,
    pub ph_worktree_base: &'static str,
    pub ph_worktree_folder: &'static str,
    pub ph_palette: &'static str,
    pub ph_branch_switcher: &'static str,
    pub ph_shortcuts_search: &'static str,
    pub feedback_refreshing_repo: &'static str,
    pub create_branch_from_cur_fmt: &'static str,
    pub create_tag_on_cur_fmt: &'static str,
    pub op_merge_conflicts_fmt: &'static str,
    pub op_merge_ready: &'static str,
    pub op_rebase_conflicts_fmt: &'static str,
    pub op_rebase_ready: &'static str,
    pub op_cherry_conflicts_fmt: &'static str,
    pub op_cherry_ready: &'static str,
    pub op_revert_conflicts_fmt: &'static str,
    pub op_revert_ready: &'static str,
    pub op_generic_conflicts_fmt: &'static str,
    pub op_open_merge_editor_fmt: &'static str,
    pub op_continue_merge: &'static str,
    pub op_continue_rebase: &'static str,
    pub op_continue_cherry: &'static str,
    pub op_continue_revert: &'static str,
    pub op_continue: &'static str,
    pub op_abort_merge: &'static str,
    pub op_abort_rebase: &'static str,
    pub op_abort_cherry: &'static str,
    pub op_abort_revert: &'static str,
    pub op_abort: &'static str,
    pub op_skip_commit: &'static str,
    pub welcome_title: &'static str,
    pub welcome_subtitle: &'static str,
    pub welcome_open_repo: &'static str,
    pub welcome_clone_repo: &'static str,
    pub welcome_init_repo: &'static str,
    pub welcome_recent_repos: &'static str,
    pub detached_head: &'static str,
    pub status_conflicts_fmt: &'static str,
    pub status_changes_fmt: &'static str,
    pub status_clean: &'static str,
    pub status_commits_filtered_fmt: &'static str,
    pub status_commits_total_fmt: &'static str,
    pub status_syncing: &'static str,
    pub feedback_af_disabled: &'static str,
    pub feedback_af_set_fmt: &'static str,
    pub status_af_off: &'static str,
    pub status_af_with_ts_fmt: &'static str,
    pub status_af_mins_fmt: &'static str,
    pub status_log_errs_fmt: &'static str,
    pub status_log_count_fmt: &'static str,
    pub status_activity_log: &'static str,
    pub status_palette: &'static str,
    pub status_settings: &'static str,
    pub status_shortcuts: &'static str,

    // 命令面板主题切换
    pub palette_theme_system_to_dark: &'static str,
    pub palette_theme_dark_to_light: &'static str,
    pub palette_theme_light_to_system: &'static str,

    // 通用按钮与表单标签
    pub common_cancel: &'static str,
    pub common_copy: &'static str,
    pub common_all: &'static str,
    pub common_clear: &'static str,
    pub common_collapse: &'static str,
    pub common_back: &'static str,
    pub common_history: &'static str,
    pub common_copy_path: &'static str,
    pub feedback_copied_path_fmt: &'static str,
    pub field_remote: &'static str,
    pub field_branch: &'static str,
    pub field_merge_into: &'static str,
    pub field_push_to: &'static str,

    // 抓取 / 拉取 / 推送弹窗
    pub fetch_subtitle: &'static str,
    pub fetch_all_remotes: &'static str,
    pub pull_detached_head: &'static str,
    pub pull_subtitle: &'static str,
    pub pull_rebase_instead: &'static str,
    pub pull_autostash: &'static str,
    pub push_new_target_fmt: &'static str,
    pub push_no_local_branches: &'static str,
    pub push_set_upstream: &'static str,
    pub push_all_tags: &'static str,
    pub push_force: &'static str,

    // 交互式变基弹窗
    pub rebase_err_no_commits: &'static str,
    pub rebase_err_first_cannot_squash: &'static str,
    pub rebase_title: &'static str,
    pub rebase_subtitle_fmt: &'static str,
    pub rebase_order_hint: &'static str,
    pub rebase_loading: &'static str,
    pub rebase_load_err_fmt: &'static str,
    pub rebase_empty: &'static str,
    pub rebase_badge_edited: &'static str,
    pub rebase_reword_label_fmt: &'static str,
    pub rebase_squash_label_fmt: &'static str,
    pub rebase_summary_fmt: &'static str,
    pub rebase_start: &'static str,

    // 克隆仓库弹窗
    pub clone_err_empty_url: &'static str,
    pub clone_err_invalid_dir: &'static str,
    pub clone_err_failed_fmt: &'static str,
    pub clone_url_label: &'static str,
    pub clone_parent_dir_label: &'static str,
    pub clone_dir_not_selected: &'static str,
    pub clone_choose_dir: &'static str,
    pub clone_choose_dir_prompt: &'static str,
    pub clone_folder_opt_auto: &'static str,
    pub clone_folder_opt_default_fmt: &'static str,
    pub clone_target_path_fmt: &'static str,
    pub clone_cloning: &'static str,
    pub clone_submit: &'static str,

    // 远程仓库弹窗
    pub remote_test_ok_branches_fmt: &'static str,
    pub remote_test_ok_empty: &'static str,
    pub remote_test_err_default: &'static str,
    pub remote_edit_title: &'static str,
    pub remote_add_title: &'static str,
    pub remote_edit_subtitle: &'static str,
    pub remote_add_subtitle: &'static str,
    pub remote_save_changes: &'static str,
    pub remote_add_submit: &'static str,
    pub remote_testing_banner: &'static str,
    pub remote_test_failed_fmt: &'static str,
    pub remote_field_name: &'static str,
    pub remote_field_url: &'static str,
    pub remote_protocol_fallback: &'static str,
    pub remote_testing_btn: &'static str,
    pub remote_test_btn: &'static str,

    // 快速分支切换器
    pub time_just_now: &'static str,
    pub time_mins_ago_fmt: &'static str,
    pub time_hours_ago_fmt: &'static str,
    pub time_days_ago_fmt: &'static str,
    pub switcher_no_matches: &'static str,
    pub switcher_current_head: &'static str,
    pub switcher_remote_badge: &'static str,
    pub switcher_kbd_hint: &'static str,
    pub switcher_click_hint: &'static str,

    // Git 活动日志抽屉
    pub log_title_fmt: &'static str,
    pub log_errors_only_count_fmt: &'static str,
    pub log_errors_only: &'static str,
    pub log_empty_errors: &'static str,
    pub log_empty_all: &'static str,

    // 差异对比视图
    pub compare_swap: &'static str,
    pub compare_stats_fmt: &'static str,
    pub compare_computing: &'static str,
    pub compare_no_diff: &'static str,
    pub compare_loading_file_diff: &'static str,
    pub compare_file_diff_not_loaded: &'static str,
    pub compare_load_diff: &'static str,
    pub compare_empty_hint: &'static str,

    // 工作树弹窗
    pub wt_mode_new_branch: &'static str,
    pub wt_mode_existing_branch: &'static str,
    pub wt_mode_detached: &'static str,
    pub wt_err_not_dir_fmt: &'static str,
    pub wt_err_dir_not_empty_fmt: &'static str,
    pub wt_err_read_entries_fmt: &'static str,
    pub wt_err_read_dir_fmt: &'static str,
    pub wt_err_busy: &'static str,
    pub wt_err_empty_branch: &'static str,
    pub wt_err_no_free_branches: &'static str,
    pub wt_err_no_parent_dir: &'static str,
    pub wt_created_ok_fmt: &'static str,
    pub wt_create_failed_fmt: &'static str,
    pub wt_title: &'static str,
    pub wt_new_branch_label: &'static str,
    pub wt_base_ref_label: &'static str,
    pub wt_free_branch_label_fmt: &'static str,
    pub wt_all_branches_checked_out: &'static str,
    pub wt_detached_ref_label: &'static str,
    pub wt_parent_dir_label: &'static str,
    pub wt_choose_parent_prompt: &'static str,
    pub wt_folder_name_fmt: &'static str,
    pub wt_open_after_create: &'static str,
    pub wt_creating: &'static str,
    pub wt_create_btn: &'static str,

    // 快捷键速查弹窗
    pub shortcuts_title: &'static str,
    pub shortcuts_close_esc: &'static str,
    pub shortcuts_no_matches: &'static str,
    pub shortcut_groups: &'static [(&'static str, &'static [(&'static str, &'static str)])],

    // 文件检查器（文件历史 / Blame）
    pub inspector_no_file: &'static str,
    pub inspector_file_history_fmt: &'static str,
    pub inspector_enter_jump: &'static str,
    pub inspector_zero_matches: &'static str,
    pub inspector_prev_layer_fmt: &'static str,
    pub inspector_ignore_ws: &'static str,
    pub inspector_loading_history: &'static str,
    pub inspector_no_history: &'static str,
    pub inspector_changes_in_commit_fmt: &'static str,
    pub inspector_jump_to_commit: &'static str,
    pub inspector_loading_diff: &'static str,
    pub inspector_select_commit_hint: &'static str,
    pub inspector_loading_blame: &'static str,
    pub inspector_no_blame: &'static str,
    pub inspector_line_num_fmt: &'static str,
    pub inspector_no_commit_summary: &'static str,
    pub inspector_drill_prev_fmt: &'static str,
    pub inspector_jump_commit_short: &'static str,

    // 储藏弹窗与视图
    pub stash_dialog_title: &'static str,
    pub stash_dialog_subtitle: &'static str,
    pub stash_field_message: &'static str,
    pub stash_include_untracked: &'static str,
    pub stash_include_untracked_desc: &'static str,
    pub stash_save_btn: &'static str,
    pub stash_empty_selection: &'static str,
    pub stash_meta_fmt: &'static str,
    pub stash_files_count_fmt: &'static str,
    pub stash_loading_short: &'static str,
    pub stash_apply_btn: &'static str,
    pub stash_pop_btn: &'static str,
    pub common_delete: &'static str,
    pub stash_loading_diff: &'static str,
    pub stash_no_diff: &'static str,
    pub stash_no_files: &'static str,

    // Reflog 视图
    pub reflog_title_fmt: &'static str,
    pub reflog_subtitle: &'static str,
    pub reflog_view_commit: &'static str,
    pub reflog_new_branch_here: &'static str,
    pub reflog_reset_mixed: &'static str,
    pub reflog_reset_to_fmt: &'static str,
    pub reflog_col_index: &'static str,
    pub reflog_col_commit: &'static str,
    pub reflog_col_action: &'static str,
    pub reflog_col_message: &'static str,
    pub reflog_col_actor: &'static str,
    pub reflog_col_time: &'static str,
    pub reflog_loading: &'static str,
    pub reflog_empty: &'static str,

    // 本地更改视图
    pub changes_unstage_file_fmt: &'static str,
    pub changes_stage_file_fmt: &'static str,
    pub changes_conflicts_header_fmt: &'static str,
    pub changes_dblclick_merge_hint: &'static str,
    pub changes_resolve_btn: &'static str,
    pub changes_err_stage_first: &'static str,
    pub changes_err_empty_subject: &'static str,
    pub changes_unstaged_header_fmt: &'static str,
    pub changes_stage_all: &'static str,
    pub changes_unstaged_empty: &'static str,
    pub changes_staged_header_fmt: &'static str,
    pub changes_unstage_all: &'static str,
    pub changes_staged_empty: &'static str,
    pub changes_view_flat: &'static str,
    pub changes_view_tree: &'static str,
    pub changes_selected_count_fmt: &'static str,
    pub changes_stage_n_fmt: &'static str,
    pub changes_batch_stage_fmt: &'static str,
    pub changes_unstage_n_fmt: &'static str,
    pub changes_batch_unstage_fmt: &'static str,
    pub changes_stash_selected_fmt: &'static str,
    pub changes_discard_btn: &'static str,
    pub changes_discard_selected_fmt: &'static str,
    pub changes_badge_staged_fmt: &'static str,
    pub changes_badge_unstaged_fmt: &'static str,
    pub changes_select_file_hint: &'static str,
    pub changes_conflict_file_fmt: &'static str,
    pub changes_open_3way_btn: &'static str,
    pub changes_use_ours: &'static str,
    pub changes_use_theirs: &'static str,
    pub changes_no_text_diff: &'static str,
    pub changes_click_tree_hint: &'static str,
    pub changes_recent_messages: &'static str,
    pub changes_no_commit_history: &'static str,
    pub changes_footer_conflicts_fmt: &'static str,
    pub changes_footer_counts_fmt: &'static str,
    pub changes_commit_and_push_opt: &'static str,
    pub changes_processing: &'static str,
    pub changes_amend_and_push_fmt: &'static str,
    pub changes_amend_fmt: &'static str,
    pub changes_commit_and_push_fmt: &'static str,
    pub changes_commit_fmt: &'static str,

    // 三方合并编辑器
    pub merge_err_load_fmt: &'static str,
    pub merge_side_deleted: &'static str,
    pub merge_empty_placeholder: &'static str,
    pub merge_conflict_num_fmt: &'static str,
    pub merge_focused_badge: &'static str,
    pub merge_keep_both: &'static str,
    pub merge_theirs_first: &'static str,
    pub merge_restore_base: &'static str,
    pub merge_ours_empty: &'static str,
    pub merge_base_empty: &'static str,
    pub merge_no_base: &'static str,
    pub merge_theirs_empty: &'static str,
    pub merge_binary_desc_fmt: &'static str,
    pub merge_deleted_ours_desc_fmt: &'static str,
    pub merge_deleted_theirs_desc_fmt: &'static str,
    pub merge_keep_ours_ver_fmt: &'static str,
    pub merge_keep_theirs_ver_fmt: &'static str,
    pub merge_delete_and_stage: &'static str,
    pub merge_ours_default: &'static str,
    pub merge_theirs_default: &'static str,
    pub merge_loading_short: &'static str,
    pub merge_loading_3way: &'static str,
    pub merge_pane_ours_fmt: &'static str,
    pub merge_pane_base: &'static str,
    pub merge_pane_theirs_fmt: &'static str,
    pub merge_folded_ctx_fmt: &'static str,
    pub merge_collapse_ctx_fmt: &'static str,
    pub merge_result_header: &'static str,
    pub merge_manual_edited: &'static str,
    pub merge_markers_remain: &'static str,
    pub merge_markers_clean: &'static str,
    pub merge_regen_from_top: &'static str,
    pub merge_title: &'static str,
    pub merge_no_markers: &'static str,
    pub merge_all_chosen_fmt: &'static str,
    pub merge_unresolved_fmt: &'static str,
    pub merge_prev_conflict: &'static str,
    pub merge_next_conflict: &'static str,
    pub merge_all_ours: &'static str,
    pub merge_all_theirs: &'static str,
    pub merge_all_both: &'static str,
    pub merge_reset: &'static str,
    pub merge_3pane_btn: &'static str,
    pub merge_2pane_btn: &'static str,
    pub merge_fold_ctx_btn: &'static str,
    pub merge_expand_ctx_btn: &'static str,
    pub common_close: &'static str,
    pub merge_conflict_files_fmt: &'static str,
    pub merge_warn_force_save: &'static str,
    pub merge_footer_hint: &'static str,
    pub merge_save_only: &'static str,
    pub merge_force_save_stage: &'static str,
    pub merge_save_mark_resolved: &'static str,
    pub merge_err_markers_remain: &'static str,

    // Diff 视图与提交详情
    pub diff_copied_sha_fmt: &'static str,
    pub diff_open_in_browser: &'static str,
    pub diff_copy_link: &'static str,
    pub diff_copied_link: &'static str,
    pub diff_root_commit: &'static str,
    pub diff_copy_commit_msg: &'static str,
    pub diff_copied_commit_msg: &'static str,
    pub diff_changed_files_header_fmt: &'static str,
    pub diff_ctx_3: &'static str,
    pub diff_ctx_10: &'static str,
    pub diff_ctx_btn_fmt: &'static str,
    pub diff_ignore_ws_short: &'static str,
    pub diff_auto_split_short: &'static str,
    pub diff_wrap_short: &'static str,
    pub diff_unified_short: &'static str,
    pub diff_split_short: &'static str,
    pub diff_img_preview_title: &'static str,
    pub diff_img_side_by_side: &'static str,
    pub diff_img_old_only: &'static str,
    pub diff_img_new_only: &'static str,
    pub diff_img_old_label: &'static str,
    pub diff_img_no_old: &'static str,
    pub diff_img_new_label: &'static str,
    pub diff_img_deleted: &'static str,
    pub diff_hunk_unstage: &'static str,
    pub diff_hunk_stage: &'static str,
    pub diff_hunk_discard: &'static str,
    pub diff_hunk_copy: &'static str,
    pub diff_copied_hunk: &'static str,
    pub diff_binary_or_empty: &'static str,
    pub diff_copied_line: &'static str,
    pub diff_lines_unstage_fmt: &'static str,
    pub diff_lines_stage_fmt: &'static str,
    pub diff_lines_discard: &'static str,
    pub diff_loading_tree: &'static str,
    pub diff_tree_empty: &'static str,
    pub diff_truncated_256k_fmt: &'static str,
    pub diff_binary_preview_unsupported_fmt: &'static str,
    pub diff_loading_file_content: &'static str,
    pub diff_select_tree_file_hint: &'static str,
    pub diff_tab_details: &'static str,
    pub diff_tab_changes_count_fmt: &'static str,
    pub diff_tab_changes: &'static str,
    pub diff_tab_tree: &'static str,
    pub diff_loading_commit: &'static str,
    pub diff_select_commit_hint: &'static str,
    pub diff_pending_load: &'static str,
    pub diff_reveal_in_explorer: &'static str,
    pub diff_commit_no_files: &'static str,

    // 命令面板
    pub palette_ctx_3: &'static str,
    pub palette_ctx_10: &'static str,
    pub palette_cat_test: &'static str,
    pub palette_cat_view: &'static str,
    pub palette_cat_tools: &'static str,
    pub palette_cat_repo: &'static str,
    pub palette_cat_settings: &'static str,
    pub palette_cat_help: &'static str,
    pub palette_merge_lab: &'static str,
    pub palette_af_enable: &'static str,
    pub palette_af_cycle_fmt: &'static str,
    pub palette_fetch: &'static str,
    pub palette_pull: &'static str,
    pub palette_push: &'static str,
    pub palette_switch_branch: &'static str,
    pub palette_new_branch: &'static str,
    pub palette_new_tag: &'static str,
    pub palette_stash: &'static str,
    pub palette_refresh: &'static str,
    pub palette_view_history: &'static str,
    pub palette_view_changes: &'static str,
    pub palette_view_stash: &'static str,
    pub palette_view_reflog: &'static str,
    pub palette_toggle_diff_mode: &'static str,
    pub palette_toggle_auto_split: &'static str,
    pub palette_wrap_off: &'static str,
    pub palette_wrap_on: &'static str,
    pub palette_ws_show: &'static str,
    pub palette_ws_ignore: &'static str,
    pub palette_ctx_cycle_fmt: &'static str,
    pub palette_open_terminal: &'static str,
    pub palette_open_explorer: &'static str,
    pub palette_pop_latest_stash_fmt: &'static str,
    pub palette_open_remote_browser: &'static str,
    pub palette_worktree_prune: &'static str,
    pub palette_open_repo: &'static str,
    pub palette_clone_repo: &'static str,
    pub palette_init_repo: &'static str,
    pub palette_reopen_closed: &'static str,
    pub palette_switch_repo_cur_fmt: &'static str,
    pub palette_switch_repo_fmt: &'static str,
    pub palette_toggle_tab_pos: &'static str,
    pub palette_toggle_activity_log: &'static str,
    pub palette_open_settings: &'static str,
    pub palette_open_config_dir: &'static str,
    pub palette_open_shortcuts: &'static str,
    pub palette_lab_creating: &'static str,
    pub palette_lab_open_err_fmt: &'static str,
    pub palette_lab_ready: &'static str,
    pub palette_lab_create_err_fmt: &'static str,
    pub palette_no_stash_to_pop: &'static str,
    pub palette_err_locate_config: &'static str,
    pub palette_err_open_config_fmt: &'static str,
    pub palette_kbd_hint: &'static str,
    pub palette_no_matches: &'static str,
    pub palette_badge_recent: &'static str,

    // 右键菜单与确认/输入弹窗
    pub ctx_target_branch_fmt: &'static str,
    pub ctx_target_commit_fmt: &'static str,
    pub ctx_checkout: &'static str,
    pub ctx_checkout_branch: &'static str,
    pub ctx_compare_with_branch_fmt: &'static str,
    pub ctx_fast_forward_fmt: &'static str,
    pub ctx_pull_into_fmt: &'static str,
    pub ctx_pull_ref_fmt: &'static str,
    pub ctx_push_to_remote_fmt: &'static str,
    pub ctx_merge_into_fmt: &'static str,
    pub ctx_rebase_onto_fmt: &'static str,
    pub ctx_interactive_rebase_onto_fmt: &'static str,
    pub ctx_new_branch_dots: &'static str,
    pub ctx_new_branch_from_branch_fmt: &'static str,
    pub ctx_new_tag_dots: &'static str,
    pub ctx_new_tag_on_branch_fmt: &'static str,
    pub ctx_rename_dots: &'static str,
    pub ctx_delete_branch_dots: &'static str,
    pub ctx_delete_remote_branch_dots: &'static str,
    pub ctx_copy_branch_name: &'static str,
    pub ctx_copied_branch_name_fmt: &'static str,
    pub ctx_pin_compare_base_fmt: &'static str,
    pub ctx_compare_with_base_fmt: &'static str,
    pub ctx_compare_with_cur_fmt: &'static str,
    pub ctx_new_branch_from_commit_fmt: &'static str,
    pub ctx_new_tag_on_commit_fmt: &'static str,
    pub ctx_reset_mixed_here_fmt: &'static str,
    pub ctx_interactive_rebase_commit_fmt: &'static str,
    pub ctx_rebase_onto_parent_fmt: &'static str,
    pub ctx_rebase_onto_root_fmt: &'static str,
    pub ctx_checkout_commit_detached: &'static str,
    pub ctx_cherry_pick_commit: &'static str,
    pub ctx_revert_commit: &'static str,
    pub ctx_copy_commit_sha: &'static str,
    pub ctx_copied_commit_msg_clipboard: &'static str,
    pub ctx_open_commit_in_browser: &'static str,
    pub ctx_copy_commit_link: &'static str,
    pub ctx_new_tag_on_head: &'static str,
    pub ctx_sort_branches_label: &'static str,
    pub ctx_sort_tags_label: &'static str,
    pub ctx_sort_alpha_asc: &'static str,
    pub ctx_sort_alpha_desc: &'static str,
    pub ctx_sort_recent: &'static str,
    pub ctx_sorted_branches_fmt: &'static str,
    pub ctx_sorted_tags_fmt: &'static str,
    pub ctx_add_remote_dots: &'static str,
    pub ctx_fetch_all_remotes: &'static str,
    pub ctx_fetch_remote_fmt: &'static str,
    pub ctx_edit_remote_fmt: &'static str,
    pub ctx_delete_remote_fmt: &'static str,
    pub ctx_view_in_browser: &'static str,
    pub ctx_copy_remote_url: &'static str,
    pub ctx_copied_remote_url_fmt: &'static str,
    pub ctx_checkout_tag_detached: &'static str,
    pub ctx_new_branch_from_tag_dots: &'static str,
    pub ctx_new_branch_from_tag_fmt: &'static str,
    pub ctx_push_tag_origin: &'static str,
    pub ctx_delete_local_tag_dots: &'static str,
    pub ctx_copy_tag_name: &'static str,
    pub ctx_copied_tag_name_fmt: &'static str,
    pub ctx_open_3way_editor: &'static str,
    pub ctx_use_ours_and_stage: &'static str,
    pub ctx_use_theirs_and_stage: &'static str,
    pub ctx_delete_conflict_and_stage: &'static str,
    pub ctx_open_default_app: &'static str,
    pub ctx_reveal_in_file_explorer: &'static str,
    pub ctx_open_file: &'static str,
    pub ctx_view_file_history_dots: &'static str,
    pub ctx_view_blame_dots: &'static str,
    pub ctx_show_in_file_tree: &'static str,
    pub ctx_copy_rel_path: &'static str,
    pub ctx_copy_full_path: &'static str,
    pub ctx_copied_full_path_fmt: &'static str,
    pub ctx_copy_deleted_file_content: &'static str,
    pub ctx_copy_file_content: &'static str,
    pub ctx_save_deleted_as_dots: &'static str,
    pub ctx_save_as_dots: &'static str,
    pub ctx_view_file_history: &'static str,
    pub ctx_view_git_blame: &'static str,
    pub ctx_unstage_folder_fmt: &'static str,
    pub ctx_stage_folder_fmt: &'static str,
    pub ctx_stage_short: &'static str,
    pub ctx_dblclick_shortcut: &'static str,
    pub ctx_discard_folder_fmt: &'static str,
    pub ctx_discard_changes_dots: &'static str,
    pub ctx_unstage_all_full: &'static str,
    pub ctx_ignore_folder_fmt: &'static str,
    pub ctx_ignore_file_fmt: &'static str,
    pub ctx_ignore_ext_fmt: &'static str,
    pub ctx_stash_files_fmt: &'static str,
    pub ctx_stash_folder_lbl_fmt: &'static str,
    pub ctx_save_stash_dots: &'static str,
    pub ctx_clear_all_stashes_fmt: &'static str,
    pub ctx_save_as_patch_dots: &'static str,
    pub ctx_delete_dots: &'static str,
    pub ctx_submod_init_update_all: &'static str,
    pub ctx_submod_sync: &'static str,
    pub ctx_submod_add_dots: &'static str,
    pub ctx_open_in_new_tab_fmt: &'static str,
    pub ctx_submod_init_update_one: &'static str,
    pub ctx_copy_submod_url: &'static str,
    pub ctx_copied_url_fmt: &'static str,
    pub ctx_jump_to_commit_fmt: &'static str,
    pub ctx_blame_parent_fmt: &'static str,
    pub ctx_copy_full_sha: &'static str,
    pub ctx_copy_author_fmt: &'static str,
    pub ctx_copied_author_fmt: &'static str,
    pub ctx_copy_date_fmt: &'static str,
    pub ctx_copied_date_fmt: &'static str,
    pub ctx_copy_blame_line: &'static str,
    pub ctx_copied_blame_line_fmt: &'static str,
    pub ctx_close_tabs_right: &'static str,
    pub ctx_close_tabs_below: &'static str,
    pub ctx_close_repo_fmt: &'static str,
    pub ctx_close_other_tabs: &'static str,
    pub ctx_close_all_tabs: &'static str,
    pub ctx_copy_repo_path: &'static str,
    pub ctx_open_in_file_explorer: &'static str,
    pub ctx_stage_selected_fmt: &'static str,
    pub ctx_unstage_selected_fmt: &'static str,
    pub ctx_discard_selected_dots_fmt: &'static str,
    pub ctx_copy_selected_paths_fmt: &'static str,
    pub ctx_copied_selected_paths_fmt: &'static str,
    pub ctx_clear_multi_select_fmt: &'static str,
    pub ctx_compare_two_commits: &'static str,
    pub ctx_batch_cherry_pick_menu_fmt: &'static str,
    pub ctx_batch_revert_menu_fmt: &'static str,
    pub ctx_copy_n_short_shas_fmt: &'static str,
    pub ctx_copy_n_summaries_fmt: &'static str,
    pub ctx_copied_n_summaries_fmt: &'static str,
    pub ctx_add_worktree_dots: &'static str,
    pub ctx_prune_worktree_missing: &'static str,
    pub ctx_prune_worktree: &'static str,
    pub ctx_open_in_new_tab: &'static str,
    pub ctx_open_in_terminal: &'static str,
    pub ctx_copy_worktree_path: &'static str,
    pub ctx_copied_worktree_path: &'static str,
    pub ctx_unlock_worktree: &'static str,
    pub ctx_lock_worktree_dots: &'static str,
    pub ctx_remove_worktree_dots: &'static str,
    pub ctx_force_remove_worktree_dots: &'static str,
    pub modal_err_empty_input: &'static str,
    pub modal_new_branch_title: &'static str,
    pub modal_create_and_checkout: &'static str,
    pub modal_new_tag_title: &'static str,
    pub modal_create_tag: &'static str,
    pub modal_rename_branch_title: &'static str,
    pub modal_rename_branch_desc_fmt: &'static str,
    pub modal_confirm_rename: &'static str,
    pub modal_rename_stash_title: &'static str,
    pub modal_rename_stash_desc_fmt: &'static str,
    pub modal_add_submod_title: &'static str,
    pub modal_add_submod_desc: &'static str,
    pub modal_add_submod_btn: &'static str,
    pub modal_lock_wt_title: &'static str,
    pub modal_lock_wt_desc_fmt: &'static str,
    pub modal_confirm_lock: &'static str,
    pub confirm_del_untracked_title: &'static str,
    pub confirm_discard_file_title: &'static str,
    pub confirm_del_untracked_desc_fmt: &'static str,
    pub confirm_discard_file_desc_fmt: &'static str,
    pub confirm_del_btn: &'static str,
    pub confirm_discard_btn: &'static str,
    pub confirm_discard_folder_title: &'static str,
    pub confirm_discard_folder_desc_fmt: &'static str,
    pub confirm_discard_hunk_title: &'static str,
    pub confirm_discard_hunk_desc_fmt: &'static str,
    pub confirm_discard_hunk_btn: &'static str,
    pub confirm_discard_lines_title: &'static str,
    pub confirm_discard_lines_desc_fmt: &'static str,
    pub confirm_discard_lines_btn: &'static str,
    pub confirm_del_stash_title: &'static str,
    pub confirm_del_stash_desc_fmt: &'static str,
    pub confirm_del_stash_btn: &'static str,
    pub confirm_clear_stashes_title: &'static str,
    pub confirm_clear_stashes_desc_fmt: &'static str,
    pub confirm_clear_all_btn: &'static str,
    pub confirm_del_branch_title: &'static str,
    pub confirm_del_branch_desc_fmt: &'static str,
    pub confirm_del_branch_btn: &'static str,
    pub confirm_force_del_branch_title: &'static str,
    pub confirm_force_del_branch_desc_fmt: &'static str,
    pub confirm_force_del_branch_btn: &'static str,
    pub confirm_dirty_conflict_title: &'static str,
    pub confirm_dirty_conflict_desc_fmt: &'static str,
    pub confirm_switch_directly_btn: &'static str,
    pub confirm_dirty_checkout_title: &'static str,
    pub confirm_dirty_checkout_desc_fmt: &'static str,
    pub confirm_stash_and_switch_btn: &'static str,
    pub confirm_del_remote_branch_title: &'static str,
    pub confirm_del_remote_branch_desc_fmt: &'static str,
    pub confirm_del_remote_branch_btn: &'static str,
    pub confirm_del_remote_title: &'static str,
    pub confirm_del_remote_desc_fmt: &'static str,
    pub confirm_del_remote_btn: &'static str,
    pub confirm_del_tag_title: &'static str,
    pub confirm_del_tag_desc_fmt: &'static str,
    pub confirm_del_tag_btn: &'static str,
    pub confirm_reset_branch_title: &'static str,
    pub confirm_reset_branch_desc_fmt: &'static str,
    pub confirm_reset_btn: &'static str,
    pub confirm_force_rm_wt_title: &'static str,
    pub confirm_force_rm_wt_desc_fmt: &'static str,
    pub confirm_force_rm_btn: &'static str,
    pub confirm_rm_wt_title: &'static str,
    pub confirm_rm_wt_desc_fmt: &'static str,
    pub confirm_rm_btn: &'static str,
    pub confirm_discard_label_fmt: &'static str,

    // Diff 元信息标签
    pub diff_meta_author: &'static str,
    pub diff_meta_refs: &'static str,
    pub diff_meta_parents: &'static str,

    // Git 类型标签（子模块状态 / 时间范围筛选）
    pub submod_status_clean: &'static str,
    pub submod_status_modified: &'static str,
    pub submod_status_out_of_sync: &'static str,
    pub submod_status_uninitialized: &'static str,
    pub submod_status_missing: &'static str,
    pub search_time_all: &'static str,
    pub search_time_7d: &'static str,
    pub search_time_30d: &'static str,
    pub search_time_90d: &'static str,

    // Git 补丁构造错误
    pub patch_err_no_selected_lines: &'static str,
    pub patch_err_hunk_not_found_fmt: &'static str,
    pub patch_err_hunk_no_changes: &'static str,

    // Git 只读层与解码错误
    pub reader_err_invalid_utf8: &'static str,
    pub reader_err_utf16le_len: &'static str,
    pub reader_err_utf16le_surrogate: &'static str,
    pub reader_err_utf16be_len: &'static str,
    pub reader_err_utf16be_surrogate: &'static str,
    pub reader_err_binary_file: &'static str,
    pub reader_err_unsupported_encoding: &'static str,
    pub reader_err_open_repo_fmt: &'static str,
    pub reader_err_walk_ref_fmt: &'static str,
    pub reader_err_invalid_commit_hash_fmt: &'static str,
    pub merge_incoming_branch: &'static str,

    // 三方合并冲突类型与解决状态
    pub conflict_kind_both_modified: &'static str,
    pub conflict_kind_both_added: &'static str,
    pub conflict_kind_deleted_by_us: &'static str,
    pub conflict_kind_deleted_by_them: &'static str,
    pub conflict_kind_binary: &'static str,
    pub conflict_res_unresolved: &'static str,
    pub conflict_res_ours: &'static str,
    pub conflict_res_theirs: &'static str,
    pub conflict_res_both_ours_first: &'static str,
    pub conflict_res_both_theirs_first: &'static str,
    pub conflict_res_base: &'static str,
    pub conflict_res_none: &'static str,
    pub merge_base_label: &'static str,

    // 三方合并测试仓库生成
    pub merge_lab_err_building: &'static str,
    pub merge_lab_err_init_failed: &'static str,
    pub merge_lab_marker_content: &'static str,
    pub merge_lab_err_write_marker: &'static str,
    pub merge_lab_err_config_fmt: &'static str,
    pub merge_lab_commit_base: &'static str,
    pub merge_lab_commit_theirs: &'static str,
    pub merge_lab_commit_ours: &'static str,
    pub merge_lab_err_no_conflict_fmt: &'static str,
    pub merge_lab_err_no_merge_head: &'static str,
    pub merge_lab_err_create_repo_dir_fmt: &'static str,
    pub merge_lab_err_read_dir_fmt: &'static str,
    pub merge_lab_err_dir_not_empty_fmt: &'static str,
    pub merge_lab_err_create_dir_fmt: &'static str,
    pub merge_lab_err_write_file_fmt: &'static str,
    pub merge_lab_impl_part1_fmt: &'static str,
    pub merge_lab_impl_part2_fmt: &'static str,
    pub merge_lab_impl_part3_fmt: &'static str,
    pub merge_lab_readme: &'static str,
    pub merge_lab_side_base: &'static str,
    pub merge_lab_side_theirs: &'static str,
    pub merge_lab_side_ours: &'static str,
    pub merge_lab_deleted_by_us_base: &'static str,
    pub merge_lab_deleted_by_them_base: &'static str,
    pub merge_lab_crlf_base: &'static str,
    pub merge_lab_both_added_theirs: &'static str,
    pub merge_lab_deleted_by_us_theirs: &'static str,
    pub merge_lab_crlf_theirs: &'static str,
    pub merge_lab_auto_theirs_line: &'static str,
    pub merge_lab_both_added_ours: &'static str,
    pub merge_lab_deleted_by_them_ours: &'static str,
    pub merge_lab_crlf_ours: &'static str,
    pub merge_lab_auto_ours_line: &'static str,
    pub merge_lab_hunk_file_header_fmt: &'static str,
    pub merge_lab_hunk_file_desc: &'static str,
    pub merge_lab_common_context_fmt: &'static str,
    pub merge_lab_eof_comment: &'static str,
    pub merge_lab_empty_side_base: &'static str,
    pub merge_lab_empty_side_block_base: &'static str,
    pub merge_lab_empty_side_block_theirs: &'static str,

    // Git CLI 执行与反馈文案
    pub cli_repo_global: &'static str,
    pub cli_err_exec_cmd_fmt: &'static str,
    pub cli_err_exec_git_fmt: &'static str,
    pub cli_err_start_git_fmt: &'static str,
    pub cli_err_write_stdin_fmt: &'static str,
    pub cli_err_wait_git_fmt: &'static str,
    pub cli_err_exit_code_fmt: &'static str,
    pub cli_err_remove_untracked_dir_fmt: &'static str,
    pub cli_err_remove_untracked_file_fmt: &'static str,
    pub cli_ok_removed_untracked_file_fmt: &'static str,
    pub cli_ok_discarded_tracked_and_untracked_fmt: &'static str,
    pub cli_err_stash_msg_empty: &'static str,
    pub cli_err_stash_not_found_fmt: &'static str,
    pub cli_ok_stash_renamed_fmt: &'static str,
    pub cli_err_submod_url_empty: &'static str,
    pub cli_err_ignore_pattern_empty: &'static str,
    pub cli_err_read_file_fmt: &'static str,
    pub cli_ok_gitignore_exists_fmt: &'static str,
    pub cli_err_write_file_fmt: &'static str,
    pub cli_ok_gitignore_added_fmt: &'static str,
    pub cli_err_open_explorer: &'static str,
    pub cli_ok_opened_explorer_fmt: &'static str,
    pub cli_err_shell_execute_fmt: &'static str,
    pub cli_err_file_missing_in_workdir_fmt: &'static str,
    pub cli_err_open_file_default_fmt: &'static str,
    pub cli_ok_opened_file_fmt: &'static str,
    pub cli_err_launch_terminal: &'static str,
    pub cli_ok_opened_terminal_fmt: &'static str,
    pub cli_err_only_http_url_fmt: &'static str,
    pub cli_err_open_browser_fmt: &'static str,
    pub cli_ok_opened_browser_fmt: &'static str,
    pub cli_err_create_dir_fmt: &'static str,
    pub cli_err_dir_not_found_fmt: &'static str,
    pub cli_err_open_explorer_path_fmt: &'static str,
    pub cli_err_commit_title_empty: &'static str,
    pub cli_err_branch_name_empty: &'static str,
    pub cli_err_new_branch_name_empty: &'static str,
    pub rebase_action_pick: &'static str,
    pub rebase_action_reword: &'static str,
    pub rebase_action_squash: &'static str,
    pub rebase_action_fixup: &'static str,
    pub rebase_action_drop: &'static str,
    pub cli_err_write_rebase_msg_fmt: &'static str,
    pub cli_err_write_squash_msg_fmt: &'static str,
    pub cli_err_get_exe_path: &'static str,
    pub cli_err_rebase_no_commits: &'static str,
    pub cli_err_create_rebase_tmp_fmt: &'static str,
    pub cli_err_write_rebase_plan_fmt: &'static str,
    pub cli_err_write_merge_result_fmt: &'static str,
    pub cli_ok_merge_saved_resolved_fmt: &'static str,
    pub cli_ok_merge_saved_fmt: &'static str,
    pub cli_err_tag_name_empty: &'static str,
    pub cli_err_remote_name_empty: &'static str,
    pub cli_err_remote_url_empty: &'static str,
    pub cli_ok_remote_renamed_fmt: &'static str,
    pub cli_ok_remote_url_updated_fmt: &'static str,
    pub cli_err_remote_url_required: &'static str,
    pub cli_err_cherry_pick_empty: &'static str,
    pub cli_err_revert_empty: &'static str,
    pub cli_err_clone_url_empty: &'static str,
    pub cli_err_clone_dest_non_empty_fmt: &'static str,
    pub cli_err_create_parent_dir_fmt: &'static str,
    pub cli_err_exec_git_clone: &'static str,
    pub cli_err_worktree_path_empty: &'static str,
    pub cli_err_worktree_target_required: &'static str,
    pub cli_blame_uncommitted_short: &'static str,
    pub cli_blame_uncommitted_author: &'static str,
    pub cli_err_blame_failed_fmt: &'static str,

    // 仓库状态操作与反馈文案
    pub repo_auto_fetch_new_commits_fmt: &'static str,
    pub repo_err_load_commit_detail_fmt: &'static str,
    pub repo_err_read_workdir_diff_fmt: &'static str,
    pub repo_git_busy: &'static str,
    pub repo_action_running_fmt: &'static str,
    pub repo_action_done_fmt: &'static str,
    pub repo_action_done_brief_fmt: &'static str,
    pub repo_action_failed_fmt: &'static str,
    pub repo_act_fetch: &'static str,
    pub repo_act_fetch_all: &'static str,
    pub repo_act_fetch_remote_fmt: &'static str,
    pub repo_act_pull_rebase_fmt: &'static str,
    pub repo_act_pull_fmt: &'static str,
    pub repo_act_push_fmt: &'static str,
    pub repo_act_fast_forward_fmt: &'static str,
    pub repo_act_stage_file_fmt: &'static str,
    pub repo_act_stage_all: &'static str,
    pub repo_act_unstage_file_fmt: &'static str,
    pub repo_act_unstage_all: &'static str,
    pub repo_act_discard_file_fmt: &'static str,
    pub repo_act_ignore_fmt: &'static str,
    pub repo_ok_copied_file_content_fmt: &'static str,
    pub repo_err_copy_content_fmt: &'static str,
    pub repo_err_write_tmp_file_fmt: &'static str,
    pub repo_err_save_dest_file_fmt: &'static str,
    pub repo_ok_saved_as_fmt: &'static str,
    pub repo_err_save_as_fmt: &'static str,
    pub repo_act_amend_and_push: &'static str,
    pub repo_act_amend: &'static str,
    pub repo_act_commit_and_push: &'static str,
    pub repo_act_commit: &'static str,
    pub repo_ok_commit_skip_push_fmt: &'static str,
    pub repo_act_stage_n_files_fmt: &'static str,
    pub repo_act_unstage_n_files_fmt: &'static str,
    pub repo_act_checkout_branch_fmt: &'static str,
    pub repo_act_stash_checkout_branch_fmt: &'static str,
    pub repo_auto_stash_branch_msg_fmt: &'static str,
    pub repo_target_branch_fmt: &'static str,
    pub repo_act_create_branch_fmt: &'static str,
    pub repo_act_force_delete_branch_fmt: &'static str,
    pub repo_act_delete_branch_fmt: &'static str,
    pub repo_act_delete_remote_branch_fmt: &'static str,
    pub repo_act_rename_branch_fmt: &'static str,
    pub repo_act_merge_branch_fmt: &'static str,
    pub repo_act_rebase_onto_fmt: &'static str,
    pub repo_act_interactive_rebase_fmt: &'static str,
    pub repo_act_rebase_continue: &'static str,
    pub repo_act_rebase_skip: &'static str,
    pub repo_act_rebase_abort: &'static str,
    pub repo_act_merge_continue: &'static str,
    pub repo_act_merge_abort: &'static str,
    pub repo_act_cherry_pick_continue: &'static str,
    pub repo_act_cherry_pick_abort: &'static str,
    pub repo_act_revert_continue: &'static str,
    pub repo_act_revert_abort: &'static str,
    pub repo_act_resolve_ours_fmt: &'static str,
    pub repo_act_resolve_theirs_fmt: &'static str,
    pub repo_act_delete_conflict_fmt: &'static str,
    pub repo_act_save_resolve_merge_fmt: &'static str,
    pub repo_act_save_merge_fmt: &'static str,
    pub repo_act_create_tag_fmt: &'static str,
    pub repo_act_delete_tag_fmt: &'static str,
    pub repo_act_push_tag_fmt: &'static str,
    pub repo_act_add_remote_fmt: &'static str,
    pub repo_act_edit_remote_fmt: &'static str,
    pub repo_act_rename_edit_remote_fmt: &'static str,
    pub repo_act_delete_remote_fmt: &'static str,
    pub repo_act_checkout_commit_fmt: &'static str,
    pub repo_act_stash_checkout_commit_fmt: &'static str,
    pub repo_auto_stash_commit_msg_fmt: &'static str,
    pub repo_target_commit_fmt: &'static str,
    pub repo_act_cherry_pick_fmt: &'static str,
    pub repo_act_batch_cherry_pick_fmt: &'static str,
    pub repo_act_revert_fmt: &'static str,
    pub repo_act_batch_revert_fmt: &'static str,
    pub repo_act_force_remove_wt_fmt: &'static str,
    pub repo_act_remove_wt_fmt: &'static str,
    pub repo_act_lock_wt_fmt: &'static str,
    pub repo_act_unlock_wt_fmt: &'static str,
    pub repo_act_prune_wt: &'static str,
    pub repo_act_reset_fmt: &'static str,
    pub repo_err_load_commit_tree_fmt: &'static str,
    pub repo_err_load_dir_fmt: &'static str,
    pub repo_err_read_file_content_fmt: &'static str,
    pub repo_act_stage_hunk_fmt: &'static str,
    pub repo_act_unstage_hunk_fmt: &'static str,
    pub repo_act_discard_hunk_fmt: &'static str,
    pub repo_err_build_patch_fmt: &'static str,
    pub repo_act_stage_lines_fmt: &'static str,
    pub repo_act_unstage_lines_fmt: &'static str,
    pub repo_act_discard_lines_fmt: &'static str,
    pub repo_err_load_stash_detail_fmt: &'static str,
    pub repo_act_create_stash: &'static str,
    pub repo_act_apply_stash_fmt: &'static str,
    pub repo_act_pop_stash_fmt: &'static str,
    pub repo_act_drop_stash_fmt: &'static str,
    pub repo_act_clear_stashes: &'static str,
    pub repo_act_rename_stash_fmt: &'static str,
    pub repo_act_export_stash_patch_fmt: &'static str,
    pub repo_err_write_patch_file_fmt: &'static str,
    pub repo_ok_saved_to_fmt: &'static str,
    pub repo_act_submod_init_update: &'static str,
    pub repo_act_submod_update_one_fmt: &'static str,
    pub repo_act_submod_sync: &'static str,
    pub repo_act_submod_add_fmt: &'static str,
    pub repo_err_load_file_diff_fmt: &'static str,
    pub repo_err_load_file_history_fmt: &'static str,
    pub repo_err_load_file_changes_fmt: &'static str,
    pub repo_err_load_blame_fmt: &'static str,
    pub repo_compare_base_set_fmt: &'static str,
    pub repo_err_compare_fmt: &'static str,
    pub repo_err_load_compare_diff_fmt: &'static str,
    pub repo_err_load_reflog_fmt: &'static str,
    pub repo_stash_checkout_ok_stashed: &'static str,
    pub repo_stash_checkout_ok_clean: &'static str,
    pub repo_stash_checkout_err_no_stash_fmt: &'static str,
    pub repo_stash_checkout_err_stash_kept_fmt: &'static str,
    pub repo_stash_checkout_err_restored_fmt: &'static str,
    pub repo_stash_checkout_err_stash0_kept_fmt: &'static str,
    // 仓库统计 (Insights)
    pub sidebar_insights: &'static str,
    pub palette_view_insights: &'static str,
    pub palette_view_insights_desc: &'static str,
    pub repo_err_load_insights_fmt: &'static str,
    pub insights_title_fmt: &'static str,
    pub insights_loading: &'static str,
    pub insights_empty: &'static str,
    pub insights_retry: &'static str,
    pub insights_range_90d: &'static str,
    pub insights_range_1y: &'static str,
    pub insights_range_all: &'static str,
    pub insights_scope_all: &'static str,
    pub insights_scope_current_fmt: &'static str,
    pub insights_author_chip_fmt: &'static str,
    pub insights_kpi_commits: &'static str,
    pub insights_kpi_commits_sub_fmt: &'static str,
    pub insights_kpi_commits_all_sub: &'static str,
    pub insights_kpi_streak: &'static str,
    pub insights_kpi_days_unit: &'static str,
    pub insights_kpi_longest_streak_fmt: &'static str,
    pub insights_kpi_active_days: &'static str,
    pub insights_kpi_active_rate_fmt: &'static str,
    pub insights_kpi_velocity: &'static str,
    pub insights_kpi_velocity_sub: &'static str,
    pub insights_heatmap_title: &'static str,
    pub insights_heatmap_hint: &'static str,
    pub insights_heatmap_less: &'static str,
    pub insights_heatmap_more: &'static str,
    pub insights_heatmap_footer_tip: &'static str,
    pub insights_day_header_fmt: &'static str,
    pub insights_day_empty: &'static str,
    pub insights_day_more_fmt: &'static str,
    pub insights_collapse: &'static str,
    pub insights_trend_title: &'static str,
    pub insights_trend_hint: &'static str,
    pub insights_trend_summary_fmt: &'static str,
    pub insights_trend_week_selected_fmt: &'static str,
    pub insights_trend_this_week: &'static str,
    pub insights_trend_weeks_ago_fmt: &'static str,
    pub insights_contributors_title: &'static str,
    pub insights_contributors_hint: &'static str,
    pub insights_contributors_empty: &'static str,
    pub insights_filter_in_commits: &'static str,
    pub insights_hotspots_title: &'static str,
    pub insights_hotspots_hint_fmt: &'static str,
    pub insights_hotspots_truncated_hint_fmt: &'static str,
    pub insights_hotspots_empty: &'static str,
    pub insights_hotspots_loading: &'static str,
    pub insights_hotspots_touches_fmt: &'static str,
    pub insights_months: [&'static str; 12],
    pub insights_weekdays: [&'static str; 7],

    // Patch 导出与导入
    pub patch_err_empty_export: &'static str,
    pub ctx_export_commit_patch: &'static str,
    pub changes_export_patch: &'static str,
    pub changes_import_patch: &'static str,
    pub palette_import_patch: &'static str,
    pub palette_import_patch_desc: &'static str,
    pub palette_export_wt_patch: &'static str,
    pub palette_export_wt_patch_desc: &'static str,
    pub patch_dlg_title_fmt: &'static str,
    pub patch_dlg_file_label: &'static str,
    pub patch_dlg_file_empty: &'static str,
    pub patch_dlg_choose_file: &'static str,
    pub patch_dlg_mode_label: &'static str,
    pub patch_dlg_mode_worktree: &'static str,
    pub patch_dlg_mode_staged: &'static str,
    pub patch_dlg_mode_am: &'static str,
    pub patch_dlg_mode_hint_worktree: &'static str,
    pub patch_dlg_mode_hint_staged: &'static str,
    pub patch_dlg_mode_hint_am: &'static str,
    pub patch_dlg_three_way: &'static str,
    pub patch_dlg_three_way_hint: &'static str,
    pub patch_dlg_check_btn: &'static str,
    pub patch_dlg_apply_btn: &'static str,
    pub patch_dlg_checking: &'static str,
    pub patch_dlg_applying: &'static str,
    pub patch_dlg_check_ok: &'static str,
    pub patch_dlg_err_no_file: &'static str,
    pub patch_ok_exported_fmt: &'static str,
    pub patch_ok_applied: &'static str,
    pub patch_ok_am_applied: &'static str,
    pub patch_act_export_commit_fmt: &'static str,
    pub patch_act_export_wt: &'static str,

    // 仓库级配置面板
    pub toolbar_repo_settings: &'static str,
    pub palette_repo_settings: &'static str,
    pub palette_repo_settings_desc: &'static str,
    pub repo_cfg_title_fmt: &'static str,
    pub repo_cfg_loading: &'static str,
    pub repo_cfg_section_identity: &'static str,
    pub repo_cfg_user_name: &'static str,
    pub repo_cfg_user_email: &'static str,
    pub repo_cfg_inherit_global_fmt: &'static str,
    pub repo_cfg_inherit_unset: &'static str,
    pub repo_cfg_inherit_btn: &'static str,
    pub repo_cfg_section_behavior: &'static str,
    pub repo_cfg_autocrlf: &'static str,
    pub repo_cfg_pull_rebase: &'static str,
    pub repo_cfg_fetch_prune: &'static str,
    pub repo_cfg_gpgsign: &'static str,
    pub repo_cfg_section_maintenance: &'static str,
    pub repo_cfg_objects_summary_fmt: &'static str,
    pub repo_cfg_run_gc: &'static str,
    pub repo_cfg_running_gc: &'static str,
    pub repo_cfg_gc_ok: &'static str,
    pub repo_cfg_open_git_config: &'static str,
    pub repo_cfg_open_gitignore: &'static str,
    pub repo_cfg_save_btn: &'static str,
    pub repo_cfg_saving: &'static str,
    pub repo_cfg_saved_ok: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_locale_tag_matches_registered_and_falls_back_cleanly() {
        assert_eq!(parse_locale_tag("zh-CN"), Language::ZhCn);
        assert_eq!(parse_locale_tag("zh-Hans-CN"), Language::ZhCn);
        assert_eq!(parse_locale_tag("zh_CN.UTF-8"), Language::ZhCn);
        assert_eq!(parse_locale_tag("zh-TW"), Language::ZhCn);
        assert_eq!(parse_locale_tag("en-US"), Language::EnUs);
        assert_eq!(parse_locale_tag("en_GB.UTF-8"), Language::EnUs);
        assert_eq!(parse_locale_tag("ja-JP"), Language::EnUs);
        assert_eq!(parse_locale_tag(""), Language::EnUs);
    }

    #[test]
    fn language_catalog_lookup_and_templates_work_without_global_mutation() {
        assert!(Language::ALL.contains(&Language::ZhCn));
        assert!(Language::ALL.contains(&Language::EnUs));

        let en = Language::EnUs.strings();
        assert_eq!(en.settings_title, "Preferences");
        assert_eq!(fmt1(en.settings_config_file_fmt, "a.toml"), "Config file: a.toml");

        let zh = Language::ZhCn.strings();
        assert_eq!(zh.settings_title, "偏好设置");
        assert_eq!(fmt1(zh.settings_config_file_fmt, "a.toml"), "配置文件：a.toml");

        assert_eq!(resolve_language(AppLanguage::ZhCn), Language::ZhCn);
        assert_eq!(resolve_language(AppLanguage::EnUs), Language::EnUs);
    }

    #[test]
    fn fmt_helpers_preserve_placeholders_inside_arguments() {
        // 分支名 / 文件路径本身含 "{1}" 或 "{0}" 时，不能被后续参数二次替换
        assert_eq!(fmt2("从 {0} 到 {1}", "feature/{1}", "main"), "从 feature/{1} 到 main");
        assert_eq!(fmt3("{2} <- {0} <- {1}", "a{2}", "b{0}", "HEAD"), "HEAD <- a{2} <- b{0}");
        assert_eq!(
            fmt5("{4}/{3}/{2}/{1}/{0}", "v{4}", "{3}", "{2}", "{1}", "{0}"),
            "{0}/{1}/{2}/{3}/v{4}"
        );
        // 未知占位符与重复位置占位符保持预期行为
        assert_eq!(fmt1("{0}^ (含 {0}) {x}", "abc1234"), "abc1234^ (含 abc1234) {x}");
    }

    #[test]
    fn insights_format_templates_render_all_placeholders_by_language() {
        for lang in Language::ALL {
            let t = lang.strings();
            let outputs = [
                fmt1(t.repo_err_load_insights_fmt, "err"),
                fmt1(t.insights_title_fmt, "repo"),
                fmt1(t.insights_scope_current_fmt, "main"),
                fmt1(t.insights_author_chip_fmt, "Alice"),
                fmt1(t.insights_kpi_commits_sub_fmt, 90),
                fmt1(t.insights_kpi_longest_streak_fmt, 5),
                fmt1(t.insights_kpi_active_rate_fmt, 50),
                fmt3(t.insights_day_header_fmt, "2026-12-28", "Mon", 3),
                fmt1(t.insights_day_more_fmt, 2),
                fmt2(t.insights_trend_summary_fmt, 10, "3.0"),
                fmt3(t.insights_trend_week_selected_fmt, "01-01", "01-07", 4),
                fmt1(t.insights_trend_weeks_ago_fmt, 1),
                fmt1(t.insights_hotspots_hint_fmt, 12),
                fmt1(t.insights_hotspots_truncated_hint_fmt, 800),
                fmt1(t.insights_hotspots_touches_fmt, 3),
            ];
            for out in outputs {
                assert!(
                    !out.contains('{') && !out.contains('}'),
                    "{:?} 模板存在未替换占位符：{out}",
                    lang.code()
                );
            }
            assert!(!t.insights_months.iter().any(|m| m.is_empty()));
            assert!(!t.insights_weekdays.iter().any(|w| w.is_empty()));
        }
    }

    #[test]
    fn stash_action_templates_render_git_stash_braces_literally() {
        let zh = Language::ZhCn.strings();
        let en = Language::EnUs.strings();
        for t in [zh, en] {
            for tmpl in [
                t.repo_act_apply_stash_fmt,
                t.repo_act_pop_stash_fmt,
                t.repo_act_drop_stash_fmt,
                t.repo_act_rename_stash_fmt,
                t.repo_act_export_stash_patch_fmt,
            ] {
                let out = fmt1(tmpl, 3);
                assert!(out.contains("stash@{3}"), "模板应输出字面 stash@{{3}}：{out}");
                assert!(!out.contains("{{") && !out.contains("}}"), "不应残留双括号：{out}");
            }
        }
    }
}
