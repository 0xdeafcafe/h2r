//! The Timeline pane (docs/apps/studio/design/effect.md, "Timeline"): the
//! effect's events with what each has under it, and a track of its own for
//! each curve that is looked at. It is the kit's timeline; here is what its
//! tracks are of and what a drag of one does.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::Ui;
use effect_edit::{CurveId, CurveName, Edit, ItemId, Kind, List, Place, Reference, Shape, TICK, Template};
use map::{FourCC, TagId};

use super::film::Film;
use super::plain::icon_of;
use super::value::{self, Dot, Unit};
use super::Open;
use crate::app::effect_edit::{EffectAction, Paste};
use crate::app::fx::way;
use crate::app::{Action, App, Doc};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{Cargo, Carried};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tabs;
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Key, Mark, Span, Timeline, Track, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::screens::parts::{Run, open_tag};
use crate::ui::shell::Cx;

/// A curve's track, to start, among the picked item's.
const TALL: f32 = size::EFFECT_CURVE_TRACK;
/// How tall a curve's track is before it has its numbers.
const NUMBERED: f32 = size::WAVE_TRACK;
const MENU: &str = "##effect-line-menu";
/// The kinds that can be added, in the order they are asked for.
const KINDS: [Kind; 10] = [Kind::Particles, Kind::Light, Kind::Sound, Kind::Decal, Kind::Object, Kind::Damage, Kind::Trail, Kind::Flare, Kind::LightVolume, Kind::Push];

/// What a track or a bar of the timeline is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Event(usize),
    Item(ItemId),
    Curve(CurveId),
    /// The only track of a tag that is not an effect.
    Alone,
    /// One of a particle's own curves.
    Own(usize),
}

const ALONE: u32 = 0xfff0_0000;

/// The number of a part, the same from one frame to the next.
pub(super) fn code(part: Part) -> u32 {
    let item = |id: ItemId| {
        let list = List::ALL.iter().position(|l| *l == id.list).unwrap_or(0) as u32 + 1;
        (id.event as u32 & 0xfff) << 20 | list << 16 | (id.index as u32 & 0xff) << 8
    };
    match part {
        Part::Event(n) => (n as u32 & 0xfff) << 20,
        Part::Item(id) => item(id),
        Part::Curve(CurveId { item: of, emitter, curve }) => {
            let names: &[CurveName] = if emitter.is_some() { &CurveName::EMITTER } else { &CurveName::BEAM };
            let n = names.iter().position(|c| *c == curve).unwrap_or(0) as u32 + 1;
            item(of) | (emitter.unwrap_or(0) as u32 & 0xf) << 4 | n
        }
        Part::Alone => ALONE,
        Part::Own(n) => ALONE | (n as u32 + 1),
    }
}

/// Where an item at `marker` is, beside its name: a way of the game's own,
/// or a marker of the object.
pub(super) fn starts_at(marker: &str) -> String {
    way(marker).map_or_else(
        || format!("at the {}", marker.strip_prefix("primary_").or_else(|| marker.strip_prefix("primary ")).unwrap_or(marker).replace('_', " ")),
        |w| w.words.to_owned(),
    )
}

/// What the number `code` is of.
pub(super) fn part(code: u32) -> Option<Part> {
    if code >= ALONE {
        return Some((code - ALONE).checked_sub(1).map_or(Part::Alone, |n| Part::Own(n as usize)));
    }
    let event = (code >> 20) as usize;
    let Some(list) = (code >> 16 & 0xf).checked_sub(1) else { return Some(Part::Event(event)) };
    let item = ItemId { event, list: *List::ALL.get(list as usize)?, index: (code >> 8 & 0xff) as usize };
    let Some(n) = (code & 0xf).checked_sub(1) else { return Some(Part::Item(item)) };
    let (emitter, names): (_, &[CurveName]) = match item.list {
        List::Particles => (Some((code >> 4 & 0xf) as usize), &CurveName::EMITTER),
        _ => (None, &CurveName::BEAM),
    };
    Some(Part::Curve(CurveId { item, emitter, curve: *names.get(n as usize)? }))
}

/// The kind of item a tag of `class` makes.
pub(super) fn kind_of(class: &str) -> Option<Kind> {
    let group = class.as_bytes().try_into().ok().map(FourCC);
    KINDS.into_iter().find(|k| k.takes().iter().any(|g| g == class)).or_else(|| group.filter(|g| tags::object::is_object_group(*g)).map(|_| Kind::Object))
}

fn colour_of(kind: Kind) -> [f32; 4] {
    match kind {
        Kind::Particles => ink::PARTICLE,
        Kind::Sound => ink::SOUND,
        Kind::Light | Kind::Flare | Kind::LightVolume | Kind::Beam => ink::LIGHT,
        Kind::Decal => ink::PICTURE,
        Kind::Object | Kind::Trail | Kind::Other => ink::THING,
        Kind::Damage | Kind::Push => ink::EVENT,
    }
}

/// A least and a most with their middle at `to`, as far apart as `was`
/// while neither goes under nought.
fn about(was: [f64; 2], to: f64) -> [f64; 2] {
    let to = to.max(0.0);
    let half = ((was[1] - was[0]) * 0.5).clamp(0.0, to);
    [to - half, to + half]
}

/// A curve as its track draws it: the time its line is over, and its value.
struct Lane {
    from: f64,
    over: f64,
    shape: Shape,
    ends: [f64; 2],
}

/// A track before it borrows its words.
#[derive(Default)]
struct Row {
    id: u32,
    depth: u8,
    icon: Option<Icon>,
    name: String,
    does: String,
    note: String,
    folds: Option<bool>,
    high: f32,
    bar: Option<Bar>,
    keys: Vec<Key>,
    lines: Vec<Vec<[f32; 2]>>,
    ends: Option<[String; 2]>,
    muted: Option<bool>,
    wrong: Option<&'static str>,
}

#[derive(Clone, Copy, Default)]
struct Bar {
    from: f32,
    to: f32,
    spread: Option<[f32; 2]>,
    colour: [f32; 4],
    moves: bool,
    trims: [bool; 2],
}

/// What a drag began at.
#[derive(Default)]
enum Held {
    #[default]
    None,
    /// Where the items are while they are carried: they move when let go.
    Moved(Vec<(u32, f32)>),
    /// The lives of a system's particles, and how long they were.
    Life { curves: Vec<(CurveId, Shape)>, after: f64 },
    Keys(BTreeMap<u32, (Shape, [f64; 2])>),
}

/// A curve of a tag that is not an effect, for its track.
pub(super) struct OwnCurve<'a> {
    pub field: &'static str,
    pub label: &'static str,
    pub shape: &'a Shape,
    pub line: &'a effect_edit::Line,
}

pub(super) struct Line {
    pub span: Span,
    /// The events that are folded, and the items whose curves show.
    shut: BTreeSet<u32>,
    open: BTreeSet<u32>,
    curves: bool,
    snap: bool,
    pub muted: BTreeSet<ItemId>,
    high: BTreeMap<u32, f32>,
    /// The keys that have a number: which curve's, and which of its.
    keys: Vec<(u32, u32)>,
    held: Held,
    run: Run,
    menu: (Option<Part>, f32),
    /// The curve copied last.
    clip: Option<Shape>,
    /// An item to find another tag for, for the pane beside.
    pub wants_tag: bool,
    /// The running level is in the picture: its bar steps a tick at a time.
    pub live: bool,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            span: Span::editor_ruler(size::EFFECT_TRACK_NAMES),
            shut: BTreeSet::new(),
            open: BTreeSet::new(),
            curves: false,
            snap: true,
            muted: BTreeSet::new(),
            high: BTreeMap::new(),
            keys: Vec::new(),
            held: Held::None,
            run: Run::default(),
            menu: (None, 0.0),
            clip: None,
            wants_tag: false, live: false,
        }
    }
}

impl Line {
    /// Starts over for another tag.
    pub(super) fn clear(&mut self) {
        *self = Self { curves: self.curves, snap: self.snap, clip: self.clip.take(), ..Self::default() };
    }

    /// Lets go of what the effect has no more.
    pub(super) fn keep(&mut self, open: &Open) {
        let here = |part: Option<Part>| match part {
            Some(Part::Event(n)) => n < open.line.events.len(),
            Some(Part::Item(id)) | Some(Part::Curve(CurveId { item: id, .. })) => open.item(id).is_some(),
            _ => false,
        };
        let keys = &self.keys;
        self.span.picked.retain(|i| match i {
            Item::Track(c) | Item::Clip(c) => here(part(*c)),
            Item::Key(k) => keys.get(*k as usize).is_some_and(|(c, _)| here(part(*c))),
        });
        self.muted.retain(|id| open.item(*id).is_some());
        if open.line.items.is_empty() {
            self.span.fit();
        }
    }

    pub(super) fn open_first(&mut self, open: &Open) {
        if let Some(first) = open.line.items.iter().find(|item| item.kind == Kind::Particles) {
            self.pick(&[first.id]);
            self.open.insert(code(Part::Item(first.id)));
        }
        // Fit the authored events. Long tails remain on their bars and Fit
        // shows their full duration.
        let authored = open.line.events.last().map_or(0.0, |event| event.end as f32).max(1.0);
        if open.length() > authored * 1.02 {
            self.span.look(Some([0.0, authored * 1.02]));
        }
    }

    /// Picks `items` alone, and brings the first into sight.
    pub(super) fn pick(&mut self, items: &[ItemId]) {
        self.span.picked = items.iter().map(|id| Item::Clip(code(Part::Item(*id)))).collect();
        if let Some(first) = items.first() {
            self.shut.remove(&code(Part::Event(first.event)));
            self.span.show_track(code(Part::Item(*first)));
        }
    }

    fn parts(&self) -> Vec<Part> {
        let mut out: Vec<Part> = Vec::new();
        for item in &self.span.picked {
            let code = match item {
                Item::Track(c) | Item::Clip(c) => Some(*c),
                Item::Key(k) => self.keys.get(*k as usize).map(|(c, _)| *c),
            };
            if let Some(part) = code.and_then(part)
                && !out.contains(&part)
            {
                out.push(part);
            }
        }
        out
    }

    /// The items that are picked, or whose curves are.
    pub(super) fn items(&self) -> Vec<ItemId> {
        let mut out: Vec<ItemId> = Vec::new();
        for part in self.parts() {
            if let Part::Item(id) | Part::Curve(CurveId { item: id, .. }) = part
                && !out.contains(&id)
            {
                out.push(id);
            }
        }
        out
    }

    pub(super) fn event(&self) -> Option<usize> {
        self.parts().into_iter().find_map(|p| if let Part::Event(n) = p { Some(n) } else { None })
    }

    fn key_id(&mut self, curve: u32, dot: u32) -> u32 {
        let n = self.keys.iter().position(|k| *k == (curve, dot)).unwrap_or_else(|| {
            self.keys.push((curve, dot));
            self.keys.len() - 1
        });
        n as u32
    }

    // ------------------------------------------------------------ the tracks

    /// The track of one curve, over `from` for `over` seconds.
    fn lane(&mut self, part: Part, depth: u8, label: &str, (shape, line, unit): (&Shape, &effect_edit::Line, Unit), [from, over]: [f64; 2], lanes: &mut BTreeMap<u32, Lane>) -> Row {
        let id = code(part);
        let held = if let Held::Keys(of) = &self.held { of.get(&id).cloned() } else { None };
        let drawn = value::drawn(shape, line, unit, held.as_ref().map(|(_, ends)| *ends));
        let high = self.high.get(&id).copied().unwrap_or(if self.curves { TALL } else { size::TRACK });
        let time = |u: f32| (from + f64::from(u) * over) as f32;
        let mut dots = value::dots(shape, drawn.ends);
        // The keys of a drag keep the numbers they had when it began.
        if let Some((base, ends)) = &held {
            let was = value::dots(base, *ends);
            if was.len() != dots.len() {
                dots = was;
            }
        }
        let keys = dots.iter().map(|d| Key { id: self.key_id(id, d.id), at: time(d.at as f32), value: d.height }).collect();
        let lines = drawn.lines.iter().map(|l| l.iter().map(|[u, v]| [time(*u), *v]).collect()).collect();
        let ends = (high >= NUMBERED && !matches!(shape, Shape::Colour { .. })).then(|| [unit.say(drawn.ends[1]), unit.say(drawn.ends[0])]);
        lanes.insert(id, Lane { from, over, shape: shape.clone(), ends: drawn.ends });
        Row { id, depth, icon: Some(Icon::Curve), name: label.to_owned(), does: "Drag a key, or double click to add one".to_owned(), note: drawn.shown, high, keys, lines, ends, ..Row::default() }
    }

    /// The curves of an item, those that move or all of them.
    fn curve_rows(&mut self, open: &Open, item: &effect_edit::Item, all: bool, lanes: &mut BTreeMap<u32, Lane>) -> Vec<Row> {
        let mut rows = Vec::new();
        let count = if item.id.list == List::Particles { item.emitters.min(16) } else { 1 };
        for n in 0..count {
            let Some(source) = open.source(item.id, n) else { continue };
            for (curve, line) in source.view.curves.iter().zip(&source.lines) {
                if !all && curve.id.curve != CurveName::Size && !curve.shape.is_moving() {
                    continue;
                }
                let length = item.length.unwrap_or(0.0);
                let over = match curve.drive.map(|d| d.input) {
                    Some(0) => item.after,
                    Some(1 | 4) => length,
                    _ => length + item.after,
                };
                let (words, unit) = curve_words(curve.id.curve);
                let words = if curve.id.curve == CurveName::Size { "How big" } else { words };
                let name = if count > 1 { format!("{words}, {}", n + 1) } else { words.to_owned() };
                rows.push(self.lane(Part::Curve(curve.id), 2, &name, (&curve.shape, line, unit), [item.start, over.max(TICK)], lanes));
            }
        }
        rows
    }

    fn rows(&mut self, open: &Open, lanes: &mut BTreeMap<u32, Lane>) -> Vec<Row> {
        if self.curves {
            let mut rows = Vec::new();
            for item in self.items().into_iter().filter_map(|id| open.item(id)) {
                rows.push(self.item_row(open, item, None));
                rows.extend(self.curve_rows(open, item, true, lanes));
            }
            return rows;
        }
        let mut rows = Vec::new();
        let mut end = 0.0;
        for (n, event) in open.line.events.iter().enumerate() {
            let id = code(Part::Event(n));
            let shown = !self.shut.contains(&id);
            let start = event.start as f32;
            let name = if event.start < TICK * 0.5 { "At once".to_owned() } else { format!("After {:.2} s", event.start) };
            let spread = (event.wait[1] - event.wait[0] > 1e-4).then(|| event.wait.map(|w| (end + w) as f32));
            let bar = Bar { from: start, to: event.end as f32, spread, colour: ink::EVENT, moves: open.off.is_none(), trims: [false, open.off.is_none()] };
            let does = match event.items {
                0 => "Nothing plays with it".to_owned(),
                1 => "One thing plays with it".to_owned(),
                many => format!("{many} things play with it"),
            };
            rows.push(Row { id, icon: Some(Icon::Event), name, does, note: format!("{:.2} s", event.end - event.start), folds: Some(shown), bar: Some(bar), ..Row::default() });
            end = event.end;
            if !shown {
                continue;
            }
            for item in open.line.items.iter().filter(|i| i.id.event == n) {
                let has = matches!(item.kind, Kind::Particles | Kind::Beam);
                let shown = self.open.contains(&code(Part::Item(item.id)));
                rows.push(self.item_row(open, item, has.then_some(shown)));
                if has && shown {
                    let curves = self.curve_rows(open, item, false, lanes);
                    if curves.is_empty() {
                        rows.push(Row { id: code(Part::Item(item.id)) | 0xf, depth: 2, name: "None of its values move".to_owned(), ..Row::default() });
                    }
                    rows.extend(curves);
                }
            }
        }
        rows
    }

    fn item_row(&self, open: &Open, item: &effect_edit::Item, folds: Option<bool>) -> Row {
        let id = code(Part::Item(item.id));
        let length = item.length.unwrap_or(0.0);
        let mut from = item.start as f32;
        if let Held::Moved(to) = &self.held
            && let Some((_, at)) = to.iter().find(|(c, _)| *c == id)
        {
            from = *at;
        }
        let trims = item.id.list != List::Parts && open.off.is_none();
        let bar = Bar { from, to: from + (length + item.after).max(TICK) as f32, spread: None, colour: colour_of(item.kind), moves: open.off.is_none(), trims: [false, trims] };
        let note = match item.kind {
            Kind::Particles => item.marker.as_deref().map_or_else(String::new, starts_at),
            Kind::Sound => "whole".to_owned(),
            _ => "In the game only".to_owned(),
        };
        let wrong = open.wrong.get(&item.id);
        let does = match (wrong, item.kind, &item.reference) {
            (Some(why), ..) => why.clone(),
            (_, Kind::Sound, _) => "How long it lasts is the sound's own. Double click opens it".to_owned(),
            (_, _, Some(tag)) => format!("{}. Double click opens it", tag.path),
            _ => item.kind.label().to_owned(),
        };
        Row {
            id,
            depth: 1,
            icon: Some(icon_of(item.kind)),
            name: item.name.clone(),
            does,
            note,
            folds,
            bar: Some(bar),
            muted: (item.kind == Kind::Particles).then(|| self.muted.contains(&item.id)),
            wrong: wrong.map(|_| "Pick another"),
            ..Row::default()
        }
    }

    // -------------------------------------------------------------- the pane

    /// The pane for an effect.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, open: &Open, film: &mut Film) {
        let empty = open.line.items.is_empty();
        let length = open.length();
        self.run.settle(cx.ui);
        self.tools(cx, film, length, empty.then_some("There is nothing in it yet"), Some(open));
        let mut lanes = BTreeMap::new();
        let rows = self.rows(open, &mut lanes);
        let loops = open.line.events.get(open.line.loops_to).filter(|_| open.line.loops && open.line.loops_to > 0);
        let marks: Vec<Mark<'_>> = loops.map(|e| Mark { at: e.start as f32, name: "Repeats from here" }).into_iter().collect();
        for hit in self.show(cx, &rows, &marks, length, film, true) {
            self.answer(cx, open, film, &lanes, hit);
        }
        self.menu(cx, open, film);
    }

    /// The pane for a tag that is not an effect: one track, with its curves.
    pub(super) fn alone(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, (name, kind): (&str, Kind), curves: &[OwnCurve<'_>], length: f32, film: &mut Film) {
        self.run.settle(cx.ui);
        self.tools(cx, film, length, None, None);
        let mut lanes = BTreeMap::new();
        let shown = !self.shut.contains(&ALONE);
        let bar = Bar { from: 0.0, to: length, colour: colour_of(kind), ..Bar::default() };
        let folds = (!curves.is_empty()).then_some(shown);
        let note = if curves.is_empty() { format!("{length:.2} s") } else { "one life".to_owned() };
        let mut rows = vec![Row { id: ALONE, icon: Some(icon_of(kind)), name: name.to_owned(), note, folds, bar: Some(bar), ..Row::default() }];
        for (n, own) in curves.iter().enumerate().filter(|_| shown) {
            rows.push(self.lane(Part::Own(n), 1, own.label, (own.shape, own.line, own_unit(own.field)), [0.0, f64::from(length)], &mut lanes));
        }
        let off = cx.app.shown_tags().refusal(tag);
        for hit in self.show(cx, &rows, &[], length, film, false) {
            let put = |n: usize, shape: Shape, run| curves.get(n).map(|c| Action::Effect(EffectAction::Curve { tag, field: c.field, shape, run }));
            match hit {
                Hit::Folded(_) => toggle(&mut self.shut, ALONE),
                Hit::High { track, high } => {
                    self.high.insert(track, high);
                }
                Hit::Head { at, .. } => film.go(at),
                Hit::Play => film.play(length),
                Hit::KeysMoved { keys, done } if off.is_none() => {
                    let run = self.run.dragged(done);
                    let to = self.keys_to(&lanes, &keys, done);
                    cx.actions.extend(to.into_iter().take(1).filter_map(|(part, shape)| if let Part::Own(n) = part { put(n, shape, run) } else { None }));
                }
                Hit::AddKey { track, at, value } if off.is_none() => {
                    if let (Some(Part::Own(n)), Some(lane)) = (part(track), lanes.get(&track)) {
                        cx.actions.extend(put(n, lane.added(at, value), None));
                    }
                }
                Hit::Delete if off.is_none() => {
                    let to = self.keys_out(&lanes);
                    cx.actions.extend(to.into_iter().take(1).filter_map(|(part, shape)| if let Part::Own(n) = part { put(n, shape, None) } else { None }));
                }
                _ => {}
            }
        }
    }

    /// The timeline of `rows` in the room there is.
    fn show(&mut self, cx: &mut Cx<'_, '_>, rows: &[Row], marks: &[Mark<'_>], length: f32, film: &Film, drops: bool) -> Vec<Hit> {
        let ui = cx.ui;
        let tracks: Vec<Track<'_>> = rows.iter().map(track).collect();
        if !self.span.scrubbing() {
            self.span.head = film.time;
        }
        let takes = |what: &Carried| match &what.what {
            Cargo::Tag { class, .. } => Some(kind_of(class).map(|k| format!("Add {} here", k.label().to_lowercase())).ok_or_else(|| "An effect has nothing like it".to_owned())),
            _ => None,
        };
        Timeline {
            id: "effect-line",
            length,
            clock: Clock::Seconds,
            step: if drops { TICK as f32 } else { 0.0 },
            tracks: &tracks,
            marks,
            range: None,
            snap: self.snap,
            takes: if drops { Some(&takes) } else { None },
            off: None,
        }
        .show(ui, ui.content_region_avail().map(|v| v.max(1.0)), &mut self.span)
    }

    /// The row of tools over the tracks.
    fn tools(&mut self, cx: &mut Cx<'_, '_>, film: &mut Film, length: f32, off: Option<&str>, open: Option<&Open>) {
        const VIEWS: [(&str, &str); 2] = [("Clips", "Everything in the effect, over time"), ("Curves", "The curves of what is picked, together")];
        let ui = cx.ui;
        bar::pane_bar(ui, "effect-line-more", ui.content_region_avail()[0], size::TOOL, |end, _| match end {
            bar::End::Left => {
                film.transport(ui, "effect-line", length, off);
                bar::gap(ui);
                let lanes = self.parts().into_iter().filter(|p| matches!(p, Part::Curve(_) | Part::Own(_))).collect::<Vec<_>>();
                let why = off.or(open.and_then(|o| o.off)).or(lanes.is_empty().then_some("Pick a curve first"));
                if Tool::new("effect-key", Icon::Key, "Add a key", "Puts a key on the curve that is picked, where the clock is").key(Bound::Own("K")).off(why).show(ui)
                    && let (Some(of), Some(part)) = (open, lanes.first())
                {
                    self.add_key(cx, of, *part, film.time);
                }
                bar::next(ui);
                if Tool::new("effect-snap", Icon::Snap, "Snap", "What you drag catches on the ends of the others and on the clock").switch(self.snap).show(ui) {
                    self.snap = !self.snap;
                }
                if let Some(open) = open {
                    bar::next(ui);
                    if Tool::new("effect-event", Icon::Split, "Start another event here", "What you add to it plays from where the clock is").off(open.off).show(ui) {
                        cx.actions.push(edit(open.tag, event_at(open, f64::from(film.time)), None));
                    }
                    bar::gap(ui);
                    if let Some(n) = tabs::switch(ui, "effect-line-view", &VIEWS, usize::from(self.curves)) {
                        self.curves = n == 1;
                    }
                }
                if self.live {
                    bar::gap(ui);
                    bar::word(ui, "One tick at a time");
                    if Tool::new("effect-tick-back", Icon::Back, "A tick back", "Puts the clock one tick of the game before this").off(off).show(ui) {
                        film.tick(-1.0, length);
                    }
                    bar::next(ui);
                    if Tool::new("effect-tick-on", Icon::Forward, "A tick on", "Puts the clock one tick of the game after this").off(off).show(ui) {
                        film.tick(1.0, length);
                    }
                }
            }
            bar::End::Right => {
                if Tool::new("effect-line-fit", Icon::Fit, "Fit", "Shows all of the time there is").key(Bound::Own("F")).show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    self.span.fit();
                }
            }
        });
    }

    /// Adds a key to a curve of the effect at `at` on the clock.
    fn add_key(&self, cx: &mut Cx<'_, '_>, open: &Open, of: Part, at: f32) {
        let Part::Curve(id) = of else { return };
        let mut lanes = BTreeMap::new();
        let mut rows = Self { curves: true, ..Self::default() };
        if let Some(item) = open.item(id.item) {
            rows.curve_rows(open, item, true, &mut lanes);
        }
        if let Some(lane) = lanes.get(&code(of)) {
            cx.actions.push(edit(open.tag, Edit::Curve { at: id, shape: lane.added(at, None) }, None));
        }
    }

    // ----------------------------------------------------------- the answers

    /// The curves that `keys` moved, whole.
    fn keys_to(&mut self, lanes: &BTreeMap<u32, Lane>, keys: &[Key], done: bool) -> Vec<(Part, Shape)> {
        if !matches!(self.held, Held::Keys(_)) {
            self.held = Held::Keys(BTreeMap::new());
        }
        let mut moved: BTreeMap<u32, Vec<Dot>> = BTreeMap::new();
        for key in keys {
            let Some((curve, dot)) = self.keys.get(key.id as usize).copied() else { continue };
            if let Some(lane) = lanes.get(&curve) {
                moved.entry(curve).or_default().push(Dot { id: dot, at: lane.along(key.at), height: key.value });
            }
        }
        let mut out = Vec::new();
        if let Held::Keys(held) = &mut self.held {
            for (curve, to) in moved {
                let (Some(part), Some(lane)) = (part(curve), lanes.get(&curve)) else { continue };
                let (base, ends) = held.entry(curve).or_insert_with(|| (lane.shape.clone(), lane.ends));
                out.push((part, value::moved(base, *ends, &to)));
            }
        }
        if done {
            self.held = Held::None;
        }
        out
    }

    /// The curves without the keys that are picked, whole.
    fn keys_out(&mut self, lanes: &BTreeMap<u32, Lane>) -> Vec<(Part, Shape)> {
        let mut out: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for item in &self.span.picked {
            if let Item::Key(k) = item
                && let Some((curve, dot)) = self.keys.get(*k as usize)
            {
                out.entry(*curve).or_default().push(*dot);
            }
        }
        if !out.is_empty() {
            self.span.picked.retain(|i| !matches!(i, Item::Key(_)));
        }
        out.into_iter().filter_map(|(curve, dots)| Some((part(curve)?, value::removed(&lanes.get(&curve)?.shape, &dots)))).collect()
    }

    fn answer(&mut self, cx: &mut Cx<'_, '_>, open: &Open, film: &mut Film, lanes: &BTreeMap<u32, Lane>, hit: Hit) {
        let tag = open.tag;
        let curves = |to: Vec<(Part, Shape)>, run| {
            let edits: Vec<Edit> = to.into_iter().filter_map(|(part, shape)| if let Part::Curve(at) = part { Some(Edit::Curve { at, shape }) } else { None }).collect();
            (!edits.is_empty()).then(|| Action::Effect(EffectAction::Edit { tag, edits, run }))
        };
        match hit {
            Hit::Head { at, .. } => film.go(at),
            Hit::Play => film.play(open.length()),
            Hit::Folded(id) => match part(id) {
                Some(Part::Event(_)) => toggle(&mut self.shut, id),
                _ => toggle(&mut self.open, id),
            },
            Hit::High { track, high } => {
                self.high.insert(track, high);
            }
            Hit::Muted(id) => {
                if let Some(Part::Item(id)) = part(id)
                    && !self.muted.remove(&id)
                {
                    self.muted.insert(id);
                }
            }
            Hit::Open(Item::Track(id) | Item::Clip(id)) => self.opened(cx, open, part(id)),
            Hit::Menu { on, at, anchor } => {
                let on = on.and_then(|i| match i {
                    Item::Track(c) | Item::Clip(c) => part(c),
                    Item::Key(k) => self.keys.get(k as usize).and_then(|(c, _)| part(*c)),
                });
                self.menu = (on, at);
                menu::open_at(cx.ui, MENU, anchor);
            }
            _ if open.off.is_some() => {}
            Hit::Moved { clips, done } => self.moved(cx, open, clips, done),
            Hit::Trimmed { clip, from, to, done } => self.trimmed(cx, open, part(clip), f64::from(to - from), done),
            Hit::Spread { clip, spread, done } => {
                if let Some(Part::Event(event)) = part(clip) {
                    let before = open.ends_before(event);
                    let wait = spread.map(|s| (f64::from(s) - before).max(0.0));
                    let run = self.run.dragged(done);
                    cx.actions.push(edit(tag, Edit::Event { event, wait: Some(wait), length: None, chance: None, hold: true }, run));
                }
            }
            Hit::KeysMoved { keys, done } => {
                let run = self.run.dragged(done);
                let to = self.keys_to(lanes, &keys, done);
                cx.actions.extend(curves(to, run));
            }
            Hit::AddKey { track, at, value } => {
                if let (Some(part), Some(lane)) = (part(track), lanes.get(&track)) {
                    cx.actions.extend(curves(vec![(part, lane.added(at, value))], None));
                }
            }
            Hit::Delete => {
                let keys = self.keys_out(lanes);
                if keys.is_empty() { self.delete(cx, open) } else { cx.actions.extend(curves(keys, None)) }
            }
            Hit::Duplicate => self.duplicate(cx, open),
            Hit::Dropped { what, at, .. } => {
                if let Cargo::Tag { path, class } = what.what
                    && let Some(kind) = kind_of(&class)
                {
                    let reference = Some(Reference { group: class, path });
                    cx.actions.push(edit(tag, Edit::Add { kind, reference, marker: None, at: Place::Time(f64::from(at)) }, None));
                }
            }
            _ => {}
        }
    }

    /// Bars are carried: an event goes with the drag, an item when it is let
    /// go, as it may go into another event.
    fn moved(&mut self, cx: &mut Cx<'_, '_>, open: &Open, clips: Vec<(u32, f32)>, done: bool) {
        let items: Vec<(ItemId, f32)> = clips.iter().filter_map(|(c, at)| if let Some(Part::Item(id)) = part(*c) { Some((id, *at)) } else { None }).collect();
        if items.is_empty() {
            if let Some((event, at)) = clips.iter().find_map(|(c, at)| if let Some(Part::Event(n)) = part(*c) { Some((n, *at)) } else { None })
                && let Some(now) = open.line.events.get(event)
            {
                let wait = about(now.wait, f64::from(at) - open.ends_before(event));
                let run = self.run.dragged(done);
                cx.actions.push(edit(open.tag, Edit::Event { event, wait: Some(wait), length: None, chance: None, hold: true }, run));
            }
            return;
        }
        if !done {
            self.held = Held::Moved(clips);
            return;
        }
        self.held = Held::None;
        let to = items.iter().map(|(_, at)| *at).fold(f32::MAX, f32::min);
        let items: Vec<ItemId> = items.into_iter().map(|(id, _)| id).collect();
        cx.actions.push(edit(open.tag, Edit::Move { items, to: Place::Time(f64::from(to)) }, None));
    }

    /// A bar ends at another time, `long` after it starts: its event lasts
    /// longer, or its particles live longer where that is most of the bar.
    fn trimmed(&mut self, cx: &mut Cx<'_, '_>, open: &Open, of: Option<Part>, long: f64, done: bool) {
        let run = self.run.dragged(done);
        let length = |event: usize, long: f64| {
            let now = open.line.events.get(event)?;
            Some(edit(open.tag, Edit::Event { event, wait: None, length: Some(about(now.length, long.max(TICK))), chance: None, hold: true }, run))
        };
        match of {
            Some(Part::Event(n)) => cx.actions.extend(length(n, long)),
            Some(Part::Item(id)) => {
                let Some(item) = open.item(id) else { return };
                let event = item.length.unwrap_or(0.0);
                if !matches!(self.held, Held::Life { .. }) && item.after > event {
                    let lives = (0..item.emitters).filter_map(|n| {
                        let source = open.source(id, n)?;
                        let life = source.view.curves.iter().find(|c| c.id.curve == CurveName::Lifespan)?;
                        Some((life.id, life.shape.clone()))
                    });
                    self.held = Held::Life { curves: lives.collect(), after: item.after };
                }
                match &self.held {
                    Held::Life { curves, after } => {
                        let by = (long - event).max(TICK) / after.max(1e-6);
                        let edits = curves.iter().map(|(at, shape)| Edit::Curve { at: *at, shape: value::scaled(shape, by) }).collect();
                        cx.actions.push(Action::Effect(EffectAction::Edit { tag: open.tag, edits, run }));
                    }
                    _ => cx.actions.extend(length(id.event, long - item.after)),
                }
                if done {
                    self.held = Held::None;
                }
            }
            _ => {}
        }
    }

    /// Opens what an item is of; one with no tag asks for one.
    fn opened(&mut self, cx: &mut Cx<'_, '_>, open: &Open, of: Option<Part>) {
        let Some(Part::Item(id)) = of else { return };
        match open.item(id).and_then(|i| i.reference.as_ref()).filter(|_| !open.wrong.contains_key(&id)) {
            Some(tag) => {
                if let Ok(group) = <[u8; 4]>::try_from(tag.group.as_bytes()) {
                    open_tag(cx.app, FourCC(group), &tag.path, cx.actions);
                }
            }
            None => self.wants_tag = true,
        }
    }

    fn delete(&mut self, cx: &mut Cx<'_, '_>, open: &Open) {
        let items = self.items();
        if !items.is_empty() {
            cx.actions.push(edit(open.tag, Edit::Remove { items }, None));
        } else if let Some(event) = self.event() {
            cx.actions.push(edit(open.tag, Edit::RemoveEvent { event, hold: true }, None));
        } else {
            return;
        }
        self.span.picked.clear();
    }

    fn duplicate(&self, cx: &mut Cx<'_, '_>, open: &Open) {
        let items = self.items();
        if !items.is_empty() {
            cx.actions.push(Action::Effect(EffectAction::Duplicate { tag: open.tag, items }));
        }
    }

    /// What is done to a thing of the timeline, or at a time of it.
    fn menu(&mut self, cx: &mut Cx<'_, '_>, open: &Open, film: &Film) {
        let ui = cx.ui;
        let Some(_list) = menu::popup(ui, MENU) else { return };
        let (on, at) = self.menu;
        let tag = open.tag;
        let send = |cx: &mut Cx<'_, '_>, what| cx.actions.push(Action::Effect(what));
        let items = self.items();
        if let Some(Part::Item(id) | Part::Curve(CurveId { item: id, .. })) = on
            && let Some(item) = open.item(id)
        {
            if MenuRow::new("line-open", "Open").does("Opens its tag in a tab").off(item.reference.is_none().then_some("It has no tag")).show(ui) {
                self.opened(cx, open, Some(Part::Item(id)));
            }
            if MenuRow::new("line-pick", "Pick another").does("Finds another tag for it").off(open.off).show(ui) {
                self.wants_tag = true;
            }
            menu::rule(ui);
            if MenuRow::new("line-twice", "Duplicate").icon(Icon::Duplicate).key(Bound::Own("Cmd+D")).off(open.off).show(ui) {
                self.duplicate(cx, open);
            }
            if MenuRow::new("line-copy", "Copy").icon(Icon::Copy).key(Bound::Own("Cmd+C")).show(ui) {
                send(cx, EffectAction::Copy { tag, items: items.clone() });
            }
            if MenuRow::new("line-delete", "Delete").icon(Icon::Delete).key(Bound::Own("Delete")).off(open.off).danger().show(ui) {
                self.delete(cx, open);
            }
            menu::rule(ui);
            let seen = (item.kind != Kind::Particles).then_some("The picture has particles only");
            if MenuRow::new("line-mute", "Mute").does("Leaves it out while you look, and changes nothing").check(self.muted.contains(&id)).off(seen).show(ui) && !self.muted.remove(&id) {
                self.muted.insert(id);
            }
            if MenuRow::new("line-only", "Play only this").does("Mutes every other").off(seen).show(ui) {
                self.muted = open.line.items.iter().filter(|i| i.kind == Kind::Particles && i.id != id).map(|i| i.id).collect();
            }
            if MenuRow::new("line-all", "Play them all").off(self.muted.is_empty().then_some("Nothing is muted")).show(ui) {
                self.muted.clear();
            }
            let why = in_game(cx.app, film.from).err();
            if MenuRow::new("line-game", "Play it there").does("Shows what it is fired from in the game, which fires it").off(why.as_deref()).show(ui)
                && let Some(from) = film.from
            {
                show_there(cx, from);
            }
            if let Some(Part::Curve(of)) = on {
                menu::rule(ui);
                let now = open.source(of.item, of.emitter.unwrap_or(0)).and_then(|s| s.view.curves.iter().find(|c| c.id == of).map(|c| c.shape.clone()));
                if MenuRow::new("line-curve-copy", "Copy the curve").show(ui) {
                    self.clip.clone_from(&now);
                }
                let why = match (&self.clip, &now) {
                    (None, _) => Some("Copy a curve first"),
                    (Some(clip), Some(now)) if !value::alike(clip, now) => Some("A colour and a number do not take each other's place"),
                    _ => open.off,
                };
                if MenuRow::new("line-curve-paste", "Paste the curve").off(why).show(ui)
                    && let Some(shape) = self.clip.clone()
                {
                    cx.actions.push(edit(tag, Edit::Curve { at: of, shape }, None));
                }
            }
            return;
        }
        if let Some(Part::Event(event)) = on {
            let on = open.line.loops && open.line.loops_to == event;
            if MenuRow::new("line-loop", "Repeat from here").does("Where it goes back to when what plays it loops it").check(on).off(open.off).show(ui) {
                cx.actions.push(edit(tag, if on { Edit::PlayOnce } else { Edit::LoopTo { event } }, None));
            }
            let last = (open.line.events.len() < 2).then_some("An effect has at least one");
            if MenuRow::new("line-event-delete", "Delete").does("Takes it out with all that plays with it").icon(Icon::Delete).off(open.off.or(last)).danger().show(ui) {
                self.delete(cx, open);
            }
            menu::rule(ui);
        }
        let place = Place::Time(f64::from(at));
        let copied = cx.app.effect_clip.is_none().then_some("Copy something of an effect first");
        if MenuRow::new("line-paste", "Paste").icon(Icon::Paste).key(Bound::Own("Cmd+V")).off(open.off.or(copied)).show(ui) {
            send(cx, EffectAction::Paste { tag, what: Paste::Copied, at: place });
        }
        menu::rule(ui);
        adds(cx, open, place);
    }

    /// The keys for what was copied, while the pane has the keyboard.
    pub(super) fn keys(&mut self, cx: &mut Cx<'_, '_>, open: &Open, at: f32) {
        use dear_imgui_rs::Key;
        let ui = cx.ui;
        let command = ui.io().key_super() || ui.io().key_ctrl();
        if !cx.focused || !command || ui.io().want_text_input() {
            return;
        }
        if ui.is_key_pressed(Key::C) && !self.items().is_empty() {
            cx.actions.push(Action::Effect(EffectAction::Copy { tag: open.tag, items: self.items() }));
        }
        if ui.is_key_pressed(Key::V) && open.off.is_none() && cx.app.effect_clip.is_some() {
            cx.actions.push(Action::Effect(EffectAction::Paste { tag: open.tag, what: Paste::Copied, at: Place::Time(f64::from(at)) }));
        }
    }
}

impl Lane {
    /// How far along the curve a time of the clock is.
    fn along(&self, at: f32) -> f64 {
        ((f64::from(at) - self.from) / self.over.max(1e-6)).clamp(0.0, 1.0)
    }

    fn added(&self, at: f32, up: Option<f32>) -> Shape {
        value::added(&self.shape, self.ends, self.along(at), up)
    }
}

/// The rows that add something at `at`: a kind of thing, or a start.
pub(super) fn adds(cx: &mut Cx<'_, '_>, open: &Open, at: Place) {
    let ui: &Ui = cx.ui;
    menu::group(ui, "Add");
    for (n, kind) in KINDS.into_iter().enumerate() {
        if MenuRow::new(&format!("add-{n}"), kind.label()).icon(icon_of(kind)).off(open.off).show(ui) {
            cx.actions.push(edit(open.tag, Edit::Add { kind, reference: None, marker: None, at }, None));
        }
    }
    menu::group(ui, "Add all of");
    for template in Template::ALL.into_iter().filter(|t| *t != Template::Blank) {
        if MenuRow::new(&format!("add-{}", template.label()), template.label()).does("Several things that go together, to change").icon(Icon::Effect).off(open.off).show(ui) {
            cx.actions.push(Action::Effect(EffectAction::Paste { tag: open.tag, what: Paste::Template(template), at }));
        }
    }
}

/// Whether the object an effect is fired from can be shown in the game.
#[cfg(feature = "native")]
pub(super) fn in_game(app: &App, from: Option<TagId>) -> Result<(), String> {
    let from = from.ok_or("Pick what it is fired from first")?;
    let tag = app.shown_tags().tag(from).ok_or("The level has no such object")?;
    crate::app::preview_switch::plan_for_tag(tag.group, &tag.name).map(drop)
}

/// A page has no game to show it in.
#[cfg(not(feature = "native"))]
pub(super) fn in_game(_: &App, _: Option<TagId>) -> Result<(), String> {
    Err("Not in the browser: a page can't reach a running game".to_owned())
}

/// Shows `from` in the game.
#[cfg(feature = "native")]
fn show_there(cx: &mut Cx<'_, '_>, from: TagId) {
    cx.actions.push(Action::PreviewInGame(Some(Doc::Tag(from))));
}

#[cfg(not(feature = "native"))]
fn show_there(_: &mut Cx<'_, '_>, _: TagId) {}

pub(super) fn edit(tag: TagId, edit: Edit, run: Option<u64>) -> Action {
    Action::Effect(EffectAction::Edit { tag, edits: vec![edit], run })
}

/// An event with nothing in it that starts at `at`.
fn event_at(open: &Open, at: f64) -> Edit {
    let events = &open.line.events;
    let before = events.iter().position(|e| e.start > at).unwrap_or(events.len());
    Edit::AddEvent { before, wait: (at - open.ends_before(before)).max(0.0), length: TICK }
}

fn toggle(set: &mut BTreeSet<u32>, id: u32) {
    if !set.remove(&id) {
        set.insert(id);
    }
}

fn track(row: &Row) -> Track<'_> {
    let clip = row.bar.map(|b| Clip { id: row.id, from: b.from, to: b.to, spread: b.spread, name: &row.name, does: &row.does, colour: b.colour, moves: b.moves, trims: b.trims, ..Clip::default() });
    Track {
        id: row.id,
        depth: row.depth,
        icon: row.icon,
        name: &row.name,
        does: &row.does,
        note: &row.note,
        folds: row.folds,
        high: row.high,
        clips: clip.into_iter().collect(),
        keys: row.keys.clone(),
        lines: row.lines.clone(),
        ends: row.ends.as_ref().map(|[top, foot]| [top.as_str(), foot.as_str()]),
        muted: row.muted,
        wrong: row.wrong,
        ..Track::default()
    }
}

/// What a curve is called, and what its numbers are in.
pub(super) fn curve_words(curve: CurveName) -> (&'static str, Unit) {
    match curve {
        CurveName::SpawnRate => ("How many", Unit::NONE),
        CurveName::Lifespan => ("Lives for", Unit::SECONDS),
        CurveName::Speed => ("Speed", Unit::UNITS_A_SECOND),
        CurveName::Spin => ("Turn", Unit::TURN),
        CurveName::Size => ("Size", Unit::NONE),
        CurveName::Tint | CurveName::BeamColour => ("Colour", Unit::NONE),
        CurveName::Alpha | CurveName::BeamAlpha => ("Opacity", Unit::PERCENT),
        CurveName::ShapeSize => ("Shape size", Unit::NONE),
        CurveName::Spread => ("Spread", Unit::DEGREES),
        CurveName::BeamWidth => ("Width", Unit::NONE),
        CurveName::BeamLength => ("Length", Unit::NONE),
        CurveName::BeamYaw => ("Turned", Unit::NONE),
        CurveName::BeamPitch => ("Tilted", Unit::NONE),
    }
}

/// What the numbers of a particle's own curve are in.
pub(super) fn own_unit(field: &str) -> Unit {
    if field == "alpha" { Unit::PERCENT } else { Unit::NONE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_has_a_number_of_its_own_and_comes_back_from_it() {
        let item = |list, index| ItemId { event: 3, list, index };
        let mut parts = vec![Part::Event(0), Part::Event(3), Part::Alone, Part::Own(0), Part::Own(4)];
        for list in List::ALL {
            parts.extend([Part::Item(item(list, 0)), Part::Item(item(list, 7))]);
        }
        parts.extend(CurveName::EMITTER.map(|curve| Part::Curve(CurveId { item: item(List::Particles, 2), emitter: Some(1), curve })));
        parts.extend(CurveName::BEAM.map(|curve| Part::Curve(CurveId { item: item(List::Beams, 2), emitter: None, curve })));
        let codes: BTreeSet<u32> = parts.iter().map(|p| code(*p)).collect();
        assert_eq!(codes.len(), parts.len());
        for p in parts {
            assert_eq!(part(code(p)), Some(p));
        }
    }

    #[test]
    fn a_marker_is_told_from_a_way_of_the_games() {
        assert_eq!(starts_at("up"), "upwards");
        assert_eq!(starts_at("up_front"), "at the up front");
        assert_eq!(starts_at("primary_trigger"), "at the trigger");
    }

    #[test]
    fn a_wait_keeps_how_much_it_differs_until_it_meets_nought() {
        assert_eq!(about([0.25, 0.75], 2.0), [1.75, 2.25]);
        assert_eq!(about([0.25, 0.75], 0.125), [0.0, 0.25]);
        assert_eq!(about([0.25, 0.75], -1.0), [0.0, 0.0]);
    }

    #[test]
    fn a_tag_dropped_on_it_says_what_it_makes() {
        assert_eq!(kind_of("prt3"), Some(Kind::Particles));
        assert_eq!(kind_of("snd!"), Some(Kind::Sound));
        assert_eq!(kind_of("deca"), Some(Kind::Decal));
        assert_eq!(kind_of("vehi"), Some(Kind::Object), "any object");
        assert_eq!(kind_of("bitm"), None);
    }
}
