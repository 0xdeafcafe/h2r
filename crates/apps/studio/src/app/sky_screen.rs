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

use sky_edit::{GameCut, Kind, Layer, Op, Piece, Place, Sky, Worth, angles, day, way};

use super::App;
use super::sky_list::{Item, NO_PICK};
use super::sky_scene::{NO_DISC, Shown};

/// How far from its level a sky is looked at from outside, in its own radii.
pub const FAR: [f32; 2] = [1.2, 6.0];
/// The narrowest and the widest the picture from the level sees, degrees.
pub const ACROSS: [f32; 2] = [10.0, 110.0];
/// The least and the most a piece is off the eye.
const OFF: [f32; 2] = [1.0, 100_000.0];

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
    /// What the pointer is over, in the list or in a picture.
    pub over: Option<Item>,
    held: Option<Held>,
    /// The step of Undo the field in hand is.
    run: Option<u64>,
    seen: Option<Seen>,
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
            over: None,
            held: None,
            run: None,
            seen: None,
        }
    }
}

/// The pieces as they were last cut, for the marks over the picture.
#[derive(Clone, Debug)]
struct Seen {
    sky: Sky,
    hour: f32,
    shown: Arc<Shown>,
}

/// The changes to the layers that make `now` of `then`.
pub fn between(now: &Sky, then: &Sky) -> Vec<Op> {
    let gone = now.layers.iter().filter(|l| then.layer(&l.id).is_none()).map(|l| Op::Remove { id: l.id.clone() });
    let put = then.layers.iter().enumerate().filter(|(_, l)| now.layer(&l.id) != Some(l));
    gone.chain(put.map(|(at, l)| Op::PutLayer { layer: l.clone(), at: now.layer(&l.id).is_none().then_some(at) })).collect()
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
    sky.apply(&op).map_err(|e| e.to_string())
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

/// Where a piece is seen: degrees across and up from the eye, and units away.
/// The whole sky's turn is in it.
pub fn seen_at(sky: &Sky, id: &str, hour: f32) -> Option<[f32; 3]> {
    let at = sky.stands(piece(sky, id)?, hour).at;
    let away = at.iter().map(|v| v * v).sum::<f32>().sqrt();
    let [round, up] = if away > 1e-3 { angles(at.map(|v| v / away)) } else { [0.0; 2] };
    Some([round.rem_euclid(360.0), up, away])
}

/// Stands a piece so far across, up and away at `hour`, turned with it when
/// it `faces` the eye.
pub fn stand_at(sky: &mut Sky, id: &str, [round, up, away]: [f32; 3], hour: f32, faces: bool) -> Result<(), String> {
    let was = seen_at(sky, id, hour).ok_or_else(|| format!("{id} is no piece"))?;
    let away = away.clamp(OFF[0], OFF[1]);
    let to = way(round - sky.turn, up.clamp(-89.0, 89.0)).map(|v| v * away);
    for (field, v) in ["x", "y", "z"].into_iter().zip(to) {
        turn(sky, id, field, hour, |_| v)?;
    }
    if faces {
        turn(sky, id, "heading", hour, |h| half(h + round - was[0]))?;
    }
    Ok(())
}

/// What `pull` makes of the layer `id`.
fn pulled(sky: &mut Sky, id: &str, pull: Pull, hour: f32) -> Result<(), String> {
    let round = matches!(sky.layer(id).map(|l| &l.kind), Some(Kind::Moon(_) | Kind::Planet(_)));
    let no = |what: &str| Err(format!("{} {what}", super::pools::words(id)));
    match pull {
        Pull::Move(by) => {
            let op = sky.turned_layer(id, by, hour).map_err(|e| e.to_string())?;
            sky.apply(&op).map_err(|e| e.to_string())
        }
        Pull::Size(times) => match sky.layer(id).map(|l| l.kind.clone()) {
            Some(Kind::Ring(mut ring)) => {
                ring.width = (ring.width * times).clamp(0.05, 60.0);
                put(sky, id, Kind::Ring(ring))
            }
            Some(Kind::Clouds(mut clouds)) => {
                clouds.size = (clouds.size * times).clamp(1.0, 4_000.0);
                put(sky, id, Kind::Clouds(clouds))
            }
            Some(Kind::Far(_)) => turn(sky, id, "high", hour, |v| v * times),
            _ => turn(sky, id, "size", hour, |v| v * times),
        },
        Pull::Stretch([wide, tall]) => match piece(sky, id).cloned() {
            // Its own z is up, whichever way it is turned.
            Some(mut next) => {
                next.stretch[0] = (next.stretch[0] * wide).clamp(0.01, 100.0);
                next.stretch[1] = (next.stretch[1] * wide).clamp(0.01, 100.0);
                next.stretch[2] = (next.stretch[2] * tall).clamp(0.01, 100.0);
                put(sky, id, Kind::Piece(next))
            }
            None => pulled(sky, id, Pull::Size(wide.max(tall)), hour),
        },
        Pull::Turn(by) if round => turn(sky, id, "roll", hour, |v| half(v + by)),
        Pull::Turn(by) if piece(sky, id).is_some() => turn(sky, id, "heading", hour, |v| half(v + by)),
        Pull::Turn(by) => pulled(sky, id, Pull::Move([by, 0.0]), hour),
        Pull::Away(times) => {
            let Some([across, up, away]) = seen_at(sky, id, hour) else {
                return no("is painted, so nothing of it is nearer. Its place in the list says what it is before");
            };
            let to = (away * times).clamp(OFF[0], OFF[1]);
            stand_at(sky, id, [across, up, to], hour, false)?;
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
    sky.apply(&Op::PutLayer { layer, at: None }).map_err(|e| e.to_string())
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

impl App {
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
        self.sky_screen.held = Some(Held { number, hour, sky: Box::new(sky), ids, copies: Vec::new() });
        Ok(())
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
        self.sky_screen.run = None;
    }

    /// The wheel over a piece that is held: nearer or further, and as large
    /// to the eye.
    pub fn sky_wheel(&mut self, times: f32) -> Result<(), String> {
        let ids = self.sky_picked().layers();
        self.sky_run(|sky, hour| ids.iter().try_for_each(|id| pulled(sky, id, Pull::Away(times), hour)))
    }

    /// Stands the piece `id` so far across, up and away.
    pub fn sky_stand(&mut self, id: &str, to: [f32; 3]) -> Result<(), String> {
        self.sky_run(|sky, hour| stand_at(sky, id, to, hour, true))
    }

    /// Puts a key at this hour on where what is picked is and how large it
    /// is, or takes those keys away when all of it has them. One step of
    /// Undo.
    pub fn sky_key_here(&mut self) -> Result<(), String> {
        const NEAR: f32 = 0.02;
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
        let here = |sky: &Sky, name: &str| {
            sky.dials(hour).iter().any(|d| d.name == name && d.keys.iter().any(|k| (k - hour).abs() < NEAR))
        };
        let all = named.iter().all(|name| here(&next, name));
        for name in &named {
            if here(&next, name) == all {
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
        let across = |piece: &Piece| {
            let mut sky = Sky { layers: Vec::new(), turn: 0.0, ..Sky::default() };
            sky.layers.push(Layer::new("a", Kind::Piece(piece.clone())));
            let shown = skies.shown(&sky, &self.pairing.environment.own.loaded().files, hour);
            let [lo, hi] = shown.scene.pieces.first()?.shape.bounds()?;
            Some((0..3).map(|i| (hi[i] - lo[i]).powi(2)).sum::<f32>().sqrt())
        };
        let larger = across(&was).zip(across(&new)).filter(|(_, b)| *b > 1e-3).map_or(1.0, |(a, b)| a / b);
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
    /// only when either changed.
    pub fn sky_seen(&mut self) -> Result<Arc<Shown>, String> {
        let hour = self.sky_hour();
        let sky = self.level_sky().cloned().ok_or(super::environment::level_sky::NONE)?;
        if let Some(seen) = self.sky_screen.seen.as_ref().filter(|s| s.hour == hour && s.sky == sky) {
            return Ok(Arc::clone(&seen.shown));
        }
        let shown = if sky.pieces().next().is_none() { Shown::default() } else { self.sky_shown(Some(hour))? };
        let shown = Arc::new(shown);
        self.sky_screen.seen = Some(Seen { sky, hour, shown: Arc::clone(&shown) });
        Ok(shown)
    }

    /// Which way what is picked is, from the eye.
    pub fn sky_way_to_picked(&self) -> Option<[f32; 3]> {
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
