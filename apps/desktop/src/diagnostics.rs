//! Opt-in, read-only benchmark driver. No synthetic input reaches another app.
mod input;
use super::*;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Probe {
    scenario: String,
    start: Option<Instant>,
    iteration: usize,
    pending: bool,
    done: bool,
    pub diff_ready: bool,
    dpi: f32,
    settled: bool,
    frames: Vec<timings::ScrollSample>,
}
impl Probe {
    pub fn new() -> Self {
        if !timings::enabled() {
            return Self::default();
        }
        Self {
            scenario: std::env::var("GITFLUX_CASE").unwrap_or_default(),
            ..Default::default()
        }
    }
}
impl Desktop {
    pub(super) fn probe_frame(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !timings::enabled() {
            return;
        }
        if self.diagnostics.dpi != w.scale_factor() {
            self.diagnostics.dpi = w.scale_factor();
            timings::viewport(
                w.scale_factor(),
                f32::from(w.viewport_size().width),
                f32::from(w.viewport_size().height),
            );
        }
        if std::mem::take(&mut self.diagnostics.diff_ready) {
            if self.diagnostics.scenario == "diff"
                && self.summary.is_empty()
                && self
                    .raw
                    .lines()
                    .filter(|line| line.starts_with("+// ") && line.len() == 97)
                    .count()
                    == 1000
            {
                timings::mark("fixture_diff_verified");
            }
            w.on_next_frame(|_, _| timings::mark("diff_next_frame"));
        }
        if self.diagnostics.done || self.diagnostics.pending || self.busy || !self.status_current {
            return;
        }
        if !self.diagnostics.settled
            && matches!(self.diagnostics.scenario.as_str(), "scroll" | "memory")
        {
            self.diagnostics.settled = true;
            self.diagnostics.pending = true;
            cx.spawn(async |this, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = this.update(cx, |s, cx| {
                    s.diagnostics.pending = false;
                    cx.notify()
                });
            })
            .detach();
            return;
        }
        match self.diagnostics.scenario.as_str() {
            "pull-recovery" if !self.timeline.rows.is_empty() => {
                self.diagnostics.done = true;
                self.open_recovery(w, cx);
            }
            "ime"
                if self.page == Page::Files
                    && !self.browser.pending
                    && (self.diagnostics.iteration > 0 || !self.raw.is_empty()) =>
            {
                self.input_probe(w, cx)
            }
            "diff" | "select-file"
                if self.page == Page::Files && !self.browser.pending && !self.raw.is_empty() =>
            {
                let repeat = self.diagnostics.scenario == "diff";
                if self.diagnostics.iteration >= if repeat { 30 } else { 1 } {
                    self.diagnostics.done = true;
                    w.on_next_frame(|_, _| timings::mark("probe_done"));
                    return;
                }
                // Wait for the initial watcher reconciliation, then measure the
                // same row-selection path as an ordinary unmodified click.
                if self.diagnostics.start.is_none() {
                    self.diagnostics.start = Some(Instant::now());
                    self.diagnostics.pending = true;
                    cx.spawn(async |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(500))
                            .await;
                        let _ = this.update(cx, |s, cx| {
                            s.diagnostics.pending = false;
                            cx.notify()
                        });
                    })
                    .detach();
                    return;
                }
                let list = &self.browser.list;
                let Some(row) = (0..list.rows.len()).find(|&i| {
                    list.file(&self.status, i)
                        .is_some_and(|f| f.path == "src/config.rs")
                }) else {
                    return;
                };
                self.diagnostics.pending = true;
                let weak = cx.weak_entity();
                w.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.diagnostics.pending = false;
                        s.diagnostics.iteration += 1;
                        timings::mark("file_selected");
                        s.select_file(row, false, false, cx);
                    });
                })
            }
            "memory" if !self.raw.is_empty() && !self.browser.pending => {
                if self.page == Page::History {
                    timings::mark("memory_history");
                    self.enter_files(cx);
                } else if self.page == Page::Files && self.diagnostics.iteration == 0 {
                    self.diagnostics.iteration = 1;
                    let list = &self.browser.list;
                    if let Some(row) = (0..list.rows.len())
                        .find(|&i| list.file(&self.status, i).is_some_and(|f| f.code == 'M'))
                    {
                        self.select_file(row, false, false, cx)
                    }
                } else {
                    self.diagnostics.done = true;
                    w.on_next_frame(|_, _| timings::mark("memory_files"));
                }
            }
            "scroll" if self.timeline.rows.len() >= 150 => {
                let elapsed = self
                    .diagnostics
                    .start
                    .get_or_insert_with(|| {
                        timings::mark("scroll_start");
                        Instant::now()
                    })
                    .elapsed()
                    .as_secs_f32();
                if elapsed >= 30. {
                    self.diagnostics.done = true;
                    timings::end_scroll(&self.diagnostics.frames);
                    return;
                }
                let phase = (elapsed * 1050.) % 4800.;
                let y = if phase < 2400. { phase } else { 4800. - phase };
                self.diagnostics.pending = true;
                // Each completed frame schedules one actual scroll and redraw.
                let weak = cx.weak_entity();
                w.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.diagnostics.pending = false;
                        s.timeline_scroll
                            .0
                            .borrow()
                            .base_handle
                            .set_offset(point(px(0.), px(-y)));
                        timings::scroll_sample(&mut s.diagnostics.frames, y);
                        cx.notify();
                    });
                });
            }
            "search" | "options" | "tools" | "display" | "sync-options" | "updates" | "ai"
                if !self.timeline.rows.is_empty() =>
            {
                self.diagnostics.done = true;
                if self.diagnostics.scenario == "search" {
                    self.trigger("search", w, cx)
                } else {
                    self.open_options(w, cx);
                    self.options.tab = match self.diagnostics.scenario.as_str() {
                        "display" => ::settings::Page::Display,
                        "tools" => ::settings::Page::Tools,
                        "sync-options" => ::settings::Page::Repository,
                        "updates" => ::settings::Page::Updates,
                        "ai" => ::settings::Page::Ai,
                        _ => ::settings::Page::Git,
                    };
                    self.enter_ai_panel(w, cx);
                }
                cx.notify()
            }
            _ => {}
        }
    }
}

#[cfg(windows)]
pub(super) fn dpi_test(w: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            GetClientRect, GetWindowRect, GetWindowThreadProcessId, SendMessageW, WM_DPICHANGED,
        },
    };
    if !timings::enabled() || std::env::var_os("GITFLUX_DPI_TEST").is_none() {
        return;
    }
    let Ok(handle) = HasWindowHandle::window_handle(w) else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    let ptr = raw.hwnd.get();
    // Keep the 200% probe within a 1080p display when requested by check-layout.
    let compact = std::env::var("GITFLUX_DPI_TEST").as_deref() == Ok("compact");
    // Only the benchmark's own HWND. The monitor and user settings stay intact.
    std::thread::spawn(move || {
        let hwnd = ptr as *mut std::ffi::c_void;
        for dpi in [96usize, 120, 144, 168, 192, 96] {
            std::thread::sleep(Duration::from_millis(1800));
            let mut pid = 0;
            let (mut rect, mut client) = (RECT::default(), RECT::default());
            // SAFETY: synchronous send to this process. RECT lives until the
            // message returns. Never post pointers or use another process's HWND.
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != std::process::id()
                    || GetWindowRect(hwnd, &mut rect) == 0
                    || GetClientRect(hwnd, &mut client) == 0
                {
                    return;
                }
                let x = rect.right - rect.left - client.right;
                let y = rect.bottom - rect.top - client.bottom;
                rect.left = 80;
                rect.top = 65;
                let (width, height) = match dpi {
                    _ if compact && dpi >= 144 => (900, 500),
                    168 => (1200, 740),
                    192 => (1200, 650),
                    _ => (1200, 800),
                };
                rect.right = rect.left + width * dpi as i32 / 96 + x;
                rect.bottom = rect.top + height * dpi as i32 / 96 + y;
                SendMessageW(
                    hwnd,
                    WM_DPICHANGED,
                    dpi | (dpi << 16),
                    (&rect as *const RECT) as isize,
                );
            }
            timings::mark(match dpi {
                120 => "dpi_125",
                144 => "dpi_150",
                168 => "dpi_175",
                192 => "dpi_200",
                _ => "dpi_100",
            });
        }
    });
}
