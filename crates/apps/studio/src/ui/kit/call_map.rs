//! A read-only neighbourhood. Names open definitions. Each port belongs
//! to one occurrence, even when two branches go to the same definition.
//! There are no draggable connections or node editing commands here.
use dear_imgui_rs::{MouseButton, Ui};

use super::icon::Icon;
use super::row::Row;
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, line, scroll, text};
use crate::theme;

pub(crate) struct Branch<'a> {
    pub name: &'a str,
    pub icon: Icon,
    pub line: usize,
    pub source: &'a str,
    pub changed: bool,
    pub stale: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Definition(usize),
    Occurrence(usize),
}

#[derive(Default)]
pub(crate) struct View {
    dragging: bool,
}

/// The line is level at both ends, with the bend between the ports.
fn wire(a: [f32; 2], b: [f32; 2], active: bool) {
    let dl = theme::paint();
    let ink = if active { t::LINK } else { t::DIM };
    let points: Vec<_> = (0..=16).map(|k| {
        let u = k as f32 / 16.0;
        [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u * u * (3.0 - 2.0 * u)]
    }).collect();
    dl.add_polyline(points, theme::ink(ink)).thickness(if active { 2.0 } else { 1.0 }).build();
    for at in [a, b] {
        dl.add_circle(at, 4.0, theme::ink(t::DOCUMENT)).filled(true).build();
        dl.add_circle(at, 4.0, theme::ink(ink)).thickness(1.5).build();
    }
}

impl View {
    /// Incoming references precede outgoing references in `links`.
    pub(crate) fn show(&mut self, ui: &Ui, room: [f32; 2], name: &str, incoming: usize, links: &[Branch<'_>], reset: bool) -> Option<Hit> {
        let mut hit = None;
        scroll(ui, "##script-calls-sheet", room, || {
            if reset {
                ui.set_scroll_y(0.0);
                self.dragging = false;
            }
            let [x, y] = ui.cursor_screen_pos();
            let width = ui.content_region_avail()[0];
            let h = size::row();
            let gap = space::FIELD;
            let step = h + gap;
            let outgoing = links.len() - incoming;
            let count = outgoing.max(incoming);
            let wide = width >= 480.0;
            let mut over = false;
            let edge = space::EDGE;
            let centre = (width * 0.26).clamp(128.0, 244.0);
            let span = if wide { (width - centre) * 0.5 } else { width };
            let first = if wide && incoming == 0 { x + span * 0.5 } else if wide && outgoing == 0 { x - span * 0.5 } else { x };
            let top = y + edge;
            let title = if wide { first + span } else { x + edge };
            let head_w = if wide { centre } else { (width - edge * 2.0).max(1.0) };
            let dl = theme::paint();
            let panel = if wide { count as f32 * h } else { 0.0 };
            fill(&dl, [title, top], [title + head_w, top + panel + h], t::PANE);
            fill(&dl, [title, top], [title + head_w, top + h], t::SELECTED);
            line(&dl, [title, top], [title + head_w, top + h + panel], t::LINK);
            text(ui, &dl, title + edge, top, h, head_w - 2.0 * edge, t::ON_SELECTED, name);
            let mut extent = panel + h;
            for (i, branch) in links.iter().enumerate() {
                let left = i < incoming;
                let n = if left { i } else { i - incoming };
                let heading = if left { "Used by" } else { "Refers to" };
                let lane = if left { first } else if wide { title + centre } else { x };
                let port_w = (head_w * 0.5 - gap).min(86.0);
                let wire_w = if wide { (span * 0.23).min(94.0) } else { 0.0 };
                let node_w = (span - edge * 2.0 - if wide { wire_w } else { port_w }).max(1.0);
                let node_x = lane + edge + if !left { wire_w } else { 0.0 };
                let row_y = if wide { top + h + (n as f32) * step } else {
                    top + 2.0 * h + (i as f32) * step + if !left && incoming > 0 { h } else { 0.0 }
                };
                if n == 0 {
                    text(ui, &dl, node_x, row_y - h, h, node_w, t::DIM, heading);
                }
                extent = extent.max(row_y - top + h);
                let port_x = if !wide { node_x + node_w } else if left { title - gap } else { title + centre - port_w + gap };
                let port_y = if wide { top + h + (n as f32) * h } else { row_y };
                let tag = format!("script-call-name-{i}");
                ui.set_cursor_screen_pos([node_x, row_y]);
                let peer = Row::new(&tag, branch.name).list().icon(branch.icon).changed(branch.changed)
                    .does("Opens this definition in the editor").show_width(ui, node_w);
                if peer.clicked || peer.opened { hit = Some(Hit::Definition(i)); }

                ui.set_cursor_screen_pos([port_x, port_y]);
                let id = format!("script-call-line-{i}");
                let line_name = format!("Line {}", branch.line);
                let tip = format!("Selects the reference on line {} in {}", branch.line, branch.source);
                let off = branch.stale.then_some("The source has a draft. Save it or revert it before following a line in the level.");
                let port = Row::new(&id, &line_name).list().does(&tip).off(off).show_width(ui, port_w);
                if !branch.stale && (port.clicked || port.opened) { hit = Some(Hit::Occurrence(i)); }
                let hovered = peer.at.hovered || port.at.hovered;
                over |= hovered;
                if wide {
                    let outer = if left { node_x + node_w } else { node_x };
                    let inner = if left { title } else { title + centre };
                    let a = [outer, row_y + h * 0.5];
                    let b = [inner, port_y + h * 0.5];
                    wire(a, b, hovered || peer.at.focused || port.at.focused);
                }
            }
            if ui.is_mouse_clicked(MouseButton::Left) {
                self.dragging = ui.is_window_hovered() && !over && !ui.is_any_item_hovered();
            }
            if !ui.is_mouse_down(MouseButton::Left) {
                self.dragging = false;
            } else if self.dragging && ui.is_mouse_dragging(MouseButton::Left) {
                ui.set_scroll_y((ui.scroll_y() - ui.io().mouse_delta()[1]).max(0.0));
            }
            end_at(ui, [x, top + extent + edge]);
        });
        hit
    }
}
