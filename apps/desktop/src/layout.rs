//! Worktree window geometry in logical pixels. Preserve user proportions
//! through temporary resizes and snap splitter positions to physical pixels.
pub const HEADER: f32 = 116.;
pub const DEFAULT: [f32; 3] = [210., 492., 354.];

/// Reserve room for the native title bar and resize borders. Input is the
/// visible work area in logical pixels (already adjusted by GPUI for DPI).
pub fn initial_size(area: Option<[f32; 2]>, compact: bool) -> [f32; 2] {
    if compact {
        return [960., 650.];
    }
    let [w, h] = area.unwrap_or([1240., 864.]);
    [
        (w - 40.).floor().clamp(960., 1200.),
        (h - 64.).floor().clamp(650., 800.),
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
pub fn fit(size: [f32; 2], dpi: f32, desired: [f32; 3]) -> [f32; 3] {
    let [width, height] = size;
    let snap = |v: f32| (v * dpi).round() / dpi;
    let [s, l, h] = preferences(Some(desired));
    let sidebar = s.min((width - 666.).clamp(145., 340.));
    let list = l.min((width - sidebar - 348.).max(228.));
    let history = h.min((height - 375.).max(135.));
    [snap(sidebar), snap(list), snap(history)]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_size_follows_work_area() {
        assert_eq!(initial_size(None, false), [1200., 800.]);
        assert_eq!(initial_size(Some([1152., 760.]), false), [1112., 696.]);
        assert_eq!(initial_size(Some([1720., 697.]), false), [1200., 650.]);
        assert_eq!(initial_size(Some([1920., 1080.]), true), [960., 650.]);
    }
    #[test]
    fn dpi_and_resize_restore_user_dimensions() {
        for dpi in [1., 1.25, 1.5, 1.75, 2.] {
            for width in [960., 1024., 1200., 1600.] {
                let [s, l, h] = fit([width, 650.], dpi, [340., 920., 710.]);
                assert!(width - s - l >= 347.);
                assert!(h <= 276.);
                for p in [s, l, h] {
                    assert!((p * dpi - (p * dpi).round()).abs() < 0.01)
                }
            }
        }
        assert_eq!(fit([1200., 800.], 1., DEFAULT), DEFAULT);
        assert_eq!(preferences(Some([f32::NAN, 0., 0.])), DEFAULT);
    }
}
