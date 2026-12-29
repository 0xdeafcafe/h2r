//! What the Skybox screen keeps and does (docs/apps/studio/design/skybox.md):
//! where the sky is looked at from, and what a drag on a piece makes of the
//! document. The list, the picks and the clipboard are `app::sky_list`'s, the
//! pieces `app::sky_scene`'s.
//!
//! A drag works out the whole sky it wants from the one there was when it
//! began, and sends what differs: a drag that leaves a copy, and one that
//! moves three numbers, are one step of Undo each, and Escape puts back all
//! of it.

use std::sync::Arc;

use sky_edit::{GameCut, Kind, Layer, Op, Piece, Place, Sky, Worth, angles, day};

use super::App;
use super::art_reads::READING;
use super::kept_read::Kept;
use super::map_pack::Picture;
use super::sky_list::{Item, NO_PICK};
use super::sky_outside::Outside;
use super::sky_scene::{NO_DISC, Shown};

/// How far from its level a sky is looked at from outside, in its own radii.
pub const FAR: [f32; 2] = [1.2, 6.0];
/// The narrowest and the widest the picture from the level sees, degrees.
pub const ACROSS: [f32; 2] = [10.0, 110.0];
/// The least and the most a piece is off the eye.
const OFF: [f32; 2] = [1.0, 100_000.0];

/// The panes of the screen by their ids: the left, the right and the foot.
pub const PANES: [&str; 6] = ["layers", "picked", "sky", "history", "day", "pieces"];

/// Where the large picture is seen from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum From {
    #[default]
    Level,
    Outside,
}

/// What a drag on what is picked does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hand {
    /// Picks, and moves what it takes hold of.
    #[default]
    Pick,
    Move,
    Turn,
    Size,
}

impl Hand {
    pub const ALL: [Hand; 4] = [Hand::Pick, Hand::Move, Hand::Turn, Hand::Size];
}

/// What a drag has come to since it began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// So many degrees round and up.
    Move([f32; 2]),
    /// So many times as large.
    Size(f32),
    /// So many times as wide and as tall: its shape goes.
    Stretch([f32; 2]),
    /// So many degrees over.
    Turn(f32),
    /// So many times as far off, and as large to the eye.
    Away(f32),
    /// The glow goes so many degrees out from its edge.
    Glow(f32),
}

/// A drag.
#[derive(Clone, Debug)]
struct Held {
    /// The number its step of Undo goes by.
    number: u64,
    hour: f32,
    sky: Box<Sky>,
    ids: Vec<String>,
    /// What is picked while it leaves a copy.
    copies: Vec<String>,
    /// How many times as far off the wheel took it since.
    away: f32,
}

/// A key's hours while they are dragged, all from what there was.
#[derive(Clone, Debug)]
struct Rework {
    number: u64,
    sky: Box<Sky>,
}

/// The pictures of the sky Studio draws itself, each with what it is of
/// ([`super::sky_outside`]). They are made on a thread, and the last one
/// stands until the next is in.
#[derive(Clone, Debug, Default)]
pub(super) struct Outsides {
    /// The level they are of.
    pub map: Option<String>,
    /// The files of the sky the paint was last made with.
    pub files: Option<Arc<starter_map::sky::Loaded>>,
    /// The paint of a sky without its pieces at an hour, so many rows of it.
    pub paint: Kept<(Sky, f32, usize), Result<Arc<skybox::Picture>, String>>,
    /// The pieces of the sky at an hour, for a window that does not stop for
    /// a level to be read; one that has no thread has them in [`Seen`].
    pub cut: Kept<(Sky, f32), Shown>,
    pub last: Kept<super::sky_outside::Of, Outside>,
    pub alone: Kept<super::sky_outside::Of, Picture>,
    /// The small pictures of the layers, and the one that is made now.
    pub faces: std::collections::HashMap<String, (Layer, Option<Arc<Picture>>)>,
    pub face: Kept<(String, Layer), Option<Arc<Picture>>>,
}

/// Whether two layers have one look, wherever either stands.
pub(super) fn same_face(a: &Layer, b: &Layer) -> bool {
    let kinds = match (&a.kind, &b.kind) {
        (Kind::Piece(a), Kind::Piece(b)) => (&a.from, &a.art) == (&b.from, &b.art),
        (a, b) => a == b,
    };
    kinds && a.tint == b.tint
}

/// The screen's own state, for as long as the window is open.
#[derive(Clone, Debug)]
pub struct State {
    pub from: From,
    pub hand: Hand,
    /// Which way the picture from the level looks: degrees round and up.
    pub look: [f32; 2],
    /// How wide it sees, in degrees.
    pub across: f32,
    /// Which way it is looked at from outside, and from how far.
    pub orbit: [f32; 2],
    pub far: f32,
    /// The start or the point of the level it is seen from.
    pub stand: Option<String>,
    /// The places of a map to stand at, by name, with where each is and which
    /// way it faces, as they were last read.
    pub spots: (Option<String>, Vec<(String, [f32; 3], f32)>),
    /// What the pointer is over, in the list or in a picture.
    pub over: Option<Item>,
    /// The one of [`PANES`] to bring in front, once.
    pub pane: Option<&'static str>,
    /// The window of the game's skies is open, and whether it is asked to be,
    /// once.
    pub window: bool,
    pub window_ask: Option<bool>,
    /// The same of a row of the list.
    row: Option<Item>,
    held: Option<Held>,
    /// The step of Undo the field in hand is.
    run: Option<u64>,
    rework: Option<Rework>,
    seen: Option<Seen>,
    pub(super) outsides: Outsides,
}

impl Default for State {
    fn default() -> Self {
        State {
            from: From::Level,
            hand: Hand::Pick,
            look: [0.0, 20.0],
            across: 70.0,
            orbit: [200.0, 24.0],
            far: 2.6,
            stand: None,
            spots: (None, Vec::new()),
            over: None,
            pane: None,
            window: false,
            window_ask: None,
            row: None,
            held: None,
            run: None,
            rework: None,
            seen: None,
            outsides: Outsides::default(),
        }
    }
}

impl State {
    /// Looks from the level so many degrees round and up, seeing so many
    /// across.
    pub fn look_to(&mut self, [round, up]: [f32; 2], across: f32) {
        self.look = [round.rem_euclid(360.0), up.clamp(-85.0, 89.0)];
        self.across = across.clamp(ACROSS[0], ACROSS[1]);
    }

    /// Looks from outside, from so far off.
    pub fn orbit_to(&mut self, [round, up]: [f32; 2], far: f32) {
        self.orbit = [round.rem_euclid(360.0), up.clamp(-20.0, 85.0)];
        self.far = far.clamp(FAR[0], FAR[1]);
    }
}

/// The pieces as they were last cut, for the marks over the picture.
#[derive(Clone, Debug)]
struct Seen {
    sky: Sky,
    hour: f32,
    /// How many levels had come in then ([`super::sky_scene::Skies::landed`]).
    landed: u64,
    shown: Arc<Shown>,
}

/// The changes to the layers that make `now` of `then`.
pub fn between(now: &Sky, then: &Sky) -> Vec<Op> {
    let gone = now.layers.iter().filter(|l| then.layer(&l.id).is_none()).map(|l| Op::Remove { id: l.id.clone() });
    let put = then.layers.iter().enumerate().filter(|(_, l)| now.layer(&l.id) != Some(l));
    gone.chain(put.map(|(at, l)| Op::PutLayer { layer: l.clone(), at: now.layer(&l.id).is_none().then_some(at) })).collect()
}

/// The same of all of the sky that has numbers: its sun, what is behind it,
/// its light and its air too.
fn whole_between(now: &Sky, then: &Sky) -> Vec<Op> {
    let mut ops = between(now, then);
    if now.sun != then.sun {
        ops.push(Op::Sun { sun: then.sun.clone() });
    }
    if now.backdrop != then.backdrop {
        ops.push(Op::Backdrop { backdrop: then.backdrop.clone() });
    }
    if now.light != then.light {
        ops.push(Op::Light { light: then.light.clone() });
    }
    if now.weather != then.weather {
        ops.push(Op::Weather { weather: then.weather.clone() });
    }
    if now.wind != then.wind {
        ops.push(Op::Wind { wind: then.wind.clone() });
    }
    let fogs = then.fog.iter().filter(|f| now.fog.iter().any(|was| was.id == f.id && was != *f));
    ops.extend(fogs.map(|f| Op::PutFog { fog: f.clone(), at: None }));
    ops
}

/// Whether the dial `name` has a key at `hour`.
pub(super) fn has_key(sky: &Sky, name: &str, hour: f32) -> bool {
    /// A key this near to an hour is the one of that hour.
    const NEAR: f32 = 0.02;
    sky.dials(hour).iter().any(|d| d.name == name && d.keys.iter().any(|k| (k - hour).abs() < NEAR))
}

/// Takes the keys of each of `moves` from one hour to another: all of them
/// are lifted before any is put down, so two can change places.
fn keys_moved(sky: &mut Sky, moves: &[(Vec<String>, f32, f32)]) -> Result<(), String> {
    let mut lifted = Vec::new();
    for (names, from, to) in moves {
        for dial in sky.dials(*from).into_iter().filter(|d| names.contains(&d.name)) {
            if has_key(sky, &dial.name, *from) {
                lifted.push((dial.name, *from, *to, dial.worth));
            }
        }
    }
    for (name, from, ..) in &lifted {
        let op = sky.flip_key(name, *from).map_err(|e| e.to_string())?;
        sky.apply(&op).map_err(|e| e.to_string())?;
    }
    for (name, _, to, worth) in lifted {
        let to = to.clamp(0.0, 23.99);
        if !has_key(sky, &name, to) {
            let op = sky.flip_key(&name, to).map_err(|e| e.to_string())?;
            sky.apply(&op).map_err(|e| e.to_string())?;
        }
        let op = sky.turn_dial(&name, to, worth).map_err(|e| e.to_string())?;
        sky.apply(&op).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Gives the number `name` another value at the key it has at `hour`, as far as
/// it can go.
fn raised(sky: &mut Sky, name: &str, hour: f32, to: f32) -> Result<(), String> {
    let hour = hour.clamp(0.0, 23.99);
    if !has_key(sky, name, hour) {
        return Ok(());
    }
    let Some(dial) = sky.dials(hour).into_iter().find(|d| d.name == name) else { return Ok(()) };
    let Worth::Number { range, unit, .. } = dial.worth else { return Ok(()) };
    let to = Worth::Number { value: to.clamp(range[0], range[1]), range, unit };
    let op = sky.turn_dial(name, hour, to).map_err(|e| e.to_string())?;
    sky.apply(&op).map(drop).map_err(|e| e.to_string())
}

/// The number `field` of the layer `id` at `hour`, and what it may be.
pub fn number(sky: &Sky, id: &str, field: &str, hour: f32) -> Option<(f32, [f32; 2])> {
    let name = format!("{id}.{field}");
    match sky.dials(hour).into_iter().find(|d| d.name == name)?.worth {
        Worth::Number { value, range, .. } => Some((value, range)),
        Worth::Colour(_) => None,
    }
}

/// Gives the number `field` of `id` what `to` makes of it, at `hour`.
fn turn(sky: &mut Sky, id: &str, field: &str, hour: f32, to: impl FnOnce(f32) -> f32) -> Result<(), String> {
    let (was, range) = number(sky, id, field, hour).ok_or_else(|| format!("{id} has no {field}"))?;
    let worth = Worth::Number { value: to(was).clamp(range[0], range[1]), range, unit: "" };
    let op = sky.turn_dial(&format!("{id}.{field}"), hour, worth).map_err(|e| e.to_string())?;
    sky.apply(&op).map(drop).map_err(|e| e.to_string())
}

/// Half a turn either way.
fn half(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

fn piece<'a>(sky: &'a Sky, id: &str) -> Option<&'a Piece> {
    match &sky.layer(id)?.kind {
        Kind::Piece(piece) => Some(piece),
        _ => None,
    }
}

/// Does the one change that `op` is.
fn one(op: sky_edit::Result<Op>, sky: &mut Sky) -> Result<(), String> {
    op.and_then(|op| sky.apply(&op).map(drop)).map_err(|e| e.to_string())
}

/// What `pull` makes of the layer `id`.
fn pulled(sky: &mut Sky, id: &str, pull: Pull, hour: f32) -> Result<(), String> {
    let round = matches!(sky.layer(id).map(|l| &l.kind), Some(Kind::Moon(_) | Kind::Planet(_)));
    let no = |what: &str| Err(format!("{} {what}", super::pools::words(id)));
    match pull {
        Pull::Move(by) => one(sky.turned_layer(id, by, hour), sky),
        Pull::Size(times) => one(sky.sized(id, [times; 2], hour), sky),
        Pull::Stretch(times) if piece(sky, id).is_some() => one(sky.sized(id, times, hour), sky),
        Pull::Stretch([wide, tall]) => pulled(sky, id, Pull::Size(wide.max(tall)), hour),
        Pull::Turn(by) if round => turn(sky, id, "roll", hour, |v| half(v + by)),
        Pull::Turn(by) if piece(sky, id).is_some() => turn(sky, id, "heading", hour, |v| half(v + by)),
        Pull::Turn(by) => pulled(sky, id, Pull::Move([by, 0.0]), hour),
        Pull::Away(times) => {
            let Some([across, up, away]) = sky.seen_at(id, hour).filter(|_| piece(sky, id).is_some()) else {
                return no("is painted, so nothing of it is nearer. Its place in the list says what it is before");
            };
            let to = (away * times).clamp(OFF[0], OFF[1]);
            one(sky.put_at(id, [across, up, to], hour), sky)?;
            // As large to the eye as it was.
            turn(sky, id, "size", hour, |v| v * to / away.max(1e-3))
        }
        Pull::Glow(reach) if round => turn(sky, id, "glow_reach", hour, |_| reach),
        Pull::Glow(_) => no("has no glow"),
    }
}

fn put(sky: &mut Sky, id: &str, kind: Kind) -> Result<(), String> {
    let Some(was) = sky.layer(id) else { return Err(format!("the sky has no {id}")) };
    let layer = Layer { kind, ..was.clone() };
    sky.apply(&Op::PutLayer { layer, at: None }).map(drop).map_err(|e| e.to_string())
}

/// The dials a press of the key gives a key: where it is and how large.
fn placed(kind: &Kind) -> &'static [&'static str] {
    match kind {
        Kind::Moon(orb) | Kind::Planet(orb) if matches!(orb.place, Place::At { .. }) => &["azimuth", "up", "size", "roll"],
        Kind::Moon(_) | Kind::Planet(_) => &["size", "roll"],
        Kind::Piece(_) => &["x", "y", "z", "heading", "size"],
        Kind::Clouds(_) => &["cover", "drift"],
        Kind::Far(_) => &["high", "haze"],
        Kind::Stars(_) => &["size"],
        Kind::Ring(_) => &["strength"],
    }
}

#[cfg_attr(test, heard_macro::heard(looks(sky_edge_under, sky_seen)))]
impl App {
    /// The places of the open level the sky can be looked at from: its
    /// starts, read once a map.
    pub fn sky_spots(&mut self) -> &[(String, [f32; 3], f32)] {
        let map = self.session.map_name().map(str::to_owned);
        if self.sky_screen.spots.0 != map {
            let spots = map.as_deref().map(|map| self.sky_spots_of(map)).unwrap_or_default();
            self.sky_screen.spots = (map, spots);
        }
        &self.sky_screen.spots.1
    }

    #[cfg(feature = "native")]
    fn sky_spots_of(&self, map: &str) -> Vec<(String, [f32; 3], f32)> {
        let read = self.pose_level_spots(map).unwrap_or_default();
        read.into_iter().map(|s| (s.name, s.position, s.facing)).collect()
    }

    /// The page has the open level's starts alone: it reads no camera points.
    #[cfg(not(feature = "native"))]
    fn sky_spots_of(&self, _map: &str) -> Vec<(String, [f32; 3], f32)> {
        let markers = self.session.markers();
        let starts = markers.iter().filter(|m| m.block == scenario_edit::BlockKind::StartingLocations);
        let named = starts.enumerate().map(|(n, m)| {
            let [x, y, _] = m.axes[0];
            (format!("Start {}", n + 1), m.position, y.atan2(x).to_degrees())
        });
        named.collect()
    }

    fn sky_drag_next(&mut self) -> u64 {
        self.sky_list.next_drag()
    }

    /// A drag begins on what is picked. Refused while there is no sky of the
    /// level's own, and with nothing picked.
    pub fn sky_hold(&mut self) -> Result<(), String> {
        let sky = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
        let ids = self.sky_picked().layers();
        if ids.is_empty() {
            return Err(NO_PICK.to_owned());
        }
        let (number, hour) = (self.sky_drag_next(), self.sky_hour());
        self.sky_screen.held = Some(Held { number, hour, sky: Box::new(sky), ids, copies: Vec::new(), away: 1.0 });
        Ok(())
    }

    /// The wheel while a drag goes on: what is held is so many times as far
    /// off, and as large to the eye, from the next [`App::sky_pull`].
    pub fn sky_hold_away(&mut self, times: f32) {
        if let Some(held) = &mut self.sky_screen.held {
            held.away *= times;
        }
    }

    pub fn sky_holds(&self) -> bool {
        self.sky_screen.held.is_some()
    }

    /// The drag has come to `pull` now. `copy`: what was picked stays, and
    /// another like it goes.
    pub fn sky_pull(&mut self, pull: Pull, copy: bool) -> Result<(), String> {
        let Some(held) = self.sky_screen.held.clone() else { return Ok(()) };
        let mut next = (*held.sky).clone();
        let mut ids = held.ids.clone();
        if copy {
            let (ops, made) = next.doubled(&ids).map_err(|e| e.to_string())?;
            for op in &ops {
                next.apply(op).map_err(|e| e.to_string())?;
            }
            ids = made;
        }
        for id in &ids {
            pulled(&mut next, id, pull, held.hour)?;
            if held.away != 1.0 && piece(&next, id).is_some() {
                pulled(&mut next, id, Pull::Away(held.away), held.hour)?;
            }
        }
        self.sky_make(&next, held.number)?;
        let copies = if copy { ids.clone() } else { Vec::new() };
        if copies != held.copies {
            self.sky_pick(ids.into_iter().rev().map(Item::Layer).collect());
            if let Some(held) = &mut self.sky_screen.held {
                held.copies = copies;
            }
        }
        Ok(())
    }

    /// The drag is over. `put_back`: all of it is as it was before.
    pub fn sky_let_go(&mut self, put_back: bool) -> Result<(), String> {
        let Some(held) = self.sky_screen.held.take() else { return Ok(()) };
        if !put_back {
            return Ok(());
        }
        self.sky_make(&held.sky, held.number)?;
        self.sky_pick(held.ids.into_iter().rev().map(Item::Layer).collect());
        Ok(())
    }

    /// Makes the layers those of `next`, a part of the drag `number`.
    fn sky_make(&mut self, next: &Sky, number: u64) -> Result<(), String> {
        let ops = match self.level_sky() {
            Some(now) => between(now, next),
            None => return Err(super::environment::level_sky::NONE.to_owned()),
        };
        if ops.is_empty() { Ok(()) } else { self.level_sky_drag(&ops, number) }
    }

    /// The same of the whole sky.
    fn sky_make_all(&mut self, next: &Sky, number: u64) -> Result<(), String> {
        let ops = match self.level_sky() {
            Some(now) => whole_between(now, next),
            None => return Err(super::environment::level_sky::NONE.to_owned()),
        };
        if ops.is_empty() { Ok(()) } else { self.level_sky_drag(&ops, number) }
    }

    /// One pull at once, a step of Undo of its own: a key does it.
    pub fn sky_pull_by(&mut self, pull: Pull) -> Result<(), String> {
        self.sky_hold()?;
        let done = self.sky_pull(pull, false);
        self.sky_screen.held = None;
        done
    }

    /// Changes from a field or the wheel: all of them until
    /// [`App::sky_run_over`] are one step of Undo.
    pub fn sky_run(&mut self, change: impl FnOnce(&mut Sky, f32) -> Result<(), String>) -> Result<(), String> {
        let hour = self.sky_hour();
        let mut next = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
        change(&mut next, hour)?;
        let number = match self.sky_screen.run {
            Some(number) => number,
            None => {
                let number = self.sky_drag_next();
                self.sky_screen.run = Some(number);
                number
            }
        };
        self.sky_make(&next, number)
    }

    /// Nothing is in hand: the next change of a field is a step of its own.
    pub fn sky_run_over(&mut self) {
        (self.sky_screen.run, self.sky_screen.rework) = (None, None);
    }

    /// The sky as it was before the drag of keys that goes on, or as it is.
    pub fn sky_before_rework(&self) -> Option<&Sky> {
        self.sky_screen.rework.as_ref().map(|r| &*r.sky).or_else(|| self.level_sky())
    }

    /// What changes the sky from what there was when the drag began, and the
    /// drag's number: each call has all of it, until [`App::sky_run_over`].
    fn sky_rework(&mut self, change: impl FnOnce(&mut Sky) -> Result<(), String>) -> Result<(Vec<Op>, u64), String> {
        if self.sky_screen.rework.is_none() {
            let sky = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
            let number = self.sky_drag_next();
            self.sky_screen.rework = Some(Rework { number, sky: Box::new(sky) });
        }
        let Some(Rework { number, sky }) = self.sky_screen.rework.clone() else { return Ok((Vec::new(), 0)) };
        let mut next = *sky;
        change(&mut next)?;
        let now = self.level_sky().ok_or(super::environment::level_sky::NONE)?;
        Ok((whole_between(now, &next), number))
    }

    /// Takes keys to other hours: for each, the dials that have it and the
    /// hours from and to. `worths` are numbers that change as well, by dial,
    /// at the hour a key of it is at by then. All of a drag is one step of
    /// Undo.
    pub fn sky_move_keys(&mut self, moves: &[(Vec<String>, f32, f32)], worths: &[(String, f32, f32)]) -> Result<(), String> {
        let (ops, number) = self.sky_keys_moved(moves, worths)?;
        if ops.is_empty() { Ok(()) } else { self.level_sky_drag(&ops, number) }
    }

    /// The changes of [`Self::sky_move_keys`], not made, and the drag's number.
    pub(super) fn sky_keys_moved(&mut self, moves: &[(Vec<String>, f32, f32)], worths: &[(String, f32, f32)]) -> Result<(Vec<Op>, u64), String> {
        self.sky_rework(|sky| {
            keys_moved(sky, moves)?;
            worths.iter().try_for_each(|(name, hour, to)| raised(sky, name, *hour, *to))
        })
    }

    /// Puts a key at `hour` on each of `dials`, or takes the ones there away
    /// (`off`). One step of Undo.
    pub fn sky_keys_at(&mut self, dials: &[(String, f32)], off: bool) -> Result<(), String> {
        let mut next = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
        for (name, hour) in dials {
            if has_key(&next, name, *hour) == off {
                let op = next.flip_key(name, *hour).map_err(|e| e.to_string())?;
                next.apply(&op).map_err(|e| e.to_string())?;
            }
        }
        let number = self.sky_drag_next();
        self.sky_make_all(&next, number)
    }

    /// What the pointer is over: a row of the list, or a thing in a picture.
    pub fn sky_over(&self) -> Option<&Item> {
        self.sky_screen.row.as_ref().or(self.sky_screen.over.as_ref())
    }

    pub fn sky_over_row(&mut self, row: Option<Item>) {
        self.sky_screen.row = row;
    }

    /// What a pointer from `eye` along `to` is over, the nearest first in the
    /// list: only what has an edge. `far`: where that look meets the paint.
    pub fn sky_edge_under(&mut self, eye: [f32; 3], to: [f32; 3], far: Option<[f32; 3]>) -> Option<Item> {
        let hour = self.sky_hour();
        let shown = self.sky_seen().unwrap_or_default();
        let hits: Vec<&String> = shown.scene.hits_from(eye, &shown.paints, to).iter().map(|(i, _)| &shown.scene.pieces[*i].id).collect();
        let sky = self.level_sky()?;
        let over = |l: &&Layer| match &l.kind {
            Kind::Piece(_) => hits.contains(&&l.id),
            Kind::Moon(orb) | Kind::Planet(orb) => {
                let way = sky.way_to(&l.id, hour).zip(far);
                way.is_some_and(|(at, far)| sky_edit::apart(at, far) <= day::at(&orb.size, hour) * 0.5)
            }
            _ => false,
        };
        sky.layers.iter().rev().filter(|l| !l.hidden).find(over).map(|l| Item::Layer(l.id.clone()))
    }

    /// The hour the pictures are drawn at: while the day runs, one each three
    /// minutes of it.
    pub(super) fn sky_hour_drawn(&self) -> f32 {
        let hour = self.sky_hour();
        if self.pairing.environment.playing() { (hour * 20.0).round() / 20.0 } else { hour }
    }

    /// The wheel over a piece that is held: nearer or further, and as large
    /// to the eye.
    pub fn sky_wheel(&mut self, times: f32) -> Result<(), String> {
        let ids = self.sky_picked().layers();
        self.sky_run(|sky, hour| ids.iter().try_for_each(|id| pulled(sky, id, Pull::Away(times), hour)))
    }

    /// Stands `id` so far across, up and away, with the same side of a piece to
    /// the eye.
    pub fn sky_stand(&mut self, id: &str, to: [f32; 3]) -> Result<(), String> {
        let [across, up, away] = to;
        self.sky_run(|sky, hour| one(sky.put_at(id, [across, up, away.clamp(OFF[0], OFF[1])], hour), sky))
    }

    /// Puts a key at this hour on where what is picked is and how large it
    /// is, or takes those keys away when all of it has them. One step of
    /// Undo.
    pub fn sky_key_here(&mut self) -> Result<(), String> {
        if self.sky_sun_picked() {
            let sun = super::day_rows::Line::Sky("sun".into());
            return self.day_key(&sun.into(), self.sky_hour());
        }
        let ids = self.sky_picked().layers();
        if ids.is_empty() {
            return Err(NO_PICK.to_owned());
        }
        let hour = self.sky_hour();
        let mut next = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
        let named: Vec<String> = ids
            .iter()
            .filter_map(|id| Some((id, placed(&next.layer(id)?.kind))))
            .flat_map(|(id, fields)| fields.iter().map(move |f| format!("{id}.{f}")))
            .collect();
        let all = named.iter().all(|name| has_key(&next, name, hour));
        for name in &named {
            if has_key(&next, name, hour) == all {
                let op = next.flip_key(name, hour).map_err(|e| e.to_string())?;
                next.apply(&op).map_err(|e| e.to_string())?;
            }
        }
        let number = self.sky_drag_next();
        self.sky_make(&next, number)
    }

    /// Puts the piece `cut` in the place of `id`: where it stands, how large
    /// it is to the eye, its colours and every key are kept.
    pub fn sky_swap(&mut self, id: &str, cut: &GameCut) -> Result<(), String> {
        let skies = self.skies().ok_or(NO_DISC)?;
        let mut new = skies.at_home(cut)?;
        let mut next = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
        let hour = self.sky_hour();
        let Some(was) = piece(&next, id).cloned() else {
            return Err(format!("{} is painted: a piece goes before it or behind it", super::pools::words(id)));
        };
        new.stretch = was.stretch;
        // How large each is across at its own size, for the same size after.
        // Neither is guessed at while its level is being read.
        let across = |piece: &Piece| {
            let mut sky = Sky { layers: Vec::new(), turn: 0.0, ..Sky::default() };
            sky.layers.push(Layer::new("a", Kind::Piece(piece.clone())));
            let shown = skies.shown(&sky, &self.pairing.environment.own.loaded().files, hour);
            if !shown.reading.is_empty() {
                return Err(READING.to_owned());
            }
            let bounds = shown.scene.pieces.first().and_then(|p| p.shape.bounds());
            Ok(bounds.map(|[lo, hi]| (0..3).map(|i| (hi[i] - lo[i]).powi(2)).sum::<f32>().sqrt()))
        };
        let larger = across(&was)?.zip(across(&new)?).filter(|(_, b)| *b > 1e-3).map_or(1.0, |(a, b)| a / b);
        let made = Piece { from: new.from.clone(), art: None, ..was.clone() };
        put(&mut next, id, Kind::Piece(made))?;
        let ratio = larger * day::at(&new.size, hour) / day::at(&was.size, hour).max(1e-6);
        let mut layer = next.layer(id).cloned().ok_or("it is gone")?;
        if let Kind::Piece(piece) = &mut layer.kind {
            piece.size = times(&piece.size, ratio);
        }
        next.apply(&Op::PutLayer { layer, at: None }).map_err(|e| e.to_string())?;
        let number = self.sky_drag_next();
        self.sky_make(&next, number)
    }

    /// The pieces of the level's own sky at the hour it stands at, cut again
    /// only when either changed, or when a level that one is of came in. A
    /// window that is drawn has them cut on a thread, which reads the levels
    /// they are of: until then the last ones stand, and with none yet each is
    /// being read.
    pub fn sky_seen(&mut self) -> Result<Arc<Shown>, String> {
        let hour = self.sky_hour_drawn();
        let sky = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
        if self.reads_kept_aside() {
            return self.sky_seen_aside(sky, hour);
        }
        let landed = |app: &mut Self| app.skies().map_or(0, |skies| skies.landed());
        let seen = self.sky_screen.seen.as_ref().filter(|s| s.hour == hour && s.sky == sky);
        let seen = seen.map(|s| (Arc::clone(&s.shown), s.landed));
        if let Some((shown, at)) = &seen
            && shown.reading.is_empty()
            && *at == landed(self)
        {
            return Ok(Arc::clone(shown));
        }
        let shown = if sky.pieces().next().is_none() { Shown::default() } else { self.sky_shown(Some(hour))? };
        // Taken after the look, which is what brings a level in.
        let landed = landed(self);
        if let Some((was, at)) = seen
            && at == landed
        {
            return Ok(was);
        }
        let shown = Arc::new(shown);
        self.sky_screen.seen = Some(Seen { sky, hour, landed, shown: Arc::clone(&shown) });
        Ok(shown)
    }

    fn sky_seen_aside(&mut self, sky: Sky, hour: f32) -> Result<Arc<Shown>, String> {
        if sky.pieces().next().is_none() {
            return Ok(Arc::default());
        }
        self.sky_pictures_follow();
        let skies = self.need_skies()?;
        let loaded = Arc::clone(self.pairing.environment.own.loaded());
        let key = (sky, hour);
        let (sky, hour) = key.clone();
        let cut = &mut self.sky_screen.outsides.cut;
        let job = || move || skies.shown(&sky, &loaded.files, hour);
        if let Some(shown) = cut.get(&key, true, job).map(|(_, shown)| Arc::clone(shown)) {
            return Ok(shown);
        }
        if cut.stopped(&key) {
            return Err("cutting them from their levels stopped".to_owned());
        }
        let reading = key.0.pieces().map(|(layer, _)| layer.id.clone()).collect();
        Ok(Arc::new(Shown { reading, ..Shown::default() }))
    }

    /// Whether [`App::sky_seen`] answers of the sky as it is now, at whatever
    /// hour.
    pub(super) fn sky_seen_now(&self) -> bool {
        let cut = &self.sky_screen.outsides.cut;
        !self.reads_kept_aside() || cut.last().is_some_and(|((of, _), _)| self.level_sky() == Some(of))
    }

    /// Which way what is picked is, from the eye.
    pub fn sky_way_to_picked(&self) -> Option<[f32; 3]> {
        if self.sky_sun_picked() {
            return Some(self.level_sky()?.day.sun(self.sky_hour()));
        }
        let id = self.sky_picked().lead()?.layer()?.to_owned();
        self.level_sky()?.way_to(&id, self.sky_hour())
    }

    /// Looks at what is picked, from the level and from outside.
    pub fn sky_look_at_picked(&mut self) -> Result<(), String> {
        let to = self.sky_way_to_picked().ok_or("It is all round: there is no one way to look at it")?;
        let [round, up] = angles(to);
        self.sky_screen.look = [round, up.clamp(-85.0, 85.0)];
        self.sky_screen.orbit = [round.rem_euclid(360.0), self.sky_screen.orbit[1]];
        Ok(())
    }
}

/// `number` so many times as large, at each of its keys.
fn times(number: &sky_edit::Number, by: f32) -> sky_edit::Number {
    let mut out = number.clone();
    let keys: Vec<(f64, f32)> = match number.curve() {
        Some(curve) => curve.keys().iter().map(|k| (k.at, k.value)).collect(),
        None => vec![(0.0, number.at(0.0))],
    };
    for (at, value) in keys {
        // A key that cannot be set leaves the one there was.
        let _ = out.set(at, (value * by).clamp(0.001, 1_000.0));
    }
    out
}

#[cfg(test)]
#[path = "sky_screen_tests.rs"]
mod tests;
