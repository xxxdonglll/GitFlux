//! The uninstall selection is local to this dialog. Retry repeats the same
//! request; cancelling before the worker starts has no side effects.
use super::*;
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Confirm,
    Removing,
    Retry,
    Finished,
}

pub(super) struct Removal {
    installed: Existing,
    state: State,
    purge: bool,
    job: Job,
    completed_at: Option<std::time::Instant>,
}

impl Removal {
    pub(super) fn new(installed: Existing) -> Self {
        Self {
            installed,
            state: State::Confirm,
            purge: true,
            job: Job::default(),
            completed_at: None,
        }
    }
    fn hint(&self, w: Dialog) {
        let text = if self.purge {
            i18n::ui().remove_profile_warning
        } else {
            i18n::ui().keep_profile_hint
        };
        w.text(HINT, text);
    }
    fn progress(&self, w: Dialog) {
        let (percent, text) = match self.job.step.load(Ordering::Relaxed) {
            0 => (5, i18n::ui().checking_running_apps),
            1 => (25, i18n::ui().removing_shortcuts),
            2 => (50, i18n::ui().removing_gitflux_files),
            3 if self.purge => (75, i18n::ui().removing_settings_and_local_ai_credentials),
            3 | 4 => (90, i18n::ui().updating_uninstall_registration),
            _ => (100, i18n::ui().uninstall_complete),
        };
        w.text(INFO, text);
        w.text(DETAIL, &i18n::fmt!(complete, percent));
        unsafe {
            // Backward steps are drawn immediately by the native themed control.
            // Avoid showing an almost empty bar beside 100% on fast uninstalls.
            let bar = w.item(BAR);
            SendMessageW(bar, PBM_SETRANGE32, 0, 101);
            SendMessageW(bar, PBM_SETPOS, percent + 1, 0);
            SendMessageW(bar, PBM_SETPOS, percent, 0);
            SendMessageW(bar, PBM_SETRANGE32, 0, 100);
        }
    }
}

impl Flow for Removal {
    const CAPTION: &'static str = i18n::id::UNINSTALL_GITFLUX;
    fn init(&mut self, w: Dialog) {
        w.text(PRODUCT, &format!("GitFlux  {}", self.installed.version));
        w.text(REVIEW_PATH, &self.installed.dir.to_string_lossy());
        w.check(PURGE, true);
        self.render(w);
    }
    fn render(&self, w: Dialog) {
        use State::*;
        let (number, title, sub, button) = match self.state {
            Confirm => (
                1,
                i18n::ui().confirm_gitflux_removal,
                i18n::ui().retained_data_hint,
                i18n::ui().uninstall,
            ),
            Removing => (
                2,
                i18n::ui().uninstalling_gitflux,
                i18n::ui().setup_wait,
                i18n::ui().uninstalling,
            ),
            Retry => (
                2,
                i18n::ui().uninstall_incomplete,
                i18n::ui().your_uninstall_choices_were_kept,
                i18n::ui().retry,
            ),
            Finished => (
                3,
                i18n::ui().uninstall_complete_title,
                i18n::ui().gitflux_removed_for_the_current_user,
                i18n::ui().finish,
            ),
        };
        w.text(NUMBER, &i18n::fmt!(step_of_3, number));
        w.text(TITLE, title);
        w.text(SUBTITLE, sub);
        w.text(IDOK, button);
        for id in PATH..=HINT {
            w.show(
                id,
                match id {
                    HINT => self.state == Confirm,
                    REVIEW_PATH => matches!(self.state, Confirm | Retry),
                    BAR => self.state == Removing,
                    DETAIL => matches!(self.state, Removing | Finished),
                    _ => false,
                },
            );
        }
        w.show(PURGE, self.state == Confirm);
        w.show(BACK, false);
        w.show(IDCANCEL, self.state != Finished);
        unsafe {
            EnableWindow(w.item(IDOK), (self.state != Removing).into());
            EnableWindow(w.item(IDCANCEL), (self.state != Removing).into());
        }
        match self.state {
            Confirm => {
                w.text(INFO, i18n::ui().gitflux_and_its_shortcuts_will_be);
                self.hint(w);
                w.focus(IDCANCEL);
            }
            Removing => self.progress(w),
            Retry => {
                w.text(INFO, i18n::ui().retry_uninstall_hint);
                w.focus(IDOK);
            }
            Finished => {
                w.text(INFO, i18n::ui().uninstall_result);
                w.text(
                    DETAIL,
                    if self.purge {
                        i18n::ui().profile_removed
                    } else {
                        i18n::ui().profile_retained
                    },
                );
                w.focus(IDOK);
            }
        }
    }
    fn navigate(&mut self, w: Dialog, id: i32) -> Result<()> {
        use State::*;
        if self.state == Removing {
            return Ok(());
        }
        match (self.state, id) {
            (_, IDCANCEL) | (Finished, IDOK) => unsafe {
                EndDialog(w.0, (self.state == Finished) as isize);
            },
            (Confirm, PURGE) => {
                self.purge = w.checked(PURGE);
                self.hint(w);
            }
            (_, IDOK) => {
                if self.state == Confirm {
                    self.purge = w.checked(PURGE);
                }
                let purge = self.purge;
                let installed = self.installed.clone();
                self.job
                    .start(w, move |step| uninstall::remove(&installed, purge, step))?;
                self.state = Removing;
                self.render(w);
            }
            _ => (),
        }
        Ok(())
    }
    fn poll(&mut self, w: Dialog) -> Result<()> {
        if self.state != State::Removing {
            return Ok(());
        }
        if let Some(at) = self.completed_at {
            if at.elapsed() >= Duration::from_millis(300) {
                unsafe {
                    KillTimer(w.0, 1);
                }
                self.state = State::Finished;
                self.render(w);
            }
            return Ok(());
        }
        let Some(result) = self.job.finish(w) else {
            self.progress(w);
            return Ok(());
        };
        if let Err(error) = result {
            self.state = State::Retry;
            self.render(w);
            w.text(REVIEW_PATH, &error.to_string());
        } else {
            // Let the native progress bar reach 100% without blocking the UI.
            self.job.step.store(5, Ordering::Relaxed);
            self.progress(w);
            if unsafe { SetTimer(w.0, 1, 40, None) } != 0 {
                self.completed_at = Some(std::time::Instant::now());
            } else {
                self.state = State::Finished;
                self.render(w);
            }
        }
        Ok(())
    }
}
