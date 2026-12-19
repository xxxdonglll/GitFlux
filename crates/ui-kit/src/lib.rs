//! GitFlux desktop design primitives. All dimensions in logical pixels.
use gpui_kit::{
    component::{Icon, Sizable},
    *,
};
pub const EDGE: u32 = 0xd6dce5;
pub const INK: u32 = 0x263442;
pub const MUTED: u32 = 0x5d6a7b;
pub const BLUE: u32 = 0x1262c9;
pub const TINT: u32 = 0xe3efff;
pub const PAPER: u32 = 0xffffff;
pub const SOFT: u32 = 0xf5f7fa;
pub const OVER: u32 = 0xedf3fa;
pub const RED: u32 = 0xb02a30;
pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
pub fn flex() -> Div {
    div().flex_1().min_w_0().min_h_0()
}
pub fn ellipsis(s: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(s.into())
}
pub fn icon(name: &str, n: f32, color: u32) -> Icon {
    Icon::default()
        .path(format!("icons/{name}.svg"))
        .with_size(px(n))
        .text_color(rgb(color))
}
pub fn divider() -> Div {
    div().h(px(1.)).w_full().flex_shrink_0().bg(rgb(EDGE))
}
pub fn sep() -> Div {
    div().h(px(30.)).w(px(1.)).mx(px(6.)).bg(rgb(EDGE))
}
pub fn button(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
    row()
        .id(id)
        .gap(px(5.))
        .flex_shrink_0()
        .px(px(12.))
        .h(px(29.))
        .rounded(px(3.))
        .justify_center()
        .text_size(px(13.))
        .border_1()
        .border_color(rgb(if primary { BLUE } else { 0xbfc9d5 }))
        .bg(rgb(if primary { BLUE } else { PAPER }))
        .text_color(rgb(if primary { PAPER } else { INK }))
        .cursor_pointer()
        .hover(move |d| d.bg(rgb(if primary { 0x004aa7 } else { OVER })))
        .child(title.into())
}
pub fn empty(label: &str) -> Div {
    row()
        .size_full()
        .justify_center()
        .text_color(rgb(MUTED))
        .child(label.to_owned())
}
pub fn cell(label: &str, w: f32) -> Div {
    owned_cell(label.to_owned(), w)
}
pub fn owned_cell(label: impl Into<SharedString>, w: f32) -> Div {
    ellipsis(label)
        .w(px(w))
        .flex_shrink_0()
        .px(px(9.))
        .border_l_1()
        .border_color(rgb(EDGE))
}
pub const LANES: [u32; 9] = [
    0x1967cf, 0xe66b20, 0x269e65, 0x9c56cf, 0xd33c71, 0x188d9d, 0x5e74bc, 0xc88713, 0x735ac5,
];
