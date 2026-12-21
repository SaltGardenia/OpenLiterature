use gpui::{Div, SharedString, div, prelude::*, px, rgb};

use crate::theme;

pub fn icon(name: &str, size: f32, color: u32) -> impl IntoElement {
    gpui::svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .text_color(rgb(color))
        .flex_shrink_0()
}

pub fn section_label(text: &str) -> Div {
    div()
        .text_size(px(9.5))
        .font_family(theme::MONO)
        .font_weight(theme::medium())
        .text_color(rgb(theme::colors().faint))
        .child(text.to_uppercase())
}

pub fn keycap(text: &str) -> Div {
    div()
        .h(px(17.))
        .px(px(5.))
        .flex()
        .items_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(theme::colors().border))
        .bg(rgb(theme::colors().panel))
        .text_size(px(9.))
        .font_family(theme::MONO)
        .text_color(rgb(theme::colors().muted))
        .child(text.to_string())
}

pub fn chip(text: &str, color: u32) -> Div {
    div()
        .h(px(20.))
        .px(px(7.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .bg(rgb(theme::colors().elevated))
        .border_1()
        .border_color(rgb(theme::colors().border))
        .text_size(px(10.))
        .text_color(rgb(color))
        .child(text.to_string())
}

pub fn dot(color: u32) -> Div {
    div().size(px(6.)).rounded(px(3.)).bg(rgb(color))
}

pub fn divider() -> Div {
    div()
        .h(px(1.))
        .w_full()
        .bg(rgb(theme::colors().border_soft))
}
