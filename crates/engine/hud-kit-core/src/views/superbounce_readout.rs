//! The superbounce readout (docs/tools/hud-kit/hud-kit.md, "The superbounce
//! readout"): three rows right of the motion tracker and a fourth over
//! the arming bar, the charge segments round the tracker, and three
//! navpoints, all drawn by Halo 2's own HUD.
//!
//! - `sbr.seg.1` to `sbr.seg.9`: the charge segments round the motion
//!   tracker, the priming indicator ([`super::superbounce_segments`]).
//! - `sbr.speed`: an arrow for the way the player is moving against the
//!   aim and the horizontal speed, and in the air the fall speed after
//!   it. Hidden standing still.
//! - `sbr.fall` and `sbr.steer`, on a fall toward a seam: a bar that
//!   is full while the drop from the apex is in the drop window (3.35
//!   to 3.60 units, [`window`]) and empties outside it, and beside it
//!   `On seam`, an arrow for the way to push and how far the landing is
//!   off the seam, or `Out of reach` when no push brings it in. No
//!   percentage follows it: the approach guide's box carries the one
//!   verdict.
//! - `sbr.info`: just after a bounce, its launch speed ([`Launch`]); else
//!   in the flight after it, the seams it can reach, the best first, each
//!   a rank, an arrow for where it is against the aim and its distance
//!   ([`Next`]); else in a primed fall the drop from the apex and the
//!   landing's distance to the nearest edge of its floor ([`Air`]); else
//!   why the last landing by a seam did not bounce, for a few seconds
//!   ([`Miss`]); else the live chain's count. The count, from two, goes
//!   with the launch and the ranked seams.
//! - `sbr.kinds`, over the arming bar: the kinds of seam the targets are
//!   on, how many the map has of them, and the flashlight's glyph twice,
//!   the double tap that switches them ([`KindsRow`]); it flashes after a
//!   switch. During the first approach, the header reads `Primed` and
//!   the info row carries the target drop or the live fall.
//! - `sbr.tag`, `sbr.target.1` and `sbr.target.2`: the game's navpoint
//!   over the tagged seam and over the two nearest seams the player can
//!   reach.
//!
//! - `sbr.guide.*`: the approach guide, five world marks by the seam the
//!   player is going for ([`super::superbounce_guide`]).
//!
//! Nothing is in the middle of the screen: the rows are bottom left, and
//! a navpoint or a world mark is where its seam is. The readout is fullscreen only. A
//! half or quarter frame has no four rows free under the prompt line's
//! box, so it is a HUD of its own beside the superbounce HUD
//! ([`super::superbounce`]), whose widgets show in every screen mode.
//!
//! [`View`] is what it shows; the game's runtime
//! (`game::superbounce_readout`) fills it from `superbounce_mode`'s state
//! each tick, with the pieces a variant turned off left out.

use crate::model::{Describe, Hud, Pulse, Style, Value, Values};

use super::superbounce::{Charge, Phase, distance_text};
use super::superbounce_guide::{self as guide, Guide};
use super::superbounce_segments::{self as segs, Segments};
use crate::world::Pose;

pub const NAME: &str = "superbounce-readout";

pub const SPEED: &str = "sbr.speed";
pub const FALL: &str = "sbr.fall";
pub const STEER: &str = "sbr.steer";
pub const INFO: &str = "sbr.info";
pub const FOCUS: &str = "sbr.focus";
pub const FOCUS_LONGEST: &str = "Release crouch";
pub const KINDS: &str = "sbr.kinds";
pub const TAG: &str = "sbr.tag";
pub const TARGET_1: &str = "sbr.target.1";
pub const TARGET_2: &str = "sbr.target.2";
/// The target navpoints, nearest first.
pub const TARGETS: [&str; 2] = [TARGET_1, TARGET_2];

/// The arrow pointing up, the first of eight a HUD font carries, each 45
/// degrees clockwise of the last (`font::arrows`, U+E2B0..U+E2B7;
/// docs/tools/hud-kit/hud-kit.md, "Direction arrows").
pub const ARROW_UP: char = '\u{e2b0}';
/// The arrow pointing down: the fall speed's.
pub const ARROW_DOWN: char = '\u{e2b4}';
/// How many arrows.
pub const ARROWS: u32 = 8;

/// The arrow nearest `angle`, radians clockwise from up (forward, for a
/// direction against the aim). An angle that is not a number is up.
pub fn arrow(angle: f32) -> char {
    let step = if angle.is_finite() {
        ((angle / std::f32::consts::FRAC_PI_4).round() as i64).rem_euclid(i64::from(ARROWS)) as u32
    } else {
        0
    };
    char::from_u32(ARROW_UP as u32 + step).unwrap_or(ARROW_UP)
}

/// Pixels between the charge segments' right side and the rows.
pub const SEGMENTS_GAP: i16 = 12;
/// The rows' left edge, from the frame's bottom-left corner (48, 444):
/// beside the motion tracker (`rects::TRACKER`, x 47 to 130),
/// [`SEGMENTS_GAP`] right of the charge segments' right side
/// (`superbounce_segments::RIGHT_EDGE`, x 137), at screen x 149.
pub const LEFT: i16 = segs::RIGHT_EDGE - segs::CORNER.0 + SEGMENTS_GAP;
/// The rows' tops from the frame's bottom: y 376, 397 and 418 fullscreen,
/// a line of font 6 (21) apart, the last ending 5 above the frame's foot.
pub const SPEED_UP: i16 = -68;
pub const FALL_UP: i16 = -47;
pub const INFO_UP: i16 = -26;
/// The targets row's top: y 326 fullscreen, a line of font 6 over the
/// superbounce HUD's arming bar (y 355 to 368) and 8 above it, as the
/// speed row is 8 under it. Under the bar the three rows fill the block
/// to 5 above the frame's foot, so a fourth goes over the bar.
pub const KINDS_UP: i16 = -118;
/// The bar: the battery strip's last 64 columns, 8 high, 6 under its
/// row's top so it sits on the text's middle.
pub const FALL_COLUMNS: u8 = 64;
pub const FALL_DOWN: i16 = 6;
/// The steer text's left edge: 6 right of the bar.
pub const STEER_LEFT: i16 = LEFT + FALL_COLUMNS as i16 + 6;

/// The widest texts: the most characters, the widest digits.
pub const SPEED_LONGEST: &str = "\u{e2b1} 88.8  \u{e2b4} 88.8 m/s";
/// The steer line's widest: `Out of reach`, over the widest distance,
/// `(arrow) 88.88 m` ([`STEER_OFF_LONGEST`]).
pub const STEER_LONGEST: &str = OUT_OF_REACH;
/// The widest distance the steer line gives.
pub const STEER_OFF_LONGEST: &str = "\u{e2b0} 88.88 m";
pub const INFO_LONGEST: &str = "No bounce: on seam at 88.8 m/s";
/// The widest ranked line: [`NEXT`] seams, three digits each. Shorter
/// than [`INFO_LONGEST`], whose row it shares.
pub const NEXT_LONGEST: &str = "1 \u{e2b1} 888 m  2 \u{e2b1} 888 m";
/// The widest targets row: the widest kind, three digits, two flashlight
/// glyphs.
pub const KINDS_LONGEST: &str = "Targets: Common (888)  \u{e105}\u{e105}";
/// The steer line when the coasting landing is caught.
pub const ON_SEAM: &str = "On seam";
/// The steer line's word after the arrow when a caught landing wants its
/// drift.
pub const DRIFT: &str = "Drift";
/// The steer line when the predicted landing is off the seam and the
/// assist's reach cannot bring it in: no arrow to follow.
pub const OUT_OF_REACH: &str = "Out of reach";

/// The largest speed and distance shown.
pub const SPEED_MAX: f32 = 99.9;
pub const STEER_MAX: f32 = 99.99;
/// Under this horizontal speed (metres a second) the player is not
/// moving: no arrow, no number.
pub const MOVING: f32 = 0.2;

/// The player's motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    /// The way of travel against the aim, radians clockwise from
    /// straight ahead.
    pub heading: f32,
    /// Horizontal speed, metres a second.
    pub across: f32,
    /// The fall speed, metres a second, while airborne and falling.
    pub down: Option<f32>,
}

/// Where the coasting landing comes down against the seam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Steer {
    /// Within the seam's catch.
    OnSeam,
    /// Off it: the way to push against the aim (radians clockwise from
    /// straight ahead) and how far, metres.
    Off { heading: f32, metres: f32 },
    /// Within the catch, coming down still or against the way a bounce
    /// on it drifts: the way to drift, against the aim.
    Drift { heading: f32 },
    /// Off it, and no push in the time left brings it in.
    OutOfReach,
}

/// A fall toward a seam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fall {
    /// The drop from the apex against the drop window
    /// (`superbounce::rule::DROP_MIN` to `DROP_MAX`, [`window`]): 1 inside
    /// it, less the further outside. The bar fills with it.
    pub window: f32,
    pub steer: Steer,
}

/// How far outside the drop window, in world units, empties the bar.
pub const WINDOW_FADE: f32 = 1.0;

/// The bar's fill for a drop of `drop` (world units) against the window
/// `[min, max]`: 1 inside it, falling to 0 at [`WINDOW_FADE`] outside;
/// 0 for a drop that is not a number.
pub fn window(drop: f32, [min, max]: [f32; 2]) -> f32 {
    if !drop.is_finite() {
        return 0.0;
    }
    let out = (min - drop).max(drop - max).max(0.0);
    (1.0 - out / WINDOW_FADE).max(0.0)
}

/// In a primed fall, the drop from the apex and how near the landing is
/// to the nearest edge of its floor (docs/live/superbounce/superbounce.md, "The
/// bounce rule"). Metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    /// The drop from the apex to the floor under the landing.
    pub drop: f32,
    /// The landing's distance to the nearest edge of its floor polygon.
    pub edge: Option<f32>,
    /// How far the drop is outside the drop window: over it positive,
    /// under it negative, 0 inside it or where the window does not apply.
    pub off: f32,
}

/// The air line: `Drop 10.5 m  Edge 0.06 m`, the edge left off when it
/// is not known. With the drop outside the window, the change that puts it
/// inside takes the edge's place: `Drop 12.6 m  1.6 m too high`.
pub fn air_text(a: &Air) -> String {
    let drop = one(a.drop, SPEED_MAX);
    if a.off.is_finite() && a.off != 0.0 {
        let way = if a.off > 0.0 { "high" } else { "low" };
        return format!("Drop {drop} m  {} m too {way}", change(a.off));
    }
    match a.edge {
        Some(e) => {
            let e = magnitude(e, STEER_MAX);
            format!("Drop {drop} m  Edge {e:.2} m")
        }
        None => format!("Drop {drop} m"),
    }
}

/// The air line's value: its text. The go green is a world mark's alone;
/// the drop being in the window is the fall bar's fill.
pub fn air_value(a: &Air) -> Value {
    Value::text(air_text(a))
}

/// Why a landing by a seam did not bounce, with its numbers: the
/// tracker's verdict by its first failed test (docs/live/superbounce/superbounce.md,
/// "Landings"). Speeds in metres a second, distances in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Miss {
    NotPrimed,
    /// The origin was `by` from the seam's edge, on `side` of it where the
    /// way of travel is known.
    Missed {
        by: f32,
        side: Option<Side>,
    },
    /// Primed and by the seam, in at `had`, from `by` over the drop window.
    TooHigh {
        had: f32,
        by: f32,
    },
    /// As [`Miss::TooHigh`], from `by` under the window.
    TooLow {
        had: f32,
        by: f32,
    },
    /// The speed in was `had`; the seam needs `need`.
    TooSlow {
        had: f32,
        need: f32,
    },
    /// Primed, on the seam, at `had`, and no launch.
    NoBounce {
        had: f32,
    },
    /// Primed, by the seam, in at `had`, and the body went through its
    /// floor: the worst of them.
    Through {
        had: f32,
    },
}

/// Where a landing off a seam came down, against the way of travel: what
/// the next try changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Before the seam.
    Short,
    /// Past it.
    Long,
    Left,
    Right,
}

impl Side {
    fn word(self) -> &'static str {
        match self {
            Side::Short => "short",
            Side::Long => "long",
            Side::Left => "left",
            Side::Right => "right",
        }
    }
}

/// The bounce just landed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    /// The speed up off the seam, metres a second.
    pub speed: f32,
    /// Whether it earned the Monster Bounce medal.
    pub monster: bool,
}

/// The largest chain count shown.
pub const CHAIN_MAX: u32 = 99;

/// A seam the flight after a bounce can reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Next {
    /// Where it is against the aim, radians clockwise from straight
    /// ahead.
    pub heading: f32,
    /// Metres to it.
    pub metres: f32,
}

/// Which kinds of seam the target navpoints are on: the variant's
/// `targets` option, or the player's switch of it in the game
/// (docs/live/superbounce/superbounce.md, "Targets").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kinds {
    Common,
    Likely,
    All,
}

impl Kinds {
    pub const EVERY: [Kinds; 3] = [Kinds::Common, Kinds::Likely, Kinds::All];

    /// Its name on the targets row.
    pub fn name(self) -> &'static str {
        match self {
            Kinds::Common => "Common",
            Kinds::Likely => "Likely",
            Kinds::All => "All",
        }
    }
}

/// The flashlight's glyph on every layout but Bumper Jumper: White
/// (U+E105, docs/platform/input/button-icons.md), which the button swap redraws
/// as the bound key's picture on the other input sets.
pub const FLASHLIGHT: char = '\u{e105}';
/// The flashlight's glyph on Bumper Jumper: X (U+E102).
pub const FLASHLIGHT_BUMPER_JUMPER: char = '\u{e102}';
/// The largest count the targets row shows.
pub const COUNT_MAX: usize = 999;

/// The targets row: which kinds of seam the target navpoints are on, how
/// many seams of them the map has, and how to change them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KindsRow {
    pub kinds: Kinds,
    pub count: usize,
    /// The flashlight's glyph for the layout in force ([`FLASHLIGHT`],
    /// [`FLASHLIGHT_BUMPER_JUMPER`]): two taps of it switch the kinds.
    pub button: char,
    /// Set for a while after the player switched the kinds: the tick of
    /// the switch, the flash's start.
    pub switched: Option<u32>,
}

/// The targets row's text: `Targets: Likely (4)  (flashlight)(flashlight)`.
pub fn kinds_text(r: &KindsRow) -> String {
    target_line(r, false)
}

fn target_line(r: &KindsRow, primed: bool) -> String {
    // The double-tap hint is useful while browsing. Leave the approach
    // clear unless the player has just switched targets.
    if primed && r.switched.is_none() {
        return format!("Primed / {} ({})", r.kinds.name(), r.count.min(COUNT_MAX));
    }
    let lead = if primed { "Primed /" } else { "Targets:" };
    let b = r.button;
    format!(
        "{lead} {} ({})  {b}{b}",
        r.kinds.name(),
        r.count.min(COUNT_MAX)
    )
}

/// The targets row's value: its text, after a switch flashing the help
/// record from the switch's tick.
pub fn kinds_value(r: &KindsRow) -> Value {
    target_value(r, false)
}

fn target_value(r: &KindsRow, primed: bool) -> Value {
    let v = Value::text(target_line(r, primed));
    match r.switched {
        Some(tick) => Value {
            since_tick: tick,
            ..v.styled(Style::Flash(Pulse::Help))
        },
        None => v,
    }
}

/// The targets row of the preview's states: the variant's default kinds.
pub const SAMPLE_KINDS: KindsRow = KindsRow {
    kinds: Kinds::Likely,
    count: 4,
    button: FLASHLIGHT,
    switched: None,
};

/// How many ranked seams the line lists: as many as the readout has
/// target navpoints ([`TARGETS`]).
pub const NEXT: usize = 2;

/// The first approach. A guide or charge warning supplies its own cue.
/// A target drop is the marked strip's height in metres, before takeoff.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prime {
    Ready,
    LineUp,
    TargetDrop(f32),
}

/// The Pogo aim cue. A floor edge by itself says nothing about whether
/// the landing is caught. Only a predicted seam can give that verdict.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Focus {
    Target {
        label: &'static str,
        heading: f32,
        metres: f32,
    },
    Action(&'static str),
    Jump(guide::Cue),
    Steering(Steer),
    Edge(f32),
}

fn focus_text(f: Focus) -> String {
    match f {
        Focus::Target {
            label,
            heading,
            metres,
        } => {
            format!(
                "{} {label} {} m",
                arrow(heading),
                distance_text(magnitude(metres, 999.0))
            )
        }
        Focus::Action(label) => label.to_owned(),
        Focus::Jump(cue) => guide::cue_text(cue),
        Focus::Steering(steer) => steer_text(&steer),
        Focus::Edge(metres) => format!("Edge {:.2} m", magnitude(metres, STEER_MAX)),
    }
}

/// What the readout shows. `None` hides a piece.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub focus: Option<Focus>,
    pub speed: Option<Speed>,
    pub fall: Option<Fall>,
    pub info: Option<Miss>,
    pub prime: Option<Prime>,
    /// In a primed fall, the drop and the edge ([`air_text`]): the info
    /// row's, over a miss.
    pub air: Option<Air>,
    /// In the flight after a bounce, the seams it can reach, the best
    /// first. With any, the line is theirs and not the miss's, the fall
    /// row is the best one's, and the target navpoints are on them.
    pub next: [Option<Next>; NEXT],
    /// The bounce just landed, for a moment: the info row's, over every
    /// other line.
    pub launch: Option<Launch>,
    /// The count of the player's chain while it is live.
    pub chain: Option<u32>,
    /// The targets row ([`kinds_text`]); `None` hides it.
    pub kinds: Option<KindsRow>,
    /// Metres to the tagged seam.
    pub tag: Option<f32>,
    /// Metres to each reachable seam marked, nearest first.
    pub targets: [Option<f32>; 2],
    /// The approach guide on the seam the player is going for
    /// ([`super::superbounce_guide`]).
    pub guide: Option<Guide>,
    /// The charge segments round the motion tracker
    /// ([`super::superbounce_segments`]).
    pub segments: Option<Segments>,
}

/// A drop's change in metres, unsigned and never written as `0.0`.
fn change(v: f32) -> String {
    one(v.abs().max(0.1), SPEED_MAX)
}

// A clamp alone preserves negative zero, which the HUD would print as -0.0.
fn magnitude(v: f32, max: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v.min(max)
    } else {
        0.0
    }
}

fn one(v: f32, max: f32) -> String {
    format!("{:.1}", magnitude(v, max))
}

/// The speed line: `(arrow) 7.2 m/s` on the ground, `(arrow) 2.1  (down)
/// 12.4 m/s` falling, the fall speed alone when the player is not moving
/// across; `None` standing still.
pub fn speed_text(s: &Speed) -> Option<String> {
    let moving = s.across.is_finite() && s.across >= MOVING;
    let across = moving.then(|| format!("{} {}", arrow(s.heading), one(s.across, SPEED_MAX)));
    let down = s
        .down
        .filter(|d| d.is_finite() && *d >= MOVING)
        .map(|d| format!("{ARROW_DOWN} {}", one(d, SPEED_MAX)));
    match (across, down) {
        (Some(a), Some(d)) => Some(format!("{a}  {d} m/s")),
        (Some(a), None) => Some(format!("{a} m/s")),
        (None, Some(d)) => Some(format!("{d} m/s")),
        (None, None) => None,
    }
}

/// The steer line: [`ON_SEAM`], or the arrow and the distance, `(arrow)
/// 0.40 m`.
pub fn steer_text(s: &Steer) -> String {
    match s {
        Steer::OnSeam => ON_SEAM.into(),
        Steer::Off { heading, metres } => {
            let m = magnitude(*metres, STEER_MAX);
            format!("{} {m:.2} m", arrow(*heading))
        }
        Steer::Drift { heading } => format!("{} {DRIFT}", arrow(*heading)),
        Steer::OutOfReach => OUT_OF_REACH.into(),
    }
}

/// The miss line.
pub fn miss_text(m: &Miss) -> String {
    match m {
        Miss::NotPrimed => "Not primed: crouch under a lip".into(),
        Miss::Missed { by, side } => {
            let by = magnitude(*by, STEER_MAX);
            match side {
                Some(s) => format!("Landed {by:.2} m {}", s.word()),
                None => format!("Missed seam by {by:.2} m"),
            }
        }
        Miss::TooHigh { by, .. } => format!("Too high: drop {} m less", change(*by)),
        Miss::TooLow { by, .. } => format!("Too low: drop {} m more", change(*by)),
        Miss::TooSlow { had, need } => {
            format!(
                "Too slow: {} of {} m/s",
                one(*had, SPEED_MAX),
                one(*need, SPEED_MAX)
            )
        }
        Miss::NoBounce { had } => format!("No bounce: on seam at {} m/s", one(*had, SPEED_MAX)),
        Miss::Through { had } => format!("Fell through at {} m/s", one(*had, SPEED_MAX)),
    }
}

/// The ranked line: each seam's rank, the arrow toward it and its
/// distance in whole metres, `1 (arrow) 12 m  2 (arrow) 30 m`; `None`
/// with no seam.
pub fn next_text(next: &[Option<Next>; NEXT]) -> Option<String> {
    let parts: Vec<String> = next
        .iter()
        .flatten()
        .enumerate()
        .map(|(i, n)| {
            format!(
                "{} {} {} m",
                i + 1,
                arrow(n.heading),
                distance_text(magnitude(n.metres, 999.0))
            )
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("  "))
}

/// The launch line: `Launch 38.2 m/s`, a Monster's `Monster! 52.1 m/s`.
pub fn launch_text(l: &Launch) -> String {
    let word = if l.monster { "Monster!" } else { "Launch" };
    format!("{word} {} m/s", one(l.speed, SPEED_MAX))
}

/// The info row's text for `v`, by what matters most now; `None` hides it.
/// A live chain of two or more is marked on the launch line and ahead of
/// the ranked seams (`x3`), and alone when there is nothing else to say
/// (`Chain x3`).
pub fn info_text(v: &View) -> Option<String> {
    let count = v.chain.filter(|c| *c >= 2).map(|c| c.min(CHAIN_MAX));
    if let Some(l) = &v.launch {
        let line = launch_text(l);
        return Some(match count {
            Some(c) => format!("{line}  x{c}"),
            None => line,
        });
    }
    if let Some(next) = next_text(&v.next) {
        return Some(match count {
            Some(c) => format!("x{c}  {next}"),
            None => next,
        });
    }
    v.air
        .map(|a| air_text(&a))
        .or_else(|| {
            v.info
                .filter(|m| v.prime.is_none() || *m != Miss::NotPrimed)
                .as_ref()
                .map(miss_text)
        })
        .or_else(|| match v.prime {
            Some(Prime::TargetDrop(m)) if m.is_finite() && m >= 0.1 => {
                Some(format!("Target drop {} m", one(m, SPEED_MAX)))
            }
            Some(Prime::LineUp | Prime::TargetDrop(_)) => Some("Line up with a seam".into()),
            _ => None,
        })
        .or_else(|| count.map(|c| format!("Chain x{c}")))
}

/// The elements, in draw order: the bar, the charge segments, the rows'
/// texts, the navpoints, then the approach guide's world marks.
pub fn hud() -> Hud {
    crate::data::builtin(NAME)
}

/// The values for `v`: every element of [`hud`], once.
pub fn values(v: &View) -> Values {
    let mut out = Values::default();
    let text = |t: Option<String>| t.map_or_else(Value::hidden, Value::text);
    let nav = |m: Option<f32>| text(m.map(|d| distance_text(magnitude(d, 999.0))));
    out.set(
        FALL,
        match v.fall {
            Some(f) if f.window.is_finite() => Value::fill(f.window.clamp(0.0, 1.0)),
            Some(_) => Value::fill(0.0),
            None => Value::hidden(),
        },
    );
    out.set(SPEED, text(v.speed.as_ref().and_then(speed_text)));
    let steer = v
        .fall
        .filter(|_| !matches!(v.focus, Some(Focus::Steering(_))));
    out.set(STEER, text(steer.map(|f| steer_text(&f.steer))));
    out.set(INFO, text(info_text(v)));
    let primed = v.prime.is_some() && v.launch.is_none() && v.next.iter().all(Option::is_none);
    out.set(
        KINDS,
        match &v.kinds {
            Some(row) => target_value(row, primed),
            None if primed => Value::text("Primed"),
            None => Value::hidden(),
        },
    );
    out.set(FOCUS, text(v.focus.map(focus_text)));
    out.set(TAG, nav(v.tag));
    out.set(TARGET_1, nav(v.targets[0]));
    out.set(TARGET_2, nav(v.targets[1]));
    guide::set_values(&mut out, v.guide.as_ref());
    segs::set_values(&mut out, v.segments.as_ref());
    out
}

/// The preview's states, by name, as [`View`]s.
pub fn views() -> Vec<(&'static str, View)> {
    use std::f32::consts::FRAC_PI_4;
    let running = Speed {
        heading: FRAC_PI_4,
        across: 7.2,
        down: None,
    };
    let falling = Speed {
        heading: 0.0,
        across: 2.1,
        down: Some(12.4),
    };
    let fall = |window, steer| View {
        speed: Some(falling),
        fall: Some(Fall { window, steer }),
        ..View::default()
    };
    let miss = |m| View {
        info: Some(m),
        ..View::default()
    };
    let mut out = vec![
        ("idle", View::default()),
        (
            "moving",
            View {
                speed: Some(running),
                ..View::default()
            },
        ),
        (
            "falling-off-seam",
            fall(
                0.6,
                Steer::Off {
                    heading: -2.0 * FRAC_PI_4,
                    metres: 0.4,
                },
            ),
        ),
        ("falling-on-seam", fall(1.0, Steer::OnSeam)),
        ("falling-out-of-reach", fall(0.8, Steer::OutOfReach)),
        (
            "falling-wants-drift",
            fall(
                1.0,
                Steer::Drift {
                    heading: 2.0 * FRAC_PI_4,
                },
            ),
        ),
        ("miss-not-primed", miss(Miss::NotPrimed)),
        (
            "miss-missed",
            miss(Miss::Missed {
                by: 0.31,
                side: Some(Side::Short),
            }),
        ),
        ("miss-too-high", miss(Miss::TooHigh { had: 17.2, by: 1.6 })),
        ("miss-too-low", miss(Miss::TooLow { had: 9.4, by: 0.4 })),
        (
            "miss-too-slow",
            miss(Miss::TooSlow {
                had: 12.4,
                need: 16.5,
            }),
        ),
        ("miss-no-bounce", miss(Miss::NoBounce { had: 17.2 })),
        ("miss-fell-through", miss(Miss::Through { had: 17.2 })),
        (
            "targets",
            View {
                speed: Some(running),
                targets: [Some(9.0), Some(21.0)],
                ..View::default()
            },
        ),
        (
            "second-bounce",
            View {
                speed: Some(Speed {
                    heading: 0.0,
                    across: 3.4,
                    down: None,
                }),
                fall: Some(Fall {
                    window: 1.0,
                    steer: Steer::Off {
                        heading: -FRAC_PI_4,
                        metres: 1.2,
                    },
                }),
                next: [
                    Some(Next {
                        heading: -FRAC_PI_4,
                        metres: 12.0,
                    }),
                    Some(Next {
                        heading: 2.0 * FRAC_PI_4,
                        metres: 30.0,
                    }),
                ],
                targets: [Some(12.0), Some(30.0)],
                ..View::default()
            },
        ),
        (
            "second-bounce-lined-up",
            View {
                speed: Some(falling),
                fall: Some(Fall {
                    window: 1.0,
                    steer: Steer::OnSeam,
                }),
                next: [
                    Some(Next {
                        heading: 0.0,
                        metres: 4.0,
                    }),
                    None,
                ],
                targets: [Some(4.0), None],
                ..View::default()
            },
        ),
        (
            "monster-bounce",
            View {
                speed: Some(Speed {
                    heading: 0.0,
                    across: 3.4,
                    down: None,
                }),
                launch: Some(Launch {
                    speed: 52.1,
                    monster: true,
                }),
                chain: Some(3),
                ..View::default()
            },
        ),
        (
            "targets-switched",
            View {
                speed: Some(running),
                kinds: Some(KindsRow {
                    kinds: Kinds::All,
                    count: 23,
                    switched: Some(0),
                    ..SAMPLE_KINDS
                }),
                targets: [Some(6.0), Some(9.0)],
                ..View::default()
            },
        ),
        (
            "targets-common-none",
            View {
                speed: Some(running),
                kinds: Some(KindsRow {
                    kinds: Kinds::Common,
                    count: 0,
                    ..SAMPLE_KINDS
                }),
                ..View::default()
            },
        ),
        (
            "tagged",
            View {
                prime: Some(Prime::LineUp),
                segments: Some(segs::segments(Some(Charge {
                    phase: Phase::Primed,
                    fill: 1.0,
                }))),
                tag: Some(34.0),
                targets: [Some(9.0), None],
                ..View::default()
            },
        ),
    ];
    // The approach guide's moments: the rows as they are then, with the
    // guide's marks (`superbounce_guide::samples`).
    let rows = |name: &str| match name {
        "guide-approach" | "guide-lined-up" | "guide-jump-now" => View {
            speed: Some(Speed {
                heading: 0.0,
                across: 0.5,
                down: None,
            }),
            ..View::default()
        },
        "guide-walk-to-line" => View::default(),
        "guide-off-line" => fall(
            0.97,
            Steer::Off {
                heading: 3.0 * FRAC_PI_4,
                metres: 1.4,
            },
        ),
        "guide-too-high" => View {
            air: Some(Air {
                drop: 12.6,
                edge: Some(0.15),
                off: 1.6,
            }),
            ..fall(0.0, Steer::OnSeam)
        },
        _ => View {
            air: Some(Air {
                drop: 10.5,
                edge: Some(0.06),
                off: 0.0,
            }),
            ..fall(1.0, Steer::OnSeam)
        },
    };
    for (name, g, _) in guide::samples() {
        out.push((
            name,
            View {
                guide: Some(g),
                prime: Some(Prime::Ready),
                // The guide shows on a seam while primed.
                segments: Some(segs::segments(Some(Charge {
                    phase: Phase::Primed,
                    fill: 1.0,
                }))),
                ..rows(name)
            },
        ));
    }
    // The charge segments' moments (`superbounce_segments::samples`).
    for (name, charge) in segs::samples() {
        out.push((
            name,
            View {
                prime: charge.filter(|c| c.phase == Phase::Primed).map(|c| {
                    if c.fill <= super::superbounce::LOW_CHARGE {
                        Prime::Ready
                    } else {
                        Prime::TargetDrop(7.4)
                    }
                }),
                segments: Some(segs::segments(charge)),
                ..View::default()
            },
        ));
    }
    out.push((
        "pogo-prime",
        View {
            focus: Some(Focus::Target {
                label: "Prime",
                heading: 0.0,
                metres: 4.0,
            }),
            ..View::default()
        },
    ));
    let steer = Steer::Off {
        heading: -std::f32::consts::FRAC_PI_2,
        metres: 0.40,
    };
    out.push((
        "pogo-steer",
        View {
            focus: Some(Focus::Steering(steer)),
            ..fall(0.9, steer)
        },
    ));
    // Non-idle states default to the empty ring and the variant's targets.
    for (name, v) in &mut out {
        if *name != "idle" {
            v.segments.get_or_insert(segs::segments(None));
            v.kinds.get_or_insert(SAMPLE_KINDS);
        }
    }
    out
}

/// The readout's description.
pub struct Readout;

impl Describe for Readout {
    fn hud(&self) -> Hud {
        hud()
    }

    fn states(&self) -> Vec<(&'static str, Values)> {
        views().into_iter().map(|(n, v)| (n, values(&v))).collect()
    }

    fn multiplayer_only(&self) -> Option<&'static str> {
        Some("superbounce is a multiplayer game type")
    }

    /// The approach guide's sample scene in its moments.
    fn world(&self, state: &str) -> Vec<(&'static str, Pose)> {
        guide::samples()
            .into_iter()
            .find(|(name, _, _)| *name == state)
            .map(|(_, _, l)| guide::poses(&l))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Anchor, Place};
    use std::f32::consts::{FRAC_PI_2, PI};

    fn state(name: &str) -> Values {
        Readout
            .states()
            .into_iter()
            .find(|(n, _)| *n == name)
            .unwrap()
            .1
    }

    fn shown(s: &str, id: &str) -> Option<String> {
        let v = state(s);
        let x = v.get(id).unwrap();
        x.shown.then(|| x.text.clone())
    }

    /// One layout: every state values every element once and nothing
    /// else, and the model has no faults.
    #[test]
    fn every_state_has_the_one_layout() {
        let h = hud();
        assert!(h.problems().is_empty(), "{:?}", h.problems());
        for (name, v) in Readout.states() {
            assert!(
                v.layout_problems(&h).is_empty(),
                "{name}: {:?}",
                v.layout_problems(&h)
            );
        }
        assert!(Readout.multiplayer_only().is_some());
    }

    #[test]
    fn pogo_focus_moves_steering_to_one_place() {
        assert_eq!(
            shown("pogo-prime", FOCUS).unwrap(),
            format!("{} Prime 4 m", arrow(0.0))
        );
        assert_eq!(shown("pogo-steer", FOCUS).unwrap(), "\u{e2b6} 0.40 m");
        assert_eq!(shown("pogo-steer", STEER), None);
        assert_eq!(shown("falling-on-seam", FOCUS), None);
    }

    /// Fullscreen only, bottom left, right of the tracker and of the
    /// charge segments' right side, clear of the middle of the screen;
    /// the rows a line apart, and the targets row a line over the arming
    /// bar, 8 clear of it.
    #[test]
    fn the_rows_are_bottom_left_and_fullscreen_only() {
        let h = hud();
        for e in h.elements.iter().filter(|e| !e.kind.is_channel()) {
            if e.id == FOCUS {
                assert_eq!(e.at, Place::new(Anchor::Centre, (-169, -168)));
                continue;
            }
            assert_eq!(e.at.anchor, Anchor::BottomLeft, "{}", e.id);
            assert_eq!((e.at.half, e.at.quarter), (None, None), "{}", e.id);
            if segs::IDS.contains(&e.id) {
                continue;
            }
            let (x, y) = (48 + e.at.full.0, 444 + e.at.full.1);
            assert!(
                x >= 149,
                "{}: right of the segments' right side, x 131 to 137",
                e.id
            );
            if e.id == KINDS {
                continue;
            }
            assert!(
                (376..444).contains(&y),
                "{}: under the tracker's top, in the frame",
                e.id
            );
            assert_eq!(e.outside, 0, "{}: inside the frame", e.id);
        }
        assert_eq!(48 + LEFT, 149);
        let top = |id: &str| 444 + h.element(id).unwrap().at.full.1;
        assert_eq!((top(SPEED), top(STEER), top(INFO)), (376, 397, 418));
        // The arming bar is 13 high about its centre, y 355 to 368
        // (`superbounce::ARM_FULL` from the frame's top, 36); the targets
        // row ends 8 over it, as the speed row starts 8 under it.
        let bar_top = 36 + super::super::superbounce::ARM_FULL.1 - 6;
        assert_eq!(bar_top, 355);
        assert_eq!(top(KINDS), 326);
        assert_eq!(top(KINDS) + 21 + 8, bar_top);
        assert_eq!(top(SPEED), bar_top + 13 + 8);
        assert_eq!(h.element(KINDS).unwrap().outside, 0);
        // The bar is in the steer row, left of its text.
        let bar = h.element(FALL).unwrap().at.full;
        assert_eq!((48 + bar.0, 444 + bar.1), (149, 403));
        assert_eq!(48 + h.element(STEER).unwrap().at.full.0, 149 + 64 + 6);
        assert_eq!(
            h.arts().len(),
            2,
            "the strip's end at the bar's width and the navpoints' arrow; the segments are gauges, with no art"
        );
    }

    #[test]
    fn an_angle_picks_the_nearest_of_eight_arrows() {
        assert_eq!(arrow(0.0), '\u{e2b0}');
        assert_eq!(arrow(0.3), '\u{e2b0}');
        assert_eq!(arrow(FRAC_PI_2), '\u{e2b2}');
        assert_eq!(arrow(PI), ARROW_DOWN);
        assert_eq!(arrow(-FRAC_PI_2), '\u{e2b6}');
        assert_eq!(arrow(2.0 * PI - 0.1), ARROW_UP);
        assert_eq!(arrow(f32::NAN), ARROW_UP);
    }

    #[test]
    fn the_speed_line_is_hidden_still_and_adds_the_fall_in_the_air() {
        let s = |across, down| Speed {
            heading: FRAC_PI_2,
            across,
            down,
        };
        assert_eq!(speed_text(&s(0.0, None)), None);
        assert_eq!(speed_text(&s(0.19, None)), None);
        assert_eq!(speed_text(&s(7.24, None)).unwrap(), "\u{e2b2} 7.2 m/s");
        assert_eq!(
            speed_text(&s(2.1, Some(12.44))).unwrap(),
            "\u{e2b2} 2.1  \u{e2b4} 12.4 m/s"
        );
        assert_eq!(
            speed_text(&s(0.0, Some(12.4))).unwrap(),
            "\u{e2b4} 12.4 m/s"
        );
        assert_eq!(speed_text(&s(500.0, None)).unwrap(), "\u{e2b2} 99.9 m/s");
        assert_eq!(speed_text(&s(f32::NAN, None)), None);
        assert_eq!(shown("idle", SPEED), None);
        assert_eq!(shown("moving", SPEED).unwrap(), "\u{e2b1} 7.2 m/s");
    }

    /// The bar is full inside the drop window and empties a unit outside
    /// it; the air line gives the drop and the edge, over a miss and
    /// under the ranked seams.
    #[test]
    fn the_drop_fills_the_bar_and_the_air_line_says_it() {
        let w = [3.35, 3.60];
        assert_eq!(
            (window(3.35, w), window(3.45, w), window(3.60, w)),
            (1.0, 1.0, 1.0)
        );
        assert!((window(3.1, w) - 0.75).abs() < 1e-5);
        assert!((window(4.1, w) - 0.5).abs() < 1e-5);
        assert_eq!(
            (window(2.0, w), window(5.0, w), window(f32::NAN, w)),
            (0.0, 0.0, 0.0)
        );
        let air = Air {
            drop: 10.52,
            edge: Some(0.061),
            off: 0.0,
        };
        assert_eq!(air_text(&air), "Drop 10.5 m  Edge 0.06 m");
        assert_eq!(air_text(&Air { edge: None, ..air }), "Drop 10.5 m");
        let widest = Air {
            drop: 88.8,
            edge: Some(88.88),
            off: 0.0,
        };
        assert!(air_text(&widest).chars().count() <= INFO_LONGEST.chars().count());
        // Outside the window the change takes the edge's place.
        let high = Air { off: 1.62, ..air };
        assert_eq!(air_text(&high), "Drop 10.5 m  1.6 m too high");
        let low = Air { off: -0.01, ..air };
        assert_eq!(air_text(&low), "Drop 10.5 m  0.1 m too low");
        let far = Air { off: 1e9, ..widest };
        assert!(air_text(&far).chars().count() <= INFO_LONGEST.chars().count());
        let v = values(&View {
            air: Some(air),
            info: Some(Miss::NotPrimed),
            ..View::default()
        });
        let info = v.get(INFO).unwrap();
        // The go green is a world mark's alone; the line is always plain.
        assert_eq!(
            (info.text.as_str(), info.style),
            ("Drop 10.5 m  Edge 0.06 m", Style::Normal)
        );
        let ranked = values(&View {
            air: Some(air),
            next: [
                Some(Next {
                    heading: 0.0,
                    metres: 4.0,
                }),
                None,
            ],
            ..View::default()
        });
        assert_eq!(ranked.get(INFO).unwrap().text, "1 \u{e2b0} 4 m");
        assert_eq!(
            shown("guide-falling-caught", INFO).unwrap(),
            "Drop 10.5 m  Edge 0.06 m"
        );
        assert_eq!(state("guide-too-high").get(FALL).unwrap().fill, 0.0);
    }

    #[test]
    fn prime_shares_the_header_and_yields_to_launch() {
        let v = View {
            prime: Some(Prime::TargetDrop(7.4)),
            kinds: Some(KindsRow {
                kinds: Kinds::Common,
                count: usize::MAX,
                switched: Some(123),
                ..SAMPLE_KINDS
            }),
            ..View::default()
        };
        let out = values(&v);
        let header = out.get(KINDS).unwrap();
        assert_eq!(header.text.chars().count(), KINDS_LONGEST.chars().count());
        assert_eq!(header.since_tick, 123);
        assert_eq!(header.style, Style::Flash(Pulse::Help));
        assert_eq!(out.get(INFO).unwrap().text, "Target drop 7.4 m");
        let launch = values(&View {
            launch: Some(Launch {
                speed: 41.4,
                monster: false,
            }),
            ..v
        });
        assert!(launch.get(KINDS).unwrap().text.starts_with("Targets:"));
        assert_eq!(launch.get(INFO).unwrap().text, "Launch 41.4 m/s");
        assert_eq!(shown("segments-warning", INFO), None);
        assert!(
            shown("segments-warning", KINDS)
                .unwrap()
                .starts_with("Primed")
        );
        assert!(
            shown("segments-lost", KINDS)
                .unwrap()
                .starts_with("Targets:")
        );
    }

    #[test]
    fn invalid_distances_never_print_negative_zero_or_a_negative_drop() {
        for d in [-0.0, -1.0, f32::NAN, f32::INFINITY] {
            let v = values(&View {
                prime: Some(Prime::TargetDrop(d)),
                tag: Some(d),
                ..View::default()
            });
            assert_eq!(v.get(INFO).unwrap().text, "Line up with a seam");
            assert_eq!(v.get(TAG).unwrap().text, "0");
            assert_eq!(
                air_text(&Air {
                    drop: d,
                    edge: Some(d),
                    off: 0.0
                }),
                "Drop 0.0 m  Edge 0.00 m"
            );
        }
    }

    /// The launch over the ranked seams, over the fall's drop, over the
    /// last miss, over the chain's count alone; a chain of one is not
    /// counted.
    #[test]
    fn the_info_row_says_what_matters_most() {
        let next = Some(Next {
            heading: 0.0,
            metres: 999.0,
        });
        let all = View {
            launch: Some(Launch {
                speed: 38.24,
                monster: false,
            }),
            next: [next, next],
            info: Some(Miss::NotPrimed),
            chain: Some(2),
            ..View::default()
        };
        assert_eq!(info_text(&all).unwrap(), "Launch 38.2 m/s  x2");
        let ranked = View {
            launch: None,
            ..all
        };
        assert_eq!(
            info_text(&ranked).unwrap(),
            "x2  1 \u{e2b0} 999 m  2 \u{e2b0} 999 m"
        );
        let alone = View {
            chain: Some(4),
            ..View::default()
        };
        assert_eq!(info_text(&alone).unwrap(), "Chain x4");
        let first = View {
            chain: Some(1),
            ..View::default()
        };
        assert_eq!(info_text(&first), None);
        assert_eq!(
            shown("monster-bounce", INFO).unwrap(),
            "Monster! 52.1 m/s  x3"
        );
        for v in [all, ranked] {
            let v = View {
                chain: Some(u32::MAX),
                ..v
            };
            assert!(info_text(&v).unwrap().chars().count() <= INFO_LONGEST.chars().count());
        }
    }

    #[test]
    fn the_fall_row_is_the_bar_and_the_way_to_steer() {
        let v = state("falling-off-seam");
        let bar = v.get(FALL).unwrap();
        assert!(bar.shown);
        assert_eq!(bar.fill, 0.6);
        assert_eq!(shown("falling-off-seam", STEER).unwrap(), "\u{e2b6} 0.40 m");
        assert_eq!(state("falling-on-seam").get(FALL).unwrap().fill, 1.0);
        assert_eq!(shown("falling-on-seam", STEER).unwrap(), ON_SEAM);
        // A fill over 1 is a full bar, not past it.
        let over = values(&View {
            fall: Some(Fall {
                window: 1.8,
                steer: Steer::OnSeam,
            }),
            ..View::default()
        });
        assert_eq!(over.get(FALL).unwrap().fill, 1.0);
        assert!(!state("moving").get(FALL).unwrap().shown);
        assert_eq!(shown("moving", STEER), None);
    }

    #[test]
    fn a_miss_says_why_with_its_numbers() {
        assert_eq!(
            shown("miss-not-primed", INFO).unwrap(),
            "Not primed: crouch under a lip"
        );
        assert_eq!(shown("miss-missed", INFO).unwrap(), "Landed 0.31 m short");
        assert_eq!(
            shown("miss-too-high", INFO).unwrap(),
            "Too high: drop 1.6 m less"
        );
        assert_eq!(
            shown("miss-too-low", INFO).unwrap(),
            "Too low: drop 0.4 m more"
        );
        assert_eq!(
            shown("miss-too-slow", INFO).unwrap(),
            "Too slow: 12.4 of 16.5 m/s"
        );
        assert_eq!(
            shown("miss-no-bounce", INFO).unwrap(),
            "No bounce: on seam at 17.2 m/s"
        );
        assert_eq!(
            shown("miss-fell-through", INFO).unwrap(),
            "Fell through at 17.2 m/s"
        );
        assert_eq!(shown("moving", INFO), None);
    }

    /// A landing off the seam that no push can bring in says so, with no
    /// arrow; the bar stays.
    #[test]
    fn out_of_reach_has_no_arrow() {
        assert_eq!(steer_text(&Steer::OutOfReach), "Out of reach");
        assert_eq!(shown("falling-out-of-reach", STEER).unwrap(), OUT_OF_REACH);
        assert!(
            !OUT_OF_REACH
                .chars()
                .any(|c| ('\u{e2b0}'..='\u{e2b7}').contains(&c))
        );
        let bar = state("falling-out-of-reach");
        let bar = bar.get(FALL).unwrap();
        assert!(bar.shown);
        assert_eq!(bar.fill, 0.8);
    }

    /// In the flight after a bounce the line is the ranked seams', over
    /// a miss's, and fits the row it shares.
    #[test]
    fn the_ranked_line_lists_the_seams_best_first() {
        assert_eq!(next_text(&[None, None]), None);
        let n = |heading, metres| Some(Next { heading, metres });
        assert_eq!(
            next_text(&[n(FRAC_PI_2, 12.4), n(PI, 30.0)]).unwrap(),
            "1 \u{e2b2} 12 m  2 \u{e2b4} 30 m"
        );
        assert_eq!(next_text(&[n(0.0, 4.0), None]).unwrap(), "1 \u{e2b0} 4 m");
        assert_eq!(
            next_text(&[n(0.0, 1e9), n(0.0, f32::NAN)])
                .unwrap()
                .chars()
                .count(),
            "1 \u{e2b0} 999 m  2 \u{e2b0} 0 m".chars().count()
        );
        assert!(NEXT_LONGEST.chars().count() <= INFO_LONGEST.chars().count());
        assert_eq!(NEXT, TARGETS.len());
        let v = View {
            info: Some(Miss::NotPrimed),
            next: [n(0.0, 4.0), None],
            ..View::default()
        };
        assert_eq!(values(&v).get(INFO).unwrap().text, "1 \u{e2b0} 4 m");
        assert_eq!(
            shown("second-bounce", INFO).unwrap(),
            "1 \u{e2b7} 12 m  2 \u{e2b2} 30 m"
        );
        assert_eq!(shown("second-bounce", STEER).unwrap(), "\u{e2b7} 1.20 m");
        assert_eq!(shown("second-bounce", TARGET_2).unwrap(), "30");
        assert_eq!(shown("second-bounce-lined-up", STEER).unwrap(), ON_SEAM);
        assert_eq!(shown("second-bounce-lined-up", TARGET_2), None);
    }

    /// The targets row names the kinds in effect and how many seams of
    /// them the map has, then the flashlight's glyph twice; it is a row
    /// of its own, so the miss line and the ranked line keep theirs.
    #[test]
    fn the_targets_row_names_the_kinds_and_their_count() {
        let row = |kinds, count, button| KindsRow {
            kinds,
            count,
            button,
            switched: None,
        };
        assert_eq!(
            Kinds::EVERY.map(|k| kinds_text(&row(k, 4, FLASHLIGHT))),
            [
                "Targets: Common (4)  \u{e105}\u{e105}",
                "Targets: Likely (4)  \u{e105}\u{e105}",
                "Targets: All (4)  \u{e105}\u{e105}",
            ]
        );
        assert_eq!(
            kinds_text(&row(Kinds::Common, 0, FLASHLIGHT)),
            "Targets: Common (0)  \u{e105}\u{e105}"
        );
        assert_eq!(
            kinds_text(&row(Kinds::All, 137, FLASHLIGHT_BUMPER_JUMPER)),
            "Targets: All (137)  \u{e102}\u{e102}"
        );
        // A count over three digits is held at 999.
        assert_eq!(
            kinds_text(&row(Kinds::All, 12_345, FLASHLIGHT)),
            "Targets: All (999)  \u{e105}\u{e105}"
        );
        // Its own row: the miss line and the ranked line are as they were.
        let v = View {
            info: Some(Miss::NotPrimed),
            kinds: Some(row(Kinds::Common, 2, FLASHLIGHT)),
            ..View::default()
        };
        let out = values(&v);
        assert_eq!(
            out.get(INFO).unwrap().text,
            "Not primed: crouch under a lip"
        );
        assert_eq!(
            out.get(KINDS).unwrap().text,
            "Targets: Common (2)  \u{e105}\u{e105}"
        );
        assert!(!values(&View::default()).get(KINDS).unwrap().shown);
        // In every preview state but `idle`, at the default kinds.
        for (name, v) in Readout.states() {
            assert_eq!(v.get(KINDS).unwrap().shown, name != "idle", "{name}");
        }
        assert_eq!(
            shown("moving", KINDS).unwrap(),
            "Targets: Likely (4)  \u{e105}\u{e105}"
        );
        assert_eq!(
            shown("targets-common-none", KINDS).unwrap(),
            "Targets: Common (0)  \u{e105}\u{e105}"
        );
        assert_eq!(shown("targets-switched", INFO), None);
        assert_eq!(shown("targets-switched", TARGET_2).unwrap(), "9");
        assert_eq!(shown("targets", INFO), None);
    }

    /// After a switch the row names the new kinds at once and flashes the
    /// help record from the switch's tick; otherwise it is plain.
    #[test]
    fn the_targets_row_flashes_on_a_switch() {
        let switched = KindsRow {
            kinds: Kinds::All,
            count: 23,
            button: FLASHLIGHT,
            switched: Some(412),
        };
        let v = kinds_value(&switched);
        assert!(v.shown);
        assert_eq!(v.text, "Targets: All (23)  \u{e105}\u{e105}");
        assert_eq!((v.style, v.since_tick), (Style::Flash(Pulse::Help), 412));
        let calm = kinds_value(&KindsRow {
            switched: None,
            ..switched
        });
        assert_eq!(
            (calm.style, calm.text.as_str()),
            (Style::Normal, v.text.as_str())
        );
        let s = state("targets-switched");
        let x = s.get(KINDS).unwrap();
        assert_eq!(x.style, Style::Flash(Pulse::Help));
        assert_eq!(x.text, "Targets: All (23)  \u{e105}\u{e105}");
        assert_eq!(state("moving").get(KINDS).unwrap().style, Style::Normal);
    }

    #[test]
    fn the_navpoints_show_with_their_distance() {
        assert_eq!(shown("targets", TARGET_1).unwrap(), "9");
        assert_eq!(shown("targets", TARGET_2).unwrap(), "21");
        assert_eq!(shown("targets", TAG), None);
        assert_eq!(shown("tagged", TAG).unwrap(), "34");
        assert_eq!(shown("tagged", TARGET_2), None);
        assert_eq!(shown("idle", TARGET_1), None);
    }

    /// The approach guide's marks are the readout's last elements,
    /// hidden in every state but the guide's moments, which pose every
    /// mark they show.
    #[test]
    fn the_guide_is_in_its_moments_alone() {
        let h = hud();
        let n = guide::MARKS.len();
        let ids: Vec<_> = h.elements[h.elements.len() - n..]
            .iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(ids, guide::MARKS);
        for id in guide::MARKS {
            let e = h.element(id).unwrap();
            assert!(e.kind.world().is_some() && e.kind.is_channel(), "{id}");
            assert_eq!(
                (e.at.half, e.at.quarter),
                (None, None),
                "{id}: fullscreen only"
            );
        }
        let mut moments = 0;
        for (name, v) in Readout.states() {
            let poses = Readout.world(name);
            let is_guide = name.starts_with("guide-");
            moments += usize::from(is_guide);
            for id in guide::MARKS {
                let shown = v.get(id).unwrap().shown;
                assert_eq!(shown, poses.iter().any(|(i, _)| *i == id), "{name} {id}");
                assert!(is_guide || !shown, "{name} {id}");
            }
        }
        assert_eq!(moments, guide::samples().len());
        assert_eq!(
            shown("guide-falling-caught", guide::BOX).unwrap(),
            "Will bounce"
        );
        assert_eq!(
            shown("guide-too-shallow", guide::BOX).unwrap(),
            "Too shallow"
        );
        assert_eq!(shown("guide-too-high", guide::BOX).unwrap(), "Too high");
        assert_eq!(shown("guide-no-drift", guide::BOX).unwrap(), "No drift");
        // Before the jump the box has the jump cue, and the takeoff line
        // shows.
        assert_eq!(
            shown("guide-approach", guide::BOX).unwrap(),
            "Jump in 0.7 s"
        );
        assert_eq!(
            shown("guide-lined-up", guide::BOX).unwrap(),
            "Jump in 0.1 s"
        );
        assert_eq!(shown("guide-jump-now", guide::BOX).unwrap(), "Jump now");
        assert_eq!(
            shown("guide-walk-to-line", guide::BOX).unwrap(),
            "Walk to line"
        );
        for name in [
            "guide-approach",
            "guide-lined-up",
            "guide-jump-now",
            "guide-walk-to-line",
        ] {
            assert!(shown(name, guide::TAKEOFF).is_some(), "{name}");
        }
        assert_eq!(shown("guide-falling-caught", guide::TAKEOFF), None);
    }

    /// The fall row is the steer text alone, with no percentage, on every
    /// fall toward a guide's seam: `On seam`, the drift's word or the
    /// distance; none on the ground (no row).
    #[test]
    fn the_fall_row_carries_no_percentage() {
        assert_eq!(shown("guide-falling-caught", STEER).unwrap(), ON_SEAM);
        assert_eq!(shown("guide-too-shallow", STEER).unwrap(), ON_SEAM);
        assert_eq!(shown("guide-too-high", STEER).unwrap(), ON_SEAM);
        assert_eq!(shown("guide-off-line", STEER).unwrap(), "\u{e2b3} 1.40 m");
        assert_eq!(shown("guide-lined-up", STEER), None);
        assert_eq!(shown("falling-on-seam", STEER).unwrap(), ON_SEAM);
        let drift = Steer::Drift { heading: FRAC_PI_2 };
        assert_eq!(steer_text(&drift), "\u{e2b2} Drift");
        for (name, v) in views() {
            let out = values(&v);
            if let Some(t) = out.get(STEER).filter(|x| x.shown) {
                assert!(!t.text.contains('%'), "{name}: {}", t.text);
            }
        }
        // The widest: `Out of reach`, over the furthest landing.
        let off = Steer::Off {
            heading: 1.0,
            metres: 1e9,
        };
        let h = hud();
        let longest = h.element(STEER).unwrap().kind.longest().unwrap();
        assert_eq!(longest, steer_text(&Steer::OutOfReach));
        assert_eq!(
            steer_text(&off).chars().count(),
            STEER_OFF_LONGEST.chars().count()
        );
        assert!(STEER_OFF_LONGEST.chars().count() <= longest.chars().count());
    }

    /// The charge segments are nine gauges after the bar: the empty ring
    /// in every state but `idle`, the guide's moments primed and full,
    /// and their own moments one for each stage.
    #[test]
    fn the_segments_show_the_ring_in_every_state_but_idle() {
        let h = hud();
        let ids: Vec<_> = h.elements[1..=segs::SEGMENTS]
            .iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(ids, segs::IDS);
        let fills = |name: &str| -> Vec<Option<f32>> {
            let v = state(name);
            segs::IDS
                .iter()
                .map(|id| v.get(id).filter(|x| x.shown).map(|x| x.fill))
                .collect()
        };
        assert_eq!(fills("idle"), [None; 9]);
        assert_eq!(fills("moving"), [Some(0.0); 9]);
        assert_eq!(fills("miss-too-slow"), [Some(0.0); 9]);
        assert_eq!(fills("guide-lined-up"), [Some(1.0); 9]);
        assert_eq!(fills("segments-idle"), [Some(0.0); 9]);
        assert_eq!(fills("segments-near"), [Some(0.0); 9]);
        let lit = |name: &str| fills(name).iter().filter(|f| **f == Some(1.0)).count();
        assert_eq!(
            ["segments-under", "segments-held", "segments-primed"].map(lit),
            [3, 6, 9]
        );
        // Three quarters of the charge: 6.75 segments.
        assert_eq!(
            fills("segments-draining")[5..],
            [Some(1.0), Some(0.75), Some(0.0), Some(0.0)]
        );
        assert_eq!(lit("segments-warning"), 4);
        assert_eq!(fills("segments-warning")[4], Some(0.5));
        assert_eq!(lit("segments-lost"), 0);
        let n = Readout
            .states()
            .iter()
            .filter(|(n, _)| n.starts_with("segments-"))
            .count();
        assert_eq!(n, segs::samples().len());
    }

    /// No text any state or any number gives is longer than its
    /// element's `longest`, by its characters (the checks measure the
    /// pixels on the disc's font).
    #[test]
    fn no_text_is_longer_than_its_longest() {
        let h = hud();
        let longest = |id: &str| {
            h.element(id)
                .unwrap()
                .kind
                .longest()
                .unwrap()
                .chars()
                .count()
        };
        for (name, v) in Readout.states() {
            for e in &h.elements {
                let x = v.get(e.id).unwrap();
                if let (true, Some(l)) = (x.shown, e.kind.longest()) {
                    assert!(
                        x.text.chars().count() <= l.chars().count(),
                        "{name} {}",
                        e.id
                    );
                }
            }
        }
        let far = Speed {
            heading: 1.0,
            across: 1e9,
            down: Some(1e9),
        };
        assert_eq!(speed_text(&far).unwrap().chars().count(), longest(SPEED));
        let off = Steer::Off {
            heading: 1.0,
            metres: 1e9,
        };
        assert!(steer_text(&off).chars().count() <= longest(STEER));
        assert_eq!(
            steer_text(&Steer::OutOfReach).chars().count(),
            longest(STEER)
        );
        assert!(ON_SEAM.chars().count() <= longest(STEER));
        let drift = steer_text(&Steer::Drift { heading: FRAC_PI_2 });
        assert_eq!(drift, "\u{e2b2} Drift");
        assert!(drift.chars().count() <= longest(STEER));
        assert_eq!(shown("falling-wants-drift", STEER).unwrap(), drift);
        for m in [
            Miss::NotPrimed,
            Miss::Missed {
                by: 1e9,
                side: None,
            },
            Miss::Missed {
                by: 1e9,
                side: Some(Side::Right),
            },
            Miss::TooHigh { had: 1e9, by: 1e9 },
            Miss::TooLow { had: 1e9, by: 1e9 },
            Miss::TooSlow {
                had: 1e9,
                need: 1e9,
            },
            Miss::NoBounce { had: 1e9 },
            Miss::Through { had: 1e9 },
        ] {
            assert!(miss_text(&m).chars().count() <= longest(INFO), "{m:?}");
        }
        assert_eq!(
            miss_text(&Miss::NoBounce { had: 1e9 }).chars().count(),
            longest(INFO)
        );
        // The targets row: the widest kind at the most digits, either
        // layout's glyph.
        for k in Kinds::EVERY {
            for button in [FLASHLIGHT, FLASHLIGHT_BUMPER_JUMPER] {
                let r = KindsRow {
                    kinds: k,
                    count: usize::MAX,
                    button,
                    switched: None,
                };
                assert!(kinds_text(&r).chars().count() <= longest(KINDS), "{k:?}");
            }
        }
        let widest = KindsRow {
            kinds: Kinds::Common,
            count: 888,
            button: FLASHLIGHT,
            switched: None,
        };
        assert_eq!(kinds_text(&widest), KINDS_LONGEST);
    }
}
