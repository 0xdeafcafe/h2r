//! What more than one screen of a tag draws with: words on glass over a
//! picture, a property's row in a pane or a form, and the undo step of a
//! value that is typed or dragged.

pub(super) mod facts;
pub(super) mod level_list;
pub(super) mod level_things;

use dear_imgui_rs::{TextureId, Ui};
use map::{FourCC, TagId};

use crate::app::{Action, App, picture_lacks, tag_api};
use crate::fields::picker;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Boxed, search};
use crate::ui::kit::form::{Property, RowHit, band};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Column, Dock, Edge, Len, Pad, Stick, column, column_wide, flow};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{label, line, still, text, touch};
use crate::ui::kit::words;
use crate::ui::shell::Cx;
use crate::ui::tags::go_to_tag;

/// Objects, and the collections that stand for their first.
const OBJECTS: [FourCC; 3] = [FourCC(*b"obje"), FourCC(*b"itmc"), FourCC(*b"vehc")];
/// Rows of the list of objects seen at once, and how many it finds.
const LIST_ROWS: usize = 12;
const FOUND: usize = 60;

/// The edits of a field that is typed in or dragged are one undo step until
/// it is let go. Every one of them has the same number.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Run {
    number: u64,
    typing: bool,
}

impl Run {
    /// The number for an edit of a field.
    pub(super) fn typed(&mut self) -> Option<u64> {
        self.typing = true;
        Some(self.number)
    }

    /// The number for an edit of a drag, whose last one is `done`.
    pub(super) fn dragged(&mut self, done: bool) -> Option<u64> {
        let now = self.number;
        self.number += u64::from(done);
        Some(now)
    }

    /// Ends the step of a field nobody is in any more. Once a frame.
    pub(super) fn settle(&mut self, ui: &Ui) {
        if self.typing && !ui.is_any_item_active() {
            self.typing = false;
            self.number += 1;
        }
    }
}

/// A picture's texels for `room` points.
pub(super) fn texels(ui: &Ui, room: [f32; 2]) -> [u32; 2] {
    let scale = ui.io().display_framebuffer_scale();
    [0, 1].map(|i| ((room[i] * scale[i].max(1.0)).round() as u32).clamp(8, 4096))
}

/// The last part of a tag's path.
pub(super) fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Opens the tag of `group` at `path` in a tab, or says it is not here.
pub(super) fn open_tag(app: &mut App, group: FourCC, path: &str, actions: &mut Vec<Action>) {
    match tag_api::find_tag(app.shown_tags(), &format!("{group}:{path}")) {
        Some(tag) => go_to_tag(app, tag, actions),
        None => app.error(format!("{path} is not in this level")),
    }
}

/// Outer width of the chip, including its status icon when present.
pub(super) fn glass_width(ui: &Ui, level: Option<Level>, parts: &[(&str, [f32; 4])]) -> f32 {
    let lead = if level.is_some() { size::ICON + space::ICON } else { 0.0 };
    let words: f32 = parts.iter().map(|(words, _)| ui.calc_text_size(words)[0].ceil()).sum();
    words + bar::CHIP_GAP * parts.len().saturating_sub(1) as f32 + lead + 2.0 * space::EDGE
}

/// Words over the sheet, on glass with their corner at `at`.
pub(super) fn on_glass(ui: &Ui, id: &str, at: [f32; 2], level: Option<Level>, parts: &[(&str, [f32; 4])]) {
    let wide = glass_width(ui, level, parts);
    Area::new(at, [wide, size::TOOL]).draw(ui, |area| {
        still(ui, &format!("##{id}"), area.size(), || {
            bar::plate(ui, [wide, size::TOOL]);
            let face = Area::here(ui, [wide, size::TOOL]).pad(Pad::sides(space::EDGE, 0.0));
            let mut row = Dock::new(ui, face);
            if let Some(level) = level {
                let mark = row.gap(space::ICON).cut(Edge::Left, Len::Is(size::ICON));
                let mark = mark.stick(Stick::Left, [size::ICON; 2]);
                icon::draw(ui, level.icon(), mark.corners().0);
            }
            let cells: Vec<_> = parts.iter().map(|(words, _)| Len::Is(ui.calc_text_size(words)[0].ceil())).collect();
            for (cell, &(words, ink)) in row.rest().columns(&cells, bar::CHIP_GAP).into_iter().zip(parts) {
                text_in(ui, cell, ink, words);
            }
        });
    });
}

/// How many things a picture leaves out, on glass at its top right. Its
/// tooltip names them, and a press lists them in Problems.
pub(super) fn left_out(cx: &mut Cx<'_, '_>, id: &str, corner: [f32; 2], room: [f32; 2], lacks: &[String]) {
    let Some(words) = picture_lacks::counted(lacks) else { return };
    let ui = cx.ui;
    let wide = ui.calc_text_size(&words)[0].ceil() + 2.0 * space::WORD;
    let note = lacks.join(". ");
    let badge = Area::new(corner, room).pad(Pad::all(space::WORD)).stick(Stick::TopRight, [wide, size::TOOL]);
    let pressed = badge
        .draw(ui, |badge| {
            let mut pressed = false;
            still(ui, &format!("##{id}-glass"), badge.size(), || {
                bar::plate(ui, badge.size());
                let face = Area::here(ui, badge.size());
                let tip = Tip::new(&words, "Lists them in Problems").note(&note);
                let on = touch(ui, &label(&words, id), face.size(), &tip);
                text_in(ui, face.pad(Pad::sides(space::WORD, 0.0)), on.ease(t::LABEL, t::LINK, t::ACCENT_PRESS), &words);
                on.ring(ui, &theme::paint(), false);
                pressed = on.clicked;
            });
            pressed
        })
        .unwrap_or(false);
    // A page has no Problems, and nothing of its pictures is said to lack.
    #[cfg(not(feature = "native"))]
    let _ = (cx, pressed);
    #[cfg(feature = "native")]
    if pressed {
        cx.studio.problems.only(crate::app::problems::source_of("pictures"), "In the picture of");
        cx.app.frame.drawer = Some(crate::app::frame::Drawer::Problems);
    }
}

/// The level's objects under a search, in a list that is open: the one
/// picked. `now` is the one that is on.
pub(super) fn objects(ui: &Ui, app: &App, typed: &mut String, now: Option<TagId>) -> Option<TagId> {
    let to = column_wide(ui, size::DIALOG_PREVIEW, |pane| {
        pane.gap(ui.clone_style().item_spacing()[1]);
        pane.put(|width| {
            let tip = Tip::new("Find an object", "Shows only the objects with these words");
            search(ui, "objects-find", tip, "Find an object", typed, width);
        });
        let found = picker::tags(app.shown_tags(), &OBJECTS, None, typed);
        let rows = found.len().clamp(1, LIST_ROWS);
        let mut to = None;
        pane.put(|width| {
            Area::here(ui, [width, rows as f32 * size::dialog_row()]).scroll(ui, "##objects", |list| {
                if found.is_empty() {
                    list.put(|_| menu::group(ui, "No object by that name"));
                }
                for t in found.iter().take(FOUND) {
                    let icon = crate::ui::tags::class::icon(t.group);
                    let picked =
                        list.put(|_| MenuRow::new(&format!("on-{:x}", t.id.0), leaf(&t.name)).does(&t.name).icon(icon).check(now == Some(t.id)).show(ui));
                    if picked {
                        to = Some(t.id);
                    }
                }
            });
        });
        to
    });
    if to.is_some() {
        ui.close_current_popup();
    }
    to
}

/// A row in a pane, or in the form where there is room for one.
pub(super) fn row(ui: &Ui, wide: bool, p: &Property<'_>, field: impl FnOnce(f32)) -> RowHit {
    if wide { p.form(ui, |w, _| field(w)) } else { p.show(ui, |w, _| field(w)) }
}

/// A picture `wide` by `tall` of its own pixels in a well of `side`, large
/// in its tooltip (`tip.picture`). Whether it was pressed.
pub(super) fn thumbnail(ui: &Ui, id: &str, tip: &Tip<'_>, picture: Option<TextureId>, [wide, tall]: [u32; 2], side: [f32; 2]) -> bool {
    Area::here(ui, side)
        .draw(ui, |well| {
            let on = touch(ui, &format!("##{id}"), well.size(), tip);
            well.paint(t::WELL);
            match picture {
                Some(picture) => {
                    crate::ui::kit::card::picture::fitted(ui, picture, [wide as f32, tall as f32], [well.corners().0, well.size()], 2.0, theme::IMAGE)
                }
                None => {
                    let mark = well.stick(Stick::Centre, [size::ICON; 2]);
                    icon::draw_at(ui, Icon::Picture, mark.corners().0, mark.width(), 0.5);
                }
            }
            let dl = theme::paint();
            line(&dl, on.min, on.max, on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT));
            on.ring(ui, &dl, false);
            on.clicked
        })
        .unwrap_or(false)
}

/// A field with its name before it, in `w` points.
pub(super) fn named(ui: &Ui, words: &str, w: f32, field: impl FnOnce(f32)) {
    let said = ui.calc_text_size(words)[0].ceil();
    let row = Area::here(ui, [w, size::field()]);
    row.draw(ui, |row| {
        let cells = row.columns(&[Len::Is(said), Len::REST], space::ICON);
        text_in(ui, cells[0], t::LABEL, words);
        cells[1].draw(ui, |value| field(value.width()));
    });
}

/// A band, and whether what is under it shows.
pub(super) fn opens(ui: &Ui, id: &str, words: &str, note: &str, open: &mut bool) -> bool {
    band(ui, id, words, note, open);
    *open
}

/// A line of a pane that says something and changes nothing.
pub(super) fn fact(ui: &Ui, id: &str, name: &str, does: &str, value: &str) {
    let line = Property { id, tip: Tip::new(name, does), fixed: true, ..Property::default() };
    line.show(ui, |w, _| {
        let area = Area::here(ui, [w, size::FIELD]);
        text_in(ui, area, t::TEXT, value);
        ui.dummy(area.size());
    });
}

/// A [`fact`] that is good or not: an icon says which, before its words.
#[cfg(feature = "native")]
pub(super) fn fact_state(ui: &Ui, id: &str, name: &str, does: &str, level: Level, value: &str) {
    let line = Property { id, tip: Tip::new(name, does), fixed: true, ..Property::default() };
    line.show(ui, |w, _| feedback::message(ui, level, value, w));
}

fn text_in(ui: &Ui, area: Area, ink: [f32; 4], words: &str) {
    let ([x, y], _) = area.corners();
    text(ui, &theme::paint(), x, y, area.height(), area.width(), ink, words);
}

/// A line of dim words across the pane.
pub(super) fn words_in(ui: &Ui, words: &str) {
    column(ui, |pane| {
        pane.inset(Pad { bottom: space::ICON, ..Pad::sides(space::EDGE, 0.0) }, |inset| {
            let tall = inset.put(|width| {
                words::paragraph(ui, words, t::DIM, width);
                ui.item_rect_size()[1]
            });
            inset.space((size::ROW - space::ICON - tall).max(0.0));
        });
    });
}

/// Content which sets its own height, with the pane's margins.
pub(super) fn inset<T>(ui: &Ui, pad: Pad, body: impl FnOnce(f32) -> T) -> T {
    column(ui, |col| col.inset(pad, |inner| inner.put(body)))
}

/// A button on a line of a pane, no wider than the pane.
pub(super) fn button(ui: &Ui, button: Button<'_>) -> bool {
    column(ui, |pane| pane.inset(Pad::sides(space::EDGE, space::ICON), |inset| inset.put(|width| button.width(button.natural(ui).min(width)).show(ui))))
}

/// A message in a pane, as long as it needs to be.
pub(super) fn says(ui: &Ui, level: Level, words: &str) {
    column(ui, |pane| {
        pane.inset(Pad::sides(space::EDGE, space::ICON), |inset| {
            inset.put(|width| feedback::explain(ui, level, words, width));
        });
    });
}

/// Text that is stored when its field is left, not letter by letter: the
/// field being typed in, and what is in it.
#[derive(Clone, Debug, Default)]
pub(super) struct Held(Option<(String, String)>);

impl Held {
    /// The field `id` over `now`. What to store, once: Return, Tab or a
    /// press elsewhere stores it, and Escape puts `now` back.
    pub(super) fn show(&mut self, ui: &Ui, id: &str, boxed: &Boxed<'_>, hint: &str, now: &str) -> Option<String> {
        let mine = self.0.as_ref().is_some_and(|(of, _)| of == id);
        let mut words = if mine { self.0.take().map(|(_, words)| words).unwrap_or_default() } else { now.to_owned() };
        let entered = boxed.show(ui, |w| field::typed(ui, &format!("##{id}"), &mut words, hint, w));
        let left = ui.is_item_deactivated_after_edit();
        if ui.is_item_active() {
            self.0 = Some((id.to_owned(), words.clone()));
        }
        ((entered || left) && words != now).then_some(words)
    }
}

/// Controls of the old panels, in a pane of `room` with the inset and the
/// density they were laid out for.
pub(super) fn old(ui: &Ui, id: &str, room: [f32; 2], body: impl FnOnce()) {
    let _dense = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    crate::ui::kit::pane::window::inset(ui, id, room, || {
        let _face = crate::ui::kit::pane::window::face(ui);
        body();
    });
}

/// Wide actions shared by Games, Getting started and the browser disc picker.
pub(super) fn buttons(ui: &Ui, column: &mut Column<'_>, all: &[Button<'_>]) -> Option<usize> {
    let wide: Vec<_> = all.iter().map(|b| b.big()).collect();
    button_flow(ui, column, &wide, size::DIALOG_BUTTON[0], size::dialog_button_height())
}

/// Keep each action whole, moving it to the next line when space runs out.
pub(super) fn button_flow(ui: &Ui, column: &mut Column<'_>, all: &[Button<'_>], least: f32, height: f32) -> Option<usize> {
    let sizes: Vec<_> = all.iter().map(|b| [b.natural(ui).max(least), height]).collect();
    let mut hit = None;
    column.put(|width| {
        flow(ui, width, [space::WORD; 2], &sizes, |n, cell| {
            if all[n].width(cell.width()).show(ui) {
                hit = Some(n);
            }
        });
    });
    hit
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_named_field_stays_inside_its_row() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = crate::headless::Headless::new([600.0, 400.0], 1.0).unwrap();
        h.draw(|ui| {
            ui.window("##named-field").build(|| {
                let label = "Art brief";
                let label_width = ui.calc_text_size(label)[0].ceil();
                let width = label_width + space::ICON + size::COMBO_MIN;
                let row = Area::here(ui, [width, size::field()]);
                let ([left, top], [right, _]) = row.corners();
                let mut drawn = false;
                named(ui, label, width, |width| {
                    drawn = true;
                    let ([x, y], [end, _]) = Area::here(ui, [width, size::field()]).corners();
                    assert_eq!([x, y, end], [left + label_width + space::ICON, top, right]);
                    ui.dummy([width, size::field()]);
                });
                assert!(drawn);
                named(ui, label, label_width, |_| panic!("a field with no room was drawn"));
            });
        })
        .unwrap();
    }
}
