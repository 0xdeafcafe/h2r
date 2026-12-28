//! An editable label band between a timeline's ruler and tracks.

use dear_imgui_rs::Ui;

use super::super::icon::{self, Icon};
use super::super::layout::{Area, Len};
use super::super::popup_anchor::Rect;
use super::super::tips::{Bound, Tip};
use super::super::tokens::{self as t, space};
use super::super::touch::{fill, line, text, touch};
use crate::theme;

pub(crate) const HEIGHT: f32 = 24.0;

pub(crate) struct Label<'a> {
    pub id: u64,
    pub from: f64,
    pub to: f64,
    pub text: &'a str,
}

#[derive(Clone, Copy)]
pub(crate) enum Hit {
    Add(Rect),
    Edit(u64, Rect),
}

/// Labels are in the same units as the sight and playhead.
pub(crate) fn show(
    ui: &Ui,
    room: [f32; 2],
    rail: f32,
    sight: [f64; 2],
    head: f64,
    labels: &[Label<'_>],
) -> Option<Hit> {
    let area = Area::here(ui, room);
    let columns = area.columns(&[Len::Is(rail), Len::REST], 0.0);
    let dl = theme::paint();
    let mut hit = None;
    columns[0].draw(ui, |area| {
        let tip = Tip::new("Labels", "Adds a label for the picked stretch, or at the playhead").key(Bound::Focused("Return"));
        let on = touch(ui, "##sound-label-add", area.size(), &tip);
        fill(&dl, on.min, on.max, on.ease(t::PANE, t::FIELD_HOVER, t::ACCENT_PRESS));
        let x = on.min[0] + space::EDGE;
        icon::draw_on(ui, &dl, Icon::Label, [x, on.min[1] + (area.height() - 16.0) * 0.5], 16.0, 1.0);
        text(ui, &dl, x + 20.0, on.min[1], area.height(), (area.width() - 28.0).max(0.0), t::TEXT, "Labels");
        on.ring(ui, &dl, false);
        if on.clicked || on.return_pressed(ui) || on.asks_menu(ui) {
            hit = Some(Hit::Add(on.rect()));
        }
    });
    columns[1].draw(ui, |area| {
        let (a, b) = area.corners();
        fill(&dl, a, b, t::DOCUMENT);
        let clip = dl.clip(a, b);
        let place = |at: f64| a[0] + ((at - sight[0]) / (sight[1] - sight[0]).max(f64::EPSILON)) as f32 * area.width();
        for mark in labels.iter().filter(|mark| mark.from <= sight[1] && mark.to >= sight[0]) {
            let from = place(mark.from);
            let name = if mark.text.is_empty() { "Untitled label" } else { mark.text };
            let to = if mark.from == mark.to { from + ui.calc_text_size(name)[0] + 12.0 } else { place(mark.to) };
            let [from, to] = [from.max(a[0]), to.max(from + 6.0).min(b[0])];
            if to <= from {
                continue;
            }
            ui.set_cursor_screen_pos([from + 1.0, a[1] + 4.0]);
            let tip = Tip::new(name, "Change this label's name or ends").key(Bound::Focused("Return"));
            let on = touch(ui, &format!("##sound-label-{}", mark.id), [(to - from - 2.0).max(1.0), area.height() - 8.0], &tip);
            fill(&dl, on.min, on.max, on.ease(theme::motion::blend(t::WELL, t::ink::THING, 0.60), t::ink::THING, t::ACCENT));
            line(&dl, on.min, on.max, t::ink::THING);
            text(ui, &dl, on.min[0] + 6.0, on.min[1], on.max[1] - on.min[1], (on.max[0] - on.min[0] - 8.0).max(0.0), t::TEXT, name);
            on.ring(ui, &dl, false);
            if on.clicked || on.return_pressed(ui) || on.asks_menu(ui) {
                hit = Some(Hit::Edit(mark.id, on.rect()));
            }
        }
        let x = place(head).round();
        fill(&dl, [x, a[1]], [x + 1.0, b[1]], t::TEXT);
        drop(clip);
    });
    let (a, b) = area.corners();
    fill(&dl, [a[0], b[1] - 1.0], b, t::LINE);
    hit
}
