use super::*;
use ::settings::{Page as Panel, TABS, fetch_minutes};
use anyhow::{Result, anyhow};
use gpui_kit::component::diff::DiffMode;
use repo_session::{Identity, Scope, Transfer};
mod connection;
mod identity;
mod language;
mod panel;
mod rules;
use Field::*;

#[derive(Clone, Copy)]
enum Field {
    GitPath,
    Font,
    Size,
    RepoFont,
    RepoSize,
    Editor,
    Compare,
    CompareArgs,
    Merge,
    MergeArgs,
    Minutes,
    Remote,
    AiCheck,
    UnityMerge,
    RecoveryCount,
    ApiKey,
}

#[derive(Default)]
pub(super) struct Options {
    pub(super) tab: Panel,
    rules: rules::Editor,
    pub(super) report: assistant::ReportView,
    local: bool,
    display: [native::Display; 2],
    trusted: bool,
    ai_recovery: bool,
    error: String,
    initial: Option<Snapshot>,
    bound: bool,
    checking: bool,
    pub(super) saving: bool,
    retention: Option<repo_session::RetentionPlan>,
    remove_key: bool,
    key_test: Cancel,
    feedback: String,
    selectors: Option<connection::Selectors>,
    languages: Option<language::Pickers>,
    ai_language: i18n::Language,
    access: ai_core::RepoAccess,
}

#[derive(PartialEq)]
struct Snapshot {
    inputs: Vec<String>,
    rules: Vec<ai_core::rules::Rule>,
    full_analysis: bool,
    ai: native::AiPreferences,
    display: [native::Display; 2],
    trusted: bool,
    ai_recovery: bool,
    theme: native::ThemePreference,
    language: i18n::Language,
    ai_language: i18n::Language,
    access: ai_core::RepoAccess,
}
impl Desktop {
    fn settings_snapshot(&self, form: &Form, cx: &Context<Self>) -> Snapshot {
        Snapshot {
            ai: self.ai_selection(cx),
            rules: self.options.rules.rows.clone(),
            full_analysis: self.options.rules.full_analysis,
            inputs: form
                .fields
                .iter()
                .enumerate()
                .filter_map(|(n, f)| (n != ApiKey as usize).then_some(f))
                .map(|i| i.read(cx).value().to_string())
                .collect(),
            display: self.options.display.clone(),
            trusted: self.options.trusted,
            ai_recovery: self.options.ai_recovery,
            theme: self.appearance.choice,
            language: i18n::language(),
            ai_language: self.options.ai_language,
            access: self.options.access,
        }
    }
    fn settings_unchanged_except_recovery(&self, form: &Form, cx: &Context<Self>) -> bool {
        let Some(initial) = &self.options.initial else {
            return false;
        };
        let mut current = self.settings_snapshot(form, cx);
        current.ai_recovery = initial.ai_recovery;
        !self.options.remove_key
            && form.fields[ApiKey as usize].read(cx).text().len() == 0
            && !form.fields.iter().any(|i| i.read(cx).is_composing())
            && current == *initial
    }
    pub(super) fn clean_settings(&self, cx: &Context<Self>) -> bool {
        self.form.as_ref().is_some_and(|f| {
            f.id == "settings"
                && self.settings_unchanged_except_recovery(f, cx)
                && self
                    .options
                    .initial
                    .as_ref()
                    .is_some_and(|v| v.ai_recovery == self.options.ai_recovery)
        })
    }
    pub(super) fn select_options_tab(
        &mut self,
        tab: Panel,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.tab == Panel::CommitRules && tab != Panel::CommitRules {
            self.options.rules.close_preview();
        }
        self.options.tab = tab;
        self.enter_ai_panel(w, cx);
        self.focus.focus(w, cx);
        cx.notify();
    }
    pub(super) fn open_options(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let root = self.repo.as_ref().map(Repository::path);
        let project = root
            .and_then(|path| self.prefs.projects.get(path))
            .cloned()
            .unwrap_or_default();
        let global = self.prefs.display.clone();
        let local = project.display.clone().unwrap_or_else(|| global.clone());
        let remote = project
            .auto
            .as_ref()
            .map(|f| f.remote.clone())
            .unwrap_or_else(|| remotes::preferred(&self.refs.remote_names, &self.status.upstream));
        let minutes = project.auto.as_ref().map_or(0, |f| f.minutes);
        let tools = &self.prefs.tools;
        let mut fields: Vec<_> = [
            self.prefs.git.display().to_string(),
            global.font.clone(),
            global.size.to_string(),
            local.font.clone(),
            local.size.to_string(),
            tools.editor.display().to_string(),
            tools.diff.display().to_string(),
            tools.diff_args.clone(),
            tools.merge.display().to_string(),
            tools.merge_args.clone(),
            minutes.to_string(),
            remote,
            project.ai_check.display().to_string(),
            project.unity_merge.display().to_string(),
            self.repo
                .as_ref()
                .and_then(|r| r.recovery_limit().ok())
                .unwrap_or(3)
                .to_string(),
            String::new(),
        ]
        .into_iter()
        .zip(language::placeholders())
        .enumerate()
        .map(|(i, (value, label))| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(i == ApiKey as usize)
                    .placeholder(label)
                    .default_value(value)
            })
        })
        .collect();
        self.options.key_test.cancel();
        self.options.rules.cancel.cancel();
        self.options = Options {
            rules: rules::Editor::new(&self.prefs.commit_rules, &mut fields, w, cx),
            languages: Some(language::Pickers::new(&self.prefs, w, cx)),
            ai_language: self.prefs.ai_language,
            access: self.prefs.ai_access,
            selectors: Some(connection::Selectors::new(
                &self.prefs.ai,
                &fields[ApiKey as usize],
                w,
                cx,
            )),
            local: project.display.is_some(),
            display: [global, local],
            trusted: project.trusted,
            ai_recovery: self.prefs.ai_recovery,
            ..Default::default()
        };
        self.form = Some(Form {
            id: "settings",
            title: i18n::ui().options.into(),
            prompt: i18n::ui().detecting_git_git_lfs_and_git_flow.into(),
            fields,
            action: None,
        });
        self.options.initial = self
            .form
            .as_ref()
            .map(|form| self.settings_snapshot(form, cx));
        self.probe_connection(cx);
        self.focus.focus(w, cx);
        self.probe_tools(cx)
    }

    pub(super) fn apply_display(&mut self, cx: &mut Context<Self>) {
        let display = self
            .prefs
            .display_for(self.repo.as_ref().map(Repository::path));
        self.diff.update(cx, |d, cx| {
            let mode = if display.split {
                DiffMode::Split
            } else {
                DiffMode::Unified
            };
            if d.mode() != mode {
                d.set_selected_lines(None, cx);
                d.set_mode(mode, cx)
            }
        })
    }

    fn draft_options(&self, form: &Form, cx: &Context<Self>) -> Result<native::Preferences> {
        let value = |field: Field| {
            form.fields[field as usize]
                .read(cx)
                .value()
                .trim()
                .to_string()
        };
        let display = |index: usize, font: Field, size: Field| -> Result<native::Display> {
            let mut d = self.options.display[index].clone();
            d.font = value(font);
            d.size = value(size).parse().map_err(|_| {
                anyhow!(i18n::fmt!(
                    font_integer,
                    native::limits::MIN_FONT_SIZE,
                    native::limits::MAX_FONT_SIZE
                ))
            })?;
            d.validate()?;
            Ok(d)
        };
        let mut p = self.prefs.clone();
        if let Some(pickers) = &self.options.selectors {
            pickers.validate(cx)?;
        }
        p.ai = self.ai_selection(cx);
        p.commit_rules = self.options.rules.read(form, cx)?;
        p.theme = self.appearance.choice;
        p.language = i18n::language();
        p.ai_language = self.options.ai_language;
        p.ai_access = self.options.access;
        p.ai_recovery = self.options.ai_recovery;
        p.git = value(GitPath).into();
        p.display = display(0, Font, Size)?;
        p.tools = native::Tools {
            editor: value(Editor).into(),
            diff: value(Compare).into(),
            diff_args: value(CompareArgs),
            merge: value(Merge).into(),
            merge_args: value(MergeArgs),
        };
        if let Some(repo) = &self.repo {
            let project = p.projects.entry(repo.path().to_owned()).or_default();
            project.trusted = self.options.trusted;
            let tool = |field| -> Result<std::path::PathBuf> {
                let path = std::path::PathBuf::from(value(field));
                if path.as_os_str().is_empty() || !self.options.trusted {
                    return Ok(Default::default());
                }
                native::executable(&path)?;
                anyhow::ensure!(
                    !path
                        .canonicalize()?
                        .starts_with(repo.path().canonicalize()?),
                    i18n::ui().validator_must_be_outside_the_repository
                );
                Ok(path)
            };
            project.ai_check = tool(AiCheck)?;
            project.unity_merge = tool(UnityMerge)?;
            anyhow::ensure!(
                project.unity_merge.as_os_str().is_empty()
                    || project
                        .unity_merge
                        .file_stem()
                        .is_some_and(|s| s.eq_ignore_ascii_case("UnityYAMLMerge")),
                i18n::ui().choose_unity_yamlmerge_exe
            );
            project.display = if self.options.local {
                Some(display(1, RepoFont, RepoSize)?)
            } else {
                None
            };
            let minutes =
                fetch_minutes(&value(Minutes), project.trusted).map_err(|e| anyhow!(e))?;
            project.auto = if minutes > 0 {
                let remote = value(Remote);
                anyhow::ensure!(
                    !remote.is_empty(),
                    i18n::ui().auto_fetch_requires_a_remote_name
                );
                let endpoint = project
                    .auto
                    .as_ref()
                    .filter(|f| f.remote == remote)
                    .map(|f| f.endpoint.clone())
                    .unwrap_or_default();
                Some(native::Fetch {
                    minutes,
                    remote,
                    endpoint,
                })
            } else {
                None
            };
            if project == &native::Project::default() {
                p.projects.remove(repo.path());
            }
        }
        Ok(p)
    }

    pub(super) fn save_options(&mut self, form: Form, cx: &mut Context<Self>) {
        // A global-only edit must work even if the active repository is unavailable.
        let enabled = self.options.ai_recovery;
        if self
            .options
            .initial
            .as_ref()
            .is_some_and(|v| v.ai_recovery != enabled)
            && self.settings_unchanged_except_recovery(&form, cx)
        {
            match native::Preferences::save_ai_recovery(enabled) {
                Ok(()) => {
                    self.prefs.ai_recovery = enabled;
                    timings::mark("settings_saved");
                    self.info(i18n::ui().options_saved);
                }
                Err(error) => {
                    self.options.error = format!("{error:#}");
                    self.form = Some(form);
                    self.fail(i18n::ui().options_not_saved);
                }
            }
            return;
        }
        let retention = if let Some(repo) = &self.repo {
            let plan = (|| -> Result<_> {
                let n = form.fields[RecoveryCount as usize]
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or_else(|| anyhow!(i18n::ui().recovery_positive))?;
                if n == repo.recovery_limit()? {
                    return Ok(None);
                }
                Ok(Some(repo.plan_retention(n)?))
            })();
            match plan {
                Err(e) => {
                    self.options.error = e.to_string();
                    self.form = Some(form);
                    return;
                }
                Ok(Some(plan))
                    if !plan.remove.is_empty()
                        && self.options.retention.as_ref() != Some(&plan) =>
                {
                    let names = plan
                        .remove
                        .iter()
                        .map(|g| {
                            format!("{} · {}", g.branch, crate::recovery::time(g.points[0].time))
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.options.error = format!("{}\n{names}", i18n::ui().recovery_cleanup);
                    self.options.retention = Some(plan);
                    self.options.tab = Panel::Repository;
                    self.form = Some(form);
                    return;
                }
                Ok(plan) => plan,
            }
        } else {
            None
        };
        self.options.key_test.cancel();
        if let Some(p) = &self.options.selectors {
            p.agent.cancel.cancel()
        }
        self.options.checking = false;
        let secret = match self.connection_change(&form, cx) {
            Ok(value) => value,
            Err(e) => {
                self.options.error = e.to_string();
                self.form = Some(form);
                return;
            }
        };
        let mut prefs = match self.draft_options(&form, cx) {
            Ok(p) => p,
            Err(e) => {
                self.options.error = e.to_string();
                self.form = Some(form);
                return;
            }
        };
        let repo = self.repo.clone();
        let git = self.prefs.git.clone();
        let tools_changed = prefs.tools != self.prefs.tools;
        let root = self.repo.as_ref().map(Repository::path);
        let display_changed = prefs.display_for(root) != self.prefs.display_for(root);
        let key_changed = secret.is_some();
        self.options.rules.cancel.cancel();
        self.options.rules.preview = None;
        self.options.rules.loading = false;
        if key_changed || prefs.ai != self.prefs.ai {
            self.cancel_ai();
        }
        self.busy = true;
        self.options.saving = true;
        self.info(i18n::ui().validating_options);
        engine::worker(
            cx,
            move || {
                if prefs.git.as_os_str().is_empty() {
                    prefs.git = native::system_git()
                }
                let changed = prefs.git != git;
                if tools_changed {
                    prefs.tools.validate()?;
                }
                let mut report = None;
                if changed {
                    native::executable(&prefs.git)?;
                    Repository::validate_git(&prefs.git)?;
                    report = Some(Repository::tools(&prefs.git));
                }
                if let Some(repo) = repo {
                    let repo = if changed {
                        Repository::open(repo.path(), &prefs.git)?
                    } else {
                        repo
                    };
                    if let Some(fetch) = prefs
                        .projects
                        .get_mut(repo.path())
                        .and_then(|p| p.auto.as_mut())
                        && fetch.endpoint.is_empty()
                    {
                        let plan = repo.sync_plan(git_model::SyncRequest::Fetch {
                            remote: fetch.remote.clone(),
                            tags: false,
                        })?;
                        fetch.endpoint = plan.endpoint().to_owned();
                    }
                }
                if let Some(value) = secret {
                    native::credentials::replace(value.as_ref())?;
                }
                Ok((prefs, report))
            },
            move |s, result, cx| {
                s.busy = false;
                s.options.saving = false;
                let mut retention_failed = false;
                let result = result.and_then(|(prefs, report)| {
                    // Session and layout may have changed while a path was being probed.
                    let mut current = s.prefs.clone();
                    current.git = prefs.git;
                    current.projects = prefs.projects;
                    current.tools = prefs.tools;
                    current.theme = prefs.theme;
                    current.language = prefs.language;
                    current.ai_language = prefs.ai_language;
                    current.ai_access = prefs.ai_access;
                    current.ai_recovery = prefs.ai_recovery;
                    current.display = prefs.display;
                    current.ai = prefs.ai;
                    current.commit_rules = prefs.commit_rules;
                    current.save().map_err(|error| {
                        if key_changed {
                            anyhow!(i18n::fmt!(credential_save_failure, error))
                        } else {
                            error
                        }
                    })?;
                    if s.prefs.git != current.git {
                        s.tab_history.retain(&[]);
                    }
                    if current.commit_rules != s.prefs.commit_rules
                        || current.ai_access != s.prefs.ai_access
                        || current.ai_language != s.prefs.ai_language
                    {
                        s.invalidate_description();
                    }
                    s.prefs = current;
                    if let (Some(repo), Some(plan)) = (&s.repo, retention)
                        && let Err(error) = repo.apply_retention(plan)
                    {
                        retention_failed = true;
                        return Err(error.context(i18n::ui().retention_save_failed));
                    }
                    Ok(report)
                });
                s.refresh_bindings(cx);
                match result {
                    Err(e) => {
                        s.options.error = format!("{e:#}");
                        s.form = Some(form);
                        s.fail(if retention_failed {
                            i18n::ui().retention_save_failed
                        } else {
                            i18n::ui().options_not_saved
                        })
                    }
                    Ok(report) => {
                        if display_changed {
                            s.apply_display(cx);
                        }
                        timings::mark("settings_saved");
                        s.schedule_auto(cx);
                        if let Some(info) = report {
                            s.info(info.replace('\n', " · "));
                            if let Some(repo) = &s.repo {
                                s.open(repo.path().to_owned(), None, cx)
                            }
                        } else {
                            s.info(i18n::ui().options_saved)
                        }
                    }
                }
            },
        )
    }

    pub(super) fn schedule_auto(&mut self, cx: &mut Context<Self>) {
        self.schedule = None;
        let Some(fetch) = self
            .repo
            .as_ref()
            .and_then(|r| self.prefs.scheduled(r.path()))
            .cloned()
        else {
            return;
        };
        let delay = Duration::from_secs(u64::from(fetch.minutes) * 60);
        let epoch = self.epoch.repo;
        self.schedule = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(delay).await;
                if !this
                    .update(cx, |s, cx| {
                        if s.epoch.repo != epoch {
                            return false;
                        }
                        if !s.busy
                            && s.form.is_none()
                            && s.organizer.is_none()
                            && s.context.is_none()
                            && s.status.operation.is_none()
                            && s.status.conflicts == 0
                            && s.menu.is_none()
                        {
                            s.auto_fetch(fetch.clone(), cx)
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        }));
    }

    fn auto_fetch(&mut self, fetch: native::Fetch, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let previous = (self.note.clone(), self.error);
        let task = self.track_transfer(Transfer::background(), cx);
        self.info(i18n::fmt!(auto_fetching, fetch.remote));
        cx.notify();
        engine::worker(
            cx,
            move || repo.auto_fetch(&fetch.remote, &fetch.endpoint, &task),
            move |s, result, cx| {
                s.sync.task = None;
                s.busy = false;
                if result
                    .as_ref()
                    .is_err_and(|e| e.is::<repo_session::MissingGit>())
                {
                    (s.note, s.error) = previous;
                    return;
                }
                s.background_refresh(true, cx);
                match result {
                    Ok(()) => s.info(i18n::ui().auto_fetch_complete),
                    Err(e) => {
                        s.schedule = None;
                        s.fail(i18n::fmt!(auto_fetch_paused_for_this_session, e))
                    }
                }
            },
        );
    }
}
impl Options {
    pub(super) fn focus_order(&self, has_repo: bool) -> Vec<usize> {
        let fields: &[Field] = match self.tab {
            Panel::Git => &[GitPath],
            Panel::Display if self.local => &[RepoFont, RepoSize],
            Panel::Display => &[Font, Size],
            Panel::Tools => &[Editor, Compare, CompareArgs, Merge, MergeArgs],
            Panel::CommitRules => return self.rules.focus_order(),
            Panel::Ai => &[ApiKey],
            Panel::Repository if has_repo && self.trusted => {
                &[Remote, Minutes, RecoveryCount, AiCheck, UnityMerge]
            }
            Panel::Repository if has_repo => &[Remote, Minutes, RecoveryCount],
            Panel::Repository | Panel::Updates => &[],
        };
        fields.iter().map(|&v| v as usize).collect()
    }
}
