//! The bot's mind, stages 2 and 3 (docs/live/bots/bots.md, sections 3.1 to
//! 3.4): what it sees through the map's walls, what it decides to do, how it
//! moves along the nav mesh, and how a human-like hand aims.
//!
//! [`Mind::step`] is called every frame with what the bot perceives and the
//! map's [`MapData`] (when built: without it the bot sees everyone and walks
//! straight, as stage 1 did). Time is the game's tick (30 a second), so the
//! frame rate does not change how a bot plays.

use input::host::{HostButton, HostPadState};

use crate::arms::{self, Kit, Situation};
use crate::brain::{Me, Perception, Seen, Vec3};
use crate::cache::MapData;
use crate::decisions::{Decisions, Fight, Posture};
use crate::incoming::{Evasion, Grenade};
use crate::nav::Follower;
use crate::objective::{self, Goal};
use crate::sound::ShotSound;
use crate::stuck::Stuck;
use crate::tactics::{self, Shot, Style, Tactics};

mod errand;
pub(crate) mod feel;
pub mod live;
mod look;
mod order;
pub(crate) mod pad;
mod practice;
mod route;
mod stride;
mod tracker;
pub mod warmup;
#[cfg(test)]
use look::turn_rate;

use feel::{Rng, reached};
pub use look::AimTrace;
use look::{Hand, angle_error};
pub use order::OrderView;
use pad::{Buttons, Feet, Fidget, Tap};
pub use practice::{EVENTS as PRACTICE_EVENTS, PracticeEvent, PracticeView, SpotTally};
pub use route::{RouteMotion, RoutePad};

/// How good a bot is (docs/live/bots/bots.md, section 3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Skill {
    Easy,
    #[default]
    Normal,
    Heroic,
    Legendary,
}

impl Skill {
    pub const ALL: [Skill; 4] = [Skill::Easy, Skill::Normal, Skill::Heroic, Skill::Legendary];

    pub fn parse(s: &str) -> Option<Skill> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "easy" => Skill::Easy,
            "normal" => Skill::Normal,
            "heroic" => Skill::Heroic,
            "legendary" => Skill::Legendary,
            _ => return None,
        })
    }

    /// The aim model's numbers for this skill (section 3.4's table), with
    /// the thinking brain's tuning over them when it has one
    /// ([`crate::tuning`]).
    pub fn aim(self) -> Aim {
        let base = self.base_aim();
        match crate::tuning::current() {
            Some(t) => t.aim(base),
            None => base,
        }
    }

    /// Section 3.4's table row, untuned.
    pub fn base_aim(self) -> Aim {
        match self {
            Skill::Easy => Aim {
                reaction: 14,
                error: 0.10,
                lead: 0.3,
                gain: 1.6,
                fire_cone: 10f32.to_radians(),
                burst: None,
                grenades_per_minute: 0.5,
            },
            Skill::Normal => Aim {
                reaction: 10,
                error: 0.06,
                lead: 0.6,
                gain: 2.5,
                fire_cone: 7f32.to_radians(),
                burst: Some((24, 8)),
                grenades_per_minute: 1.0,
            },
            Skill::Heroic => Aim {
                reaction: 7,
                error: 0.035,
                lead: 0.85,
                gain: 3.5,
                fire_cone: 5f32.to_radians(),
                burst: Some((16, 8)),
                grenades_per_minute: 2.0,
            },
            Skill::Legendary => Aim {
                reaction: 6,
                error: 0.02,
                lead: 1.0,
                gain: 4.5,
                fire_cone: 4f32.to_radians(),
                burst: Some((12, 8)),
                grenades_per_minute: 3.0,
            },
        }
    }
}

/// The aim model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    /// Nominal reaction in ticks. The actual delay is sampled on acquisition.
    pub reaction: u32,
    /// The tracking error's spread (radians) at 5 world units: a slowly
    /// wandering offset, smaller as an angle further out
    /// (`mind::look::spread_scale`).
    pub error: f32,
    /// How much of the needed lead it gives a moving target: the shot's
    /// flight and its own delay (`mind::look::lead_time`).
    pub lead: f32,
    /// The turn requested per radian of aim error, as a fraction of the
    /// nominal full-stick 3 rad/s (`mind::look`).
    pub gain: f32,
    /// The widest fire cone, at point blank, less 0.3 rad: further out
    /// the cone is the body's width (`mind::look::fire_cone`).
    pub fire_cone: f32,
    /// A held trigger's on and off ticks beyond the gun's band, or `None`
    /// to hold it there too; inside the band it is held at every skill
    /// (`tactics::hold_pattern`).
    pub burst: Option<(u32, u32)>,
    pub grenades_per_minute: f32,
}

/// Ticks a second.
pub const TICKS: f32 = 30.0;
/// The eye's and the target point's heights over a unit's origin.
pub const EYE: f32 = 0.6;
pub const CHEST: f32 = 0.4;
/// The head, for sight (section 3.1): a player is seen by its chest or
/// its head, so a head over a parapet is seen.
pub const HEAD: f32 = EYE;
/// Notices an enemy within this angle of its aim, or this close anywhere:
/// the corner of a Halo 2 screen (70 degrees across, a 4:3 frame) is about
/// 41 degrees off its centre, and a person sees nothing past it.
pub const NOTICE_CONE: f32 = 40.0 * std::f32::consts::PI / 180.0;
pub const NOTICE_NEAR: f32 = 3.0;
/// Forgets a last known position after this long.
pub const MEMORY_TICKS: u32 = 300;
/// The speed lead is worked out for (world units a second) when the held
/// weapon's projectile is not known (`arms::Profile::shot_speed`).
pub const SHOT_SPEED: f32 = 90.0;
pub const MELEE_RANGE: f32 = 0.9;
/// With a blade in hand, swings (melee lunges) this close.
pub const BLADE_RANGE: f32 = 1.5;
/// A vehicle's own guns (driver and gunner) fire within this; a carried
/// weapon shoots to its own (`weapons::reach`, `arms::Role::fire_range`).
pub const FIRE_RANGE: f32 = 25.0;
pub const GRENADE_RANGE: (f32, f32) = crate::grenades::RANGE;
pub const GRENADE_COOLDOWN: u32 = crate::grenades::COOLDOWN;
/// Crouch: clicking the left stick, Halo 2's default layout.
pub const CROUCH: HostButton = HostButton::LeftStick;

/// Shields under this: back off in a fight and do not chase
/// (section 3.3, a fraction of the full shield, [`relative_shield`])...
pub const LOW_SHIELD: f32 = 0.25;
/// ...until they are back to this.
pub const SHIELD_BACK: f32 = 0.9;
/// A full shield under this is none: the variant gives no shields.
pub const NO_SHIELD: f32 = 0.05;

/// `me` with its shield as a fraction of its full shield
/// ([`Me::shield_full`]), so the shield thresholds mean the same under a
/// handicap or a variant with less shield. An overshield stays above 1.
/// With no shields (full under [`NO_SHIELD`]) the body's vitality stands
/// in, so the bot still backs off when hurt and comes back when healed
/// (docs/live/bots/bots.md §3.3, "Full shield").
pub(crate) fn relative_shield(mut me: Me) -> Me {
    me.shield = if me.shield_full < NO_SHIELD {
        me.health
    } else {
        me.shield / me.shield_full.min(1.0)
    };
    me
}
/// No enemy in view for this long is calm: reloads, detours for
/// ammunition.
pub const CALM_TICKS: u32 = 45;
/// No enemy in view for this long is a lull: reloads a half-empty
/// magazine (`arms::Situation::breather`).
pub const BREATHER_TICKS: u32 = 15;
/// Minimum ticks between reload / switch presses.
pub const RELOAD_COOLDOWN: u32 = 60;
pub const SWITCH_COOLDOWN: u32 = 40;
/// Holds the action button on a weapon of another kind this close
/// (world units, XY)...
pub const TAKE_RANGE: f32 = 0.5;
/// ...for this long, then gives it up as out of reach.
pub const TAKE_TICKS: u32 = 30;
/// Another enemy this close to the target makes a cluster worth a grenade.
pub const CLUSTER: f32 = 2.5;
/// Recovering shields, it backs away from where it last saw the enemy
/// for this long after losing sight, then stands and watches that way.
pub const RECOVER_BACK_TICKS: u32 = 45;
/// Lobs one where an enemy went out of view this recently.
pub const COVER_GRENADE_TICKS: u32 = 60;
/// Until its reaction passes, the hand turns toward a new target at this
/// fraction of its gain; only the trigger, melee and grenade wait.
pub const REACTION_GAIN: f32 = 0.5;
/// Hit with nobody in view, it faces the newest shot it heard, a stand-in
/// for the HUD's damage arrow, for at most this long...
pub const HIT_LOOK_TICKS: u32 = 45;
/// ...and the next sighting within this is an alert one.
pub const ALERT_TICKS: u32 = 45;
/// An enemy more than this over or under it is fought from the nav mesh:
/// closing in walks the route up to it (`moves::HEIGHT_GAP`).
pub const CLIMB_GAP: f32 = crate::moves::HEIGHT_GAP;
/// An escort keeps this far from the carrier.
pub const ESCORT_RANGE: f32 = 3.0;
/// A ball carrier runs from enemies within this...
pub const KEEP_AWAY: f32 = 15.0;
/// Halo 2's default layout: X reloads (held, picks up), Y switches
/// weapons, B melees, A jumps.
pub const RELOAD: HostButton = HostButton::West;
pub const SWITCH: HostButton = HostButton::North;
pub const MELEE: HostButton = HostButton::East;
pub const JUMP: HostButton = HostButton::South;
/// Switch grenades: Black, the right bumper (Halo 2's default layout,
/// docs/platform/input/controller-layouts.md).
pub const SWAP_GRENADES: HostButton = HostButton::RightBumper;

/// What the mind is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doing {
    Idle,
    Fight(u32),
    Chase(Vec3),
    Roam,
    /// Investigating a teammate's call or regrouping at their position.
    Support(Vec3),
    /// Going to a sighted powerup or a supply expected back soon.
    Supply(Vec3),
    /// Walk to this position, then watch the lane it covers.
    Vantage(crate::places::Vantage),
    /// Holding aim on the last sighting before following it.
    HoldAngle(Vec3),
    /// Going for the weapon at this point (section 3.6).
    Rearm(Vec3),
    /// Shields down: backing away from where the enemy was, facing it.
    Recover(Vec3),
    /// Carrying the flag or bomb there (section 3.7): before everything.
    Carry(Vec3),
    /// Carrying the ball: away from the enemy, meleeing who comes close.
    Keep,
    /// Playing the objective: taking, returning, guarding, hunting the
    /// carrier, escorting, holding the hill.
    Play(Goal),
    /// Going to get in this vehicle object: a free one to take, or an
    /// enemy's to board (section 3.9, `mind::ride`).
    Mount(u32),
    /// Driving this vehicle (section 3.9).
    Drive(u32),
    /// In this vehicle's gunner's or passenger's seat.
    Ride(u32),
}

#[derive(Clone, Copy, Debug)]
struct Track {
    at: Vec3,
    tick: u32,
    vel: Vec3,
}

/// One bot's mind.
#[derive(Clone, Debug)]
pub struct Mind {
    pub(crate) name_profile: Option<crate::name_profile::NameProfile>,
    pub(crate) profile_weights: Option<crate::name_profile::Weights>,
    pub skill: Skill,
    pub decisions: Decisions,
    pub experience: crate::experience::Experience,
    pub doing: Doing,
    dual_choices: arms::DualChoices,
    tick: Option<u32>,
    last_pad: HostPadState,
    /// The target and the tick when its reaction finishes.
    target: Option<(u32, u32)>,
    tracks: rustc_hash::FxHashMap<u32, Track>,
    seen_scratch: Vec<Seen>,
    body_scratch: Vec<Vec3>,
    slot: Option<u32>,
    work: crate::tuning::WorkRates,
    vitality: Option<(f32, f32)>,
    damage_tick: Option<u32>,
    foot_plan: crate::work::PlanSchedule,
    foot_refresh: bool,
    /// What the last foot search that ran out could reach (`nav::Reach`).
    reach: crate::nav::Reach,
    live_route: live::Route,
    last_seen: Option<(u32, Vec3, u32)>,
    /// The nearest dot the last glance at the tracker read, if the glance
    /// was taken.
    radar: Option<Vec3>,
    /// The dots remembered from glances at the tracker (`mind::tracker`).
    tracker: tracker::Tracker,
    /// The next sighting until this tick is an alert one: a dot near, or
    /// a hit from out of view.
    alert_until: Option<u32>,
    /// Hit with nobody in view: where it faces (the newest shot's bearing,
    /// at eye height), until when.
    hit_from: Option<(Vec3, u32)>,
    /// Last tick's walk, kept through a new target's reaction.
    last_walk: Option<Walk>,
    /// Stick push and hops on a run, from the name (`mind::stride`).
    stride: stride::Stride,
    last_glance: Option<u32>,
    radar_rng: Rng,
    /// An uncertain search area from the tracker, hearing or the kill feed.
    search: Option<(Vec3, u32)>,
    hand: Hand,
    feet: Feet,
    buttons: Buttons,
    evasion: Evasion,
    fidget: Fidget,
    /// Weapon skill: the grenade hand, the combos and melee finish, the
    /// left hand when dual wielding (crate::grenades, crate::weapons).
    pub grenade: crate::grenades::Thrower,
    pub combo: crate::weapons::Combo,
    left: crate::weapons::LeftHand,
    paired_pistol: crate::weapons::LeftHand,
    follower: Option<Follower>,
    goal: Option<Vec3>,
    /// Getting unstuck (section 3.2).
    pub stuck: Stuck,
    /// Footwork in a fight and roaming memory (section 3.2).
    pub moves: crate::moves::Moves,
    pub roam: crate::roam::Roam,
    /// The last weapons decision (section 3.6).
    pub kit: Kit,
    /// The fight (`tactics`): who it noticed when, the trigger, and the
    /// movement's signals (`fight.band`, `fight.wants_cover`).
    pub fight: Tactics,
    /// The last tick an enemy was in view.
    last_threat: Option<u32>,
    /// The pickup it is holding the action button on, and since when.
    take: Option<(u32, u32)>,
    /// Flags and bombs out of view, and objective destinations given up
    /// (section 3.7, `objective::belief`).
    pub(crate) objective_belief: objective::Belief,
    /// The walk to a weapon under way, and those given up (`mind::errand`).
    errands: errand::Errands,
    /// Shields went under [`LOW_SHIELD`] and are not back.
    recovering: bool,
    /// [`Mind::go`] gave up on the goal this tick.
    gave_up: bool,
    /// What [`Mind::go`] last made of the way, for the bot's status.
    pub(crate) steer: Option<crate::stats::Steer>,
    /// [`Mind::go`] ran this tick.
    navigated: bool,
    /// The teabag layer (§3.5).
    pub emote: crate::emote::Emoter,
    /// Vehicles (bots.md, Vehicles): what it sees of them, and what it is
    /// doing with one (`mind::ride`).
    pub vehicles: crate::vehicle::Memory,
    /// The Clankers page's Glitches (crate::glitches): the fight tricks go
    /// through `combo`, the show-offs through `show_off` and `stunt`.
    pub glitches: crate::glitches::Glitches,
    /// This map's super bounce spots (crate::glitches::spots).
    pub bounces: Vec<crate::glitches::Bounce>,
    /// This map's measured and scanned spots (crate::spots): what bounce
    /// routes plan with.
    pub known: crate::spots::Known,
    /// This map's floor polygons (crate::spots::floors): what a bounce
    /// route's drop is judged on before it is taken
    /// (`bounce_route::judge_takeoff`). Empty until the nav worker reads
    /// them.
    pub floors: std::sync::Arc<Vec<superbounce::Poly>>,
    /// The level pair word of the bot's player, when the host reads it
    /// ([`crate::set_pair_reader`]); `None` otherwise.
    pub pair_word: Option<u32>,
    /// The loaded BSP's breakable mask (`crate::glass`), read while the
    /// bot primes or bounces; `None` otherwise or when it can't be read.
    pub glass_mask: Option<crate::glass::Mask>,
    /// A bounce route asked for and not yet planned (`mind::order`).
    asked: Option<order::Asked>,
    /// The bounce route under way.
    order: Option<order::Ordered>,
    /// How the last one ended.
    ended: Option<order::Ended>,
    route_pad: RoutePad,
    show_off: crate::glitches::ShowOff,
    stunt: Option<Stunt>,
    /// Show-off bounce sites this bot died trying this match (at most
    /// [`DEADLY_SITES`], the oldest going first): it never shows off at
    /// them again until the map changes (docs/live/bots/navigation/bots-glitches.md,
    /// "A show-off that kills").
    pub(crate) deadly: Vec<Vec3>,
    /// Practising bounces while the superbounce mode is on
    /// (`mind::practice`): no fight at all.
    practice: practice::Practice,
    /// Firefight's match and the bot's way home (`crate::firefight`).
    pub(crate) firefight: crate::firefight::State,
    /// The co-op campaign it assists in (`crate::coop`).
    pub(crate) coop: crate::coop::State,
    /// The start-of-match warm-up (`mind::warmup`).
    pub warmup: warmup::Warmup,
    /// The seed it was made with: the warm-up's length without a name.
    seed: u64,
}

/// A show-off under way (crate::glitches).
#[derive(Clone, Debug)]
enum Stunt {
    /// A crouch jump while roaming, from the tick.
    Hop(crate::glitches::Run),
    /// A super bounce: walking to the spot, then the run at it.
    Bounce(crate::glitches::Bounce, Option<crate::glitches::BounceRun>),
}

/// A super bounce spot this far away (XY) or nearer is worth walking to.
pub const BOUNCE_REACH: f32 = 60.0;

/// The most show-off sites a bot remembers dying at ([`Mind::deadly`]).
pub const DEADLY_SITES: usize = 8;

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn len(a: Vec3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn dist_xy(a: Vec3, b: Vec3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}
fn up(p: Vec3, h: f32) -> Vec3 {
    [p[0], p[1], p[2] + h]
}

fn movement_stick([x, y]: [f32; 2], yaw: f32) -> (f32, f32) {
    let (s, c) = yaw.sin_cos();
    (x * s - y * c, x * c + y * s)
}

fn angles(v: Vec3) -> (f32, f32) {
    let flat = (v[0] * v[0] + v[1] * v[1]).sqrt();
    (v[1].atan2(v[0]), v[2].atan2(flat))
}
fn wrap(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}
fn angle_between(a: Vec3, b: Vec3) -> f32 {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (len(a) * len(b)).max(1e-9);
    d.clamp(-1.0, 1.0).acos()
}

/// A walk: the way to walk and the way to face (the same, but while a
/// sidestep gets it unstuck).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Walk {
    walk: [f32; 2],
    face: [f32; 2],
}

impl Walk {
    fn straight(d: [f32; 2]) -> Self {
        Walk { walk: d, face: d }
    }
}

impl Mind {
    /// Cached tendencies for this seat's current style and skill.
    pub fn profile_weights(&self) -> Option<crate::name_profile::Weights> {
        self.profile_weights
    }

    pub fn new(skill: Skill, seed: u64) -> Self {
        Mind {
            name_profile: None,
            profile_weights: None,
            skill,
            decisions: Decisions::for_skill(seed, skill),
            experience: Default::default(),
            doing: Doing::Idle,
            dual_choices: arms::DualChoices::new(seed),
            tick: None,
            last_pad: HostPadState::default(),
            target: None,
            tracks: rustc_hash::FxHashMap::with_capacity_and_hasher(16, Default::default()),
            seen_scratch: Vec::new(),
            body_scratch: Vec::new(),
            slot: None,
            work: Default::default(),
            vitality: None,
            damage_tick: None,
            foot_plan: Default::default(),
            foot_refresh: false,
            reach: Default::default(),
            live_route: Default::default(),
            last_seen: None,
            radar: None,
            tracker: Default::default(),
            alert_until: None,
            hit_from: None,
            last_walk: None,
            stride: stride::Stride::new(seed),
            last_glance: None,
            radar_rng: Rng::new(seed ^ 0x0072_6164_6172),
            search: None,
            hand: Hand::new(seed),
            feet: Feet::new(seed),
            buttons: Buttons::new(seed),
            evasion: Evasion::default(),
            fidget: Fidget::new(seed ^ 0xf31a),
            grenade: crate::grenades::Thrower::new(seed ^ 0x6e_ade),
            combo: crate::weapons::Combo::new(seed ^ 0xc0_4b0),
            left: crate::weapons::LeftHand::default(),
            paired_pistol: Default::default(),
            follower: None,
            goal: None,
            stuck: Stuck::new(),
            moves: crate::moves::Moves::new(seed),
            roam: crate::roam::Roam::new(seed),
            kit: Kit::Fine,
            fight: Tactics::new(seed),
            last_threat: None,
            take: None,
            objective_belief: Default::default(),
            errands: Default::default(),
            recovering: false,
            gave_up: false,
            steer: None,
            navigated: false,
            emote: crate::emote::Emoter::new(crate::emote::DEFAULT_TAUNT, seed ^ 0x7ea_ba6),
            vehicles: Default::default(),
            glitches: crate::glitches::Glitches::Off,
            bounces: Vec::new(),
            known: Default::default(),
            floors: Default::default(),
            pair_word: None,
            glass_mask: None,
            asked: None,
            order: None,
            ended: None,
            route_pad: RoutePad::default(),
            show_off: crate::glitches::ShowOff::new(seed ^ 0x5b0_0ce),
            stunt: None,
            deadly: Vec::new(),
            practice: practice::Practice::new(seed),
            firefight: Default::default(),
            coop: crate::coop::State::new(seed ^ 0xc0_0f),
            warmup: warmup::Warmup::Over,
            seed,
        }
    }

    /// Who the bot can see this tick: enemies in its notice cone (or very
    /// near) with nothing solid between its eye and their chest or head.
    pub fn visible(p: &Perception, map: Option<&MapData>) -> Vec<Seen> {
        let mut seen = Vec::new();
        Self::visible_into(p, map, None, &mut seen);
        seen
    }

    fn visible_into(
        p: &Perception,
        map: Option<&MapData>,
        observed: Option<u16>,
        seen: &mut Vec<Seen>,
    ) {
        let Some(me) = p.me else { return };
        let eye = up(me.position, EYE);
        seen.extend(p.others.iter().copied().filter(|o| {
            // An actor (Firefight) is always an enemy, and the sight
            // filter has already kept only the actors in view.
            let actor = crate::firefight::is_actor(o.id);
            let enemy = p
                .objective
                .as_ref()
                .and_then(|g| g.juggernaut_opponent(o.id))
                .unwrap_or_else(|| crate::firefight::hostile(p, me.team, o));
            if !enemy
                || observed
                    .is_some_and(|mask| !actor && mask & crate::perceive::player_bit(o.id) == 0)
            {
                return false;
            }
            [CHEST, HEAD].into_iter().any(|h| {
                let part = up(o.position, h);
                let to = sub(part, eye);
                (len(to) < NOTICE_NEAR || angle_between(to, me.aim) < NOTICE_CONE)
                    && (observed.is_some() || map.is_none_or(|m| m.walls.clear(eye, part)))
                    && live::clear(eye, part, false)
            })
        }));
    }

    /// What the hand last saw of a tracked target (the sim's aim-motion
    /// metrics; docs/live/sim-bench/sim.md §6).
    pub fn aim_trace(&self) -> Option<AimTrace> {
        self.hand.trace()
    }

    pub(crate) fn invalidate_routes(&mut self) {
        self.live_route = Default::default();
        self.follower = None;
        self.goal = None;
        self.foot_plan = Default::default();
        self.foot_refresh = false;
        self.reach.clear();
        self.vehicles.clear_route();
    }

    pub(crate) fn release(&mut self, tick: u32) {
        self.dual_choices.new_life();
        self.invalidate_routes();
        self.vitality = None;
        self.damage_tick = None;
        self.target = None;
        self.doing = Doing::Idle;
        self.stuck.reset();
        self.take = None;
        self.errands.idle();
        self.recovering = false;
        self.fight.reset();
        self.hand.release();
        self.feet.stop();
        self.buttons.release();
        self.moves.release(tick);
        self.tracks.clear();
        self.last_seen = None;
        self.last_threat = None;
        self.radar = None;
        self.tracker.reset();
        self.alert_until = None;
        self.hit_from = None;
        self.last_walk = None;
        self.stride.reset();
        self.last_glance = None;
        self.search = None;
        self.decisions.died(tick);
        self.experience.new_life();
        self.evasion = Evasion::default();
        self.fidget.reset();
        self.grenade.reset();
        self.combo.reset();
        self.left.reset();
        self.paired_pistol.reset();
        self.show_off.reset();
        if let Some(site) = self.show_off_died_at() {
            self.mark_deadly(site);
        }
        self.stunt = None;
        self.cancel_order("died");
        self.vehicles.reset();
        self.firefight.release();
        self.coop.release();
        self.tick = None;
    }

    /// Plays in the Firefight match `ctx` (`crate::firefight`), or outside
    /// Firefight with `None`.
    pub fn set_firefight(&mut self, ctx: Option<std::sync::Arc<crate::firefight::Context>>) {
        self.firefight.set(ctx);
    }

    /// Assists in the co-op campaign `ctx` (`crate::coop`), or outside
    /// one with `None`.
    pub fn set_coop(&mut self, ctx: Option<std::sync::Arc<crate::coop::Context>>) {
        self.coop.set(ctx);
    }

    /// A glance at the tracker when one is due, taken with `chance` (the
    /// name's radar use): the dots it reads are remembered
    /// (`mind::tracker`); a glance not taken forgets nothing. Whether one
    /// was taken this tick.
    fn glance_at_tracker(&mut self, p: &Perception, interval: u32, chance: f32) -> bool {
        let due = self.last_glance.map_or_else(
            || p.tick % interval == self.slot.unwrap_or(0) % interval,
            |last| p.tick.wrapping_sub(last) >= interval,
        );
        if !due {
            return false;
        }
        self.last_glance = Some(p.tick);
        let dots = &p.observations.radar;
        let taken = !dots.is_empty() && self.radar_rng.unit() < chance;
        self.radar = dots.first().copied().filter(|_| taken);
        if let Some(at) = self.radar {
            self.search = Some((at, p.tick));
            let (lo, hi) = tracker::GLANCE_TICKS;
            let look = self.radar_rng.ticks(lo, hi);
            self.tracker
                .saw(dots, p.observations.radar_range, p.tick, look);
        }
        taken
    }

    /// The bearing of the newest shot heard that is not its own (`sounds`
    /// are the last few ticks'): where a hit from out of view came from,
    /// as far as a player can tell.
    fn shot_bearing(&self, eye: Vec3, sounds: &[ShotSound]) -> Option<Vec3> {
        let own = self.slot;
        sounds
            .iter()
            .filter(|s| s.shooter.is_none_or(|slot| Some(slot) != own))
            .filter(|s| dist_xy(s.at, eye) >= 1.0)
            .max_by_key(|s| s.tick)
            .map(|s| {
                let to = [s.at[0] - eye[0], s.at[1] - eye[1]];
                let l = to[0].hypot(to[1]);
                [eye[0] + 6.0 * to[0] / l, eye[1] + 6.0 * to[1] / l, eye[2]]
            })
    }

    /// Through a new target's reaction the feet keep on: the route under
    /// way, else last tick's walk.
    fn reaction_walk(
        &mut self,
        at: Vec3,
        tick: u32,
        map: Option<&MapData>,
        pad: &mut HostPadState,
        bodies: &[Vec3],
    ) -> Option<Walk> {
        match self
            .follower
            .as_ref()
            .filter(|f| !f.done())
            .and_then(Follower::goal)
        {
            Some(goal) => self.go(at, goal, tick, map, pad, bodies),
            None => self.last_walk,
        }
    }

    /// This frame's pad.
    pub fn step(&mut self, p: &Perception, map: Option<&MapData>) -> HostPadState {
        self.step_with_cues(p, map, &[], &[])
    }

    pub(crate) fn step_with_cues(
        &mut self,
        p: &Perception,
        map: Option<&MapData>,
        sounds: &[ShotSound],
        grenades: &[Grenade],
    ) -> HostPadState {
        self.step_observed(p, map, sounds, grenades, None)
    }

    pub(crate) fn step_observed(
        &mut self,
        p: &Perception,
        map: Option<&MapData>,
        sounds: &[ShotSound],
        grenades: &[Grenade],
        observed: Option<u16>,
    ) -> HostPadState {
        let mut seen = std::mem::take(&mut self.seen_scratch);
        let mut bodies = std::mem::take(&mut self.body_scratch);
        let pad = self.step_inner(p, map, sounds, grenades, observed, &mut seen, &mut bodies);
        seen.clear();
        bodies.clear();
        self.seen_scratch = seen;
        self.body_scratch = bodies;
        pad
    }

    fn step_inner(
        &mut self,
        p: &Perception,
        map: Option<&MapData>,
        sounds: &[ShotSound],
        grenades: &[Grenade],
        observed: Option<u16>,
        seen: &mut Vec<Seen>,
        bodies: &mut Vec<Vec3>,
    ) -> HostPadState {
        let mut pad = HostPadState::default();
        self.decisions.advance_mood(p.tick);
        let Some(me) = p.me else {
            self.release(p.tick);
            return pad;
        };
        if self.tick == Some(p.tick) {
            return self.last_pad;
        }
        if self.tick.is_some_and(|t| !reached(p.tick, t)) {
            // A new match can reset the clock without an intervening dead frame.
            self.release(p.tick);
        }
        let dt = self.tick.map_or(1, |t| p.tick.wrapping_sub(t)).clamp(1, 30);
        self.tick = Some(p.tick);
        self.gave_up = false;
        self.navigated = false;
        let aim = self.skill.aim();

        self.slot = p.observations.player.map(|(slot, _)| slot);
        self.work = crate::tuning::current().unwrap_or_default().work;
        let took_damage = self
            .vitality
            .is_some_and(|(shield, health)| me.shield < shield || me.health < health);
        self.vitality = Some((me.shield, me.health));
        // Every shield threshold below reads a fraction of the full shield,
        // which a handicap or the variant's shields can make less than 1.
        let me = relative_shield(me);
        if took_damage {
            let quiet = self
                .damage_tick
                .is_none_or(|t| p.tick.wrapping_sub(t) >= self.work.foot_plan_ticks);
            self.damage_tick = Some(p.tick);
            if quiet {
                self.expedite_vehicle_route();
            }
        }
        Self::visible_into(p, map, observed, seen);
        // Hit with nobody in view: it faces the newest shot it heard (the
        // HUD's damage arrow stands for no more), and is on its guard.
        if took_damage && seen.is_empty() {
            if let Some(at) = self.shot_bearing(up(me.position, EYE), sounds) {
                self.hit_from = Some((at, p.tick.wrapping_add(HIT_LOOK_TICKS)));
            }
            self.alert_until = Some(p.tick.wrapping_add(ALERT_TICKS));
        }
        if !seen.is_empty()
            || self
                .hit_from
                .is_some_and(|(_, until)| reached(p.tick, until))
        {
            self.hit_from = None;
        }
        // Lead comes from consecutive sight samples only. Losing LOS
        // drops the velocity immediately, even within reaction grace.
        self.tracks.retain(|id, _| seen.iter().any(|o| o.id == *id));
        for o in seen.iter() {
            let vel = self
                .tracks
                .get(&o.id)
                .filter(|t| (1..=3).contains(&p.tick.wrapping_sub(t.tick)))
                .map_or([0.0; 3], |t| {
                    scale(
                        sub(o.position, t.at),
                        TICKS / p.tick.wrapping_sub(t.tick) as f32,
                    )
                });
            self.tracks.insert(
                o.id,
                Track {
                    at: o.position,
                    tick: p.tick,
                    vel,
                },
            );
        }

        // Practising bounces (the superbounce mode, mind::practice): the
        // practice loop is the whole pad, and nothing is fought.
        if let Some(pad) = self.practice_pad(p, me, map, seen) {
            return pad;
        }
        // A bounce route plays the whole pad (mind::order).
        if let Some(pad) = self.order_pad(p, me, map, seen) {
            return pad;
        }
        let eye = up(me.position, EYE);
        let facing = angles(me.aim);
        // Where the view will face when this tick's reports land (mind::look).
        let ahead = self.hand.ahead(self.skill, facing);
        let behavior = self.decisions.behavior();
        let style = Style::with_behavior(self.skill, behavior);
        // The target (crate::decisions): the team's split, trades and
        // threats weigh tactics' nearest-and-in-front choice.
        // Count an actual visit once. Only an observed placement and the
        // bot's own feet can establish a successful or empty trip.
        let checked = match self.doing {
            Doing::Supply(goal) | Doing::Rearm(goal) => map.and_then(|m| {
                let items = p.observations.supplies.as_deref()?;
                let pad = m
                    .places
                    .pads
                    .iter()
                    .filter(|s| len(sub(s.at, goal)) <= 1.5)
                    .min_by(|a, b| len(sub(a.at, goal)).total_cmp(&len(sub(b.at, goal))))?;
                (len(sub(pad.at, me.position)) <= 2.
                    && crate::perceive::in_view(me, pad.at, 0.2, map))
                .then(|| (pad.at, items.iter().any(|s| s.site == pad.site)))
            }),
            _ => None,
        };
        self.experience.visit(me.position, checked);
        // Glance at the tracker (mind::tracker): every reaction's worth of
        // ticks between engagements, half as often in a fight. A dot can
        // move the search and the right stick, but cannot enter the
        // sight/lead list.
        let weights = self.profile_weights();
        let chance = weights.map_or_else(
            || 0.3 + 0.65 * crate::decisions::awareness(self.skill),
            |w| w.radar_use,
        );
        if seen.is_empty() {
            self.glance_at_tracker(p, aim.reaction.max(1), chance);
            // At a dot with nothing in view: another floor, or gone.
            self.tracker.arrive(me.position, map, p.tick);
        } else if self.glance_at_tracker(p, 2 * aim.reaction.max(1), chance) {
            // A dot close behind in a fight is worth a turn to check.
            let (lo, hi) = tracker::CHECK_TICKS;
            let ticks = self.radar_rng.ticks(lo, hi);
            self.tracker
                .check_behind(me.position, me.aim, seen, p.tick, ticks);
        }
        // A dot near puts it on its guard: no calm, and the next sighting
        // is an alert one.
        let on_guard = self.tracker.near(me.position, p.tick);
        if on_guard {
            self.alert_until = Some(p.tick.wrapping_add(ALERT_TICKS));
        }
        let alert = self
            .alert_until
            .is_some_and(|until| !reached(p.tick, until));
        let deciding = crate::timing::span(crate::timing::Stage::ThinkDecide);
        let (goal, mut intent) = self.decide(p, me, seen, map);
        drop(deciding);
        // The warm-up (mind::warmup): no target, so no shot, throw or
        // melee, until it is over or the bot is hurt.
        let warm_ticks = warmup::warmup_ticks(self.name_profile.map_or(self.seed, |n| n.seed));
        let warming = self.warmup.holding(p.tick, warm_ticks, took_damage);
        // A co-op Clanker (crate::coop) leaves a person's fight to them:
        // no target this tick, so no shot, throw or melee at it either,
        // while it keeps its place and takes its own enemies.
        if warming
            || intent
                .chosen
                .is_some_and(|o| self.coop.defers(&o, p, &me, weights))
        {
            intent.chosen = None;
        }
        // Team knowledge (crate::decisions::radio): a teammate's contact
        // call is where a fight is, at any range. Kept as a roam sighting
        // it makes roaming converge on it (§3.2), which the support walk
        // never does on a large map: its reach is tens of units and the
        // call's sender is usually far over that.
        for c in &self.decisions.inbox {
            self.roam.saw(c.at, c.tick);
        }
        if self.target.is_some() && intent.chosen.is_none() {
            self.expedite_vehicle_route();
        }
        let reaction = weights
            .filter(|_| crate::tuning::current().is_none_or(|t| t.reaction.is_none()))
            .map(|w| w.reaction_jitter);
        let chosen = intent.chosen.map(|o| {
            (
                o,
                self.fight
                    .focus_alert(o.id, p.tick, self.skill, reaction, alert),
            )
        });
        self.target = chosen.map(|(o, ready)| (o.id, ready));
        if let Some((o, _)) = chosen {
            self.last_seen = Some((o.id, o.position, p.tick));
            self.search = None;
            self.roam.saw(o.position, p.tick);
            self.last_threat = Some(p.tick);
        }
        if self
            .last_seen
            .is_some_and(|(_, _, t)| p.tick.wrapping_sub(t) > MEMORY_TICKS)
        {
            self.last_seen = None;
        }
        let calm = !on_guard
            && self
                .last_threat
                .is_none_or(|t| p.tick.wrapping_sub(t) > CALM_TICKS);

        // Weapons (section 3.6): only with arms read.
        let enemy_dist = chosen.map(|(o, _)| len(sub(up(o.position, CHEST), eye)));
        let arming = crate::timing::span(crate::timing::Stage::ThinkArms);
        self.kit = match me.arms {
            Some(a) => {
                let (st, errands, tick) = (&self.stuck, &self.errands, p.tick);
                let ff = &self.firefight;
                let co = &self.coop;
                arms::plan_with_personality(
                    &Situation {
                        arms: &a,
                        at: me.position,
                        enemy: chosen.map(|(o, _)| {
                            let velocity = self.tracks.get(&o.id).map_or([0.0; 3], |t| t.vel);
                            tactics::draw_distance(me.position, o.position, velocity)
                        }),
                        calm,
                        breather: !on_guard
                            && self
                                .last_threat
                                .is_none_or(|t| p.tick.wrapping_sub(t) > BREATHER_TICKS),
                        by_range: style.by_range,
                        pickups: if goal.is_some()
                            && [a.held, a.other].into_iter().flatten().any(|g| g.ready())
                        {
                            &[]
                        } else {
                            &p.pickups
                        },
                    },
                    |pk| {
                        st.blocked(pk.position, tick)
                            || errands.refused(pk.id, tick)
                            || ff.blocks(pk.position, p, &me, weights)
                            || co.leaves(pk, p, &me)
                            || p.objective
                                .as_ref()
                                .and_then(|o| o.hill.as_ref())
                                .is_some_and(|h| !h.contains(pk.position))
                    },
                    Some(behavior.personality),
                    weights.map(|w| (&mut self.dual_choices, w.dual_wield)),
                )
            }
            None => Kit::Fine,
        };
        drop(arming);
        // The objective (section 3.7). Carrying, nothing else counts: no
        // reload or switch (a switch drops the flag, the ball or the bomb),
        // no detour for a gun.
        let carrying = matches!(goal, Some(Goal::Carry(_) | Goal::Keep));
        if goal != Some(Goal::Keep) {
            self.decisions.map.leave_shelter();
        }
        // A reload or switch press under way is let go too: carrying is
        // not `weapon_allowed` in the buttons (mind::pad).
        if carrying || (self.grenade.busy() && matches!(self.kit, Kit::Dual(_))) {
            self.kit = Kit::Fine;
        }
        // A combo under way chose the gun (crate::weapons): no switch away.
        if self.combo.busy() && matches!(self.kit, Kit::Switch | Kit::Dual(_)) {
            self.kit = Kit::Fine;
        }
        // Shields: down under LOW_SHIELD, up again at SHIELD_BACK.
        let retreat_shield = weights.map_or(LOW_SHIELD, |w| LOW_SHIELD + 0.12 * w.retreat);
        if me.shield < retreat_shield {
            self.recovering = true;
        } else if me.shield >= SHIELD_BACK {
            self.recovering = false;
        }
        self.fight
            .signal(me.arms.as_ref(), self.kit, self.recovering, enemy_dist);

        // A weapon the plan seeks is the vehicle's errand too (§3.9,
        // `mount_plan`): held in the memory while it drives, so a far one
        // is ridden to and finished on foot rather than walked the whole
        // way across a large map.
        match self.kit {
            Kit::Seek(pk) | Kit::Dual(pk) => self.vehicles.errand = Some(pk.position),
            _ if self.vehicles.sight.riding.is_none() => self.vehicles.errand = None,
            _ => {}
        }

        // In a vehicle (bots.md, Vehicles; mind::ride): it drives or
        // shoots from its seat, and that is the whole pad.
        let riding = crate::timing::span(crate::timing::Stage::ThinkVehicle);
        let rode = self.ride(p, map, &me, chosen, seen, goal, dt);
        drop(riding);
        if let Some(pad) = rode {
            self.last_pad = pad;
            return pad;
        }
        let choosing = crate::timing::span(crate::timing::Stage::ThinkActivity);
        self.choose_activity(p, me, goal, &intent, calm, map);
        drop(choosing);
        // A vehicle to take or board (bots.md, Vehicles): boarding in a
        // fight too, taking only when calm; never carrying.
        let mounting = crate::timing::span(crate::timing::Stage::ThinkVehicle);
        let mount = self.mount_plan(
            p,
            map,
            &me,
            self.last_seen.map(|(_, at, _)| at),
            calm,
            goal,
            bodies,
        );
        drop(mounting);
        if let Some(id) = mount {
            self.doing = Doing::Mount(id);
        }
        bodies.clear();
        if !matches!(self.doing, Doing::Rearm(_)) {
            self.take = None;
            self.errands.idle();
        }
        // Glitches only fighting or roaming on foot, with the setting on;
        // a show-off only roaming.
        if !glitch_doing(self.doing) || self.glitches == crate::glitches::Glitches::Off {
            self.drop_glitches();
        }
        if !matches!(self.doing, Doing::Roam) {
            self.stunt = None;
        }

        let _acting = crate::timing::span(crate::timing::Stage::ThinkAct);
        // Where to look and where to go.
        bodies.extend(
            p.others
                .iter()
                .filter(|o| chosen.is_none_or(|(t, _)| t.id != o.id))
                .map(|o| o.position),
        );
        let mut look: Option<Vec3> = None;
        let mut walk: Option<Walk> = None;
        // Whom a grenade is for this tick (crate::grenades), and whether it
        // is closing in with a short gun.
        let mut mark: Option<crate::grenades::Mark> = None;
        let mut pushing = false;
        // The fight's aim, tracked after the grenade hand has had its say
        // (it may want the throw's line instead): the target, where it
        // stands and where the shot leads to, from the eye.
        let mut track: Option<(u32, Vec3, Vec3)> = None;
        let mut aim_error = None;
        let mut melee_press = None;
        if !matches!(self.doing, Doing::Fight(_)) {
            self.hand.lose_target();
            self.fight.stop_trigger(p.tick);
        }
        let traversal = self
            .follower
            .as_ref()
            .filter(|f| f.committed())
            .and_then(Follower::goal);
        match self.doing {
            _ if traversal.is_some() => {
                // The lift or jump already owns lateral input until landing.
                walk = traversal.and_then(|destination| {
                    self.go(me.position, destination, p.tick, map, &mut pad, bodies)
                });
            }
            Doing::Fight(_) => {
                let (o, ready) = chosen.unwrap();
                // The weapon in hand (tactics): the trigger, the lead
                // speed, the range it shoots at, and head, chest or feet.
                let held = me.arms.and_then(|a| a.held);
                // Held inside the gun's band, in the skill's bursts beyond
                // it (tactics::hold_pattern), longer for a spraying name.
                let spray = tactics::spray(weights);
                let span = len(sub(up(o.position, CHEST), eye));
                let band_far = |g: Option<arms::Gun>| {
                    g.map_or(arms::Role::Unknown.band().1, |g| g.reach().band.1)
                };
                let hold = tactics::hold_pattern(span, band_far(held), aim.burst, spray);
                let shot = Shot::of(held, me.arms.is_some(), &style, hold, SHOT_SPEED);
                // Rockets at a vehicle (bots.md, Vehicles; mind::ride): its
                // middle, no lead, held until locked.
                let locking = self.lock_on(&o, held, eye, me.aim, p.tick, aim.fire_cone);
                let clear = |at| map.is_none_or(|m| m.walls.clear(eye, at));
                let shield_down = p
                    .observations
                    .contacts
                    .iter()
                    .find(|c| c.id == o.id)
                    .and_then(|c| c.shield)
                    .is_some_and(|shield| shield <= 0.25);
                let height = crate::weapons::target_height(held, shield_down, shot.height);
                let preferred = up(o.position, height);
                let target = match locking {
                    Some((at, _)) => at,
                    None if clear(preferred) => preferred,
                    None => sight_point(map, eye, o.position),
                };
                let dist = len(sub(target, eye));
                let vel = match locking {
                    Some(_) => [0.0; 3],
                    None => self.tracks.get(&o.id).map_or([0.0; 3], |t| t.vel),
                };
                // The lead covers the shot's flight and the hand's own
                // delay (mind::look::lead_time).
                let projected = add(
                    target,
                    scale(vel, look::lead_time(self.skill, dist, shot.speed)),
                );
                let (led, shot_clear) = if clear(projected) {
                    (projected, true)
                } else {
                    (target, clear(target))
                };
                let reacted = reached(p.tick, ready);
                let blade = shot.role == arms::Role::Blade;
                let juggernaut = p.objective.as_ref().is_some_and(|o| o.am_juggernaut());
                let melee = self.kit == Kit::Melee || blade;
                // Running a softened target down for the beatdown
                // (tactics::finish_push).
                let mut finishing = false;
                if reacted {
                    let off = angle_between(sub(led, eye), me.aim);
                    // The body's width at this range (mind::look::fire_cone);
                    // a trigger already down stays down a little wider
                    // (tactics::HOLD_CONE).
                    let cone = look::fire_cone(aim.fire_cone, dist, shot.role);
                    let wide = tactics::HOLD_CONE * cone;
                    // B is the quick sword slash at arm's length. A target
                    // beyond that needs the sword's RT lunge.
                    let sword_lunge = blade
                        && shot_clear
                        && held.is_some_and(|g| g.ready())
                        && (MELEE_RANGE..shot.lunge).contains(&dist);
                    // A visible enemy can have a blocked aim point (e.g.
                    // the centre of its vehicle while a rider is in view).
                    // Fire while near the target: never dry, only in the
                    // weapon's range.
                    let can_fire = shot_clear && shot.in_range(dist) && shot.ready && !melee;
                    // A held trigger rides out a blocked tick or the range
                    // edge as it rides out the aim leaving the cone.
                    let can_hold = shot.ready && !melee && self.fight.holding();
                    let fired = if sword_lunge {
                        self.fight.trigger(
                            p.tick,
                            tactics::Pull::Tap(crate::weapons::MELEE_EVERY),
                            off < cone,
                            off < wide,
                        )
                    } else if can_fire || can_hold {
                        let locked = can_fire && locking.is_none_or(|(_, locked)| locked);
                        self.fight.trigger(
                            p.tick,
                            shot.pull,
                            off < cone && locked,
                            off < wide && locked,
                        )
                    } else {
                        self.fight.stop_trigger(p.tick);
                        false
                    };
                    let risky = behavior.melee_risk()
                        && !carrying
                        && self.decisions.posture != Posture::Withdraw;
                    // A target whose shield is down (seen, or after a long
                    // burst) is run down and beaten, not strafed at while
                    // its shield comes back.
                    finishing = !carrying
                        && self.decisions.posture != Posture::Withdraw
                        && tactics::finish_push(
                            held,
                            dist,
                            shield_down || self.combo.softened(self.skill),
                        );
                    let chest = sub(up(o.position, CHEST), eye);
                    // Name preference changes the margin at which it attempts
                    // a beatdown. Every bot strikes within normal arm's reach.
                    let angle = angle_between(chest, me.aim);
                    let opportunistic = !blade
                        && !carrying
                        && self.decisions.posture != Posture::Withdraw
                        && angle < 0.85
                        && weights
                            .is_some_and(|w| len(chest) < MELEE_RANGE * (1.0 + 0.25 * w.melee));
                    let in_melee = opportunistic
                        || tactics::melee_window(
                            len(chest),
                            angle,
                            held,
                            shield_down,
                            melee || risky || juggernaut || finishing,
                        );
                    // Glitches (crate::glitches) only where the fight is not
                    // obviously lost: not low, not withdrawing, nobody else
                    // close; a sword fly never into a group.
                    let oid = o.id;
                    let others = || seen.iter().filter(move |e| e.id != oid);
                    let glitch = crate::glitches::Gate {
                        setting: self.glitches,
                        carrying,
                        losing: self.recovering
                            || self.decisions.posture == Posture::Withdraw
                            || others().any(|e| dist_xy(e.position, me.position) < 8.0),
                        in_melee,
                        crowded: others().any(|e| dist_xy(e.position, o.position) < CLUSTER),
                    };
                    // Weapon skill (crate::weapons): the noob combo may hold
                    // or let go the trigger and switch; the melee finish;
                    // a glitch's presses.
                    let combo = self.combo.step(
                        &crate::weapons::ComboIn {
                            tick: p.tick,
                            target: Some(o.id),
                            dist,
                            on_target: shot_clear && off < cone,
                            reacted,
                            shield_down,
                            combo_chance: weights.map(|w| w.noob_combo),
                            held,
                            other: me.arms.filter(|a| a.left.is_none()).and_then(|a| a.other),
                            firing: fired,
                            glitch,
                        },
                        self.skill,
                    );
                    if combo.busy && matches!(self.kit, Kit::Switch | Kit::Reload) {
                        self.kit = Kit::Fine;
                    }
                    // A sword fly uses the blade's trigger to lunge.
                    let sword_fly = blade
                        && shot_clear
                        && combo.trick == Some(crate::glitches::Trick::SwordFly);
                    if (can_fire || can_hold || sword_lunge || sword_fly)
                        && combo.trigger.unwrap_or(fired)
                    {
                        pad.right_trigger = 1.0;
                    }
                    if combo.switch {
                        pad.buttons.set(SWITCH, true);
                    }
                    if combo.melee {
                        pad.buttons.set(MELEE, true);
                    }
                    if combo.reload {
                        pad.buttons.set(RELOAD, true);
                    }
                    if combo.jump {
                        pad.buttons.set(JUMP, true);
                    }
                    // Dual wielding: the left trigger fires the left gun, on
                    // the right's hold pattern; an automatic in each hand
                    // goes down and up with the right trigger.
                    if let Some(l) = me.arms.and_then(|a| a.left) {
                        let (lo, hi) = l.reach().fire;
                        let left_in_range = shot_clear && (lo..hi).contains(&dist) && !melee;
                        let aimed = |in_range| crate::weapons::LeftAim {
                            in_range,
                            on: off < cone,
                            near: off < wide,
                            pattern: match shot.pull {
                                tactics::Pull::Hold(pattern) => pattern,
                                _ => {
                                    tactics::hold_pattern(span, band_far(Some(l)), aim.burst, spray)
                                }
                            },
                            right: None,
                        };
                        let mut right_down = pad.right_trigger > 0.0;
                        if l.profile.dual == Some(arms::DualGun::Smg)
                            && let Some(right) =
                                held.filter(|g| g.profile.dual == Some(arms::DualGun::PlasmaPistol))
                        {
                            right_down =
                                self.paired_pistol.trigger(p.tick, &right, aimed(can_fire));
                            pad.right_trigger = if right_down { 1.0 } else { 0.0 };
                        }
                        let paired = matches!(shot.pull, tactics::Pull::Hold(_));
                        let left = crate::weapons::LeftAim {
                            right: paired.then_some(right_down),
                            ..aimed(left_in_range)
                        };
                        if self.left.trigger(p.tick, &l, left) {
                            pad.left_trigger = 1.0;
                        }
                    }
                    if in_melee && !sword_lunge && combo.trick.is_none() {
                        melee_press = Some(Tap::Melee(o.id));
                    }
                    // A grenade: the thrower rolls for it, more often into a
                    // group or before pushing in with a short gun.
                    mark = Some(crate::grenades::Mark {
                        at: o.position,
                        vel,
                        seen: true,
                    });
                    pushing = matches!(
                        shot.role,
                        arms::Role::Scatter | arms::Role::Spray | arms::Role::Blade
                    ) && dist > self.fight.band.1;
                    self.hand.wield(shot.role);
                    track = Some((o.id, sub(target, eye), sub(led, eye)));
                }
                // Until it reacts it walks on as it was and the hand starts
                // to turn (REACTION_GAIN, below); nothing is fired. Then its
                // footwork (crate::moves): strafing, keeping its range,
                // reacting to hits, backing to cover; with no ammunition it
                // runs straight in to melee.
                if !reacted {
                    self.hand.lose_target();
                    self.fight.stop_trigger(p.tick);
                }
                // Inside a held zone with room to move (the ball, the hill,
                // a territory: objective::within), the footwork goes on and
                // only its step out of the zone is taken away.
                let room = intent.anchor.filter(|&(at, radius)| {
                    radius >= objective::FOOTWORK_ROOM
                        && len(sub(me.position, at)) <= radius
                        && p.objective.as_ref().is_some_and(|o| o.zone_footwork())
                });
                if let Some((at, radius)) = intent.anchor.filter(|_| room.is_none()) {
                    if len(sub(me.position, at)) > radius {
                        walk = self.go(me.position, at, p.tick, map, &mut pad, bodies);
                    }
                } else if !reacted {
                    walk = self.reaction_walk(me.position, p.tick, map, &mut pad, bodies);
                } else {
                    let to = sub(o.position, me.position);
                    let flat = (to[0] * to[0] + to[1] * to[1]).sqrt().max(1e-6);
                    let fight = crate::moves::FightIn {
                        tick: p.tick,
                        skill: self.skill,
                        at: me.position,
                        foe: o.position,
                        shield: me.shield,
                        rush: (melee || juggernaut || finishing)
                            && self.decisions.posture != Posture::Withdraw,
                        retreat: self.recovering || self.decisions.posture == Posture::Withdraw,
                        // The combat side's signals (tactics): cover while
                        // reloading or switching in range, and its range band.
                        reloading: self.fight.wants_cover,
                        range: weights.map_or(self.fight.band, |w| w.spacing(self.fight.band)),
                    };
                    let mut st = crate::moves::Style::with_behavior(self.skill, behavior);
                    if let Some(w) = weights {
                        st.apply_weights(w);
                    }
                    let mv = self.moves.fight_with_style(&fight, map, bodies, st);
                    // Far over or under it and beyond the band: the route
                    // up or down, not a walk under its ledge.
                    let climb = map.is_some()
                        && room.is_none()
                        && !fight.retreat
                        && (o.position[2] - me.position[2]).abs() > CLIMB_GAP
                        && flat > fight.range.1;
                    let route = if climb {
                        self.go(me.position, o.position, p.tick, map, &mut pad, bodies)
                    } else {
                        None
                    };
                    if let Some(r) = route {
                        walk = Some(Walk {
                            walk: r.walk,
                            face: [to[0] / flat, to[1] / flat],
                        });
                    } else {
                        if mv.jump {
                            pad.buttons.set(JUMP, true);
                        }
                        if mv.crouch {
                            pad.buttons.set(CROUCH, true);
                        }
                        walk = Some(Walk {
                            walk: room.map_or(mv.walk, |(at, radius)| {
                                objective::within(mv.walk, me.position, at, radius)
                            }),
                            face: [to[0] / flat, to[1] / flat],
                        });
                        self.follower = None;
                    }
                }
            }
            Doing::Chase(at) => {
                walk = self.go(me.position, at, p.tick, map, &mut pad, bodies);
                if walk.is_none() || self.gave_up {
                    // Got there and nobody is here, or cannot get there.
                    self.last_seen = None;
                }
                // A grenade where they went out of view, now and then.
                let gone = self
                    .last_seen
                    .map_or(u32::MAX, |(_, _, t)| p.tick.wrapping_sub(t));
                if gone < COVER_GRENADE_TICKS {
                    // Banked or rolled round the corner, at Heroic and up.
                    mark = Some(crate::grenades::Mark {
                        at,
                        vel: [0.0; 3],
                        seen: false,
                    });
                }
            }
            Doing::HoldAngle(at) => {
                // Holding the corner keeps the last visible position as a
                // grenade target without revealing the player behind it.
                if let Some((_, last, tick)) = self.last_seen
                    && p.tick.wrapping_sub(tick) < COVER_GRENADE_TICKS
                {
                    mark = Some(crate::grenades::Mark {
                        at: last,
                        vel: [0.0; 3],
                        seen: false,
                    });
                }
                look = Some(up(at, CHEST));
                self.follower = None;
            }
            Doing::Recover(from) => {
                // Back away from it, facing it, while the shields come back;
                // once it has been out of sight a moment, stand and watch
                // that way instead of walking off across the map.
                look = Some(up(from, CHEST));
                let gone = self
                    .last_seen
                    .map_or(u32::MAX, |(_, _, t)| p.tick.wrapping_sub(t));
                if gone < RECOVER_BACK_TICKS {
                    walk = self.away(me.position, from, map, bodies);
                }
                self.follower = None;
            }
            Doing::Rearm(at) => {
                let pk = match self.kit {
                    Kit::Seek(pk) | Kit::Dual(pk) => Some(pk),
                    _ => None,
                };
                let near = dist_xy(me.position, at) < TAKE_RANGE;
                // A trip over its budget, or standing on one that does
                // not come: given up for a while (mind::errand).
                let on_trip =
                    pk.is_none_or(|pk| self.errands.step(pk.id, p.tick, dist_xy(me.position, at)));
                let other_kind =
                    pk.is_some_and(|pk| me.arms.is_some_and(|a| !a.carries(pk.gun.def)));
                let dual = matches!(self.kit, Kit::Dual(_));
                if !on_trip {
                    self.stuck.blacklist(at, p.tick);
                    self.take = None;
                } else if near && (other_kind || dual) {
                    // On it: hold the action button to take it. Walking over
                    // one of the same kind takes its ammunition by itself.
                    let id = pk.map_or(0, |pk| pk.id);
                    let since = match self.take {
                        Some((t, since)) if t == id => since,
                        _ => p.tick,
                    };
                    self.take = Some((id, since));
                    if p.tick.wrapping_sub(since) < TAKE_TICKS {
                        pad.buttons.set(if dual { SWITCH } else { RELOAD }, true);
                    } else {
                        // It will not come: out of reach (on a ledge, in
                        // a wall). Some other one.
                        self.stuck.blacklist(at, p.tick);
                        self.errands.refuse(id, p.tick);
                        self.take = None;
                    }
                } else {
                    walk = self.go(me.position, at, p.tick, map, &mut pad, bodies);
                    if self.gave_up || (walk.is_none() && !near && dist_xy(me.position, at) > 1.0) {
                        // No way there.
                        self.stuck.blacklist(at, p.tick);
                    }
                }
            }
            Doing::Vantage(v) => {
                if len(sub(me.position, v.at)) < 0.8 {
                    look = Some(up(v.watches, CHEST));
                    self.follower = None;
                } else {
                    walk = self.go(me.position, v.at, p.tick, map, &mut pad, bodies);
                    if walk.is_none() || self.gave_up {
                        self.stuck.blacklist(v.at, p.tick);
                    }
                }
            }
            Doing::Support(at) | Doing::Supply(at) => {
                walk = self.go(me.position, at, p.tick, map, &mut pad, bodies);
                if walk.is_none() && len(sub(me.position, at)) > 1.0 {
                    self.stuck.blacklist(at, p.tick);
                }
            }
            Doing::Roam => {
                let free = calm && goal.is_none() && !carrying && seen.is_empty();
                if self.stunt.is_none()
                    && self.show_off.due(p.tick, self.glitches, self.skill, free)
                {
                    self.stunt = self.pick_stunt(me.position, p.tick);
                }
                if !free && matches!(self.stunt, Some(Stunt::Bounce(..))) {
                    self.stunt = None;
                }
                if let Some(Stunt::Bounce(spot, run)) = self.stunt.clone() {
                    let (w, keep) =
                        self.bounce(spot, run, me.position, p.tick, map, &mut pad, bodies);
                    walk = w;
                    self.stunt = keep;
                } else {
                    walk = self.roam_walk(me.position, p, map, &mut pad, bodies);
                    // A crouch jump on the way.
                    if let Some(Stunt::Hop(run)) = &self.stunt {
                        match run.keys(p.tick) {
                            Some(k) => {
                                if k.jump {
                                    pad.buttons.set(JUMP, true);
                                }
                                if k.crouch {
                                    pad.buttons.set(CROUCH, true);
                                }
                            }
                            None => self.stunt = None,
                        }
                    }
                }
            }
            Doing::Carry(home) => {
                // Home along the nav mesh. It cannot shoot with the flag;
                // whoever is in its way at arm's length gets the flag.
                walk = self.go(me.position, home, p.tick, map, &mut pad, bodies);
                // No route yet (waiting on a plan, or off the mesh): head
                // straight for it rather than freeze with the flag.
                if walk.is_none() {
                    walk = carry_straight(me.position, home);
                }
                if let Some((o, ready)) = chosen
                    && len(sub(up(o.position, CHEST), eye)) < MELEE_RANGE * 1.3
                    && reached(p.tick, ready)
                {
                    look = Some(up(o.position, CHEST));
                    if angle_between(sub(up(o.position, CHEST), eye), me.aim) < 0.85 {
                        melee_press = Some(Tap::Melee(o.id));
                    }
                }
            }
            Doing::Keep => {
                let (at, to, foe) =
                    self.keep_ball(me.position, seen, p.tick, map, bodies, &mut pad);
                (look, walk) = (at, to);
                // A melee with the ball: the same reaction and the same aim
                // in front as any other.
                if let Some(o) = foe
                    && chosen.is_some_and(|(t, ready)| t.id == o.id && reached(p.tick, ready))
                    && angle_between(sub(up(o.position, CHEST), eye), me.aim) < 0.85
                {
                    melee_press = Some(Tap::Melee(o.id));
                }
            }
            Doing::Play(g) => {
                let (to, near_enough) = match g {
                    Goal::Go(at) | Goal::Hunt(_, at) => (at, 0.0),
                    Goal::Escort(at) => (at, ESCORT_RANGE),
                    Goal::Hold(at, r) => (at, r),
                    Goal::Carry(at) => (at, 0.0),
                    Goal::Keep => (me.position, 0.0),
                };
                // There by XY, within a step's height: a flag's or bomb's
                // origin is rarely at the unit's, and walking on at one
                // never gets closer (the stuck machine's repath loop).
                let there = dist_xy(me.position, to) <= near_enough.max(crate::nav::REACHED)
                    && (me.position[2] - to[2]).abs() <= near_enough.max(objective::TAKE_HEIGHT);
                // Hunting a Firefight actor close by: face where it is, so
                // the notice cone finds it.
                if let Goal::Hunt(id, at) = g
                    && crate::firefight::is_actor(id)
                    && len(sub(at, me.position)) < crate::firefight::HUNT_FACE
                {
                    look = Some(up(at, CHEST));
                }
                let precise = matches!(g, Goal::Go(_))
                    && self.decisions.order() == Some(crate::brain::Order::GoUntilCleared(to));
                if precise || !there {
                    walk = if precise {
                        self.go_until::<true>(me.position, to, p.tick, map, &mut pad, bodies)
                    } else {
                        self.go(me.position, to, p.tick, map, &mut pad, bodies)
                    };
                    if self.gave_up {
                        self.follower = None;
                    }
                } else {
                    // There: stand, facing where the enemy was last seen.
                    self.follower = None;
                    if let Some((_, at, _)) = self.last_seen {
                        look = Some(up(at, CHEST));
                    }
                }
            }
            Doing::Mount(_) => {
                let (w, l) = self.mount_step(me.position, me.aim, p.tick, map, &mut pad, bodies);
                walk = w;
                look = l.or(look);
            }
            // In a vehicle `ride` made the pad.
            Doing::Drive(_) | Doing::Ride(_) | Doing::Idle => {}
        }
        // Hit from out of view: it faces the shot's bearing at once.
        if seen.is_empty()
            && let Some((at, _)) = self.hit_from
        {
            look = Some(at);
        }
        // The tracker (mind::tracker): the nearest remembered dot. On the
        // way to it, into the route's turn toward it; standing, at it;
        // travelling elsewhere, only a glance at a new dot.
        if let Some(at) = self.tracker.nearest(me.position, p.tick)
            && seen.is_empty()
            && look.is_none()
            && traversal.is_none()
        {
            let toward = self
                .follower
                .as_ref()
                .filter(|f| f.goal().is_some_and(|goal| dist_xy(goal, at) < 1.5));
            let travelling = walk.is_some_and(|w| w.walk[0].hypot(w.walk[1]) > 0.1);
            if toward.is_some() || !travelling || self.tracker.glancing(p.tick) {
                let corner = toward.and_then(|f| f.corner(me.position));
                look = Some(up(corner.unwrap_or(at), CHEST));
            }
        }
        // Pre-aim (tactics): chasing, it looks where the enemy went while
        // that is in view of its eye and near the way it walks; otherwise
        // the travel look takes the route's next turn (`Hand::travel`).
        if look.is_none()
            && style.pre_aim
            && let Doing::Chase(at) = self.doing
        {
            look = tactics::pre_aim(me.position, at, walk.map(|w| w.walk))
                .filter(|&point| map.is_none_or(|m| m.walls.clear(eye, point)));
        }
        if !self.navigated {
            self.foot_plan.idle();
            self.foot_refresh = false;
            self.stuck.reset();
        }
        let taking_objective = matches!(self.doing, Doing::Play(_) | Doing::Fight(_))
            && p.objective.as_ref().is_some_and(|o| o.take_at(goal, me));
        if taking_objective {
            pad.buttons.set(RELOAD, true);
        }
        if !matches!(self.doing, Doing::Fight(_)) {
            self.moves.calm();
            self.combo.leave_fight(p.tick);
        }
        // The grenade hand (crate::grenades): the throw flown against the
        // map's walls (a flat floor without them); never dual wielding or
        // carrying.
        let floor = crate::grenades::Floor(mark.map_or(me.position[2], |m| m.at[2]));
        let world: &dyn crate::grenades::Solid = match map {
            Some(m) if !m.walls.tris.is_empty() => &m.walls,
            _ => &floor,
        };
        let mates: Vec<Vec3> = p
            .others
            .iter()
            .filter(|o| {
                p.objective
                    .as_ref()
                    .and_then(|g| g.juggernaut_opponent(o.id))
                    .map_or(p.teams && o.team == me.team, |opponent| !opponent)
            })
            .map(|o| o.position)
            .collect();
        let dual = me.arms.and_then(|a| a.left);
        if dual.is_none() {
            self.left.reset();
            self.paired_pistol.reset();
        }
        // The left gun is traded for a grenade only against a group, or
        // when it is dry with nothing to reload: never for one enemy
        // walking in, which both guns are for.
        let trade_left = dual.is_some_and(|l| {
            l.ammo.dry()
                || mark.is_some_and(|m| {
                    seen.iter()
                        .filter(|o| len(sub(o.position, m.at)) < crate::grenades::GROUP)
                        .count()
                        >= 2
                })
        });
        let nade = self.grenade.step_with_left(
            &crate::grenades::Moment {
                tick: p.tick,
                // A repeated frame returned the last pad above: always new.
                dt,
                eye,
                feet: me.position,
                aim: me.aim,
                mark,
                enemies: seen,
                mates: &mates,
                grenades: me.arms.map(|a| a.grenades),
                selected: me
                    .arms
                    .and_then(|a| crate::grenades::Kind::from_index(a.selected)),
                busy: carrying
                    || melee_press.is_some()
                    || taking_objective
                    || (dual.is_some() && !trade_left)
                    || self.combo.busy()
                    || self.stunt.is_some()
                    || warming,
                pushing,
            },
            world,
            self.skill,
            dual.is_some(),
            behavior.grenade_rate()
                * weights
                    .filter(|_| {
                        crate::tuning::current().is_none_or(|t| t.grenades_per_minute.is_none())
                    })
                    .map_or(1.0, |w| 0.7 + 0.8 * w.grenades),
        );
        // A camouflaged target that shows nothing (perceive::Cues) is
        // tracked with a worse hand: more error, a slower lock.
        let cloaked = track.is_some_and(|(id, _, _)| {
            crate::perceive::Cues::of(p, id).cloaked()
        });
        self.hand.obscure(self.skill, cloaked);
        // Aiming a throw: the hand turns to the throw's line instead of the
        // target (tracked still, so the flick and lag are the same hand's).
        match (track, nade.look) {
            (Some((id, raw, led)), at) => {
                let goal = at.map_or(led, |l| sub(l, eye));
                aim_error = Some(self.hand.track(
                    self.skill,
                    id,
                    p.tick,
                    facing,
                    [raw, goal],
                    behavior.aim_noise_extra(),
                ));
            }
            (None, Some(at)) => look = Some(at),
            (None, None) => {}
        }
        // A turn in a fight to check a dot close behind (mind::tracker):
        // off the target, so no trigger, until it is over.
        if matches!(self.doing, Doing::Fight(_))
            && let Some(at) = self.tracker.checking(p.tick)
        {
            aim_error = Some(angle_error(facing, angles(sub(up(at, CHEST), eye))));
            self.hand.lose_target();
            self.fight.stop_trigger(p.tick);
            pad.right_trigger = 0.0;
        }
        // Until its reaction passes (section 3.4) the hand already turns
        // toward the new target, at REACTION_GAIN; the trigger, melee and
        // grenade wait for it.
        if aim_error.is_none()
            && matches!(self.doing, Doing::Fight(_))
            && let Some((o, ready)) = chosen
            && !reached(p.tick, ready)
        {
            let to = angle_error(facing, angles(sub(sight_point(map, eye, o.position), eye)));
            aim_error = Some([to[0] * REACTION_GAIN, to[1] * REACTION_GAIN]);
        }
        if nade.throw {
            pad.left_trigger = 1.0;
        }
        if nade.swap {
            pad.buttons.set(SWAP_GRENADES, true);
        }

        // A glitch under way (crate::glitches) presses for itself.
        if nade.drop_left {
            pad.left_trigger = 0.0;
        }
        let tap = nade
            .drop_left
            .then_some(Tap::Switch)
            .or(melee_press)
            .or(match self.kit {
                Kit::Reload => Some(Tap::Reload),
                Kit::Switch => Some(Tap::Switch),
                _ => None,
            })
            .filter(|_| !self.combo.tricking());
        if let Some(b) = self.buttons.step(
            tap,
            p.tick,
            self.skill,
            !carrying
                && !pad.buttons.contains(RELOAD)
                && !pad.buttons.contains(SWITCH)
                && !nade.throw,
        ) {
            pad.buttons.set(b, true);
        }
        // A throw, reload, switch or melee lets go of the right trigger;
        // the left gun's trigger (dual wielding) does not, nor a glitch's
        // (it holds R and X together).
        if nade.throw
            || (!self.combo.tricking()
                && [RELOAD, SWITCH, MELEE]
                    .into_iter()
                    .any(|b| pad.buttons.contains(b)))
        {
            self.fight.stop_trigger(p.tick);
            pad.right_trigger = 0.0;
        }

        let dodge = if traversal.is_none() {
            self.evasion.dodge(p.tick, self.skill, &me, map, grenades)
        } else {
            None
        };
        if let Some((dir, jump)) = dodge {
            walk = Some(Walk {
                walk: dir,
                face: walk.map_or(dir, |w| w.face),
            });
            pad.buttons.set(JUMP, jump);
            pad.buttons.set(CROUCH, false);
            self.stuck.reset();
        }

        if aim_error.is_none() {
            let travel = walk.filter(|w| w.face[0].hypot(w.face[1]) > 1e-3);
            let look_angles = if let Some(at) = look {
                Some(angles(sub(at, eye)))
            } else if !matches!(self.doing, Doing::Fight(_)) {
                self.hand
                    .sound(eye, p.tick, map, sounds)
                    .map(|yaw| {
                        // A bearing gives a search direction, never a target or range.
                        self.search = Some((
                            [
                                me.position[0] + 6.0 * yaw.cos(),
                                me.position[1] + 6.0 * yaw.sin(),
                                me.position[2],
                            ],
                            p.tick,
                        ));
                        let base = travel.map_or(facing.0, |w| w.face[1].atan2(w.face[0]));
                        let limit = if travel.is_some() { 0.9 } else { 1.5 };
                        (base + wrap(yaw - base).clamp(-limit, limit), 0.0)
                    })
                    .or_else(|| {
                        travel.map(|w| {
                            let route = self.follower.as_ref().filter(|_| self.navigated);
                            let corner = route.and_then(|f| f.corner(me.position));
                            let ahead = route.and_then(Follower::waypoint);
                            self.hand.travel(eye, w.face, p.tick, map, corner, ahead)
                        })
                    })
            } else {
                None
            };
            aim_error = look_angles.map(|to| angle_error(ahead, to));
        }
        pad.right_stick = self.hand.steer(self.skill, aim_error, dt);
        if aim_error.is_none() && walk.is_none() && seen.is_empty() && pad.buttons.bits() == 0 {
            pad.right_stick = self.fidget.pad(u64::from(p.tick)).right_stick;
        } else {
            self.fidget.reset();
        }

        // A hop on an open straight run, as the name likes.
        let weights = self.profile_weights();
        let fighting = matches!(self.doing, Doing::Fight(_)) && !seen.is_empty();
        if let (Some(m), Some(w)) = (map, walk) {
            let eye = up(me.position, EYE);
            let open = seen.is_empty()
                && matches!(
                    self.doing,
                    Doing::Roam
                        | Doing::Chase(_)
                        | Doing::Support(_)
                        | Doing::Supply(_)
                        | Doing::Vantage(_)
                        | Doing::Rearm(_)
                        | Doing::Play(_)
                        | Doing::Carry(_)
                )
                && pad.buttons.bits() == 0
                && dodge.is_none()
                && self.stunt.is_none()
                && self.stuck.level == crate::stuck::Level::Moving
                && w.walk[0].hypot(w.walk[1]) > 0.9
                && !objective_approach(self.doing, me.position)
                && self.follower.as_ref().is_some_and(|f| {
                    self.navigated
                        && !f.committed()
                        && !f.stepping_off()
                        && f.corner(me.position).is_none()
                })
                && crate::moves::jumpable(m, me.position, w.walk)
                && m.walls.clear(eye, up(eye, 0.7));
            if self.stride.hop(weights, open, p.tick) {
                pad.buttons.set(JUMP, true);
            }
        }
        let jumping = pad.buttons.contains(JUMP);
        let jump = self.buttons.jump(jumping, p.tick);
        pad.buttons.set(JUMP, jump);
        if !jump
            && dodge.is_none()
            && self.stuck.level == crate::stuck::Level::Moving
            && walk.is_some_and(|w| w.walk[0].hypot(w.walk[1]) > 1e-3)
            && objective_approach(self.doing, me.position)
        {
            pad.buttons.set(CROUCH, true);
        }
        // A crouch jump's crouch is in the air: no slowing for it.
        let hop = matches!(self.stunt, Some(Stunt::Hop(_)))
            || self.follower.as_ref().is_some_and(Follower::crouch_jumping);
        let slow = if pad.buttons.contains(CROUCH) && !jump && !hop {
            0.55
        } else {
            1.0
        };
        self.last_walk = walk;
        let stride = stride::push(weights, fighting, self.navigated);
        let walk = self.feet.step(
            walk.map(|w| w.walk.map(|c| c * stride.lift)),
            dt,
            slow,
            stride.push,
            jump || dodge.is_some(),
            |d| map.is_none_or(|m| crate::moves::bend_clear(m, me.position, d)),
        );
        pad.left_stick = movement_stick(walk, ahead.0);
        // An emote over a dumb death: stand, crouch in rhythm, nothing
        // else. Never while an objective is live for it: carrying,
        // guarding, hunting a carrier, in or going to the hill.
        if let Some(crouch) = self
            .emote
            .step(me.position, !seen.is_empty(), goal.is_some(), p.tick)
        {
            pad = HostPadState::default();
            pad.buttons.set(CROUCH, crouch);
            self.hand.release();
            self.feet.stop();
            self.buttons.release();
            self.fidget.reset();
        }
        if pad.right_trigger > 0.
            && let Doing::Fight(target) = self.doing
        {
            self.experience.fired(me.position, target, p.tick);
        }
        self.last_pad = pad;
        pad
    }

    fn expedite_vehicle_route(&mut self) {
        self.vehicles.route_plan.expedite();
        self.vehicles.route_refresh = true;
    }

    /// Walks toward `goal` along the nav mesh (straight without one),
    /// getting unstuck on the way ([`Stuck`]). `None` once there, or with
    /// no way there. Sets `gave_up` when the stuck machine gives up on it.
    fn go(
        &mut self,
        at: Vec3,
        goal: Vec3,
        tick: u32,
        map: Option<&MapData>,
        pad: &mut HostPadState,
        bodies: &[Vec3],
    ) -> Option<Walk> {
        self.go_until::<false>(at, goal, tick, map, pad, bodies)
    }

    /// Notes what was made of the way ([`crate::stats::Steer`]).
    fn steered(&mut self, why: &'static str, path: [f32; 2], push: [f32; 2]) {
        let waypoint = self.follower.as_ref().and_then(Follower::waypoint);
        self.steer = Some(crate::stats::Steer { why, level: self.stuck.level.name(), path, push, waypoint });
    }

    /// A precise order leaves the final arrival check to its caller.
    fn go_until<const PRECISE: bool>(
        &mut self,
        at: Vec3,
        goal: Vec3,
        tick: u32,
        map: Option<&MapData>,
        pad: &mut HostPadState,
        bodies: &[Vec3],
    ) -> Option<Walk> {
        self.navigated = true;
        if let Some(walk) = self.hop_out(at, goal, map, pad) {
            self.steered("hop", walk.face, walk.walk);
            return Some(walk);
        }
        // Orders on freshly published terrain can lie far outside the
        // map's baked mesh. Never substitute a straight walk on failure.
        // Once the live mesh (`crate::live_nav`) holds both ends, the map's
        // own follower takes them, jumps and drops included.
        let meshed = map.is_some_and(|m| {
            m.nav.locate(at, 1.0).is_some() && m.nav.nearest(goal, 1.5, 1.0, 1.5).is_some()
        });
        if !meshed
            && let Some(crate::brain::Order::GoUntilCleared(_) | crate::brain::Order::Hold(..)) =
                self.decisions.order()
            && let Some(direction) = self.live_route.steer(at, goal, bodies)
        {
            self.follower = None;
            self.stuck.reset();
            return Some(Walk::straight(direction));
        }
        let (dir, waypoint, pace, follower_jump) = match map {
            None => {
                let d = [goal[0] - at[0], goal[1] - at[1]];
                let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                if l <= 1e-6 || (!PRECISE && l <= crate::nav::REACHED) {
                    return None;
                }
                (
                    [d[0] / l, d[1] / l],
                    Some(goal),
                    crate::nav::approach_pace(l),
                    false,
                )
            }
            Some(m) => {
                let committed = self.follower.as_ref().is_some_and(Follower::committed);
                if !committed && self.carrier_threat_changed(tick) {
                    self.foot_refresh = true;
                    self.foot_plan.expedite();
                }
                let needs_route = self
                    .follower
                    .as_ref()
                    .and_then(Follower::goal)
                    .is_none_or(|g| if PRECISE { g != goal } else { len(sub(g, goal)) > 1.0 });
                if !committed
                    && (needs_route || self.foot_refresh)
                    && self
                        .foot_plan
                        .ready(tick, self.slot, self.work.foot_plan_ticks, needs_route)
                {
                    self.foot_refresh = false;
                    // Around the edges it got stuck on, if it can be.
                    let path = self.decisions.map.path(
                        &m.nav,
                        at,
                        goal,
                        tick,
                        &self.stuck,
                        self.decisions.personality.caution,
                        &mut self.reach,
                    );
                    // Kept with the goal asked for: a goal off the mesh ends
                    // the path at the nearest point on it, and that is not
                    // a new goal.
                    self.follower = path.map(|p| Follower::new(p, u64::from(tick)).toward(goal));
                    if self.follower.is_none() {
                        self.steered("no_path", [0.0; 2], [0.0; 2]);
                        return None;
                    }
                } else if !committed && !self.foot_refresh {
                    self.foot_plan.idle();
                }
                let f = self.follower.as_mut()?;
                let s = f.steer_until(
                    at,
                    u64::from(tick),
                    |d, reach| crate::moves::standable_within(m, at, d, reach),
                    PRECISE,
                );
                if s.replan {
                    let done = f.done();
                    if s.traversing
                        && let Some(entry) = f.waypoint()
                    {
                        self.stuck.blacklist(entry, tick);
                        self.gave_up = true;
                    }
                    self.follower = None;
                    self.steered("new_path", s.dir, [0.0; 2]);
                    return (!done).then_some(Walk::straight([0.0, 0.0]));
                }
                if s.crouch {
                    pad.buttons.set(CROUCH, true);
                }
                if s.traversing {
                    if s.jump {
                        pad.buttons.set(JUMP, true);
                    }
                    self.stuck.reset();
                    let clear = f.committed() || crate::moves::headroom(m, at, s.dir);
                    let dir = if clear { s.dir } else { [0.0; 2] };
                    self.steered(if clear { "link" } else { "no_headroom" }, s.dir, dir);
                    return Some(Walk::straight(dir));
                }
                (s.dir, f.waypoint(), f.pace(at), s.jump)
            }
        };
        let u = self.stuck.step(tick, at, Some(dir), waypoint, Some(goal));
        if u.repath {
            self.follower = None;
            self.gave_up = true;
            self.steered("given_up", dir, [0.0; 2]);
            return Some(Walk::straight([0.0, 0.0]));
        }
        if u.crouch {
            pad.buttons.set(CROUCH, true);
        }
        let planned_step =
            map.is_some() && self.follower.as_ref().is_some_and(Follower::stepping_off);
        // Try the other side if an unstick sidestep is blocked, then
        // fall back to the path direction. The path steers planned jumps
        // and drops directly toward their next waypoint.
        let sidestep = match (map, u.dir) {
            _ if planned_step => None,
            (Some(m), Some(d)) if !crate::moves::standable(m, at, d) => {
                let mirrored = Self::mirror_across(d, dir);
                crate::moves::standable(m, at, mirrored).then_some(mirrored)
            }
            (_, d) => d,
        };
        let mut walk = if planned_step {
            dir
        } else {
            crate::moves::around_bodies_safe(map, at, sidestep.unwrap_or(dir), bodies)
        };
        let wants_jump = follower_jump || u.jump;
        let already_jumping = pad.buttons.contains(JUMP);
        let jumping = (wants_jump || already_jumping)
            && map.is_none_or(|m| planned_step || crate::moves::jumpable(m, at, walk));
        if wants_jump && jumping {
            pad.buttons.set(JUMP, true);
        }
        if !jumping
            && (already_jumping
                || map.is_some_and(|m| {
                    if planned_step {
                        !crate::moves::headroom(m, at, walk)
                    } else {
                        let reach = waypoint.map_or(1.0, |w| dist_xy(w, at));
                        !crate::moves::standable_within(m, at, walk, reach)
                    }
                }))
        {
            walk = [0.0; 2];
        }
        self.steered(if walk == [0.0; 2] { "unsafe_step" } else { "path" }, dir, walk);
        Some(Walk {
            walk: if sidestep.is_some() || jumping {
                walk
            } else {
                walk.map(|c| c * pace)
            },
            face: dir,
        })
    }

    /// Held off the walking map, where every safe step is refused: a hop to
    /// any side with ground beside it ([`crate::stuck::trap`]).
    fn hop_out(&mut self, at: Vec3, goal: Vec3, map: Option<&MapData>, pad: &mut HostPadState) -> Option<Walk> {
        let m = map?;
        if self.follower.as_ref().is_some_and(Follower::committed) {
            return None;
        }
        let hop = self.stuck.trap.step(at, goal, |d| {
            let beside = [at[0] + d[0] * 1.5, at[1] + d[1] * 1.5, at[2]];
            m.nav.nearest(beside, 1.0, 1.5, 2.5).is_some()
        })?;
        self.follower = None;
        pad.buttons.set(CROUCH, false);
        pad.buttons.set(JUMP, hop.jump);
        Some(Walk::straight(hop.dir))
    }

    /// `d` mirrored across the line of `axis` (its forward part kept, its
    /// side flipped).
    fn mirror_across(d: [f32; 2], axis: [f32; 2]) -> [f32; 2] {
        let l = axis[0].hypot(axis[1]).max(1e-6);
        let u = [axis[0] / l, axis[1] / l];
        let along = d[0] * u[0] + d[1] * u[1];
        [2.0 * along * u[0] - d[0], 2.0 * along * u[1] - d[1]]
    }

    /// Stops any glitch under way (crate::glitches): the fight trick in
    /// the combo and the show-off. A path that makes the whole pad itself
    /// and returns early (a vehicle's seat) must call this first.
    pub(crate) fn drop_glitches(&mut self) {
        self.combo.drop_trick();
        self.stunt = None;
    }

    /// Roaming (crate::roam): a new goal when there is none or it is
    /// reached, and the walk to it.
    fn roam_walk(
        &mut self,
        at: Vec3,
        p: &Perception,
        map: Option<&MapData>,
        pad: &mut HostPadState,
        bodies: &[Vec3],
    ) -> Option<Walk> {
        if self.goal.is_none() || self.follower.as_ref().is_none_or(Follower::done) {
            self.goal = self.roam_goal(at, p.tick, map, &p.pickups);
            self.follower = None;
        }
        let g = self.goal?;
        let walk = self.go(at, g, p.tick, map, pad, bodies);
        if walk.is_none() || self.gave_up {
            self.goal = None;
        }
        walk
    }

    /// A show-off (crate::glitches): a super bounce at a spot of this
    /// map's within [`BOUNCE_REACH`], else a crouch jump.
    /// The show-off bounce site a death now came from: a stunt or a
    /// show-off route that has left the ground there.
    fn show_off_died_at(&self) -> Option<Vec3> {
        match &self.stunt {
            Some(Stunt::Bounce(spot, Some(run))) if run.left_ground() => Some(spot.stand),
            _ => self.show_off_flown(),
        }
    }

    /// Never show off at `site` again this match ([`Mind::deadly`]).
    pub(crate) fn mark_deadly(&mut self, site: Vec3) {
        if self.is_deadly(site) {
            return;
        }
        if self.deadly.len() >= DEADLY_SITES {
            self.deadly.remove(0);
        }
        self.deadly.push(site);
    }

    /// Whether this bot died showing off at `site` this match.
    pub(crate) fn is_deadly(&self, site: Vec3) -> bool {
        self.deadly.iter().any(|&d| {
            dist_xy(d, site) < crate::stuck::BLACKLIST_RADIUS && (d[2] - site[2]).abs() < 1.0
        })
    }

    fn pick_stunt(&mut self, at: Vec3, tick: u32) -> Option<Stunt> {
        // With a crouch spot to prime at, a bounce is a route: prime,
        // then the spot (an unprimed landing does not bounce). A proven
        // site before a likely one, then the nearest, not given up on; the
        // plan looks at that one only, so a map with hundreds of spots
        // costs a show-off a few queries. A site that needs a drop is
        // taken from its launch floor when the plan finds one.
        if !self.known.crouches.is_empty() {
            let site = self
                .known
                .sites
                .iter()
                .filter(|s| {
                    s.plays()
                        && dist_xy(s.bounce.stand, at) < BOUNCE_REACH
                        && !self.stuck.blocked(s.bounce.stand, tick)
                        && !self.is_deadly(s.bounce.stand)
                })
                .min_by(|a, b| {
                    (!a.proven())
                        .cmp(&!b.proven())
                        .then(dist_xy(a.bounce.stand, at).total_cmp(&dist_xy(b.bounce.stand, at)))
                })
                .copied();
            if let Some(site) = site {
                self.asked = Some(order::Asked {
                    to: at,
                    mode: crate::bounce_route::Mode::Fun,
                    show_off: true,
                    site: Some(site),
                    crouch: None,
                    plain: false,
                });
                return None;
            }
        }
        let spot = self
            .bounces
            .iter()
            .filter(|b| {
                dist_xy(b.stand, at) < BOUNCE_REACH
                    && !self.stuck.blocked(b.stand, tick)
                    && !self.is_deadly(b.stand)
            })
            .min_by(|a, b| dist_xy(a.stand, at).total_cmp(&dist_xy(b.stand, at)))
            .copied();
        if let Some(b) = spot {
            return Some(Stunt::Bounce(b, None));
        }
        let mac = crate::glitches::plan(crate::glitches::Trick::CrouchJump);
        Some(Stunt::Hop(crate::glitches::Run::new(mac, tick)))
    }

    /// A super bounce: the walk to behind the spot along the nav mesh,
    /// then the run at it ([`crate::glitches::BounceRun`]). The walk this
    /// tick, and the stunt to keep (`None` when it is over or there is no
    /// way there).
    fn bounce(
        &mut self,
        spot: crate::glitches::Bounce,
        run: Option<crate::glitches::BounceRun>,
        at: Vec3,
        tick: u32,
        map: Option<&MapData>,
        pad: &mut HostPadState,
        bodies: &[Vec3],
    ) -> (Option<Walk>, Option<Stunt>) {
        let mut run = match run {
            Some(r) => r,
            None => {
                let from = spot.from();
                let walk = self.go(at, from, tick, map, pad, bodies);
                if self.gave_up {
                    self.stuck.blacklist(spot.stand, tick);
                    return (walk, None);
                }
                if walk.is_some() && dist_xy(at, from) > 0.3 {
                    return (walk, Some(Stunt::Bounce(spot, None)));
                }
                if dist_xy(at, from) > 1.0 {
                    // No way there.
                    self.stuck.blacklist(spot.stand, tick);
                    return (None, None);
                }
                self.follower = None;
                let seed = u64::from(tick) ^ 0xb0_0b5;
                crate::glitches::BounceRun::new(spot, self.glitches.bounce_tries(), tick, seed)
            }
        };
        let o = run.step(at, tick);
        if o.jump {
            pad.buttons.set(JUMP, true);
        }
        // Facing the way it comes in, the stick as the run asks.
        let face = if spot.drift[0].hypot(spot.drift[1]) > 1e-3 {
            spot.drift
        } else {
            let d = [run.target[0] - at[0], run.target[1] - at[1]];
            let l = d[0].hypot(d[1]).max(1e-6);
            [d[0] / l, d[1] / l]
        };
        let walk = Walk {
            walk: o.walk.unwrap_or([0.0, 0.0]),
            face,
        };
        if o.done.is_some() {
            return (Some(walk), None);
        }
        (Some(walk), Some(Stunt::Bounce(spot, Some(run))))
    }

    /// A step away from `from` on the nav mesh (straight back, else to one
    /// side or the other), with footing checks for turns around bodies.
    fn away(&self, at: Vec3, from: Vec3, map: Option<&MapData>, bodies: &[Vec3]) -> Option<Walk> {
        let a = sub(at, from);
        let flat = (a[0] * a[0] + a[1] * a[1]).sqrt().max(1e-6);
        let d = [a[0] / flat, a[1] / flat];
        let on_mesh = |d: [f32; 2]| map.is_none_or(|m| crate::moves::standable(m, at, d));
        let side = [-d[1], d[0]];
        [d, side, [-side[0], -side[1]]]
            .into_iter()
            .find(|&d| on_mesh(d))
            .map(|d| Walk::straight(crate::moves::around_bodies_safe(map, at, d, bodies)))
    }

    /// Somewhere to roam to (crate::roam): where enemies were seen
    /// lately, a weapon worth taking, or somewhere new, not where it has
    /// just been; reachable, and none it got stuck going to.
    fn roam_goal(
        &mut self,
        at: Vec3,
        tick: u32,
        map: Option<&MapData>,
        pickups: &[crate::arms::Pickup],
    ) -> Option<Vec3> {
        let m = map?;
        if let Some(g) = self.goal {
            self.roam.visit(g, tick);
        }
        self.roam.visit(at, tick);
        let here = m.nav.poly_near(at);
        let st = &self.stuck;
        // One search that runs out answers the other candidates from the
        // same polygon (nav::Reach): the answers a corridor search gives.
        let reach = &mut self.reach;
        let mut ok = |c: Vec3| {
            !st.blocked(c, tick)
                && here.is_some_and(|h| {
                    m.nav
                        .poly_near(c)
                        .is_some_and(|i| i == h || m.nav.reaches(h, i, reach))
                })
        };
        let mut places =
            self.roam
                .candidates(at, tick, &m.nav, pickups, &m.places.starts, self.skill);
        self.decisions.map.safe_first(&mut places, tick);
        places.into_iter().map(|(_, at)| at).find(|&at| ok(at))
    }
}

mod ride;
/// Whether a glitch (crate::glitches) may run while doing `doing`: only
/// fighting or roaming on foot. An allowlist, so anything else (a vehicle
/// to mount, drive or ride in when those land, an objective, a pickup)
/// never has one.
pub(crate) fn glitch_doing(doing: Doing) -> bool {
    matches!(doing, Doing::Fight(_) | Doing::Roam)
}

/// The part of a player standing at `at` a shot or a look goes for: its
/// chest when clear from `eye`, else its head when that is (a head over a
/// parapet), else its chest.
fn sight_point(map: Option<&MapData>, eye: Vec3, at: Vec3) -> Vec3 {
    let (chest, head) = (up(at, CHEST), up(at, HEAD));
    match map {
        Some(m) if !m.walls.clear(eye, chest) && m.walls.clear(eye, head) => head,
        _ => chest,
    }
}

/// A carrier with no route home walks straight at it until it is there
/// (XY): `None` once there.
fn carry_straight(at: Vec3, home: Vec3) -> Option<Walk> {
    let d = [home[0] - at[0], home[1] - at[1]];
    let l = d[0].hypot(d[1]);
    (l > 1.0).then(|| Walk::straight([d[0] / l, d[1] / l]))
}

fn objective_approach(doing: Doing, at: Vec3) -> bool {
    let Doing::Play(Goal::Go(to) | Goal::Hold(to, _) | Goal::Escort(to)) = doing else {
        return false;
    };
    (to[2] - at[2]).abs() < 1.2 && dist_xy(to, at) < 3.0
}

mod strategy;

#[cfg(test)]
mod fight_tests;
#[cfg(test)]
mod tests;
