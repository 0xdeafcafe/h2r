//! The barrel fire `104150` as a typed kernel, by region
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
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

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::{NONE, addr, eye, leaves, shots};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE};

pub mod aim;
pub mod error;
pub mod hit;
pub mod spawn;

/// Bytes below the entry `esp` the frame takes: the `0x1e98` probe and four
/// pushes.
pub const FRAME: u32 = 0x1e98 + 0x10;
/// The marker buffer's capacity, the third argument of `b8d30`.
pub const MARKERS: u32 = 0x40;
/// A marker record's size, and the offsets of its fields the shot reads: the
/// point `+60`, the direction `+3c`, a vector `+54`.
pub const RECORD: u32 = 0x70;
/// Where the marker buffer starts in the frame.
pub const BUFFER: u32 = 0x2a8;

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
    /// `(eax: direction, ebx: origin; stack: player, aim, hand) -> al`, the seat's shot aim (`SEAT_SHOT_AIM`); `ret 0c`.
    pub const SEAT_SHOT_AIM: u32 = 0x001a_4c00;
    /// The pointer to the image's random generator.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// `[468788]`: the pointer to the vector the mean position starts from.
    pub const MEAN_START: u32 = 0x0046_8788;
    /// `[4687a4]`: the pointer to the vector a projectile's velocity starts as.
    pub const VELOCITY_START: u32 = 0x0046_87a4;
    /// The players' array's pointer.
    pub const PLAYERS: u32 = 0x004f_55f0;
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
    /// `[45dbd8]` zero and `[45dbdc]` the smallest length that counts.
    pub const ZERO: u32 = 0x0045_dbd8;
    pub const SMALL: u32 = 0x0045_dbdc;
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

/// `104150`. `entry_esp` is the entry's `esp` (the return address's slot);
/// `weapon` and `barrel` are its stack arguments (`barrel` read as a word).
pub async fn barrel_fire<H: Callout>(h: &mut H, entry_esp: u32, weapon: u32, barrel_arg: u32) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let at = |n: u32| s.wrapping_add(n);
    let mut r = R::default();

    // `104150..1042bf`.
    let barrel = sext16(barrel_arg);
    let wb = h.body(Datum(weapon));
    let blk = wb.wrapping_add(0x1a4).wrapping_add(barrel.wrapping_mul(0x34));
    let def = h.definition(h.read_u32(wb));
    let rec = h.read_u32(def.wrapping_add(0x2d4)).wrapping_add(barrel.wrapping_mul(0xec));
    h.write_u32(at(0x34), blk);
    h.write_u32(at(0x60), wb);
    h.write_u32(at(0xd8), barrel);
    h.write_u32(at(0xcc), def);
    h.write_u32(at(0x1c), rec);
    h.write_u32(at(0x3c), NONE);
    if h.read_u8(wb.wrapping_add(0x12c)) & 1 != 0 {
        let unit = h.read_u32(wb.wrapping_add(0x154));
        h.write_u32(at(0x3c), unit);
    }
    let owner = leaves::owner(h, Datum(weapon)).await;
    h.write_u32(at(0x18), owner);
    // `push esi` is in flight until `101690` returns: the next five stores
    // are `esp + 0x90`, `+0xa4`, `+0x25`, `+0x13`, `+0x11` and `+0x98`.
    h.write_u32(at(0x90), weapon);
    h.write_u32(at(0xa4), NONE);
    h.write_u8(at(0x25), 1);
    h.write_u8(at(0x13), 0);
    h.write_u8(at(0x11), 0);
    h.write_u32(at(0x98), NONE);
    let in_hands = leaves::in_hands(h, Datum(weapon)).await;
    h.write_u8(at(0x12), u8::from(in_hands));
    let unit = h.read_u32(at(0x3c));
    let charge = leaves::charge(h, unit, weapon);
    h.put_f32(at(0x58), charge);
    h.write_u32(at(0xfc), 0);
    h.write_u32(at(0x94), NONE);
    h.write_u32(at(0x9c), NONE);
    h.put_f32(at(0xf8), 0.0);
    h.write_u32(at(0x100), 0);
    // The definition's flag `+12c` bit 27: the charge is one in the hands, else zero.
    if (h.read_u32(def.wrapping_add(0x12c)) >> 27) & 1 != 0 {
        let v = if in_hands { h.f32_at(ONE) } else { 0.0 };
        h.put_f32(at(0x58), v);
    }
    // The campaign modes 4 and 5, by the record's word `+34`.
    let mode = i32::from(h.mode() as i8);
    if (4..=5).contains(&mode) {
        let count = i32::from(h.read_u16(rec.wrapping_add(0x34)) as i16);
        if count != 1 {
            h.write_u8(at(0x11), 1);
            if count != 2 {
                h.write_u8(at(0x13), 1);
                h.write_u8(at(0x25), u8::from(mode != 4));
            }
        }
    }

    // `1042bf..104457`.
    let name = h.call("barrel fire effect 101b10", GuestCall::new(call::BARREL_EFFECT).ecx(barrel).edx(weapon)).await.eax;
    let holder = h.call("barrel fire holder 101ec0", GuestCall::new(addr::HOLDER).eax(weapon)).await.eax;
    let lookup = GuestCall::new(eye::MARKER).eax(holder).ecx(0).ebx(at(BUFFER)).args([holder, name, MARKERS]);
    let mut ebp = h.call("barrel fire markers b8d30", lookup).await.eax;
    h.write_u32(at(0x68), ebp);
    if ebp as u16 == 0 {
        ebp = 1;
        h.write_u32(at(0x68), ebp);
    }
    let flags = h.read_u32(rec);
    if (flags >> 3) & 1 == 0 {
        ebp = 1;
        h.write_u32(at(0x68), ebp);
    }
    let count = i32::from(ebp as u16 as i16);
    if (flags >> 8) & 1 != 0 {
        mean_position(h, s, count);
    }
    if h.read_u8(blk.wrapping_add(4)) & 0x20 != 0 {
        let seed = lcg(weapon);
        h.write_u32(at(0x90), seed);
        // `cdq; idiv ecx`: the draw is sixteen bits, the count is a word.
        let pick = ((seed >> 16) as i32).wrapping_rem(count);
        h.write_u32(at(0xa4), pick as u32);
    }
    let effect = h.read_u32(rec.wrapping_add(0x90));
    let owner = h.read_u32(at(0x18));
    if effect != NONE && owner != NONE {
        let object = h.read_u32(h.body(Datum(owner)).wrapping_add(0x13c));
        if object != NONE {
            let d = h.definition(effect);
            let x = u32::from(h.read_u8(at(0x13)));
            let y = u32::from(h.read_u8(d.wrapping_add(0x128)));
            // `xor dl, al; and dl, 3f; xor al, dl; and eax, ffffff3f`.
            let byte = (x ^ ((y ^ x) & 0x3f)) & 0x3f;
            let record = shots::shot_record(h, object, byte as u8).await;
            h.write_u32(at(0x98), record);
        }
    }

    // `104457`: the projectile loop, `jle` on the count word.
    h.write_u32(at(0x88), 0);
    if count > 0 {
        loop {
            let i = h.read_u32(at(0x88));
            one_projectile(h, s, &mut r, weapon, barrel_arg, i).await;
            let i = h.read_u32(at(0x88)).wrapping_add(1);
            h.write_u32(at(0x88), i);
            // `cmp cx, dx; jl`: the low words, signed.
            if (i as u16 as i16) >= (h.read_u32(at(0x68)) as u16 as i16) {
                break;
            }
        }
    }

    // `10556a`: the shot's notice, when the flag byte `+11` is set.
    if h.read_u8(at(0x11)) != 0 {
        // After the four pops: `esp = frame + 0x10`, then four pushes.
        let node = sext16(h.read_u32(at(0x9c)));
        let object = h.read_u32(at(0x94));
        let barrel = h.read_u32(at(0xd8));
        let c = GuestCall::new(call::SHOT_NOTICE).eax(weapon).args([barrel, object, node, at(0xf8)]);
        h.call("barrel fire notice a7d50", c).await;
    }
}

/// `1043bd..`: the mean of the markers' points, from the vector at
/// `[468788]`, into `+78`, `+7c` and `+80`.
fn mean_position<H: Callout>(h: &mut H, s: u32, count: i32) {
    let at = |n: u32| s.wrapping_add(n);
    let start = h.read_u32(call::MEAN_START);
    let (mut x, mut y, mut z) = (h.read_u32(start), h.read_u32(start.wrapping_add(4)), h.read_u32(start.wrapping_add(8)));
    h.write_u32(at(0x78), x);
    h.write_u32(at(0x7c), y);
    h.write_u32(at(0x80), z);
    let (mut sx, mut sy, mut sz) = (f32::from_bits(x), f32::from_bits(y), f32::from_bits(z));
    if count > 0 {
        for i in 0..(count as u16 as u32) {
            let p = at(0x308).wrapping_add(i.wrapping_mul(RECORD));
            sx = h.f32_at(p) + sx;
            sy = h.f32_at(p.wrapping_add(4)) + sy;
            sz = h.f32_at(p.wrapping_add(8)) + sz;
        }
    }
    let inv = h.f32_at(ONE) / (count as f32);
    x = (sx * inv).to_bits();
    y = (sy * inv).to_bits();
    z = (sz * inv).to_bits();
    h.write_u32(at(0x78), x);
    h.write_u32(at(0x7c), y);
    h.write_u32(at(0x80), z);
}

/// One projectile of the loop body, `104480..10554e`.
async fn one_projectile<H: Callout>(h: &mut H, s: u32, r: &mut R, weapon: u32, barrel_arg: u32, i: u32) -> bool {
    let at = |n: u32| s.wrapping_add(n);
    if !aim::locate(h, s, r, weapon, barrel_arg, i).await {
        return false;
    }
    let blk = h.read_u32(at(0x34));
    // `10494d`: the aiming error, for the one projectile the seed picked.
    if h.read_u8(blk.wrapping_add(4)) & 0x20 != 0 && h.read_u32(at(0x38)) == h.read_u32(at(0xa4)) {
        error::run(h, s, r);
    }
    spawn::run(h, s, r, weapon, barrel_arg).await;
    hit::run(h, s, weapon).await;
    true
}
