use super::*;
use repo_session::{CredentialTarget, LoginReason, ResumeSync, SyncLogin};
use zeroize::Zeroizing;

enum Origin {
    Manual(CredentialTarget),
    Sync(SyncLogin),
}

/// Keep the continuation inside the dialog. Esc, Cancel and failed saves all
/// drop it, so a later manual save cannot restart a previous operation.
pub(super) struct Dialog {
    epoch: u64,
    origin: Origin,
}

impl Form {
    pub(super) fn sync_login(&self) -> Option<&SyncLogin> {
        let FormAction::Credentials(dialog) = self.action.as_ref()? else {
            return None;
        };
        match &dialog.origin {
            Origin::Manual(_) => None,
            Origin::Sync(login) => Some(login),
        }
    }

    pub(super) fn credential_button(&self) -> &'static str {
        let ui = i18n::ui();
        let Some(login) = self.sync_login() else {
            return if self.action.is_some() {
                ui.save
            } else {
                ui.next
            };
        };
        match login.resume() {
            ResumeSync::VerifyPush(_) => ui.save_and_verify_push,
            next if next.plan().is_push() => ui.save_and_continue_push,
            next if matches!(next.plan().op(), git_model::SyncRequest::Fetch { .. }) => {
                ui.save_and_continue_fetch
            }
            _ => ui.save_and_continue_pull,
        }
    }
}

impl Dialog {
    fn target(&self) -> &CredentialTarget {
        match &self.origin {
            Origin::Manual(target) => target,
            Origin::Sync(login) => login.credentials(),
        }
    }
    fn prompt(&self) -> String {
        let target = self.target();
        let ui = i18n::ui();
        let mut lines = Vec::new();
        if let Origin::Sync(login) = &self.origin {
            let plan = login.resume().plan();
            let action = remotes::action_name(plan.op());
            let reason = match login.reason() {
                LoginReason::Missing => ui.sync_login_missing,
                LoginReason::Rejected => ui.sync_login_rejected,
                LoginReason::Embedded => "",
            };
            lines.push(match login.resume() {
                ResumeSync::Confirm(_) => i18n::fmt!(sync_login_address, action),
                ResumeSync::Retry(_) => i18n::fmt!(sync_login_retry, reason, action),
                ResumeSync::VerifyPush(_) => i18n::fmt!(sync_login_verify, reason, plan.target()),
            });
        }
        lines.push(i18n::fmt!(
            git_credential_target,
            target.remote(),
            target.url()
        ));
        lines.push(ui.git_credential_hint.into());
        if target.removes_login() {
            lines.push(ui.git_credential_clean.into());
        }
        if target.url().starts_with("http://") {
            lines.push(ui.git_credential_http.into());
        }
        lines.join("\n\n")
    }
}

impl Desktop {
    pub(super) fn open_credentials(
        &mut self,
        remote: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.busy = true;
        self.info(i18n::ui().checking_remote_and_refs);
        self.repo_window_worker(
            w,
            cx,
            move || repo.credential_target(&remote),
            |s, result, w, cx| {
                s.busy = false;
                match result {
                    Err(e) => s.fail(e),
                    Ok(target) => s.credential_form(Origin::Manual(target), w, cx),
                }
            },
        );
    }

    pub(super) fn prompt_or_fail(
        &mut self,
        error: anyhow::Error,
        confirmed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match error.downcast::<SyncLogin>() {
            Ok(login) if login.confirmed() == confirmed && self.form.is_none() => {
                self.credential_form(Origin::Sync(login), w, cx);
            }
            Ok(login) => self.fail(login),
            Err(e) => self.fail(format!("{e:#}")),
        }
    }

    fn credential_form(&mut self, origin: Origin, w: &mut Window, cx: &mut Context<Self>) {
        let dialog = Box::new(Dialog {
            epoch: self.epoch.repo,
            origin,
        });
        let username = dialog.target().username();
        let fields = vec![
            cx.new(|cx| InputState::new(w, cx).default_value(username.to_owned())),
            cx.new(|cx| InputState::new(w, cx).masked(true)),
        ];
        fields[usize::from(!username.is_empty())].update(cx, |input, cx| input.focus(w, cx));
        self.keys_state.confirm = false;
        self.info(i18n::ui().ready);
        self.form = Some(Form {
            id: "git-credentials",
            title: i18n::ui().save_git_credentials.into(),
            prompt: dialog.prompt(),
            fields,
            action: Some(FormAction::Credentials(dialog)),
        });
        cx.notify();
    }

    pub(super) fn accept_credentials(
        &mut self,
        mut form: Form,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = form.fields[0].read(cx).value().trim().to_owned();
        let Some(FormAction::Credentials(dialog)) = form.action.take() else {
            // The remote picker is shown only when there is a choice.
            if !self.refs.remote_names.contains(&account) {
                form.prompt = i18n::ui().choose_a_configured_remote.into();
                self.form = Some(form);
                return;
            }
            return self.open_credentials(account, w, cx);
        };
        if dialog.epoch != self.epoch.repo {
            self.fail(i18n::ui().sync_target_changed);
            return;
        }
        // Skip the general form parser: spaces can be part of a password.
        let password = Zeroizing::new(form.fields[1].read(cx).text().to_string());
        if account.is_empty() || password.is_empty() {
            let field = usize::from(!account.is_empty());
            form.fields[field].update(cx, |input, cx| input.focus(w, cx));
            form.prompt = format!(
                "{}\n\n{}",
                i18n::ui().git_credential_required,
                dialog.prompt()
            );
            form.action = Some(FormAction::Credentials(dialog));
            self.form = Some(form);
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.busy = true;
        self.info(i18n::ui().git_credential_saving);
        self.repo_window_worker(
            w,
            cx,
            move || match dialog.origin {
                Origin::Manual(target) => {
                    repo.save_credentials(&target, &account, &password)?;
                    Ok(None)
                }
                Origin::Sync(login) => repo
                    .save_sync_credentials(login, &account, &password)
                    .map(Some),
            },
            |s, result, w, cx| {
                s.busy = false;
                match result {
                    Ok(Some(next)) => s.resume_sync(next, w, cx),
                    Ok(None) => {
                        s.refresh(true, cx);
                        s.info(i18n::ui().git_credential_saved);
                    }
                    Err(e) => s.fail(e),
                }
            },
        );
    }
}
