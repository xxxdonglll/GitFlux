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
            "共用配置的便携版也会恢复默认设置，需重新绑定 AI。\r\n清除本机 DeepSeek 密钥和 ChatGPT 登录凭据，不取消订阅。"
        } else {
            "保留个人配置和本机 AI 凭据。重新安装或使用便携版时可继续使用。"
        };
        w.text(HINT, text);
    }
    fn progress(&self, w: Dialog) {
        let (percent, text) = match self.job.step.load(Ordering::Relaxed) {
            0 => (5, "正在检查程序和文件占用…"),
            1 => (25, "正在移除快捷方式…"),
            2 => (50, "正在移除 GitFlux 程序文件…"),
            3 if self.purge => (75, "正在清理个人配置和本机 AI 凭据…"),
            3 | 4 => (90, "正在更新卸载登记…"),
            _ => (100, "卸载完成。"),
        };
        w.text(INFO, text);
        w.text(DETAIL, &format!("已完成 {percent}%"));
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
    const CAPTION: &'static str = "GitFlux 卸载向导";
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
                "确认卸载 GitFlux",
                "本地仓库、未提交的修改和 Git 登录凭据将保留。",
                "卸载(&U)",
            ),
            Removing => (
                2,
                "正在卸载 GitFlux",
                "请稍候，完成后将自动进入下一步。",
                "卸载中",
            ),
            Retry => (2, "卸载未完成", "已保留本次卸载选项。", "重试(&R)"),
            Finished => (3, "卸载完成", "已为当前用户卸载 GitFlux。", "完成(&F)"),
        };
        w.text(NUMBER, &format!("第 {number} 步 / 3"));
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
                w.text(INFO, "将移除以下位置的 GitFlux 程序及其快捷方式。");
                self.hint(w);
                w.focus(IDCANCEL);
            }
            Removing => self.progress(w),
            Retry => {
                w.text(INFO, "请根据下方提示处理后点击「重试」。");
                w.focus(IDOK);
            }
            Finished => {
                w.text(INFO, "已移除程序、快捷方式和卸载记录。");
                w.text(
                    DETAIL,
                    if self.purge {
                        "个人配置已清理，本机 AI 凭据已移除。\r\n本地仓库和未提交的修改已保留。"
                    } else {
                        "个人配置和本机 AI 凭据已保留。\r\n本地仓库和未提交的修改已保留。"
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
