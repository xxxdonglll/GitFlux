//! GitFlux desktop design primitives. All dimensions in logical pixels.
use gpui_kit::{
    component::{Icon, Sizable},
    *,
};
mod palette;
pub use palette::*;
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
    div()
        .h(px(1.))
        .w_full()
        .flex_shrink_0()
        .bg(rgb(palette().border))
}
pub fn sep() -> Div {
    div()
        .h(px(18.))
        .w(px(1.))
        .mx(px(6.))
        .bg(rgb(palette().border))
}
pub fn button(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
    let hover = if primary {
        palette().primary_hover
    } else {
        palette().hover
    };
    button_base(id, title, primary).hover(move |v| v.bg(rgb(hover)))
}
fn button_base(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
    row()
        .id(id)
        .gap(px(5.))
        .flex_shrink_0()
        .px(px(12.))
        .h(px(31.))
        .whitespace_nowrap()
        .rounded(px(6.))
        .justify_center()
        .text_size(px(13.))
        .border_1()
        .border_color(rgb(if primary {
            palette().primary
        } else {
            palette().border
        }))
        .bg(rgb(if primary {
            palette().primary
        } else {
            palette().panel
        }))
        .text_color(rgb(if primary {
            palette().on_fill
        } else {
            palette().text
        }))
        .cursor_pointer()
        .child(title.into())
}
/// Options within a group use a tinted background so the primary action stays distinct.
pub fn choice(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let p = palette();
    button_base(id, title, false)
        .border_color(rgb(if selected { p.nav_active } else { p.panel }))
        .bg(rgb(if selected { p.nav_active } else { p.panel }))
        .text_color(rgb(if selected { p.link } else { p.text }))
        .hover(move |v| v.bg(rgb(if selected { p.ref_active } else { p.hover })))
}
pub fn count_badge(value: usize) -> Div {
    div()
        .rounded(px(5.))
        .px(px(5.))
        .py(px(1.))
        .text_size(px(11.))
        .bg(rgb(palette().raised))
        .text_color(rgb(palette().text))
        .child(value.to_string())
}
pub fn avatar(name: &str) -> Div {
    let initial = name.chars().next().unwrap_or('•');
    let p = palette();
    let tone = [p.link, p.remote, p.warning, p.branch][initial as usize % 4];
    row()
        .size(px(20.))
        .flex_shrink_0()
        .rounded_full()
        .justify_center()
        .bg(rgba((tone << 8) | 0x27))
        .text_color(rgb(tone))
        .text_size(px(11.))
        .child(initial.to_uppercase().to_string())
}
pub fn empty(label: &str) -> Div {
    row()
        .size_full()
        .justify_center()
        .text_color(rgb(palette().muted))
        .child(label.to_owned())
}
pub fn cell(label: &str, w: f32) -> Div {
    owned_cell(label.to_owned(), w)
}
pub fn owned_cell(label: impl Into<SharedString>, w: f32) -> Div {
    ellipsis(label).w(px(w)).flex_shrink_0().px(px(9.))
}
