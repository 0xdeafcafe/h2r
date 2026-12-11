//! A converted Halo 3 equipment's numbers: the extension area the converter
//! writes past a Halo 2 `eqip`'s retail root (`h3_convert::arsenal`, the
//! `h3_*` fields of `item.txt`'s `eqip`), read by offset the way the water
//! values are ([`crate::water`]).

use sim_tags::formats::TagFormat;

/// `eqip +0x17c`: the kind (low half) and the charges (high half).
pub const KIND_AT: u32 = 0x17c;
/// The floats of the area, by offset.
pub const DURATION_AT: u32 = 0x180;
pub const DANGER_RADIUS_AT: u32 = 0x184;
pub const MINIMUM_DEPLOYMENT_DISTANCE_AT: u32 = 0x188;
pub const AWARENESS_TIME_AT: u32 = 0x18c;
pub const ARM_TIME_AT: u32 = 0x190;
pub const SELF_DESTRUCT_TIME_AT: u32 = 0x194;
pub const TRIGGER_TIME_AT: u32 = 0x198;
pub const TRIGGER_VELOCITY_AT: u32 = 0x19c;
pub const NOISE_RADIUS_AT: u32 = 0x1a0;
pub const FLASH_RADIUS_AT: u32 = 0x1a4;
pub const RECHARGE_AT: u32 = 0x1a8;
pub const SPAWN_RADIUS_AT: u32 = 0x1b4;
pub const SPAWN_VELOCITY_AT: u32 = 0x1b8;
pub const FLAGS_AT: u32 = 0x1bc;
/// The datum of the converted object the cover spawns (`h3_spawned_object`'s
/// tag reference, the datum word after its group).
pub const SPAWNED_OBJECT_AT: u32 = 0x1c4;

/// The datum of a tag reference that names nothing.
pub const NO_OBJECT: u32 = u32::MAX;

/// The kinds of Halo 3 equipment the step knows, by the code the converter
/// writes (`h3_convert::arsenal::Deployable::code`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    BubbleShield = 1,
    PowerDrain = 2,
    Regenerator = 3,
    TripMine = 4,
    GravLift = 5,
    Flare = 6,
    Jammer = 7,
    InstantCover = 8,
    /// The variant's custom powerup: a pickup, never deployed.
    CustomPowerup = 9,
}

impl Kind {
    /// The kind a code names; `None` for 0 (no Halo 3 kind) and the rest.
    pub fn from_code(code: u16) -> Option<Kind> {
        Some(match code {
            1 => Kind::BubbleShield,
            2 => Kind::PowerDrain,
            3 => Kind::Regenerator,
            4 => Kind::TripMine,
            5 => Kind::GravLift,
            6 => Kind::Flare,
            7 => Kind::Jammer,
            8 => Kind::InstantCover,
            9 => Kind::CustomPowerup,
            _ => return None,
        })
    }

    /// Whether a unit deploys it (the custom powerup is picked up).
    pub fn deployable(self) -> bool {
        self != Kind::CustomPowerup
    }

    /// The kind's name, for logs.
    pub fn word(self) -> &'static str {
        match self {
            Kind::BubbleShield => "bubble shield",
            Kind::PowerDrain => "power drain",
            Kind::Regenerator => "regenerator",
            Kind::TripMine => "trip mine",
            Kind::GravLift => "grav lift",
            Kind::Flare => "flare",
            Kind::Jammer => "jammer",
            Kind::InstantCover => "instant cover",
            Kind::CustomPowerup => "custom powerup",
        }
    }
}

/// One equipment's numbers. A zero where the tag had none: [`super::rules`]
/// takes its own default there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub kind: Kind,
    pub charges: i16,
    /// Seconds a deployed item lasts.
    pub duration: f32,
    pub danger_radius: f32,
    pub minimum_deployment_distance: f32,
    pub awareness_time: f32,
    pub arm_time: f32,
    pub self_destruct_time: f32,
    pub trigger_time: f32,
    pub trigger_velocity: f32,
    pub noise_radius: f32,
    pub flash_radius: f32,
    /// The bubble's shield recharge scales: delay, rate, ceiling.
    pub recharge: [f32; 3],
    pub spawn_radius: f32,
    pub spawn_velocity: f32,
    pub flags: u32,
    /// The datum of the object the instant cover spawns; all ones for none
    /// (a tag that names none, or an object that did not convert).
    pub spawned_object: u32,
}

impl Params {
    /// A kind with every number zero: the rules' defaults apply.
    pub fn bare(kind: Kind) -> Params {
        Params {
            kind,
            charges: 1,
            duration: 0.0,
            danger_radius: 0.0,
            minimum_deployment_distance: 0.0,
            awareness_time: 0.0,
            arm_time: 0.0,
            self_destruct_time: 0.0,
            trigger_time: 0.0,
            trigger_velocity: 0.0,
            noise_radius: 0.0,
            flash_radius: 0.0,
            recharge: [0.0; 3],
            spawn_radius: 0.0,
            spawn_velocity: 0.0,
            flags: 0,
            spawned_object: NO_OBJECT,
        }
    }

    /// The numbers of the definition whose root `word` reads by offset, or
    /// `None` for a definition not in Halo 3's format or one the converter
    /// gave no kind (a Halo 3 grenade or powerup pickup).
    pub fn read(format: TagFormat, word: &dyn Fn(u32) -> u32) -> Option<Params> {
        if !crate::lookup::has_data(format) {
            return None;
        }
        let head = word(KIND_AT);
        let kind = Kind::from_code((head & 0xffff) as u16)?;
        let f = |at: u32| f32::from_bits(word(at));
        Some(Params {
            kind,
            charges: (head >> 16) as u16 as i16,
            duration: f(DURATION_AT),
            danger_radius: f(DANGER_RADIUS_AT),
            minimum_deployment_distance: f(MINIMUM_DEPLOYMENT_DISTANCE_AT),
            awareness_time: f(AWARENESS_TIME_AT),
            arm_time: f(ARM_TIME_AT),
            self_destruct_time: f(SELF_DESTRUCT_TIME_AT),
            trigger_time: f(TRIGGER_TIME_AT),
            trigger_velocity: f(TRIGGER_VELOCITY_AT),
            noise_radius: f(NOISE_RADIUS_AT),
            flash_radius: f(FLASH_RADIUS_AT),
            recharge: [f(RECHARGE_AT), f(RECHARGE_AT + 4), f(RECHARGE_AT + 8)],
            spawn_radius: f(SPAWN_RADIUS_AT),
            spawn_velocity: f(SPAWN_VELOCITY_AT),
            flags: word(FLAGS_AT),
            spawned_object: match word(SPAWNED_OBJECT_AT) {
                0 => NO_OBJECT,
                datum => datum,
            },
        })
    }
}
