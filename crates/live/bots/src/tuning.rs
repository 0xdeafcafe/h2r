//! A bot's input, aim, awareness and personality tuning. Each field is
//! optional over the built-in values for its skill (docs/live/sim-bench/sim.md,
//! "Bot parameters from a file").
//!
//! The aim table and awareness are read deep in the mind, through
//! [`Skill::aim`](crate::mind::Skill::aim) and `decisions::awareness`, from
//! a dozen call sites. Rather than thread a tuning through each, a brain
//! that has one sets it for the length of its think ([`with`]), on its own
//! thread, and those two functions consult [`current`]. A brain without
//! overrides uses its skill's defaults.

use std::cell::Cell;

use crate::decisions::Personality;
use crate::mind::{Aim, Skill};

/// The burst a tuning asks for when the skill's table holds the trigger
/// at every range (easy's), normal's.
pub const DEFAULT_BURST: (u32, u32) = (24, 8);

/// The timing and physical limits of a brain's normal Xbox pad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputLimits {
    pub perception_ticks: u32,
    pub motor_ticks: u32,
    pub button_sigma_ms: f32,
    /// Maximum stick travel in one tick, in stick radii.
    pub stick_step: f32,
    /// Minimum ticks between a right-thumb button and right-stick use.
    pub thumb_switch_ticks: u32,
}

/// Simulated transport for a phantom, in milliseconds. Ping is round trip.
/// The jitter is a bound on the variation in the one-way trip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhantomLatency {
    /// Without an explicit ping the host gathers the pad on the same tick.
    pub ping_ms: Option<f32>,
    pub jitter_ms: f32,
}

impl Default for PhantomLatency {
    fn default() -> Self {
        Self {
            ping_ms: None,
            jitter_ms: 4.0,
        }
    }
}

/// Which model turns the hand's view of a tracked target into the right
/// stick (docs/live/bots/bots.md §3.4.1). Everything around it is shared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AimModel {
    /// The hand-written tracking in `mind::look`.
    #[default]
    Code,
    /// The hand-weighted network in [`crate::aim_net`].
    Net,
}

impl AimModel {
    pub fn parse(s: &str) -> Option<AimModel> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "code" => AimModel::Code,
            "net" => AimModel::Net,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            AimModel::Code => "code",
            AimModel::Net => "net",
        }
    }
}

/// `H2_BOT_AIM_MODEL` picks the model for every bot without a tuning that
/// names one (`code` or `net`; anything else keeps `code`).
pub const AIM_MODEL_ENV: &str = "H2_BOT_AIM_MODEL";

fn default_aim_model() -> AimModel {
    static DEFAULT: std::sync::OnceLock<AimModel> = std::sync::OnceLock::new();
    *DEFAULT.get_or_init(|| {
        std::env::var(AIM_MODEL_ENV)
            .ok()
            .and_then(|v| AimModel::parse(&v))
            .unwrap_or_default()
    })
}

/// The aim model of the brain thinking on this thread: its tuning's, else
/// the process default ([`AIM_MODEL_ENV`]).
pub fn aim_model() -> AimModel {
    current()
        .and_then(|t| t.aim_model)
        .unwrap_or_else(default_aim_model)
}

/// Intervals for expensive work, in game ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkRates {
    pub foot_plan_ticks: u32,
    pub vehicle_plan_ticks: u32,
    pub vehicle_lookahead_ticks: u32,
}

impl Default for WorkRates {
    fn default() -> Self {
        Self {
            foot_plan_ticks: 6,
            vehicle_plan_ticks: 8,
            vehicle_lookahead_ticks: 3,
        }
    }
}

/// The numbers the bounce route plays by (docs/live/bots/bots.md, "Tuning the
/// bounce"): the approach, the prime's timing, the jump, the drop and the
/// steering in the air. [`Default`] is the built-in route, each field the
/// constant it replaces, so a brain with no bounce tuning plays exactly as
/// before (`bounce_defaults_are_the_constants`). The sim's bot parameters
/// set it (`[bounce]` in a tuning file, docs/live/sim-bench/sim.md), so `h2 sim
/// sweep` can search it without a rebuild.
///
/// **The built-in route is this `Default`.** A tuning the sims show is
/// better becomes the default by editing the numbers in [`BOUNCE_DEFAULT`]
/// (and nothing else).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BounceTuning {
    /// The approach line: the walk to a standing site ends this far
    /// behind it, against its drift (`glitches::spots::APPROACH`).
    pub approach: f32,
    /// The stick on the walk to the approach point (0..1; 1 is the plain
    /// route walk).
    pub approach_speed: f32,
    /// Within this of the site (XY) the bot stops settling and stands
    /// (`glitches::SETTLE`).
    pub settle: f32,
    /// Gives up settling after this long and jumps from where it is
    /// (`glitches::SETTLE_TICKS`).
    pub settle_ticks: u32,
    /// The settling walk's stick: `settle_gain` a unit of distance, held
    /// between `settle_min` and `settle_max` (0.12 to 0.6).
    pub settle_gain: f32,
    pub settle_min: f32,
    pub settle_max: f32,
    /// Stands still this long before the jump (`glitches::STILL_TICKS`).
    pub still_ticks: u32,
    /// A is held this many ticks for the jump.
    pub jump_ticks: u32,
    /// The stick toward the site's drift while in the air after a standing
    /// jump: the aim onto the crease (`glitches::DRIFT`).
    pub drift: f32,
    /// Standing jumps at a site before it is given up
    /// (`bounce_route::BOUNCE_TRIES`).
    pub bounce_tries: u32,
    /// The prime: crouch held standing still before the walk in
    /// (`prime::CROUCH_FIRST`), crouch held under the lip
    /// (`prime::CROUCH_TICKS`), still pushing in after letting go
    /// (`prime::RELEASE_TICKS`), the stick crouch-walking in
    /// (`prime::IN_SPEED`), how far past the stand it aims
    /// (`prime::PUSH_IN`), how far out a try starts (`prime::START_OUT`),
    /// how far (degrees) the second and third tries turn
    /// (`prime::APPROACH_TURNS`), and the stick walking out (1: full).
    pub crouch_first: u32,
    pub crouch_ticks: u32,
    pub release_ticks: u32,
    pub in_speed: f32,
    pub push_in: f32,
    pub start_out: f32,
    pub approach_turn_deg: f32,
    pub out_speed: f32,
    /// The drop: lined up within `line_up` (`bounce_route::LINE_UP`) or
    /// after `line_up_ticks` (`LINE_UP_TICKS`), the stick of the slower
    /// run it takes when one at full stick overshoots
    /// (`RUN_OFF_SPEED`, `bounce_route::drop_takeoff`), the air
    /// steering's correction over the one that just lands it (`AIR_GAIN`,
    /// `bounce_route::air_stick`), and drops before giving up
    /// (`DROP_TRIES`).
    pub line_up: f32,
    pub line_up_ticks: u32,
    pub run_off_speed: f32,
    pub air_gain: f32,
    pub drop_tries: u32,
    /// The stick toward the goal while riding a launch (1: full).
    pub fly_speed: f32,
}

/// The built-in bounce route: the one place to change its numbers.
pub const BOUNCE_DEFAULT: BounceTuning = BounceTuning {
    approach: 0.8,
    approach_speed: 1.0,
    settle: 0.05,
    settle_ticks: 90,
    settle_gain: 4.0,
    settle_min: 0.12,
    settle_max: 0.6,
    still_ticks: 4,
    jump_ticks: 3,
    drift: 0.15,
    bounce_tries: 8,
    crouch_first: 6,
    crouch_ticks: 12,
    release_ticks: 6,
    in_speed: 0.6,
    push_in: 0.06,
    start_out: 0.35,
    approach_turn_deg: 25.0,
    out_speed: 1.0,
    line_up: 0.15,
    line_up_ticks: 45,
    run_off_speed: 0.6,
    air_gain: 1.2,
    drop_tries: 3,
    fly_speed: 1.0,
};

impl Default for BounceTuning {
    fn default() -> Self {
        BOUNCE_DEFAULT
    }
}

impl BounceTuning {
    /// The same numbers held to what the route can play: sticks to 0..1
    /// (the approach walk's to 0.1..1), distances and gains non-negative,
    /// tries and the jump at least 1, the turn 0 to 90 degrees.
    pub fn sane(self) -> BounceTuning {
        let unit = |v: f32, d: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { d };
        let pos = |v: f32, d: f32| if v.is_finite() { v.max(0.0) } else { d };
        let d = BOUNCE_DEFAULT;
        let settle_min = unit(self.settle_min, d.settle_min);
        BounceTuning {
            approach: pos(self.approach, d.approach),
            // A stick of 0 would stand at the start of the walk for good.
            approach_speed: unit(self.approach_speed, d.approach_speed).max(0.1),
            settle: pos(self.settle, d.settle),
            settle_ticks: self.settle_ticks,
            settle_gain: pos(self.settle_gain, d.settle_gain),
            settle_min,
            settle_max: unit(self.settle_max, d.settle_max).max(settle_min),
            still_ticks: self.still_ticks,
            jump_ticks: self.jump_ticks.max(1),
            drift: unit(self.drift, d.drift),
            bounce_tries: self.bounce_tries.max(1),
            crouch_first: self.crouch_first,
            crouch_ticks: self.crouch_ticks.max(1),
            release_ticks: self.release_ticks,
            in_speed: unit(self.in_speed, d.in_speed),
            push_in: pos(self.push_in, d.push_in),
            start_out: pos(self.start_out, d.start_out),
            approach_turn_deg: if self.approach_turn_deg.is_finite() {
                self.approach_turn_deg.clamp(0.0, 90.0)
            } else {
                d.approach_turn_deg
            },
            out_speed: unit(self.out_speed, d.out_speed),
            line_up: pos(self.line_up, d.line_up),
            line_up_ticks: self.line_up_ticks,
            run_off_speed: unit(self.run_off_speed, d.run_off_speed),
            air_gain: pos(self.air_gain, d.air_gain),
            drop_tries: self.drop_tries.max(1),
            fly_speed: unit(self.fly_speed, d.fly_speed),
        }
    }
}

/// The bounce tuning of the brain thinking on this thread: its tuning's,
/// else [`BOUNCE_DEFAULT`]. The route's runs take it when they start
/// (`glitches::BounceRun::new`, `glitches::prime::PrimeRun`,
/// `bounce_route::OrderRun::new`), so a run plays one tuning throughout.
pub fn bounce() -> BounceTuning {
    current().and_then(|t| t.bounce).unwrap_or(BOUNCE_DEFAULT)
}

/// What a bot is tuned by. `None` keeps the built-in value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tuning {
    /// Nominal reaction, ticks.
    pub reaction: Option<u32>,
    /// The tracking error's spread, radians.
    pub error: Option<f32>,
    pub lead: Option<f32>,
    pub gain: Option<f32>,
    /// Radians.
    pub fire_cone: Option<f32>,
    /// `Some(false)`: hold the trigger at every range. `Some(true)`: fire
    /// in bursts beyond the gun's band (inside it the trigger is held).
    pub burst: Option<bool>,
    /// Burst on and off ticks; either one implies bursts.
    pub burst_on: Option<u32>,
    pub burst_off: Option<u32>,
    pub grenades_per_minute: Option<f32>,
    /// 0..1.
    pub awareness: Option<f32>,
    pub aggression: Option<f32>,
    /// Hosted custom-game pressure on the decision to advance or withdraw.
    /// The bot's seeded personality and its current mood stay distinct.
    pub push_bias: f32,
    /// Use a quicker right-stick engagement and a larger acquisition flick.
    pub twitchy: bool,
    pub caution: Option<f32>,
    pub teamwork: Option<f32>,
    pub objective_focus: Option<f32>,
    pub perception_ticks: Option<u32>,
    pub motor_ticks: Option<u32>,
    pub button_sigma_ms: Option<f32>,
    pub stick_step: Option<f32>,
    pub thumb_switch_ticks: Option<u32>,
    pub phantom_ping_ms: Option<f32>,
    pub phantom_jitter_ms: Option<f32>,
    pub aim_model: Option<AimModel>,
    pub work: WorkRates,
    /// The bounce route's numbers ([`BounceTuning`]); `None` plays the
    /// built-in ones.
    pub bounce: Option<BounceTuning>,
}

impl Tuning {
    pub fn input_limits(&self, skill: Skill) -> InputLimits {
        let (perception, motor, sigma) = match skill {
            Skill::Easy => (3, 2, 8.0),
            Skill::Normal => (3, 2, 6.0),
            Skill::Heroic => (2, 2, 4.5),
            Skill::Legendary => (2, 1, 3.0),
        };
        InputLimits {
            perception_ticks: self.perception_ticks.unwrap_or(perception).min(30),
            motor_ticks: self.motor_ticks.unwrap_or(motor).min(30),
            button_sigma_ms: self
                .button_sigma_ms
                .filter(|v| v.is_finite())
                .unwrap_or(sigma)
                .clamp(0.0, 12.0),
            stick_step: self
                .stick_step
                .filter(|v| v.is_finite())
                .unwrap_or(0.45)
                .clamp(0.1, 0.6),
            thumb_switch_ticks: self.thumb_switch_ticks.unwrap_or(1).clamp(1, 6),
        }
    }

    pub fn phantom_latency(&self) -> PhantomLatency {
        PhantomLatency {
            ping_ms: self.phantom_ping_ms,
            jitter_ms: self
                .phantom_jitter_ms
                .unwrap_or(PhantomLatency::default().jitter_ms),
        }
    }

    /// `base` (a skill's row) with this tuning's numbers over it.
    pub fn aim(&self, base: Aim) -> Aim {
        let burst = if self.burst == Some(false) {
            None
        } else if self.burst == Some(true) || self.burst_on.is_some() || self.burst_off.is_some() {
            let (on, off) = base.burst.unwrap_or(DEFAULT_BURST);
            Some((
                self.burst_on.unwrap_or(on).max(1),
                self.burst_off.unwrap_or(off),
            ))
        } else {
            base.burst
        };
        Aim {
            reaction: self.reaction.unwrap_or(base.reaction),
            error: self.error.unwrap_or(base.error).max(0.0),
            lead: self.lead.unwrap_or(base.lead),
            gain: self.gain.unwrap_or(base.gain).max(0.0),
            fire_cone: self.fire_cone.unwrap_or(base.fire_cone).max(0.0),
            burst,
            grenades_per_minute: self
                .grenades_per_minute
                .unwrap_or(base.grenades_per_minute)
                .max(0.0),
        }
    }

    /// The skill's awareness, or this tuning's.
    pub fn awareness(&self, base: f32) -> f32 {
        self.awareness.map_or(base, |a| a.clamp(0.0, 1.0))
    }

    /// `p` with this tuning's traits over it.
    pub fn personality(&self, p: Personality) -> Personality {
        let unit = |v: Option<f32>, b: f32| v.map_or(b, |v| v.clamp(0.0, 1.0));
        Personality {
            aggression: unit(self.aggression, p.aggression),
            caution: unit(self.caution, p.caution),
            teamwork: unit(self.teamwork, p.teamwork),
            objective_focus: unit(self.objective_focus, p.objective_focus),
            ..p
        }
    }

    /// Whether it sets anything at all.
    pub fn is_empty(&self) -> bool {
        *self == Tuning::default()
    }
}

thread_local! {
    static CURRENT: Cell<Option<Tuning>> = const { Cell::new(None) };
}

/// The tuning of the brain thinking on this thread, if it has one.
pub fn current() -> Option<Tuning> {
    CURRENT.with(Cell::get)
}

/// Runs `f` with `t` as this thread's tuning, and puts the old one back
/// after (a panic included).
pub fn with<R>(t: Option<Tuning>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Tuning>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(CURRENT.with(|c| c.replace(t)));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind::Skill;

    #[test]
    fn unset_changes_nothing() {
        for s in Skill::ALL {
            assert_eq!(Tuning::default().aim(s.base_aim()), s.base_aim());
            assert_eq!(s.aim(), s.base_aim());
        }
        assert!(current().is_none());
        assert!(Tuning::default().is_empty());
    }

    #[test]
    fn numbers_override_the_row() {
        let t = Tuning {
            reaction: Some(3),
            fire_cone: Some(0.01),
            error: Some(-1.0),
            ..Tuning::default()
        };
        let a = t.aim(Skill::Easy.base_aim());
        assert_eq!(a.reaction, 3);
        assert_eq!(a.fire_cone, 0.01);
        assert_eq!(a.error, 0.0);
        assert_eq!(a.lead, Skill::Easy.base_aim().lead);
    }

    #[test]
    fn bursts() {
        let hold = Tuning {
            burst: Some(false),
            ..Tuning::default()
        };
        assert_eq!(hold.aim(Skill::Easy.base_aim()).burst, None);
        let on = Tuning {
            burst_on: Some(5),
            ..Tuning::default()
        };
        // Heroic's off time kept; easy holds at every range, so normal's.
        assert_eq!(on.aim(Skill::Heroic.base_aim()).burst, Some((5, 8)));
        assert_eq!(on.aim(Skill::Easy.base_aim()).burst, Some((5, 8)));
        let yes = Tuning {
            burst: Some(true),
            ..Tuning::default()
        };
        assert_eq!(
            yes.aim(Skill::Legendary.base_aim()).burst,
            Skill::Legendary.base_aim().burst
        );
        assert_eq!(yes.aim(Skill::Easy.base_aim()).burst, Some(DEFAULT_BURST));
        let zero = Tuning {
            burst_on: Some(0),
            ..Tuning::default()
        };
        assert_eq!(zero.aim(Skill::Easy.base_aim()).burst, Some((1, 8)));
    }

    #[test]
    fn scoped_to_the_call() {
        let t = Tuning {
            reaction: Some(1),
            awareness: Some(0.2),
            ..Tuning::default()
        };
        let inside = with(Some(t), || {
            assert_eq!(current(), Some(t));
            // Nested: the inner one wins, then the outer is back.
            with(None, || assert!(current().is_none()));
            assert_eq!(current(), Some(t));
            (
                Skill::Legendary.aim().reaction,
                crate::decisions::awareness(Skill::Legendary),
            )
        });
        assert_eq!(inside, (1, 0.2));
        assert!(current().is_none());
        assert_eq!(
            Skill::Legendary.aim().reaction,
            Skill::Legendary.base_aim().reaction
        );
        assert_eq!(crate::decisions::awareness(Skill::Legendary), 1.0);
    }

    #[test]
    fn restored_after_a_panic() {
        let t = Tuning {
            gain: Some(9.0),
            ..Tuning::default()
        };
        let r = std::panic::catch_unwind(|| with(Some(t), || -> u32 { panic!("think") }));
        assert!(r.is_err());
        assert!(current().is_none());
    }

    #[test]
    fn the_aim_model_is_the_tunings_inside_its_think() {
        assert_eq!(AimModel::parse(" Net "), Some(AimModel::Net));
        assert_eq!(AimModel::parse("code"), Some(AimModel::Code));
        assert_eq!(AimModel::parse("mlp"), None);
        assert_eq!(AimModel::Net.name(), "net");
        let net = Tuning {
            aim_model: Some(AimModel::Net),
            ..Tuning::default()
        };
        assert!(!net.is_empty());
        assert_eq!(with(Some(net), aim_model), AimModel::Net);
        let code = Tuning {
            aim_model: Some(AimModel::Code),
            ..Tuning::default()
        };
        assert_eq!(with(Some(code), aim_model), AimModel::Code);
    }

    #[test]
    fn bounce_defaults_are_the_constants() {
        use crate::bounce_route as r;
        use crate::glitches as g;
        use crate::glitches::prime as p;
        let d = BounceTuning::default();
        assert_eq!(d, BOUNCE_DEFAULT);
        assert_eq!(d.approach, g::spots::APPROACH);
        assert_eq!(d.settle, g::SETTLE);
        assert_eq!(d.settle_ticks, g::SETTLE_TICKS);
        assert_eq!(d.still_ticks, g::STILL_TICKS);
        assert_eq!(d.drift, g::DRIFT);
        assert_eq!(d.bounce_tries, r::BOUNCE_TRIES);
        assert_eq!(d.crouch_first, p::CROUCH_FIRST);
        assert_eq!(d.crouch_ticks, p::CROUCH_TICKS);
        assert_eq!(d.release_ticks, p::RELEASE_TICKS);
        assert_eq!(d.in_speed, p::IN_SPEED);
        assert_eq!(d.push_in, p::PUSH_IN);
        assert_eq!(d.start_out, p::START_OUT);
        assert_eq!(
            p::APPROACH_TURNS,
            [0.0, d.approach_turn_deg, -d.approach_turn_deg]
        );
        assert_eq!(d.line_up, r::LINE_UP);
        assert_eq!(d.line_up_ticks, r::LINE_UP_TICKS);
        assert_eq!(d.run_off_speed, r::RUN_OFF_SPEED);
        assert_eq!(d.air_gain, r::AIR_GAIN);
        assert_eq!(d.drop_tries, r::DROP_TRIES);
        // The default is already sane, and no tuning reads as the default.
        assert_eq!(d.sane(), d);
        assert_eq!(bounce(), d);
        let t = Tuning {
            bounce: Some(BounceTuning { drift: 0.3, ..d }),
            ..Tuning::default()
        };
        assert!(!t.is_empty());
        assert_eq!(with(Some(t), bounce).drift, 0.3);
        assert_eq!(bounce(), d);
    }

    #[test]
    fn bounce_tuning_is_held_to_what_the_route_can_play() {
        let wild = BounceTuning {
            approach_speed: 3.0,
            settle_min: 0.7,
            settle_max: 0.2,
            drift: f32::NAN,
            bounce_tries: 0,
            jump_ticks: 0,
            approach_turn_deg: 400.0,
            ..BounceTuning::default()
        }
        .sane();
        assert_eq!(wild.approach_speed, 1.0);
        assert_eq!((wild.settle_min, wild.settle_max), (0.7, 0.7));
        assert_eq!(wild.drift, BOUNCE_DEFAULT.drift);
        assert_eq!((wild.bounce_tries, wild.jump_ticks), (1, 1));
        assert_eq!(wild.approach_turn_deg, 90.0);
    }

    #[test]
    fn personality_clamps() {
        let base = Personality {
            aggression: 0.5,
            caution: 0.5,
            teamwork: 0.5,
            objective_focus: 0.5,
            ..Personality::seeded(0)
        };
        let t = Tuning {
            aggression: Some(2.0),
            teamwork: Some(0.1),
            ..Tuning::default()
        };
        let p = t.personality(base);
        assert_eq!(
            (p.aggression, p.caution, p.teamwork, p.objective_focus),
            (1.0, 0.5, 0.1, 0.5)
        );
        assert_eq!(t.awareness(0.65), 0.65);
        assert_eq!(
            Tuning {
                awareness: Some(1.5),
                ..Tuning::default()
            }
            .awareness(0.3),
            1.0
        );
    }
}
