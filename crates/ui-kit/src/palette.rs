//! One application palette for custom drawing and GPUI Kit widgets.
//! All windows render on GPUI's foreground thread. The local pointer lets
//! paint callbacks and small stateless controls share the same immutable data.
use gpui_kit::{
    App,
    component::{Theme, ThemeMode},
    rgb,
};
use std::cell::Cell;

pub struct Palette {
    pub surface: u32,
    pub text: u32,
    pub muted: u32,
    pub border: u32,
    pub link: u32,
    pub panel: u32,
    pub tint: u32,
    pub hover: u32,
    pub danger: u32,
    pub success: u32,
    pub primary: u32,
    pub primary_hover: u32,
    pub on_fill: u32,
    pub input_border: u32,
    pub scrim: u32,
    pub title_border: u32,
    pub title: u32,
    pub menu_active: u32,
    pub menu_hover: u32,
    pub menu_selection: u32,
    pub ref_active: u32,
    pub ref_text: u32,
    pub ref_hover: u32,
    pub chrome: u32,
    pub nav_active: u32,
    pub splitter_hover: u32,
    pub error_bg: u32,
    pub warning_bg: u32,
    pub warning_panel: u32,
    pub warning: u32,
    pub folder: u32,
    pub file_active: u32,
    pub focus: u32,
    pub raised: u32,
    pub hunk: u32,
    pub row_active: u32,
    pub tag: u32,
    pub remote: u32,
    pub branch: u32,
    pub head: u32,
    pub uncommitted: u32,
    pub lanes: [u32; 9],
}

const LIGHT: Palette = Palette {
    surface: 0xffffff,
    text: 0x202c3b,
    muted: 0x56677c,
    border: 0xdce4eb,
    link: 0x006e69,
    panel: 0xf5f8fa,
    tint: 0xddf5f1,
    hover: 0xeaf1f4,
    danger: 0xae343f,
    success: 0x13704a,
    primary: 0x007971,
    primary_hover: 0x00655e,
    on_fill: 0xffffff,
    input_border: 0xc8d3de,
    scrim: 0x11263559,
    title_border: 0xeef3f6,
    title: 0xedf3f6,
    menu_active: 0xcfe8e7,
    menu_hover: 0xdde9ef,
    menu_selection: 0xd6f0ec,
    ref_active: 0xd9f2ee,
    ref_text: 0x00645e,
    ref_hover: 0xe6eef3,
    chrome: 0xf5f8fa,
    nav_active: 0xd5f1ed,
    splitter_hover: 0x37a89b,
    error_bg: 0xffedef,
    warning_bg: 0xfff7e5,
    warning_panel: 0xfff1d3,
    warning: 0x805117,
    folder: 0x975c13,
    file_active: 0xdbf2ef,
    focus: 0x008e83,
    raised: 0xe5ecf1,
    hunk: 0xeef4f7,
    row_active: 0xdcf3ef,
    tag: 0x885712,
    remote: 0x6149ae,
    branch: 0x226e51,
    head: 0x006c66,
    uncommitted: 0xf2faf9,
    lanes: [
        0x006c66, 0x6942ad, 0x885712, 0x2a5ba6, 0x9e2863, 0x186843, 0x24617b, 0xaa3c2a, 0x78418b,
    ],
};
const DARK: Palette = Palette {
    surface: 0x10141b,
    text: 0xe2e9f1,
    muted: 0x9baabd,
    border: 0x292f39,
    link: 0x48deca,
    panel: 0x151a22,
    tint: 0x1b373a,
    hover: 0x202834,
    danger: 0xf5878b,
    success: 0x62de9b,
    primary: 0x48deca,
    primary_hover: 0x68e8d5,
    on_fill: 0x062724,
    input_border: 0x323c49,
    scrim: 0x03070db0,
    title_border: 0x0d1117,
    title: 0x0d1117,
    menu_active: 0x222e39,
    menu_hover: 0x202833,
    menu_selection: 0x20383c,
    ref_active: 0x1b3339,
    ref_text: 0x64e3d1,
    ref_hover: 0x202934,
    chrome: 0x151a22,
    nav_active: 0x193438,
    splitter_hover: 0x39bdaa,
    error_bg: 0x382229,
    warning_bg: 0x2b261f,
    warning_panel: 0x3c3124,
    warning: 0xefb669,
    folder: 0xefb669,
    file_active: 0x1c3439,
    focus: 0x48deca,
    raised: 0x222934,
    hunk: 0x191f29,
    row_active: 0x172c2f,
    tag: 0xefb669,
    remote: 0xb6a0ff,
    branch: 0x62de9b,
    head: 0x48deca,
    uncommitted: 0x141f26,
    lanes: [
        0x48deca, 0xb6a0ff, 0xefb669, 0x82b4ff, 0xf18aaf, 0x62de9b, 0x6fc7e7, 0xf5878b, 0xd591ff,
    ],
};
thread_local! {
    static CURRENT: Cell<&'static Palette> = const { Cell::new(&DARK) };
}

#[inline]
pub fn palette() -> &'static Palette {
    CURRENT.get()
}

/// Called at startup and when the resolved appearance actually changes.
pub fn set_palette(dark: bool, cx: &mut App) {
    let p = if dark { &DARK } else { &LIGHT };
    CURRENT.set(p);
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    Theme::update(cx, |t| {
        t.background = rgb(p.surface).into();
        t.foreground = rgb(p.text).into();
        t.muted = rgb(p.raised).into();
        t.muted_foreground = rgb(p.muted).into();
        t.border = rgb(p.border).into();
        t.input = rgb(p.input_border).into();
        t.popover = rgb(p.panel).into();
        t.popover_foreground = rgb(p.text).into();
        t.primary = rgb(p.primary).into();
        t.primary_foreground = rgb(p.on_fill).into();
        t.ring = rgb(p.focus).into();
        t.caret = rgb(p.link).into();
        t.radius = gpui_kit::px(6.);
        t.list_hover = rgb(p.hover).into();
        t.list_active = rgb(p.nav_active).into();
        t.list_active_border = rgb(p.focus).into();
        t.title_bar = rgb(p.title).into();
        t.title_bar_border = rgb(p.title_border).into();
        if dark {
            // Diff backgrounds are low-opacity tints of these colors. Use
            // saturated base colors rather than the lighter text colors.
            t.success = rgb(0x2cdb79).into();
            t.danger = rgb(0xef5261).into();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn contrast(a: u32, b: u32) -> f64 {
        let luminance = |rgb: u32| {
            let channel = |shift: u32| {
                let c = f64::from((rgb >> shift) & 255) / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            channel(16) * 0.2126 + channel(8) * 0.7152 + channel(0) * 0.0722
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn text_remains_readable_on_both_palettes() {
        for p in [&DARK, &LIGHT] {
            // Reference badges use the graph node color over a 0x10 alpha tint.
            for fg in p.lanes {
                for bg in [p.row_active, p.surface, p.hover] {
                    let mut tinted = 0;
                    for shift in [0, 8, 16] {
                        let a = (fg >> shift) & 255;
                        let b = (bg >> shift) & 255;
                        tinted |= ((a * 16 + b * 239 + 127) / 255) << shift;
                    }
                    assert!(contrast(fg, tinted) >= 4.5, "{fg:x} on {tinted:x}");
                }
            }
            for (fg, bg) in [
                (p.text, p.surface),
                (p.muted, p.panel),
                (p.link, p.surface),
                (p.text, p.row_active),
                (p.on_fill, p.primary),
                (p.text, p.title),
                (p.link, p.nav_active),
                (p.warning, p.warning_bg),
                (p.danger, p.error_bg),
            ] {
                assert!(contrast(fg, bg) >= 4.5, "{fg:x} on {bg:x}");
            }
        }
    }
}
