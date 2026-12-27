//! The day under the picture: a track for the colours behind it all, one for
//! each thing in the sky and one for each other part that changes, each with
//! the colour it has from one midnight to the next and the keys that make it.
//! The numbers of a key are in the pane at the right, at its hour.

use std::collections::BTreeMap;

use dear_imgui_rs::{FocusedFlags, Key as Press, Ui};
use sky_edit::{Dial, Sky, Worth};

use super::told;
use crate::app::environment as env;
use crate::app::pools;
use crate::app::sky_list::Item;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::colour::Kept;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{self, Clock, Hit, Span, Timeline, Track};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::end_at;
use crate::ui::screens::world::sky::layers;
use crate::ui::shell::Cx;

/// A minute: what is dragged keeps to it.
const STEP: f32 = 1.0 / 60.0;
/// The last hour of a day a key or the clock stands at.
const LAST: f32 = 23.99;
/// The parts of a day a track's colour is painted in.
const PARTS: usize = 24;
/// Keys this near to each other are one on the strip.
const NEAR: f32 = 0.02;
/// How much is left of the colour of a thing while it is under the horizon.
const UNDER: f32 = 0.2;
const MENU: &str = "##skybox-day-menu";

/// A key on the strip: every number of its part that has one at that hour.
#[derive(Clone, Debug, PartialEq)]
struct Keyed {
    hour: f32,
    dials: Vec<String>,
}

/// A track.
#[derive(Clone, Debug, PartialEq)]
struct Lane {
    /// The part of the document it is of.
    part: String,
    /// It is a thing of the sky, to pick with it.
    layer: bool,
    name: String,
    icon: Icon,
    washes: Vec<(f32, [f32; 4])>,
    keys: Vec<Keyed>,
    /// The numbers and colours a key is put on while it has none.
    first: Vec<String>,
}

impl Lane {
    /// What a new key of it is a key of.
    fn dials(&self) -> Vec<String> {
        let mut all: Vec<String> = self.keys.iter().flat_map(|k| k.dials.iter().cloned()).collect();
        all.sort();
        all.dedup();
        if all.is_empty() { self.first.clone() } else { all }
    }
}

fn of_part<'a>(dials: &'a [Dial], part: &str) -> impl Iterator<Item = (&'a Dial, &'a str)> {
    dials.iter().filter_map(move |d| d.name.rsplit_once('.').filter(|(of, _)| *of == part).map(|(_, field)| (d, field)))
}

fn keys_of(dials: &[Dial], part: &str) -> Vec<Keyed> {
    let mut all: Vec<(f32, String)> = of_part(dials, part).flat_map(|(d, _)| d.keys.iter().map(|at| (*at, d.name.clone()))).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut keys: Vec<Keyed> = Vec::new();
    for (hour, name) in all {
        match keys.last_mut() {
            Some(last) if hour - last.hour < NEAR => last.dials.push(name),
            _ => keys.push(Keyed { hour, dials: vec![name] }),
        }
    }
    keys
}

/// The colour a part has with `dials` as they are at an hour; none for one
/// that is only numbers.
fn colour(dials: &[Dial], part: &str) -> Option<[f32; 4]> {
    let mut colour = None;
    let mut strength = 1.0f32;
    for (dial, field) in of_part(dials, part) {
        match (dial.worth, field) {
            // The horizon's before what else a backdrop has.
            (Worth::Colour(c), "horizon") => colour = Some(c),
            (Worth::Colour(c), "tint" | "colour") => colour = colour.or(Some(c)),
            (Worth::Number { value, .. }, "strength") => strength = value.clamp(0.0, 1.0),
            _ => {}
        }
    }
    let [r, g, b] = colour?.map(|c| c * strength);
    Some(Kept::Light.read([r, g, b, 1.0]).ink())
}

/// The tracks of `sky`: what is behind it all, what is in it with the nearest
/// at the top, and what else has keys.
fn lanes(sky: &Sky) -> Vec<Lane> {
    let hours: Vec<f32> = (0..=PARTS).map(|n| n as f32 * sky_edit::day::HOURS / PARTS as f32).collect();
    let day: Vec<Vec<Dial>> = hours.iter().map(|hour| sky.dials(*hour)).collect();
    let now = &day[0];
    let lane = |part: &str, layer: bool, name: String, icon: Icon, first: Vec<String>| {
        let up = |hour: f32| !layer || sky.seen_at(part, hour).is_none_or(|[_, up, _]| up > -2.0);
        let wash = |(hour, dials): (&f32, &Vec<Dial>)| {
            let [r, g, b, a] = colour(dials, part)?;
            Some((*hour, [r, g, b, if up(*hour) { a } else { a * UNDER }]))
        };
        let washes = hours.iter().zip(&day).filter_map(wash).collect();
        Lane { part: part.to_owned(), layer, name, icon, washes, keys: keys_of(now, part), first }
    };
    let colours = of_part(now, "sky").filter(|(d, _)| matches!(d.worth, Worth::Colour(_))).map(|(d, _)| d.name.clone()).collect();
    let mut all = vec![lane("sky", false, "Horizon".to_owned(), Icon::Colour, colours)];
    for layer in sky.layers.iter().rev() {
        let first = ["tint", "strength"].map(|field| format!("{}.{field}", layer.id)).to_vec();
        all.push(lane(&layer.id, true, pools::words(&layer.id), layers::icon(&layer.kind), first));
    }
    for dial in now.iter().filter(|d| !d.keys.is_empty()) {
        let Some((part, _)) = dial.name.rsplit_once('.') else { continue };
        if all.iter().all(|l| l.part != part) {
            all.push(lane(part, false, pools::words(part), Icon::Sky, Vec::new()));
        }
    }
    all
}

/// The number a key of the strip has: its track's, and its place there.
fn number(track: usize, key: usize) -> u32 {
    (track * 10_000 + key) as u32
}

fn keyed(lanes: &[Lane], id: u32) -> Option<(usize, &Keyed)> {
    let (track, key) = (id as usize / 10_000, id as usize % 10_000);
    Some((track, lanes.get(track)?.keys.get(key)?))
}

/// The tracks as they were made, and the skies they were made of: the one the
/// keys stood in when the drag began, and the one it is by now.
struct Sheet {
    was: Sky,
    now: Sky,
    lanes: Vec<Lane>,
}

#[derive(Default)]
pub(super) struct Day {
    span: Span,
    sheet: Option<Sheet>,
    /// Where the keys in hand are, by their number.
    drag: Option<BTreeMap<u32, f32>>,
    refused: bool,
    /// The keys to pick once the tracks are made again: a part and an hour.
    again: Vec<(String, f32)>,
    /// The layer that was picked when this was last drawn.
    lead: Option<String>,
    /// What the menu is of, and the hour it was asked at.
    menu: (Option<timeline::Item>, f32),
    /// The frame it was last drawn in, and whether it had the keyboard.
    seen: (usize, bool),
}

impl Day {
    fn lately(&self, ui: &Ui) -> bool {
        ui.frame_count() - self.seen.0 <= 1
    }

    /// Whether the arrows, Delete and what else the strip has are its own.
    pub(super) fn focused(&self, ui: &Ui) -> bool {
        self.seen.1 && self.lately(ui)
    }

    /// Whether keys are in hand: the step of Undo they are stays open.
    pub(super) fn drags(&self, ui: &Ui) -> bool {
        self.drag.is_some() && self.lately(ui)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        self.seen = (ui.frame_count(), ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS));
        let [x, y] = ui.cursor_screen_pos();
        let Some(now) = cx.app.level_sky().cloned() else {
            let hint = "Make it yours, over the picture, and any number of it can have a key at an hour";
            feedback::empty(ui, "skybox-day-none", Icon::Clock, "The sky the level was made with has no keys", hint, None, [w, h]);
            return;
        };
        let was = cx.app.sky_before_rework().cloned().unwrap_or_else(|| now.clone());
        self.made(was, now);
        self.follow(cx);
        self.bar(cx, w);
        let hour = cx.app.sky_hour();
        self.span.head = hour;
        let top = ui.cursor_screen_pos()[1];
        let hits = self.strip(ui, [w, (y + h - top).max(1.0)]);
        for hit in hits {
            self.take(cx, hour, hit);
        }
        self.list(cx);
        end_at(ui, [x, y + h]);
    }

    /// The tracks, made again when the sky has changed.
    fn made(&mut self, was: Sky, now: Sky) {
        if self.sheet.as_ref().is_none_or(|s| s.now != now || s.was != was) {
            let mut lanes = lanes(&was);
            if was != now {
                // Its keys as the drag found them, its colours as they are.
                for (lane, now) in lanes.iter_mut().zip(self::lanes(&now)) {
                    lane.washes = now.washes;
                }
            }
            self.sheet = Some(Sheet { was, now, lanes });
        }
        if self.drag.is_none() && !self.again.is_empty() {
            let lanes = self.sheet.as_ref().map_or(&[][..], |s| &s.lanes);
            let mut picked = std::collections::BTreeSet::new();
            for (part, hour) in std::mem::take(&mut self.again) {
                let Some(track) = lanes.iter().position(|l| l.part == part) else { continue };
                if let Some(key) = lanes[track].keys.iter().position(|k| (k.hour - hour).abs() < NEAR) {
                    picked.insert(timeline::Item::Key(number(track, key)));
                }
            }
            self.span.picked = picked;
        }
    }

    fn lanes(&self) -> &[Lane] {
        self.sheet.as_ref().map_or(&[], |s| &s.lanes)
    }

    /// What is picked in the picture is picked here.
    fn follow(&mut self, cx: &Cx<'_, '_>) {
        let lead = cx.app.sky_picked().lead().and_then(Item::layer).map(str::to_owned);
        if lead == self.lead {
            return;
        }
        let track = lead.as_ref().and_then(|id| self.lanes().iter().position(|l| l.layer && l.part == *id));
        match track {
            Some(track) => {
                self.span.pick(timeline::Item::Track(track as u32));
                self.span.show_track(track as u32);
            }
            None => self.span.picked.clear(),
        }
        self.lead = lead;
    }

    fn bar(&mut self, cx: &mut Cx<'_, '_>, w: f32) {
        let ui = cx.ui;
        let runs = cx.app.pairing.environment.playing();
        let hour = cx.app.sky_hour();
        let track = self.track();
        bar::pane_tools(ui, w, size::TOOL, |end| match end {
            End::Left => {
                let (icon, name, does) = if runs {
                    (Icon::Pause, "Hold the day", "Stays at the hour it is")
                } else {
                    (Icon::Play, "Run the day", "The hours go by, in the picture and in a game that runs")
                };
                if Tool::new("skybox-day-run", icon, name, does).key(Bound::Own("Space")).show(ui) {
                    let done = env::set_playing(cx.app, !runs).map(drop);
                    told(cx.app, done);
                }
                bar::next(ui);
                let does = "Keeps what the picked track is at this hour. Go to another hour, change it there, and it goes from one to the other";
                let off = if runs { Some("The day runs. Hold it first") } else { None };
                if Tool::new("skybox-day-key", Icon::Key, "A key at this hour", does).key(Bound::Own("K")).off(off).show(ui) {
                    self.key(cx, track, hour);
                }
                bar::said(ui, &env::clock(hour));
            }
            End::Right => {
                let any = self.span.picked.iter().any(|i| matches!(i, timeline::Item::Key(_)));
                let off = (!any).then_some("Pick a key first");
                if Tool::new("skybox-day-delete", Icon::Delete, "Take the picked keys out", "Without its last key a thing is the same all day").key(Bound::Own("Delete")).off(off).show(ui) {
                    self.delete(cx);
                }
            }
        });
    }

    /// The track that is picked, or the first.
    fn track(&self) -> usize {
        let of = |item: &timeline::Item| match item {
            timeline::Item::Track(track) => Some(*track as usize),
            timeline::Item::Key(key) => keyed(self.lanes(), *key).map(|k| k.0),
            timeline::Item::Clip(_) => None,
        };
        self.span.picked.iter().find_map(of).unwrap_or(0)
    }

    fn strip(&mut self, ui: &Ui, room: [f32; 2]) -> Vec<Hit> {
        let lanes = self.sheet.as_ref().map_or(&[][..], |s| &s.lanes);
        let notes: Vec<String> = lanes
            .iter()
            .map(|l| match l.keys.len() {
                0 => String::new(),
                1 => "1 key".to_owned(),
                n => format!("{n} keys"),
            })
            .collect();
        let held = self.drag.as_ref();
        let tracks: Vec<Track<'_>> = (lanes.iter().zip(&notes).enumerate())
            .map(|(n, (lane, note))| Track {
                id: n as u32,
                icon: Some(lane.icon),
                name: &lane.name,
                does: if lane.keys.is_empty() { "The same all day. Double click its line for a key there" } else { "Its colour over the day. Drag a key to another hour, or double click for another" },
                note,
                keys: (lane.keys.iter().enumerate())
                    .map(|(k, key)| {
                        let id = number(n, k);
                        timeline::Key { id, at: held.and_then(|h| h.get(&id)).copied().unwrap_or(key.hour), value: None }
                    })
                    .collect(),
                washes: lane.washes.clone(),
                ..Track::default()
            })
            .collect();
        Timeline {
            id: "skybox-day",
            length: sky_edit::day::HOURS,
            clock: Clock::Hours,
            step: STEP,
            tracks: &tracks,
            marks: &[],
            range: None,
            snap: true,
            takes: None,
            off: None,
        }
        .show(ui, room, &mut self.span)
    }

    fn go(cx: &mut Cx<'_, '_>, hour: f32) {
        let done = env::set_hour(cx.app, hour.clamp(0.0, LAST)).map(drop);
        told(cx.app, done);
    }

    fn take(&mut self, cx: &mut Cx<'_, '_>, hour: f32, hit: Hit) {
        let ui = cx.ui;
        match hit {
            Hit::Head { at, .. } => {
                // Comma and full stop go as far here as over the picture.
                let by = [(Press::Comma, -super::QUARTER), (Press::Period, super::QUARTER)];
                match by.into_iter().find(|(key, _)| ui.is_key_pressed(*key)) {
                    Some((_, by)) => Self::go(cx, (hour + by).rem_euclid(sky_edit::day::HOURS)),
                    None => Self::go(cx, at),
                }
            }
            Hit::Picked => {
                let picked: Vec<Item> = (self.span.picked.iter())
                    .filter_map(|item| if let timeline::Item::Track(track) = item { self.lanes().get(*track as usize) } else { None })
                    .filter(|lane| lane.layer)
                    .map(|lane| Item::Layer(lane.part.clone()))
                    .collect();
                if !picked.is_empty() {
                    cx.app.sky_pick(picked);
                    self.lead = cx.app.sky_picked().lead().and_then(Item::layer).map(str::to_owned);
                }
            }
            Hit::KeysMoved { keys, done } => self.moved(cx, &keys, done),
            Hit::AddKey { track, at, .. } => self.key(cx, track as usize, at),
            Hit::Delete => self.delete(cx),
            Hit::Play => {
                let on = !cx.app.pairing.environment.playing();
                let done = env::set_playing(cx.app, on).map(drop);
                told(cx.app, done);
            }
            Hit::Menu { on, at } => {
                self.menu = (on, at);
                menu::open_here(ui, MENU);
            }
            _ => {}
        }
    }

    fn moved(&mut self, cx: &mut Cx<'_, '_>, keys: &[timeline::Key], done: bool) {
        let to = |k: &timeline::Key| k.at.clamp(0.0, LAST);
        let mut moves = Vec::new();
        let mut again = Vec::new();
        for key in keys {
            let Some((track, was)) = keyed(self.lanes(), key.id) else { continue };
            moves.push((was.dials.clone(), was.hour, to(key)));
            again.push((self.lanes()[track].part.clone(), to(key)));
        }
        let did = cx.app.sky_move_keys(&moves);
        if did.is_ok() {
            self.drag = Some(keys.iter().map(|k| (k.id, to(k))).collect());
        } else if !self.refused {
            told(cx.app, did);
            self.refused = true;
        }
        if done {
            cx.app.sky_run_over();
            (self.drag, self.refused, self.again) = (None, false, again);
        }
    }

    /// A key at `hour` on what the track is, and the clock there.
    fn key(&mut self, cx: &mut Cx<'_, '_>, track: usize, hour: f32) {
        let Some(lane) = self.lanes().get(track) else { return };
        let hour = hour.clamp(0.0, LAST);
        let dials: Vec<(String, f32)> = lane.dials().into_iter().map(|name| (name, hour)).collect();
        let part = lane.part.clone();
        let done = cx.app.sky_keys_at(&dials, false);
        if done.is_ok() {
            self.again = vec![(part, hour)];
            Self::go(cx, hour);
        }
        told(cx.app, done);
    }

    fn delete(&mut self, cx: &mut Cx<'_, '_>) {
        let lanes = self.lanes();
        let picked = self.span.picked.iter().filter_map(|i| if let timeline::Item::Key(id) = i { keyed(lanes, *id) } else { None });
        let dials: Vec<(String, f32)> = picked.flat_map(|(_, key)| key.dials.iter().map(|name| (name.clone(), key.hour))).collect();
        if dials.is_empty() {
            return;
        }
        let done = cx.app.sky_keys_at(&dials, true);
        told(cx.app, done);
        self.span.picked.clear();
    }

    /// The menu of a track, a key or nothing.
    fn list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(_menu) = menu::here(ui, MENU) else { return };
        let (on, at) = self.menu;
        let key = if let Some(timeline::Item::Key(id)) = on { keyed(self.lanes(), id).map(|k| k.1.hour) } else { None };
        let at = key.unwrap_or(at).clamp(0.0, LAST);
        let words = format!("Go to {}", env::clock(at));
        if MenuRow::new("skybox-day-go", &words).does("The sky as it is at that hour").icon(Icon::Clock).show(ui) {
            Self::go(cx, at);
        }
        if on.is_some() && key.is_none() {
            let words = format!("A key at {}", env::clock(at));
            if MenuRow::new("skybox-day-add", &words).does("Keeps what it is at that hour").icon(Icon::Key).show(ui) {
                self.key(cx, self.track(), at);
            }
        }
        if key.is_some() {
            menu::rule(ui);
            if MenuRow::new("skybox-day-take", "Take the picked keys out").danger().key(Bound::Own("Delete")).show(ui) {
                self.delete(cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_edit::{Clouds, Kind, Layer};

    fn sky() -> Sky {
        let mut sky = Sky { layers: vec![Layer::new("far", Kind::Clouds(Clouds::default())), Layer::new("near", Kind::Clouds(Clouds::default()))], ..Sky::default() };
        for (name, hour) in [("near.tint", 6.0), ("near.strength", 6.01), ("near.tint", 18.0), ("sun.strength", 12.0)] {
            let op = sky.flip_key(name, hour).unwrap();
            sky.apply(&op).unwrap();
        }
        sky
    }

    #[test]
    fn the_nearest_is_under_the_horizon_and_what_else_has_keys_is_last() {
        let lanes = lanes(&sky());
        let parts: Vec<&str> = lanes.iter().map(|l| &*l.part).collect();
        assert_eq!(parts, ["sky", "near", "far", "sun"]);
        assert!(lanes[..3].iter().all(|l| l.washes.len() == PARTS + 1), "each has its colour all day");
        assert_eq!(lanes[2].dials(), ["far.tint", "far.strength"], "a first key is on what is seen of it");
    }

    #[test]
    fn keys_of_a_part_at_one_hour_are_one_on_the_strip() {
        let lanes = lanes(&sky());
        let near = &lanes[1].keys;
        assert_eq!(near.iter().map(|k| k.dials.len()).collect::<Vec<_>>(), [2, 1]);
        let (track, key) = keyed(&lanes, number(1, 1)).unwrap();
        assert_eq!((track, key.hour), (1, 18.0));
        assert!(keyed(&lanes, number(1, 2)).is_none() && keyed(&lanes, number(9, 0)).is_none());
        assert_eq!(lanes[1].dials(), ["near.strength", "near.tint"], "another key is on what has them");
    }
}
