//! Dialogue (lane 4): `20afb0` to `210000`.
//!
//! The pattern island (`20c440`): how one pattern of the AI dialogue globals (`adlg` `+0x8`,
//! 64 bytes an element, `tag-defs-data/defs/adlg.txt`) matches an event and which candidate line it
//! makes.
//!
//! | Address | Port | What it decides |
//! |---|---|---|
//! | `20bb70` | [`is_turret`] | a vehicle whose definition's type word (`+0x1f0`) is 6, a turret |
//! | `20bbb0` | [`matches_object_type`] | an object against a pattern's cause or subject type ([`ObjectType`]) |
//! | `20c2f0` | [`matches_ai_type_name`] | an object (its vehicle, its weapon) against a pattern's AI type name |
//! | `20c440` | [`evaluate_pattern`] | the whole pattern: its keys, types, names and [`SpatialRelation`], then its [`SpeakerType`]'s search, and the candidate appended |
//!
//! A pattern's weight starts at 1. Each key the pattern leaves open while the event names one
//! scales it (0.8 for hostility and damage type, 0.6 for an actor type), a `none` type 0.8, a
//! matched AI type name 2, a matched spatial relation 1.5; the vocalization's `weight` (`+0x34`)
//! multiplies the result.
//!
//! The pattern's [`SpeakerType`] picks a speaker search, each in a child module that answers the
//! speaker and the four values the search writes ([`SpeakerSearch`]):
//!
//! | Module | Searches | Speaker types |
//! |---|---|---|
//! | `eligibility` | `20d8c0`: the vocalization a unit says for the pattern, with its weight | subject, cause |
//! | `nearby` | `20e720` (friends, enemies, the leader, a peer) and `20e460` (a squad or group's actors) | friend, enemy, leader, peer, squad |
//! | `groups` | `20ea60` (the subject's vehicle), `20ec80` (its joint) and `20eeb0` (its clump) | vehicle, joint, joint leader, clump |
//! | `facts` | the actor facts the searches share, such as whether an actor leads | none |
//!
//! The player weighting (`20e190`, [`player_weighting`]) of a speaker stays the guest's.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::l2;
use crate::seats;
use crate::x;

mod eligibility;
mod facts;
mod groups;
mod nearby;
mod selection;

use eligibility::dialogue_unit_can_vocalize;
use groups::{dialogue_find_speaker_clump, dialogue_find_speaker_joint, dialogue_find_speaker_vehicle};
use nearby::{dialogue_find_speaker, dialogue_find_speaker_ai_index};

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x20bb70, "dialogue::is_turret"),
    (0x20bbb0, "dialogue::matches_object_type"),
    (0x20c2f0, "dialogue::matches_ai_type_name"),
    (0x20c440, "dialogue::evaluate_pattern"),
];

/// Functions of this module called from outside the AI: the pattern evaluation, which the guest's
/// dialogue event (`20cbd0`) and reply (`20cdc0`) call for each pattern of a dialogue type.
pub const ENTRIES: &[Entry] = &[Entry::new(0x20c440, Sig::new(&[Reg::Edi], 11, RetKind::None), thunk_20c440).replaces_guest()];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `edi` the pattern; stack 0 the vocalizations block, 1 the subject, 2 the cause, 3 the parent
/// vocalisation, 4 the AI index, 5 to 8 the event's hostility, subject actor type, cause actor type
/// and damage type words, 9 the candidate array, 10 a pointer to its count (`ret 0x2c`).
fn thunk_20c440<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        let event = PatternEvent {
            vocalizations: args.stack(0),
            subject: args.stack(1),
            cause: args.stack(2),
            parent: args.stack(3),
            ai: args.stack(4),
            hostility: args.stack(5) as u16,
            subject_actor_type: args.stack(6) as u16,
            cause_actor_type: args.stack(7) as u16,
            damage_type: args.stack(8) as u16,
        };
        evaluate_pattern(cx, args.edi(), &event, args.stack(9), args.stack(10)).await;
        Ret::none()
    })
}

/// `[0x4e3b44]`: the tag index, 16 bytes a tag with its definition at `+8`.
const TAG_INDEX: u32 = 0x004e_3b44;

/// Object header and body kinds the matcher names (`+0xaa` of the body, `+3` of the header).
const BIPED: u8 = 0;
const VEHICLE: u8 = 1;
const PROJECTILE: u8 = 5;

/// Body offsets of the objects the matcher reads.
mod body {
    /// The definition tag handle.
    pub const DEFINITION: u32 = 0x0;
    /// The parent object.
    pub const PARENT: u32 = 0x14;
    /// The forward vector, three floats.
    pub const FORWARD: u32 = 0x70;
    /// The object's kind.
    pub const KIND: u32 = 0xaa;
    /// Unit flags; bit 2 is set once the unit is dead.
    pub const UNIT_FLAGS: u32 = 0x10a;
    /// The unit's actor.
    pub const UNIT_ACTOR: u32 = 0x12c;
    /// The unit's player.
    pub const UNIT_PLAYER: u32 = 0x13c;
    /// The seat the unit rides in, -1 for none.
    pub const UNIT_SEAT: u32 = 0x1fc;
    /// The unit's current weapon slot, a signed byte.
    pub const UNIT_WEAPON_SLOT: u32 = 0x212;
    /// The unit's weapons, one word a slot.
    pub const UNIT_WEAPONS: u32 = 0x218;
    /// The signed offset of the unit's dialogue block in its body; the block's first word is the
    /// `udlg` tag.
    pub const UNIT_DIALOGUE_BLOCK: u32 = 0x342;
    /// The vehicle's driver.
    pub const VEHICLE_DRIVER: u32 = 0x248;
    /// The vehicle's gunner.
    pub const VEHICLE_GUNNER: u32 = 0x24c;
}

/// The vehicle definition's type word that is a turret (`+0x1f0`).
const VEHICLE_TYPE: u32 = 0x1f0;
const TURRET: u16 = 6;
/// The object definition's AI properties block (`+0x5c` the count, `+0x60` the address); an
/// element's `+4` is its AI type name.
const AI_PROPERTIES_COUNT: u32 = 0x5c;
const AI_PROPERTIES: u32 = 0x60;
const AI_TYPE_NAME: u32 = 0x4;
/// The projectile definition's byte `+0x128`: 0x15 and 0x16 are grenades.
const PROJECTILE_DETONATION: u32 = 0x128;
const GRENADES: [u8; 2] = [0x15, 0x16];
/// The `udlg` flags byte (`+8`); bit 0 is female.
const DIALOGUE_FLAGS: u32 = 0x8;
/// The actor's player weighting cache (`20e190`): the byte `+0x2e0` set while the float `+0x2e4` holds this
/// tick's weighting; the actor's update clears the byte.
const ACTOR_WEIGHTING_CACHED: usize = 0x2e0;
const ACTOR_WEIGHTING: usize = 0x2e4;
/// The actor team the heretic type names.
const HERETIC_TEAM: i16 = 6;

/// `[0x44ae88]`: the scale of a key the pattern leaves open and the event names, and of `none`.
const OPEN_KEY_SCALE: f32 = 0.8;
/// `[0x44ae8c]`: the scale of an actor type the pattern leaves open and the event names.
const OPEN_ACTOR_TYPE_SCALE: f32 = 0.6;
/// `[0x45dc0c]`: the scale of a matched AI type name.
const AI_TYPE_NAME_SCALE: f32 = 2.0;
/// `[0x43ff08]`: the scale of a matched spatial relation.
const SPATIAL_SCALE: f32 = 1.5;

/// The pattern's object types (`cause_type` `+0x24`, `subject_type` `+0x26`), as `20bbb0`'s
/// table of 25 cases tells them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectType {
    None,
    Player,
    Actor,
    Biped,
    Body,
    Vehicle,
    Projectile,
    ActorOrPlayer,
    Turret,
    UnitInVehicle,
    UnitInTurret,
    Driver,
    Gunner,
    Passenger,
    Postcombat,
    PostcombatWon,
    PostcombatLost,
    PlayerMasterchief,
    PlayerDervish,
    Heretic,
    MajorlyScary,
    LastManInVehicle,
    Male,
    Female,
    Grenade,
}

impl ObjectType {
    const ALL: [ObjectType; 25] = [
        Self::None,
        Self::Player,
        Self::Actor,
        Self::Biped,
        Self::Body,
        Self::Vehicle,
        Self::Projectile,
        Self::ActorOrPlayer,
        Self::Turret,
        Self::UnitInVehicle,
        Self::UnitInTurret,
        Self::Driver,
        Self::Gunner,
        Self::Passenger,
        Self::Postcombat,
        Self::PostcombatWon,
        Self::PostcombatLost,
        Self::PlayerMasterchief,
        Self::PlayerDervish,
        Self::Heretic,
        Self::MajorlyScary,
        Self::LastManInVehicle,
        Self::Male,
        Self::Female,
        Self::Grenade,
    ];

    /// The type a pattern's word names; none past the table (retail's `cmp 0x18; ja`, a negative
    /// word among them), which no object matches.
    pub fn from_word(word: u16) -> Option<Self> {
        Self::ALL.get(usize::from(word)).copied()
    }
}

/// The pattern's spatial relation (`+0x2c`) of the cause to the subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpatialRelation {
    None,
    VeryNear,
    Near,
    MediumRange,
    Far,
    VeryFar,
    InFrontOf,
    Behind,
    Above,
    Below,
}

impl SpatialRelation {
    const ALL: [SpatialRelation; 10] = [
        Self::None,
        Self::VeryNear,
        Self::Near,
        Self::MediumRange,
        Self::Far,
        Self::VeryFar,
        Self::InFrontOf,
        Self::Behind,
        Self::Above,
        Self::Below,
    ];

    /// The relation a pattern's word names; none past the table, which never holds.
    pub fn from_word(word: i16) -> Option<Self> {
        usize::try_from(word).ok().and_then(|i| Self::ALL.get(i).copied())
    }

    /// Whether the cause stands so to the subject: `delta` the cause's position less the subject's,
    /// `forward` the subject's forward vector. The squared distance bands are 1, 6.25, 25 and 100;
    /// in front and behind are within 3 units and on the side of the subject's facing; above and
    /// below are more than a unit up or down. `None` holds always.
    pub fn holds(self, delta: [f32; 3], forward: [f32; 3]) -> bool {
        let [dx, dy, dz] = delta;
        let d2 = dz * dz + dy * dy + dx * dx;
        let facing = || forward[2] * dz + forward[1] * dy + forward[0] * dx;
        match self {
            Self::None => true,
            Self::VeryNear => 1.0 >= d2,
            Self::Near => 6.25 >= d2 && d2 > 1.0,
            Self::MediumRange => 25.0 >= d2 && d2 > 6.25,
            Self::Far => 100.0 >= d2 && d2 > 25.0,
            Self::VeryFar => d2 > 100.0,
            Self::InFrontOf => 9.0 > d2 && facing() > 0.0,
            Self::Behind => 9.0 > d2 && 0.0 > facing(),
            Self::Above => dz > 1.0,
            Self::Below => -1.0 > dz,
        }
    }
}

/// Who says the pattern's line (`+0x8`), and which of the guest's searches finds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeakerType {
    Subject,
    Cause,
    Friend,
    Target,
    Enemy,
    Vehicle,
    Joint,
    Squad,
    Leader,
    JointLeader,
    Clump,
    Peer,
}

impl SpeakerType {
    const ALL: [SpeakerType; 12] = [
        Self::Subject,
        Self::Cause,
        Self::Friend,
        Self::Target,
        Self::Enemy,
        Self::Vehicle,
        Self::Joint,
        Self::Squad,
        Self::Leader,
        Self::JointLeader,
        Self::Clump,
        Self::Peer,
    ];

    /// The type a pattern's word names; none past the table (`cmp 0xb; ja`), which finds no one.
    pub fn from_word(word: i16) -> Option<Self> {
        usize::try_from(word).ok().and_then(|i| Self::ALL.get(i).copied())
    }
}

/// One pattern of the dialogue globals as `20c440` reads it, at a guest address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pattern {
    /// `+0x2`: the vocalization the pattern says, an index of the vocalizations block.
    pub vocalization: i16,
    /// `+0x8`.
    pub speaker_type: i16,
    /// `+0xc`: 0 the subject listens, 1 the cause, anything else no one.
    pub listener_target: i16,
    /// `+0x14`, `+0x16`: 0 leaves the key open.
    pub hostility: u16,
    pub damage_type: u16,
    /// `+0x20`, `+0x22`: one more than the actor type, 0 leaves it open.
    pub subject_actor_type: u16,
    pub cause_actor_type: u16,
    /// `+0x24`, `+0x26`: [`ObjectType`] words.
    pub cause_type: u16,
    pub subject_type: u16,
    /// `+0x28`, `+0x30`: string ids, 0 leaves them open.
    pub cause_ai_type_name: u32,
    pub subject_ai_type_name: u32,
    /// `+0x2c`: a [`SpatialRelation`] word.
    pub spatial_relation: i16,
}

impl Pattern {
    /// The pattern's bytes as the element holds them (64 bytes).
    pub fn from_bytes(b: &[u8; 0x40]) -> Self {
        let i16_at = |o: usize| l2::rd16(b, o) as i16;
        Pattern {
            vocalization: i16_at(0x2),
            speaker_type: i16_at(0x8),
            listener_target: i16_at(0xc),
            hostility: l2::rd16(b, 0x14),
            damage_type: l2::rd16(b, 0x16),
            subject_actor_type: l2::rd16(b, 0x20),
            cause_actor_type: l2::rd16(b, 0x22),
            cause_type: l2::rd16(b, 0x24),
            subject_type: l2::rd16(b, 0x26),
            cause_ai_type_name: l2::rd32(b, 0x28),
            spatial_relation: i16_at(0x2c),
            subject_ai_type_name: l2::rd32(b, 0x30),
        }
    }

    fn read(cx: &mut AiCx, at: u32) -> Self {
        let mut b = [0u8; 0x40];
        cx.mem_read(at, &mut b);
        Self::from_bytes(&b)
    }
}

/// What a dialogue event hands `20c440` besides the pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatternEvent {
    /// The guest address of the dialogue globals' vocalizations block: the count (`+0`) and the
    /// address (`+4`) of its 96-byte elements.
    pub vocalizations: u32,
    /// The objects the event is about, none when it has none.
    pub subject: u32,
    pub cause: u32,
    /// The vocalisation the event answers, none for a fresh event: the speaker searches take it.
    pub parent: u32,
    /// The AI index (a squad or group, as `ai` values encode them) the squad search walks.
    pub ai: u32,
    /// The event's keys, all ones when it names none.
    pub hostility: u16,
    pub subject_actor_type: u16,
    pub cause_actor_type: u16,
    pub damage_type: u16,
}

/// The four values a speaker search writes through its pointers, as `20c440`'s locals start
/// them: none, none, 0 and 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeakerSearch {
    /// The candidate's word `+0xc`.
    pub found: u32,
    /// The vocalization the speaker says (the low word counts).
    pub vocalization: u32,
    /// The speaker's weight for the line.
    pub weight: f32,
    /// The player weighting (`20e190`) of the speaker.
    pub player_weight: f32,
}

impl Default for SpeakerSearch {
    fn default() -> Self {
        Self { found: NONE, vocalization: NONE, weight: 0.0, player_weight: 0.0 }
    }
}

/// The line a matched pattern proposes: one 20-byte element of the event's candidate array.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// `+0x0`, a word (`+0x2` is left as it is).
    pub vocalization: u16,
    /// `+0x4`.
    pub speaker: u32,
    /// `+0x8`: the pattern's listener target.
    pub listener: u32,
    /// `+0xc`.
    pub found: u32,
    /// `+0x10`: the player weighting times the speaker's weight times the pattern's.
    pub weight: f32,
}

/// Bytes of a candidate element.
const CANDIDATE: u32 = 0x14;

impl Candidate {
    /// Writes the candidate at index `count` of the array at `array` and counts it, as `20cb28` does.
    fn append(&self, cx: &mut AiCx, array: u32, count: u32) {
        let index = cx.mem_i16(count);
        let at = array.wrapping_add((i32::from(index) as u32).wrapping_mul(CANDIDATE));
        cx.mem_write(at, &self.vocalization.to_le_bytes());
        cx.set_mem_u32(at.wrapping_add(0x4), self.speaker);
        cx.set_mem_u32(at.wrapping_add(0x8), self.listener);
        cx.set_mem_u32(at.wrapping_add(0xc), self.found);
        cx.set_mem_u32(at.wrapping_add(0x10), self.weight.to_bits());
        cx.mem_write(count, &index.wrapping_add(1).to_le_bytes());
    }
}

/// Whether an object kind is a unit (a biped or a vehicle), as `1 << kind & 3` tests it.
fn is_unit(kind: u8) -> bool {
    1u32.wrapping_shl(u32::from(kind)) & 3 != 0
}

fn mem_u8(cx: &mut AiCx, at: u32) -> u8 {
    let mut b = [0u8; 1];
    cx.mem_read(at, &mut b);
    b[0]
}

/// The definition of the tag `handle` names, as `[[0x4e3b44] + (handle & 0xffff) * 16 + 8]`.
fn definition(cx: &mut AiCx, handle: u32) -> u32 {
    let tags = cx.mem_u32(TAG_INDEX);
    cx.mem_u32(tags.wrapping_add((handle & 0xffff) << 4).wrapping_add(8))
}

/// The AI type name of an object's definition: the first element of its AI properties, none
/// when the block is empty.
fn ai_type_name(cx: &mut AiCx, object: u32) -> Option<u32> {
    let tag = l2::body_u32(cx, object, body::DEFINITION);
    let def = definition(cx, tag);
    if cx.mem_u32(def.wrapping_add(AI_PROPERTIES_COUNT)) as i32 <= 0 {
        return None;
    }
    let block = cx.mem_u32(def.wrapping_add(AI_PROPERTIES));
    Some(cx.mem_u32(block.wrapping_add(AI_TYPE_NAME)))
}

/// `114480` (`eax` a unit): the unit's `udlg` tag, the first word of the block at its body's offset
/// `+0x342`.
fn unit_dialogue(cx: &AiCx, unit: u32) -> u32 {
    let at = i32::from(l2::body_u16(cx, unit, body::UNIT_DIALOGUE_BLOCK) as i16);
    l2::body_u32(cx, unit, at as u32)
}

/// `cbd50` (`eax` a unit, `cx` a slot): the weapon the unit holds in the slot (`+0x218 + 4 * slot`), none for slot -1.
fn unit_weapon(cx: &AiCx, unit: u32, slot: i16) -> u32 {
    if slot == -1 {
        return NONE;
    }
    l2::body_u32(cx, unit, (body::UNIT_WEAPONS as i32 + 4 * i32::from(slot)) as u32)
}

/// `20e190` (`eax` a unit): the player weighting of the unit's actor: 0 for a unit with no actor, the actor's
/// cached weighting while it has one, else the guest's walk of the players, which fills the cache.
pub async fn player_weighting(cx: &mut AiCx<'_>, unit: u32) -> f32 {
    let actor = l2::body_u32(cx, unit, body::UNIT_ACTOR);
    if actor == NONE {
        return 0.0;
    }
    let record = cx.actor(Handle::from_raw(actor));
    if record.bytes[ACTOR_WEIGHTING_CACHED] != 0 {
        return l2::rdf(&record.bytes, ACTOR_WEIGHTING);
    }
    x::ai::dialogue_player_weighting(cx, unit).await
}

/// `1b8c80` (`edx` an object): the outermost vehicle of the vehicles the object rides in or is,
/// walking the parents while they are vehicles; none when the object is no vehicle.
fn outermost_vehicle(cx: &AiCx, object: u32) -> u32 {
    let (mut found, mut at) = (NONE, object);
    while at != NONE && l2::body_u8(cx, at, body::KIND) == VEHICLE {
        found = at;
        at = l2::body_u32(cx, at, body::PARENT);
    }
    found
}

/// The vehicle a seated unit rides in: its parent when the unit has a seat and the parent's header
/// is a vehicle's.
fn seated_vehicle(cx: &AiCx, unit: u32) -> Option<u32> {
    if l2::body_u16(cx, unit, body::UNIT_SEAT) == 0xffff {
        return None;
    }
    let parent = l2::body_u32(cx, unit, body::PARENT);
    (cx.obj(parent).kind == VEHICLE).then_some(parent)
}

/// Whether `unit` drives or guns `vehicle`.
fn operates(cx: &AiCx, vehicle: u32, unit: u32) -> bool {
    l2::body_u32(cx, vehicle, body::VEHICLE_GUNNER) == unit || l2::body_u32(cx, vehicle, body::VEHICLE_DRIVER) == unit
}

/// `20bb70` (`ecx` an object): whether its definition's vehicle type (`+0x1f0`) is a turret.
pub fn is_turret(cx: &mut AiCx, object: u32) -> bool {
    let tag = l2::body_u32(cx, object, body::DEFINITION);
    let def = definition(cx, tag);
    cx.mem_i16(def.wrapping_add(VEHICLE_TYPE)) as u16 == TURRET
}

/// `20bbb0` (stack 0 an [`ObjectType`] word, 1 an object, 2 a pointer to the pattern's weight or
/// null; `ret 0xc`): whether the object is of the type. No object is only of type `none`, and
/// `none` scales the weight by 0.8.
pub async fn matches_object_type(cx: &mut AiCx<'_>, kind: u16, object: u32, weight: Option<&mut f32>) -> bool {
    if object == NONE {
        return kind == 0;
    }
    let object_kind = l2::body_u8(cx, object, body::KIND);
    let unit = is_unit(object_kind);
    let actor = if unit { l2::body_u32(cx, object, body::UNIT_ACTOR) } else { NONE };
    let Some(kind) = ObjectType::from_word(kind) else {
        return false;
    };
    let dead = (l2::body_u8(cx, object, body::UNIT_FLAGS) >> 2) & 1 != 0;
    match kind {
        ObjectType::None => {
            if let Some(w) = weight {
                *w *= OPEN_KEY_SCALE;
            }
            true
        }
        ObjectType::Player => unit && l2::body_u32(cx, object, body::UNIT_PLAYER) != NONE,
        ObjectType::Actor => actor != NONE,
        ObjectType::Biped => object_kind == BIPED && !dead,
        ObjectType::Body => object_kind == BIPED && dead,
        ObjectType::Vehicle => object_kind == VEHICLE && !is_turret(cx, object),
        ObjectType::Projectile => object_kind == PROJECTILE,
        ObjectType::ActorOrPlayer => {
            unit && (l2::body_u32(cx, object, body::UNIT_PLAYER) != NONE || l2::body_u32(cx, object, body::UNIT_ACTOR) != NONE)
        }
        ObjectType::Turret => {
            if !(unit && object_kind == VEHICLE) {
                return false;
            }
            let root = crate::top_tail::ai_get_root_vehicle(cx, object);
            is_turret(cx, root)
        }
        ObjectType::UnitInVehicle => unit && l2::body_u16(cx, object, body::UNIT_SEAT) != 0xffff,
        ObjectType::UnitInTurret => {
            let Some(vehicle) = (if unit { seated_vehicle(cx, object) } else { None }) else {
                return false;
            };
            let root = crate::top_tail::ai_get_root_vehicle(cx, vehicle);
            is_turret(cx, root)
        }
        ObjectType::Driver | ObjectType::Gunner | ObjectType::Passenger => {
            let Some(vehicle) = (if unit { seated_vehicle(cx, object) } else { None }) else {
                return false;
            };
            let driver = l2::body_u32(cx, vehicle, body::VEHICLE_DRIVER) == object;
            let gunner = l2::body_u32(cx, vehicle, body::VEHICLE_GUNNER) == object;
            match kind {
                ObjectType::Driver => driver,
                ObjectType::Gunner => gunner,
                _ => !driver && !gunner,
            }
        }
        ObjectType::Postcombat | ObjectType::PostcombatWon | ObjectType::PostcombatLost => {
            if actor == NONE {
                return false;
            }
            let clump = cx.actor(Handle::from_raw(actor)).clump();
            if clump == NONE || l2::clump(cx.ai, clump).o26() != 1 {
                return false;
            }
            match kind {
                ObjectType::Postcombat => true,
                // `26bc60`: 1 when the AI's side outnumbers, 2 when it is outnumbered.
                won_or_lost => {
                    let balance = crate::clumps::queries::clump_calculate_postombat_result(cx, clump).await as u16;
                    balance == if won_or_lost == ObjectType::PostcombatWon { 1 } else { 2 }
                }
            }
        }
        ObjectType::PlayerMasterchief | ObjectType::PlayerDervish => {
            if !unit {
                return false;
            }
            let player = l2::body_u32(cx, object, body::UNIT_PLAYER);
            if player == NONE {
                return false;
            }
            let representation = cx.player(player).state();
            representation == if kind == ObjectType::PlayerMasterchief { 0 } else { 1 }
        }
        ObjectType::Heretic => actor != NONE && cx.actor(Handle::from_raw(actor)).team() == HERETIC_TEAM,
        ObjectType::MajorlyScary => actor != NONE && crate::perception::actor_is_majorly_scary(cx, actor),
        ObjectType::LastManInVehicle => {
            let Some(vehicle) = (if unit { seated_vehicle(cx, object) } else { None }) else {
                return false;
            };
            if !operates(cx, vehicle, object) {
                return false;
            }
            let root = outermost_vehicle(cx, vehicle);
            // `c8b80` and `c8f60`, walked in Rust ([`crate::seats`]).
            for seat in seats::unit_seats(cx, root) {
                let occupant = seats::seat_occupant(cx, seat.unit, seat.seat);
                if occupant != NONE && occupant != object && operates(cx, seat.unit, occupant) {
                    return false;
                }
            }
            true
        }
        ObjectType::Male | ObjectType::Female => {
            if !unit {
                return false;
            }
            let dialogue = unit_dialogue(cx, object);
            if dialogue == NONE {
                return false;
            }
            let def = definition(cx, dialogue);
            let female = mem_u8(cx, def.wrapping_add(DIALOGUE_FLAGS)) & 1 != 0;
            female == (kind == ObjectType::Female)
        }
        ObjectType::Grenade => {
            if object_kind != PROJECTILE {
                return false;
            }
            let tag = l2::body_u32(cx, object, body::DEFINITION);
            let def = definition(cx, tag);
            GRENADES.contains(&mem_u8(cx, def.wrapping_add(PROJECTILE_DETONATION)))
        }
    }
}

/// `20c2f0` (stack 0 an object, 1 a string id, 2 a pointer to the pattern's weight or null; `ret
/// 0xc`): whether the AI type name of the object's definition is the string, else (for a unit) of
/// the vehicle that carries it (`1caa10` of a vehicle parent it has a seat in), else of the weapon
/// in its current slot ([`unit_weapon`]). A match scales the weight by 2.
pub async fn matches_ai_type_name(cx: &mut AiCx<'_>, object: u32, name: u32, weight: Option<&mut f32>) -> bool {
    if object == NONE {
        return false;
    }
    let matched = 'found: {
        if ai_type_name(cx, object) == Some(name) {
            break 'found true;
        }
        if !is_unit(l2::body_u8(cx, object, body::KIND)) {
            break 'found false;
        }
        if let Some(vehicle) = seated_vehicle(cx, object) {
            let root = crate::top_tail::ai_get_root_vehicle(cx, vehicle);
            if root != NONE && ai_type_name(cx, root) == Some(name) {
                break 'found true;
            }
        }
        let slot = i16::from(l2::body_u8(cx, object, body::UNIT_WEAPON_SLOT) as i8);
        let weapon = unit_weapon(cx, object, slot);
        weapon != NONE && ai_type_name(cx, weapon) == Some(name)
    };
    if matched && let Some(w) = weight {
        *w *= AI_TYPE_NAME_SCALE;
    }
    matched
}

/// An event's key against the pattern's: a pattern key of 0 is open (the weight scales by `open`
/// when the event names one: neither 0 nor all ones), any other must be the event's.
fn exact_key(pattern: u16, event: u16, weight: &mut f32) -> bool {
    if pattern != 0 {
        return pattern == event;
    }
    if event != 0 && event != 0xffff {
        *weight *= OPEN_KEY_SCALE;
    }
    true
}

/// An event's actor type against the pattern's, which holds one more than the type: an open
/// pattern (0) scales the weight by 0.6 when the event names a type; otherwise the two must be
/// equal (an event with no type, all ones, only matches an open pattern).
fn actor_type_key(pattern: u16, event: u16, weight: &mut f32) -> bool {
    let wanted = pattern.wrapping_sub(1);
    if event != 0xffff && wanted == 0xffff {
        *weight *= OPEN_ACTOR_TYPE_SCALE;
        return true;
    }
    event == wanted
}

/// The weight `pattern` gives the event, none when it does not match: the keys, the cause and
/// subject types and AI type names, the spatial relation, then the vocalization's weight.
async fn pattern_weight(cx: &mut AiCx<'_>, pattern: &Pattern, event: &PatternEvent, vocalization: u32) -> Option<f32> {
    let mut weight = 1.0f32;
    let keys = exact_key(pattern.hostility, event.hostility, &mut weight)
        && exact_key(pattern.damage_type, event.damage_type, &mut weight)
        && actor_type_key(pattern.subject_actor_type, event.subject_actor_type, &mut weight)
        && actor_type_key(pattern.cause_actor_type, event.cause_actor_type, &mut weight);
    if !keys
        || !matches_object_type(cx, pattern.cause_type, event.cause, Some(&mut weight)).await
        || !matches_object_type(cx, pattern.subject_type, event.subject, Some(&mut weight)).await
        || (pattern.cause_ai_type_name != 0 && !matches_ai_type_name(cx, event.cause, pattern.cause_ai_type_name, Some(&mut weight)).await)
        || (pattern.subject_ai_type_name != 0
            && !matches_ai_type_name(cx, event.subject, pattern.subject_ai_type_name, Some(&mut weight)).await)
    {
        return None;
    }
    if pattern.spatial_relation != 0 {
        if event.subject == NONE || event.cause == NONE {
            return None;
        }
        // Both positions are read before the relation word is told (`20c68c`).
        let subject = x::obj::object_get_origin(cx, event.subject).await;
        let cause = x::obj::object_get_origin(cx, event.cause).await;
        let relation = SpatialRelation::from_word(pattern.spatial_relation)?;
        let delta = [cause[0] - subject[0], cause[1] - subject[1], cause[2] - subject[2]];
        let shared: &AiCx = cx;
        let forward: [f32; 3] = std::array::from_fn(|i| l2::body_f32(shared, event.subject, body::FORWARD + 4 * i as u32));
        if !relation.holds(delta, forward) {
            return None;
        }
        weight *= SPATIAL_SCALE;
    }
    let line = f32::from_bits(cx.mem_u32(vocalization.wrapping_add(0x34)));
    Some(weight * line)
}

/// The speaker the pattern's [`SpeakerType`] finds, with what its search wrote; none (and the
/// search as it started) when it finds no one.
async fn find_speaker(cx: &mut AiCx<'_>, at: u32, pattern: &Pattern, event: &PatternEvent) -> (u32, SpeakerSearch) {
    let mut s = SpeakerSearch::default();
    let (voc, subject, cause, parent) = (event.vocalizations, event.subject, event.cause, event.parent);
    // The cause speaks only as a unit (a biped or a vehicle).
    let cause_unit = if cause != NONE && is_unit(cx.obj(cause).kind) { cause } else { NONE };
    let Some(kind) = SpeakerType::from_word(pattern.speaker_type) else {
        return (NONE, s);
    };
    let speaker = match kind {
        SpeakerType::Subject | SpeakerType::Cause => {
            let speaker = if kind == SpeakerType::Subject { subject } else { cause_unit };
            if speaker == NONE {
                return (NONE, s);
            }
            s.vocalization = u32::from(dialogue_unit_can_vocalize(cx, cause, voc, at, speaker, subject, parent, &mut s).await);
            if s.weight > 0.0 {
                s.player_weight = player_weighting(cx, speaker).await;
            }
            speaker
        }
        SpeakerType::Friend => dialogue_find_speaker(cx, true, event.ai, voc, at, subject, cause, parent, (false, false), &mut s).await,
        SpeakerType::Enemy => dialogue_find_speaker(cx, false, event.ai, voc, at, subject, cause, parent, (false, false), &mut s).await,
        SpeakerType::Leader => dialogue_find_speaker(cx, true, event.ai, voc, at, subject, cause, parent, (true, false), &mut s).await,
        SpeakerType::Peer => dialogue_find_speaker(cx, true, event.ai, voc, at, subject, cause, parent, (false, true), &mut s).await,
        SpeakerType::Vehicle if subject != NONE => dialogue_find_speaker_vehicle(cx, voc, at, subject, cause, parent, &mut s).await,
        SpeakerType::Joint if subject != NONE => dialogue_find_speaker_joint(cx, subject, voc, at, cause, parent, false, &mut s).await,
        SpeakerType::JointLeader => dialogue_find_speaker_joint(cx, subject, voc, at, cause, parent, true, &mut s).await,
        SpeakerType::Squad if event.ai != NONE => dialogue_find_speaker_ai_index(cx, event.ai, voc, at, parent, &mut s).await,
        SpeakerType::Clump => dialogue_find_speaker_clump(cx, voc, at, subject, cause, parent, &mut s).await,
        SpeakerType::Target | SpeakerType::Vehicle | SpeakerType::Joint | SpeakerType::Squad => NONE,
    };
    (speaker, s)
}

/// `20c440` (`edi` the pattern at `pattern`; the [`PatternEvent`]; stack 9 the candidate array, 10
/// a pointer to its count word): when the pattern matches the event with a weight above 0 and its
/// speaker type finds a speaker with a weight above 0, appends the [`Candidate`]. The caller bounds
/// the count.
pub async fn evaluate_pattern(cx: &mut AiCx<'_>, pattern: u32, event: &PatternEvent, candidates: u32, count: u32) {
    if let Some(candidate) = pattern_candidate(cx, pattern, event).await {
        candidate.append(cx, candidates, count);
    }
}

/// The candidate a found speaker proposes, none for no speaker or a final weight that is not above 0: the
/// player weighting times the speaker's weight times the pattern's.
fn proposal(speaker: u32, listener: u32, found: &SpeakerSearch, pattern_weight: f32) -> Option<Candidate> {
    let weight = found.player_weight * found.weight * pattern_weight;
    (speaker != NONE && weight > 0.0).then_some(Candidate {
        vocalization: found.vocalization as u16,
        speaker,
        listener,
        found: found.found,
        weight,
    })
}

/// The candidate `20c440` appends, none when it appends none.
pub async fn pattern_candidate(cx: &mut AiCx<'_>, at: u32, event: &PatternEvent) -> Option<Candidate> {
    let pattern = Pattern::read(cx, at);
    let count = cx.mem_u32(event.vocalizations) as i32;
    let index = i32::from(pattern.vocalization);
    if index < 0 || index >= count {
        return None;
    }
    let vocalization = cx.mem_u32(event.vocalizations.wrapping_add(4)).wrapping_add((index as u32).wrapping_mul(0x60));
    let weight = pattern_weight(cx, &pattern, event, vocalization).await?;
    if !(weight > 0.0) || vocalization == 0 {
        return None;
    }
    let listener = match pattern.listener_target {
        0 => event.subject,
        1 => event.cause,
        _ => NONE,
    };
    let (speaker, found) = find_speaker(cx, at, &pattern, event).await;
    proposal(speaker, listener, &found, weight)
}

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod tests;
