//! The tail of the top group (lane 7): `1ca130` to `1cabc0`. The unit-side notices the game's objects raise
//! (a value change, an impact noise), the thin forwarders of the notice table, and the two scratch buffers
//! the path search borrows (`1caae0`, `1cab80`).
//!
//! The retail limits these functions repeat (the noise ring's 32 entries and its time windows, the scratch
//! pool's two buffers and their size) are fields of [`NoiseRules`] and [`ScratchLimits`], whose `RETAIL`
//! value is what the guest has (docs/engine/sim-rewrite.md, section 1).

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::foreign;
use crate::gap;
use crate::x;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1ca130, "top_tail::ai_handle_unit_effect"),
    (0x1ca260, "top_tail::ai_handle_weapon_trade"),
    (0x1ca290, "top_tail::ai_handle_effect_creation"),
    (0x1ca690, "top_tail::ai_handle_spatial_effect"),
    (0x1ca9f0, "top_tail::ai_handle_projectile_impact"),
    (0x1caa10, "top_tail::ai_get_root_vehicle"),
    (0x1caa40, "top_tail::ai_get_center_of_mass"),
    (0x1caae0, "top_tail::ai_scratch_allocate"),
    (0x1cab80, "top_tail::ai_scratch_free"),
    (0x1cabc0, "top_tail::f1cabc0"),
];

/// Functions of this module called from outside the AI (the hooks come in a later lane).
pub const ENTRIES: &[Entry] = &[];

/// `1ca130` (`edi` an object, `edx` a value, `ebx` a weight): an object's notice value changes. With the AI on and
/// a weight above zero, a value above the object's last (`+0x13a`), or a last older than a second (`+0x144`),
/// is stored with the tick; the object, or for a vehicle (type 1) each of its children that is a biped (type 0),
/// then tells its actor (`1fbac0`, mode 3, flag 1) with the six-word block (value in the low word, weight in the
/// high, the rest zero).
pub async fn ai_handle_unit_effect(cx: &mut AiCx<'_>, object: u32, value: i32, weight: i32) {
    if cx.ai.globals.enabled() == 0 || object == NONE || weight <= 0 {
        return;
    }
    let last = i32::from(cx.obj(object).field(foreign::OBJECT_NOTICE_13A));
    let now = cx.tick.tick as i32;
    if value <= last {
        // `cvtsi2ss` then `fistp`: an integer rate comes back as itself.
        let rate = i32::from(cx.tick.rate_hz as i16);
        let since = cx.obj(object).field(foreign::OBJECT_NOTICE_TICK_144);
        if now <= since.wrapping_add(rate) {
            return;
        }
    }
    {
        let o = cx.obj_mut(object);
        o.set_field(foreign::OBJECT_NOTICE_TICK_144, now);
        o.set_field(foreign::OBJECT_NOTICE_13A, value as i16);
    }
    let block = [u32::from(value as u16) | (u32::from(weight as u16) << 16), 0, 0, 0, 0, 0];
    match cx.obj(object).field(foreign::OBJECT_AA) {
        0 => {
            let owner = cx.obj(object).field(foreign::BODY_12C_WORD);
            x::ai::handle_sound(cx, Handle::from_raw(owner), Handle::from_raw(object), 3, 1, block).await;
        }
        1 => {
            let mut child = cx.obj(object).field(foreign::OBJECT_FIRST_CHILD);
            while child != NONE {
                let (kind, owner) = {
                    let c = cx.obj(child);
                    (c.field(foreign::OBJECT_AA), c.field(foreign::BODY_12C_WORD))
                };
                if kind == 0 {
                    x::ai::handle_sound(cx, Handle::from_raw(owner), Handle::from_raw(child), 3, 1, block).await;
                }
                // The call can change the list: the handle is resolved again (rule 7).
                child = cx.obj(child).field(foreign::OBJECT_NEXT_SIBLING);
            }
        }
        _ => {}
    }
}

/// `1ca260` (`edx` a word, stack 0 to 2 three words, `ret 0xc`): with the AI on, the unit-side notice `1e18f0`
/// with `ecx` the first stack word, `edx` the second, and the register word and the third as its stack words.
pub async fn ai_handle_weapon_trade(cx: &mut AiCx<'_>, edx: u32, first: u32, second: u32, third: u32) {
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    x::ai::actor_handle_weapon_trade(cx, first, second, [edx, third]).await;
}

/// `1ca290` (`esi` a character tag, stack 0 to 5 six words, `ret 0x18`): with the AI on and the character's first
/// general flag (`1e4990`) set, the swarm table's `290250` with the character and the six words.
pub async fn ai_handle_effect_creation(cx: &mut AiCx<'_>, character: u32, words: [u32; 6]) {
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    // `test byte [eax], 1` on a null `1e4990` reads the low page, which is zero: `character_definition_general_properties_get` answers 0.
    if crate::actors::character_definition_general_properties_get(cx, character) & 1 == 0 {
        return;
    }
    let mut stack = [0u32; 7];
    stack[0] = character;
    stack[1..].copy_from_slice(&words);
    x::ai::swarm_spawner_new(cx, stack).await;
}

/// The rules of the noise ring `1ca690` keeps in the AI globals (`+0x3c`, `+0x3e` and 32 entries of `0x18`
/// bytes from `+0x40`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseRules {
    /// The entries of the ring; at most [`NOISE_RING_ENTRIES`], the room the globals record holds.
    pub capacity: i16,
    /// An entry last heard longer ago than this many seconds is told of again.
    pub recent_seconds: f32,
    /// An entry last heard longer ago than this many seconds is forgotten.
    pub hold_seconds: f32,
    /// A noise of the same kind within this squared distance of an entry is that entry's.
    pub near_squared: f32,
}

impl NoiseRules {
    /// What the guest has: 32 entries, one second, three seconds on top of that, one unit squared.
    pub const RETAIL: NoiseRules = NoiseRules { capacity: 32, recent_seconds: 1.0, hold_seconds: 3.0, near_squared: 1.0 };
}

/// The entries the AI globals record has room for in its noise ring.
pub const NOISE_RING_ENTRIES: usize = 32;
/// Bytes of one noise entry: kind `+0` (word), weight `+2` (word), count `+4` (word), position `+8`, tick `+0x14`.
const NOISE_ENTRY: usize = 0x18;

fn entry_at(ring: &[u8; 0x300], slot: i16) -> [u8; NOISE_ENTRY] {
    let at = usize::try_from(slot).expect("sim-ai: a noise ring slot is not negative") * NOISE_ENTRY;
    ring[at..at + NOISE_ENTRY].try_into().expect("an entry's bytes")
}

fn put_entry(ring: &mut [u8; 0x300], slot: i16, e: &[u8; NOISE_ENTRY]) {
    let at = usize::try_from(slot).expect("sim-ai: a noise ring slot is not negative") * NOISE_ENTRY;
    ring[at..at + NOISE_ENTRY].copy_from_slice(e);
}

fn word_i16(e: &[u8; NOISE_ENTRY], at: usize) -> i16 {
    i16::from_le_bytes([e[at], e[at + 1]])
}

fn word_f32(e: &[u8; NOISE_ENTRY], at: usize) -> f32 {
    f32::from_le_bytes([e[at], e[at + 1], e[at + 2], e[at + 3]])
}

fn put_f32(e: &mut [u8; NOISE_ENTRY], at: usize, v: f32) {
    e[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// `1ca690` (stdcall: an object, a pointer to a position, a kind word, a weight word; `ret 0x14`): an object made a
/// noise at `position`. See [`f1ca690_with`]; the rules are retail's.
pub async fn ai_handle_spatial_effect(cx: &mut AiCx<'_>, object: u32, position: [f32; 3], kind: i16, weight: i16) {
    f1ca690_with(cx, &NoiseRules::RETAIL, object, position, kind, weight).await;
}

/// `1ca690` under `rules`. With the AI on and a weight above zero, the ring is walked from its head to its tail:
/// entries last heard more than `hold_seconds` past `recent_seconds` ago are forgotten (the head moves on, or
/// the slot is noted free), and the first live entry of the same kind within `near_squared` of the position is
/// the noise's. That entry counts one more; heard longer than `recent_seconds` ago it takes the position as it
/// is, otherwise the position is averaged in by `1 / count`; it is to be told of when it was last heard longer than
/// `recent_seconds` ago. With no such entry a new one is made in the free slot, or at the tail (the head moves
/// on when the tail meets it), and is to be told of. A noise to be told of goes to `1fbac0` (no actor, mode 3,
/// flag 1) with the entry's own six words.
pub async fn f1ca690_with(cx: &mut AiCx<'_>, rules: &NoiseRules, object: u32, position: [f32; 3], kind: i16, weight: i16) {
    assert!(
        rules.capacity > 0 && rules.capacity as usize <= NOISE_RING_ENTRIES,
        "sim-ai: the noise ring holds at most {NOISE_RING_ENTRIES} entries"
    );
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    let now = cx.tick.tick as i32;
    if weight <= 0 {
        return;
    }
    let recent = x::game::game_seconds_to_ticks_round(cx, rules.recent_seconds);
    let told_after = now.wrapping_sub(recent);
    let again_after = now.wrapping_sub(x::game::game_seconds_to_ticks_round(cx, rules.recent_seconds));
    let forget_before = again_after.wrapping_sub(x::game::game_seconds_to_ticks_round(cx, rules.hold_seconds));
    let next = |slot: i16| (slot + 1) % rules.capacity;

    let mut ring = cx.ai.globals.noise_ring();
    let mut head = cx.ai.globals.noise_head();
    let tail = cx.ai.globals.noise_tail();
    let mut found: Option<i16> = None;
    let mut tell = true;
    let mut free: i16 = -1;
    let mut slot = head;
    while slot != tail {
        let mut e = entry_at(&ring, slot);
        let mut near = false;
        if kind == word_i16(&e, 0) {
            // `24550`: the squared distance, z then x then y.
            let (dz, dx, dy) = (position[2] - word_f32(&e, 0x10), position[0] - word_f32(&e, 8), position[1] - word_f32(&e, 0xc));
            near = rules.near_squared > dz * dz + dx * dx + dy * dy;
        }
        let heard = i32::from_le_bytes([e[0x14], e[0x15], e[0x16], e[0x17]]);
        if heard <= forget_before {
            e[0..2].copy_from_slice(&(-1i16).to_le_bytes());
            put_entry(&mut ring, slot, &e);
            if slot == head {
                head = next(slot);
            } else {
                free = slot;
            }
        } else if near {
            let count = word_i16(&e, 4).wrapping_add(1);
            e[4..6].copy_from_slice(&count.to_le_bytes());
            tell = heard < told_after;
            if heard < again_after {
                for i in 0..3 {
                    put_f32(&mut e, 8 + 4 * i, position[i]);
                }
            } else {
                let inverse = 1.0f32 / f32::from(count);
                let keep = 1.0f32 - inverse;
                for i in 0..3 {
                    let old = word_f32(&e, 8 + 4 * i);
                    put_f32(&mut e, 8 + 4 * i, keep * old + inverse * position[i]);
                }
            }
            put_entry(&mut ring, slot, &e);
            found = Some(slot);
            break;
        }
        slot = next(slot);
    }
    let mut tail = tail;
    let slot = match found {
        Some(s) => s,
        None => {
            let s = if free == -1 {
                let s = tail;
                tail = next(tail);
                if tail == head {
                    head = next(head);
                }
                s
            } else {
                free
            };
            let mut e = entry_at(&ring, s);
            e[0..2].copy_from_slice(&kind.to_le_bytes());
            e[2..4].copy_from_slice(&weight.to_le_bytes());
            e[4..6].copy_from_slice(&1i16.to_le_bytes());
            for i in 0..3 {
                put_f32(&mut e, 8 + 4 * i, position[i]);
            }
            e[0x14..0x18].copy_from_slice(&now.to_le_bytes());
            put_entry(&mut ring, s, &e);
            s
        }
    };
    cx.ai.globals.set_noise_ring(ring);
    cx.ai.globals.set_noise_head(head);
    cx.ai.globals.set_noise_tail(tail);
    if tell {
        let e = entry_at(&ring, slot);
        let words: [u32; 6] = std::array::from_fn(|i| u32::from_le_bytes([e[4 * i], e[4 * i + 1], e[4 * i + 2], e[4 * i + 3]]));
        x::ai::handle_sound(cx, Handle::from_raw(NONE), Handle::from_raw(object), 3, 1, words).await;
    }
}

/// `1ca9f0` (stdcall: two words; `ret 8`): with the AI on, `200240` with the first in `eax` and the second on the
/// stack.
pub async fn ai_handle_projectile_impact(cx: &mut AiCx<'_>, first: u32, second: u32) {
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    x::ai::actor_handle_projectile_impact(cx, first, second).await;
}

/// `1caa10` (`esi` an object): the vehicle the object rides as a whole: its root ([`crate::l2::object_get_root_object`])
/// when that is a vehicle (type 1), else the object itself.
pub fn ai_get_root_vehicle(cx: &AiCx, object: u32) -> u32 {
    let root = crate::l2::object_get_root_object(cx, object);
    if cx.obj(root).kind == 1 { root } else { object }
}

/// `1caa40` (`eax` an object, `esi` a pointer to three floats, written): where the object is noticed: for a type 0,
/// 1 or 12 object its marker's position (`b8d30`), else, when it has no parent and a word at `+0xb4`, its position
/// in its frame (`b9ef0`), otherwise its own `+0x30`.
pub async fn ai_get_center_of_mass(cx: &mut AiCx<'_>, object: u32) -> [f32; 3] {
    let (kind, parent, b4) = {
        let o = cx.obj(object);
        (o.field(foreign::OBJECT_AA), o.field(foreign::OBJECT_14), o.field(foreign::OBJECT_B4))
    };
    let mask = 1u32 << (kind & 31);
    if mask & 3 != 0 || mask & 0x1000 != 0 {
        let (result, _) = x::obj::internal_object_get_markers_by_string_id(cx, object, 0x0400_00bd).await;
        return [f32::from_bits(result[24]), f32::from_bits(result[25]), f32::from_bits(result[26])];
    }
    if parent == NONE && b4 != NONE {
        return x::obj::object_get_center_of_mass(cx, object).await;
    }
    cx.obj(object).field(foreign::OBJECT_POSITION_30)
}

/// The buffers the path search borrows (`[0x4f55b4]`, two entries of a used byte, a base and a size).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScratchLimits {
    /// How many buffers the pool holds.
    pub buffers: usize,
    /// The bytes of each.
    pub bytes: u32,
}

impl ScratchLimits {
    /// What the guest has: two of `0x22974` bytes.
    pub const RETAIL: ScratchLimits = ScratchLimits { buffers: 2, bytes: 0x22974 };
}

/// One buffer of the scratch pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScratchBuffer {
    pub used: bool,
    pub base: u32,
    pub size: u32,
}

/// The scratch pool's state: whether it has been laid out (`[0x51e9b4]`), whether the guest's debug heap is in
/// use (`[0x51e9b0]`) and the buffers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScratchPool {
    pub ready: bool,
    pub debug: bool,
    pub buffers: Vec<ScratchBuffer>,
}

/// `1caae0` (no arguments): a scratch buffer's base, zero when both are in use. The first call lays the pool out
/// from the guest's arena (`[0x510c44]`).
pub async fn ai_scratch_allocate(cx: &mut AiCx<'_>) -> u32 {
    f1caae0_with(cx, &ScratchLimits::RETAIL).await
}

/// `1caae0` under `limits`.
pub async fn f1caae0_with(cx: &mut AiCx<'_>, limits: &ScratchLimits) -> u32 {
    if !cx.ai.scratch.ready {
        let debug = cx.mem_u32(0x0047_989c) != 0;
        cx.ai.scratch.debug = debug;
        if debug {
            // `146de0`: the debug heap object is released through its vtable.
            gap!((), "the debug heap's release", 0x146de0);
        }
        let arena = cx.mem_u32(0x0051_0c44);
        cx.mem_write(0x0051_0c48, &[1]);
        cx.ai.scratch.buffers = (0..limits.buffers as u32)
            .map(|i| ScratchBuffer { used: false, base: arena.wrapping_add(i * limits.bytes), size: limits.bytes })
            .collect();
        cx.ai.scratch.ready = true;
    }
    match cx.ai.scratch.buffers.iter_mut().find(|b| !b.used) {
        Some(b) => {
            b.used = true;
            b.base
        }
        None => 0,
    }
}

/// `1cab80` (`edx` a buffer's base): the buffer is free again. When none is in use the pool is torn down.
pub async fn ai_scratch_free(cx: &mut AiCx<'_>, base: u32) {
    let mut in_use = 0;
    for b in &mut cx.ai.scratch.buffers {
        if b.used {
            if b.base == base {
                b.used = false;
            } else {
                in_use += 1;
            }
        }
    }
    if in_use == 0 {
        let debug = cx.ai.scratch.debug;
        cx.ai.scratch.ready = false;
        cx.mem_write(0x0051_0c48, &[0]);
        if debug {
            // `146b80`: the debug heap is made again over the arena.
            gap!((), "the debug heap's making", 0x146b80);
        }
    }
}

/// `1cabc0` (stack 0 a pointer to three words, written, stack 1 and 2 two words; `ret 0xc`): the debug label of an
/// object name, formatted into the guest's text ring (`[0x4e6080]`, `0x800` bytes at a time) and returned as the
/// ring's address and two string ids. It feeds the debug text only; the AI reads none of it.
pub fn f1cabc0(_cx: &mut AiCx, _first: u32, _second: u32) -> [u32; 3] {
    gap!([0; 3], "the debug label text ring", 0x1cabc0)
}
