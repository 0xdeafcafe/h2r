//! What the panes of Ground and Paint share: a property with its usual
//! value, one that may be left unset, and a value that is dragged but is one
//! step of Undo.

use dear_imgui_rs::Ui;

use crate::app::terrain::{Bristles, LEAST, a_climber, no_sheet};
use crate::app::world_tool::WorldTool;
use crate::app::App;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Number, Vector};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::shell::Cx;

/// Keep the inspector's width and scroll boundaries with its pane.
pub(super) fn inspector(ui: &Ui, id: &str, room: [f32; 2], body: impl FnOnce()) {
    Area::here(ui, room).scroll(ui, id, |column| column.put(|_| body()));
}

/// The heading of a level's limits, with a link to all of them. The browser
/// has no pane of them. Answers whether they are open.
pub(super) fn limits_band(cx: &mut Cx<'_, '_>, id: &str, note: &str, open: &mut bool) -> bool {
    #[cfg(not(feature = "native"))]
    {
        form::band(cx.ui, id, "Limits", note, open);
        *open
    }
    #[cfg(feature = "native")]
    {
        let ui = cx.ui;
        let link = format!("{id}-all");
        let all = Button::new(&link, "Show all", "Opens Limits: everything the level fills, beside an original Xbox").tone(Tone::Link).beside_field();
        let mut hit = false;
        form::band_with(ui, id, "Limits", note, open, all.natural(ui), || hit = all.show(ui));
        if hit {
            cx.app.show_limits(None);
        }
        *open
    }
}

/// A property's row. `was` is its usual value in words while it has another;
/// answers whether the mark was pressed to put that back.
pub(in crate::ui::screens) fn property(ui: &Ui, id: &str, tip: Tip<'_>, was: Option<&str>, field: impl FnOnce(f32)) -> bool {
    let change = if was.is_some() { Change::Everywhere } else { Change::None };
    Property { id, tip, change, was: was.unwrap_or_default(), ..Property::default() }.show(ui, |w, _| field(w)).reset
}

/// A number with a usual value. Whether it changed.
pub(in crate::ui::screens) fn number(ui: &Ui, id: &str, tip: Tip<'_>, usual: f32, value: &mut f32, look: impl FnOnce(Number<'_>) -> Number<'_>) -> bool {
    let was = (*value != usual).then(|| format!("{usual}"));
    let mut changed = false;
    if property(ui, id, tip, was.as_deref(), |w| changed = look(Number::new(id, tip, w)).show(ui, value)) {
        *value = usual;
        changed = true;
    }
    changed
}

/// A number that may be left unset. Unset its field says so in
/// `unset`, and typing or dragging there sets it, from `start`; the mark takes
/// it away again.
pub(in crate::ui::screens) fn optional(
    ui: &Ui,
    id: &str,
    tip: Tip<'_>,
    unset: &str,
    start: f32,
    value: &mut Option<f32>,
    look: impl FnOnce(Number<'_>) -> Number<'_>,
) -> bool {
    let was = value.is_some().then_some(unset);
    let mut changed = false;
    let put_back = property(ui, id, tip, was, |w| changed = maybe(ui, id, tip, w, unset, start, value, look));
    if put_back {
        *value = None;
    }
    changed || put_back
}

/// The field of [`optional`], `width` wide.
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::screens) fn maybe(
    ui: &Ui,
    id: &str,
    tip: Tip<'_>,
    width: f32,
    unset: &str,
    start: f32,
    value: &mut Option<f32>,
    look: impl FnOnce(Number<'_>) -> Number<'_>,
) -> bool {
    match value {
        Some(v) => look(Number::new(id, tip, width)).show(ui, v),
        None => {
            let mut from = start;
            let set = look(Number::new(id, tip, width)).unset(unset).show(ui, &mut from);
            if set {
                *value = Some(from);
            }
            set
        }
    }
}

/// One of a few, with the first the usual. The other one that was picked.
pub(in crate::ui::screens) fn choice(ui: &Ui, id: &str, tip: Tip<'_>, words: &[&str], on: usize) -> Option<usize> {
    let was = (on != 0).then(|| words[0]);
    let mut picked = None;
    if property(ui, id, tip, was, |w| picked = Combo::new(id, tip, words[on], w).choose(ui, words, on)) {
        picked = Some(0);
    }
    picked.filter(|n| *n != on)
}

/// One of a few, with none of them the usual one. The other one that was
/// picked.
pub(in crate::ui::screens) fn one_of(ui: &Ui, id: &str, tip: Tip<'_>, words: &[&str], on: usize) -> Option<usize> {
    let mut picked = None;
    property(ui, id, tip, None, |w| picked = Combo::new(id, tip, words.get(on).copied().unwrap_or(""), w).choose(ui, words, on));
    picked.filter(|n| *n != on)
}

/// A whole number. The other one it was set to.
pub(super) fn whole(ui: &Ui, id: &str, tip: Tip<'_>, now: u32, ends: [u32; 2], unit: &str) -> Option<u32> {
    let mut value = now as f32;
    let mut changed = false;
    property(ui, id, tip, None, |w| {
        changed = Number::new(id, tip, w).ends(ends.map(|e| e as f32)).step(0.1, 0).unit(unit).show(ui, &mut value);
    });
    let to = (value.round().max(0.0) as u32).clamp(ends[0], ends[1]);
    (changed && to != now).then_some(to)
}

/// A list to add one of: `words` on the field, and what was picked.
pub(super) fn add(ui: &Ui, id: &str, tip: Tip<'_>, words: &str, of: &[String], none: &str) -> Option<usize> {
    let names: Vec<&str> = of.iter().map(String::as_str).collect();
    let mut picked = None;
    property(ui, id, tip, None, |w| {
        picked = Combo::new(id, tip, words, w).off(of.is_empty().then_some(none)).choose(ui, &names, names.len());
    });
    picked
}

/// Buttons under the fields, in their column. `draw` has the column's width.
pub(in crate::ui::screens) fn acts(ui: &Ui, draw: impl FnOnce(f32)) {
    let pad = Pad {
        left: size::LABEL_W + space::tab(),
        right: size::MARKER + 2.0 * space::FIELD,
        ..Pad::sides(0.0, space::GROUP)
    };
    layout::column(ui, |column| column.inset(pad, |buttons| buttons.put(draw)));
}

/// A kit action group aligned to the fields in this pane.
pub(super) fn action_row(ui: &Ui, draw: impl FnOnce(f32, &mut bar::ActionGroup<'_>)) {
    acts(ui, |w| bar::action_group_spaced(ui, space::word(), |row| draw(w, row)));
}

/// `buttons` at the right of the pane, each as wide as its words, on more
/// lines where they do not fit on one. The one that was pressed.
pub(super) fn closing_row(ui: &Ui, buttons: &[Button<'_>]) -> Option<usize> {
    let gap = space::word();
    let wide = buttons.iter().map(|b| b.natural(ui) + gap).sum::<f32>() - gap;
    let mut hit = None;
    layout::column(ui, |column| {
        let right = size::MARKER + 2.0 * space::FIELD;
        let pad = Pad { left: (column.width() - right - wide).max(space::EDGE), right, ..Pad::sides(0.0, space::GROUP) };
        column.inset(pad, |row| {
            row.put(|_| {
                bar::action_group_spaced(ui, gap, |row| {
                    for (n, button) in buttons.iter().enumerate() {
                        if row.item(button.natural(ui), |ui| button.show(ui)) {
                            hit = Some(n);
                        }
                    }
                });
            });
        });
    });
    hit
}

/// One of two buttons side by side in `w`, `space::word()` between them.
pub(in crate::ui::screens) fn half(w: f32) -> f32 {
    layout::solve(&[Len::REST; 2], w, space::word())[1].1.max(1.0)
}

/// Words across the pane, with its inset, on as many lines as they need.
pub(in crate::ui::screens) fn say(ui: &Ui, level: Level, words: &str) {
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, 0.0), |body| {
        if ui.calc_text_size(words)[0] + size::ICON + space::WORD <= body.width() {
            body.put(|width| feedback::message(ui, level, words, width));
        } else {
            body.inset(Pad::sides(0.0, space::GROUP), |lines| lines.put(|w| feedback::explain(ui, level, words, w)));
        }
    }));
}

/// The places shown of a number that goes from `lo` to `hi`: fewer, the
/// further it goes.
pub(in crate::ui::screens) fn places(lo: f32, hi: f32) -> usize {
    match (hi - lo).abs() {
        span if span >= 100.0 => 0,
        span if span >= 10.0 => 1,
        span if span > 0.5 => 2,
        _ => 3,
    }
}

/// Two numbers side by side: a place, or a size. Whether one changed.
pub(super) fn pair(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut [f32; 2]) -> bool {
    let mut changed = false;
    property(ui, id, tip, None, |width| {
        let field = Vector { id, tip, width, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off: None };
        changed = field.show(ui, value).changed;
    });
    changed
}

/// `words` to tick, in the row of `name`. Whether it was flipped.
pub(in crate::ui::screens) fn tick(ui: &Ui, id: &str, name: &str, words: &str, does: &str, on: &mut bool) -> bool {
    let mut changed = false;
    property(ui, id, Tip::new(name, does), None, |_| changed = button::check(ui, id, &Tip::new(words, does), on, false, None));
    changed
}

/// A line of progress across the pane.
pub(in crate::ui::screens) fn progress(ui: &Ui, done: Option<f32>) {
    layout::column(ui, |column| column.inset(Pad::all(space::GROUP), |body| {
        body.put(|width| feedback::progress(ui, width, done));
    }));
}

/// A value on its way to the ground: it shows as it is dragged or typed, and
/// is laid once it is let go of, so that one drag is one step of Undo.
#[derive(Debug)]
pub(in crate::ui::screens) struct Draft<T>(Option<T>);

impl<T> Default for Draft<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Clone + PartialEq> Draft<T> {
    /// `edit` changes what is shown, and answers whether it did. Answers the
    /// value to lay, when `now` is no longer it.
    pub(in crate::ui::screens) fn show(&mut self, ui: &Ui, now: &T, edit: impl FnOnce(&mut T) -> bool) -> Option<T> {
        let mut value = self.0.clone().unwrap_or_else(|| now.clone());
        if edit(&mut value) {
            self.0 = Some(value);
        }
        self.settle(now, ui.is_any_item_active())
    }

    fn settle(&mut self, now: &T, held: bool) -> Option<T> {
        if held {
            return None;
        }
        self.0.take().filter(|v| v != now)
    }
}

/// The brush's three numbers in the bar over the picture. `strength` is what
/// the second is called. Paint uses the compact brush fields.
pub(super) fn bristles(cx: &mut Cx<'_, '_>, [size_w, share_w]: [f32; 2], strength: Option<&str>, soft: bool) {
    let ui = cx.ui;
    let brush: &mut Bristles = cx.app.terrain.bristles_mut();
    bar::word(ui, "Size");
    let tip = Tip::new("Size", "How far the brush reaches from its middle").key(Bound::Own("[ ]"));
    let reach = Number::new("land-size", tip, size_w).ends([LEAST, 32.0]).step(0.05, 1).unit("units");
    bar::centred(ui, size::FIELD, || reach.show(ui, &mut brush.size));
    if let Some(name) = strength {
        bar::next(ui);
        bar::word(ui, name);
        let tip = Tip::new(name, "How much one stroke does").key(Bound::Own("Shift+[ ]"));
        share(ui, "land-strength", share_w, tip, [5.0, 100.0], &mut brush.strength);
    }
    if soft {
        bar::next(ui);
        bar::word(ui, "Soft edge");
        share(ui, "land-soft", share_w, Tip::new("Soft edge", "How much of the brush fades out"), [0.0, 100.0], &mut brush.soft);
    }
}

/// A part of one in hundredths, on a bar.
fn share(ui: &Ui, id: &str, width: f32, tip: Tip<'_>, ends: [f32; 2], value: &mut f32) {
    let mut shown = (*value * 100.0).round();
    let part = Number::new(id, tip, width).ends(ends).step(0.5, 0).unit("%");
    if bar::centred(ui, size::FIELD, || part.show(ui, &mut shown)) {
        *value = shown / 100.0;
    }
}

/// The open level's name, for a sentence.
pub(in crate::ui::screens) fn level(app: &App) -> String {
    #[cfg(feature = "native")]
    if let Some(card) = app.level_card().filter(|c| !c.name.is_empty()) {
        return card.name.clone();
    }
    app.loaded_map().or_else(|| app.session.map_name()).map_or_else(|| "This level".to_owned(), |map| app.name_of_map(map))
}

/// What stands in the pane while the ground cannot be worked on: why it did
/// not read, how far it has opened, or that there is none, with what can be
/// done. Whether there is a ground to work on.
pub(super) fn ready(cx: &mut Cx<'_, '_>) -> bool {
    let ui = cx.ui;
    if let Some(why) = cx.app.terrain.problem() {
        say(ui, Level::Error, why);
        return false;
    }
    if let Some((done, of)) = cx.app.terrain.opening() {
        say(ui, Level::Info, &format!("Opening the ground, step {done} of {of}"));
        progress(ui, Some(done as f32 / of.max(1) as f32));
        return false;
    }
    if cx.app.terrain.sheet().is_none() {
        let words = format!("{} has no ground sheet", level(cx.app));
        let room = [ui.content_region_avail()[0], 7.0 * size::ROW];
        let what = if cx.app.terrain_plates().is_empty() {
            "Puts level ground under the whole level, to shape and paint"
        } else {
            "Puts level ground in place of the floor plate, to shape and paint. Starts and items on the plate stand on it"
        };
        let lay = ("Lay a ground sheet", what);
        if feedback::empty(ui, "land-lay", Icon::Ground, &words, "Its ground is structure", Some(lay), room)
            && let Err(why) = cx.app.terrain_lay_first(true)
        {
            cx.app.error(why);
        }
        let edit = Button::new("land-geometry", "Edit as geometry", "Changes the level's own ground, corner by corner");
        layout::column(ui, |column| {
            column.band(size::PANE_TOOLS, |bar| {
                bar.stick(Stick::Centre, [edit.natural(ui), size::button()]).draw(ui, |slot| {
                    if edit.width(slot.width()).show(ui)
                        && let Err(why) = cx.app.take_world_tool(WorldTool::Geometry)
                    {
                        cx.app.info(why);
                    }
                });
            });
        });
        return false;
    }
    if let Some(why) = &cx.app.terrain.game_refused {
        say(ui, Level::Warning, &format!("The game does not show it: {why}"));
    }
    if let Some(why) = &cx.app.terrain.built_stays {
        say(ui, Level::Warning, &format!("The game still shows the ground its map was built with: {why}"));
    }
    true
}

/// What the status bar says while the ground cannot be worked on.
pub(super) fn not_ready(app: &App) -> Option<String> {
    let tool = &app.terrain;
    if tool.problem().is_some() {
        return Some("The ground of this level does not read. The pane says why.".into());
    }
    if let Some((done, of)) = tool.opening() {
        return Some(format!("Opening the ground, step {done} of {of}"));
    }
    if let Some((name, done, of)) = tool.running() {
        return Some(format!("{name}: step {done} of {of}. Escape stops it there."));
    }
    tool.sheet().is_none().then(|| format!("{}.", no_sheet(&level(app))))
}

/// A part of the whole, for a person: `12%`, `under 1%`.
pub(super) fn percent(part: f32) -> String {
    match part * 100.0 {
        p if p <= 0.0 => "0%".into(),
        p if p < 1.0 => "under 1%".into(),
        p => format!("{p:.0}%"),
    }
}

/// How many places of the ground one climber cannot climb, and how bad that
/// is.
pub(super) fn climbs(name: &str, places: Option<usize>) -> (Level, String) {
    let who = a_climber(name);
    match places {
        None => (Level::Info, format!("What {} climbs is not known", who.replacen('A', "a", 1))),
        Some(1) => (Level::Warning, format!("{who} can't climb 1 slope")),
        Some(n) if n > 0 => (Level::Warning, format!("{who} can't climb {} slopes", crate::ui::kit::words::thousands(n))),
        Some(_) => (Level::Done, format!("{who} gets everywhere")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_has_fewer_places_the_further_it_goes() {
        assert_eq!([places(-90.0, 90.0), places(0.0, 40.0), places(0.0, 1.0), places(0.0, 0.2)], [0, 1, 2, 3]);
    }

    #[test]
    fn a_dragged_value_is_laid_once_when_it_is_let_go() {
        let mut draft = Draft(Some(4.0));
        assert_eq!(draft.settle(&1.0, true), None, "it is still held");
        assert_eq!(draft.settle(&1.0, false), Some(4.0));
        assert_eq!(draft.settle(&1.0, false), None, "once");
        assert_eq!(Draft(Some(1.0)).settle(&1.0, false), None, "nothing changed");
    }

    #[test]
    fn a_part_is_said_as_a_person_would() {
        assert_eq!([percent(0.0), percent(0.004), percent(0.184)], ["0%", "under 1%", "18%"]);
        assert_eq!(climbs("warthog", Some(2)), (Level::Warning, "A Warthog can't climb 2 slopes".into()));
        assert_eq!(climbs("warthog", Some(0)).0, Level::Done);
        assert_eq!(climbs("warthog", None).0, Level::Info);
    }
}
