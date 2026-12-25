use gpui::{
    AnyView, App, AppContext, Div, Render, SharedString, Window, div, prelude::*, px, rgb, rgba,
};

use crate::theme;

struct TooltipLabel {
    text: SharedString,
}

impl Render for TooltipLabel {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(rgb(theme::colors().elevated))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .text_size(theme::ui_text(10.))
            .line_height(theme::ui_text(14.))
            .text_color(rgb(theme::colors().text))
            .child(self.text.clone())
    }
}

/// Hover tooltip for an element. Pass it to `.tooltip(ui::tooltip("..."))`.
pub fn tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_window, cx| cx.new(|_| TooltipLabel { text: text.clone() }).into()
}

pub fn icon(name: &str, size: f32, color: u32) -> impl IntoElement {
    gpui::svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .text_color(rgb(color))
        .flex_shrink_0()
}

pub fn section_label(text: &str) -> Div {
    div()
        .text_size(theme::ui_text(9.5))
        .font_family(theme::MONO)
        .font_weight(theme::medium())
        .text_color(rgb(theme::colors().faint))
        .child(text.to_uppercase())
}

pub fn keycap(text: &str) -> Div {
    div()
        .h(theme::ui_text(13.))
        .px(px(5.))
        .flex()
        .items_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(theme::colors().border))
        .bg(rgb(theme::colors().panel))
        .text_size(theme::ui_text(9.))
        .font_family(theme::MONO)
        .text_color(rgb(theme::colors().muted))
        .child(text.to_string())
}

pub fn chip(text: &str, color: u32) -> Div {
    div()
        .h(theme::ui_text(16.))
        .px(px(7.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .bg(rgb(theme::colors().elevated))
        .border_1()
        .border_color(rgb(theme::colors().border))
        .text_size(theme::ui_text(10.))
        .text_color(rgb(color))
        .child(text.to_string())
}

/// A tag chip with a stable per-tag tint. `color` is allocated by the caller
/// from [`theme::TAG_PALETTE`] so no two visible tags share a color.
pub fn tag_chip(text: &str, color: u32) -> Div {
    div()
        .h(theme::ui_text(16.))
        .px(px(7.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .bg(rgba((color << 8) | 0x18))
        .border_1()
        .border_color(rgba((color << 8) | 0x55))
        .text_size(theme::ui_text(10.))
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
