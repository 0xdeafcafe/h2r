//! A thing before and after, with its values: the picture with its line to
//! drag, the waves of a sound or the lines of a text. History shows what an
//! entry changed with it, and a package's page what the package does.

mod values;

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::upload;
use crate::app::frame::plural;
use crate::app::past::{Art, Drawing, Page, Sides, Thing, Wave, Way};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::compare::text::{Pair, lines};
use crate::ui::kit::compare::waves::{Lane, WaveHit, waves};
use crate::ui::kit::compare::{self, Compare, Ghost, Sight};
use crate::ui::kit::delta::{DELTA, Delta};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::map_list::MapListUi;
use crate::ui::shell::Cx;

/// The least a picture is given, and the most its values are.
pub(super) const PICTURE: f32 = 180.0;
const VALUES: usize = 4;
/// From this width on values stand in two columns.
const TWO: f32 = 860.0;
/// Between the two columns.
const GAP: f32 = 24.0;
/// How far a key moves the line, as a share of the picture.
const NUDGE: f32 = 0.02;

const WAYS: [(&str, &str); 3] = [
    ("Line", "One over the other, with a line to drag"),
    ("Side by side", "Both at once"),
    ("Blink", "One after the other, so that what moved stands out"),
];
const COLUMNS: [(&str, &str); 2] = [("Side by side", "Both at once"), ("In one", "What went over what came")];

/// What the two sides are called, and what stands where one is not there.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui::screens) struct Names<'a> {
    pub sides: [&'a str; 2],
    pub missing: [&'a str; 2],
}

/// How the thing in front is looked at.
#[derive(Default)]
pub(in crate::ui::screens) struct Seen {
    sight: Sight,
    /// The folds of a text that were opened.
    open: BTreeSet<usize>,
    /// Every value is listed.
    all: bool,
    /// The values band is folded.
    values_shut: bool,
}

impl Seen {
    /// The line between before and after, moved by a key.
    pub(in crate::ui::screens) fn nudge(&mut self, by: f32) {
        self.sight.line = (self.sight.line + by * NUDGE).clamp(0.0, 1.0);
    }

    /// The ways to look at `thing`, at the left of a bar.
    pub(in crate::ui::screens) fn ways(&mut self, ui: &Ui, page: &mut Page, thing: &Thing) {
        match &thing.sides {
            Sides::Pictures { moved, .. } => {
                let way = Way::ALL.iter().position(|w| *w == page.way).unwrap_or(0);
                if let Some(n) = tabs::switch(ui, "history-way", &WAYS, way) {
                    page.way = Way::ALL[n];
                }
                bar::gap(ui);
                let near = self.sight.is_near();
                if Tool::new("history-nearer", Icon::Add, "Nearer", "Shows less of it, larger").key(Bound::Focused("+")).show(ui) {
                    self.sight.step(true);
                }
                bar::next(ui);
                let far = (!near).then_some("All of it is in sight");
                if Tool::new("history-farther", Icon::Remove, "Farther", "Shows more of it, smaller").key(Bound::Focused("-")).off(far).show(ui) {
                    self.sight.step(false);
                }
                bar::next(ui);
                if Tool::new("history-fit", Icon::Fit, "All of it", "Fits it into its room").key(Bound::Focused("0")).off(far).show(ui) {
                    self.sight.fit();
                }
                if !moved.is_empty() {
                    bar::gap(ui);
                    let shown = !page.no_ghosts;
                    if Tool::new("history-ghosts", Icon::Move, "What moved", "Shows where moved things stood and stand").switch(shown).show(ui) {
                        page.no_ghosts = shown;
                    }
                    bar::next(ui);
                    bar::said(ui, &format!("{} moved", plural(moved.len(), "thing", "things")));
                }
            }
            Sides::Text(_) => {
                let way = usize::from(page.way != Way::Beside && page.way != Way::Line);
                if let Some(n) = tabs::switch(ui, "history-columns", &COLUMNS, way) {
                    page.way = [Way::Beside, Way::Blink][n];
                }
            }
            Sides::None => bar::said(
                ui,
                &match &thing.drawing {
                    Drawing::Same => format!("{} looks the same before and after", thing.name),
                    Drawing::Failed(why) => format!("{} has no picture. {why}", thing.name),
                    Drawing::No | Drawing::Coming | Drawing::Done => thing.name.clone(),
                },
            ),
            Sides::Waves { .. } => bar::said(ui, &thing.name),
        }
    }

    /// `thing` before and after, over `room`. Its pictures are kept on the
    /// GPU under `key`. For a sound, what was pressed: the side to play and
    /// from where, or none to stop.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui::screens) fn compare(
        &mut self,
        cx: &mut Cx<'_, '_>,
        pictures: &mut MapListUi,
        key: &str,
        thing: &Thing,
        Names { sides: names, missing }: Names<'_>,
        room: [f32; 2],
    ) -> Option<Option<(usize, f32)>> {
        let ui = cx.ui;
        let page = &cx.app.past.page;
        match &thing.sides {
            Sides::Pictures { before, after, pixels, moved } => {
                let way = match page.way {
                    Way::Line => compare::Way::Line,
                    Way::Beside => compare::Way::Beside,
                    Way::Blink => compare::Way::Blink,
                };
                let ghosts: Vec<Ghost<'_>> =
                    if page.no_ghosts { Vec::new() } else { moved.iter().map(|m| Ghost { name: &m.name, was: m.was, is: m.is }).collect() };
                let mut up = |side: &str, art: &Option<Art>| art.as_ref().and_then(|art| upload(pictures, cx.gpu, &format!("{key}/{side}"), art));
                let pictures = [up("before", before), up("after", after)];
                Compare {
                    id: "history-compare",
                    tip: Tip::new(&thing.name, "Drag to see more of one. The wheel goes nearer"),
                    names,
                    pictures,
                    missing,
                    pixels: *pixels,
                    ghosts: &ghosts,
                    way,
                }
                .show(ui, room, &mut self.sight);
                None
            }
            Sides::Waves { before, after } => {
                let lanes = [lane(before.as_ref(), names[0], missing[0]), lane(after.as_ref(), names[1], missing[1])];
                waves(ui, "history-waves", &lanes, cx.app.past.playing, room).map(|hit| match hit {
                    WaveHit::Play(n, along) => Some((n, along)),
                    WaveHit::Stop => None,
                })
            }
            Sides::Text(rows) => {
                let pairs: Vec<Pair<'_>> = rows.iter().map(|r| Pair { was: side(&r.was), is: side(&r.is) }).collect();
                lines(ui, "history-text", names, &pairs, page.way != Way::Blink, &mut self.open, room);
                None
            }
            Sides::None => None,
        }
    }

    /// The room the values under the picture take.
    pub(in crate::ui::screens) fn values_height(&self, thing: &Thing, wide: f32, room: f32) -> f32 {
        if thing.values.is_empty() || !has_picture(thing) {
            return 0.0;
        }
        if self.values_shut {
            return size::BAND + space::GROUP;
        }
        let rows = thing.values.len().div_ceil(columns(wide));
        let rows = if self.all { rows } else { rows.min(VALUES) };
        let want = size::BAND + 2.0 * space::GROUP + rows as f32 * DELTA;
        want.min((room - size::TOOLBAR - PICTURE).max(0.0))
    }

    /// The values of `thing`, each with its own way back: the one that is
    /// to go back. `most` is how many are listed before all are asked for.
    pub(in crate::ui::screens) fn values(&mut self, ui: &Ui, thing: &Thing, room: [f32; 2], most: Option<usize>) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let columns = columns(room[0]);
        let most = most.unwrap_or(VALUES * columns);
        let from = self.values_heading(ui, thing, most)?;
        let shown = if self.all { thing.values.len() } else { thing.values.len().min(most) };
        let mut back = None;
        ui.set_cursor_screen_pos([x, from]);
        scroll(ui, "history-values", [room[0], (y + room[1] - from).max(1.0)], || {
            let [x, y] = ui.cursor_screen_pos();
            let each = ((ui.content_region_avail()[0] - GAP * (columns - 1) as f32) / columns as f32).floor();
            let down = shown.div_ceil(columns);
            for (n, value) in thing.values.iter().take(shown).enumerate() {
                // Down the first column, then the next.
                let (column, row) = (n / down.max(1), n % down.max(1));
                ui.set_cursor_screen_pos([x + column as f32 * (each + GAP), y + row as f32 * DELTA]);
                let delta = Delta {
                    id: &format!("history-value-{n}"),
                    name: &value.name,
                    was: &value.was,
                    is: &value.is,
                    share: value.share,
                    undone: value.undone,
                    off: value.off.as_deref(),
                };
                if delta.show(ui, each) {
                    back = Some(n);
                }
            }
            end_at(ui, [x, y + down as f32 * DELTA]);
        });
        back
    }

    fn values_heading(&mut self, ui: &Ui, thing: &Thing, most: usize) -> Option<f32> {
        let head = if thing.values.is_empty() { "Nothing else is known about it".to_owned() } else { plural(thing.values.len(), "value changed", "values changed") };
        let mut open = !self.values_shut;
        let words = if self.all { "Show fewer" } else { "Show all" };
        let more = (open && thing.values.len() > most).then(|| {
            Button::new("history-values-all", words, "Lists every value, or the first few")
                .tone(Tone::Link).key(Bound::Focused("Return"))
        });
        let room = more.as_ref().map_or(0.0, |button| button.natural(ui) + space::edge());
        form::band_with(ui, "history-value-band", &head, "", &mut open, room, || {
            if more.is_some_and(|button| button.show(ui)) {
                self.all ^= true;
            }
        });
        self.values_shut = !open;
        open.then(|| ui.cursor_screen_pos()[1])
    }
}

fn columns(wide: f32) -> usize {
    if wide >= TWO { 2 } else { 1 }
}

/// Whether `thing` is seen, or will be.
pub(in crate::ui::screens) fn has_picture(thing: &Thing) -> bool {
    thing.sides != Sides::None || thing.drawing == Drawing::Coming
}

fn lane<'a>(wave: Option<&'a Wave>, name: &'a str, missing: &'a str) -> Lane<'a> {
    Lane { name, peaks: wave.map_or(&[][..], |w| &w.peaks[..]), seconds: wave.map_or(0.0, |w| w.seconds), missing }
}

fn side(line: &Option<(usize, String)>) -> Option<(usize, &str)> {
    line.as_ref().map(|(n, words)| (*n, words.as_str()))
}
