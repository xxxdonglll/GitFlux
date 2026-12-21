use super::*;

impl Desktop {
    pub(crate) fn open_identity(
        &mut self,
        id: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let global = id == "global-user";
        let scope = if global { Scope::Global } else { Scope::Local };
        self.busy = true;
        self.info(i18n::ui().reading_git_identity);
        cx.spawn_in(w, async move |this, cx| {
            let result: Result<_> = cx
                .background_executor()
                .spawn(async move { Ok((repo.identity(Some(scope))?, repo.identity(None)?)) })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.busy = false;
                match result {
                    Err(e) => s.fail(format!("{e:#}")),
                    Ok((old, current)) => {
                        s.identity = Some((scope, old.clone()));
                        let fields = [
                            (i18n::ui().author_name, old.name),
                            (i18n::ui().author_email, old.email),
                        ]
                        .into_iter()
                        .map(|(label, value)| {
                            cx.new(|cx| {
                                InputState::new(w, cx)
                                    .placeholder(label)
                                    .default_value(value)
                            })
                        })
                        .collect::<Vec<_>>();
                        fields[0].update(cx, |input, cx| input.focus(w, cx));
                        let note = if global {
                            i18n::ui().global_identity_hint
                        } else {
                            i18n::ui().changes_apply_only_to_this_repository
                        };
                        s.info(i18n::ui().git_identity_loaded);
                        s.form = Some(Form {
                            id,
                            title: if global {
                                i18n::ui().global_git_identity
                            } else {
                                i18n::ui().repository_identity
                            }
                            .into(),
                            prompt: i18n::fmt!(identity_prompt, note, current.name, current.email),
                            fields,
                            action: None,
                        });
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(crate) fn save_identity(&mut self, new: Identity, cx: &mut Context<Self>) {
        let (Some(repo), Some((scope, old))) = (self.repo.clone(), self.identity.take()) else {
            return;
        };
        self.busy = true;
        engine::worker(
            cx,
            move || {
                repo.set_identity(scope, &old, &new)?;
                repo.identity(None)
            },
            |s, result, cx| {
                s.busy = false;
                s.epoch.author += 1;
                s.author_line = None;
                s.refresh(true, cx);
                match result {
                    Err(e) => s.fail(format!("{e:#}")),
                    Ok(current) => s.info(i18n::fmt!(
                        effective_git_identity,
                        current.name,
                        current.email
                    )),
                }
            },
        )
    }
}
