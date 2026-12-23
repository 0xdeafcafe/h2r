//! The barrel fire `104150` as a typed kernel, by region
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`; the model for a big body by region is
//! [`crate::projectile_hit`].
//!
//! `104150 (stack: weapon, barrel word)`; `ret 8`. The frame is retail's: a
//! stack probe for `0x1e98` bytes and four pushes, so the locals `[esp + n]`
//! (with no push in flight) lie at `frame + n`, `frame = entry esp - 0x1ea8`.
//! Every local is kept in guest memory at that address, as retail keeps it:
//! several are read before any write (the three flag bytes `+11`, `+13`
//! and `+25` are written before the call to `101690`, with `push esi` in
//! flight), the callees are handed pointers into the frame, and the marker
//! buffer of up to 64 records of `0x70` bytes starts at `+2a8`. A retail
//! `[esp + n]` read with `k` words pushed lies at `frame + n - 4 * k`; each
//! region says where it differs.
//!
//! | Region | Module | Does |
//! |---|---|---|
//! | `104150..1042bf` | here | the barrel block (`+1a4 + 0x34 * barrel` of the weapon), its record (`+2d4 + 0xec * barrel` of the definition), the holder, the owner (`101fb0`), the in-hands test (`101690`), the charge (`d1490`), the game-mode flags |
//! | `1042bf..104457` | here | the barrel's markers (`b8d30`, up to `0x40`), their mean position, the shot's random seed (`seed * 0x19660d + 0x3c6ef35f`), the shot record (`15cca0`) |
//! | `104457..10494d`, `104937` | [`aim`] | one projectile of the shot: the marker's point and direction, the unit's shot origin (`c8290`, `109e00`, `cafc0`, `baf40`, `16a7c0`) and the aim by the seat (`106400`, `106320`, `1a4c00`) or the player (`1fddd0`) |
//! | `10496c..104c12` | [`error`] | the aiming error of the one projectile the seed picks: two random angles, the marker's vector turned about the direction and the direction about that |
//! | `104c12..1053e2` | [`spawn`] | the projectile count; per projectile the placement (`b7930`), the spread (`146320`, the perpendicular axis, `1055b0`), the velocity, the object (`b7b40`), its flags and links (`a7870`, `fa100`, `b8c00`, `141590`, `142570`) |
//! | `1053e2..10554e` | [`hit`] | the damage record of the shot (`ba300`, `d66d0`, `d6c80`), outside the campaign mode 4 |
//! | `10554e..1055a9` | here | the loop's end, and the shot's notice (`a7d50`) |
//!
//! The xmm registers that live across regions are in [`R`]; the x87 runs on
//! the `x87` model under the game's control word (`projectile_hit::fpu`).
//! Guest callees stay [`GuestCall`]s with the registers and stack arguments
//! retail sets; the ones that are Rust kernels of `weapon_fire` run directly
//! with the entry `esp` retail would give them. The marker lookup `b8d30`
//! is reached through its hook, `engine::sim_native::marker`.
//!
//! Headroom: the marker buffer is read by the count the lookup answers, a
//! word, and the capacity is the one constant [`MARKERS`]; the per-shot
//! count is a word, not a table size.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{Proj, Weap, WeapBarrels};

use super::{NONE, callee, eye, leaves, shots};
use crate::callout::Callout;
use crate::damage::guest::IMAGE_ONE;
use crate::fields::{Fields, kind_part};
use crate::unit_part::UnitPart;
use crate::weapon::part::{BarrelState, WeaponPart, barrel_state};

pub mod aim;
pub mod error;
pub mod hit;
pub mod spawn;

/// Bytes below the entry `esp` the frame takes: the `0x1e98` probe and four
/// pushes.
pub const FRAME: u32 = 0x1e98 + 0x10;
/// The marker buffer's capacity, the third argument of `b8d30`.
pub const MARKERS: u32 = 0x40;
/// A marker record's size ([`MarkerRecord`]).
pub const RECORD: u32 = MarkerRecord::SIZE;
/// Where the marker buffer starts in the frame.
pub const BUFFER: u32 = 0x2a8;

guest_layout::layout! {
    /// The barrel fire's frame (`esp` once its four registers are pushed).
    /// A slot retail reuses for something else later has a name per use.
    pub struct Frame: 0x1ea8 {
        /// Set when the shot's notice (`a7d50`) is sent after the loop.
        NOTIFY notify @ 0x11: u8,
        /// Whether the weapon is in its holder's hands (`101690`).
        IN_HANDS in_hands @ 0x12: u8,
        /// The same byte in the spawn: the projectile is a tracer.
        TRACER tracer @ 0x12: u8,
        /// Whether each projectile is enrolled (`a7870`).
        ENROLL enroll @ 0x13: u8,
        /// The root's actor (the aim), then the projectile's index within
        /// the marker (the spawn).
        ACTOR actor @ 0x14: u32,
        PROJECTILE projectile @ 0x14: u32,
        /// The error's cosine scratch.
        COSINE cosine @ 0x14: f32,
        /// The weapon's owner (`101fb0`).
        OWNER owner @ 0x18: u32,
        /// The unit's slot times twelve (the aim), its header's offset.
        UNIT_SLOT_BYTES unit_slot_bytes @ 0x18: u32,
        /// A float scratch: a cross-product term (the error), the
        /// direction's `|y|` then the axis' length (the spawn).
        SCRATCH_FLOAT scratch_float @ 0x18: f32,
        /// The count the node table answers (`b8c00`).
        NODE_COUNT node_count @ 0x18: u32,
        /// The barrel's definition record ([`WeapBarrels`]).
        RECORD record @ 0x1c: u32,
        /// The marker's byte offset in the buffer (the aim and the error),
        /// then the projectiles of the marker (the spawn).
        MARKER_OFFSET marker_offset @ 0x20: u32,
        PROJECTILES projectiles @ 0x20: u32,
        /// The second angle's sine (the error).
        TURN_SINE turn_sine @ 0x20: f32,
        /// Whether the mode makes the projectile objects.
        MAKES_OBJECTS makes_objects @ 0x25: u8,
        /// Whether the root unit has a player.
        HAS_PLAYER has_player @ 0x26: u8,
        /// Whether the support velocity answered (`109e00`).
        SUPPORTED supported @ 0x27: u8,
        /// The projectile's direction.
        DIRECTION direction @ 0x28: [f32; 3],
        /// The barrel's state in the weapon's body.
        BARREL_STATE barrel_state @ 0x34: u32,
        /// The marker's index (sign-extended); the error angle's sine; the
        /// direction's `|x|`; the node table (the spawn).
        MARKER_INDEX marker_index @ 0x38: u32,
        ERROR_SINE error_sine @ 0x38: f32,
        ABS_X abs_x @ 0x38: f32,
        NODES nodes @ 0x38: u32,
        /// The weapon's holder unit, none when it is not in a hand.
        UNIT unit @ 0x3c: u32,
        /// The aim's target object and node (`-1`, `0xffff` for none).
        TARGET target @ 0x40: u32,
        TARGET_NODE target_node @ 0x44: u16,
        /// The projectile's point.
        POINT point @ 0x48: [f32; 3],
        /// The aim angle, which `1fddd0` writes; zero otherwise.
        AIM_ANGLE aim_angle @ 0x54: f32,
        /// The charge: the weapon's, or one in the hands for a definition
        /// with flag bit 27.
        CHARGE charge @ 0x58: f32,
        /// A random draw `fild` loads (the error); the direction's `|z|`;
        /// then the projectile object (the spawn).
        DRAW draw @ 0x5c: u32,
        ABS_Z abs_z @ 0x5c: f32,
        PROJECTILE_OBJECT projectile_object @ 0x5c: u32,
        /// The weapon's body.
        WEAPON_BODY weapon_body @ 0x60: u32,
        /// The aim, which `1fddd0` writes; zero otherwise.
        AIM aim @ 0x64: f32,
        /// The markers the lookup answered (at least one), a word.
        MARKER_COUNT marker_count @ 0x68: u32,
        /// The marker record's vector, then that vector turned (the error).
        TURNED turned @ 0x6c: [f32; 3],
        /// The mean of the markers' points.
        MEAN mean @ 0x78: [f32; 3],
        /// Whether the shot is aimed (no player record that says not, and
        /// the unit has no owner).
        AIMED aimed @ 0x84: u8,
        /// The marker loop's index.
        MARKER_LOOP marker_loop @ 0x88: u32,
        /// The unit's velocity along the direction, not below zero.
        SPEED speed @ 0x8c: f32,
        /// The shot's generator state, seeded with the weapon's handle.
        SEED seed @ 0x90: u32,
        /// The object and node the shot's notice names.
        NOTICE_OBJECT notice_object @ 0x94: u32,
        /// The shot record (`15cca0`); its low word goes to each projectile.
        SHOT_RECORD shot_record @ 0x98: u32,
        NOTICE_NODE notice_node @ 0x9c: u32,
        /// The projectile tag the barrel fires.
        PROJECTILE_TAG projectile_tag @ 0xa0: u32,
        /// The marker the seed picked for the aiming error.
        PICK pick @ 0xa4: u32,
        /// The block `b7930` reads the owner from: the owner's player, the
        /// owner, and the owner's team word.
        OWNER_PLAYER owner_player @ 0xa8: u32,
        PLACEMENT_OWNER placement_owner @ 0xac: u32,
        OWNER_TEAM owner_team @ 0xb0: u16,
        /// The unit's velocity, from [`call::VELOCITY_START`] until `c8290`
        /// writes it.
        VELOCITY velocity @ 0xb4: [f32; 3],
        /// Whether the weapon is the unit's current one (the player's aim).
        CURRENT_WEAPON current_weapon @ 0xc0: u8,
        /// The unit's definition flag bit 3, the origin's projection.
        PROJECT project @ 0xc4: u8,
        /// Cross-product terms of the error.
        CROSS_X cross_x @ 0xc8: f32,
        /// The weapon's definition.
        DEFINITION definition @ 0xcc: u32,
        CROSS_A cross_a @ 0xd0: f32,
        CROSS_B cross_b @ 0xd4: f32,
        /// The barrel index (sign-extended).
        BARREL barrel @ 0xd8: u32,
        /// The owner each projectile is placed for.
        SPAWN_OWNER spawn_owner @ 0xdc: u32,
        /// The first projectile's direction, kept for the rest (record bit 7).
        FIRST_DIRECTION first_direction @ 0xe0: [f32; 3],
        /// The support velocity (`109e00`).
        SUPPORT_VELOCITY support_velocity @ 0xec: [f32; 3],
        /// The point the shot's notice names (`142570`), zero until then.
        NOTICE_POINT notice_point @ 0xf8: [f32; 3],
        /// The segment clip's answer (`16a7c0`).
        CLIP_POINT clip_point @ 0x1c8: [f32; 3],
        /// The projectile object's world position (`b9dd0`).
        NODE_POSITION node_position @ 0x25c: [f32; 3],
        /// The unit's eye (`eye::eye`).
        EYE eye @ 0x268: [f32; 3],
        /// The node's matrix (`141590`).
        NODE_MATRIX node_matrix @ 0x274: [f32; 13],
    }
}

/// Where [`Placement`] sits in [`Frame`].
pub const PLACEMENT: u32 = 0x104;
/// Where [`hit::DamageRecord`] sits in [`Frame`].
pub const DAMAGE: u32 = 0x1d4;

guest_layout::layout! {
    /// The object placement `b7930` fills and `b7b40` creates the
    /// projectile from.
    pub struct Placement: 0x4c {
        /// Flag bits; bit 2 when the root unit has a player.
        FLAGS flags @ 0x18: u32,
        /// The projectile's position.
        POSITION position @ 0x1c: [f32; 3],
        /// Its forward direction, which the cone and the pattern turn.
        FORWARD forward @ 0x28: [f32; 3],
        /// An axis perpendicular to [`Placement::FORWARD`].
        UP up @ 0x34: [f32; 3],
        /// Its velocity.
        VELOCITY velocity @ 0x40: [f32; 3],
    }
}

guest_layout::layout! {
    /// A marker record the lookup `b8d30` writes in the buffer.
    pub struct MarkerRecord: 0x70 {
        /// The marker's node.
        NODE node @ 0x00: u16,
        /// The marker's direction.
        DIRECTION direction @ 0x3c: [f32; 3],
        /// A vector across the direction, which the error turns.
        ACROSS across @ 0x54: [f32; 3],
        /// The marker's point.
        POINT point @ 0x60: [f32; 3],
    }
}

/// The address of marker record `offset` bytes into the buffer in the
/// frame `s`.
pub fn marker(s: u32, offset: u32) -> u32 {
    s.wrapping_add(BUFFER).wrapping_add(offset)
}

/// A float vector's field as its words, for a copy without arithmetic.
pub const fn words(f: Off<[f32; 3]>) -> Off<[u32; 3]> {
    Off::new(f.offset)
}

/// The address of word `k` of a float array field at `base`.
pub fn word_at<const N: usize>(base: u32, f: Off<[f32; N]>, k: u32) -> u32 {
    f.at(base).wrapping_add(4 * k)
}

/// The guest functions the kernel calls, besides the weapon-fire kernels.
pub mod call {
    /// `(index: ecx, weapon: edx) -> eax`, the barrel's effect (`WEAPON_BARREL_EFFECT`).
    pub const BARREL_EFFECT: u32 = 0x0010_1b10;
    /// `(esi: placement; stack: definition, owner, source)`, initialises a placement (`CREATURE_PROBE_PLACEMENT_NEW`); `ret 0c`.
    pub const PLACEMENT_INIT: u32 = 0x000b_7930;
    /// `(; stack: placement) -> eax`, creates the object (`CREATURE_PROBE_OBJECT_NEW`); `ret 4`.
    pub const OBJECT_CREATE: u32 = 0x000b_7b40;
    /// `(; stack: object)`, enrols the object in the simulation (`SIM_ENROLL_OBJECT`); `ret 4`.
    pub const OBJECT_ENROLL: u32 = 0x000a_7870;
    /// `(eax: object; stack: count out) -> eax`, the object's node table; `ret 4`.
    pub const NODE_TABLE: u32 = 0x000b_8c00;
    /// `(eax: out; ecx: node)`, the node's matrix.
    pub const NODE_MATRIX: u32 = 0x0014_1590;
    /// `(eax: point, edx: out; stack: matrix)`, a point through a matrix; `ret 4`.
    pub const NODE_POINT: u32 = 0x0014_2570;
    /// `(eax: vector record)`, initialises the shot's location vectors.
    pub const LOCATION_INIT: u32 = 0x000b_a300;
    /// `(; stack: unit, record)`, `ret 8`.
    pub const DAMAGE_PREPARE: u32 = 0x000d_66d0;
    /// `(; stack: record, unit)`, `ret 8` (`DAMAGE_APPLY_REPORT`).
    pub const DAMAGE_APPLY: u32 = 0x000d_6c80;
    /// `(eax: weapon; stack: barrel, object, node, out)`, the shot's notice; `ret 10`.
    pub const SHOT_NOTICE: u32 = 0x000a_7d50;
    /// `(eax, ecx: vector; edi: random; stack: lo, hi)`, a direction turned into a cone; `ret 8`.
    pub const CONE: u32 = 0x0014_6320;
    /// `(eax: direction, ebx: origin; stack: player, aim, hand) -> al`, the player's shot aim (`SEAT_SHOT_AIM`); `ret 0c`.
    pub const SEAT_SHOT_AIM: u32 = 0x001a_4c00;
    /// The pointer to the image's random generator.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// `[468788]`: the pointer to the vector the mean position starts from.
    pub const MEAN_START: u32 = 0x0046_8788;
    /// `[4687a4]`: the pointer to the vector a projectile's velocity starts as.
    pub const VELOCITY_START: u32 = 0x0046_87a4;
    /// The actors' array's pointer: rows of `0x888` bytes at `[+44]`.
    pub const ACTORS: u32 = 0x004f_55f0;
    /// The object array's pointer.
    pub const OBJECTS: u32 = 0x004e_0300;
    /// The tag table's pointer.
    pub const TAGS: u32 = 0x004e_3b44;
    /// The word that marks "no surface".
    pub const NO_SURFACE: u32 = 0x0047_d8e0;
    /// A word the damage record copies (`[4686c4]`).
    pub const DAMAGE_WORD: u32 = 0x0046_86c4;
    /// `[45dc54]`, `[45dc50]`, `[43f17c]`, `[45dbb8]`: the error angle's scales and the negative fix.
    pub const ANGLE_SCALE: u32 = 0x0045_dc54;
    pub const RANDOM_SCALE: u32 = 0x0045_dc50;
    pub const TURN_SCALE: u32 = 0x0043_f17c;
    pub const NEGATIVE_FIX: u32 = 0x0045_dbb8;
}

/// The multiplier and increment of the image's linear generator, as
/// `imul eax, 19660Dh; add eax, 3C6EF35Fh`.
pub const LCG_MUL: u32 = 0x0019_660d;
pub const LCG_ADD: u32 = 0x3c6e_f35f;

/// The generator's step.
pub fn lcg(seed: u32) -> u32 {
    seed.wrapping_mul(LCG_MUL).wrapping_add(LCG_ADD)
}

/// The xmm registers (low lanes) that live across the regions.
#[derive(Clone, Copy, Debug, Default)]
pub struct R {
    pub x0: f32,
    pub x1: f32,
    pub x2: f32,
    pub x3: f32,
    pub x4: f32,
    pub x5: f32,
    pub x6: f32,
    pub x7: f32,
}

/// `ucomiss a, 0.0` then `test ah, 44h; jnp`: taken only for an ordered
/// equality, so this is true for a zero and false for anything else.
pub fn is_zero(v: f32) -> bool {
    v == 0.0
}

/// A word sign-extended to a dword.
pub fn sext16(v: u32) -> u32 {
    i32::from(v as u16 as i16) as u32
}

/// Barrel record flag bits ([`WeapBarrels::FLAGS`]) the kernel tests.
pub mod record_flag {
    /// The spread is the same for every projectile (the cone is skipped
    /// when the weapon's shot flags have bit 6).
    pub const FIXED_SPREAD: u32 = 1 << 5;
    /// No aim: the unit's origin and aim are skipped.
    pub const NO_AIM: u32 = 1 << 6;
    /// The first projectile's direction is kept for the rest.
    pub const SAME_DIRECTION: u32 = 1 << 7;
    /// Projectiles leave from the markers' mean point.
    pub const MEAN_POINT: u32 = 1 << 8;
    /// Every marker fires, and the point is clipped from the eye.
    pub const ALL_MARKERS: u32 = 1 << 3;
    /// One marker fires, the barrel state's pick.
    pub const ONE_MARKER: u32 = 1 << 12;
    /// The shot tracks a target: a player's shot takes the weapon's
    /// target, an actor's drops a target that is no longer valid.
    pub const TRACKS_TARGET: u32 = 1 << 13;
    /// A player's shot takes its shot assist target.
    pub const ASSIST_TARGET: u32 = 1 << 0;
}

/// The weapon definition's flag bit 27 ([`Weap::WEAPON_FLAGS`]): the charge
/// is one in the hands and zero otherwise.
const CHARGE_IN_HANDS: u32 = 1 << 27;
/// [`BarrelState::FLAGS`] bit 5: the aiming error goes to the one marker the
/// shot's seed picks.
const ERROR_TO_PICK: u8 = 0x20;

/// `104150`. `entry_esp` is the entry's `esp` (the return address's slot);
/// `weapon` and `barrel` are its stack arguments (`barrel` read as a word).
pub async fn barrel_fire<H: Callout>(h: &mut H, entry_esp: u32, weapon: u32, barrel_arg: u32) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let mut r = R::default();

    // `104150..1042bf`.
    let barrel = sext16(barrel_arg);
    let wb = h.body(Datum(weapon));
    let state = barrel_state(wb, barrel);
    let def = h.definition(h.read_u32(wb));
    let rec = h.field(def, Weap::BARRELS).wrapping_add(barrel.wrapping_mul(WeapBarrels::SIZE));
    h.set_field(s, Frame::BARREL_STATE, state);
    h.set_field(s, Frame::WEAPON_BODY, wb);
    h.set_field(s, Frame::BARREL, barrel);
    h.set_field(s, Frame::DEFINITION, def);
    h.set_field(s, Frame::RECORD, rec);
    h.set_field(s, Frame::UNIT, NONE);
    let weapon_part = kind_part(wb);
    if h.field(weapon_part, WeaponPart::FLAGS) as u8 & 1 != 0 {
        let unit = h.field(weapon_part, WeaponPart::HOLDER);
        h.set_field(s, Frame::UNIT, unit);
    }
    let owner = leaves::owner(h, Datum(weapon)).await;
    h.set_field(s, Frame::OWNER, owner);
    // `push esi` is in flight until `101690` returns: retail's offsets for
    // the next six stores are four above these.
    h.set_field(s, Frame::SEED, weapon);
    h.set_field(s, Frame::PICK, NONE);
    h.set_field(s, Frame::MAKES_OBJECTS, 1);
    h.set_field(s, Frame::ENROLL, 0);
    h.set_field(s, Frame::NOTIFY, 0);
    h.set_field(s, Frame::SHOT_RECORD, NONE);
    let in_hands = leaves::in_hands(h, Datum(weapon)).await;
    h.set_field(s, Frame::IN_HANDS, u8::from(in_hands));
    let unit = h.field(s, Frame::UNIT);
    let charge = leaves::charge(h, unit, weapon);
    h.set_field(s, Frame::CHARGE, charge);
    h.write_u32(word_at(s, Frame::NOTICE_POINT, 1), 0);
    h.set_field(s, Frame::NOTICE_OBJECT, NONE);
    h.set_field(s, Frame::NOTICE_NODE, NONE);
    h.put_f32(word_at(s, Frame::NOTICE_POINT, 0), 0.0);
    h.write_u32(word_at(s, Frame::NOTICE_POINT, 2), 0);
    if h.field(def, Weap::WEAPON_FLAGS) & CHARGE_IN_HANDS != 0 {
        let v = if in_hands { h.f32_at(IMAGE_ONE) } else { 0.0 };
        h.set_field(s, Frame::CHARGE, v);
    }
    // The campaign modes 4 and 5, by the record's prediction type.
    let mode = i32::from(h.mode() as i8);
    if (4..=5).contains(&mode) {
        let prediction = i32::from(h.field(rec, WeapBarrels::PREDICTION_TYPE));
        if prediction != 1 {
            h.set_field(s, Frame::NOTIFY, 1);
            if prediction != 2 {
                h.set_field(s, Frame::ENROLL, 1);
                h.set_field(s, Frame::MAKES_OBJECTS, u8::from(mode != 4));
            }
        }
    }

    // `1042bf..104457`.
    let effect = GuestCall::new(call::BARREL_EFFECT).ecx(barrel).edx(weapon);
    let name = h.call("barrel fire effect 101b10", effect).await.eax;
    let holder = h.call("barrel fire holder 101ec0", GuestCall::new(callee::HOLDER).eax(weapon)).await.eax;
    let buffer = s.wrapping_add(BUFFER);
    let lookup = GuestCall::new(eye::callee::MARKER).eax(holder).ecx(0).ebx(buffer).args([holder, name, MARKERS]);
    let mut markers = h.call("barrel fire markers b8d30", lookup).await.eax;
    h.set_field(s, Frame::MARKER_COUNT, markers);
    if markers as u16 == 0 {
        markers = 1;
        h.set_field(s, Frame::MARKER_COUNT, markers);
    }
    let flags = h.field(rec, WeapBarrels::FLAGS);
    if flags & record_flag::ALL_MARKERS == 0 {
        markers = 1;
        h.set_field(s, Frame::MARKER_COUNT, markers);
    }
    let count = i32::from(markers as u16 as i16);
    if flags & record_flag::MEAN_POINT != 0 {
        mean_position(h, s, count);
    }
    if h.field(state, BarrelState::FLAGS) & ERROR_TO_PICK != 0 {
        let seed = lcg(weapon);
        h.set_field(s, Frame::SEED, seed);
        // `cdq; idiv ecx`: the draw is sixteen bits, the count is a word.
        let pick = ((seed >> 16) as i32).wrapping_rem(count);
        h.set_field(s, Frame::PICK, pick as u32);
    }
    let projectile = h.field(rec, WeapBarrels::PROJECTILE);
    let owner = h.field(s, Frame::OWNER);
    if !projectile.is_none() && owner != NONE {
        let player = h.field(kind_part(h.body(Datum(owner))), UnitPart::PLAYER);
        if !player.is_none() {
            let d = h.definition(projectile.0);
            let x = u32::from(h.field(s, Frame::ENROLL));
            let y = u32::from(h.field(d, Proj::DAMAGE_REPORTING_TYPE));
            // `xor dl, al; and dl, 3f; xor al, dl; and eax, ffffff3f`.
            let byte = (x ^ ((y ^ x) & 0x3f)) & 0x3f;
            let record = shots::shot_record(h, player.0, byte as u8).await;
            h.set_field(s, Frame::SHOT_RECORD, record);
        }
    }

    // `104457`: the projectile loop, `jle` on the count word.
    h.set_field(s, Frame::MARKER_LOOP, 0);
    if count > 0 {
        loop {
            let i = h.field(s, Frame::MARKER_LOOP);
            one_marker(h, s, &mut r, weapon, barrel_arg, i).await;
            let i = h.field(s, Frame::MARKER_LOOP).wrapping_add(1);
            h.set_field(s, Frame::MARKER_LOOP, i);
            // `cmp cx, dx; jl`: the low words, signed.
            if (i as u16 as i16) >= (h.field(s, Frame::MARKER_COUNT) as u16 as i16) {
                break;
            }
        }
    }

    // `10556a`: the shot's notice.
    if h.field(s, Frame::NOTIFY) != 0 {
        // After the four pops: `esp = frame + 0x10`, then four pushes.
        let node = sext16(h.field(s, Frame::NOTICE_NODE));
        let object = h.field(s, Frame::NOTICE_OBJECT);
        let barrel = h.field(s, Frame::BARREL);
        let point = Frame::NOTICE_POINT.at(s);
        let c = GuestCall::new(call::SHOT_NOTICE).eax(weapon).args([barrel, object, node, point]);
        h.call("barrel fire notice a7d50", c).await;
    }
}

/// `1043bd..`: the mean of the markers' points, from the vector at
/// [`call::MEAN_START`], into [`Frame::MEAN`].
fn mean_position<H: Callout>(h: &mut H, s: u32, count: i32) {
    let start = h.read_u32(call::MEAN_START);
    let [x, y, z] = h.field::<[u32; 3]>(start, Off::new(0));
    h.set_field(s, words(Frame::MEAN), [x, y, z]);
    let (mut sx, mut sy, mut sz) = (f32::from_bits(x), f32::from_bits(y), f32::from_bits(z));
    if count > 0 {
        for i in 0..(count as u16 as u32) {
            let [px, py, pz] = h.field(marker(s, i.wrapping_mul(RECORD)), MarkerRecord::POINT);
            sx += px;
            sy += py;
            sz += pz;
        }
    }
    let inv = h.f32_at(IMAGE_ONE) / (count as f32);
    h.set_field(s, Frame::MEAN, [sx * inv, sy * inv, sz * inv]);
}

/// One marker of the loop body, `104480..10554e`.
async fn one_marker<H: Callout>(h: &mut H, s: u32, r: &mut R, weapon: u32, barrel_arg: u32, i: u32) -> bool {
    if !aim::locate(h, s, r, weapon, barrel_arg, i).await {
        return false;
    }
    let state = h.field(s, Frame::BARREL_STATE);
    // `10494d`: the aiming error, for the one marker the seed picked.
    if h.field(state, BarrelState::FLAGS) & ERROR_TO_PICK != 0
        && h.field(s, Frame::MARKER_INDEX) == h.field(s, Frame::PICK)
    {
        error::run(h, s, r);
    }
    spawn::run(h, s, r, weapon, barrel_arg).await;
    hit::run(h, s, weapon).await;
    true
}
