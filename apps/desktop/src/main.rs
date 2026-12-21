#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod appearance;
mod assets_workflow;
mod assistant;
mod commit;
mod conflicts;
mod context_menu;
mod controls;
mod detail_files;
mod diagnostics;
mod engine;
mod external;
mod file_browser;
mod history_edit;
mod history_labels;
mod ignore;
mod keyboard;
mod layout;
mod monitor;
mod navigation;
mod options;
mod sync;
mod timings;
mod undo;
mod updater;
mod views;
use ::platform as native;
use extension_api::Registry;
use git_model::{Action as Op, Change, Details, Query, Refs, Side, Status};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::{
    component::{
        Sizable,
        diff::{Diff, DiffFile, DiffState},
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
    },
    prelude::*,
    *,
};
use history::Timeline;
use repo_session::{Cancel, Repository, Watch};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use ui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Page {
    #[default]
    Home,
    History,
    Files,
    Stash,
    Search,
}
#[derive(Default)]
struct Epoch {
    repo: u64,
    author: u64,
    status: u64,
    history: u64,
    details: u64,
    diff: u64,
    refs: u64,
}
enum FormAction {
    Git(Op),
    Worktree(repo_session::WorktreePlan),
}
struct Form {
    id: &'static str,
    title: String,
    prompt: String,
    fields: Vec<Entity<InputState>>,
    action: Option<FormAction>,
}
struct Desktop {
    start_in_files: bool,
    start_commit: Option<(String, Option<String>)>,
    preview_latest_stash: bool,
    browser: file_browser::Browser,
    reset_inputs: bool,
    nav: navigation::Navigation,
    scope: history::SearchScope,
    compare_base: Option<String>,
    context: Option<context_menu::Popup>,
    history_view: native::HistoryView,
    files_selected: workspace::Selection,
    blame: Option<Vec<git_model::BlameLine>>,
    blame_scroll: UniformListScrollHandle,
    last_title: String,
    prefs: native::Preferences,
    appearance: appearance::Appearance,
    options: options::Options,
    updater: updater::Updater,
    schedule: Option<Task<()>>,
    identity: Option<(repo_session::Scope, repo_session::Identity)>,
    workflow: Option<repo_session::WorkflowPlan>,
    external: Option<external::Launch>,
    commands: Registry,
    active_panel: Option<Box<dyn extension_api::ReadPanel>>,
    repo_filter: Entity<InputState>,
    repo_query: String,
    ref_filter: Entity<InputState>,
    branch_trees: refs::BranchTrees,
    ref_matches: Arc<HashMap<&'static str, Vec<usize>>>,
    author_filter: Entity<InputState>,
    author_query: String,
    author_line: Option<String>,
    desired: [f32; 3],
    diagnostics: diagnostics::Probe,
    toolbar_cache: Option<views::toolbar::Cached>,
    tab_scroll: ScrollHandle,
    repo: Option<Repository>,
    page: Page,
    watch: Option<Watch>,
    branch_filter: String,
    search: String,
    query: Entity<InputState>,
    timeline: Timeline,
    history_labels: history_labels::Cache,
    status: Arc<Status>,
    refs: Refs,
    stash: Option<git_model::StashEntry>,
    details: Arc<Details>,
    detail_files: detail_files::Files,
    selected: Option<Change>,
    diff: Entity<DiffState>,
    conflict_preview: Option<conflicts::Preview>,
    expand_conflict_draft: bool,
    diff_layout: Option<(Pixels, bool)>,
    expanded_metadata: bool,
    raw: Arc<str>,
    summary: String,
    patch_info: workspace::PatchInfo,
    hunk_page: usize,
    drafts: HashMap<PathBuf, Entity<TextareaState>>,
    draft: Entity<TextareaState>,
    menu: Option<&'static str>,
    keys_state: keyboard::KeyState,
    form: Option<Form>,
    organizer: Option<refs::Draft>,
    organizer_scroll: UniformListScrollHandle,
    hidden: HashSet<&'static str>,
    epoch: Epoch,
    reading: bool,
    busy: bool,
    sync: sync::SyncUi,
    note: String,
    error: bool,
    log_token: Cancel,
    status_token: Cancel,
    status_current: bool,
    status_folder: Option<String>,
    refs_token: Cancel,
    details_token: Cancel,
    diff_token: Cancel,
    timeline_scroll: UniformListScrollHandle,
    focus: FocusHandle,
    amend: Option<commit::Amend>,
    undo: undo::UndoState,
    ai: assistant::State,
    sidebar_scroll: UniformListScrollHandle,
    file_scroll: [UniformListScrollHandle; 3],
    splitter: Option<u8>,
    sidebar: f32,
    list_width: f32,
    history_height: f32,
}
fn repo_title(p: &Path) -> String {
    p.file_name()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn new_draft(window: &mut Window, cx: &mut App) -> Entity<TextareaState> {
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder("输入提交说明…")
            .rows(3)
    })
}
fn registered_commands() -> Registry {
    let mut commands = Registry::default();
    for m in [
        repositories::module(),
        workspace::module(),
        history::module(),
        refs::module(),
        remotes::module(),
        workflows::module(),
        settings::module(),
    ] {
        commands.register(m).expect("模块注册失败");
    }
    #[cfg(feature = "diagnostics")]
    stats::register(&mut commands).expect("测试模块注册失败");

    commands
}

impl Desktop {
    fn new(path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prefs = native::Preferences::load();
        let appearance = appearance::Appearance::new(prefs.theme, window, cx);
        let commands = registered_commands();
        Self::install_keys(window, cx);
        monitor::observe(window, cx);
        if timings::enabled() && std::env::var_os("GITFLUX_UI_PROBE").is_some() {
            // Sample the foreground executor only in an explicit import benchmark.
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                    if this.update(cx, |_, _| timings::mark("ui_pulse")).is_err() {
                        break;
                    }
                }
            })
            .detach()
        }
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入关键词，按 Enter 搜索"));
        cx.subscribe(&query, |this, input, e: &InputEvent, cx| {
            if input.read(cx).is_composing() || this.page != Page::Search || this.form.is_some() {
                return;
            }
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.find(cx)
            }
        })
        .detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let desired = layout::preferences(prefs.layout);
        let [sidebar, list_width, history_height] = desired;
        let ref_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索分支、标签和贮藏"));
        cx.subscribe(&ref_filter, |s, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) && !input.read(cx).is_composing() {
                s.filter_refs(cx)
            }
        })
        .detach();
        let author_filter = cx.new(|cx| InputState::new(window, cx).placeholder("作者姓名或邮箱"));
        cx.subscribe(&author_filter, |s, input, e: &InputEvent, cx| {
            if s.page != Page::History || input.read(cx).is_composing() || s.form.is_some() {
                return;
            }
            let text = input.read(cx).value().trim().to_owned();
            if matches!(e, InputEvent::PressEnter { .. })
                || (matches!(e, InputEvent::Change)
                    && text.is_empty()
                    && !s.author_query.is_empty())
            {
                s.author_query = text;
                s.timeline = Default::default();
                s.timeline_scroll = Default::default();
                s.reset_preview(cx);
                s.load_history(false, cx);
                cx.notify()
            }
        })
        .detach();
        let repo_filter = cx.new(|c| InputState::new(window, c).placeholder("搜索本地仓库"));
        cx.subscribe(&repo_filter, |s, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) && !input.read(cx).is_composing() {
                s.repo_query = input.read(cx).value().trim().to_lowercase();
                cx.notify()
            }
        })
        .detach();
        let flags = std::env::args_os()
            .skip(2)
            .map(|v| v.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        let argument = |name: &str| {
            flags
                .windows(2)
                .find(|p| p[0] == name)
                .map(|p| p[1].clone())
        };
        let mut desktop = Self {
            start_commit: argument("--commit").map(|id| (id, argument("--base"))),
            preview_latest_stash: std::env::args_os()
                .nth(2)
                .is_some_and(|arg| arg == "--stash"),
            start_in_files: std::env::args_os()
                .nth(2)
                .is_some_and(|arg| arg == "--files"),
            browser: file_browser::Browser::new(window, cx),
            reset_inputs: false,
            nav: Default::default(),
            scope: Default::default(),
            compare_base: None,
            context: None,
            history_view: Default::default(),
            files_selected: Default::default(),
            blame: None,
            blame_scroll: Default::default(),
            last_title: String::new(),
            prefs,
            appearance,
            options: Default::default(),
            updater: Default::default(),
            schedule: None,
            identity: None,
            workflow: None,
            external: None,
            commands,
            active_panel: None,
            repo_filter,
            repo_query: String::new(),
            ref_filter,
            branch_trees: Default::default(),
            ref_matches: Default::default(),
            author_filter,
            author_query: String::new(),
            author_line: None,
            desired,
            diagnostics: diagnostics::Probe::new(),
            toolbar_cache: None,
            tab_scroll: Default::default(),
            repo: None,
            page: Page::Home,
            watch: None,
            branch_filter: String::new(),
            search: String::new(),
            query,
            timeline: Timeline::default(),
            history_labels: Default::default(),
            status: Default::default(),
            refs: Refs::default(),
            stash: None,
            details: Default::default(),
            detail_files: detail_files::Files::new(window, cx),
            selected: None,
            conflict_preview: None,
            expand_conflict_draft: false,
            diff_layout: None,
            expanded_metadata: false,
            diff: cx.new(|cx| DiffState::new(vec![], cx)),
            raw: "".into(),
            summary: String::new(),
            patch_info: Default::default(),
            hunk_page: 0,
            drafts: HashMap::new(),
            draft: new_draft(window, cx),
            menu: None,
            keys_state: Default::default(),
            form: None,
            organizer: None,
            organizer_scroll: Default::default(),
            hidden: HashSet::new(),
            epoch: Epoch::default(),
            reading: false,
            busy: false,
            sync: Default::default(),
            note: "就绪".into(),
            error: false,
            log_token: Cancel::default(),
            status_token: Cancel::default(),
            status_current: false,
            status_folder: None,
            refs_token: Cancel::default(),
            details_token: Cancel::default(),
            diff_token: Cancel::default(),
            sidebar_scroll: UniformListScrollHandle::new(),
            file_scroll: Default::default(),
            timeline_scroll: UniformListScrollHandle::new(),
            focus,
            amend: None,
            undo: Default::default(),
            ai: Default::default(),
            splitter: None,
            sidebar: sidebar.clamp(145., 340.),
            list_width: list_width.clamp(228., 1000.),
            history_height: history_height.clamp(135., 1600.),
        };
        desktop.init_updates(window, cx);
        if let Some(path) = path {
            desktop.open(path, None, cx)
        } else if let Some(path) = desktop.prefs.last.clone() {
            desktop.restore_tab(path, cx)
        }
        desktop
    }
}
fn main() {
    #[cfg(windows)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--uninstall-current")
    {
        if let Err(e) = update_windows::setup::uninstall_current() {
            if !std::env::args_os().any(|arg| arg == "--silent") {
                update_windows::setup::error(&format!("GitFlux 卸载失败\n\n{e:#}"));
            }
            std::process::exit(1);
        }
        return;
    }
    timings::init();
    // The installed and portable applications share preferences and AI credentials.
    // Hold this before loading preferences, through the last save on exit.
    #[cfg(windows)]
    let _profile = match update_windows::setup::profile_lease() {
        Ok(guard) => guard,
        Err(e) => {
            update_windows::setup::error(&format!("无法打开 GitFlux\n\n{e:#}"));
            return;
        }
    };
    // Prefer GPUI's HWND swap chain on Windows. Respect explicit overrides
    // and restore the environment before launching any tools or Git children.
    #[cfg(windows)]
    let hwnd_default = std::env::var_os("GPUI_DISABLE_DIRECT_COMPOSITION").is_none();
    #[cfg(windows)]
    if hwnd_default {
        // SAFETY: Windows process-local environment, before GPUI initializes.
        unsafe { std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "1") };
    }
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    application().with_assets(assets::AllAssets).run(move |cx| {
        #[cfg(windows)]
        if hwnd_default {
            // SAFETY: Windows provides thread-safe environment updates.
            unsafe { std::env::remove_var("GPUI_DISABLE_DIRECT_COMPOSITION") };
        }
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let minimum = size(px(layout::MIN[0]), px(layout::MIN[1]));
        let compact = std::env::args_os().skip(2).any(|arg| arg == "--compact");
        let area = cx
            .primary_display()
            .map(|display| display.visible_bounds().size);
        let [width, height] =
            if timings::enabled() && std::env::var("GITFLUX_CASE").as_deref() == Ok("small") {
                layout::MIN
            } else {
                layout::initial_size(area.map(|a| [a.width.into(), a.height.into()]), compact)
            };
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(minimum),
            titlebar: Some(TitlebarOptions {
                title: Some("GitFlux".into()),
                ..component::TitleBar::title_bar_options()
            }),
            ..component::TitleBar::window_options()
        };
        gpui_kit::open_window(opts, cx, move |w, cx| {
            #[cfg(windows)]
            diagnostics::dpi_test(w);
            w.on_next_frame(|_, _| timings::mark("window_next_frame"));
            cx.new(|cx| Desktop::new(path, w, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod registration_tests {
    #[test]
    fn builtins_register_once_without_shadowing_shortcuts() {
        let commands = super::registered_commands();
        assert_eq!(commands.for_key("ctrl-shift-f"), Some("fetch"));
        assert_eq!(commands.for_key("ctrl-alt-f"), Some("criteria"));
        assert_eq!(commands.for_key("ctrl-g"), Some("jump"));
        assert_eq!(commands.for_key("ctrl-alt-e"), Some("edit-current"));
        assert_eq!(commands.for_key("ctrl-alt-d"), Some("diff-external"));
        assert_eq!(commands.for_key("ctrl-,"), Some("settings"));
    }
}
