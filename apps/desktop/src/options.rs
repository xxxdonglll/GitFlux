use super::*;
use ::settings::{Page as Panel, TABS, fetch_minutes};
use anyhow::{Result, anyhow};
use gpui_kit::component::diff::DiffMode;
use repo_session::{Identity, Scope, Transfer};
mod connection;
mod identity;
mod panel;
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
    ApiKey,
}

#[derive(Default)]
pub(super) struct Options {
    pub(super) tab: Panel,
    local: bool,
    display: [native::Display; 2],
    trusted: bool,
    error: String,
    initial: Option<Snapshot>,
    bound: bool,
    checking: bool,
    remove_key: bool,
    key_test: Cancel,
    feedback: String,
    selectors: Option<connection::Selectors>,
}

#[derive(PartialEq)]
struct Snapshot {
    inputs: Vec<String>,
    ai: native::AiPreferences,
    display: [native::Display; 2],
    trusted: bool,
    theme: native::ThemePreference,
}
impl Desktop {
    fn settings_snapshot(&self, cx: &Context<Self>) -> Option<Snapshot> {
        let form = self.form.as_ref().filter(|f| f.id == "settings")?;
        Some(Snapshot {
            ai: self.ai_selection(cx),
            inputs: form
                .fields
                .iter()
                .take(ApiKey as usize)
                .map(|i| i.read(cx).value().to_string())
                .collect(),
            display: self.options.display.clone(),
            trusted: self.options.trusted,
            theme: self.appearance.choice,
        })
    }
    pub(super) fn clean_settings(&self, cx: &Context<Self>) -> bool {
        self.form.as_ref().is_some_and(|f| {
            f.id == "settings"
                && !self.options.remove_key
                && f.fields[ApiKey as usize].read(cx).text().len() == 0
                && !f.fields.iter().any(|i| i.read(cx).is_composing())
        }) && self.settings_snapshot(cx) == self.options.initial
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
            ("留空使用系统 Git", self.prefs.git.display().to_string()),
            ("界面字体", global.font.clone()),
            ("11 到 16", global.size.to_string()),
            ("仓库字体", local.font.clone()),
            ("11 到 16", local.size.to_string()),
            ("留空使用默认编辑器", tools.editor.display().to_string()),
            ("差异工具 .exe", tools.diff.display().to_string()),
            ("{left} {right}", tools.diff_args.clone()),
            ("合并工具 .exe", tools.merge.display().to_string()),
            ("{base} {local} {remote} {merged}", tools.merge_args.clone()),
            ("0 关闭", minutes.to_string()),
            ("远端名称", remote),
            (
                "可选，仓库外的验证程序 .exe",
                project.ai_check.display().to_string(),
            ),
            (
                "可选，UnityYAMLMerge.exe",
                project.unity_merge.display().to_string(),
            ),
        ]
        .into_iter()
        .map(|(label, value)| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(label)
                    .default_value(value)
            })
        })
        .collect();
        fields.push(cx.new(|cx| {
            InputState::new(w, cx)
                .masked(true)
                .placeholder("输入新的 API Key，留空保留原连接")
        }));
        self.options.key_test.cancel();
        self.options = Options {
            selectors: Some(connection::Selectors::new(
                &self.prefs.ai,
                &fields[ApiKey as usize],
                w,
                cx,
            )),
            local: project.display.is_some(),
            display: [global, local],
            trusted: project.trusted,
            ..Default::default()
        };
        self.form = Some(Form {
            id: "settings",
            title: "选项".into(),
            prompt: "正在检测 Git、Git LFS 和 Git Flow…".into(),
            fields,
            action: None,
        });
        self.options.initial = self.settings_snapshot(cx);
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
            d.size = value(size)
                .parse()
                .map_err(|_| anyhow!("字号应为 11 到 16 的整数"))?;
            d.validate()?;
            Ok(d)
        };
        let mut p = self.prefs.clone();
        if let Some(pickers) = &self.options.selectors {
            pickers.validate(cx)?;
        }
        p.ai = self.ai_selection(cx);
        p.theme = self.appearance.choice;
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
                    "验证程序必须放在仓库外"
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
                "请选择 UnityYAMLMerge.exe"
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
                anyhow::ensure!(!remote.is_empty(), "自动获取需要指定远端名称");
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
        self.options.key_test.cancel();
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
        if key_changed || prefs.ai != self.prefs.ai {
            self.cancel_ai();
        }
        self.busy = true;
        self.info("正在验证选项…");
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
                let result = result.and_then(|(prefs, report)| {
                    // Session and layout may have changed while a path was being probed.
                    let mut current = s.prefs.clone();
                    current.git = prefs.git;
                    current.projects = prefs.projects;
                    current.tools = prefs.tools;
                    current.theme = prefs.theme;
                    current.display = prefs.display;
                    current.ai = prefs.ai;
                    current.save().map_err(|error| {
                        if key_changed {
                            anyhow!("AI 凭据已更新，其他设置保存失败。{error}")
                        } else {
                            error
                        }
                    })?;
                    s.prefs = current;
                    Ok(report)
                });
                match result {
                    Err(e) => {
                        s.options.error = format!("{e:#}");
                        s.form = Some(form);
                        s.fail("选项未保存")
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
                            s.info("已保存选项")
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
        self.info(format!("自动获取 {}…", fetch.remote));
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
                    Ok(()) => s.info("自动获取完成"),
                    Err(e) => {
                        s.schedule = None;
                        s.fail(format!("本次会话已暂停自动获取 · {e:#}"))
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
            Panel::Ai => &[ApiKey],
            Panel::Repository if has_repo && self.trusted => {
                &[Remote, Minutes, AiCheck, UnityMerge]
            }
            Panel::Repository if has_repo => &[Remote, Minutes],
            Panel::Repository | Panel::Updates => &[],
        };
        fields.iter().map(|&v| v as usize).collect()
    }
}
