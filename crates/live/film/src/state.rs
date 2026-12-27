//! The state track (`SPEC`): what the game was at every tick, as Theater
//! plays it. Every object (transform, kind, tag, parent, animation channels,
//! node matrices, bounding sphere, vitality, unit fields), every listed player, the tick's
//! sim events, and every effect and sound that started on the tick with the
//! seed and inputs it started from. Theater draws a film from this track
//! with no simulation running; the input ticks beside it are the
//! determinism test.
//!
//! ```text
//! block (film file kind 7, one zstd frame), at most BLOCK_TICKS frames
//!   u8 version (1) | u32 first tick | u32 frame count
//!   frame 0     a keyframe: every object and player, against nothing
//!   frame 1..   deltas against the frame before, ticks first + 1, ...
//! frame
//!   objects     removed ids; then each changed or new object:
//!               id, group mask, the masked groups (each value the
//!               difference from its value the frame before, zigzag LEB128)
//!   players     the same
//!   events      this tick's sim events, whole
//!   effects     the effects started this tick, whole
//!   sounds      the sounds started this tick, whole
//! ```
//!
//! A block stands alone: seeking to tick `t` reads the block holding `t`
//! and decodes from its keyframe, at most [`BLOCK_TICKS`] frames. Floats are
//! held to the grids below ([`Frame::quantised`]): positions at 1/1024 world
//! unit, unit vectors at 1/32767, and every other float as its bits. A
//! decoded frame equals the recorded frame quantised.
//!
//! Sizes grow with the game, not with fixed tables: a frame holds any
//! number of objects, players and starts, and an object any number of
//! nodes up to [`MAX_NODES`] (docs/engine/sim-rewrite.md section 1,
//! "Headroom").

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::collections::BTreeMap;

/// The chunk tag the state track is known by.
pub const TAG: crate::Tag = *b"SPEC";
/// Frames in a block: a keyframe every five seconds at 30 ticks a second.
pub const BLOCK_TICKS: u32 = 150;
/// The block layout's version.
pub const VERSION: u8 = 1;
/// "No handle".
pub const NONE: u32 = u32::MAX;
/// Positions are held at 1/1024 world unit.
pub const POSITION_SCALE: f32 = 1024.0;
/// Unit vectors (bases, aim, directions) are held at 1/32767.
pub const AXIS_SCALE: f32 = 32767.0;
/// The most node matrices one object keeps.
pub const MAX_NODES: usize = 1024;
/// The most bytes a block inflates to.
pub const MAX_BLOCK_BYTES: usize = 64 << 20;
const MAX_COUNT: u64 = 1 << 20;

/// Position, basis and scale; a parented object's are relative to its parent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Transform {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub scale: f32,
}

/// One node matrix as the guest stores it: scale, forward, left, up,
/// position (13 floats, world space).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Node(pub [f32; 13]);

/// One animation channel: its graph, inheritance slot, animation and frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Channel {
    pub graph: u32,
    pub inherited: i16,
    pub index: i16,
    pub frame: f32,
}

impl Default for Channel {
    fn default() -> Self {
        Self { graph: NONE, inherited: -1, index: -1, frame: 0.0 }
    }
}

/// An object's animation manager: its graph and three channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Anim {
    pub graph: u32,
    pub channels: [Channel; 3],
}

/// Body and shield, 1.0 full, and the damage flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Vitality {
    pub body: f32,
    pub shield: f32,
    pub flags: u16,
}

/// A unit's fields (bipeds and vehicles).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Unit {
    pub player: u32,
    pub actor: u32,
    pub team: i16,
    /// The seat it rides in, -1 for none.
    pub seat: i16,
    pub weapon: u32,
    /// The aiming vector, world space.
    pub aim: [f32; 3],
}

/// One live object at a tick.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Object {
    pub id: u32,
    /// The type table's order (`guest_layout::ObjectType`).
    pub kind: u8,
    /// The definition tag datum.
    pub tag: u32,
    pub parent: u32,
    /// The header flag bits.
    pub flags: u8,
    /// Suppressed by this object or an attachment ancestor, before camera culling.
    pub hidden: bool,
    pub transform: Transform,
    /// World units a second.
    pub velocity: [f32; 3],
    pub anim: Option<Anim>,
    /// World-space node matrices, in model node order: the pose.
    pub nodes: Vec<Node>,
    pub vitality: Vitality,
    pub unit: Option<Unit>,
    /// The active render permutation of each model region.
    pub permutations: Vec<u8>,
    /// The bounding sphere, world space: centre and radius.
    pub sphere: [f32; 4],
}

impl Object {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            kind: 0,
            tag: NONE,
            parent: NONE,
            flags: 0,
            hidden: false,
            transform: Transform::default(),
            velocity: [0.0; 3],
            anim: None,
            nodes: Vec::new(),
            vitality: Vitality::default(),
            unit: None,
            permutations: Vec::new(),
            sphere: [0.0; 4],
        }
    }
}

/// One listed player at a tick.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Player {
    pub id: u32,
    pub name: String,
    pub team: i8,
    /// The unit the player controls, [`NONE`] between lives.
    pub unit: u32,
    /// The local user index on the recording machine, -1 for a remote player.
    pub local_user: i16,
    pub camo: i16,
    pub spawn_grace: i16,
}

/// One sim event of the tick (`sim_objects::SimEvent`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Deleted { id: u32, object_kind: u8, tag: u32 },
    Damage {
        victim: u32,
        victim_kind: u8,
        victim_player: u32,
        owner_player: u32,
        owner_object: u32,
        owner_team: i16,
        code: u8,
        effect: u32,
        flags: u32,
        body: f32,
        shield: f32,
        direction: [f32; 3],
        origin: [f32; 3],
        position: Option<[f32; 3]>,
    },
    Kill {
        attacker: u32,
        victim: u32,
        code: u8,
        victim_unit: u32,
        attacker_unit: u32,
        position: Option<[f32; 3]>,
        attacker_position: Option<[f32; 3]>,
    },
    ActorKilled { unit: u32, character: u32, killer: u32, weapon: u8 },
}

/// An effect that started on the tick, with what it started from: its
/// tag, the object it rides, where and which way, and the random stream it
/// drew from. Playback steps its particles from `seed` alone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct EffectStart {
    pub id: u32,
    pub tag: u32,
    pub object: u32,
    /// World space; `None` where the recorder could not place it.
    pub position: Option<[f32; 3]>,
    pub direction: Option<[f32; 3]>,
    /// The shared random stream's two words at the tick's end (`[0x4e7408]`).
    pub seed: u64,
}

/// A sound that started on the tick: its tag, its own draws and the
/// request's source words.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SoundStart {
    pub id: u32,
    pub tag: u32,
    /// The instance's seed word after its pitch draw.
    pub seed: u32,
    pub gain: f32,
    pub pitch: f32,
    /// The sound's own start tick.
    pub start: u32,
    /// The request's 17 source words (flags, scale, level offset, place).
    pub source: [u32; 17],
    /// The object it plays from, [`NONE`] for none.
    pub object: u32,
    pub position: Option<[f32; 3]>,
}

/// The game at one tick.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Frame {
    pub tick: u32,
    /// In id order.
    pub objects: Vec<Object>,
    /// In id order.
    pub players: Vec<Player>,
    pub events: Vec<Event>,
    pub effects: Vec<EffectStart>,
    pub sounds: Vec<SoundStart>,
}

impl Frame {
    /// The frame as the track holds it: objects and players in id order,
    /// every float on its grid. A decoded frame is equal to this.
    pub fn quantised(&self) -> Frame {
        let mut f = self.clone();
        f.objects.sort_by_key(|o| o.id);
        f.players.sort_by_key(|p| p.id);
        for o in &mut f.objects {
            *o = QObject::of(o).object(o.id);
        }
        for e in &mut f.effects {
            e.position = e.position.map(qpos3);
            e.direction = e.direction.map(qaxis3);
        }
        for s in &mut f.sounds {
            s.position = s.position.map(qpos3);
        }
        f
    }

    pub fn object(&self, id: u32) -> Option<&Object> {
        self.objects.binary_search_by_key(&id, |o| o.id).ok().map(|i| &self.objects[i])
    }

    pub fn player(&self, id: u32) -> Option<&Player> {
        self.players.binary_search_by_key(&id, |p| p.id).ok().map(|i| &self.players[i])
    }
}

// ---- quantisation ----------------------------------------------------------

fn qp(x: f32) -> i64 {
    i64::from((x * POSITION_SCALE).round() as i32)
}
fn dp(q: i64) -> f32 {
    q as i32 as f32 / POSITION_SCALE
}
fn qa(x: f32) -> i64 {
    i64::from((x.clamp(-1.0, 1.0) * AXIS_SCALE).round() as i16)
}
fn da(q: i64) -> f32 {
    q as i16 as f32 / AXIS_SCALE
}
fn bits(x: f32) -> i64 {
    i64::from(x.to_bits())
}
fn unbits(q: i64) -> f32 {
    f32::from_bits(q as u32)
}
fn raw(x: u32) -> i64 {
    i64::from(x)
}
fn unraw(q: i64) -> u32 {
    q as u32
}
fn qpos3(v: [f32; 3]) -> [f32; 3] {
    v.map(|x| dp(qp(x)))
}
fn qaxis3(v: [f32; 3]) -> [f32; 3] {
    v.map(|x| da(qa(x)))
}

const G_HEAD: u32 = 1;
const G_POSE: u32 = 2;
const G_VELOCITY: u32 = 4;
const G_ANIM: u32 = 8;
const G_VITALITY: u32 = 16;
const G_UNIT: u32 = 32;
const G_PERMUTATIONS: u32 = 64;
const G_NODES: u32 = 128;
const G_SPHERE: u32 = 256;
const P_INTS: u32 = 1;
const P_NAME: u32 = 2;

// The fourth head value is a delta-coded integer. Its low byte is the
// original header flags. Older SPEC writers always left bit 8 clear.
const HIDDEN: i64 = 1 << 8;

/// An object on the track's grid, as groups of integers.
#[derive(Clone, Debug, Default, PartialEq)]
struct QObject {
    head: [i64; 4],
    pose: [i64; 10],
    velocity: [i64; 3],
    anim: [i64; 14],
    vitality: [i64; 3],
    unit: [i64; 9],
    permutations: Vec<u8>,
    nodes: Vec<[i64; 13]>,
    sphere: [i64; 4],
}

impl QObject {
    fn of(o: &Object) -> Self {
        let t = &o.transform;
        let mut pose = [0; 10];
        for i in 0..3 {
            pose[i] = qp(t.position[i]);
            pose[3 + i] = qa(t.forward[i]);
            pose[6 + i] = qa(t.up[i]);
        }
        pose[9] = bits(t.scale);
        let mut anim = [0; 14];
        if let Some(a) = &o.anim {
            anim[0] = 1;
            anim[1] = raw(a.graph);
            for (i, c) in a.channels.iter().enumerate() {
                let at = 2 + 4 * i;
                anim[at] = raw(c.graph);
                anim[at + 1] = i64::from(c.inherited);
                anim[at + 2] = i64::from(c.index);
                anim[at + 3] = bits(c.frame);
            }
        }
        let mut unit = [0; 9];
        if let Some(u) = &o.unit {
            unit[0] = 1;
            unit[1] = raw(u.player);
            unit[2] = raw(u.actor);
            unit[3] = i64::from(u.team);
            unit[4] = i64::from(u.seat);
            unit[5] = raw(u.weapon);
            for i in 0..3 {
                unit[6 + i] = qa(u.aim[i]);
            }
        }
        let nodes = o
            .nodes
            .iter()
            .take(MAX_NODES)
            .map(|n| {
                let mut q = [0; 13];
                q[0] = bits(n.0[0]);
                for i in 1..10 {
                    q[i] = qa(n.0[i]);
                }
                for i in 10..13 {
                    q[i] = qp(n.0[i]);
                }
                q
            })
            .collect();
        Self {
            head: [
                i64::from(o.kind),
                raw(o.tag),
                raw(o.parent),
                i64::from(o.flags) | if o.hidden { HIDDEN } else { 0 },
            ],
            pose,
            velocity: o.velocity.map(qp),
            anim,
            vitality: [bits(o.vitality.body), bits(o.vitality.shield), i64::from(o.vitality.flags)],
            unit,
            permutations: o.permutations.clone(),
            nodes,
            sphere: o.sphere.map(qp),
        }
    }

    fn object(&self, id: u32) -> Object {
        let p = &self.pose;
        let a = &self.anim;
        let u = &self.unit;
        Object {
            id,
            kind: self.head[0] as u8,
            tag: unraw(self.head[1]),
            parent: unraw(self.head[2]),
            flags: self.head[3] as u8,
            hidden: self.head[3] & HIDDEN != 0,
            transform: Transform {
                position: [dp(p[0]), dp(p[1]), dp(p[2])],
                forward: [da(p[3]), da(p[4]), da(p[5])],
                up: [da(p[6]), da(p[7]), da(p[8])],
                scale: unbits(p[9]),
            },
            velocity: self.velocity.map(dp),
            anim: (a[0] != 0).then(|| Anim {
                graph: unraw(a[1]),
                channels: [0, 1, 2].map(|i| {
                    let at = 2 + 4 * i;
                    Channel {
                        graph: unraw(a[at]),
                        inherited: a[at + 1] as i16,
                        index: a[at + 2] as i16,
                        frame: unbits(a[at + 3]),
                    }
                }),
            }),
            nodes: self
                .nodes
                .iter()
                .map(|q| {
                    let mut n = [0f32; 13];
                    n[0] = unbits(q[0]);
                    for i in 1..10 {
                        n[i] = da(q[i]);
                    }
                    for i in 10..13 {
                        n[i] = dp(q[i]);
                    }
                    Node(n)
                })
                .collect(),
            vitality: Vitality {
                body: unbits(self.vitality[0]),
                shield: unbits(self.vitality[1]),
                flags: self.vitality[2] as u16,
            },
            unit: (u[0] != 0).then(|| Unit {
                player: unraw(u[1]),
                actor: unraw(u[2]),
                team: u[3] as i16,
                seat: u[4] as i16,
                weapon: unraw(u[5]),
                aim: [da(u[6]), da(u[7]), da(u[8])],
            }),
            permutations: self.permutations.clone(),
            sphere: self.sphere.map(dp),
        }
    }

    fn mask(&self, prev: &QObject) -> u32 {
        let mut m = 0;
        if self.head != prev.head {
            m |= G_HEAD;
        }
        if self.pose != prev.pose {
            m |= G_POSE;
        }
        if self.velocity != prev.velocity {
            m |= G_VELOCITY;
        }
        if self.anim != prev.anim {
            m |= G_ANIM;
        }
        if self.vitality != prev.vitality {
            m |= G_VITALITY;
        }
        if self.unit != prev.unit {
            m |= G_UNIT;
        }
        if self.permutations != prev.permutations {
            m |= G_PERMUTATIONS;
        }
        if self.nodes != prev.nodes {
            m |= G_NODES;
        }
        if self.sphere != prev.sphere {
            m |= G_SPHERE;
        }
        m
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct QPlayer {
    ints: [i64; 5],
    name: String,
}

impl QPlayer {
    fn of(p: &Player) -> Self {
        Self {
            ints: [
                i64::from(p.team),
                raw(p.unit),
                i64::from(p.local_user),
                i64::from(p.camo),
                i64::from(p.spawn_grace),
            ],
            name: p.name.clone(),
        }
    }
    fn player(&self, id: u32) -> Player {
        Player {
            id,
            name: self.name.clone(),
            team: self.ints[0] as i8,
            unit: unraw(self.ints[1]),
            local_user: self.ints[2] as i16,
            camo: self.ints[3] as i16,
            spawn_grace: self.ints[4] as i16,
        }
    }
}

/// What the frame before left, which the next frame's deltas are against.
#[derive(Clone, Debug, Default)]
struct State {
    objects: BTreeMap<u32, QObject>,
    players: BTreeMap<u32, QPlayer>,
}

// ---- bytes -------------------------------------------------------------------

fn put(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}
fn put_z(out: &mut Vec<u8>, v: i64) {
    put(out, ((v << 1) ^ (v >> 63)) as u64);
}
fn put_f(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_v3(out: &mut Vec<u8>, v: [f32; 3]) {
    for x in v {
        put_f(out, x);
    }
}
fn put_opt3(out: &mut Vec<u8>, v: Option<[f32; 3]>) {
    match v {
        Some(v) => {
            out.push(1);
            put_v3(out, v);
        }
        None => out.push(0),
    }
}
fn put_deltas(out: &mut Vec<u8>, cur: &[i64], prev: &[i64]) {
    for (i, &c) in cur.iter().enumerate() {
        put_z(out, c.wrapping_sub(prev.get(i).copied().unwrap_or(0)));
    }
}

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn byte(&mut self) -> Result<u8> {
        let v = *self.b.get(self.at).context("state block is cut short")?;
        self.at += 1;
        Ok(v)
    }
    fn get(&mut self) -> Result<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        bail!("state block holds an overlong number")
    }
    fn get_z(&mut self) -> Result<i64> {
        let v = self.get()?;
        Ok(((v >> 1) as i64) ^ -((v & 1) as i64))
    }
    fn count(&mut self) -> Result<usize> {
        let n = self.get()?;
        ensure!(n <= MAX_COUNT, "state block holds a count of {n}");
        Ok(n as usize)
    }
    fn u32(&mut self) -> Result<u32> {
        let v = self.get()?;
        u32::try_from(v).context("state block holds a word past 32 bits")
    }
    fn f(&mut self) -> Result<f32> {
        let mut b = [0u8; 4];
        for x in &mut b {
            *x = self.byte()?;
        }
        Ok(f32::from_le_bytes(b))
    }
    fn v3(&mut self) -> Result<[f32; 3]> {
        Ok([self.f()?, self.f()?, self.f()?])
    }
    fn opt3(&mut self) -> Result<Option<[f32; 3]>> {
        Ok(match self.byte()? {
            0 => None,
            1 => Some(self.v3()?),
            b => bail!("state block holds an option byte {b}"),
        })
    }
    fn deltas(&mut self, cur: &mut [i64]) -> Result<()> {
        for c in cur.iter_mut() {
            *c = c.wrapping_add(self.get_z()?);
        }
        Ok(())
    }
    fn bytes(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.b.len()).context("state block is cut short")?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
}

// ---- frames ------------------------------------------------------------------

fn encode_frame(out: &mut Vec<u8>, frame: &Frame, state: &mut State) {
    let mut objects: Vec<&Object> = frame.objects.iter().collect();
    objects.sort_by_key(|o| o.id);
    objects.dedup_by_key(|o| o.id);
    let next: BTreeMap<u32, QObject> = objects.iter().map(|o| (o.id, QObject::of(o))).collect();
    let removed: Vec<u32> = state.objects.keys().filter(|id| !next.contains_key(id)).copied().collect();
    put(out, removed.len() as u64);
    for id in &removed {
        put(out, u64::from(*id));
    }
    let blank = QObject::default();
    let changed: Vec<(u32, &QObject, &QObject, u32)> = next
        .iter()
        .filter_map(|(&id, q)| match state.objects.get(&id) {
            Some(prev) => {
                let m = q.mask(prev);
                (m != 0).then_some((id, q, prev, m))
            }
            None => Some((id, q, &blank, q.mask(&blank))),
        })
        .collect();
    put(out, changed.len() as u64);
    for (id, q, prev, m) in changed {
        put(out, u64::from(id));
        put(out, u64::from(m));
        if m & G_HEAD != 0 {
            put_deltas(out, &q.head, &prev.head);
        }
        if m & G_POSE != 0 {
            put_deltas(out, &q.pose, &prev.pose);
        }
        if m & G_VELOCITY != 0 {
            put_deltas(out, &q.velocity, &prev.velocity);
        }
        if m & G_ANIM != 0 {
            put_deltas(out, &q.anim, &prev.anim);
        }
        if m & G_VITALITY != 0 {
            put_deltas(out, &q.vitality, &prev.vitality);
        }
        if m & G_UNIT != 0 {
            put_deltas(out, &q.unit, &prev.unit);
        }
        if m & G_PERMUTATIONS != 0 {
            put(out, q.permutations.len() as u64);
            out.extend_from_slice(&q.permutations);
        }
        if m & G_NODES != 0 {
            put(out, q.nodes.len() as u64);
            for (i, n) in q.nodes.iter().enumerate() {
                put_deltas(out, n, prev.nodes.get(i).map_or(&[][..], |p| &p[..]));
            }
        }
        if m & G_SPHERE != 0 {
            put_deltas(out, &q.sphere, &prev.sphere);
        }
    }
    state.objects = next;

    let mut players: Vec<&Player> = frame.players.iter().collect();
    players.sort_by_key(|p| p.id);
    players.dedup_by_key(|p| p.id);
    let next: BTreeMap<u32, QPlayer> = players.iter().map(|p| (p.id, QPlayer::of(p))).collect();
    let removed: Vec<u32> = state.players.keys().filter(|id| !next.contains_key(id)).copied().collect();
    put(out, removed.len() as u64);
    for id in &removed {
        put(out, u64::from(*id));
    }
    let blank = QPlayer::default();
    let changed: Vec<(u32, &QPlayer, &QPlayer, u32)> = next
        .iter()
        .filter_map(|(&id, q)| {
            let (prev, new) = state.players.get(&id).map_or((&blank, true), |p| (p, false));
            let m = (if q.ints != prev.ints { P_INTS } else { 0 }) | (if q.name != prev.name { P_NAME } else { 0 });
            (new || m != 0).then_some((id, q, prev, m))
        })
        .collect();
    put(out, changed.len() as u64);
    for (id, q, prev, m) in changed {
        put(out, u64::from(id));
        put(out, u64::from(m));
        if m & P_INTS != 0 {
            put_deltas(out, &q.ints, &prev.ints);
        }
        if m & P_NAME != 0 {
            put(out, q.name.len() as u64);
            out.extend_from_slice(q.name.as_bytes());
        }
    }
    state.players = next;

    put(out, frame.events.len() as u64);
    for e in &frame.events {
        encode_event(out, e);
    }
    put(out, frame.effects.len() as u64);
    for e in &frame.effects {
        put(out, u64::from(e.id));
        put(out, u64::from(e.tag));
        put(out, u64::from(e.object));
        put_opt3(out, e.position.map(qpos3));
        put_opt3(out, e.direction.map(qaxis3));
        put(out, e.seed);
    }
    put(out, frame.sounds.len() as u64);
    for s in &frame.sounds {
        put(out, u64::from(s.id));
        put(out, u64::from(s.tag));
        put(out, u64::from(s.seed));
        put_f(out, s.gain);
        put_f(out, s.pitch);
        put(out, u64::from(s.start));
        for w in s.source {
            put(out, u64::from(w));
        }
        put(out, u64::from(s.object));
        put_opt3(out, s.position.map(qpos3));
    }
}

fn encode_event(out: &mut Vec<u8>, e: &Event) {
    match e {
        Event::Deleted { id, object_kind, tag } => {
            out.push(0);
            put(out, u64::from(*id));
            out.push(*object_kind);
            put(out, u64::from(*tag));
        }
        Event::Damage {
            victim,
            victim_kind,
            victim_player,
            owner_player,
            owner_object,
            owner_team,
            code,
            effect,
            flags,
            body,
            shield,
            direction,
            origin,
            position,
        } => {
            out.push(1);
            put(out, u64::from(*victim));
            out.push(*victim_kind);
            put(out, u64::from(*victim_player));
            put(out, u64::from(*owner_player));
            put(out, u64::from(*owner_object));
            put_z(out, i64::from(*owner_team));
            out.push(*code);
            put(out, u64::from(*effect));
            put(out, u64::from(*flags));
            put_f(out, *body);
            put_f(out, *shield);
            put_v3(out, *direction);
            put_v3(out, *origin);
            put_opt3(out, *position);
        }
        Event::Kill { attacker, victim, code, victim_unit, attacker_unit, position, attacker_position } => {
            out.push(2);
            put(out, u64::from(*attacker));
            put(out, u64::from(*victim));
            out.push(*code);
            put(out, u64::from(*victim_unit));
            put(out, u64::from(*attacker_unit));
            put_opt3(out, *position);
            put_opt3(out, *attacker_position);
        }
        Event::ActorKilled { unit, character, killer, weapon } => {
            out.push(3);
            put(out, u64::from(*unit));
            put(out, u64::from(*character));
            put(out, u64::from(*killer));
            out.push(*weapon);
        }
    }
}

fn decode_event(c: &mut Cursor<'_>) -> Result<Event> {
    Ok(match c.byte()? {
        0 => Event::Deleted { id: c.u32()?, object_kind: c.byte()?, tag: c.u32()? },
        1 => Event::Damage {
            victim: c.u32()?,
            victim_kind: c.byte()?,
            victim_player: c.u32()?,
            owner_player: c.u32()?,
            owner_object: c.u32()?,
            owner_team: c.get_z()? as i16,
            code: c.byte()?,
            effect: c.u32()?,
            flags: c.u32()?,
            body: c.f()?,
            shield: c.f()?,
            direction: c.v3()?,
            origin: c.v3()?,
            position: c.opt3()?,
        },
        2 => Event::Kill {
            attacker: c.u32()?,
            victim: c.u32()?,
            code: c.byte()?,
            victim_unit: c.u32()?,
            attacker_unit: c.u32()?,
            position: c.opt3()?,
            attacker_position: c.opt3()?,
        },
        3 => Event::ActorKilled { unit: c.u32()?, character: c.u32()?, killer: c.u32()?, weapon: c.byte()? },
        k => bail!("state block holds an event of unknown kind {k}"),
    })
}

fn decode_frame(c: &mut Cursor<'_>, tick: u32, state: &mut State) -> Result<Frame> {
    for _ in 0..c.count()? {
        let id = c.u32()?;
        ensure!(state.objects.remove(&id).is_some(), "state block removes object {id:#x}, which is not there");
    }
    for _ in 0..c.count()? {
        let id = c.u32()?;
        let m = c.u32()?;
        ensure!(m >> 9 == 0, "state block holds unknown object groups {m:#x}");
        let q = state.objects.entry(id).or_default();
        if m & G_HEAD != 0 {
            c.deltas(&mut q.head)?;
        }
        if m & G_POSE != 0 {
            c.deltas(&mut q.pose)?;
        }
        if m & G_VELOCITY != 0 {
            c.deltas(&mut q.velocity)?;
        }
        if m & G_ANIM != 0 {
            c.deltas(&mut q.anim)?;
        }
        if m & G_VITALITY != 0 {
            c.deltas(&mut q.vitality)?;
        }
        if m & G_UNIT != 0 {
            c.deltas(&mut q.unit)?;
        }
        if m & G_PERMUTATIONS != 0 {
            let n = c.count()?;
            q.permutations = c.bytes(n)?.to_vec();
        }
        if m & G_NODES != 0 {
            let n = c.count()?;
            ensure!(n <= MAX_NODES, "state block holds an object of {n} nodes");
            q.nodes.resize(n, [0; 13]);
            for node in &mut q.nodes {
                c.deltas(node)?;
            }
        }
        if m & G_SPHERE != 0 {
            c.deltas(&mut q.sphere)?;
        }
    }
    for _ in 0..c.count()? {
        let id = c.u32()?;
        ensure!(state.players.remove(&id).is_some(), "state block removes player {id:#x}, which is not there");
    }
    for _ in 0..c.count()? {
        let id = c.u32()?;
        let m = c.u32()?;
        ensure!(m >> 2 == 0, "state block holds unknown player groups {m:#x}");
        let q = state.players.entry(id).or_default();
        if m & P_INTS != 0 {
            c.deltas(&mut q.ints)?;
        }
        if m & P_NAME != 0 {
            let n = c.count()?;
            q.name = String::from_utf8(c.bytes(n)?.to_vec()).context("state block holds a name that is not UTF-8")?;
        }
    }
    let events = (0..c.count()?).map(|_| decode_event(c)).collect::<Result<Vec<_>>>()?;
    let effects = (0..c.count()?)
        .map(|_| -> Result<EffectStart> {
            Ok(EffectStart {
                id: c.u32()?,
                tag: c.u32()?,
                object: c.u32()?,
                position: c.opt3()?,
                direction: c.opt3()?,
                seed: c.get()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let sounds = (0..c.count()?)
        .map(|_| -> Result<SoundStart> {
            let (id, tag, seed, gain, pitch, start) = (c.u32()?, c.u32()?, c.u32()?, c.f()?, c.f()?, c.u32()?);
            let mut source = [0u32; 17];
            for w in &mut source {
                *w = c.u32()?;
            }
            Ok(SoundStart { id, tag, seed, gain, pitch, start, source, object: c.u32()?, position: c.opt3()? })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Frame {
        tick,
        objects: state.objects.iter().map(|(&id, q)| q.object(id)).collect(),
        players: state.players.iter().map(|(&id, q)| q.player(id)).collect(),
        events,
        effects,
        sounds,
    })
}

// ---- blocks ------------------------------------------------------------------

/// Builds one block: a keyframe, then a delta for each tick after it.
#[derive(Default)]
pub struct BlockEncoder {
    first: u32,
    count: u32,
    body: Vec<u8>,
    state: State,
}

impl BlockEncoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Frames in the open block.
    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The open block is full: the next frame starts another.
    pub fn is_full(&self) -> bool {
        self.count >= BLOCK_TICKS
    }

    /// The tick the next frame must have.
    pub fn next_tick(&self) -> Option<u32> {
        (self.count > 0).then(|| self.first + self.count)
    }

    /// Add the frame of the tick after the last one. A full block refuses
    /// it: [`BlockEncoder::finish`] first.
    pub fn push(&mut self, frame: &Frame) -> Result<()> {
        ensure!(!self.is_full(), "a state block holds at most {BLOCK_TICKS} frames");
        if self.count == 0 {
            self.first = frame.tick;
            self.state = State::default();
        } else {
            ensure!(
                frame.tick == self.first + self.count,
                "state frame for tick {} follows tick {}",
                frame.tick,
                self.first + self.count - 1
            );
        }
        encode_frame(&mut self.body, frame, &mut self.state);
        self.count += 1;
        Ok(())
    }

    /// The open block's bytes (before compression), `None` when it is
    /// empty; the encoder starts the next block with a keyframe.
    pub fn finish(&mut self) -> Option<Vec<u8>> {
        if self.count == 0 {
            return None;
        }
        let mut out = Vec::with_capacity(9 + self.body.len());
        out.push(VERSION);
        out.extend_from_slice(&self.first.to_le_bytes());
        out.extend_from_slice(&self.count.to_le_bytes());
        out.append(&mut self.body);
        // The state stays: a held frame after the block ([`BlockEncoder::push_held`])
        // keys the next block from it.
        self.count = 0;
        Some(out)
    }

    /// The frame of tick `tick`, the tick after the last, holding the last
    /// frame's objects and players, with no events or starts: a tick whose
    /// state could not be read. At a block's start it is a keyframe of
    /// that state; with no frame before, an empty one.
    pub fn push_held(&mut self, tick: u32) -> Result<()> {
        if self.count == 0 {
            let held = Frame {
                tick,
                objects: self.state.objects.iter().map(|(&id, q)| q.object(id)).collect(),
                players: self.state.players.iter().map(|(&id, q)| q.player(id)).collect(),
                ..Default::default()
            };
            return self.push(&held);
        }
        ensure!(!self.is_full(), "a state block holds at most {BLOCK_TICKS} frames");
        ensure!(
            tick == self.first + self.count,
            "state frame for tick {tick} follows tick {}",
            self.first + self.count - 1
        );
        // No object or player removed or changed; no event or start.
        self.body.extend_from_slice(&[0; 7]);
        self.count += 1;
        Ok(())
    }
}

/// A block's ticks, read from its first nine bytes.
pub fn block_range(raw: &[u8]) -> Result<(u32, u32)> {
    ensure!(raw.len() >= 9, "state block is cut short");
    ensure!(raw[0] == VERSION, "state block of version {} is not version {VERSION}", raw[0]);
    let first = u32::from_le_bytes(raw[1..5].try_into()?);
    let count = u32::from_le_bytes(raw[5..9].try_into()?);
    ensure!((1..=BLOCK_TICKS).contains(&count), "state block holds {count} frames");
    Ok((first, count))
}

/// Every frame of a block, keyframe first.
pub fn decode_block(raw: &[u8]) -> Result<Vec<Frame>> {
    let (first, count) = block_range(raw)?;
    let mut c = Cursor { b: raw, at: 9 };
    let mut state = State::default();
    let mut frames = Vec::with_capacity(count as usize);
    for i in 0..count {
        frames.push(decode_frame(&mut c, first + i, &mut state).with_context(|| format!("state frame {}", first + i))?);
    }
    ensure!(c.at == raw.len(), "state block has {} bytes past its frames", raw.len() - c.at);
    Ok(frames)
}

#[cfg(test)]
mod tests;
