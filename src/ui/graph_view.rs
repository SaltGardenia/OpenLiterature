//! Obsidian-style graph view built from `[[wikilinks]]` in item markdown files.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::{
    AnyElement, Bounds, Context, Entity, EventEmitter, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, Pixels, Render, ScrollEvent, Subscription, Window, canvas, div,
    point, prelude::*, px, relative, rgb, rgba,
};
use gpui_component::slider::{Slider, SliderEvent, SliderState, SliderValue};

use crate::{
    i18n::tr,
    theme,
    ui::{self, tooltip},
};

const MAX_FILES: usize = 4000;

#[derive(Clone, Debug)]
struct GraphNode {
    label: String,
    path: Option<PathBuf>,
    degree: usize,
}

#[derive(Clone, Copy, Debug)]
struct DragState {
    node: usize,
    start: (f32, f32),
    moved: bool,
}

#[derive(Clone, Copy, Debug)]
struct Appearance {
    arrows: bool,
    text_opacity: f32,
    node_scale: f32,
    link_width: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            arrows: false,
            text_opacity: 1.0,
            node_scale: 1.0,
            link_width: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Forces {
    center: f32,
    repel: f32,
    attract: f32,
    distance: f32,
}

impl Default for Forces {
    fn default() -> Self {
        Self {
            center: 0.52,
            repel: 10.0,
            attract: 1.0,
            distance: 250.0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum GraphEvent {
    OpenNote(PathBuf),
}

pub struct GraphView {
    nodes: Vec<GraphNode>,
    links: Vec<(usize, usize)>,
    positions: Vec<(f32, f32)>,
    zoom: f32,
    pan: (f32, f32),
    drag: Option<DragState>,
    pan_drag: Option<((f32, f32), (f32, f32))>,
    viewport: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    appearance: Appearance,
    forces: Forces,
    settings_open: bool,
    opacity_slider: Entity<SliderState>,
    node_slider: Entity<SliderState>,
    link_slider: Entity<SliderState>,
    center_slider: Entity<SliderState>,
    repel_slider: Entity<SliderState>,
    attract_slider: Entity<SliderState>,
    distance_slider: Entity<SliderState>,
    _subscriptions: Vec<Subscription>,
}

fn make_slider(
    cx: &mut Context<GraphView>,
    min: f32,
    max: f32,
    step: f32,
    value: f32,
) -> Entity<SliderState> {
    cx.new(|_| {
        SliderState::new()
            .min(min)
            .max(max)
            .step(step)
            .default_value(value)
    })
}

fn slider_value(value: SliderValue) -> f32 {
    match value {
        SliderValue::Single(value) => value,
        SliderValue::Range(start, _) => start,
    }
}

/// Returns the slider's value and whether the interaction just ended, which is
/// the signal to recompute the force layout once instead of on every tick.
fn event_value(event: &SliderEvent) -> (f32, bool) {
    match event {
        SliderEvent::Change(value) => (slider_value(*value), false),
        SliderEvent::Release(value) => (slider_value(*value), true),
    }
}

impl EventEmitter<GraphEvent> for GraphView {}

impl GraphView {
    pub fn new(root: &Path, note_titles: &[(PathBuf, String)], cx: &mut Context<Self>) -> Self {
        let (nodes, links) = scan_graph(root, note_titles);
        let forces = Forces::default();
        let positions = layout(nodes.len(), &links, &forces);
        let opacity_slider = make_slider(cx, 0.0, 1.0, 0.05, 1.0);
        let node_slider = make_slider(cx, 0.5, 2.5, 0.1, 1.0);
        let link_slider = make_slider(cx, 0.5, 4.0, 0.1, 1.0);
        let center_slider = make_slider(cx, 0.0, 1.0, 0.01, 0.52);
        let repel_slider = make_slider(cx, 1.0, 30.0, 0.5, 10.0);
        let attract_slider = make_slider(cx, 0.0, 3.0, 0.05, 1.0);
        let distance_slider = make_slider(cx, 60.0, 480.0, 10.0, 250.0);
        let mut subscriptions = Vec::new();
        subscriptions.push(
            cx.subscribe(&opacity_slider, |this, _, event: &SliderEvent, cx| {
                let (value, _) = event_value(event);
                this.appearance.text_opacity = value;
                cx.notify();
            }),
        );
        subscriptions.push(
            cx.subscribe(&node_slider, |this, _, event: &SliderEvent, cx| {
                let (value, _) = event_value(event);
                this.appearance.node_scale = value;
                cx.notify();
            }),
        );
        subscriptions.push(
            cx.subscribe(&link_slider, |this, _, event: &SliderEvent, cx| {
                let (value, _) = event_value(event);
                this.appearance.link_width = value;
                cx.notify();
            }),
        );
        subscriptions.push(
            cx.subscribe(&center_slider, |this, _, event: &SliderEvent, cx| {
                let (value, released) = event_value(event);
                this.forces.center = value;
                if released {
                    this.relayout();
                }
                cx.notify();
            }),
        );
        subscriptions.push(
            cx.subscribe(&repel_slider, |this, _, event: &SliderEvent, cx| {
                let (value, released) = event_value(event);
                this.forces.repel = value;
                if released {
                    this.relayout();
                }
                cx.notify();
            }),
        );
        subscriptions.push(
            cx.subscribe(&attract_slider, |this, _, event: &SliderEvent, cx| {
                let (value, released) = event_value(event);
                this.forces.attract = value;
                if released {
                    this.relayout();
                }
                cx.notify();
            }),
        );
        subscriptions.push(
            cx.subscribe(&distance_slider, |this, _, event: &SliderEvent, cx| {
                let (value, released) = event_value(event);
                this.forces.distance = value;
                if released {
                    this.relayout();
                }
                cx.notify();
            }),
        );
        Self {
            nodes,
            links,
            positions,
            zoom: 1.0,
            pan: (0.0, 0.0),
            drag: None,
            pan_drag: None,
            viewport: Rc::new(Cell::new(None)),
            appearance: Appearance::default(),
            forces,
            settings_open: false,
            opacity_slider,
            node_slider,
            link_slider,
            center_slider,
            repel_slider,
            attract_slider,
            distance_slider,
            _subscriptions: subscriptions,
        }
    }

    fn relayout(&mut self) {
        self.positions = layout(self.nodes.len(), &self.links, &self.forces);
    }

    fn display_pos(&self, index: usize) -> (f32, f32) {
        let (x, y) = self.positions[index];
        (
            0.5 + (x - 0.5) * self.zoom + self.pan.0,
            0.5 + (y - 0.5) * self.zoom + self.pan.1,
        )
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = (zoom * 100.0).round() / 100.0;
        cx.notify();
    }

    fn on_mouse_down(&mut self, node: usize, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        let (x, y) = self.display_pos(node);
        self.drag = Some(DragState {
            node,
            start: (x, y),
            moved: false,
        });
        cx.stop_propagation();
    }

    fn start_pan(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some((origin_x, origin_y, width, height)) = self.viewport.get() else {
            return;
        };
        let start = (
            (f32::from(event.position.x) - origin_x) / width.max(1.0),
            (f32::from(event.position.y) - origin_y) / height.max(1.0),
        );
        self.pan_drag = Some((start, self.pan));
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !event.dragging() {
            let cleared = self.pan_drag.take().is_some() | self.drag.take().is_some();
            if cleared {
                cx.notify();
            }
            return;
        }
        if let Some((start, pan_start)) = self.pan_drag {
            if !event.dragging() {
                return;
            }
            let Some((origin_x, origin_y, width, height)) = self.viewport.get() else {
                return;
            };
            let x = (f32::from(event.position.x) - origin_x) / width.max(1.0);
            let y = (f32::from(event.position.y) - origin_y) / height.max(1.0);
            self.pan = (pan_start.0 + x - start.0, pan_start.1 + y - start.1);
            cx.notify();
            return;
        }
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        if !event.dragging() {
            return;
        }
        let Some((origin_x, origin_y, width, height)) = self.viewport.get() else {
            return;
        };
        let x = (f32::from(event.position.x) - origin_x) / width.max(1.0);
        let y = (f32::from(event.position.y) - origin_y) / height.max(1.0);
        let distance = ((x - drag.start.0).powi(2) + (y - drag.start.1).powi(2)).sqrt();
        if distance > 0.008 {
            drag.moved = true;
        }
        let node = drag.node;
        let position = &mut self.positions[node];
        *position = (
            0.5 + (x.clamp(0.04, 0.96) - 0.5) / self.zoom,
            0.5 + (y.clamp(0.04, 0.96) - 0.5) / self.zoom,
        );
        cx.notify();
    }

    fn on_mouse_up(&mut self, _event: &MouseUpEvent, cx: &mut Context<Self>) {
        self.pan_drag = None;
        let Some(drag) = self.drag.take() else {
            cx.notify();
            return;
        };
        if !drag.moved {
            if let Some(path) = self.nodes[drag.node].path.clone() {
                cx.emit(GraphEvent::OpenNote(path));
            }
        }
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = match event.delta {
            gpui::ScrollDelta::Pixels(delta) => f32::from(delta.y),
            gpui::ScrollDelta::Lines(delta) => delta.y * 18.0,
        };
        if delta.abs() < 0.01 {
            return;
        }
        let zoom = (self.zoom * (1.0 + delta * 0.0015)).clamp(0.45, 2.6);
        self.set_zoom(zoom, cx);
        cx.stop_propagation();
    }
    fn settings_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let opacity = slider_value(self.opacity_slider.read(cx).value());
        let node = slider_value(self.node_slider.read(cx).value());
        let link = slider_value(self.link_slider.read(cx).value());
        let center = slider_value(self.center_slider.read(cx).value());
        let repel = slider_value(self.repel_slider.read(cx).value());
        let attract = slider_value(self.attract_slider.read(cx).value());
        let distance = slider_value(self.distance_slider.read(cx).value());
        let row = |label: &'static str, value: String, state: &Entity<SliderState>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .text_size(theme::ui_text(9.5))
                                .text_color(rgb(theme::colors().text))
                                .child(label),
                        )
                        .child(
                            div()
                                .text_size(theme::ui_text(8.5))
                                .font_family(theme::MONO)
                                .text_color(rgb(theme::colors().faint))
                                .child(value),
                        ),
                )
                .child(div().h(px(16.)).child(Slider::new(state).horizontal()))
        };
        div()
            .id("graph-settings")
            .absolute()
            .top(px(12.))
            .right(px(12.))
            .w(px(238.))
            .max_h(px(560.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .p(px(12.))
            .rounded(px(8.))
            .bg(rgb(theme::colors().panel))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("外观", "APPEARANCE")),
                    )
                    .child(
                        div()
                            .id("graph-settings-close")
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings_open = false;
                                cx.notify();
                            }))
                            .child(ui::icon("x", 9., theme::colors().faint)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("箭头", "Arrows")),
                    )
                    .child(
                        div()
                            .id("graph-toggle-arrows")
                            .w(px(28.))
                            .h(px(16.))
                            .flex()
                            .items_center()
                            .px(px(2.))
                            .rounded_full()
                            .bg(rgb(if self.appearance.arrows {
                                theme::colors().accent
                            } else {
                                theme::colors().active
                            }))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.appearance.arrows = !this.appearance.arrows;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .size(px(12.))
                                    .rounded_full()
                                    .bg(rgb(theme::colors().elevated))
                                    .when(self.appearance.arrows, |dot| dot.ml(px(12.))),
                            ),
                    ),
            )
            .child(row(
                tr!("文本透明度", "Text opacity"),
                format!("{opacity:.2}"),
                &self.opacity_slider,
            ))
            .child(row(
                tr!("节点大小", "Node size"),
                format!("{node:.2}x"),
                &self.node_slider,
            ))
            .child(row(
                tr!("连线粗细", "Link width"),
                format!("{link:.2}x"),
                &self.link_slider,
            ))
            .child(
                div()
                    .id("graph-animate")
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .bg(rgb(theme::colors().panel_alt))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.relayout();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.5))
                            .text_color(rgb(theme::colors().text))
                            .child(tr!("播放动画", "Replay layout")),
                    ),
            )
            .child(ui::divider())
            .child(
                div()
                    .text_size(theme::ui_text(10.5))
                    .font_weight(theme::semibold())
                    .text_color(rgb(theme::colors().text_strong))
                    .child(tr!("力度", "FORCES")),
            )
            .child(row(
                tr!("图谱向心力", "Center force"),
                format!("{center:.2}"),
                &self.center_slider,
            ))
            .child(row(
                tr!("节点间排斥力", "Repel force"),
                format!("{repel:.2}"),
                &self.repel_slider,
            ))
            .child(row(
                tr!("相连节点吸引力", "Link force"),
                format!("{attract:.2}"),
                &self.attract_slider,
            ))
            .child(row(
                tr!("连线长度", "Link distance"),
                format!("{distance:.0}"),
                &self.distance_slider,
            ))
            .into_any_element()
    }
}

impl Render for GraphView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let node_count = self.nodes.len();
        let link_count = self.links.len();
        let unresolved = self.nodes.iter().filter(|node| node.path.is_none()).count();

        let mut edge_positions = Vec::with_capacity(node_count);
        for index in 0..node_count {
            edge_positions.push(self.display_pos(index));
        }
        let edge_links = self.links.clone();
        let edge_color = theme::colors().border;
        let node_scale = self.appearance.node_scale;
        let link_width = self.appearance.link_width;
        let text_opacity = self.appearance.text_opacity;
        let arrows = self.appearance.arrows;

        let nodes = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let (x, y) = self.display_pos(index);
                let diameter = ((10.0 + (node.degree as f32).sqrt() * 3.0).min(22.0)) * node_scale;
                let is_ghost = node.path.is_none();
                let label_color = if is_ghost {
                    theme::colors().faint
                } else {
                    theme::colors().text
                };
                let label = node.label.clone();
                let full_label = node.label.clone();
                let node_id = index;
                let dot_color = if is_ghost {
                    theme::colors().faint
                } else {
                    theme::colors().accent
                };
                div()
                    .id(("graph-node", index))
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .w(px(124.))
                    .ml(px(-62.))
                    .mt(px(-diameter / 2.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .tooltip(tooltip(full_label))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.on_mouse_down(node_id, event, cx);
                        }),
                    )
                    .child(
                        div()
                            .size(px(diameter))
                            .rounded_full()
                            .bg(rgb(dot_color))
                            .border_2()
                            .border_color(rgb(theme::colors().bg))
                            .hover(|style| style.border_color(rgb(theme::colors().accent))),
                    )
                    .child(
                        div()
                            .max_w(px(120.))
                            .truncate()
                            .px(px(3.))
                            .rounded_sm()
                            .bg(rgb(theme::colors().bg))
                            .text_size(theme::ui_text(9.))
                            .line_height(theme::ui_text(12.))
                            .text_color(rgba(with_alpha(label_color, text_opacity)))
                            .child(label),
                    )
            })
            .collect::<Vec<_>>();

        let viewport = self.viewport.clone();
        let settings = if self.settings_open {
            Some(self.settings_panel(cx))
        } else {
            None
        };
        div()
            .on_children_prepainted(move |bounds: Vec<Bounds<Pixels>>, _, _| {
                if let Some(bounds) = bounds.first() {
                    viewport.set(Some((
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    )));
                }
            })
            .id("graph-view")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(theme::colors().bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.start_pan(event, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.on_mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    this.on_mouse_up(event, cx);
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.on_scroll(event, cx);
            }))
            .on_pinch(cx.listener(|this, event: &gpui::PinchEvent, _, cx| {
                let factor = (1.0 + event.delta).clamp(0.8, 1.25);
                this.set_zoom((this.zoom * factor).clamp(0.45, 2.6), cx);
                cx.stop_propagation();
            }))
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _bounds, window, _| {
                        for &(a, b) in &edge_links {
                            let Some(&(ax, ay)) = edge_positions.get(a) else {
                                continue;
                            };
                            let Some(&(bx, by)) = edge_positions.get(b) else {
                                continue;
                            };
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            let mut path = PathBuilder::stroke(px(link_width));
                            let start = point(
                                bounds.origin.x + px(ax * width),
                                bounds.origin.y + px(ay * height),
                            );
                            let end = point(
                                bounds.origin.x + px(bx * width),
                                bounds.origin.y + px(by * height),
                            );
                            path.move_to(start);
                            path.line_to(end);
                            if arrows {
                                let dx = f32::from(end.x - start.x);
                                let dy = f32::from(end.y - start.y);
                                let angle = dy.atan2(dx);
                                let size = 7.0 * link_width;
                                for offset in [2.5_f32, -2.5] {
                                    let wx = angle + std::f32::consts::PI + offset;
                                    path.move_to(end);
                                    path.line_to(point(
                                        end.x + px(size * wx.cos()),
                                        end.y + px(size * wx.sin()),
                                    ));
                                }
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(edge_color));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(nodes)
            .child(
                div()
                    .absolute()
                    .top_3()
                    .left_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(
                        div()
                            .text_size(theme::ui_text(10.5))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("关系图谱", "GRAPH")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().faint))
                            .child(format!(
                                "{} · {} · {}",
                                tr!(
                                    format!("{node_count} 个节点"),
                                    format!("{node_count} NODES")
                                ),
                                tr!(
                                    format!("{link_count} 条双链"),
                                    format!("{link_count} LINKS")
                                ),
                                tr!(
                                    format!("{unresolved} 个未解析"),
                                    format!("{unresolved} UNRESOLVED")
                                )
                            )),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "滚轮缩放 · 拖动节点 · 按住空白移动画布",
                                "Scroll to zoom · drag nodes · drag canvas to pan"
                            )),
                    ),
            )
            .when_some(settings, |element, panel| element.child(panel))
            .child(
                div()
                    .absolute()
                    .bottom_3()
                    .right_3()
                    .flex()
                    .items_center()
                    .gap_1()
                    .p(px(3.))
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().panel))
                    .border_1()
                    .border_color(rgb(theme::colors().border))
                    .child(
                        div()
                            .id("graph-zoom-out")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .tooltip(tooltip(tr!("缩小", "Zoom out")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let zoom = this.zoom;
                                this.set_zoom(zoom - 0.2, cx);
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(12.))
                                    .text_color(rgb(theme::colors().text))
                                    .child("−"),
                            ),
                    )
                    .child(
                        div()
                            .min_w(px(34.))
                            .text_center()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().muted))
                            .child(format!("{:.0}%", self.zoom * 100.0)),
                    )
                    .child(
                        div()
                            .id("graph-zoom-in")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .tooltip(tooltip(tr!("放大", "Zoom in")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let zoom = this.zoom;
                                this.set_zoom(zoom + 0.2, cx);
                            }))
                            .child(
                                div()
                                    .text_size(theme::ui_text(12.))
                                    .text_color(rgb(theme::colors().text))
                                    .child("+"),
                            ),
                    )
                    .child(
                        div()
                            .id("graph-zoom-reset")
                            .h(px(22.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::colors().hover)))
                            .tooltip(tooltip(tr!("重置缩放", "Reset zoom")))
                            .on_click(cx.listener(|this, _, _, cx| this.set_zoom(1.0, cx)))
                            .child(ui::icon("refresh", 11., theme::colors().muted)),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(14.))
                            .bg(rgb(theme::colors().border_soft)),
                    )
                    .child(
                        div()
                            .id("graph-settings-toggle")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(self.settings_open, |button| {
                                button
                                    .bg(rgb(theme::colors().selection))
                                    .hover(|style| style.bg(rgb(theme::colors().selection_hover)))
                            })
                            .when(!self.settings_open, |button| {
                                button.hover(|style| style.bg(rgb(theme::colors().hover)))
                            })
                            .tooltip(tooltip(tr!("外观与力度", "Appearance & forces")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings_open = !this.settings_open;
                                cx.notify();
                            }))
                            .child(ui::icon("settings", 11., theme::colors().muted)),
                    ),
            )
    }
}

fn with_alpha(color: u32, opacity: f32) -> u32 {
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    (color << 8) | alpha
}

fn scan_graph(
    root: &Path,
    note_titles: &[(PathBuf, String)],
) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
    let mut files = Vec::new();
    collect_markdown(&root.join("items"), 0, &mut files);
    files.sort();
    if files.len() > MAX_FILES {
        files.truncate(MAX_FILES);
    }

    let title_map: HashMap<PathBuf, String> = note_titles
        .iter()
        .map(|(path, title)| (path.clone(), title.clone()))
        .collect();

    let mut nodes: Vec<GraphNode> = Vec::new();
    let mut by_stem: HashMap<String, usize> = HashMap::new();
    let mut by_relative: HashMap<String, usize> = HashMap::new();
    let mut by_path: HashMap<PathBuf, usize> = HashMap::new();
    let mut ghost: HashMap<String, usize> = HashMap::new();

    for path in &files {
        let label = title_map
            .get(path)
            .cloned()
            .or_else(|| {
                path.file_stem()
                    .and_then(|name| name.to_str())
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| tr!("未命名笔记", "Untitled note").to_string());
        let index = nodes.len();
        nodes.push(GraphNode {
            label,
            path: Some(path.clone()),
            degree: 0,
        });
        by_path.insert(path.clone(), index);
        if let Some(stem) = path.file_stem().and_then(|name| name.to_str()) {
            by_stem.entry(stem.to_lowercase()).or_insert(index);
        }
        if let Ok(relative_path) = path.strip_prefix(root) {
            by_relative.insert(
                without_md(&relative_path.to_string_lossy().replace('\\', "/")),
                index,
            );
        }
    }

    let mut links: Vec<(usize, usize)> = Vec::new();
    let mut seen_links: HashSet<(usize, usize)> = HashSet::new();

    for (source, path) in files.iter().enumerate() {
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        for target in wikilinks(&content) {
            let normalized = normalize_target(&target);
            if normalized.is_empty() {
                continue;
            }
            let resolved = by_relative
                .get(&normalized)
                .copied()
                .or_else(|| by_stem.get(&normalized).copied())
                .or_else(|| {
                    by_stem
                        .get(normalized.rsplit('/').next().unwrap_or(&normalized))
                        .copied()
                });
            let target_index = match resolved {
                Some(index) => index,
                None => {
                    let key = normalized.to_lowercase();
                    if let Some(index) = ghost.get(&key) {
                        *index
                    } else {
                        let index = nodes.len();
                        nodes.push(GraphNode {
                            label: target
                                .split(['|', '#'])
                                .next()
                                .unwrap_or(&target)
                                .trim()
                                .to_string(),
                            path: None,
                            degree: 0,
                        });
                        ghost.insert(key, index);
                        index
                    }
                }
            };
            if source == target_index {
                continue;
            }
            let pair = (source.min(target_index), source.max(target_index));
            if seen_links.insert(pair) {
                links.push((source, target_index));
            }
        }
    }

    for &(a, b) in &links {
        nodes[a].degree += 1;
        nodes[b].degree += 1;
    }

    // Keep the layout input small enough for the O(n²) force loop.
    if nodes.len() > 400 {
        nodes.truncate(400);
        links.retain(|(a, b)| *a < 400 && *b < 400);
    }

    (nodes, links)
}

fn collect_markdown(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    if depth > 6 || files.len() >= MAX_FILES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries = entries.flatten().collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "images" || name == "storage" {
            continue;
        }
        if path.is_dir() {
            collect_markdown(&path, depth + 1, files);
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            files.push(path);
        }
    }
}

fn without_md(path: &str) -> String {
    path.strip_suffix(".md").unwrap_or(path).to_lowercase()
}

fn normalize_target(target: &str) -> String {
    let target = target.trim().replace('\\', "/");
    without_md(target.trim_start_matches("./"))
}

/// Extract `[[target]]`, `[[target|alias]]` and `[[target#heading]]` links.
fn wikilinks(content: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find("[[") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("]]") else {
            break;
        };
        let inner = &rest[..end];
        rest = &rest[end + 2..];
        if inner.starts_with('[') || inner.contains("://") {
            continue;
        }
        let target = inner
            .split(['|', '#'])
            .next()
            .unwrap_or(inner)
            .trim()
            .to_string();
        if !target.is_empty() {
            links.push(target);
        }
    }
    links
}

fn layout(count: usize, links: &[(usize, usize)], forces: &Forces) -> Vec<(f32, f32)> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![(0.5, 0.5)];
    }

    let golden_angle = 2.399_963_1_f32;
    let mut positions = Vec::with_capacity(count);
    for index in 0..count {
        let angle = index as f32 * golden_angle;
        let radius = if count <= 10 {
            0.18
        } else {
            0.06 + 0.32 * ((index as f32 + 0.5) / count as f32).sqrt()
        };
        positions.push((0.5 + radius * angle.cos(), 0.5 + radius * angle.sin()));
    }

    // The slider values mirror Obsidian's defaults (0.52 / 10 / 1 / 250) and
    // are scaled onto the constants the simulation was tuned with.
    let ideal = (0.55 / (count as f32).sqrt()) * (forces.distance / 250.0).clamp(0.25, 2.0);
    let repel = forces.repel.max(0.0) * 0.00022;
    let attract = forces.attract.max(0.0) * 0.0042;
    let center = forces.center.max(0.0) * 0.01346;
    for _ in 0..360 {
        let mut displacement = vec![(0.0_f32, 0.0_f32); count];
        for i in 0..count {
            for j in (i + 1)..count {
                let dx = positions[i].0 - positions[j].0;
                let dy = positions[i].1 - positions[j].1;
                let distance = (dx * dx + dy * dy).sqrt().max(0.001);
                let force = (ideal * ideal / distance) * repel;
                let ux = dx / distance;
                let uy = dy / distance;
                displacement[i].0 += ux * force;
                displacement[i].1 += uy * force;
                displacement[j].0 -= ux * force;
                displacement[j].1 -= uy * force;
            }
        }
        for &(a, b) in links {
            let dx = positions[a].0 - positions[b].0;
            let dy = positions[a].1 - positions[b].1;
            let distance = (dx * dx + dy * dy).sqrt().max(0.001);
            let force = (distance * distance / ideal) * attract;
            let ux = dx / distance;
            let uy = dy / distance;
            displacement[a].0 -= ux * force;
            displacement[a].1 -= uy * force;
            displacement[b].0 += ux * force;
            displacement[b].1 += uy * force;
        }
        for index in 0..count {
            displacement[index].0 += (0.5 - positions[index].0) * center;
            displacement[index].1 += (0.5 - positions[index].1) * center;
            positions[index].0 = (positions[index].0 + displacement[index].0).clamp(0.09, 0.91);
            positions[index].1 = (positions[index].1 + displacement[index].1).clamp(0.09, 0.91);
        }
    }
    positions
}
