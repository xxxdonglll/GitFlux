//! Native modal dialog. The worker owns no HWNDs. Only the dialog thread
//! reads/writes controls, polling progress until the install lock is released.
use super::*;
use std::{
    cell::RefCell,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::JoinHandle,
};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::*,
        Input::KeyboardAndMouse::{EnableWindow, SetFocus},
        WindowsAndMessaging::*,
    },
};

const BACK: i32 = 3;
const TITLE: i32 = 101;
const SUBTITLE: i32 = 102;
const NUMBER: i32 = 103;
const INFO: i32 = 110;
const PATH: i32 = 111;
const BROWSE: i32 = 112;
const DESKTOP: i32 = 113;
const MENU: i32 = 114;
const LAUNCH: i32 = 115;
const BAR: i32 = 116;
const DETAIL: i32 = 117;
const REVIEW_PATH: i32 = 118;
const REPLACE: i32 = 119;
const REPAIR: i32 = 120;
const HINT: i32 = 121;
const PRODUCT: i32 = 122;
const PURGE: i32 = 123;

mod removal;
pub(super) fn uninstall(installed: Existing) -> Result<()> {
    show(removal::Removal::new(installed))
}

trait Flow {
    const CAPTION: &'static str;
    fn init(&mut self, w: Dialog);
    fn render(&self, w: Dialog);
    fn navigate(&mut self, w: Dialog, id: i32) -> Result<()>;
    fn poll(&mut self, w: Dialog) -> Result<()>;
    fn after_error(&self, _w: Dialog) {}
}

struct Modal<T> {
    flow: T,
    title_font: HFONT,
}

#[derive(Default)]
struct Job {
    step: Arc<AtomicUsize>,
    worker: Option<JoinHandle<Result<()>>>,
}
impl Job {
    fn start(
        &mut self,
        w: Dialog,
        run: impl FnOnce(&dyn Fn(usize)) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let step = self.step.clone();
        step.store(0, Ordering::Relaxed);
        ensure!(
            unsafe { SetTimer(w.0, 1, 40, None) } != 0,
            i18n::ui().cannot_start_progress_timer
        );
        match std::thread::Builder::new().spawn(move || run(&|i| step.store(i, Ordering::Relaxed)))
        {
            Ok(task) => self.worker = Some(task),
            Err(e) => {
                unsafe {
                    KillTimer(w.0, 1);
                }
                return Err(e.into());
            }
        }
        Ok(())
    }
    fn finish(&mut self, w: Dialog) -> Option<Result<()>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        unsafe {
            KillTimer(w.0, 1);
        }
        Some(
            self.worker.take()?.join().unwrap_or_else(|_| {
                Err(anyhow::anyhow!(i18n::ui().task_stopped_unexpectedly_retry))
            }),
        )
    }
}

fn progress_steps() -> [(usize, &'static str); 6] {
    [
        (4, i18n::ui().checking_destination),
        (15, i18n::ui().reading_package),
        (30, i18n::ui().verifying_and_extracting_files),
        (65, i18n::ui().installing_files),
        (82, i18n::ui().verifying_installation),
        (95, i18n::ui().creating_shortcuts),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Location,
    Review,
    Installing,
    Done,
}
use Page::*;

struct Wizard {
    package: Arc<Package>,
    options: Options,
    page: Page,
    job: Job,
    free: u64,
}

#[derive(Clone, Copy)]
struct Dialog(HWND);
impl Dialog {
    fn item(self, id: i32) -> HWND {
        unsafe { GetDlgItem(self.0, id) }
    }
    fn text(self, id: i32, text: &str) {
        let words: Vec<_> = text.encode_utf16().chain([0]).collect();
        unsafe {
            SetDlgItemTextW(self.0, id, words.as_ptr());
        }
    }
    fn path(self) -> PathBuf {
        let mut buf = [0u16; 1024];
        let len = unsafe { GetDlgItemTextW(self.0, PATH, buf.as_mut_ptr(), buf.len() as i32) };
        PathBuf::from(
            String::from_utf16_lossy(&buf[..len as usize])
                .trim()
                .replace('/', "\\"),
        )
    }
    fn checked(self, id: i32) -> bool {
        unsafe { IsDlgButtonChecked(self.0, id) == BST_CHECKED }
    }
    fn check(self, id: i32, on: bool) {
        unsafe {
            CheckDlgButton(self.0, id, u32::from(on));
        }
    }
    fn focus(self, id: i32) {
        unsafe {
            SetFocus(self.item(id));
        }
    }
    fn show(self, id: i32, visible: bool) {
        unsafe {
            ShowWindow(self.item(id), if visible { SW_SHOW } else { SW_HIDE });
        }
    }
    fn progress(self, step: usize) {
        let (value, label) = progress_steps()[step];
        self.text(INFO, label);
        self.text(DETAIL, &i18n::fmt!(complete_please_wait, value));
        unsafe {
            SendMessageW(self.item(BAR), PBM_SETPOS, value, 0);
        }
    }
}

impl<T: Flow> Modal<T> {
    fn init(&mut self, w: Dialog) {
        // SAFETY: all handles belong to the live dialog or its module. The
        // derived title font stays alive until DialogBoxParamW returns.
        unsafe {
            let icon = LoadIconW(
                GetModuleHandleW(null_mut()),
                std::ptr::without_provenance(1),
            );
            SendMessageW(w.0, WM_SETICON, ICON_BIG as usize, icon as isize);
            let font = SendMessageW(w.0, WM_GETFONT, 0, 0);
            let mut lf = LOGFONTW::default();
            if GetObjectW(
                font as _,
                size_of::<LOGFONTW>() as i32,
                (&mut lf as *mut LOGFONTW).cast(),
            ) > 0
            {
                lf.lfHeight = lf.lfHeight * 3 / 2;
                lf.lfWeight = 600;
                self.title_font = CreateFontIndirectW(&lf);
                SendMessageW(w.item(TITLE), WM_SETFONT, self.title_font as usize, 1);
            }
            let caption: Vec<_> = i18n::localize(T::CAPTION)
                .encode_utf16()
                .chain([0])
                .collect();
            SetWindowTextW(w.0, caption.as_ptr());
        }
        let text = i18n::ui();
        for (control, label) in [
            (BROWSE, text.setup_browse),
            (DESKTOP, text.setup_desktop),
            (MENU, text.setup_menu),
            (LAUNCH, text.setup_launch),
            (REPLACE, text.setup_replace),
            (REPAIR, text.setup_repair),
            (PURGE, text.setup_purge),
            (BACK, text.setup_back),
            (IDOK, text.wizard_next),
            (IDCANCEL, text.cancel),
        ] {
            w.text(control, label);
        }
        self.flow.init(w);
    }
}
impl Flow for Wizard {
    const CAPTION: &'static str = i18n::id::GITFLUX_SETUP;
    fn init(&mut self, w: Dialog) {
        w.show(PURGE, false);
        unsafe {
            SendMessageW(w.item(PATH), EM_SETLIMITTEXT, 1000, 0);
            if self.options.previous.is_some() {
                SendMessageW(w.item(PATH), EM_SETREADONLY, 1, 0);
            }
        }
        w.text(PRODUCT, &format!("GitFlux  {VERSION}"));
        w.text(PATH, &self.options.dir.to_string_lossy());
        w.check(DESKTOP, self.options.desktop);
        w.check(MENU, self.options.menu);
        w.check(LAUNCH, true);
        w.check(REPLACE, true);
        self.render(w);
    }
    fn render(&self, w: Dialog) {
        let page = self.page;
        let previous = self.options.previous.as_ref();
        let same = previous.is_some_and(|p| p.version == VERSION);
        let action = self.options.action();
        let (title, sub) = match page {
            Location if previous.is_some() => (
                i18n::ui().manage_installation,
                i18n::ui().existing_setup_hint,
            ),
            Location => (
                i18n::ui().choose_installation_folder,
                i18n::ui().gitflux_windows_x64_current_user_only,
            ),
            Review => (i18n::ui().review_options, i18n::ui().review_setup_hint),
            Installing => (i18n::ui().installing_gitflux, i18n::ui().setup_wait),
            Done => (
                i18n::ui().installation_complete,
                i18n::ui().gitflux_is_ready,
            ),
        };
        w.text(TITLE, title);
        w.text(SUBTITLE, sub);
        w.text(
            NUMBER,
            &i18n::fmt!(step_of, page as usize + 1, Done as usize + 1),
        );
        w.text(
            IDOK,
            match page {
                Review => action,
                Done => i18n::ui().finish,
                Installing => i18n::ui().installing,
                _ => i18n::ui().wizard_next,
            },
        );
        for id in PATH..=HINT {
            let visible = match id {
                PATH => page == Location,
                BROWSE => page == Location && previous.is_none(),
                REVIEW_PATH | DESKTOP | MENU => page == Review,
                LAUNCH => page == Done,
                BAR => page == Installing,
                DETAIL => page == Installing || (page == Location && !same),
                REPLACE | REPAIR => page == Location && same,
                HINT => page == Location && same,
                _ => false,
            };
            w.show(id, visible);
        }
        w.show(BACK, page == Review);
        w.show(IDCANCEL, page != Done);
        unsafe {
            EnableWindow(w.item(IDOK), (page != Installing).into());
            EnableWindow(w.item(IDCANCEL), (page != Installing).into());
        }
        match page {
            Location => {
                if let Some(p) = previous {
                    w.text(INFO, &i18n::fmt!(installed_version_hint, p.version));
                    if same {
                        w.text(HINT, i18n::ui().replace_or_repair_hint);
                    } else if stable(&p.version).ok() > stable(VERSION).ok() {
                        w.text(DETAIL, i18n::ui().a_newer_version_is_installed_close_setup);
                    } else {
                        w.text(DETAIL, &i18n::fmt!(upgrade_description, VERSION));
                    }
                } else {
                    w.text(INFO, i18n::ui().edit_the_path_or_click_browse);
                    let need = paths::required_mb(self.package.release.length);
                    w.text(DETAIL, &i18n::fmt!(allow_at_least_mb_for_gitflux, need));
                }
            }
            Review => {
                w.text(
                    INFO,
                    &i18n::fmt!(gitflux_gb_free, action, VERSION, self.free as f64 / 1024.0),
                );
                w.text(REVIEW_PATH, &self.options.dir.to_string_lossy());
            }
            Installing => w.progress(0),
            Done => w.text(
                INFO,
                &i18n::fmt!(gitflux_complete_click_finish_to_exit, VERSION, action),
            ),
        }
        if page != Installing {
            w.focus(IDOK)
        }
    }
    fn navigate(&mut self, w: Dialog, id: i32) -> Result<()> {
        if self.page == Installing {
            return Ok(());
        }
        if id == IDCANCEL {
            unsafe {
                EndDialog(w.0, 0);
            }
            return Ok(());
        }
        if id == BROWSE && self.page == Location && self.options.previous.is_none() {
            if let Some(path) = shell::browse(windows::Win32::Foundation::HWND(w.0), &w.path())? {
                w.text(PATH, &path.to_string_lossy());
            }
            return Ok(());
        }
        self.page = match (self.page, id) {
            (Review, BACK) => Location,
            (Location, IDOK) => {
                if self.options.previous.is_none() {
                    self.options.dir = w.path()
                }
                self.free = paths::check(
                    &self.options.dir,
                    self.options.previous.as_ref(),
                    self.package.release.length,
                )?;
                self.options.repair = w.checked(REPAIR);
                Review
            }
            (Review, IDOK) => {
                let package = self.package.clone();
                // The dialog keeps the checkboxes alive across Back and Retry.
                // Snapshot their latest state only when installation starts.
                let mut options = self.options.clone();
                options.desktop = w.checked(DESKTOP);
                options.menu = w.checked(MENU);
                self.job
                    .start(w, move |step| package.install(&options, step))?;
                Installing
            }
            (Done, IDOK) => {
                if w.checked(LAUNCH) {
                    Install(self.options.dir.clone()).start(&[])?;
                }
                unsafe {
                    EndDialog(w.0, 1);
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.render(w);
        Ok(())
    }

    fn poll(&mut self, w: Dialog) -> Result<()> {
        if self.page != Installing {
            return Ok(());
        }
        let Some(result) = self.job.finish(w) else {
            w.progress(self.job.step.load(Ordering::Relaxed));
            return Ok(());
        };
        self.page = if result.is_ok() { Done } else { Review };
        self.render(w);
        result
    }
    fn after_error(&self, w: Dialog) {
        if self.page == Location {
            w.focus(PATH)
        }
    }
}

// SAFETY: the modal dialog runs on the thread owning state. Nested Win32
// messages may paint but cannot borrow state while a command is in progress.
unsafe extern "system" fn callback<T: Flow>(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    let w = Dialog(hwnd);
    unsafe {
        match msg {
            WM_INITDIALOG => SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp),
            WM_CTLCOLORSTATIC | WM_CTLCOLORDLG => {
                let id = if msg == WM_CTLCOLORSTATIC {
                    GetDlgCtrlID(lp as HWND)
                } else {
                    0
                };
                let color = match id {
                    // COLORREF uses BGR. Keep native controls on the light surface.
                    TITLE => 0x3b2c20,
                    NUMBER | PRODUCT => 0x696e00,
                    SUBTITLE | DETAIL | HINT => 0x7c6756,
                    _ => 0x3b2c20,
                };
                SetTextColor(wp as _, color);
                SetBkColor(wp as _, 0xffffff);
                return GetStockObject(WHITE_BRUSH) as isize;
            }
            WM_COMMAND | WM_CLOSE | WM_TIMER => 0,
            _ => return 0,
        };
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Modal<T>>;
        if state.is_null() {
            return 0;
        }
        let Ok(mut wizard) = (*state).try_borrow_mut() else {
            return 0;
        };
        let result = match msg {
            WM_INITDIALOG => {
                wizard.init(w);
                return 0;
            }
            WM_TIMER if wp == 1 => wizard.flow.poll(w),
            WM_CLOSE => wizard.flow.navigate(w, IDCANCEL),
            WM_COMMAND if wp >> 16 == 0 => wizard.flow.navigate(w, (wp & 0xffff) as i32),
            _ => return 0,
        };
        if let Err(e) = result {
            let text: Vec<_> = format!("{e:#}").encode_utf16().chain([0]).collect();
            let caption: Vec<_> = i18n::localize(T::CAPTION)
                .encode_utf16()
                .chain([0])
                .collect();
            MessageBoxW(
                hwnd,
                text.as_ptr(),
                caption.as_ptr(),
                MB_ICONWARNING | MB_OK,
            );
            wizard.flow.after_error(w);
        }
    }
    1
}

pub(super) fn run(package: Package, options: Options) -> Result<()> {
    show(Wizard {
        page: Location,
        package: Arc::new(package),
        options,
        job: Job::default(),
        free: 0,
    })
}
fn show<T: Flow>(flow: T) -> Result<()> {
    let wizard = RefCell::new(Modal {
        flow,
        title_font: null_mut(),
    });
    // SAFETY: this call is synchronous. The callback cannot outlive wizard.
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        });
        let result = DialogBoxParamW(
            GetModuleHandleW(null_mut()),
            101usize as *const u16,
            null_mut(),
            Some(callback::<T>),
            (&wizard as *const RefCell<Modal<T>>) as isize,
        );
        if result == -1 {
            return Err(std::io::Error::last_os_error())
                .with_context(|| i18n::fmt!(cannot_open, i18n::localize(T::CAPTION)));
        }
        let font = wizard.into_inner().title_font;
        if !font.is_null() {
            DeleteObject(font);
        }
    }
    Ok(())
}
