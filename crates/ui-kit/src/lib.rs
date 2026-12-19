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
        .h(px(30.))
        .w(px(1.))
        .mx(px(6.))
        .bg(rgb(palette().border))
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
        .border_color(rgb(if primary {
            palette().primary
        } else {
            palette().input_border
        }))
        .bg(rgb(if primary {
            palette().primary
        } else {
            palette().surface
        }))
        .text_color(rgb(if primary {
            palette().on_fill
        } else {
            palette().text
        }))
        .cursor_pointer()
        .hover(move |d| {
            d.bg(rgb(if primary {
                palette().primary_hover
            } else {
                palette().hover
            }))
        })
        .child(title.into())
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
    ellipsis(label)
        .w(px(w))
        .flex_shrink_0()
        .px(px(9.))
        .border_l_1()
        .border_color(rgb(palette().border))
}
