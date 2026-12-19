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
    pub tabs: u32,
    pub title: u32,
    pub menu_active: u32,
    pub menu_hover: u32,
    pub menu_selection: u32,
    pub home_tab: u32,
    pub inactive_tab: u32,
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
    pub avatar: u32,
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
    text: 0x263442,
    muted: 0x5d6a7b,
    border: 0xd6dce5,
    link: 0x1262c9,
    panel: 0xf5f7fa,
    tint: 0xe3efff,
    hover: 0xedf3fa,
    danger: 0xb02a30,
    success: 0x168454,
    primary: 0x1262c9,
    primary_hover: 0x004aa7,
    on_fill: 0xffffff,
    input_border: 0xbfc9d5,
    scrim: 0x15274452,
    tabs: 0x0e459f,
    title: 0x0e459f,
    menu_active: 0x336abd,
    menu_hover: 0x265ca9,
    menu_selection: 0xcfe5ff,
    home_tab: 0xd7e6fa,
    inactive_tab: 0xf0f3f7,
    ref_active: 0xd5e6fb,
    ref_text: 0x1058af,
    ref_hover: 0xe7ecf3,
    chrome: 0xf5f5f5,
    nav_active: 0x156ac7,
    splitter_hover: 0x739edb,
    error_bg: 0xffeeee,
    warning_bg: 0xfff7df,
    warning_panel: 0xfff2cf,
    warning: 0x805117,
    folder: 0xa96a0c,
    file_active: 0xcce9f7,
    focus: 0x3cb1e6,
    raised: 0xeeeeee,
    hunk: 0xf1f6fb,
    avatar: 0xa3afbd,
    row_active: 0xbbdeff,
    tag: 0x925d00,
    remote: 0xad4055,
    branch: 0x397a4e,
    head: 0x1b61ad,
    uncommitted: 0xf5f9ff,
    lanes: [
        0x1967cf, 0xe66b20, 0x269e65, 0x9c56cf, 0xd33c71, 0x188d9d, 0x5e74bc, 0xc88713, 0x735ac5,
    ],
};
const DARK: Palette = Palette {
    surface: 0x171c22,
    text: 0xe3e9f0,
    muted: 0xaab7c6,
    border: 0x353f4b,
    link: 0x79b8ff,
    panel: 0x1e242c,
    tint: 0x203751,
    hover: 0x2b3542,
    danger: 0xff9d9b,
    success: 0x80daa5,
    primary: 0x1769bc,
    primary_hover: 0x2076cf,
    on_fill: 0xffffff,
    input_border: 0x465568,
    scrim: 0x060a1094,
    tabs: 0x10151b,
    title: 0x232931,
    menu_active: 0x3a485a,
    menu_hover: 0x303b49,
    menu_selection: 0x21476e,
    home_tab: 0x212d3e,
    inactive_tab: 0x242c37,
    ref_active: 0x1c3c5d,
    ref_text: 0x9accff,
    ref_hover: 0x2a3542,
    chrome: 0x1e242c,
    nav_active: 0x164879,
    splitter_hover: 0x5289c8,
    error_bg: 0x42242b,
    warning_bg: 0x352b1c,
    warning_panel: 0x47351c,
    warning: 0xffd292,
    folder: 0xeabe75,
    file_active: 0x163e61,
    focus: 0x5cabf3,
    raised: 0x2b333e,
    hunk: 0x213044,
    avatar: 0x455668,
    row_active: 0x164879,
    tag: 0xefbe79,
    remote: 0xffa3b4,
    branch: 0x89dbab,
    head: 0x87c4ff,
    uncommitted: 0x1c2633,
    lanes: [
        0x79b8ff, 0xf29960, 0x57d19b, 0xc28af6, 0xf083ad, 0x45c3cf, 0x9baeff, 0xe6b956, 0xb2a2ff,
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
        t.caret = rgb(p.text).into();
        t.list_hover = rgb(p.hover).into();
        t.title_bar = rgb(p.title).into();
        t.title_bar_border = rgb(p.tabs).into();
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
            for (fg, bg) in [
                (p.text, p.surface),
                (p.muted, p.panel),
                (p.link, p.surface),
                (p.text, p.row_active),
                (p.on_fill, p.primary),
                (p.on_fill, p.title),
                (p.on_fill, p.nav_active),
                (p.warning, p.warning_bg),
                (p.danger, p.error_bg),
            ] {
                assert!(contrast(fg, bg) >= 4.5, "{fg:x} on {bg:x}");
            }
        }
    }
}
