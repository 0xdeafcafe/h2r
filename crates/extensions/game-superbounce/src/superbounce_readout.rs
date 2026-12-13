//! The superbounce readout in the game (docs/tools/hud-kit/hud-kit.md, "The
//! superbounce readout"): `hud_kit_core`'s readout HUD, registered with
//! the HUD kit ([`crate::hud_kit`]) after the superbounce HUD and fed
//! each tick from [`superbounce_mode`](crate::superbounce_mode)'s state
//! through one adapter, [`view`].
//!
//! Everything it shows is drawn by Halo 2's own HUD: four rows of the
//! player's HUD definition right of the motion tracker, and three of the
//! game's navpoints. Which pieces show is the variant's
//! ([`crate::superbounce_options`]): a piece a variant turned off is left
//! out of the view.
//!
//! Why the last landing did not bounce ([`miss`]) is worked out here,
//! beside the tracker's verdict (`superbounce_charge::Landing`): the seam
//! is the one the landing was by, the distance is the origin's to its
//! edge, and the speed in is the fall speed on the tick before touchdown
//! (a short history of the state's, [`History`]) carried down to the
//! seam's height, as the tracker's own. The line holds
//! [`MISS_HOLD_TICKS`] against everything but a bounce and a worse miss,
//! then goes on the next real fall toward a seam, and at [`INFO_TICKS`]
//! ([`Info`]). Where the history says more, the line says what to change
//! ([`refine`]): short, long, left or right of the seam, or a drop outside
//! the window.
//!
//! A bounce says how fast it launched for a moment ([`Cheer`]), and while
//! the player's chain is live its count goes on the line
//! ([`live_chain`]).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use hud_kit_core::model::Values;
use hud_kit_core::views::superbounce::Medal;
use hud_kit_core::views::superbounce_guide as guide_marks;
use hud_kit_core::views::superbounce_readout::{
    self as rd, Fall, KindsRow, Launch, Miss, Next, Prime, Readout, Side, Speed, Steer, View,
};
use hud_kit_core::views::superbounce_segments::{self as segs, Segments};
use hud_kit_core::world::Pose;
use superbounce::rule::{DROP_MAX, DROP_MIN};
use superbounce::{Spot, Vec3};

use crate::bounce_model::landing::{LAUNCH_TICKS, landing_spot_falling};
use crate::hud_kit::{self, Handle};
use crate::superbounce_charge::{
    BOUNCE_VZ, Course, GRAVITY, Landing, LandingResult, TOUCHDOWN_VZ, edge_distance_xy, need_of,
};
use crate::superbounce_mode::{self as mode, METRES_PER_UNIT, State};
use crate::superbounce_options::{Options, TargetMode};
use crate::superbounce_second::Ranked;

/// The feature's id.
pub const FEATURE: &str = "superbounce-readout";

/// Ticks the miss line stays at most, while the player is alive: five
/// seconds.
pub const INFO_TICKS: u64 = 150;
/// Ticks the miss line holds: three seconds, time to read it while the
/// player is still moving. Only a bounce, or a worse miss (a fall
/// through, or one with a higher speed in), replaces it then; a hop, a
/// jump or a step off a kerb does not take it down.
pub const MISS_HOLD_TICKS: u64 = 90;
/// Ticks in a row with no state the line outlives: under a second. A
/// longer gap is the mode off.
pub const GAP_TICKS: u32 = 30;
/// Ticks of fall speed kept: over a second, more than the landing's
/// launch window.
pub const HISTORY: usize = 48;
/// Ticks the launch line holds the info row after a bounce: a second,
/// before the seams the flight can reach take it.
pub const LAUNCH_SHOWN_TICKS: u64 = 30;
/// Under this horizontal speed (world units a second) a landing has no
/// way of travel to be short or long of.
pub const SIDE_SPEED: f32 = 0.2;

/// A direction in the world (`dx`, `dy`) against the aim `yaw`: radians
/// clockwise from straight ahead, in (-pi, pi]. World yaw turns from +X
/// toward +Y, which is to the left.
pub fn against_aim(dx: f32, dy: f32, yaw: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let mut cw = (yaw - dy.atan2(dx)).rem_euclid(TAU);
    if cw > PI {
        cw -= TAU;
    }
    cw
}

/// The speed line's motion for `s`: the horizontal speed and its way
/// against the aim, and the fall speed while airborne and falling.
pub fn speed(s: &State) -> Option<Speed> {
    let v = s.velocity?;
    let down = (s.airborne && v[2] < 0.0).then(|| -v[2] * METRES_PER_UNIT);
    Some(Speed {
        heading: against_aim(v[0], v[1], s.yaw.unwrap_or(0.0)),
        across: v[0].hypot(v[1]) * METRES_PER_UNIT,
        down,
    })
}

/// The drop bar's fill: the predictor's drop from the apex against the
/// bounce rule's 3.35 to 3.60 window. No touchdown-speed test remains.
fn drop_fill(s: &State) -> f32 {
    rd::window(
        s.phase.and_then(|p| p.drop).unwrap_or(f32::NAN),
        [superbounce::rule::DROP_MIN, superbounce::rule::DROP_MAX],
    )
}

/// How far a drop of `drop` world units is outside the drop window, in
/// metres: over it positive, under it negative, 0 inside.
pub fn off_window(drop: f32) -> f32 {
    ((drop - DROP_MAX).max(0.0) - (DROP_MIN - drop).max(0.0)) * METRES_PER_UNIT
}

/// The count of the first local player's chain while it is live, by the
/// slot of their last award.
pub fn live_chain(s: &State) -> Option<u32> {
    let slot = s
        .medals
        .recent
        .iter()
        .rev()
        .find(|a| a.user == Some(0))?
        .slot;
    s.medals
        .players
        .iter()
        .find(|(p, r)| *p == slot && r.live && r.chain >= 1)
        .map(|(_, r)| r.chain)
}

/// A crouch can cancel the charge before the pair word changes. A launch
/// can likewise precede the award by several ticks, with the word still set.
fn charged(s: &State) -> bool {
    s.primed()
        && s.charge
            .is_none_or(|c| c.phase == mode::ChargePhase::Primed)
        && mode::lost(s).is_none()
}

fn launching(s: &State) -> bool {
    s.vz.or_else(|| s.velocity.map(|v| v[2]))
        .is_some_and(|vz| vz >= BOUNCE_VZ)
}

fn stale_crouch_hint(s: &State, m: Miss) -> bool {
    m == Miss::NotPrimed && (s.charge.is_some() || s.verb.is_some() || s.primed())
}

fn predicted_drop(s: &State) -> Option<f32> {
    if !s.airborne || !charged(s) || launching(s) {
        return None;
    }
    s.phase?.drop.filter(|d| d.is_finite() && *d >= 0.0)
}

/// Only the approach to the first bounce needs charge guidance. Leave
/// takeoff timing to the guide and the low-charge warning to the prompt.
fn prime(s: &State, o: Options, chain: Option<u32>) -> Option<Prime> {
    if !charged(s) || launching(s) || chain.is_some() || s.second.iter().any(Option::is_some) {
        return None;
    }
    if s.airborne
        || !o.alignment
        || s.verb.is_some()
        || (o.approach_guide && s.guide.is_some_and(|g| g.cue.is_some()))
    {
        return Some(Prime::Ready);
    }
    Some(match s.nav_target {
        Some(n) if n.kind == mode::NavKind::Strip && n.fall.is_finite() && n.fall > 0.0 => {
            Prime::TargetDrop(n.fall * METRES_PER_UNIT)
        }
        _ => Prime::LineUp,
    })
}

/// In a primed fall, the drop from the apex and the deciding landing's
/// distance to its floor polygon's nearest edge, in metres. Outside the
/// window it says by how much, but not in a live chain's flight, whose
/// next bounce goes by the speed the seam needs.
pub fn air(s: &State) -> Option<rd::Air> {
    let drop = predicted_drop(s)?;
    let p = s.phase?;
    Some(rd::Air {
        drop: drop * METRES_PER_UNIT,
        edge: p
            .edge
            .filter(|e| e.is_finite() && *e >= 0.0)
            .map(|e| e * METRES_PER_UNIT),
        off: if live_chain(s).is_some() {
            0.0
        } else {
            off_window(drop)
        },
    })
}

/// The fall row for `s`: while airborne with a predicted landing, the
/// drop bar and the coasting landing against the seam's landing point
/// (`Predicted::aim`): off the seam and out of the assist's reach
/// (`Course::Miss`), out of reach, with no arrow; off it and fixable, the
/// way from it to the point against the aim, and how far; caught and
/// coming down still or against the seam's drift, the way to drift; else
/// caught.
pub fn fall(s: &State) -> Option<Fall> {
    let p = s.landing.filter(|_| s.airborne)?;
    let yaw = s.yaw.unwrap_or(0.0);
    let steer = if p.miss() > 0.0 && p.verdict == Course::Miss {
        Steer::OutOfReach
    } else if p.miss() > 0.0 {
        let (dx, dy) = (p.aim[0] - p.at[0], p.aim[1] - p.at[1]);
        Steer::Off {
            heading: against_aim(dx, dy, yaw),
            metres: dx.hypot(dy) * METRES_PER_UNIT,
        }
    } else if p.wants_drift() {
        Steer::Drift {
            heading: against_aim(p.drift[0], p.drift[1], yaw),
        }
    } else {
        Steer::OnSeam
    };
    Some(Fall {
        window: drop_fill(s),
        steer,
    })
}

/// The fall row for the second bounce's best seam `r`: the drop bar and
/// the line-up as [`fall`]'s: off the seam, the way to steer against the
/// aim `yaw` and how far; caught and wanting its drift, the way to drift;
/// else caught.
pub fn line_up(r: &Ranked, yaw: f32, drop: Option<f32>) -> Fall {
    Fall {
        window: rd::window(
            drop.unwrap_or(f32::NAN),
            [superbounce::rule::DROP_MIN, superbounce::rule::DROP_MAX],
        ),
        steer: if !r.caught {
            Steer::Off {
                heading: against_aim(r.steer[0], r.steer[1], yaw),
                metres: r.steer[0].hypot(r.steer[1]) * METRES_PER_UNIT,
            }
        } else if crate::superbounce_assist::wants_drift(r.drift, r.across) {
            Steer::Drift {
                heading: against_aim(r.drift[0], r.drift[1], yaw),
            }
        } else {
            Steer::OnSeam
        },
    }
}

/// The ranked line's seams for `s`: each ranked seam's bearing against
/// the aim and its distance in metres.
pub fn next(s: &State) -> [Option<Next>; rd::NEXT] {
    let yaw = s.yaw.unwrap_or(0.0);
    s.second.map(|r| {
        let (r, p) = (r?, s.position?);
        Some(Next {
            heading: against_aim(r.at[0] - p[0], r.at[1] - p[1], yaw),
            metres: r.distance * METRES_PER_UNIT,
        })
    })
}

/// The readout's name for a target mode.
pub fn kinds(m: TargetMode) -> rd::Kinds {
    match m {
        TargetMode::Common => rd::Kinds::Common,
        TargetMode::Likely => rd::Kinds::Likely,
        TargetMode::All => rd::Kinds::All,
    }
}

/// The flashlight's glyph for the layout in force, from the ghost's
/// button (`superbounce_ghost::current_button`, read from the profile's
/// layout each pad tick): B is the ghost's only on Bumper Jumper, whose
/// flashlight is X; every other layout's is White.
pub fn flashlight_glyph(ghost_button: u8) -> char {
    if ghost_button == crate::superbounce_ghost::BUTTON_BUMPER_JUMPER {
        rd::FLASHLIGHT_BUMPER_JUMPER
    } else {
        rd::FLASHLIGHT
    }
}

/// The map is scanned and has a spot: the segments and the targets row
/// show.
fn ready(s: &State) -> bool {
    matches!(s.scan, mode::ScanState::Ready) && s.bounce + s.crouch > 0
}

/// The targets row for `s`: the kinds in effect `mode`
/// (`superbounce_targets::mode`, else the variant's option), the `count`
/// of seams of them on the map (`superbounce_targets::current`), the
/// flashlight's glyph `button`, and the tick of a switch the state still
/// carries, `since` ([`SwitchFlash`]). Shown whenever the map is scanned
/// and has a spot, whatever the variant's options: it answers the
/// player's own press.
pub fn kinds_row(
    s: &State,
    mode: TargetMode,
    count: usize,
    button: char,
    since: Option<u32>,
) -> Option<KindsRow> {
    ready(s).then(|| KindsRow {
        kinds: kinds(mode),
        count,
        button,
        switched: since,
    })
}

/// The start of the targets row's flash: the tick a switch first showed
/// in the state (`State::switched`, set for
/// `superbounce_targets::SWITCHED_TICKS` after a double tap).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SwitchFlash {
    last: Option<TargetMode>,
    since: u32,
}

impl SwitchFlash {
    /// One tick, the game's `tick`: the flash's start while the state
    /// carries a switch, `None` otherwise. A new switch (another mode)
    /// starts it again.
    pub fn step(&mut self, switched: Option<TargetMode>, tick: u32) -> Option<u32> {
        if switched.is_some() && switched != self.last {
            self.since = tick;
        }
        self.last = switched;
        switched.map(|_| self.since)
    }
}

/// Half the angle, either side of the aim, a seam's navpoint is kept
/// within: 40 degrees.
pub const TARGET_CONE: f32 = 40.0 * std::f32::consts::PI / 180.0;

/// The mode's target navpoints for `s` that are within [`TARGET_CONE`] of
/// the aim. The game clamps an off-screen navpoint to the edge of its
/// waypoint area, where its arrow lands on the tracker, the readout or the
/// score plate; one behind or to the side is cleared instead. With no
/// position or aim known, all are kept.
pub fn ahead(s: &State) -> [Option<crate::superbounce_targets::Mark>; 2] {
    s.marks.targets.map(|m| {
        let m = m?;
        let (Some(p), Some(yaw)) = (s.position, s.yaw) else {
            return Some(m);
        };
        (against_aim(m.at[0] - p[0], m.at[1] - p[1], yaw).abs() <= TARGET_CONE).then_some(m)
    })
}

/// The readout's [`View`] of the mode's state `s` under the variant's
/// options `o`, with the miss line `info`.
///
/// - The speed line: [`speed`], with `velocity`.
/// - The fall row: in the flight after a bounce the best ranked seam's
///   ([`line_up`]), else [`fall`]; with `alignment`.
/// - The targets header: [`prime`] until launch or loss.
/// - The info row: the live fall, target drop or last miss.
/// - The ranked line: [`next`], the state's `second` (which the mode
///   leaves empty with `second_bounce` off).
/// - The launch line: not the state's; the runtime adds it ([`Cheer`]).
/// - The chain's count: [`live_chain`], with `miss_info`.
/// - The targets row: not the state's; the runtime adds it
///   ([`kinds_row`]).
/// - The navpoints: the mode's marks (`superbounce_targets::Marks`), each
///   with its distance in metres.
/// - The approach guide: the state's `guide`, with `approach_guide`. On
///   the ground its jump cue is the box's label; in a fall its verdict is.
///   No label shows its chance.
/// - The charge segments: [`segments`], with `charge_segments`.
pub fn view(s: &State, o: Options, info: Option<Miss>) -> View {
    let metres =
        |m: Option<crate::superbounce_targets::Mark>| m.map(|m| m.distance * METRES_PER_UNIT);
    let chain = live_chain(s);
    View {
        focus: None,
        prime: prime(s, o, chain),
        speed: speed(s).filter(|_| o.velocity),
        fall: s.second[0]
            .map(|r| line_up(&r, s.yaw.unwrap_or(0.0), s.phase.and_then(|p| p.drop)))
            .or_else(|| fall(s))
            .filter(|_| o.alignment),
        info: info.filter(|m| o.miss_info && !stale_crouch_hint(s, *m)),
        air: air(s).filter(|_| o.alignment),
        next: next(s),
        launch: None,
        chain: chain.filter(|_| o.miss_info),
        kinds: None,
        tag: metres(s.marks.tag),
        targets: ahead(s).map(metres),
        guide: s.guide.filter(|_| o.approach_guide).map(|g| g.view()),
        segments: segments(s).filter(|_| o.charge_segments),
    }
}

/// Player-relative guidance in the space above the rider. The steering
/// arrow is the correction from the predicted landing, not the position
/// of the seam relative to the camera.
fn pogo_focus(s: &State, o: Options, v: &View) -> Option<rd::Focus> {
    use rd::Focus;
    if !o.approach_guide || launching(s) {
        return None;
    }
    let primed = charged(s);
    if s.airborne {
        if !primed || !o.alignment {
            return None;
        }
        if let Some(fall) = v.fall {
            return Some(Focus::Steering(fall.steer));
        }
        if let Some(g) = s.guide
            && let Some(at) = g.pipper()
        {
            if g.caught() {
                return Some(Focus::Steering(Steer::OnSeam));
            }
            let dx = g.seam.point[0] - at[0];
            let dy = g.seam.point[1] - at[1];
            return Some(Focus::Steering(Steer::Off {
                heading: against_aim(dx, dy, s.yaw?),
                metres: dx.hypot(dy) * METRES_PER_UNIT,
            }));
        }
        return v.air?.edge.map(Focus::Edge);
    }
    if !primed {
        match s.charge.map(|c| c.phase) {
            Some(mode::ChargePhase::Under) => return Some(Focus::Action("Release crouch")),
            Some(mode::ChargePhase::Held) => return Some(Focus::Action("Walk out")),
            _ => {}
        }
    } else if let Some(cue) = v.guide.and_then(|g| g.cue) {
        return Some(Focus::Jump(cue));
    }
    let n = s.nav_target?;
    let at = s.navpoint.unwrap_or(n.at);
    let label = match (primed, n.kind) {
        (false, mode::NavKind::Crouch) if n.distance < 0.3 => {
            return Some(Focus::Action("Crouch"));
        }
        (false, mode::NavKind::Crouch) => "Prime",
        (true, mode::NavKind::Strip) if at != n.at => "Run-up",
        (true, mode::NavKind::Strip) => "Seam",
        _ => return None,
    };
    let pos = s.position?;
    let heading = mode::bearing(pos, s.yaw?, [at; 2])?;
    let metres = (at[0] - pos[0]).hypot(at[1] - pos[1]).hypot(at[2] - pos[2]) * METRES_PER_UNIT;
    metres.is_finite().then_some(Focus::Target {
        label,
        heading,
        metres,
    })
}

/// The charge segments for `s` (docs/tools/hud-kit/hud-kit.md, "The charge
/// segments"): the mode's charge as its stage and how many are lit,
/// once the map is scanned and has a spot; `None`, hidden, before that
/// and on a map with none. In the air too: primed is worth seeing on the
/// way down.
pub fn segments(s: &State) -> Option<Segments> {
    ready(s).then(|| segs::segments(crate::superbounce_hud::charge(s)))
}

/// The approach guide's marks' poses for `s` under `o`: each of
/// `guide_marks::MARKS` with its pose, `None` for one with nothing to
/// lie on.
pub fn guide_poses(
    s: &State,
    o: Options,
) -> [(&'static str, Option<Pose>); guide_marks::MARKS.len()] {
    let poses = s
        .guide
        .filter(|_| o.approach_guide)
        .map(|g| guide_marks::poses(&g.layout()))
        .unwrap_or_default();
    guide_marks::MARKS.map(|id| (id, poses.iter().find(|(i, _)| *i == id).map(|(_, p)| *p)))
}

/// `hudg` `waypoint_bottom_inset` (`+0xf0`,
/// `crates/formats/tag-defs-data/defs/hudg.txt`): how far the waypoint area's
/// bottom is moved in from the safe bounds.
pub const HUDG_WAYPOINT_BOTTOM_INSET: u32 = 0xf0;
/// The bottom inset with the mode on, in the HUD's 480-high frame: the
/// area's bottom clears the motion tracker, the speed row and the score
/// plate (y 376 and down), so the one target arrow the game clamps to the
/// edge ([`ahead`]) sits above them.
pub const WAYPOINT_BOTTOM_INSET: f32 = 80.0;

/// The inset to write for a `hudg` that holds `cur` with `orig` the map's
/// own: the mode's ([`WAYPOINT_BOTTOM_INSET`], never lowering the map's)
/// while `on`, else the map's.
pub fn waypoint_inset(orig: f32, on: bool) -> f32 {
    if on {
        orig.max(WAYPOINT_BOTTOM_INSET)
    } else {
        orig
    }
}

/// The `hudg` last seen, the map's own bottom inset, and the value this
/// wrote there.
static INSET: Mutex<Option<(u32, f32, f32)>> = Mutex::new(None);

/// Keeps the loaded `hudg`'s waypoint bottom inset at [`waypoint_inset`]
/// for the mode `on` or off, each tick. The map's own value is read once
/// per `hudg` and put back when the mode goes off. A map with no `hudg`
/// loaded is left alone.
pub fn keep_waypoint_inset(mem: &mut dyn guest_layout::memory::GuestMemory, on: bool) {
    let Some(h) = mem
        .u32(guest_layout::points::HUD_GLOBALS_TAG.base)
        .ok()
        .filter(|&h| h != 0)
    else {
        return;
    };
    let at = h.wrapping_add(HUDG_WAYPOINT_BOTTOM_INSET);
    let Ok(cur) = mem.f32(at) else {
        return;
    };
    let mut seen = lock(&INSET);
    let orig = match *seen {
        // The value this wrote: the map's is still the one kept.
        Some((addr, orig, wrote)) if addr == h && cur == wrote => orig,
        _ => cur,
    };
    let want = waypoint_inset(orig, on);
    if cur != want && mem.set_f32(at, want).is_err() {
        return;
    }
    *seen = Some((h, orig, want));
}

/// The values with the mode off: every element hidden.
pub fn hidden() -> Values {
    rd::values(&View::default())
}

/// The fall speed of the last ticks, by game tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    ticks: VecDeque<Sample>,
}

/// One tick of the [`History`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    tick: u32,
    vz: f32,
    /// Horizontal velocity, world units a second.
    across: Option<[f32; 2]>,
    /// The primed fall's drop from the apex, world units.
    drop: Option<f32>,
}

impl History {
    /// Keeps `vz` (world units a second, up positive) for `tick`; the
    /// oldest go past [`HISTORY`]. A tick not after the last (a new game)
    /// starts the history again.
    pub fn push(&mut self, tick: u32, vz: f32) {
        if self.ticks.back().is_some_and(|t| t.tick >= tick) {
            self.ticks.clear();
        }
        self.ticks.push_back(Sample {
            tick,
            vz,
            across: None,
            drop: None,
        });
        while self.ticks.len() > HISTORY {
            self.ticks.pop_front();
        }
    }

    /// Adds the horizontal velocity and the primed fall's drop to the last
    /// tick pushed.
    pub fn note(&mut self, across: Option<[f32; 2]>, drop: Option<f32>) {
        if let Some(t) = self.ticks.back_mut() {
            t.across = across;
            t.drop = drop;
        }
    }

    fn sample_before(&self, touchdown: u32) -> Option<&Sample> {
        let want = touchdown.checked_sub(1)?;
        self.ticks.iter().find(|t| t.tick == want)
    }

    /// The vertical speed on the tick before `touchdown`.
    pub fn before(&self, touchdown: u32) -> Option<f32> {
        self.sample_before(touchdown).map(|t| t.vz)
    }

    /// The horizontal velocity on the tick before `touchdown`.
    pub fn across_before(&self, touchdown: u32) -> Option<[f32; 2]> {
        self.sample_before(touchdown).and_then(|t| t.across)
    }

    /// The fall's drop on the tick before `touchdown`.
    pub fn drop_before(&self, touchdown: u32) -> Option<f32> {
        self.sample_before(touchdown).and_then(|t| t.drop)
    }

    /// The highest vertical speed from tick `from` on.
    pub fn peak_since(&self, from: u32) -> Option<f32> {
        self.ticks
            .iter()
            .filter(|t| t.tick >= from)
            .map(|t| t.vz)
            .reduce(f32::max)
    }

    pub fn clear(&mut self) {
        self.ticks.clear();
    }
}

/// The speed in (world units a second, positive) of a touchdown whose
/// origin was at height `from` with vertical speed `vz_before` on the
/// tick before, onto a seam at height `to`: the fall carried down under
/// gravity, as `superbounce_charge::strip_landing`'s.
pub fn speed_in(vz_before: f32, from: f32, to: f32) -> f32 {
    let height = (from - to).max(0.0);
    (vz_before * vz_before + 2.0 * GRAVITY * height).sqrt()
}

/// The seam a landing at `at` was by, as the tracker picks it for a fall at
/// `vz` on the tick before touchdown.
fn seam_of(spots: &[Spot], at: Vec3, vz: Option<f32>) -> Option<usize> {
    landing_spot_falling(spots, at, vz.unwrap_or(0.0))
}

/// Why `landing` did not bounce, with its numbers in metres and metres a
/// second: by the seam of `spots` it was by
/// (`bounce_model::landing::landing_spot_falling`), with the vertical speed
/// `vz_before` on the tick before. `None` for a bounce, and when the seam
/// or a speed the line needs is not known.
pub fn miss(landing: &Landing, spots: &[Spot], vz_before: Option<f32>) -> Option<Miss> {
    let spot = || seam_of(spots, landing.at, vz_before).map(|i| &spots[i]);
    let had =
        |s: &Spot| vz_before.map(|vz| speed_in(vz, landing.at[2], s.stand[2]) * METRES_PER_UNIT);
    match landing.result {
        LandingResult::Bounce => None,
        LandingResult::NotPrimed => Some(Miss::NotPrimed),
        LandingResult::Missed => {
            let s = spot()?;
            Some(Miss::Missed {
                by: edge_distance_xy(s, [landing.at[0], landing.at[1]]) * METRES_PER_UNIT,
                side: None,
            })
        }
        LandingResult::TooSlow => {
            let s = spot()?;
            Some(Miss::TooSlow {
                had: had(s)?,
                need: need_of(s) * METRES_PER_UNIT,
            })
        }
        LandingResult::NoBounce => Some(Miss::NoBounce { had: had(spot()?)? }),
        LandingResult::Through => Some(Miss::Through { had: had(spot()?)? }),
    }
}

/// Where a landing at `at` came down against `edge`, travelling `across`:
/// short of it or long past it where the seam was mostly ahead or behind,
/// else left or right of it.
pub fn side(at: [f32; 2], edge: [[f32; 3]; 2], across: [f32; 2]) -> Option<Side> {
    let speed = across[0].hypot(across[1]);
    if !speed.is_finite() || speed < SIDE_SPEED {
        return None;
    }
    let [a, b] = edge;
    let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
    let len2 = ex * ex + ey * ey;
    let t = if len2 > 0.0 {
        (((at[0] - a[0]) * ex + (at[1] - a[1]) * ey) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    // From the landing to the edge's nearest point.
    let (dx, dy) = (a[0] + t * ex - at[0], a[1] + t * ey - at[1]);
    let ahead = (dx * across[0] + dy * across[1]) / speed;
    let left = (across[0] * dy - across[1] * dx) / speed;
    Some(if ahead.abs() >= left.abs() {
        if ahead > 0.0 { Side::Short } else { Side::Long }
    } else if left > 0.0 {
        // The seam is to the left, so the landing was right of it.
        Side::Right
    } else {
        Side::Left
    })
}

/// `m` with what the history adds: the side a landing off the seam was
/// on, from the horizontal velocity `across`; and a drop outside the
/// window, from the fall's `drop` (world units), for a landing on the seam
/// with no bounce (either way) or too slow (under it only: over it, more
/// height is not the fault).
pub fn refine(
    m: Miss,
    landing: &Landing,
    spots: &[Spot],
    vz: Option<f32>,
    across: Option<[f32; 2]>,
    drop: Option<f32>,
) -> Miss {
    let off = drop.filter(|d| d.is_finite()).map_or(0.0, off_window);
    match m {
        Miss::Missed { by, .. } => Miss::Missed {
            by,
            side: seam_of(spots, landing.at, vz)
                .zip(across)
                .and_then(|(i, v)| side([landing.at[0], landing.at[1]], spots[i].edge, v)),
        },
        Miss::TooSlow { had, .. } if off < 0.0 => Miss::TooLow { had, by: -off },
        Miss::NoBounce { had } if off < 0.0 => Miss::TooLow { had, by: -off },
        Miss::NoBounce { had } if off > 0.0 => Miss::TooHigh { had, by: off },
        other => other,
    }
}

/// The launch line, tick to tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cheer {
    /// The last award seen; `None` before the first state, whose awards are
    /// not news.
    seq: Option<u64>,
    /// The line, and the readout's tick it went up.
    shown: Option<(Launch, u64)>,
}

impl Cheer {
    /// One tick, the readout's `now`th. A new bounce of the first local
    /// player's puts its launch up for [`LAUNCH_SHOWN_TICKS`]: the highest
    /// vertical speed of `history` over its launch window, and whether it
    /// earned the Monster Bounce. A Bounced takes the line down.
    pub fn step(&mut self, s: &State, now: u64, history: &History) -> Option<Launch> {
        let last = s.medals.recent.last().map_or(0, |a| a.seq);
        // The awards start again at a new game.
        if self.seq.is_some_and(|seq| last < seq) {
            *self = Cheer {
                seq: Some(0),
                shown: None,
            };
        }
        if let Some(seq) = self.seq
            && let Some(a) = s
                .medals
                .recent
                .iter()
                .rev()
                .find(|a| a.seq > seq && a.user == Some(0))
        {
            let from = a.tick.saturating_sub(LAUNCH_TICKS + 1);
            self.shown = history
                .peak_since(from)
                .filter(|v| *v > 0.0 && a.medals.contains(&Medal::Superbounce))
                .map(|v| {
                    let launch = Launch {
                        speed: v * METRES_PER_UNIT,
                        monster: a.medals.contains(&Medal::Monster),
                    };
                    (launch, now)
                });
        }
        self.seq = Some(last);
        self.shown = self
            .shown
            .filter(|(_, at)| now.saturating_sub(*at) < LAUNCH_SHOWN_TICKS);
        self.shown.map(|(l, _)| l)
    }
}

/// The speed in a miss line carries, metres a second; 0 for one with none.
fn speed_in_of(m: &Miss) -> f32 {
    match *m {
        Miss::TooSlow { had, .. }
        | Miss::TooHigh { had, .. }
        | Miss::TooLow { had, .. }
        | Miss::NoBounce { had }
        | Miss::Through { had } => had,
        _ => 0.0,
    }
}

/// Whether a miss line ranks worst: a fall through the seam's floor.
fn worst(m: &Miss) -> bool {
    matches!(m, Miss::Through { .. })
}

/// Whether a new miss `new` takes the place of the line `old`, up `age`
/// ticks: a fall through replaces any other line and no other line
/// replaces it (only a bounce takes it down); within [`MISS_HOLD_TICKS`]
/// a miss of the same rank replaces it only with a higher speed in, and
/// after the hold any does.
pub fn replaces(new: &Miss, old: &Miss, age: u64) -> bool {
    match (worst(new), worst(old)) {
        (true, false) => true,
        (false, true) => false,
        _ => age >= MISS_HOLD_TICKS || speed_in_of(new) > speed_in_of(old),
    }
}

/// A real new fall toward a seam: airborne, falling at
/// `superbounce_charge::TOUCHDOWN_VZ` or faster, with a predicted
/// landing. Rising, or drifting down slower, is not one, whatever the
/// prediction.
pub fn falling_to_seam(s: &State) -> bool {
    s.airborne && s.vz.is_some_and(|vz| vz <= TOUCHDOWN_VZ) && s.landing.is_some()
}

/// The miss line, tick to tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    /// The state has been seen once: the landing it held then is not
    /// news.
    seen: bool,
    /// The last landing seen, whole: a fall through can follow a
    /// touchdown with that touchdown's tick.
    landing: Option<Landing>,
    /// The line, and the ticks it has been up while the player was alive.
    shown: Option<(Miss, u64)>,
    /// The readout's tick of the last step.
    last: Option<u64>,
    /// Ticks in a row with no state ([`Info::absent`]).
    gap: u32,
}

impl Info {
    /// One tick, the readout's `now`th. A landing filed since the last
    /// tick: a bounce takes the line down; a miss `miss` can give a line
    /// for puts it up unless the line shown holds against it
    /// ([`replaces`]); a landing with no line to give (no seam by it, no
    /// speed history) leaves the line as it is. After [`MISS_HOLD_TICKS`]
    /// a real new fall toward a seam ([`falling_to_seam`]) takes it down,
    /// and at [`INFO_TICKS`] it goes. Between lives (no position) its
    /// clock stops, so it stays through the respawn countdown, when the
    /// player reads it. A state with no landing after one (a new game,
    /// the mode off and on) starts again. The line to show.
    pub fn step(
        &mut self,
        s: &State,
        now: u64,
        miss: impl FnOnce(&Landing) -> Option<Miss>,
    ) -> Option<Miss> {
        if s.last_landing.is_none() && self.landing.is_some() {
            *self = Info::default();
        }
        self.gap = 0;
        let dt = self.last.map_or(0, |l| now.saturating_sub(l));
        self.last = Some(now);
        if s.position.is_some()
            && let Some((_, age)) = &mut self.shown
        {
            *age = age.saturating_add(dt);
        }
        let landing = s.last_landing;
        if let Some(l) = landing.filter(|l| self.seen && Some(*l) != self.landing) {
            if l.result == LandingResult::Bounce {
                self.shown = None;
            } else if let Some(new) = miss(&l)
                && self
                    .shown
                    .is_none_or(|(old, age)| replaces(&new, &old, age))
            {
                self.shown = Some((new, 0));
            }
        } else if self.shown.is_some_and(|(_, age)| age >= MISS_HOLD_TICKS) && falling_to_seam(s) {
            self.shown = None;
        }
        self.seen = true;
        if landing.is_some() {
            self.landing = landing;
        }
        // A recipe step supersedes the old crouch instruction permanently,
        // including if the new charge is lost within the miss hold.
        if self
            .shown
            .is_some_and(|(m, age)| age >= INFO_TICKS || stale_crouch_hint(s, m))
        {
            self.shown = None;
        }
        self.shown.map(|(m, _)| m)
    }

    /// A tick with no state. A gap of up to [`GAP_TICKS`] (a new game's
    /// first ticks, the mode's recheck) keeps the line; a longer one is
    /// the mode off and clears it. Whether it is cleared.
    pub fn absent(&mut self) -> bool {
        let gap = self.gap.saturating_add(1);
        if gap > GAP_TICKS {
            *self = Info {
                gap,
                ..Info::default()
            };
        } else {
            self.gap = gap;
        }
        gap > GAP_TICKS
    }
}

struct Live {
    handle: Handle,
    history: History,
    info: Info,
    cheer: Cheer,
    flash: SwitchFlash,
    ticks: u64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Live {
    fn tick(&mut self) {
        self.ticks += 1;
        let Some(s) = mode::hud_state() else {
            // Under a second with no state keeps the miss line and the
            // speed history; longer is the mode off.
            if self.info.absent() {
                self.history.clear();
            }
            self.flash = SwitchFlash::default();
            self.cheer = Cheer::default();
            self.handle.publish(hidden());
            for id in [rd::TAG, rd::TARGET_1, rd::TARGET_2] {
                self.handle.navpoint_at(id, None);
            }
            for id in guide_marks::MARKS {
                self.handle.world_mark(id, None);
            }
            return;
        };
        if let (Some(tick), Some(vz)) = (s.tick, s.vz) {
            self.history.push(tick, vz);
            self.history
                .note(s.velocity.map(|v| [v[0], v[1]]), predicted_drop(&s));
        }
        let history = &self.history;
        let info = self.info.step(&s, self.ticks, |l| {
            let spots = mode::current_spots();
            miss(l, &spots, history.before(l.tick)).map(|m| {
                refine(
                    m,
                    l,
                    &spots,
                    history.before(l.tick),
                    history.across_before(l.tick),
                    history.drop_before(l.tick),
                )
            })
        });
        let o = crate::superbounce_options::current();
        let since = self.flash.step(s.switched, s.tick.unwrap_or(0));
        let launch = self.cheer.step(&s, self.ticks, &self.history);
        let mut v = View {
            launch: launch.filter(|_| o.miss_info),
            kinds: kinds_row(
                &s,
                crate::superbounce_targets::mode().unwrap_or(o.targets),
                crate::superbounce_targets::current().len(),
                flashlight_glyph(crate::superbounce_ghost::current_button()),
                since,
            ),
            ..view(&s, o, info)
        };
        if crate::pogo_ride::local().is_some_and(|r| r.sample.trick.is_none()) {
            v.focus = pogo_focus(&s, o, &v);
            if matches!(v.focus, Some(rd::Focus::Edge(_)))
                && let Some(air) = &mut v.air
            {
                air.edge = None;
            }
        }
        self.handle.publish(rd::values(&v));
        for (id, pose) in guide_poses(&s, o) {
            self.handle.world_mark(id, pose);
        }
        self.handle.navpoint_at(rd::TAG, s.marks.tag.map(|m| m.at));
        for (id, m) in rd::TARGETS.iter().zip(ahead(&s)) {
            self.handle.navpoint_at(id, m.map(|m| m.at));
        }
    }
}

struct SuperbounceReadout {
    live: Arc<Mutex<Live>>,
}

impl hooks::Feature for SuperbounceReadout {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(FEATURE, "Superbounce readout on the HUD kit")
            .doc("docs/tools/hud-kit/hud-kit.md")
            .presentation_only()
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        // Rebuilt from the mode's state each tick; the miss line and the
        // speed history are presentation only.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        let live = Arc::clone(&self.live);
        b.frame()
            .on_tick("superbounce readout: values", move |_| lock(&live).tick());
        Ok(())
    }
}

/// Registers the readout with the HUD kit and adds the feature that feeds
/// it. Called after the superbounce HUD is registered
/// (`superbounce_hud::install`), so that HUD's navpoint is the kit's
/// first and the readout's three follow it.
pub fn install(registry: &mut hooks::Registry) -> anyhow::Result<()> {
    let handle = hud_kit::register(Arc::new(Readout));
    handle.publish(hidden());
    let live = Live {
        handle,
        history: History::default(),
        info: Info::default(),
        cheer: Cheer::default(),
        flash: SwitchFlash::default(),
        ticks: 0,
    };
    registry
        .add(&SuperbounceReadout {
            live: Arc::new(Mutex::new(live)),
        })
        .map(|_| ())
        .map_err(|e| anyhow::anyhow!("superbounce readout: {e}"))
}

#[cfg(test)]
#[path = "superbounce_readout_tests.rs"]
mod tests;
