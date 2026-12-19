//! Restore the user's logical split positions on a monitor transition. Use
//! Win32 work-area coordinates only for the outer, non-maximized frame.
use super::*;

pub(super) fn observe(w: &mut Window, cx: &mut Context<Desktop>) {
    let mut scale = w.scale_factor();
    cx.observe_window_bounds(w, move |s, w, cx| {
        let next = w.scale_factor();
        if (scale - next).abs() < f32::EPSILON {
            return;
        }
        scale = next;
        // An in-flight drag belongs to a different coordinate space. Never
        // persist its old pointer position on the following mouse-up.
        s.splitter = None;
        s.menu = None;
        s.context = None;
        s.keys_state.clear_menu();
        s.toolbar_cache = None;
        #[cfg(windows)]
        w.on_next_frame(move |w, _| {
            if (w.scale_factor() - next).abs() < f32::EPSILON
                && !w.is_maximized()
                && !w.is_fullscreen()
            {
                fit_monitor(w)
            }
        });
        cx.notify();
    })
    .detach();
}

#[cfg(any(windows, test))]
fn constrain(
    [x, y, width, height]: [i32; 4],
    [left, top, right, bottom]: [i32; 4],
) -> Option<[i32; 4]> {
    if width <= 0 || height <= 0 || right <= left || bottom <= top {
        return None;
    }
    let w = width.min(right - left);
    let h = height.min(bottom - top);
    let frame = [x.clamp(left, right - w), y.clamp(top, bottom - h), w, h];
    (frame != [x, y, width, height]).then_some(frame)
}
#[cfg(windows)]
fn fit_monitor(w: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{
            GetWindowRect, IsIconic, IsZoomed, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
        },
    };
    let Ok(handle) = HasWindowHandle::window_handle(w) else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    let hwnd = raw.hwnd.get() as *mut std::ffi::c_void;
    let mut rect = RECT::default();
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the borrowed handle belongs to this live window. Both output
    // structures outlive synchronous Win32 calls. No activation or z-order change.
    unsafe {
        let display = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if display.is_null()
            || IsIconic(hwnd) != 0
            || IsZoomed(hwnd) != 0
            || GetWindowRect(hwnd, &mut rect) == 0
            || GetMonitorInfoW(display, &mut info) == 0
        {
            return;
        }
        let work = info.rcWork;
        if let Some([x, y, width, height]) = constrain(
            [
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            ],
            [work.left, work.top, work.right, work.bottom],
        ) {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::constrain;
    #[test]
    fn mixed_dpi_secondary_screen_handles_negative_origin_and_taskbar() {
        let work = [-1920, -240, 0, 800];
        assert_eq!(
            constrain([-1750, -180, 2400, 1260], work),
            Some([-1920, -240, 1920, 1040])
        );
        assert_eq!(
            constrain([-1000, 10, 1200, 840], work),
            Some([-1200, -40, 1200, 840])
        );
        assert_eq!(constrain([-1200, -40, 1200, 840], work), None);
        assert_eq!(constrain([0, 0, 0, 0], work), None);
    }
}
