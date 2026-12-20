//! Worktree window geometry in logical pixels. Preserve user proportions
//! through temporary resizes and snap splitter positions to physical pixels.
pub const MIN: [f32; 2] = [820., 480.];
pub const FILE_ROW: f32 = 30.;
pub const LOG_FILTERS: f32 = 48.;
pub const LOG_COLUMNS: f32 = 28.;
pub const TITLE: f32 = 38.;
pub const TABS: f32 = 34.;
pub const TOOLBAR: f32 = 54.;
pub const fn header(tabs: bool) -> f32 {
    TITLE + TOOLBAR + if tabs { TABS } else { 0. }
}
pub const fn reserved(tabs: bool) -> f32 {
    header(tabs) + 259.
}
pub const MENU_START: f32 = 100.;
pub const MENU_WIDTH: f32 = 44.;
pub const DEFAULT: [f32; 3] = [210., 330., 350.];

/// Allow for resize borders and desktop margins. Input is the
/// visible work area in logical pixels (already adjusted by GPUI for DPI).
pub fn initial_size(area: Option<[f32; 2]>, compact: bool) -> [f32; 2] {
    let max = if compact { [960., 650.] } else { [1200., 800.] };
    let [w, h] = area.unwrap_or([1240., 864.]);
    [
        (w - 40.).floor().clamp(MIN[0], max[0]),
        (h - 64.).floor().clamp(MIN[1], max[1]),
    ]
}

pub fn preferences(saved: Option<[f32; 3]>) -> [f32; 3] {
    let [s, l, h] = saved
        .filter(|a| a.iter().all(|n| n.is_finite()))
        .unwrap_or(DEFAULT);
    [
        s.clamp(145., 340.),
        l.clamp(228., 1600.),
        h.clamp(135., 1200.),
    ]
}
pub fn fit(size: [f32; 2], dpi: f32, desired: [f32; 3], tabs: bool) -> [f32; 3] {
    let [width, height] = size;
    let snap = |v: f32| (v * dpi).round() / dpi;
    let [s, l, h] = preferences(Some(desired));
    let sidebar = s.min((width - 666.).clamp(145., 340.));
    let list = l.min((width - sidebar - 348.).max(228.));
    let history = h.min((height - reserved(tabs)).max(135.));
    [snap(sidebar), snap(list), snap(history)]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_size_follows_work_area() {
        assert_eq!(initial_size(Some([920., 560.]), false), [880., 496.]);
        assert_eq!(initial_size(Some([960., 540.]), true), [920., 480.]);
        assert_eq!(initial_size(None, false), [1200., 800.]);
        assert_eq!(initial_size(Some([1152., 760.]), false), [1112., 696.]);
        assert_eq!(initial_size(Some([1720., 697.]), false), [1200., 633.]);
        assert_eq!(initial_size(Some([1920., 1080.]), true), [960., 650.]);
    }
    #[test]
    fn dpi_and_resize_restore_user_dimensions() {
        for dpi in [1., 1.25, 1.5, 1.75, 2.] {
            for width in [820., 915., 960., 1024., 1200., 1600.] {
                let [s, l, h] = fit([width, 650.], dpi, [340., 920., 710.], true);
                assert!(width - s - l >= 347.);
                assert!(h <= 650. - reserved(true) + 0.5);
                for p in [s, l, h] {
                    assert!((p * dpi - (p * dpi).round()).abs() < 0.01)
                }
            }
        }
        assert_eq!(fit([1200., 800.], 1., DEFAULT, false), DEFAULT);
        assert_eq!(preferences(Some([f32::NAN, 0., 0.])), DEFAULT);
    }
}
