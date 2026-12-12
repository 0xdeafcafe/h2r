//! The touchdown, landing and fall-through rules the medal chain and the
//! charge tracker share (docs/live/superbounce/superbounce.md, "Charge,
//! crouch spots and landings"): the physics constants, [`touchdown`],
//! [`judge`] with its [`Pending`] window and [`through`].
//!
//! Everything here is pure. `superbounce_charge` re-exports it, so the
//! tracker and the mode keep their paths.

use superbounce::{Kind, Spot, Vec3};

/// The pair word of a primed player, as a signed number.
pub const PRIMED_WORD: i32 = -3;

/// Where an object's origin is in its body (`+0x64`): the point a
/// teleport places and the frame every spot's `stand` and `edge` heights
/// are in (the floor plus 0.01). Not the bounding sphere's centre at
/// `+0x30`, which a biped's bounds update keeps about 0.4 units over the
/// origin and which moves with its pose and facing.
pub const OBJECT_POSITION: u32 = guest_layout::Object::POSITION.offset;

/// Whether a level pair word is the primed one (-3).
pub fn primed(word: u32) -> bool {
    word as i32 == PRIMED_WORD
}

/// A primed body moving slower than this (units/s) counts a still tick.
pub const STILL_SPEED: f32 = 0.03;

/// Still ticks after which a primed body sleeps and its pair is rebuilt at
/// 0 (38 to 40 measured: docs/live/superbounce/superbounce.md, "Charge").
pub const SLEEP_TICKS: u32 = 38;

/// A touchdown within this distance (world units) of a strip's edge is
/// that strip's landing.
pub const LANDING_RADIUS: f32 = 0.5;

/// A landing whose launch reaches this (units/s up) bounced: the sim's
/// seam drops' `bounce_vz` default, one value for both
/// (`sim_bench::drops::BOUNCE_VZ`, 3.5: over a standing jump's 3.08,
/// under every measured bounce).
pub const BOUNCE_VZ: f32 = sim_bench::drops::BOUNCE_VZ;

/// A touchdown's launch is the best vertical speed of its tick and this
/// many after: the push can show a tick or two after the contact. The
/// sim's seam drops count the same window
/// (`sim_bench::drops::LAUNCH_TICKS`).
pub const LAUNCH_TICKS: u32 = sim_bench::drops::LAUNCH_TICKS;

// A hop on landing launches at a standing jump's speed: it must not read
// as a bounce.
const _: () = assert!(BOUNCE_VZ > bots::bounce_route::JUMP_VZ);

/// A body falling at least this fast (units/s, down negative) on the tick
/// before is touching down when it stops falling.
pub const TOUCHDOWN_VZ: f32 = -1.0;

/// It has stopped falling when its vertical speed is over this.
pub const LANDED_VZ: f32 = -0.5;

/// An origin this far (world units) under a strip's edge has gone through
/// its floor ([`through`]): deeper than any measured bounce's sink, 0.07
/// to 0.23 under the floor (docs/live/superbounce/superbounce.md, "Traces" and "The
/// touchdown tick"), so a real bounce's dip is never a fall through.
pub const SINK: f32 = 0.3;

/// A fall through the floor counts within this horizontal distance (world
/// units) of a strip's edge ([`through`]): the catch (0.1) and the
/// capsule's radius (0.175), rounded. The Zanzibar fall-through came down
/// 0.048 off its crease; the Ascension one over it.
pub const THROUGH_RADIUS: f32 = 0.3;

/// Gravity (units/s²), as the assist has it (`superbounce::speed::GRAVITY`).
pub const GRAVITY: f32 = superbounce::speed::GRAVITY;

/// What a landing came to, by its first failed test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LandingResult {
    /// The launch reached [`BOUNCE_VZ`]: by a strip, or primed anywhere.
    Bounce,
    /// The word was not -3 on the tick before.
    NotPrimed,
    /// The origin was outside the slot.
    Missed,
    /// The speed in was under the strip's need.
    TooSlow,
    /// Primed, in the slot, fast enough, and no bounce.
    NoBounce,
    /// Went through the seam's floor: primed, by the edge, and no launch
    /// ([`through`]). Filed on the tick the origin crossed, not at a
    /// window's close.
    Through,
}

/// A primed bounce no marked strip accounts for: none within
/// [`LANDING_RADIUS`], or the origin outside the catch of the one there
/// is. Where a seam the marks don't know launched, for harvesting
/// (`superbounce.state`'s `off_spot`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffSpot {
    /// The game tick of the touchdown, as [`Landing::tick`].
    pub tick: u32,
    /// The origin on the tick before touchdown, world units.
    pub at: Vec3,
    /// The edge of the bounce spot within [`LANDING_RADIUS`]: the marked
    /// strip the origin was outside the catch of, else the nearest scanned
    /// spot (`superbounce_mode` fills it from the whole scan); `None` with
    /// no spot that near.
    pub edge: Option<[Vec3; 2]>,
    /// The vertical speed in (units/s, positive): the fall to the strip's
    /// stand height counted by a strip, the tick before's alone off one.
    pub speed_in: f32,
    /// The launch (units/s up): the best of the touchdown tick and the
    /// [`LAUNCH_TICKS`] after.
    pub launch: f32,
}

/// The touchdown speed a strip needs (units/s): its measured `need`;
/// else, with a measured drop (`fall`) and no need, what that fall gives
/// on top of a standing jump's landing (`superbounce::speed::touchdown`);
/// else the one threshold every seam shares,
/// `superbounce::speed::BOUNCE_SPEED`. The game's spots carry the model's
/// `need` already (`superbounce::speed::apply`), so the speed model is
/// tuned in that one place.
pub fn need_of(spot: &Spot) -> f32 {
    if spot.need > 0.0 {
        return spot.need;
    }
    if spot.fall.is_finite() && spot.fall > 0.0 {
        return superbounce::speed::touchdown(spot.fall);
    }
    superbounce::speed::bounce_speed()
}

/// Where along `edge` (0 to 1) the point nearest `xy` is, horizontally.
pub fn segment_t_xy([a, b]: [Vec3; 2], xy: [f32; 2]) -> f32 {
    let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
    let len2 = ex * ex + ey * ey;
    if len2 > 0.0 {
        (((xy[0] - a[0]) * ex + (xy[1] - a[1]) * ey) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The horizontal distance from `xy` to the segment `edge`.
fn segment_distance_xy(edge: [Vec3; 2], xy: [f32; 2]) -> f32 {
    let [a, b] = edge;
    let t = segment_t_xy(edge, xy);
    (a[0] + t * (b[0] - a[0]) - xy[0]).hypot(a[1] + t * (b[1] - a[1]) - xy[1])
}

/// The horizontal distance from `xy` to a strip's edge segment.
pub fn edge_distance_xy(spot: &Spot, xy: [f32; 2]) -> f32 {
    segment_distance_xy(spot.edge, xy)
}

/// How far `xy` is outside a strip's catch, horizontally: 0 within
/// `superbounce::CATCH` of its edge, the hit side of the verdict.
pub fn slot_miss(spot: &Spot, xy: [f32; 2]) -> f32 {
    superbounce::catch_miss(spot.edge, xy)
}

pub fn distance(a: Vec3, b: Vec3) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// The height of `edge` at its point nearest `xy`, horizontally.
fn segment_height_xy(edge: [Vec3; 2], xy: [f32; 2]) -> f32 {
    let [a, b] = edge;
    a[2] + segment_t_xy(edge, xy) * (b[2] - a[2])
}

/// The 3D distance from `p` to the segment `edge`.
fn segment_distance(edge: [Vec3; 2], p: Vec3) -> f32 {
    let [a, b] = edge;
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if len2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    distance(p, [a[0] + t * ab[0], a[1] + t * ab[1], a[2] + t * ab[2]])
}

/// A landing's result, by the first failed test: `bounce` when the launch
/// (the best vertical speed of the touchdown tick and the [`LAUNCH_TICKS`]
/// after) reaches [`BOUNCE_VZ`], else `not primed` (the word on the tick
/// before was not -3), `missed` (the origin was outside the slot), `too
/// slow` (the speed in, positive, was under [`need_of`]), then `no
/// bounce`.
pub fn classify(
    spot: &Spot,
    word_before: Option<u32>,
    origin: Vec3,
    speed_in: f32,
    launch: f32,
) -> LandingResult {
    if launch >= BOUNCE_VZ {
        LandingResult::Bounce
    } else if !word_before.is_some_and(primed) {
        LandingResult::NotPrimed
    } else if slot_miss(spot, [origin[0], origin[1]]) > 0.0 {
        LandingResult::Missed
    } else if speed_in < need_of(spot) {
        LandingResult::TooSlow
    } else {
        LandingResult::NoBounce
    }
}

/// Whether a body touches down this tick: airborne and falling at
/// [`TOUCHDOWN_VZ`] or faster on the tick before (`was_airborne`,
/// `was_vz`), and now stopped falling ([`LANDED_VZ`]), launched, or on
/// the ground. Anywhere on the map; [`judge`] says what it came to once
/// its launch window closes.
pub fn touchdown(was_airborne: bool, was_vz: f32, airborne: bool, vz: f32) -> bool {
    was_airborne && was_vz <= TOUCHDOWN_VZ && (vz >= LANDED_VZ || !airborne)
}

/// Seconds a game tick lasts.
const TICK: f32 = 1.0 / 30.0;

/// The distance from a strip's edge to `at`, the origin on the tick before
/// a touchdown falling at `vz`: that origin is still up to one tick's fall
/// over where it lands, so that much height over the edge is not counted.
/// At 15 units/s and over the fall alone is [`LANDING_RADIUS`].
fn fall_distance(edge: [Vec3; 2], at: Vec3, vz: f32) -> f32 {
    let over = at[2] - segment_height_xy(edge, [at[0], at[1]]);
    let drop = over.clamp(0.0, (-vz).max(0.0) * TICK);
    segment_distance(edge, [at[0], at[1], at[2] - drop])
}

/// The index in `spots` of the strip a point at `at` is by: the nearest
/// bounce spot whose edge is within [`LANDING_RADIUS`].
pub fn landing_spot(spots: &[Spot], at: Vec3) -> Option<usize> {
    landing_spot_falling(spots, at, 0.0)
}

/// [`landing_spot`] for the tick before a touchdown falling at `vz`
/// (units/s, down negative), as [`judge`] takes it.
pub fn landing_spot_falling(spots: &[Spot], at: Vec3, vz: f32) -> Option<usize> {
    spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == Kind::Bounce)
        .map(|(i, s)| (i, fall_distance(s.edge, at, vz)))
        .filter(|(_, d)| *d <= LANDING_RADIUS)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// How many bounce spots have their edge within [`LANDING_RADIUS`] of `at`:
/// 1 by a single seam, more where strips meet (`bounce_model` keeps
/// it on a bounce's award, for the study of Monster Bounces).
pub fn strips_near(spots: &[Spot], at: Vec3) -> usize {
    strips_near_falling(spots, at, 0.0)
}

/// [`strips_near`] for the tick before a touchdown falling at `vz`
/// ([`landing_spot_falling`]).
pub fn strips_near_falling(spots: &[Spot], at: Vec3, vz: f32) -> usize {
    spots
        .iter()
        .filter(|s| s.kind == Kind::Bounce && fall_distance(s.edge, at, vz) <= LANDING_RADIUS)
        .count()
}

/// A touchdown whose launch is still being read: from the touchdown
/// tick through the [`LAUNCH_TICKS`] after, the best vertical speed is
/// kept, and [`judge`] files it when the window closes. The tracker and
/// the medal chain both hold one, so the HUD's verdict and the medals
/// agree.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pending {
    /// The level pair's word on the tick before touchdown.
    pub word_before: Option<u32>,
    /// The origin on the tick before touchdown, world units.
    pub at: Vec3,
    /// The vertical speed on the tick before touchdown (units/s, down
    /// negative).
    pub vz_before: f32,
    /// The touchdown's game tick.
    pub tick: u32,
    /// The best vertical speed seen so far (units/s up).
    pub launch: f32,
    /// Ticks seen after the touchdown tick.
    pub after: u32,
}

impl Pending {
    /// A touchdown on tick `tick` coming out at `vz`, after a tick at `at`
    /// with the word `word_before` and the vertical speed `vz_before`.
    pub fn new(word_before: Option<u32>, at: Vec3, vz_before: f32, tick: u32, vz: f32) -> Pending {
        Pending {
            word_before,
            at,
            vz_before,
            tick,
            launch: vz,
            after: 0,
        }
    }

    /// A tick after the touchdown at vertical speed `vz`: `true` once the
    /// window has closed.
    pub fn see(&mut self, vz: f32) -> bool {
        if vz.is_finite() {
            self.launch = self.launch.max(vz);
        }
        self.after += 1;
        self.after >= LAUNCH_TICKS
    }

    /// Whether the word on the tick before was -3.
    pub fn primed(&self) -> bool {
        self.word_before.is_some_and(primed)
    }
}

/// What a touchdown came to, once its launch window closed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judged {
    pub result: LandingResult,
    /// The index in `spots` of the strip it was by ([`landing_spot`]);
    /// `None` for a bounce off every marked strip.
    pub spot: Option<usize>,
    /// A primed bounce no marked strip accounts for ([`OffSpot`]).
    pub off_spot: Option<OffSpot>,
}

/// What the touchdown `p` came to. By a strip (the nearest bounce spot
/// whose edge is within [`LANDING_RADIUS`] of the origin on the tick
/// before), [`classify`] with the speed in counting the fall from there to
/// the strip's stand height. Off every strip, a primed launch reaching
/// [`BOUNCE_VZ`] is a bounce all the same; anything else is no landing
/// (`None`). A primed bounce off every strip, or by one with the origin
/// outside its catch, carries its [`OffSpot`].
pub fn judge(spots: &[Spot], p: &Pending) -> Option<Judged> {
    let xy = [p.at[0], p.at[1]];
    let off = |edge, speed_in| OffSpot {
        tick: p.tick,
        at: p.at,
        edge,
        speed_in,
        launch: p.launch,
    };
    match landing_spot_falling(spots, p.at, p.vz_before) {
        Some(i) => {
            let spot = &spots[i];
            let height = (p.at[2] - spot.stand[2]).max(0.0);
            let speed_in = (p.vz_before * p.vz_before + 2.0 * GRAVITY * height).sqrt();
            let result = classify(spot, p.word_before, p.at, speed_in, p.launch);
            let outside = slot_miss(spot, xy) > 0.0;
            Some(Judged {
                result,
                spot: Some(i),
                off_spot: (result == LandingResult::Bounce && p.primed() && outside)
                    .then(|| off(Some(spot.edge), speed_in)),
            })
        }
        None if p.primed() && p.launch >= BOUNCE_VZ => Some(Judged {
            result: LandingResult::Bounce,
            spot: None,
            off_spot: Some(off(None, -p.vz_before)),
        }),
        None => None,
    }
}

/// A fall through a strip's floor: a bounce attempt's result, as a
/// landing is ([`through`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Through {
    /// The index in `spots` of the strip.
    pub spot: usize,
    /// The strip's edge.
    pub edge: [Vec3; 2],
    /// The height the origin crossed: the edge's at its point nearest the
    /// origin, less [`SINK`].
    pub floor: f32,
    /// The origin the fall came in at: the open touchdown's (`pending`),
    /// else the tick before the crossing's.
    pub at: Vec3,
    /// The touchdown on the strip it follows, when one was open: the seam
    /// hit, whose verdict the fall through replaces.
    pub pending: Option<Pending>,
    /// The vertical speed in (units/s, positive): the fall at `at` carried
    /// down to the edge's height, as [`judge`] carries it.
    pub speed_in: f32,
}

impl Through {
    /// Whether `at` is still under the strip's floor, by its edge (within
    /// [`LANDING_RADIUS`]): a touchdown there is the body coming to rest
    /// in the fall through, not a landing of its own.
    pub fn under(&self, at: Vec3) -> bool {
        at[2] < self.floor && segment_distance(self.edge, at) <= LANDING_RADIUS
    }
}

/// Whether the origin went through a strip's floor this tick, from
/// `before` (the tick before's origin, vertical speed `vz_before` and word
/// `word_before`) to `now`, with the touchdown `pending` open and the
/// chain `live` (the tracker passes `false`; it has no chain). A Through
/// is all of:
///
/// - the origin crosses from at or above the edge's height less [`SINK`]
///   to below it, the height taken at the edge's point nearest `before`
///   horizontally;
/// - `before` is within [`THROUGH_RADIUS`] of that edge horizontally;
/// - moving down: `vz_before` at most [`TOUCHDOWN_VZ`], or a touchdown
///   by the strip (`pending` within [`LANDING_RADIUS`] of its edge) is
///   open;
/// - primed (the word -3 on the tick before, or on that touchdown's tick
///   before), or the chain live.
///
/// The nearest such strip, or `None`.
pub fn through(
    spots: &[Spot],
    before: Vec3,
    vz_before: f32,
    word_before: Option<u32>,
    now: Vec3,
    pending: Option<&Pending>,
    live: bool,
) -> Option<Through> {
    let xy = [before[0], before[1]];
    spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == Kind::Bounce)
        .filter_map(|(i, s)| {
            let d = segment_distance_xy(s.edge, xy);
            if d > THROUGH_RADIUS {
                return None;
            }
            let edge_z = segment_height_xy(s.edge, xy);
            let floor = edge_z - SINK;
            let crossed = before[2] >= floor && now[2] < floor;
            if !crossed {
                return None;
            }
            let hit = pending
                .filter(|p| fall_distance(s.edge, p.at, p.vz_before) <= LANDING_RADIUS)
                .copied();
            let down = vz_before <= TOUCHDOWN_VZ || hit.is_some();
            let primed_before = live
                || word_before.is_some_and(primed)
                || hit.is_some_and(|p| p.primed());
            if !(down && primed_before) {
                return None;
            }
            let (at, vz) = hit.map_or((before, vz_before), |p| (p.at, p.vz_before));
            let height = (at[2] - edge_z).max(0.0);
            let speed_in = (vz * vz + 2.0 * GRAVITY * height).sqrt();
            Some((
                d,
                Through {
                    spot: i,
                    edge: s.edge,
                    floor,
                    at,
                    pending: hit,
                    speed_in,
                },
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t)
}
