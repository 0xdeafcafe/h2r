//! The day under the picture (docs/apps/studio/design/fog.md, "By the hour"):
//! a row for the air and one for each mist, with their colour over the day,
//! how much of a mist there is, and their keys. What a key does is
//! `app::fog_day`.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use dear_imgui_rs::FocusedFlags;
use sky_edit::{Ramps, Sky};

use super::super::land;
use crate::app::environment::{self as env, CycleKind};
use crate::app::fog_day::{DAY, DayRow, Kept, Line, Move};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::timeline::{Clock, Hit, Item, Key, Span, Timeline, Track};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{aside, end_at};
use crate::ui::shell::Cx;

/// How tall the pane is, and a row of it that has a curve.
pub(super) const TALL: f32 = 150.0;
const HIGH: f32 = 28.0;
/// A quarter of an hour: what is dragged keeps to it.
const STEP: f32 = 0.25;
/// The last hour one can stand at; the next is the first.
const LAST: f32 = 23.98;
/// The colours of the air are worked out at so many hours.
const COLOURS: usize = 49;
/// A row's keys are numbered from so many times its place in the list.
const KEYS: usize = 1024;
/// A key moved up by less than this was moved along.
const LEVEL: f32 = 0.004;
const INK: [[f32; 4]; 1] = [t::DIM];

fn id(row: usize, key: usize) -> u32 {
    (row * KEYS + key) as u32
}

fn of(id: u32) -> (usize, usize) {
    (id as usize / KEYS, id as usize % KEYS)
}

/// Colours at even steps of a day, each with its hour.
fn washes(all: &[[f32; 4]]) -> Vec<(f32, [f32; 4])> {
    let last = all.len().saturating_sub(1).max(1) as f32;
    all.iter().enumerate().map(|(n, ink)| (n as f32 / last * DAY, *ink)).collect()
}

/// The rows as they were when a key was taken: each frame of a drag is made
/// from that, so one key can go past another.
struct Held {
    rows: Vec<DayRow>,
    kept: BTreeMap<usize, Kept>,
    now: BTreeMap<u32, Key>,
}

/// The colours of the air, kept while what they come from is the same.
type AirColours = (Option<Sky>, Ramps, Option<String>, Vec<[f32; 4]>);

#[derive(Default)]
pub(super) struct Day {
    span: Span,
    held: Option<Held>,
    /// The mist that was picked in the last frame.
    picked: Option<Option<String>>,
    air: Option<AirColours>,
    high: f32,
}

impl Day {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Result<(), String> {
        let (ui, room) = (cx.ui, cx.room);
        let rows = cx.app.fog_day_rows();
        if rows.is_empty() {
            land::say(ui, Level::Info, "The air is clear and there is no mist. Lay some in the Fog pane, and it has a row here");
            return Ok(());
        }
        if ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) {
            cx.app.fog.placing.day_at = Some(ui.frame_count());
        }
        self.follow(cx, &rows);
        let (hour, runs) = (cx.app.fog_hour(), cx.app.pairing.environment.playing());
        if !self.span.scrubbing() {
            self.span.head = hour;
        }
        let corner = ui.cursor_screen_pos();
        let hits = self.timeline(cx, &rows, room);
        let mut done = Ok(());
        for hit in hits {
            done = done.and(self.hit(cx, &rows, hit));
        }
        // At the left of the clock, over the names.
        ui.set_cursor_screen_pos(corner);
        aside(ui, || {
            let (icon, name, does) = if runs {
                (Icon::Pause, "Pause", "The day stands still at this hour")
            } else {
                (Icon::Play, "Play", "Lets the day go on from this hour, here and for who plays")
            };
            if Tool::new("fog-day-play", icon, name, does).key(Bound::Own("Space")).side(size::RULER).show(ui) {
                done = std::mem::replace(&mut done, Ok(())).and(play(cx, !runs));
            }
            ui.same_line_with_spacing(0.0, space::ICON);
            let does = "Keeps all the picked row is now at this hour";
            if Tool::new("fog-day-key", Icon::Key, "Key it here", does).key(Bound::Own("K")).side(size::RULER).show(ui) {
                let row = self.row_picked().and_then(|n| rows.get(n)).or(rows.first());
                let keyed = row.map_or(Ok(()), |row| cx.app.fog_day_key(&row.line, hour));
                done = std::mem::replace(&mut done, Ok(())).and(keyed);
            }
        });
        end_at(ui, [corner[0], corner[1] + room[1]]);
        done
    }

    fn row_picked(&self) -> Option<usize> {
        self.span.picked.iter().find_map(|item| match item {
            Item::Track(n) => Some(*n as usize),
            Item::Key(k) => Some(of(*k).0),
            Item::Clip(_) => None,
        })
    }

    /// Picks here what was picked in the list or in the picture.
    fn follow(&mut self, cx: &Cx<'_, '_>, rows: &[DayRow]) {
        if self.held.is_some() {
            return;
        }
        let placing = &cx.app.fog.placing;
        if placing.keys.is_empty() {
            self.span.picked.retain(|item| !matches!(item, Item::Key(_)));
        }
        if self.picked.as_ref() == Some(&placing.picked) {
            return;
        }
        self.picked = Some(placing.picked.clone());
        let line = placing.picked.clone().map_or(Line::Level, Line::Place);
        if let Some(n) = rows.iter().position(|row| row.line == line) {
            self.span.pick(Item::Track(n as u32));
            self.span.show_track(n as u32);
        }
    }

    fn timeline(&mut self, cx: &Cx<'_, '_>, rows: &[DayRow], room: [f32; 2]) -> Vec<Hit> {
        let air = self.air_colours(cx);
        let held = self.held.as_ref().filter(|h| h.rows.len() == rows.len());
        let high = if self.high > 0.0 { self.high } else { HIGH };
        let ramps: Vec<Vec<[f32; 4]>> = rows
            .iter()
            .map(|row| match row.line {
                Line::Air => air.clone(),
                _ => row.colours.iter().map(|[r, g, b]| [*r, *g, *b, 0.75]).collect(),
            })
            .collect();
        let tracks: Vec<Track<'_>> = rows
            .iter()
            .enumerate()
            .map(|(n, row)| {
                let line = |(i, up): (usize, &f32)| [i as f32 / (row.amounts.len() - 1) as f32 * DAY, *up];
                let hours = held.map_or(&row.hours, |h| &h.rows[n].hours);
                let keys = hours.iter().enumerate().map(|(k, at)| {
                    let at = held.and_then(|h| h.now.get(&id(n, k))).map_or(*at as f32, |key| key.at);
                    Key { id: id(n, k), at, value: row.amount_at(at) }
                });
                Track {
                    id: n as u32,
                    icon: Some(Icon::Fog),
                    name: &row.name,
                    does: match row.line {
                        Line::Air => "The colour of the air over the day. Its keys have how far it is clear, how thick it is and its colour",
                        _ => "Its colour, and how much of it there is, over the day. Drag a key along for its hour, and up for more",
                    },
                    note: if row.hidden { "hidden" } else if hours.is_empty() { "all day" } else { "" },
                    high: if row.line == Line::Air { 0.0 } else { high },
                    keys: keys.collect(),
                    lines: if row.amounts.len() > 1 { vec![row.amounts.iter().enumerate().map(line).collect()] } else { Vec::new() },
                    inks: &INK,
                    washes: washes(&ramps[n]),
                    muted: (row.line != Line::Air).then_some(row.hidden),
                    ..Track::default()
                }
            })
            .collect();
        let day = Timeline { id: "fog-day", length: DAY, clock: Clock::Hours, step: STEP, tracks: &tracks, marks: &[], range: None, snap: true, takes: None, off: None };
        day.show(cx.ui, room, &mut self.span)
    }

    fn air_colours(&mut self, cx: &Cx<'_, '_>) -> Vec<[f32; 4]> {
        let ramps = cx.app.level_air().ramps;
        // The ramps go by the hour as well, and a sky's own are the same all day.
        let ramps = if cx.app.level_sky().is_some() { Ramps::default() } else { ramps };
        let fog = cx.app.sky_fog().map(|f| f.id.clone());
        match &self.air {
            Some((sky, was, id, colours)) if sky.as_ref() == cx.app.level_sky() && *was == ramps && *id == fog => colours.clone(),
            _ => {
                let colours: Vec<[f32; 4]> = cx.app.fog_air_colours(COLOURS).into_iter().map(|[r, g, b]| [r, g, b, 1.0]).collect();
                self.air = Some((cx.app.level_sky().cloned(), ramps, fog, colours.clone()));
                colours
            }
        }
    }

    fn hit(&mut self, cx: &mut Cx<'_, '_>, rows: &[DayRow], hit: Hit) -> Result<(), String> {
        match hit {
            Hit::Head { at, .. } => env::set_hour(cx.app, at.clamp(0.0, LAST)).map(drop),
            Hit::Open(Item::Key(key)) => {
                let (row, n) = of(key);
                let hour = rows.get(row).and_then(|row| row.hours.get(n));
                hour.map_or(Ok(()), |at| env::set_hour(cx.app, (*at as f32).min(LAST)).map(drop))
            }
            Hit::Play => {
                let on = !cx.app.pairing.environment.playing();
                play(cx, on)
            }
            Hit::Picked => {
                self.pick(cx, rows);
                Ok(())
            }
            Hit::Muted(n) => match rows.get(n as usize) {
                Some(DayRow { line: Line::Level, hidden, .. }) => cx.app.mist_hide(None, !hidden),
                Some(DayRow { line: Line::Place(id), hidden, .. }) => cx.app.mist_hide(Some(id.as_str()), !hidden),
                _ => Ok(()),
            },
            Hit::High { high, .. } => {
                self.high = high;
                Ok(())
            }
            Hit::AddKey { track, at, .. } => rows.get(track as usize).map_or(Ok(()), |row| cx.app.fog_day_key(&row.line, at)),
            Hit::KeysMoved { keys, done } => self.moved(cx, rows, &keys, done),
            // Delete is the Fog tool's own key, which has the picked keys. No
            // part of a day repeats, and no row folds or has a menu.
            _ => Ok(()),
        }
    }

    /// What is picked here is for the pane and the picture too.
    fn pick(&mut self, cx: &mut Cx<'_, '_>, rows: &[DayRow]) {
        let Some(row) = self.row_picked().and_then(|n| rows.get(n)) else {
            cx.app.fog.placing.keys.clear();
            return;
        };
        let mist = if let Line::Place(id) = &row.line { Some(id.clone()) } else { None };
        let placing = &mut cx.app.fog.placing;
        placing.pick(mist.clone());
        placing.keys = self.keys(rows);
        self.picked = Some(mist);
    }

    /// The picked keys, by their rows and their hours.
    fn keys(&self, rows: &[DayRow]) -> Vec<(Line, f64)> {
        let key = |item: &Item| {
            let Item::Key(key) = item else { return None };
            let (row, n) = of(*key);
            let row = rows.get(row)?;
            Some((row.line.clone(), *row.hours.get(n)?))
        };
        self.span.picked.iter().filter_map(key).collect()
    }

    fn moved(&mut self, cx: &mut Cx<'_, '_>, rows: &[DayRow], keys: &[Key], done: bool) -> Result<(), String> {
        let held = self.held.get_or_insert_with(|| Held { rows: rows.to_vec(), kept: BTreeMap::new(), now: BTreeMap::new() });
        let mut moves: BTreeMap<usize, Vec<Move>> = BTreeMap::new();
        for key in keys {
            let (n, k) = of(key.id);
            let Some((row, from)) = held.rows.get(n).and_then(|row| Some((row, *row.hours.get(k)?))) else { continue };
            let to = key.at.clamp(0.0, DAY);
            let was = row.amount_at(from as f32);
            let amount = key.value.filter(|v| was.is_some_and(|was| (v - was).abs() > LEVEL));
            held.now.insert(key.id, Key { at: to, ..*key });
            moves.entry(n).or_default().push(Move { from, to, amount });
        }
        let mut next = BTreeMap::new();
        for (n, moves) in &moves {
            if let Entry::Vacant(entry) = held.kept.entry(*n)
                && let Some(kept) = cx.app.fog_day_kept(&held.rows[*n].line)
            {
                entry.insert(kept);
            }
            if let Some(to) = held.kept.get(n).and_then(|kept| kept.moved(moves)) {
                next.insert(*n, to);
            }
        }
        let put = cx.app.fog_day_put(next.values().cloned().collect());
        if done || put.is_err() {
            self.held = None;
            cx.app.fog_let_go();
            // A key that went past another has another number.
            let rows = cx.app.fog_day_rows();
            let key = |(n, m): (usize, &Move)| {
                let hours = &rows.get(n)?.hours;
                let k = hours.iter().position(|at| (*at as f32 - m.to).abs() < 0.02)?;
                Some(Item::Key(id(n, k)))
            };
            self.span.picked = moves.iter().flat_map(|(n, all)| all.iter().map(move |m| (*n, m))).filter_map(key).collect();
            cx.app.fog.placing.keys = self.keys(&rows);
        }
        put
    }
}

fn play(cx: &mut Cx<'_, '_>, on: bool) -> Result<(), String> {
    let kind = if on { CycleKind::Cycle } else { CycleKind::Static };
    env::set_kind(cx.app, kind).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keys_number_has_its_row_and_its_place() {
        assert_eq!([id(0, 0), id(2, 5), id(33, 1023)].map(of), [(0, 0), (2, 5), (33, 1023)]);
    }
}
