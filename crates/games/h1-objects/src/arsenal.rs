//! Weapons, equipment, projectiles and damage effects written from their
//! typed definitions ([`tags::defs`]: `weap`, `eqip`, `proj`, `jpt!`).
//! Halo 1 supplies the source values and references. Fields without a mapping
//! keep the definition default.
//!
//! Evidence and the field-by-field proof: `docs/formats/tags/tag-definitions.md`
//! (Weapons, equipment, projectiles and damage) and
//! `tests/weapon_rebuild_disc.rs`.

use tags::bytes::u32_at;
use map::build::Block;
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Record, StructDef, Val};

use crate::h1;
use crate::rebuild::{self, Predicted};
use crate::{Error, Result};

/// `obje +0` for each group (docs/formats/tags/objects.md).
pub const WEAPON_TYPE: u32 = 2;
pub const EQUIPMENT_TYPE: u32 = 3;
pub const PROJECTILE_TYPE: u32 = 5;

/// Disable the binocular fallback when the weapon has no scope.
const NO_BINOCULAR_ZOOM: u32 = 1 << 16;

/// `weap` root words written from Halo 1 by offset, as the removed template path
/// did: (path, Halo 1 `weap` offset). The aim assist is E (`0x1a50a0`
/// reads `+0x208..+0x218`); the heat words are S, V2
/// (docs/games/h1/objects/objects.md).
pub const WEAPON_WORDS: &[(&str, usize)] = &[
    ("weapon_power_on_time", 0x418), // light power-on time
    ("weapon_power_off_time", 0x41c), // light power-off time
    ("ready_time", 0x338), // ready time, immediately before the ready effect
    ("heat_recovery_threshold", 0x34c), // heat recovery threshold
    ("overheated_threshold", 0x350), // overheated threshold
    ("heat_detonation_threshold", 0x354), // heat detonation threshold
    ("heat_detonation_fraction", 0x358), // heat detonation fraction
    ("heat_loss_per_second", 0x35c), // heat loss per second
    ("heat_illumination", 0x360), // heat illumination
    ("age_heat_recovery_penalty", 0x440), // battery age slows heat recovery
    ("age_rate_of_fire_penalty", 0x444), // battery age slows firing
    ("age_misfire_start", 0x448), // age at which misfires start
    ("age_misfire_chance", 0x44c), // misfire chance at full age
    ("autoaim_angle", 0x3e4), // aim cone angle
    ("autoaim_range", 0x3e8), // aim cone range
    ("aim_magnetism_angle", 0x3ec), // pull angle
    ("aim_magnetism_range", 0x3f0), // pull range
    ("deviation_angle", 0x3f4), // bend angle
];

/// Halo 1's melee strike (`0x43af0`, **E**: `h2 disasm` on Halo 1's
/// `default.xbe`) casts a 5 by 5 grid of rays from the unit's head marker
/// (`0x43c10` to `0x43cb5`, the test `0x1721b0`): each ray is the unit's aim
/// (`+0x1ec`) times 0.8 (`0x1f0bcc`) plus the grid step (-2 to 2 along two
/// unit vectors perpendicular to the aim) times 0.1 (`0x1f0ac4`). The reach is
/// code, not a `weap` field.
pub const MELEE_DEPTH: f32 = 0.8;
pub const MELEE_STEP: f32 = 0.1;

/// Halo 2's strike (`0xcf3d0`, **E**) casts the same grid from the weapon's
/// `damage_pyramid_angles` and `damage_pyramid_depth` (`+0x1b0`, `+0x1b4`,
/// `+0x1b8`): each ray is the aim times the depth plus the grid step times half
/// the angle (`0xcf536` to `0xcf562`, the constant `0x45dbbc` is 0.5) along
/// two unit vectors perpendicular to the aim. A weapon built from the
/// definition default has depth 0 and no spread, so every ray is empty and the
/// strike hits only a target that already holds the unit's start point: a
/// Halo 1 weapon's melee went through the target. The angles that give Halo 1's
/// step of [`MELEE_STEP`] are twice it. The magnetism and throttle words stay
/// zero: they pick Halo 2's lunge target, and Halo 1 has no lunge.
pub fn melee_reach(r: &mut Record) -> Result<()> {
    set(r, "damage_pyramid_angles", Val::floats(&[MELEE_STEP * 2.0; 2]))?;
    set(r, "damage_pyramid_depth", Val::Float(MELEE_DEPTH))
}

/// Barrel words from the Halo 1 trigger by offset (S, V2; the template
/// path's rows): (path, Halo 1 trigger offset). Two `i16`s share a word
/// where the offsets say so.
pub const BARREL_WORDS: &[(&str, usize)] = &[
    ("rounds_per_second", 0x4),   // rounds per second, from
    ("rounds_per_second+0x4", 0x8),   // rounds per second, to
    ("acceleration_time", 0xc),   // firing acceleration time
    ("deceleration_time", 0x10), // firing deceleration time
    ("blurred_rate_of_fire", 0x14), // spin fraction for the firing transition
    ("magazine_index", 0x20), // i16 magazine, i16 rounds per shot
    ("minimum_rounds_loaded", 0x24), // i16 minimum rounds loaded, i16 rounds between tracers
    ("error_acceleration_time", 0x38), // error acceleration time
    ("error_deceleration_time", 0x3c), // error deceleration time
    // H2 blends two error profiles (0xff474, 0x104dd1); H1 has one.
    ("dual_error_acceleration_time", 0x38),
    ("dual_error_deceleration_time", 0x3c),
    ("minimum_error", 0x78),
    ("error_angle", 0x7c),
    ("error_angle+0x4", 0x80),
    ("distribution_function", 0x6c), // i16 distribution function, i16 projectiles per shot
    ("distribution_angle", 0x70), // distribution angle
    ("dual_minimum_error", 0x78), // minimum error
    ("dual_error_angle_min", 0x7c), // error angle, from
    ("dual_error_angle_max", 0x80), // error angle, to
    ("first_person_offset", 0x84), // first-person offset
    ("first_person_offset+0x4", 0x88),
    ("first_person_offset+0x8", 0x8c),
    ("ejection_port_recovery_time", 0xa4), // ejection port recovery time
    ("illumination_recovery_time", 0xa8), // illumination recovery time
    ("heat_generated_per_round", 0xb8), // heat per round
    ("age_generated_per_round", 0xbc), // battery age per round
];

/// `proj` words from Halo 1 by offset (S, V2; the removed template path's rows):
/// (path, Halo 1 `proj` offset, per tick to per second). Halo 1 keeps
/// speeds per tick ([`crate::convert::TICKS_PER_SECOND`]).
pub const PROJECTILE_WORDS: &[(&str, usize, bool)] = &[
    ("flags", 0x17c, false), // projectile flags; both grenade pairs agree
    ("detonation_timer_starts", 0x180, false), // i16 detonation timer starts, i16 impact noise
    ("ai_perception_radius", 0x19c, false), // AI perception radius
    ("arming_time", 0x1a4, false), // arming time
    ("danger_radius", 0x1a8, false), // danger radius
    ("timer", 0x1bc, false), // timer, from
    ("timer+0x4", 0x1c0, false), // timer, to
    ("minimum_velocity", 0x1c4, true),  // minimum velocity
    // The gravity scales as Halo 1 holds them: the world's gravity is
    // scaled to Halo 1's at run time (`h1_sim::gravity`).
    ("air_gravity_scale", 0x1cc, false), // air gravity scale
    ("air_damage_range", 0x1d0, false), // air damage range, from
    ("air_damage_range+0x4", 0x1d4, false), // air damage range, to
    ("water_gravity_scale", 0x1d8, false), // water gravity scale
    ("water_damage_range", 0x1dc, false), // water damage range, from
    ("water_damage_range+0x4", 0x1e0, false), // water damage range, to
    ("initial_velocity", 0x1e4, true), // initial velocity
    ("final_velocity", 0x1e8, true), // final velocity
    ("guided_angular_velocity_lower", 0x1ec, true), // the two bounds H2 samples at 0xf82e8
    ("guided_angular_velocity_upper", 0x1ec, true),
];

/// Halo 1's `jpt!` damage: lower bound `+0x1d0`, upper bound `+0x1d4`
/// (from, to). V: tag-definitions.md, five retail pairs.
pub const H1_DAMAGE_LOWER: usize = 0x1d0;
pub const H1_DAMAGE_UPPER: usize = 0x1d4;

fn def(group: &[u8; 4]) -> Result<&'static StructDef> {
    Defs::builtin()
        .group(FourCC(*group))
        .ok_or_else(|| Error::Invalid(format!("no definition for {}", FourCC(*group))))
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v)
        .map_err(|e| Error::Invalid(format!("{path}: {e}")))
}

fn built(d: &StructDef, r: &Record) -> Result<Block> {
    defs::to_built(d, r, &mut |_| None).map_err(|e| Error::Invalid(e.to_string()))
}

fn word(r: &mut Record, path: &str, w: u32) -> Result<()> {
    set(r, path, Val::Bytes(w.to_le_bytes().to_vec()))
}

/// Converted references, including explicit nulls, by definition path.
pub type Halo1Refs = Vec<(String, FourCC, TagId)>;

pub(crate) fn refs(r: &mut Record, list: &[(String, FourCC, TagId)]) -> Result<()> {
    for (path, group, id) in list {
        set(r, path, Val::tag(*group, *id))?;
    }
    Ok(())
}

/// Halo 1 references in slots named by the retail tags they hold. V
/// (`tests/role_audit_disc.rs`, Blood Gulch on Coagulation, the
/// counterparts' references by slot):
///
/// - `weap +0x16c`: the plasma pistol's and plasma rifle's `overheated`
///   effects; Halo 1's `weap +0x374` overheated effect;
/// - `weap +0x1bc`: `smash_melee` or `strike_melee` on 8 of 8 weapons,
///   `+0x1c4` their `_melee_response` on 8 of 8; Halo 1's `weap +0x394`
///   melee damage and `+0x3a4` melee response. The five slots after
///   (`+0x1cc` .. `+0x1ec`, more `strike`/`smash` damage) are Halo 2
///   melee kinds Halo 1 has no counterpart for;
/// - `proj +0xe8`: the plasma grenade's `detonation_start`; Halo 1's
///   `proj +0x1f4` detonation started;
/// - `proj +0xf0`: `airborne_detonation` on all 3 that have one, `+0xf8`
///   the detonation (`detonation`, `standard_detonation`, the frag's
///   `airborne_detonation`): Halo 1 has one detonation effect
///   (`proj +0x1ac`), which takes both;
/// - `proj +0x110`: the needle's `super_detonation`; Halo 1's
///   `proj +0x18c` super detonation;
/// - `proj +0x138`: `bullet_flyby_*` on 8 bullets; Halo 1's `proj +0x204`
///   flyby sound.
pub const WEAPON_OVERHEATED: &str = "overheated_effect";
pub const WEAPON_MELEE_DAMAGE: &str = "n1st_hit_melee_damage";
pub const WEAPON_MELEE_RESPONSE: &str = "n1st_hit_melee_response";
pub const PROJECTILE_DETONATION_STARTED: &str = "detonation_started";
pub const PROJECTILE_AIRBORNE_DETONATION: &str = "airborne_detonation_effect";
pub const PROJECTILE_DETONATION: &str = "ground_detonation_effect";
pub const PROJECTILE_SUPER_DETONATION: &str = "super_detonation";
pub const PROJECTILE_FLYBY_SOUND: &str = "flyby_sound";

/// `obje +0x54`, the material effects (`foot`), under each group's
/// object header.
pub const ITEM_FOOT: &str = "item.obje.material_effects";
pub const PROJECTILE_FOOT: &str = "object.material_effects";

/// One Halo 1 slot: `path` of `group` takes `id`, or none.
pub fn halo1_ref(path: &str, group: &[u8; 4], id: Option<TagId>) -> (String, FourCC, TagId) {
    (path.to_owned(), FourCC(*group), id.unwrap_or(TagId::NULL))
}

/// The item's pickup ordering word and the delay before a resting item detonates.
pub(crate) fn item_words(r: &mut Record, b: &[u8]) -> Result<()> {
    for (path, at) in [
        ("item.flags", 0x17c),
        ("item.old_message_index", 0x180),
        ("item.detonation_delay", 0x2e0),
        ("item.detonation_delay+0x4", 0x2e4),
    ] {
        word(r, path, u32_at(b, at))?;
    }
    Ok(())
}

fn header(
    r: &mut Record,
    path: &str,
    kind: u32,
    obj: &h1::Object,
    hlmt: Option<TagId>,
) -> Result<()> {
    rebuild::object_tuning(r, path, obj)?;
    set(r, &format!("{path}.object_type"), Val::Enum(kind))?;
    set(
        r,
        &format!("{path}.bounding_radius"),
        Val::Float(obj.bounding_radius),
    )?;
    set(
        r,
        &format!("{path}.bounding_offset"),
        Val::floats(&obj.bounding_offset),
    )?;
    set(
        r,
        &format!("{path}.model"),
        Val::tag(FourCC(*b"hlmt"), hlmt.unwrap_or(TagId::NULL)),
    )
}

/// What a rebuilt weapon references.
#[derive(Clone, Debug, Default)]
pub struct WeaponParts {
    pub hlmt: Option<TagId>,
    pub predicted: Vec<Predicted>,
    /// Per Halo 1 trigger, its converted projectile.
    pub projectiles: Vec<Option<TagId>>,
    pub charging_effect: Option<TagId>,
    /// Halo 1's first-person model and animations, converted.
    pub first_person: (Option<TagId>, Option<TagId>),
    pub halo1: Halo1Refs,
    /// Per Halo 1 trigger, its firing effects, converted ([`FiringParts`]).
    pub firing_effects: Vec<Vec<FiringParts>>,
    /// Per Halo 1 magazine, its reloading and chambering effects,
    /// converted.
    pub magazine_effects: Vec<[Option<(FourCC, TagId)>; 2]>,
    pub magazine_objects: Vec<Vec<(i16, TagId)>>,
    /// The weapon class and type a unit's graph holds it by
    /// ([`WEAPON_CLASS`], [`WEAPON_TYPE_NAME`]); `None` leaves both null.
    pub animation: Option<(String, String)>,
    /// A Halo 1 vehicle carries it (`unit +0x2d8`): its barrels spend no
    /// rounds ([`vehicle_barrel`]).
    pub vehicle: bool,
}

/// One firing effect of a barrel (`barrels.firing_effects`, `0x34`) from Halo
/// 1's trigger firing effect (`h1::FiringEffect`): its converted firing,
/// misfire and empty effects and their Halo 1 rumble and shake. A shot plays the effect: until converter
/// version 97 the effects were the counterpart's too, so the assault
/// rifle fired with the SMG's sound and a weapon with no counterpart (the
/// vehicle guns) had no firing effect and fired silent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FiringParts {
    /// Each with its group: Halo 1 names a `snd!` as well as an `effe`
    /// here (the plasma rifle's empty effect), and the Halo 2 slot takes
    /// either ([`FIRING_EFFECT_REFS`]).
    pub effects: [Option<(FourCC, TagId)>; 3],
    pub damage: [Option<TagId>; 3],
    pub shot_count: [i16; 2],
}

/// `barrels.firing_effects` references, in Halo 1's order: firing, misfire and
/// empty effect (`effe` or `snd!`: retail Halo 2 names both there, and so
/// does Halo 1's element), then
/// firing, misfire and empty damage (`jpt!`). V: on every retail weapon
/// the first three hold `effe` or `snd!` and the last three `jpt!`
/// (`weapon_sounds_disc`); names S, by Halo 1's order.
pub const FIRING_EFFECT_REFS: [&str; 3] = ["firing_effect", "misfire_effect", "empty_effect"];
pub const FIRING_DAMAGE_REFS: [&str; 3] = ["firing_damage", "misfire_damage", "empty_damage"];
/// [`FIRING_DAMAGE_REFS`]' offsets in the element.
pub const FIRING_DAMAGE_AT: [usize; 3] = [0x1c, 0x24, 0x2c];

/// Magazine `+0x34`: the reloading effect (`effe`). V: retail's SMG
/// names an effect here; Halo 1's magazine `+0x38`.
pub const MAGAZINE_RELOADING_EFFECT: &str = "reloading_effect";
/// Magazine `+0x44`: the chambering effect. S: it sits between two `jpt!`
/// group words (`+0x3c`, `+0x4c`) as the reloading effect does before
/// `+0x3c`; Halo 1's magazine `+0x48`.
pub const MAGAZINE_CHAMBERING_EFFECT: &str = "chambering_effect";

/// The weapon's own effects and sounds, written from Halo 1: (Halo 2
/// path, Halo 1 `weap` offset of the reference). The Halo 2 slots
/// (docs/games/h1/objects/objects.md, "Weapon effects and sounds"): every retail
/// weapon on Coagulation names only `effe` in the effects and `snd!` in
/// the sounds (`needler\ready`, `plasma_rifle\overheated`,
/// `smg\smg_ammo`, `sniper_rifle\zoom_in`, `zoom_out`); E: the zoom
/// sounds are read at `0x000c5ba0` (out, `+0x278`) and `0x000c5ba8` (in,
/// `+0x270`) by magnification, the pickup sound at `0x000a009a`
/// (`+0x268`, played by `0x001896c0` for a weapon), the overheated and
/// detonation effects at `0x000cf12c` (`+0x170`) and `0x000cf19f`
/// (`+0x180`); each skips a null datum. Until converter version 97 these
/// were the counterpart's: drawing the assault rifle played the needler's
/// ready effect (the SMG's), picking it up the SMG's ammunition sound.
pub const WEAPON_EFFECTS: &[(&str, usize)] = &[
    ("ready_effect", 0x33c),
    ("overheated_effect", 0x374),
    ("detonation_effect", 0x384),
    ("light_power_on_effect", 0x420),
    ("light_power_off_effect", 0x430),
    ("pickup_sound", 0x490),
    ("zoom_in_sound", 0x4a0),
    ("zoom_out_sound", 0x4b0),
    ("item.collision_sound", 0x258),
    ("item.detonating_effect", 0x2e8),
    ("item.detonation_effect", 0x2f8),
];

/// `weap +0x288`, `+0x28c`: the weapon class and type (string IDs) the
/// holder's animation graph is looked up by. A unit takes a weapon only
/// when its graph has an animation for them: `0x000cd6a0` (called by
/// `unit_add_weapon` `0x000cd0c0` at `0x000cd12e`, and by the pickup
/// paths at `0x000e8a63` and `0x000ea475`) passes them with mode
/// `current` (sid `0x101`, or the seat's) to `0x0010fcd0`, which asks
/// `0x001cc3f0` for action `idle` (sid `0xc`) and refuses on none. Retail:
/// the SMG `rifle`/`smg`, the magnum `pistol`/`hp`, the rocket launcher
/// `missile`/`rl`, vehicle guns `fixed`/`gun`.
pub const WEAPON_CLASS: &str = "weapon_class";
pub const WEAPON_TYPE_NAME: &str = "weapon_name";

/// Magazine `+0xc` (i16): the most rounds held in reserve. E: the reserve
/// (`W+0x22a`) is capped with it (`0x101a10`, docs/extensions/game/skulls.md,
/// Unlimited Ammo). V: on all seven retail magazines on Coagulation it is
/// the total maximum (`+0x8`) less the loaded maximum (`+0xa`): 144 - 36
/// on the battle rifle, 60 - 12 on the magnum, 24 - 4 on the sniper rifle.
/// Until converter version 76 it was 0, so a converted weapon could hold
/// no reserve: the HUD's count read 0 and nothing reloaded.
pub const MAGAZINE_RESERVE_MAXIMUM: &str = "rounds_inventory_maximum";

/// [`MAGAZINE_RESERVE_MAXIMUM`] for a magazine of `total` rounds of which
/// `loaded` sit in the weapon.
pub fn reserve_maximum(total: i16, loaded: i16) -> u16 {
    total.saturating_sub(loaded).max(0) as u16
}

/// Barrel `+0x28` (i16): the magazine a shot takes rounds from, -1 for
/// none. E: the barrel start `0x102540` reads it; at -1 it skips the
/// magazine's rounds and reload state (`sim_objects::weapon_fire::start`),
/// else a shot needs the slot's rounds (`+0x22c`) and no reload under way.
/// V: no retail vehicle weapon on Coagulation spends a round: of the 13
/// weapons' 17 barrels, 15 name no magazine (-1) and the wraith minigun's
/// and spectre turret's name a magazine of 0 rounds and take 0 a shot.
/// The scorpion's cannon barrel is -1 with a fire recovery of 2.85 s
/// (`cannon_turret_mp`; 1.85 s on `cannon_turret`).
pub const BARREL_NO_MAGAZINE: u16 = 0xffff;

/// Whether Halo 1 trigger `trigger` of `w` is an energy weapon's: it names
/// a magazine that holds no rounds at all (initial, maximum and loaded
/// maximum 0) and takes none a shot. V (Blood Gulch, Halo 1 disc): the
/// plasma pistol's two triggers both name its one magazine, all zero, with
/// 0 rounds a shot; its heat and battery age carry the limit instead.
/// Halo 2's barrel start (`1023d0`, `sim_objects::weapon_fire::magazine_start`)
/// reads such a magazine as out of ammunition: it clears every trigger's
/// state on each idle tick, so a charging trigger never reaches its barrel
/// and the weapon never fires. Halo 2's own plasma pistol names no magazine
/// (-1, [`BARREL_NO_MAGAZINE`], V on Coagulation), which is what the barrel
/// of such a trigger gets.
pub fn energy_barrel(w: &h1::Weapon, trigger: usize) -> bool {
    let Some(t) = w.triggers.get(trigger) else { return false };
    let Some(m) = usize::try_from(t.magazine).ok().and_then(|i| w.magazines.get(i)) else {
        return false;
    };
    t.rounds_per_shot == 0
        && m.rounds_total_initial == 0
        && m.rounds_total_maximum == 0
        && m.rounds_loaded_maximum == 0
}

/// The seconds a vehicle weapon's barrel (Halo 1 trigger `trigger` of `w`)
/// waits between shots for its magazine: when every shot empties the
/// magazine (loaded maximum no more than the rounds a shot takes), each
/// shot waits for the reload and the chamber, Halo 1's magazine `+0x14`
/// and `+0x1c`. `None` for a trigger with no magazine, taking no rounds, or
/// whose magazine holds more than one shot. V (Blood Gulch): the scorpion
/// cannon's trigger 0 takes 1 of 1 loaded round with reload 0 and chamber
/// 4, so 4 s; its machine gun names no magazine; the ghost gun's holds 50
/// shots; the warthog gun takes 0 rounds a shot. D: the cycle as the sum.
pub fn vehicle_shot_cycle(w: &h1::Weapon, trigger: usize) -> Option<f32> {
    let t = w.triggers.get(trigger)?;
    let m = w.magazines.get(usize::try_from(t.magazine).ok()?)?;
    if t.rounds_per_shot <= 0 || m.rounds_loaded_maximum > t.rounds_per_shot {
        return None;
    }
    let cycle = m.reload_time.max(0.0) + m.chamber_time.max(0.0);
    (cycle > 0.0).then_some(cycle)
}

/// A vehicle weapon's barrel `e` for Halo 1 trigger `trigger` of `w`:
/// no magazine ([`BARREL_NO_MAGAZINE`], the rounds a shot takes kept), and
/// the magazine's cycle ([`vehicle_shot_cycle`]) as the fire recovery
/// when longer than `recovery`, the one already written. Until converter
/// version 6 the barrels kept Halo 1's magazine: the converted scorpion
/// cannon spent its one loaded round and fired no second shell in a game
/// run (2026-12-05, Blood Gulch): nothing reloaded it.
pub fn vehicle_barrel(e: &mut Record, w: &h1::Weapon, trigger: usize, recovery: f32) -> Result<()> {
    let rounds = w.triggers.get(trigger).map_or(0, |t| t.rounds_per_shot);
    word(
        e,
        "magazine_index",
        u32::from(BARREL_NO_MAGAZINE) | u32::from(rounds as u16) << 16,
    )?;
    if let Some(cycle) = vehicle_shot_cycle(w, trigger).filter(|c| *c > recovery) {
        word(e, "fire_recovery_time", cycle.to_bits())?;
    }
    Ok(())
}

/// `weap +0x2c8`: the triggers (`0x40` each). A weapon fires only through
/// one: each names the barrels (`+0x2d0`) a press fires. Every retail
/// weapon on Coagulation that has a barrel has at least one trigger (V,
/// 27 of 27); the rebuild from definitions (`dac88db6`) wrote
/// none, so no converted Halo 1 weapon fired (`h2_triggers`).
pub const TRIGGERS: &str = "triggers";

/// One trigger's first 12 words (`+0x0..+0x30`; the two references after
/// stay null).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TriggerWords(pub [u32; 12]);

impl TriggerWords {
    fn i16s(lo: i16, hi: i16) -> u32 {
        u32::from(lo as u16) | u32::from(hi as u16) << 16
    }

    /// `+0x4` i16 input: 0 on every retail weapon's first trigger, 1 on the
    /// scorpion cannon's second (its machine gun), 2 on the banshee's. `+0x6` i16 firing behaviour: 0 on the
    /// automatic weapons (SMG, plasma rifle, needler, turrets), 1 on the
    /// ones that fire once per press (magnum, shotgun, sniper rifle, beam
    /// rifle, the scorpion's cannon), 2 on the plasma pistol, which
    /// charges. `+0x8` i16 primary barrel, `+0xa` i16 secondary barrel
    /// (-1 none; 1 on the plasma pistol, its charged shot). `+0xc` i16: 1
    /// with behaviour 0 (all but the wraith's minigun, 0), 0 with 1, 2
    /// with 2. All V, Coagulation's retail weapons.
    pub fn new(input: i16, behaviour: i16, primary: i16, secondary: i16) -> Self {
        let mut w = [0u32; 12];
        w[1] = Self::i16s(input, behaviour);
        w[2] = Self::i16s(primary, secondary);
        w[3] = Self::i16s(behaviour_pair(behaviour), 0);
        Self(w)
    }

    pub fn input(&self) -> i16 {
        self.0[1] as i16
    }
    pub fn behaviour(&self) -> i16 {
        (self.0[1] >> 16) as i16
    }
    pub fn primary(&self) -> i16 {
        self.0[2] as i16
    }
    pub fn secondary(&self) -> i16 {
        (self.0[2] >> 16) as i16
    }
    /// `+0x1c` f32: seconds to charge. V: the plasma pistol's 0.6, as Halo
    /// 1's first trigger `+0x48` holds on its plasma pistol.
    pub fn charging_time(&self) -> f32 {
        f32::from_bits(self.0[7])
    }
    /// `+0x20` f32: charged time, `+0x24` i16: overcharged action,
    /// `+0x28` f32: charged illumination, `+0x2c` f32: spew time. S for
    /// the names (the order Halo 1's trigger keeps from `+0x4c`,
    /// [`H1_TRIGGER_CHARGED`]); V: retail's plasma pistol, the only charging
    /// trigger on Coagulation, holds 0, 0, 1.0 and 0 there, and its
    /// charging time (`+0x1c`, 0.6) is Halo 1's `+0x48`.
    pub fn charged_time(&self) -> f32 {
        f32::from_bits(self.0[8])
    }
    pub fn overcharged_action(&self) -> i16 {
        self.0[9] as i16
    }
    pub fn charged_illumination(&self) -> f32 {
        f32::from_bits(self.0[10])
    }
    pub fn spew_time(&self) -> f32 {
        f32::from_bits(self.0[11])
    }
}

/// `+0xc` for a firing behaviour ([`TriggerWords::new`]).
fn behaviour_pair(behaviour: i16) -> i16 {
    match behaviour {
        0 => 1,
        2 => 2,
        _ => 0,
    }
}

/// H1's once-per-press flag, used by the rocket launcher, sniper rifle
/// and Scorpion cannon on Blood Gulch. The shotgun has its own weapon type.
pub const H1_TRIGGER_ONE_PER_PRESS: u32 = 0x8;

/// Custom Edition trigger flag bit 13, `projectile is client side only`
/// (E: the MCC Custom Edition `weap` definition's flag names, bit 12 `projectiles
/// have identical error`, 13 this, 14 `use original unit adjust projectile
/// ray`). V: the seven Custom Edition maps' 148 weapon triggers: 139 set it
/// (every pistol, rifle, shotgun, rocket launcher, vehicle gun and both
/// Warthog guns); the 9 that do not are the gravity rifle's (flags 0) and the
/// C gun turret's older copy (`0x1020`). It tells PC's netcode where the
/// projectile is simulated; Halo 2 has no such barrel flag, and the rebuilt weapons'
/// projectiles are made by Halo 2's own replication, so it is dropped, not
/// converted. Bit 14 is still refused.
pub const H1_TRIGGER_CLIENT_SIDE_ONLY: u32 = 0x2000;

/// Every trigger flag the rebuild reads or knowingly drops: partial ammo (2),
/// one per press (3), weapon origin (5), zoom error (10), fixed ray (11),
/// identical error (12), and [`H1_TRIGGER_CLIENT_SIDE_ONLY`] (13).
pub const H1_TRIGGER_SUPPORTED: u32 = 0x1c2c | H1_TRIGGER_CLIENT_SIDE_ONLY;
/// Halo 1 trigger `+0x48` f32: seconds to charge (V: 0.6 on the plasma
/// pistol's first trigger, the only nonzero one on Blood Gulch, and Halo
/// 2's plasma pistol charges for 0.6 at trigger `+0x1c`).
pub const H1_TRIGGER_CHARGING_TIME: usize = 0x48;
/// Halo 1 trigger `+0x4c..+0x5c`, after the charging time: f32 charged
/// time, i16 overcharged action (and 2 bytes of pad), f32 charged
/// illumination, f32 spew time; then the charging effect's reference at
/// `+0x5c`. S for the names; V for the values on Blood Gulch's plasma
/// pistol, the only trigger that charges: 45.0, 0, 1.0, 0, and no charging
/// effect. They become Halo 2's trigger `+0x20..+0x30` word for word
/// ([`TriggerWords::charged_time`]): the plasma pistol's charged
/// illumination is 1.0 in both games.
pub const H1_TRIGGER_CHARGED: usize = 0x4c;

/// The H1 shotgun is weapon type 1 in both games, including the shell
/// reload path (H1 0xbf70f, H2 0x10271d). Its trigger flags are zero.
const SHOTGUN: i16 = 1;

fn single_shot(weapon_type: i16, flags: u32, barrel: usize) -> bool {
    flags & H1_TRIGGER_ONE_PER_PRESS != 0 || (weapon_type == SHOTGUN && barrel == 0)
}

/// A press and release takes two ticks, so presses cannot outrun a held
/// barrel at this rate or above.
const PRESS_RATE: f32 = 15.0;

/// The fire recovery of a held (automatic) trigger slower than
/// [`PRESS_RATE`]: the period of its faster rate. Halo 1 holds every trigger
/// to its rate of fire whether held or pressed again; Halo 2 fires a held
/// barrel on each new press unless its recovery (barrel `+0x20`) is still
/// running, so without it the pistol (3.5 rounds a second) fires as fast as
/// the trigger is pulled (V, a game run: 15 presses in 60 ticks fired 10
/// rounds, 6 with the recovery; held, 8 both ways).
pub fn held_recovery(trigger: &[u8]) -> Option<f32> {
    let rate = f32::from_bits(u32_at(trigger, 4)).max(f32::from_bits(u32_at(trigger, 8)));
    (rate > 0.0 && rate < PRESS_RATE).then(|| rate.recip())
}

/// Halo 2 trigger inputs for an ordinary weapon. The rebuild also knows the
/// weapon type, which distinguishes the shotgun from an automatic rifle.
pub fn h2_triggers(h1: &[Vec<u8>]) -> Vec<TriggerWords> {
    weapon_triggers(0, h1)
}

fn weapon_triggers(weapon_type: i16, h1: &[Vec<u8>]) -> Vec<TriggerWords> {
    if let Some(first) = h1.first() {
        let charge = u32_at(first, H1_TRIGGER_CHARGING_TIME);
        if f32::from_bits(charge) > 0.0 {
            // The plasma pistol fires barrel 1 at full charge. The fuel
            // rods charge and discharge the same barrel (H1 0xc0d61).
            let mut t = TriggerWords::new(0, 2, 0, i16::from(h1.len() > 1));
            t.0[6] = 1; // charging action, checked by H2 at 0xfe955
            t.0[7] = charge;
            for k in 0..4 {
                t.0[8 + k] = u32_at(first, H1_TRIGGER_CHARGED + 4 * k);
            }
            t.0[9] &= 0xffff;
            return vec![t];
        }
    }
    h1.iter()
        .take(2)
        .enumerate()
        .map(|(i, trigger)| {
            let single = single_shot(weapon_type, u32_at(trigger, 0), i);
            TriggerWords::new(i as i16, i16::from(single), i as i16, -1)
        })
        .collect()
}

/// Bits used by the disc's triggers, excluding the once-per-press bit
/// which moves to the trigger behaviour. The bits change positions
/// between engines (docs/games/h1/objects/objects.md, "Firing a rebuilt weapon").
fn barrel_flags(flags: u32) -> u32 {
    (flags & 0x4) | ((flags & 0x20) >> 2) | ((flags & 0x1c00) >> 5)
}

/// Refuses a trigger with a flag the rebuild neither reads nor knowingly
/// drops ([`H1_TRIGGER_SUPPORTED`]).
pub fn check_trigger_flags(trigger: usize, flags: u32) -> Result<()> {
    if flags & !H1_TRIGGER_SUPPORTED != 0 {
        return Err(Error::Invalid(format!("unsupported flags {flags:#x} on trigger {trigger}")));
    }
    Ok(())
}

/// Halo 2 caches inverse seconds. Its two error profiles share H1's
/// times. The H2-only gun climb has zero duration.
fn barrel_rates(e: &mut Record, trigger: &[u8]) -> Result<()> {
    for (path, source) in [
        ("runtime_dual_error_acceleration_rate", Some(0x38)), ("runtime_dual_error_deceleration_rate", Some(0x3c)),
        ("angle_change_acceleration_rate", None), ("angle_change_deceleration_rate", None),
        ("illumination_recovery_rate", Some(0xa8)), ("ejection_port_recovery_rate", Some(0xa4)),
        ("rate_of_fire_acceleration_rate", Some(0xc)), ("rate_of_fire_deceleration_rate", Some(0x10)),
        ("error_acceleration_rate", Some(0x38)), ("error_deceleration_rate", Some(0x3c)),
    ] {
        let seconds = source.map_or(0.0, |at| f32::from_bits(u32_at(trigger, at)));
        let rate = if seconds > 0.0 { seconds.recip() } else { 1000.0 };
        word(e, path, rate.to_bits())?;
    }
    Ok(())
}

/// The `weap` root from Halo 1's weapon `w` (the bytes of its tag: `b`).
pub fn weapon(w: &h1::Weapon, b: &[u8], parts: &WeaponParts) -> Result<Block> {
    let trig = h1_triggers(b)?;
    if trig.len() != w.triggers.len() || trig.len() > 2 {
        return Err(Error::Invalid(format!(
            "expected at most two matching triggers, got {} decoded and {} raw",
            w.triggers.len(), trig.len()
        )));
    }
    let charging = trig.first().is_some_and(|t| {
        f32::from_bits(u32_at(t, H1_TRIGGER_CHARGING_TIME)) > 0.0
    });
    let d = def(b"weap")?;
    let mut r = defs::default_record(d);
    refs(&mut r, &parts.halo1)?;
    item_words(&mut r, b)?;
    header(&mut r, "item.obje", WEAPON_TYPE, &w.object, parts.hlmt)?;
    if let Some((class, kind)) = &parts.animation {
        set(&mut r, WEAPON_CLASS, Val::text(class))?;
        set(&mut r, WEAPON_TYPE_NAME, Val::text(kind))?;
    }
    rebuild::predicted_resources(b"weap", &mut r, "item.obje", &parts.predicted)?;
    for (path, at) in WEAPON_WORDS {
        word(&mut r, path, u32_at(b, *at))?;
    }
    melee_reach(&mut r)?;
    set(&mut r, "weapon_type", Val::Enum(w.weapon_type.max(0) as u32))?;
    let levels = w.magnification_levels.max(0);
    set(&mut r, "magnification_levels", Val::Int(levels.into()))?;
    let flags = (w.flags & 0xffff) | if levels == 0 { NO_BINOCULAR_ZOOM } else { 0 };
    set(&mut r, "weapon_flags", Val::Int(flags.into()))?;
    if levels > 0 {
        set(
            &mut r,
            "magnification_range",
            Val::floats(&w.magnification_range),
        )?;
    }

    // Magazines.
    let md = d.child("magazines").expect("weap magazines");
    let mut mags = Vec::new();
    for m in &w.magazines {
        let mut e = defs::default_record(md);
        set(
            &mut e,
            "rounds_recharged",
            Val::Bytes(m.rounds_recharged.to_le_bytes().to_vec()),
        )?;
        set(
            &mut e,
            "rounds_total_initial",
            Val::Int(m.rounds_total_initial.into()),
        )?;
        set(
            &mut e,
            "rounds_total_maximum",
            Val::Int(m.rounds_total_maximum.into()),
        )?;
        set(
            &mut e,
            "rounds_loaded_maximum",
            Val::Int(m.rounds_loaded_maximum.into()),
        )?;
        set(&mut e, "reload_time", Val::Float(m.reload_time))?;
        set(
            &mut e,
            "rounds_reloaded",
            Val::Int(m.rounds_reloaded.into()),
        )?;
        word(
            &mut e,
            MAGAZINE_RESERVE_MAXIMUM,
            u32::from(reserve_maximum(
                m.rounds_total_maximum,
                m.rounds_loaded_maximum,
            )),
        )?;
        word(&mut e, "flags", m.flags)?;
        word(&mut e, "chamber_time", m.chamber_time.to_bits())?;
        if let Some(objects) = parts.magazine_objects.get(mags.len()) {
            let od = md.child("magazine_equipment").expect("magazine objects");
            let mut entries = Vec::new();
            for (rounds, id) in objects {
                let mut entry = defs::default_record(od);
                word(&mut entry, "rounds", u32::from(*rounds as u16))?;
                set(&mut entry, "equipment", Val::tag(FourCC(*b"eqip"), *id))?;
                entries.push(entry);
            }
            set(&mut e, "magazine_equipment", Val::Block(entries))?;
        }
        if let Some(fx) = parts.magazine_effects.get(mags.len()) {
            for (path, x) in [MAGAZINE_RELOADING_EFFECT, MAGAZINE_CHAMBERING_EFFECT]
                .iter()
                .zip(fx)
            {
                let (g, id) = x.unwrap_or((FourCC(*b"effe"), TagId::NULL));
                set(&mut e, path, Val::tag(g, id))?;
            }
        }
        mags.push(e);
    }
    set(&mut r, "magazines", Val::Block(mags))?;
    // Barrels: one per Halo 1 trigger.
    let bd = d.child("barrels").expect("weap barrels");
    let fd = d.child("barrels.firing_effects").expect("barrel firing effects");
    let mut barrels = Vec::new();
    for (i, t) in w.triggers.iter().enumerate() {
        let mut e = defs::default_record(bd);
        for (path, at) in BARREL_WORDS {
            word(&mut e, path, u32_at(&trig[i], *at))?;
        }
        if energy_barrel(w, i) {
            word(
                &mut e,
                "magazine_index",
                u32::from(BARREL_NO_MAGAZINE) | u32::from(t.rounds_per_shot as u16) << 16,
            )?;
        }
        barrel_rates(&mut e, &trig[i])?;
        let flags = u32_at(&trig[i], 0);
        check_trigger_flags(i, flags)?;
        word(&mut e, "flags", barrel_flags(flags))?;
        let single = single_shot(w.weapon_type, flags, i);
        let mut recovery = 0.0f32;
        if single || charging {
            word(&mut e, "shots_per_fire", 0x0001_0001)?; // one shot, regardless of pellet count
            let rate = f32::from_bits(u32_at(&trig[i], 4));
            if rate > 0.0 {
                recovery = rate.recip();
                word(&mut e, "fire_recovery_time", recovery.to_bits())?;
            }
        } else if let Some(r) = held_recovery(&trig[i]) {
            recovery = r;
            word(&mut e, "fire_recovery_time", recovery.to_bits())?;
        }
        if parts.vehicle {
            vehicle_barrel(&mut e, w, i, recovery)?;
        }
        // The MP firing path at 0x10429b dispatches on prediction type.
        let prediction = if charging { 0 } else if single { 2 } else { 1 };
        set(&mut e, "prediction_type", Val::Int(prediction))?;
        set(&mut e, "firing_noise", Val::Int(t.firing_noise.into()))?;
        set(
            &mut e,
            "projectile",
            Val::tag(
                FourCC(*b"proj"),
                parts
                    .projectiles
                    .get(i)
                    .copied()
                    .flatten()
                    .unwrap_or(TagId::NULL),
            ),
        )?;
        let mut effects = Vec::new();
        for f in parts.firing_effects.get(i).into_iter().flatten() {
            let mut x = defs::default_record(fd);
            let [lo, hi] = f.shot_count;
            word(&mut x, "shot_count_lower_bound", u32::from(lo as u16) | (u32::from(hi as u16) << 16))?;
            for (path, fx) in FIRING_EFFECT_REFS.iter().zip(f.effects) {
                let (g, id) = fx.unwrap_or((FourCC(*b"effe"), TagId::NULL));
                set(&mut x, path, Val::tag(g, id))?;
            }
            for (path, id) in FIRING_DAMAGE_REFS.iter().zip(f.damage) {
                set(&mut x, path, Val::tag(FourCC(*b"jpt!"), id.unwrap_or(TagId::NULL)))?;
            }
            effects.push(x);
        }
        set(&mut e, "firing_effects", Val::Block(effects))?;
        barrels.push(e);
    }
    set(&mut r, "barrels", Val::Block(barrels))?;
    let td = d.child(TRIGGERS).expect("weap triggers");
    let mut triggers = Vec::new();
    for t in weapon_triggers(w.weapon_type, &trig) {
        let mut e = defs::default_record(td);
        for (k, w) in t.0.iter().enumerate() {
            if *w != 0 {
                word(&mut e, &format!("@{:#x}", 4 * k), *w)?;
            }
        }
        if t.behaviour() == 2 {
            if let Some(id) = parts.charging_effect {
                set(&mut e, "charging_effect", Val::tag(FourCC(*b"effe"), id))?;
            }
        }
        triggers.push(e);
    }
    set(&mut r, TRIGGERS, Val::Block(triggers))?;
    // First person: one element per player character, as retail (the
    // Chief's, then the Arbiter's), both Halo 1's.
    let (model, anim) = parts.first_person;
    let pd = d.child("first_person").expect("weap first person");
    let mut fp = Vec::new();
    if model.is_some() || anim.is_some() {
        for _ in 0..2 {
            let mut e = defs::default_record(pd);
            set(
                &mut e,
                "model",
                Val::tag(FourCC(*b"mode"), model.unwrap_or(TagId::NULL)),
            )?;
            set(
                &mut e,
                "animations",
                Val::tag(FourCC(*b"jmad"), anim.unwrap_or(TagId::NULL)),
            )?;
            fp.push(e);
        }
    }
    set(&mut r, "first_person", Val::Block(fp))?;
    built(d, &r)
}

/// Halo 1's triggers' bytes, each `h1::TRIGGER_SIZE`, read by the caller
/// into `b`'s tail: this takes them from [`h1::Weapon`]'s reader layout.
fn h1_triggers(b: &[u8]) -> Result<Vec<Vec<u8>>> {
    // The caller passes the concatenated trigger elements after the root
    // ([`weapon_bytes`]).
    let root = h1::WEAP_SIZE;
    let bytes = b.get(root..).ok_or(Error::Truncated("weap root"))?;
    if bytes.len() % h1::TRIGGER_SIZE != 0 {
        return Err(Error::Truncated("weap trigger"));
    }
    Ok(bytes
        .chunks_exact(h1::TRIGGER_SIZE)
        .map(<[u8]>::to_vec)
        .collect())
}

/// Halo 1's `weap` root followed by its trigger elements, the form
/// [`weapon`] reads its by-offset words from.
pub fn weapon_bytes(map: &h1_map::H1Map, tag: &h1_map::Tag) -> Result<Vec<u8>> {
    let b = h1::tag_bytes(map, tag, b"weap", h1::WEAP_SIZE)?;
    let mut out = b[..h1::WEAP_SIZE].to_vec();
    let blk = h1_map::Block::read(b, 0x4fc).ok_or(Error::Truncated("weap triggers"))?;
    out.extend_from_slice(map.block(blk, h1::TRIGGER_SIZE)?);
    Ok(out)
}

/// What a rebuilt projectile references.
#[derive(Clone, Debug, Default)]
pub struct ProjectileParts {
    pub hlmt: Option<TagId>,
    /// Converted Halo 1 damage: impact and detonation.
    pub impact_damage: Option<TagId>,
    pub detonation_damage: Option<TagId>,
    /// Halo 1's converted tags over those ([`Halo1Refs`]: detonation
    /// effects, flyby sound, material effects).
    pub halo1: Halo1Refs,
    /// The material responses ([`responses`]).
    pub responses: Vec<(&'static str, i16, Response)>,
    /// The projectile's material effects (`foot`, [`projectile_foot`]):
    /// where Halo 2 reads the impact effects it plays.
    pub foot: Option<TagId>,
}

/// Halo 2's `foot` kind for a projectile's response word: the impact
/// effect set `0xfd7d0` asks `0x1883e0` for is `0x0f + response`
/// (`projectile_hit::impact::arms`), and retail weapons' feet hold their
/// per-material impact effects at kind 15 (the smg's 59 effects), response 0.
pub const FOOT_FIRST_RESPONSE_KIND: usize = 15;
/// Kinds of a retail weapon `foot` (the smg's has 21).
pub const FOOT_KINDS: usize = 21;

/// The `foot` kinds a projectile's impact effects go in: each material
/// response's effect under the kind its response word asks for, for that
/// material. Halo 2 plays a projectile's impact effect only from the `foot`
/// at `obje +0x54` (`0xfd7d0` answers no effect when the datum at `+0x58`
/// is none); the response's own `effect` is not read on an impact.
pub fn projectile_foot_kinds(responses: &[(&'static str, i16, Response)]) -> Vec<rebuild::FootKind> {
    let mut kinds: Vec<rebuild::FootKind> = Vec::new();
    kinds.resize_with(FOOT_KINDS, Default::default);
    for (name, index, r) in responses {
        let Some(effect) = r.effects[0] else { continue };
        let kind = FOOT_FIRST_RESPONSE_KIND + usize::from(r.response);
        if let Some(k) = kinds.get_mut(kind) {
            k.effects.push(rebuild::FootLine { material: name, index: *index, tag: effect });
        }
    }
    kinds
}

/// Halo 1 computes air drag from the two velocities over its authored
/// air interval (0x000c1ac0). Halo 2 blends speed by distance over that
/// same interval (0x000f9527..0x000f95b4).
fn velocity_change_distance(b: &[u8]) -> ([f32; 2], f32) {
    let f = |at| f32::from_bits(u32_at(b, at));
    let bounds = [f(0x1d0), f(0x1d4)];
    let length = bounds[1] - bounds[0];
    if f(0x1e4) == f(0x1e8) {
        ([0.0, 0.0], 1.0)
    } else if length.is_finite() && length > 0.0 {
        (bounds, length.recip())
    } else {
        ([0.0, 0.0], 0.0)
    }
}

#[cfg(test)]
#[test]
fn projectile_velocity_transition_uses_air_distance() {
    let mut bytes = [0; h1::PROJ_SIZE];
    for (at, value) in [(0x1d0, 20.0f32), (0x1d4, 50.0), (0x1e4, 2.0), (0x1e8, 1.0)] {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let (bounds, inverse) = velocity_change_distance(&bytes);
    assert_eq!(bounds, [20.0, 50.0]);
    assert_eq!(inverse, 1.0 / 30.0);
    assert_eq!((35.0 - bounds[0]) * inverse, 0.5);
}

/// The `proj` root from Halo 1's projectile (its tag's bytes `b`).
pub fn projectile(
    p: &h1::Projectile,
    b: &[u8],
    parts: &ProjectileParts,
) -> Result<Block> {
    let d = def(b"proj")?;
    let mut r = defs::default_record(d);
    refs(&mut r, &parts.halo1)?;
    header(&mut r, "object", PROJECTILE_TYPE, &p.object, parts.hlmt)?;
    for (path, at, per_tick) in PROJECTILE_WORDS {
        let w = if *per_tick {
            (f32::from_bits(u32_at(b, *at)) * crate::convert::TICKS_PER_SECOND).to_bits()
        } else {
            u32_at(b, *at)
        };
        word(&mut r, path, w)?;
    }
    let (change_distance, inverse) = velocity_change_distance(b);
    set(&mut r, "velocity_change_distance", Val::floats(&change_distance))?;
    set(
        &mut r,
        "inverse_velocity_change_distance",
        Val::Float(inverse),
    )?;
    // Halo 1's detonation noise (`+0x1f0`, i16) in the low half of `+0xe4`.
    word(
        &mut r,
        "detonation_noise",
        u32::from(p.detonation_noise as u16),
    )?;
    set(
        &mut r,
        "material_responses",
        Val::Block(response_elements(d, &parts.responses)?),
    )?;
    if let Some(foot) = parts.foot {
        set(&mut r, PROJECTILE_FOOT, Val::tag(FourCC(*b"foot"), foot))?;
    }
    set(&mut r, "collision_radius", Val::Float(p.collision_radius))?;
    set(&mut r, "maximum_range", Val::Float(p.maximum_range))?;
    if p.initial_velocity != p.final_velocity {
        // H2 compares this guidance scalar numerically against zero at
        // 0xf88df. Its unused sign distinguishes the H1 flight law.
        word(&mut r, "targeted_leading_fraction", tags::H1_PROJECTILE_VELOCITY_CURVE)?;
    }
    let jpt = FourCC(*b"jpt!");
    set(
        &mut r,
        "impact_damage",
        Val::tag(jpt, parts.impact_damage.unwrap_or(TagId::NULL)),
    )?;
    set(
        &mut r,
        "detonation_damage",
        Val::tag(jpt, parts.detonation_damage.unwrap_or(TagId::NULL)),
    )?;
    built(d, &r)
}

/// Halo 1's projectile material responses: `proj +0x240`, elements of
/// `0xa0`, one per Halo 1 material type in [`MATERIALS`] order.
pub const H1_RESPONSES: usize = 0x240;
pub const H1_RESPONSE_SIZE: usize = 0xa0;

pub use h1_convert::materials::MATERIALS;

/// The material every element not written for one material covers.
pub const DEFAULT_MATERIAL: &str = "default_material";

/// Halo 2's response for Halo 1's: disappear and detonate (0, 1) impact
/// (0), reflect (2) bounce (4), overpenetrate (3) overpenetrate (2),
/// attach (4) attach (3). V: on the retail pairs the mapped Halo 1
/// response of most materials is the Halo 2 default material's (frag and
/// plasma grenades 4, needle 3, rocket and bullets 0; Halo 1's water
/// overpenetration is retail's 2 on the liquids; `weapon_rebuild_disc`).
pub fn response(h1: u16) -> Option<u16> {
    match h1 {
        0 | 1 => Some(0),
        2 => Some(4),
        3 => Some(2),
        4 => Some(3),
        _ => None,
    }
}

/// One material response's values, in Halo 2's terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Response {
    pub effects: [Option<TagId>; 3],
    pub response: u16,
    pub potential_response: u16,
    pub potential_flags: u16,
    pub chance: f32,
    pub angle_bounds: [f32; 2],
    /// World units per second (Halo 1's per tick, times 30).
    pub velocity_bounds: [f32; 2],
    pub scale_effects_by: u16,
    pub angular_noise: f32,
    pub velocity_noise: f32,
    pub initial_friction: f32,
    pub maximum_distance: f32,
    pub parallel_friction: f32,
    pub perpendicular_friction: f32,
}

impl Response {
    /// From one Halo 1 element (`0xa0`): flags `+0` (zero on the disc),
    /// response `+2`, effect `+4`, potential response `+0x24` and its
    /// flags `+0x26`, skip fraction `+0x28` (the chance is one less it),
    /// angle bounds `+0x2c`,
    /// velocity bounds `+0x34` (per tick), potential effect `+0x3c`, scale
    /// effects by `+0x5c`, angular and velocity noise `+0x60`, `+0x64`,
    /// detonation effect `+0x68`, initial friction `+0x90`, maximum
    /// distance `+0x94`, parallel and perpendicular friction `+0x98`,
    /// `+0x9c`. A response Halo 2 has no counterpart for is an error.
    pub fn from_h1(e: &[u8]) -> Result<Self> {
        let h = |o: usize| u16::from_le_bytes([e[o], e[o + 1]]);
        let f = |o: usize| f32::from_bits(u32_at(e, o));
        let tick = crate::convert::TICKS_PER_SECOND;
        let map =
            |v: u16| response(v).ok_or_else(|| Error::Invalid(format!("material response {v}")));
        // A potential response is set when Halo 1's is not disappear (0)
        // or has flags; Halo 2 holds the chance it happens, Halo 1 the
        // fraction it is skipped. V: the plasma grenade's (attach, only
        // against units, skip 0) is retail's (3, 1, chance 1). Unset, it
        // is retail's unused one (0, 0, chance 0).
        let potential = h(0x24) != 0 || h(0x26) != 0;
        Ok(Self {
            effects: [None; 3],
            response: map(h(2))?,
            potential_response: if potential { map(h(0x24))? } else { 0 },
            potential_flags: if potential { h(0x26) } else { 0 },
            chance: if potential { 1.0 - f(0x28) } else { 0.0 },
            angle_bounds: [f(0x2c), f(0x30)],
            velocity_bounds: [f(0x34) * tick, f(0x38) * tick],
            scale_effects_by: h(0x5c),
            angular_noise: f(0x60),
            velocity_noise: f(0x64) * tick,
            initial_friction: f(0x90),
            maximum_distance: f(0x94),
            parallel_friction: f(0x98),
            perpendicular_friction: f(0x9c),
        })
    }
}

/// Halo 1's responses (`b` its `proj` bytes, `+0x240`) as Halo 2
/// elements: the response most Halo 1 materials share (the first such
/// on a tie) for [`DEFAULT_MATERIAL`], then one element per Halo 1
/// material whose response differs, for its [`MATERIALS`] name (the
/// first Halo 1 material wins where two share a name). Each as
/// (material name, its index in `materials`, values).
pub fn responses(
    h1: &h1_map::H1Map,
    b: &[u8],
    materials: &[String],
    convert: impl FnMut(h1_map::TagId) -> Result<TagId>,
) -> Result<Vec<(&'static str, i16, Response)>> {
    responses_from(&read_responses(h1, b, convert)?, materials)
}

/// Halo 1's responses (`b` its `proj` bytes), one per Halo 1 material in
/// [`MATERIALS`] order, their effects converted by `convert`.
pub fn read_responses(
    h1: &h1_map::H1Map,
    b: &[u8],
    mut convert: impl FnMut(h1_map::TagId) -> Result<TagId>,
) -> Result<Vec<Response>> {
    let blk =
        h1_map::Block::read(b, H1_RESPONSES).ok_or(Error::Truncated("proj material responses"))?;
    let mut all = Vec::new();
    for row in h1
        .block(blk, H1_RESPONSE_SIZE)?
        .chunks_exact(H1_RESPONSE_SIZE)
    {
        let mut response = Response::from_h1(row)?;
        for (slot, at) in response.effects.iter_mut().zip([4, 0x3c, 0x68]) {
            let reference =
                h1_map::TagRef::read(row, at).ok_or(Error::Truncated("response effect"))?;
            if !reference.id.is_none() {
                *slot = Some(convert(reference.id)?);
            }
        }
        all.push(response);
    }
    Ok(all)
}

/// [`responses`] from Halo 1's responses already read.
pub fn responses_from(
    all: &[Response],
    materials: &[String],
) -> Result<Vec<(&'static str, i16, Response)>> {
    let index = |name: &str| -> Result<i16> {
        materials
            .iter()
            .position(|m| m == name)
            .map(|i| i as i16)
            .ok_or_else(|| Error::Invalid(format!("the base has no global material {name}")))
    };
    let Some(common) = all
        .iter()
        .max_by_key(|r| {
            let n = all.iter().filter(|x| x == r).count();
            // The first on a tie: max_by_key keeps the last maximum.
            (n, std::cmp::Reverse(all.iter().position(|x| x == *r)))
        })
        .copied()
    else {
        return Ok(Vec::new());
    };
    let mut out = vec![(DEFAULT_MATERIAL, index(DEFAULT_MATERIAL)?, common)];
    for (r, (_, name)) in all.iter().zip(MATERIALS.iter()) {
        if *r != common && !out.iter().any(|o| o.0 == *name) {
            out.push((name, index(name)?, *r));
        }
    }
    Ok(out)
}

/// Halo 2 global materials with no Halo 1 counterpart, by name prefix, take
/// the response of the closest Halo 1 material (named by its Halo 2 name in
/// [`MATERIALS`]); the first prefix that matches wins, so specific ones come
/// first. A material that matches none has no element and falls to its
/// parent's, down to [`DEFAULT_MATERIAL`] (`0xfd4c0` walks the parents).
pub const H2_MATERIAL_FALLBACKS: &[(&str, &str)] = &[
    (DEFAULT_MATERIAL, "hard_terrain_stone"),
    ("hard_terrain", "hard_terrain_stone"),
    ("hard_metal_thick", "hard_metal_thick"),
    ("hard_metal_solid", "hard_metal_thick"),
    ("hard_metal", "hard_metal_thin"),
    ("hard_floodflesh", "tough_floodflesh_combatform"),
    ("hard", "hard_terrain_stone"),
    ("tough_terrain", "tough_terrain_dirt"),
    ("tough_organic", "tough_organic_wood"),
    ("tough_inorganic_armor", "tough_inorganic_armor_hum"),
    ("tough_inorganic", "tough_inorganic_plastic"),
    ("tough_floodflesh", "tough_floodflesh_combatform"),
    ("tough", "tough_organic_wood"),
    ("soft_terrain", "tough_terrain_dirt"),
    ("soft_organic_plant", "soft_organic_plant_leafy"),
    ("soft_organic", "soft_organic_flesh"),
    ("soft_inorganic", "tough_inorganic_plastic"),
    ("soft", "tough_terrain_dirt"),
    ("brittle", "brittle_glass"),
    ("energy_shield_thick", "energy_shield_thick_for"),
    ("energy", "energy_shield_thin"),
    ("liquid", "liquid_thin_water"),
];

/// The index in [`MATERIALS`] of the Halo 1 material whose response Halo 2
/// material `name` takes: the Halo 1 material of that very name, else the
/// first of [`H2_MATERIAL_FALLBACKS`] whose prefix starts `name`.
pub fn h1_material_for(name: &str) -> Option<usize> {
    let by_name = |n: &str| MATERIALS.iter().position(|(_, h2)| *h2 == n);
    by_name(name).or_else(|| {
        H2_MATERIAL_FALLBACKS
            .iter()
            .find(|(prefix, _)| name.starts_with(prefix))
            .and_then(|(_, h1)| by_name(h1))
    })
}

fn intern(name: &str) -> &'static str {
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    static NAMES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = names.get(name) {
        return n;
    }
    let n: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.insert(n);
    n
}

/// The named loss for a Halo 1 projectile whose response block ends before
/// Halo 1's last material (`count` rows of [`MATERIALS`]): the materials past
/// the block's end get no element, so Halo 2 takes their parent's response
/// (the global material's parent, ending at `default_material`). Retail Halo 1
/// rows for those materials are not in the tag, so no response is invented.
pub fn short_response_loss(count: usize) -> String {
    format!(
        "projectile material responses: the tag has {count} of Halo 1's {} rows; the {} materials past its end get no element and take their parent's response in Halo 2",
        MATERIALS.len(),
        MATERIALS.len() - count
    )
}

/// The Halo 1 materials of [`MATERIALS`] that share their Halo 2 name with an
/// earlier one, each as (its index, the earlier index that wins the name).
/// Halo 2 has one global material where Halo 1 has two ("metal (hollow)" and
/// "metal (thin)"), so the later one's effects and sounds have no home.
pub fn folded_materials() -> Vec<(usize, usize)> {
    (0..MATERIALS.len())
        .filter_map(|i| {
            (0..i)
                .find(|&j| MATERIALS[j].1 == MATERIALS[i].1)
                .map(|j| (i, j))
        })
        .collect()
}

/// The named loss for a projectile whose material responses differ between
/// two Halo 1 materials Halo 2 cannot tell apart ([`folded_materials`]): the
/// later material's response (its impact effects) is not carried. One entry
/// per such pair; none when the responses are equal or the block is short.
pub fn folded_response_losses(all: &[Response]) -> Vec<String> {
    folded_materials()
        .into_iter()
        .filter_map(|(later, winner)| {
            let (l, w) = (all.get(later)?, all.get(winner)?);
            (l != w).then(|| {
                format!(
                    "projectile material responses: Halo 1's {:?} response differs from {:?} and both are Halo 2's {}; only the second's is written",
                    MATERIALS[later].0, MATERIALS[winner].0, MATERIALS[later].1
                )
            })
        })
        .collect()
}

/// The named losses for one Halo 1 `foot` kind (`kind`, its index; `materials`
/// in [`MATERIALS`] order) whose sounds or effects differ between two Halo 1
/// materials Halo 2 cannot tell apart ([`folded_materials`]): where the
/// earlier material has a sound (or effect), the later one's different one has
/// no Halo 2 element. A later one with an earlier none is written.
pub fn folded_foot_losses(kind: usize, materials: &[h1::FootMaterial]) -> Vec<String> {
    let mut out = Vec::new();
    for (later, winner) in folded_materials() {
        let (Some(l), Some(w)) = (materials.get(later), materials.get(winner)) else {
            continue;
        };
        for (what, a, b) in [("sound", l.sound, w.sound), ("effect", l.effect, w.effect)] {
            if a.is_some() && b.is_some() && a != b {
                out.push(format!(
                    "foot kind {kind}: Halo 1's {:?} {what} differs from {:?} and both are Halo 2's {}; only the second's is written",
                    MATERIALS[later].0, MATERIALS[winner].0, MATERIALS[later].1
                ));
            }
        }
    }
    out
}

/// One element per Halo 2 global material of `materials` that has a Halo 1
/// counterpart ([`h1_material_for`]), carrying that material's response:
/// [`DEFAULT_MATERIAL`] first, then the base's order. A surface's material
/// (a Halo 2 level's, or a Halo 1 level's after the BSP conversion) finds
/// its own element or its parent's, and the response word and the `foot`
/// effect ([`projectile_foot_kinds`]) come from the same element. No
/// "most common response" stands in for a material. A Halo 1 block may end
/// before the last of [`MATERIALS`]; a material past its end has no element.
pub fn responses_by_h2_material(
    all: &[Response],
    materials: &[String],
) -> Result<Vec<(&'static str, i16, Response)>> {
    if all.len() > MATERIALS.len() {
        return Err(Error::Invalid(format!(
            "{} material responses, more than Halo 1's {}",
            all.len(),
            MATERIALS.len()
        )));
    }
    let default = materials
        .iter()
        .position(|m| m == DEFAULT_MATERIAL)
        .ok_or_else(|| Error::Invalid(format!("the base has no global material {DEFAULT_MATERIAL}")))?;
    let mut out = Vec::new();
    let mut put = |name: &str, index: usize| {
        // A block shorter than Halo 1's material list (the disc's
        // sentinel beam has 31, teleport ring 32) has no row for the
        // later materials: those get no element and take their parent's.
        if let Some(r) = h1_material_for(name).and_then(|h1| all.get(h1)) {
            out.push((intern(name), index as i16, *r));
        }
    };
    put(DEFAULT_MATERIAL, default);
    for (i, name) in materials.iter().enumerate() {
        if i != default {
            put(name, i);
        }
    }
    Ok(out)
}

/// Write each material response with its three authored effect references.
fn response_elements(d: &StructDef, list: &[(&'static str, i16, Response)]) -> Result<Vec<Record>> {
    let ed = d
        .child("material_responses")
        .ok_or_else(|| Error::Invalid("proj material_responses".into()))?;
    let mut out = Vec::new();
    for (name, index, r) in list {
        let mut e = defs::default_record(ed);
        let int = |v: u16| Val::Int(i64::from(v));
        let pair = |v: [f32; 2]| Val::floats(&v);
        for (field, id) in ["effect", "potential_effect", "detonation_effect"]
            .into_iter()
            .zip(r.effects)
        {
            if let Some(id) = id {
                set(&mut e, field, Val::tag(FourCC(*b"effe"), id))?;
            }
        }
        set(&mut e, "response", int(r.response))?;
        set(&mut e, "material_name", Val::text(name))?;
        set(&mut e, "material", Val::Int(i64::from(*index)))?;
        set(&mut e, "potential_response", int(r.potential_response))?;
        set(&mut e, "potential_flags", int(r.potential_flags))?;
        set(&mut e, "chance", Val::Float(r.chance))?;
        set(&mut e, "angle_bounds", pair(r.angle_bounds))?;
        set(&mut e, "velocity_bounds", pair(r.velocity_bounds))?;
        set(&mut e, "scale_effects_by", int(r.scale_effects_by))?;
        set(&mut e, "angular_noise", Val::Float(r.angular_noise))?;
        set(&mut e, "velocity_noise", Val::Float(r.velocity_noise))?;
        set(&mut e, "initial_friction", Val::Float(r.initial_friction))?;
        set(&mut e, "maximum_distance", Val::Float(r.maximum_distance))?;
        set(&mut e, "parallel_friction", Val::Float(r.parallel_friction))?;
        set(
            &mut e,
            "perpendicular_friction",
            Val::Float(r.perpendicular_friction),
        )?;
        out.push(e);
    }
    Ok(out)
}

/// What rebuilt equipment references.
#[derive(Clone, Debug, Default)]
pub struct EquipmentParts {
    pub hlmt: Option<TagId>,
    pub predicted: Vec<Predicted>,
    /// Halo 1's converted tags over those ([`Halo1Refs`]: material
    /// effects).
    pub halo1: Halo1Refs,
}

/// The `eqip` root from Halo 1's equipment. A health pack needs a positive
/// amount (docs/games/h1-runtime/health.md): a zero time becomes 1.
pub fn equipment(e: &h1::Equipment, b: &[u8], parts: &EquipmentParts) -> Result<Block> {
    let d = def(b"eqip")?;
    let mut r = defs::default_record(d);
    refs(&mut r, &parts.halo1)?;
    item_words(&mut r, b)?;
    header(&mut r, "item.obje", EQUIPMENT_TYPE, &e.object, parts.hlmt)?;
    rebuild::predicted_resources(b"eqip", &mut r, "item.obje", &parts.predicted)?;
    set(&mut r, "powerup_type", Val::Int(e.powerup_type.into()))?;
    set(&mut r, "grenade_type", Val::Int(e.grenade_type.into()))?;
    let time = if e.powerup_type == crate::convert::POWERUP_HEALTH && e.powerup_time <= 0.0 {
        1.0
    } else {
        e.powerup_time
    };
    set(&mut r, "powerup_time", Val::Float(time))?;
    built(d, &r)
}

/// A pure impulse may have a radius without changing body or shield vitality.
pub(crate) fn has_vitality_damage(b: &[u8]) -> bool {
    [H1_DAMAGE_LOWER, H1_DAMAGE_UPPER, H1_DAMAGE_UPPER + 4]
        .into_iter()
        .any(|at| f32::from_bits(u32_at(b, at)) > 0.0)
}

#[cfg(test)]
#[test]
fn shock_wave_radius_does_not_count_as_vitality_damage() {
    let mut bytes = [0; H1_JPT_MIN];
    bytes[4..8].copy_from_slice(&8.0f32.to_le_bytes());
    assert!(!has_vitality_damage(&bytes));
    bytes[H1_DAMAGE_UPPER + 4..H1_DAMAGE_UPPER + 8].copy_from_slice(&1.0f32.to_le_bytes());
    assert!(has_vitality_damage(&bytes));
}

/// Halo 1 damage, camera impulse, shake and player feedback.
pub fn damage(b: &[u8], sound: Option<TagId>) -> Result<Block> {
    damage_with_scale(b, sound, None)
}

pub(crate) fn damage_with_scale(
    b: &[u8],
    sound: Option<TagId>,
    scale: Option<&str>,
) -> Result<Block> {
    let d = def(b"jpt!")?;
    let mut r = defs::default_record(d);
    set(&mut r, "sound", Val::tag(FourCC(*b"snd!"), sound.unwrap_or(TagId::NULL)))?;
    if let Some(scale) = scale {
        set(&mut r, "general_damage", Val::text(scale))?;
    }
    if b.len() < H1_JPT_MIN { return Err(Error::Truncated("jpt! root")); }
    for (path, at) in [
        ("radius", 0), ("radius+0x4", 4), ("cutoff_scale", 8),
        ("flags", 0xc), ("area_of_effect_core_radius", 0x1cc), ("damage_inner_cone_angle", 0x1dc),
        ("active_camouflage_damage", 0x1e0), ("duration", 0x98), ("fade_function", 0x9c),
        ("rotation", 0xa0), ("pushback", 0xa4), ("jitter", 0xb8),
        ("jitter+0x4", 0xbc), ("shake_duration", 0xcc), ("falloff_function", 0xd0),
        ("random_translation", 0xd4), ("random_rotation", 0xd8), ("wobble_function", 0xe8),
        ("wobble_weight", 0xf0),
    ] {
        word(&mut r, path, u32_at(b, at))?;
    }
    let f = |at: usize| f32::from_bits(u32_at(b, at));
    word(&mut r, "wobble_function_period", (f(0xec) / 30.0).to_bits())?;
    let category = u32_at(b, 0x1c4);
    set(
        &mut r,
        "h1_damage_category",
        Val::Int((map::H1_DAMAGE_CATEGORY | (category >> 16)).into()),
    )?;
    set(&mut r, "h1_death_impulse", Val::Float(f(0x1f4)))?;
    // The same word is Halo 1's instantaneous acceleration, the blast's
    // push. Halo 2's damage reads it at `+0x40` (`ReportHost::effect_scale`);
    // left zero, the impulse step returns before it moves anything.
    set(&mut r, "instantaneous_acceleration", Val::Float(f(0x1f4)))?;
    // H1 sniper rounds have a distinct category. H2 uses the bullet category.
    let category = if category >> 16 == 5 { (category & 0xffff) | (2 << 16) } else { category };
    word(&mut r, "side_effect", category)?;
    word(&mut r, "damage_flags", u32_at(b, 0x1c8))?;
    if [0x34, 0x60, 0x74].iter().any(|at| f(*at) > 0.0) {
        let rd = d.child("player_responses").expect("damage response");
        let mut response = defs::default_record(rd);
        // The flash colour is ARGB at `+0x4c..+0x5c`, after four bytes of
        // padding at `+0x48` (zero in every disc `jpt!`) and before the low
        // vibration's frequency at `+0x5c`.
        for (path, at) in [
            ("type", 0x24), ("duration", 0x34), ("fade_function", 0x38),
            ("maximum_intensity", 0x44), ("color", H1_FLASH_COLOUR), ("color+0x4", H1_FLASH_COLOUR + 4),
            ("color+0x8", H1_FLASH_COLOUR + 8), ("color+0xc", H1_FLASH_COLOUR + 0xc),
            ("low_frequency_vibration_duration", 0x60), ("high_frequency_vibration_duration", 0x74),
        ] {
            word(&mut response, path, u32_at(b, at))?;
        }
        for (path, magnitude, shape) in [("low_frequency_vibration_function", 0x5c, 0x64), ("high_frequency_vibration_function", 0x70, 0x78)] {
            use tags::effects::function::{Function, FunctionType};
            let envelope = Function {
                kind: FunctionType::Transition, flags: 0,
                sub_types: [b[shape], 0], range: [0.0; 2], unknown_0c: [0; 8],
                payload: [f(magnitude), 0.0, 0.0, 1.0].into_iter()
                    .flat_map(f32::to_le_bytes).collect(),
            };
            set(&mut response, path, Val::Data(envelope.to_bytes()))?;
        }
        // H1 authors one response. H2 selects by shield, body or local firing
        // feedback. Both projectile and firing slots may name the same tag.
        let mut responses = Vec::new();
        for selector in 0..3 {
            let mut entry = response.clone();
            word(&mut entry, "response_type", selector)?;
            responses.push(entry);
        }
        set(&mut r, "player_responses", Val::Block(responses))?;
    }
    set(&mut r, "damage_lower_bound", Val::Float(f(H1_DAMAGE_LOWER)))?;
    set(
        &mut r,
        "damage_upper_bound",
        Val::floats(&[f(H1_DAMAGE_UPPER), f(H1_DAMAGE_UPPER + 4)]),
    )?;
    // A Halo 1 tag: the root reaches the end of Halo 1's extension, which
    // holds the dialogue category and impulse (`h1=` in `defs/jpt_.txt`).
    defs::to_built_as(d, &r, tags::repo::TagFormat::Halo1, &mut |_| None)
        .map_err(|e| Error::Invalid(e.to_string()))
}

/// Halo 1 `jpt!` screen flash colour, float ARGB. V (Gephyrophobia): the
/// frag grenade's `explosion` is 0, 1, 1, 0 (yellow), `globals\\falling`
/// 0.5, 1, 0, 0 (red); the word before it is zero on every disc `jpt!`.
pub const H1_FLASH_COLOUR: usize = 0x4c;

/// Minimum Halo 1 `jpt!` bytes for the scalar damage and feedback fields.
/// The last of them this converter reads is the damage impulse at `+0x1f4`
/// (Halo 1 dialogue selection at `0x4721b`). The source material
/// multipliers follow at `+0x200`.
pub const H1_JPT_MIN: usize = 0x1f8;

#[cfg(test)]
mod foot_tests {
    use super::*;

    fn response(word: u16, effect: Option<TagId>) -> Response {
        Response {
            effects: [effect, None, None],
            response: word,
            potential_response: 0,
            potential_flags: 0,
            chance: 0.0,
            angle_bounds: [0.0; 2],
            velocity_bounds: [0.0; 2],
            scale_effects_by: 0,
            angular_noise: 0.0,
            velocity_noise: 0.0,
            initial_friction: 0.0,
            maximum_distance: 0.0,
            parallel_friction: 0.0,
            perpendicular_friction: 0.0,
        }
    }

    /// The bullet's converted responses (the store's `bullet.proj`): the
    /// default material overpenetrates with the elite armour's effect, the
    /// stone impacts with its own. Each effect goes under kind 15 plus its
    /// response word, for its material, and an effect-less response adds none.
    #[test]
    fn a_projectiles_impact_effects_fill_the_foot_kind_of_their_response() {
        let list = [
            ("default_material", 0i16, response(2, Some(TagId(0xe1)))),
            ("hard_terrain_stone", 102, response(0, Some(TagId(0xe2)))),
            ("hard_metal_thin", 54, response(0, None)),
        ];
        let kinds = projectile_foot_kinds(&list);
        assert_eq!(kinds.len(), FOOT_KINDS);
        let fill: Vec<_> = kinds.iter().enumerate().filter(|(_, k)| !k.effects.is_empty()).map(|(i, _)| i).collect();
        assert_eq!(fill, [15, 17]);
        assert_eq!(kinds[15].effects.len(), 1);
        assert_eq!((kinds[15].effects[0].material, kinds[15].effects[0].index), ("hard_terrain_stone", 102));
        assert_eq!(kinds[17].effects[0].tag, TagId(0xe1));
    }

    #[test]
    fn the_projectile_root_names_its_material_effects() {
        let d = def(b"proj").unwrap();
        let mut r = defs::default_record(d);
        set(&mut r, PROJECTILE_FOOT, Val::tag(FourCC(*b"foot"), TagId(0xe3))).unwrap();
        built(d, &r).unwrap();
        rebuild::foot(&projectile_foot_kinds(&[("default_material", 0, response(0, Some(TagId(0xe1))))])).unwrap();
    }
}

#[cfg(test)]
mod material_map_tests {
    use super::*;

    fn all() -> Vec<Response> {
        MATERIALS
            .iter()
            .enumerate()
            .map(|(i, _)| Response {
                effects: [Some(TagId(0x100 + i as u32)), None, None],
                response: (i % 3) as u16,
                potential_response: 0,
                potential_flags: 0,
                chance: 0.0,
                angle_bounds: [0.0; 2],
                velocity_bounds: [0.0; 2],
                scale_effects_by: 0,
                angular_noise: 0.0,
                velocity_noise: 0.0,
                initial_friction: 0.0,
                maximum_distance: 0.0,
                parallel_friction: 0.0,
                perpendicular_friction: 0.0,
            })
            .collect()
    }

    fn h1_of(name: &str) -> &'static str {
        MATERIALS[h1_material_for(name).unwrap_or_else(|| panic!("{name} has no H1 response"))].0
    }

    /// Halo 2 levels' surfaces (Lockout's stone, concrete and metal) and a
    /// Halo 1 level's (Blood Gulch's, after the BSP conversion, are the
    /// [`MATERIALS`] names): each lands on the closest Halo 1 response by name.
    #[test]
    fn halo_2_and_halo_1_level_materials_take_the_closest_halo_1_response() {
        assert_eq!(h1_of("hard_terrain_concrete"), "stone");
        assert_eq!(h1_of("hard_terrain_stone"), "stone");
        assert_eq!(h1_of("hard_terrain_rock"), "stone");
        assert_eq!(h1_of("hard_metal_thin"), "metal (hollow)");
        assert_eq!(h1_of("hard_metal_thick"), "metal (thick)");
        assert_eq!(h1_of("hard_metal_solid"), "metal (thick)");
        assert_eq!(h1_of("hard_metal_thin_hum_masterchief"), "cyborg armor");
        assert_eq!(h1_of("tough_terrain_dirt"), "dirt");
        assert_eq!(h1_of("tough_terrain_grass"), "dirt");
        assert_eq!(h1_of("tough_terrain_sand"), "sand");
        assert_eq!(h1_of("soft_terrain_snow"), "snow");
        assert_eq!(h1_of("tough_organic_wood"), "wood");
        assert_eq!(h1_of("liquid_thin_water"), "water");
        assert_eq!(h1_of(DEFAULT_MATERIAL), "stone");
    }

    /// Halo 1's "metal (hollow)" and "metal (thin)" are one Halo 2 material;
    /// that fold is named, never silent, when their sounds or effects differ.
    #[test]
    fn two_halo_1_materials_that_fold_into_one_are_named_when_they_differ() {
        assert_eq!(folded_materials(), vec![(6, 5)]);
        let mut same = all();
        same[6] = same[5];
        assert!(folded_response_losses(&same).is_empty());
        let differ = all();
        let loss = folded_response_losses(&differ);
        assert_eq!(loss.len(), 1);
        assert!(loss[0].contains("metal (thin)") && loss[0].contains("hard_metal_thin"), "{loss:?}");
        // A block ending before the later material has nothing to lose.
        assert!(folded_response_losses(&differ[..6]).is_empty());

        let mat = |sound: Option<u32>, effect: Option<u32>| h1::FootMaterial {
            sound: sound.map(h1_map::TagId),
            effect: effect.map(h1_map::TagId),
        };
        let mut kind: Vec<h1::FootMaterial> = (0..MATERIALS.len()).map(|_| mat(None, None)).collect();
        assert!(folded_foot_losses(0, &kind).is_empty());
        kind[5] = mat(Some(1), None);
        kind[6] = mat(Some(2), None);
        let loss = folded_foot_losses(3, &kind);
        assert_eq!(loss.len(), 1);
        assert!(loss[0].starts_with("foot kind 3: ") && loss[0].contains("sound"), "{loss:?}");
        // The same sound is no loss; a later one beside an earlier none is written.
        kind[6] = mat(Some(1), None);
        assert!(folded_foot_losses(3, &kind).is_empty());
        kind[5] = mat(None, None);
        kind[6] = mat(Some(2), None);
        assert!(folded_foot_losses(3, &kind).is_empty());
    }

    /// The disc's sentinel beam carries 31 responses and the teleport ring
    /// 32: a material past the block's end has no element, the rest keep
    /// theirs, and the build goes on.
    #[test]
    fn a_short_response_block_leaves_out_the_materials_past_its_end() {
        let materials: Vec<String> = ["default_material", "hard_terrain_stone", "hard_metal_solid_cov_hunter", "hard_terrain_ice"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let short: Vec<Response> = all().into_iter().take(31).collect();
        let list = responses_by_h2_material(&short, &materials).unwrap();
        let got: Vec<_> = list.iter().map(|(n, i, _)| (*n, *i)).collect();
        assert_eq!(got, vec![("default_material", 0), ("hard_terrain_stone", 1)]);
        let long: Vec<Response> = all().into_iter().chain(all().into_iter().take(1)).collect();
        assert!(responses_by_h2_material(&long, &materials).is_err());
    }

    #[test]
    fn a_short_response_block_is_a_named_loss() {
        let m = short_response_loss(31);
        assert!(m.contains("31 of Halo 1's"), "{m}");
        assert!(m.contains("take their parent's response"), "{m}");
    }

    #[test]
    fn a_material_with_no_counterpart_has_no_element() {
        assert_eq!(h1_material_for("sparkly_unknown"), None);
        assert_eq!(h1_material_for(""), None);
    }

    /// The default material is stone's response, not the elite's or the most
    /// common one, and each element's response word and effect are one H1
    /// response's.
    #[test]
    fn the_elements_cover_the_global_materials_and_default_to_stone() {
        let names = [
            "default_material",
            "hard_terrain_concrete",
            "hard_metal_solid",
            "hard_terrain_stone",
            "sparkly_unknown",
        ];
        let materials: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        let all = all();
        let list = responses_by_h2_material(&all, &materials).unwrap();
        let got: Vec<_> = list.iter().map(|(n, i, _)| (*n, *i)).collect();
        assert_eq!(
            got,
            [("default_material", 0), ("hard_terrain_concrete", 1), ("hard_metal_solid", 2), ("hard_terrain_stone", 3)]
        );
        let stone = all[2];
        assert_eq!(list[0].2, stone);
        assert_eq!(list[1].2, stone);
        assert_eq!(list[2].2, all[7]);
        let kinds = projectile_foot_kinds(&list);
        let lines: usize = kinds.iter().map(|k| k.effects.len()).sum();
        assert_eq!(lines, 4);
    }

    #[test]
    fn a_base_without_the_default_material_is_an_error() {
        let materials = vec!["hard_terrain_stone".to_string()];
        assert!(responses_by_h2_material(&all(), &materials).is_err());
    }

    /// Every H1 material the table names exists in [`MATERIALS`].
    #[test]
    fn every_fallback_names_a_halo_1_material() {
        for (_, h1) in H2_MATERIAL_FALLBACKS {
            assert!(MATERIALS.iter().any(|(_, h2)| h2 == h1), "{h1}");
        }
    }
}

#[cfg(test)]
#[test]
fn a_weapons_melee_reach_is_halo_1s_pyramid() {
    let d = def(b"weap").unwrap();
    let mut r = defs::default_record(d);
    let empty = built(d, &r).unwrap();
    let f = |b: &Block, at: usize| f32::from_le_bytes(b.bytes[at..at + 4].try_into().unwrap());
    assert_eq!([f(&empty, 0x1b0), f(&empty, 0x1b4), f(&empty, 0x1b8)], [0.0; 3], "the default has no reach");
    melee_reach(&mut r).unwrap();
    let b = built(d, &r).unwrap();
    // The grid's step in Halo 2's strike is half an angle times the grid index.
    assert_eq!(f(&b, 0x1b0) * 0.5, MELEE_STEP);
    assert_eq!(f(&b, 0x1b4) * 0.5, MELEE_STEP);
    assert_eq!(f(&b, 0x1b8), MELEE_DEPTH);
    for (at, what) in [(0x19c, "magnetism angle"), (0x1a0, "magnetism range")] {
        assert_eq!(f(&b, at), 0.0, "{what} stays zero: no lunge");
    }
}
