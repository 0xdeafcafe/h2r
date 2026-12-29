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
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad};
use crate::ui::kit::row::Rows;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::map_list::MapListUi;
use crate::ui::shell::Cx;

/// The least a picture is given, and the most its values are.
pub(super) const PICTURE: f32 = size::SCREEN_STRIP[0];
const VALUES: usize = 4;
/// From this width on values stand in two columns.
const TWO: f32 = size::FORM_W + size::FORM_W;
/// How far a key moves the line, as a share of the picture.
const NUDGE_STEPS: u8 = 50;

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
        self.sight.line = (self.sight.line + by / f32::from(NUDGE_STEPS)).clamp(0.0, 1.0);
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
                    crate::ui::kit::touch::acted("fit");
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
            return size::BAND;
        }
        let rows = thing.values.len().div_ceil(columns(wide));
        let rows = if self.all { rows } else { rows.min(VALUES) };
        let want = size::BAND + 2.0 * space::GROUP + rows as f32 * DELTA;
        want.min((room - size::TOOLBAR - PICTURE).max(0.0))
    }

    /// The values of `thing`, each with its own way back.
    pub(in crate::ui::screens) fn values(&mut self, ui: &Ui, thing: &Thing, room: [f32; 2], most: Option<usize>) -> Option<usize> {
        let most = most.unwrap_or(VALUES * columns(room[0]));
        self.value_columns(ui, thing, room, most, [DELTA, space::EDGE], |n, cell| {
            let value = &thing.values[n];
            let delta = Delta {
                id: &format!("history-value-{n}"),
                name: &value.name,
                was: &value.was,
                is: &value.is,
                share: value.share,
                undone: value.undone,
                off: value.off.as_deref(),
            };
            delta.show(ui, cell.width())
        })
    }

    /// The fold and a scrollable set of columns, filled down each column.
    fn value_columns(
        &mut self, ui: &Ui, thing: &Thing, room: [f32; 2], most: usize, [row_height, gap]: [f32; 2],
        mut draw: impl FnMut(usize, Area) -> bool,
    ) -> Option<usize> {
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let open = dock.top(size::BAND, |_| Rows::default().within(ui, || self.values_heading(ui, thing, most))).unwrap_or(false);
        let shown = if self.all { thing.values.len() } else { thing.values.len().min(most) };
        if !open || shown == 0 {
            return None;
        }
        let count = columns(room[0]).min(shown);
        let down = shown.div_ceil(count);
        let widths = vec![Len::REST; count];
        let mut back = None;
        dock.rest().pad(Pad::sides(0.0, space::GROUP)).scroll(ui, "history-values", |column| {
            column.put(|width| {
                layout::across(ui, [width, down as f32 * row_height], &widths, gap, |group, cell| {
                    let first = group * down;
                    layout::column_wide(ui, cell.width(), |column| {
                        for n in first..(first + down).min(shown) {
                            if column.band(row_height, |row| draw(n, row)).unwrap_or(false) {
                                back = Some(n);
                            }
                        }
                    });
                });
            });
        });
        back
    }

    fn values_heading(&mut self, ui: &Ui, thing: &Thing, most: usize) -> bool {
        let head = match thing.values.len() {
            0 => "Nothing else is known about it".to_owned(),
            count if thing.values.iter().all(values::is_step) => plural(count, "step", "steps"),
            count => plural(count, "value changed", "values changed"),
        };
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
        open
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
