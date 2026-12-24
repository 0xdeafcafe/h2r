//! Props, third (lane 21): `261280` to `2628f0`. The position queries an actor makes of the scenario's firing
//! sets: the query record (`0x758` bytes the caller owns), the candidate entries (`0x78` bytes a list holds), the
//! walk over a squad's blocks that fills the list (`261ec0`, `262180`), the actor's held position and the sight
//! cache that says who holds a position (`2628f0`).
//!
//! The query, the entries and the scenario are guest memory: a port reads and writes them through `AiCx::mem_*` at
//! the guest address it was given, as retail does, and a callee that takes a pointer into them (`1e3b00`,
//! `29db90`) finds the bytes current. A count the retail caller passes by pointer to a local is a [`Count`]: the
//! guest word when the caller is outside this module, a Rust local when it is inside.
//!
//! The sight cache (`[0x557c6c]`) is the cache group's hash table, keyed by a position and holding one actor
//! handle (`1dfb40` builds it with four-byte data); its calls are `x::cache`.

use sim_world::Handle;

use crate::actor_helpers::{actor_estimate_position, character_definition_vitality_properties_get, character_definition_movement_properties_get, actor_attacking_target};
use crate::actors::{character_weapon_properties_get, held_weapon_of_actor};
use crate::cx::AiCx;
use crate::entry::Port;
use crate::fp;
use crate::l2::{self, NONE, rd8, rd16, rd32, rdf, wr_vec, wr8, wr16, wr32, wrf};
use crate::order_areas;
use crate::perception::{f25d690, f25d740};
use crate::top_tail::{ai_scratch_allocate, ai_scratch_free};
use crate::x;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x261280, "props::third::actor_active_select_firing_position"),
    (0x2613d0, "props::third::actor_firing_position_force_evaluation"),
    (0x261510, "props::third::actor_set_up_evaluation_context"),
    (0x261d20, "props::third::actor_get_available_firing_positions"),
    (0x261ec0, "props::third::squad_get_available_firing_positions"),
    (0x262180, "props::third::area_get_available_firing_positions"),
    (0x2623a0, "props::third::consider_firing_position"),
    (0x2624d0, "props::third::new_firing_position"),
    (0x262590, "props::third::firing_position_valid"),
    (0x262640, "props::third::area_valid_firing_positions"),
    (0x2626b0, "props::third::actor_change_firing_position"),
    (0x262800, "props::third::actor_discard_firing_position"),
    (0x262890, "props::third::actor_firing_position_discarded"),
    (0x2628f0, "props::third::actor_set_current_firing_position"),
];

/// Functions of this module called from outside the AI: none until the hooks lane marks them.
pub const ENTRIES: &[crate::entry::Entry] = &[];

/// `[0x4e0350]`: the scenario.
const SCENARIO: u32 = 0x004e_0350;
/// `[0x4e0348]`: the structure bsp.
const BSP: u32 = 0x004e_0348;
/// `[0x4e033c]`: the bsp's node table.
const NODES: u32 = 0x004e_033c;
/// `[0x557c6c]`: the sight cache.
const SIGHT_CACHE: u32 = 0x0055_7c6c;
/// Bytes of one candidate entry.
pub const ENTRY_BYTES: usize = 0x78;

// ---------------------------------------------------------------------------------------------
// Guest memory
// ---------------------------------------------------------------------------------------------

fn g8(cx: &mut AiCx, at: u32) -> u8 {
    let mut b = [0u8; 1];
    cx.mem_read(at, &mut b);
    b[0]
}

fn g16(cx: &mut AiCx, at: u32) -> u16 {
    let mut b = [0u8; 2];
    cx.mem_read(at, &mut b);
    u16::from_le_bytes(b)
}

fn g32(cx: &mut AiCx, at: u32) -> u32 {
    cx.mem_u32(at)
}

fn gf(cx: &mut AiCx, at: u32) -> f32 {
    f32::from_bits(cx.mem_u32(at))
}

fn gvec(cx: &mut AiCx, at: u32) -> [f32; 3] {
    [gf(cx, at), gf(cx, at.wrapping_add(4)), gf(cx, at.wrapping_add(8))]
}

fn gbytes(cx: &mut AiCx, at: u32, n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    cx.mem_read(at, &mut b);
    b
}

fn s8(cx: &mut AiCx, at: u32, v: u8) {
    cx.mem_write(at, &[v]);
}

fn s16(cx: &mut AiCx, at: u32, v: u16) {
    cx.mem_write(at, &v.to_le_bytes());
}

fn s32(cx: &mut AiCx, at: u32, v: u32) {
    cx.set_mem_u32(at, v);
}

fn sf(cx: &mut AiCx, at: u32, v: f32) {
    cx.set_mem_u32(at, v.to_bits());
}

fn svec(cx: &mut AiCx, at: u32, v: [f32; 3]) {
    for (i, f) in v.iter().enumerate() {
        sf(cx, at.wrapping_add(4 * i as u32), *f);
    }
}

/// `n` bytes from `src` to `dst`, both guest addresses.
fn gcopy(cx: &mut AiCx, dst: u32, src: u32, n: usize) {
    let b = gbytes(cx, src, n);
    cx.mem_write(dst, &b);
}

// ---------------------------------------------------------------------------------------------
// The actor's bytes
// ---------------------------------------------------------------------------------------------

fn a8(cx: &AiCx, actor: Handle, at: usize) -> u8 {
    rd8(&cx.actor(actor).bytes, at)
}

fn a16(cx: &AiCx, actor: Handle, at: usize) -> u16 {
    rd16(&cx.actor(actor).bytes, at)
}

fn a32(cx: &AiCx, actor: Handle, at: usize) -> u32 {
    rd32(&cx.actor(actor).bytes, at)
}

fn avec(cx: &AiCx, actor: Handle, at: usize) -> [f32; 3] {
    l2::rd_vec(&cx.actor(actor).bytes, at)
}

/// A count retail's caller passes by pointer to a local word.
enum Count {
    /// The word at the guest address.
    Guest(u32),
    /// A local of the port: the caller is another function of this module.
    Local(i16),
}

impl Count {
    fn get(&self, cx: &mut AiCx) -> i16 {
        match *self {
            Count::Guest(at) => g16(cx, at) as i16,
            Count::Local(v) => v,
        }
    }

    fn inc(&mut self, cx: &mut AiCx) {
        match self {
            Count::Guest(at) => {
                let v = g16(cx, *at).wrapping_add(1);
                s16(cx, *at, v);
            }
            Count::Local(v) => *v = v.wrapping_add(1),
        }
    }
}

/// The squared-length distance of two points as `3ea30` has it: the three differences on the x87, `dx*dx + dy*dy`,
/// `+ dz*dz`, `fsqrt`; the result stays on the stack at full precision.
fn distance(x: &fp::X87, a: [f32; 3], b: [f32; 3]) -> fp::St {
    let d = |i: usize| x.sub(fp::ld(x, a[i]), fp::ld(x, b[i]));
    fp::length3(x, d(0), d(1), d(2))
}

// ---------------------------------------------------------------------------------------------
// Leaves
// ---------------------------------------------------------------------------------------------

/// `262640` (`cx` a block, `dx` an element, stack 0 a word pair; `ret 4`): whether the element of the block is the
/// one the pair names: the pair's high word is the block (and has bit 15 clear, which is a firing set's dynamic
/// position), and its low word lies in `[w, w + n)` of the element's words at `+0x38` and `+0x3a`.
pub fn area_valid_firing_positions(cx: &mut AiCx, block: i16, element: i16, pair: u32) -> bool {
    let high = (pair >> 16) as u16;
    if high & 0x8000 != 0 || block == -1 || element == -1 || block as u16 != high {
        return false;
    }
    let scenario = g32(cx, SCENARIO);
    let sets = g32(cx, scenario.wrapping_add(0x16c));
    let set = sets.wrapping_add(u32::from(block as u16).wrapping_mul(0x38));
    let positions = g32(cx, set.wrapping_add(0x34));
    let at = positions.wrapping_add((i32::from(element) as u32).wrapping_mul(0x88));
    let first = g16(cx, at.wrapping_add(0x38)) as i16;
    let count = g16(cx, at.wrapping_add(0x3a)) as i16;
    let low = pair as u16 as i16;
    if low < first {
        return false;
    }
    i32::from(low) < i32::from(count) + i32::from(first)
}

/// `262800` (`eax` an actor, `bl` a flag, stack 0 a position key; `ret 4`): the actor remembers the position among
/// its four recent ones (the records at `+0x400`, six bytes each: a flag byte and the key at `+2`). A key that is
/// there already clears its flag when `flag` is zero; a new one takes the next slot, round the four (`+0x3fe`).
/// Nothing for a key of none.
pub fn actor_discard_firing_position(cx: &mut AiCx, actor: Handle, flag: u8, key: u32) {
    if key == NONE {
        return;
    }
    let a = &mut cx.actor_mut(actor).bytes;
    let mut missing = true;
    for i in 0..4 {
        let at = 0x400 + 6 * i;
        if rd32(a, at + 2) == key {
            missing = false;
            if flag == 0 {
                wr8(a, at, flag);
            }
        }
    }
    if !missing {
        return;
    }
    let next = (i32::from(rd16(a, 0x3fe) as i16) + 1) % 4;
    wr16(a, 0x3fe, next as u16);
    let at = (0x400 + 6 * i64::from(next)) as usize;
    wr8(a, at, flag);
    wr32(a, at + 2, key);
}

/// `262890` (`eax` an actor, stack 0 a position key; `ret 4`): whether the key is one of the actor's four recent
/// positions (`+0x402`, six bytes apart). A key of none is not.
pub fn actor_firing_position_discarded(cx: &mut AiCx, actor: Handle, key: u32) -> bool {
    if key == NONE {
        return false;
    }
    let a = &cx.actor(actor).bytes;
    (0..4).any(|i| rd32(a, 0x402 + 6 * i) == key)
}

// ---------------------------------------------------------------------------------------------
// Candidate entries
// ---------------------------------------------------------------------------------------------

/// What `2624d0` writes of an entry's bytes (`b` is at least `0x5e` long): the position's record and key, the
/// worst distances, the zero vectors, the flags clear and the world position `point`.
fn entry_bytes(b: &mut [u8], record: u32, key: u32, point: [f32; 3]) {
    wrf(b, 0x18, f32::MAX);
    wr32(b, 0x0, record);
    wr32(b, 0x4, key);
    wr16(b, 0x8, 0);
    wr_vec(b, 0x1c, fp::ZERO);
    wrf(b, 0x28, f32::MAX);
    wr_vec(b, 0x40, fp::ZERO);
    wrf(b, 0x2c, f32::MAX);
    wr_vec(b, 0x34, fp::ZERO);
    wrf(b, 0x30, 0.0);
    wrf(b, 0x50, 0.0);
    wrf(b, 0x54, 0.0);
    wr8(b, 0x4c, 1);
    wr8(b, 0x4d, 0);
    wr8(b, 0x5b, 0);
    wr8(b, 0x5a, 0);
    wr8(b, 0x58, 0);
    wr8(b, 0x59, 0);
    wr16(b, 0x5c, 0);
    wr_vec(b, 0xc, point);
}

/// `2624d0` made on bytes: the position's record (`262b40`) and its world place (`210850`), none for a key with no
/// position. `b` is the entry's bytes, at least `0x5e` long.
async fn init_entry(cx: &mut AiCx<'_>, b: &mut [u8], key: u32) -> bool {
    let record = x::ai::firing_position_ref_get_definition(cx, key).await;
    if record == 0 {
        return false;
    }
    let words = gbytes(cx, record, 16);
    let point = [rd32(&words, 0), rd32(&words, 4), rd32(&words, 8), rd32(&words, 12)];
    let place = x::game::ai_point_get_position(cx, point).await;
    entry_bytes(b, record, key, place);
    true
}

/// `2624d0` (`edi` an entry of `0x78` bytes, written; stack 0 a position key; `ret 4`): the entry is made for the
/// position: `false` when the key has none (`262b40`), the entry untouched.
pub async fn new_firing_position(cx: &mut AiCx<'_>, entry: u32, key: u32) -> bool {
    let mut b = gbytes(cx, entry, 0x5e);
    if !init_entry(cx, &mut b, key).await {
        return false;
    }
    cx.mem_write(entry, &b);
    true
}

/// `2623a0` (`eax` a query, none for no query; stack 0 an actor, stack 1 the actor's record, stack 2 a position key;
/// `ret 0xc`): whether the position suits the query. No query: yes. The position (`262b40`) must exist; unless the
/// query's bytes `+0x56` or `+0x58` are set it must also have a target (`+0x14`) and bit 5 or 6 of its flags
/// (`+0xe`). Then `bl`: with the query's `+0x57` set, bit 5 of the flags; else with `+0x59` set, yes; else bit 5
/// clear. A `bl` of no is the answer. When the sight cache says another actor holds the position (`262a30`), that
/// actor must be on the same team as this one, at least 1.0 from the origin by its position (`+0x238`), and the
/// position's world place must not be farther from this actor than twice its distance from the holder.
pub async fn consider_firing_position(cx: &mut AiCx<'_>, query: u32, actor: Handle, position: u32) -> bool {
    if query == 0 {
        return true;
    }
    let record = x::ai::firing_position_ref_get_definition(cx, position).await;
    if record == 0 {
        return false;
    }
    let flags = g8(cx, record.wrapping_add(0xe));
    if g8(cx, query.wrapping_add(0x56)) == 0 && g8(cx, query.wrapping_add(0x58)) == 0 {
        if g32(cx, record.wrapping_add(0x14)) == NONE || flags & 0x60 == 0 {
            return false;
        }
    }
    let bit5 = flags >> 5 & 1 != 0;
    let wanted = if g8(cx, query.wrapping_add(0x57)) != 0 {
        bit5
    } else if g8(cx, query.wrapping_add(0x59)) != 0 {
        true
    } else {
        !bit5
    };
    if !wanted {
        return false;
    }
    let holder = x::ai::firing_position_get_owner(cx, position).await;
    if holder == actor.raw() || holder == NONE {
        return true;
    }
    let other = Handle::from_raw(holder);
    if a16(cx, other, 0x24) != a16(cx, actor, 0x24) {
        return false;
    }
    let words = gbytes(cx, record, 16);
    let point = [rd32(&words, 0), rd32(&words, 4), rd32(&words, 8), rd32(&words, 12)];
    let place = x::game::ai_point_get_position(cx, point).await;
    let x87 = fp::x87();
    let from_holder = distance(&x87, place, avec(cx, other, 0x238));
    let stored = f32::from_bits(x87.store32(from_holder));
    if fp::above(&x87, fp::ld(&x87, 1.0), from_holder) {
        return false;
    }
    let from_actor = distance(&x87, place, avec(cx, actor, 0x238));
    let twice = x87.add(from_actor, from_actor);
    !fp::above(&x87, twice, fp::ld(&x87, stored))
}

// ---------------------------------------------------------------------------------------------
// The walk over a squad's positions
// ---------------------------------------------------------------------------------------------

/// Guest memory as the order area rules read it.
struct Guest<'a, 'c>(&'a mut AiCx<'c>);

impl order_areas::Read for Guest<'_, '_> {
    fn read(&mut self, at: u32, out: &mut [u8]) -> Option<()> {
        self.0.mem_read(at, out);
        Some(())
    }
}

/// The list the actor's task selects when it walks `squad`, with the actor's fields the rules read ([`order_areas`],
/// which the guest hooks for guest callers share; docs/games/h1-runtime/ai-control.md, "Task-specific squad
/// areas"). The squad and the actor are the AI's copies, the actor read only for a marked order; the orders and
/// areas are the scenario's. None (an unmarked or invalid order, a linked walk, explicit or secondary areas, a
/// command script, a behaviour with no task) keeps retail's walk.
fn task_areas(cx: &mut AiCx, actor: Handle, squad: u32, scenario: u32) -> Option<(order_areas::Actor, order_areas::Selection)> {
    let runtime = order_areas::Squad::read(&mut order_areas::Bytes(&l2::squad(cx.ai, squad & 0xffff).bytes[..]), 0)?;
    order_areas::select(&mut Guest(cx), scenario, squad, &runtime, |g| {
        order_areas::Actor::read(&mut order_areas::Bytes(&g.0.actor(actor).bytes[..]), 0)
    })
}

/// `262180` made on a [`Count`] (see [`area_get_available_firing_positions`]).
#[allow(clippy::too_many_arguments)]
async fn place(
    cx: &mut AiCx<'_>,
    actor: Handle,
    block: i32,
    element: i32,
    list: u32,
    count: &mut Count,
    max: i32,
    query: u32,
    kind: i16,
) -> i16 {
    let has_target = a32(cx, actor, 0x26c) != NONE;
    'done: {
        if block == -1 || element == -1 {
            break 'done;
        }
        if query != 0 && g8(cx, query.wrapping_add(0x68c)) != 0 {
            let wb = i32::from(g16(cx, query.wrapping_add(0x68e)) as i16);
            let we = i32::from(g16(cx, query.wrapping_add(0x690)) as i16);
            if block != wb || element != we {
                break 'done;
            }
        }
        let scenario = g32(cx, SCENARIO);
        let sets = g32(cx, scenario.wrapping_add(0x16c));
        let set = sets.wrapping_add((block as u32 & 0xffff).wrapping_mul(0x38));
        if g16(cx, set.wrapping_add(0x24)) as i16 != cx.ai.word_4686c4 {
            break 'done;
        }
        let positions = g32(cx, set.wrapping_add(0x34));
        let at = positions.wrapping_add((element as u32).wrapping_mul(0x88));
        let flags = g32(cx, at.wrapping_add(0x20));
        if u32::from(has_target) != flags & 1 {
            break 'done;
        }
        let bit1 = flags >> 1 & 1 != 0;
        if query != 0 {
            let go = if has_target {
                !bit1
            } else if g8(cx, query.wrapping_add(0x57)) != 0 {
                bit1
            } else if g8(cx, query.wrapping_add(0x59)) != 0 {
                true
            } else {
                !bit1
            };
            if !go {
                break 'done;
            }
        }
        let mut i = u32::from(g16(cx, at.wrapping_add(0x38)));
        if i32::from(count.get(cx)) < max {
            loop {
                let first = i32::from(g16(cx, at.wrapping_add(0x38)) as i16);
                let end = first + i32::from(g16(cx, at.wrapping_add(0x3a)) as i16);
                if i32::from(i as u16 as i16) >= end {
                    break;
                }
                let key = (block as u32 & 0xffff) << 16 | (i & 0xffff);
                if consider_firing_position(cx, query, actor, key).await {
                    let entry = list.wrapping_add((i32::from(count.get(cx)) * ENTRY_BYTES as i32) as u32);
                    if new_firing_position(cx, entry, key).await {
                        match kind {
                            1 => s8(cx, entry.wrapping_add(0x5b), 1),
                            2 => s8(cx, entry.wrapping_add(0x5a), 1),
                            _ => {}
                        }
                        let record = g32(cx, entry);
                        let f = g8(cx, record.wrapping_add(0xe));
                        s8(cx, entry.wrapping_add(0x58), f >> 5 & 1);
                        s8(cx, entry.wrapping_add(0x59), !(f >> 6) & 1);
                        count.inc(cx);
                    }
                }
                i += 1;
                if i32::from(count.get(cx)) >= max {
                    break;
                }
            }
        }
        if query != 0 && g8(cx, query.wrapping_add(0x56)) != 0 {
            x::ai::flight_evaluation_cache_add_area(cx, query.wrapping_add(0x6a0), element as u32, block as u32).await;
        }
    }
    count.get(cx)
}

/// `262180` (stack 0 an actor, 1 a block, 2 an element, 3 a list of entries, 4 a pointer to the list's count word, 5
/// the list's room, 6 a query or none, 7 a kind; `ret 0x20`): adds the positions of the scenario firing set `block`'s
/// element `element` that suit the actor and the query to the list: each (`2623a0`) becomes an entry (`2624d0`), its
/// flags `+0x58` (bit 5 of the position's flags) and `+0x59` (bit 6 clear) set from the position, and, by the kind (1
/// or 2), its byte `+0x5b` or `+0x5a`. Nothing for a block or element of none, a query that names another place
/// (`+0x68c`), a bsp that is not the loaded one, or a set the actor's target flag (`+0x26c`) does not match (the
/// element's flag bit 0) or the query's flags rule out (bit 1). With a query that has `+0x56` set, the block's element
/// is also told to the query (`29db90`). The count word after (`ax`).
#[allow(clippy::too_many_arguments)]
pub async fn area_get_available_firing_positions(
    cx: &mut AiCx<'_>,
    actor: Handle,
    block: i32,
    element: i32,
    list: u32,
    count: u32,
    max: i32,
    query: u32,
    kind: i16,
) -> i16 {
    place(cx, actor, block, element, list, &mut Count::Guest(count), max, query, kind).await
}

/// `261ec0` made on a [`Count`] (see [`squad_get_available_firing_positions`]).
async fn walk(
    cx: &mut AiCx<'_>,
    actor: Handle,
    squad: u32,
    list: u32,
    count: &mut Count,
    max: i32,
    query: u32,
) -> bool {
    let slot = squad & 0xffff;
    let (held, scenario_squad, members) = {
        let b = &l2::squad(cx.ai, slot).bytes;
        (rd32(b, 0x80), rd16(b, 0x2a), rd8(b, 0x30) as i8)
    };
    let scenario = g32(cx, SCENARIO);
    if held != NONE {
        if members < 0 {
            return false;
        }
        if members == 0 {
            return true;
        }
        let mut i = 0i16;
        loop {
            let (block, element) = {
                let b = &l2::squad(cx.ai, slot).bytes;
                let at = 0x32 + 4 * i as usize;
                (rd16(b, at) as i16, rd16(b, at + 2) as i16)
            };
            place(cx, actor, i32::from(block), i32::from(element), list, count, max, query, 0).await;
            i += 1;
            if i >= i16::from(rd8(&l2::squad(cx.ai, slot).bytes, 0x30) as i8) {
                break;
            }
        }
        return true;
    }
    if scenario_squad == 0xffff {
        let definitions = g32(cx, scenario.wrapping_add(0x164));
        let set_index = g16(cx, definitions.wrapping_add(slot.wrapping_mul(0x74)).wrapping_add(0x38));
        if set_index == 0xffff {
            return false;
        }
        let sets = g32(cx, scenario.wrapping_add(0x16c));
        let set = sets.wrapping_add(u32::from(set_index).wrapping_mul(0x38));
        if (g32(cx, set.wrapping_add(0x30)) as i32) <= 0 {
            return false;
        }
        let mut i = 0i16;
        loop {
            place(cx, actor, i32::from(set_index as i16), i32::from(i), list, count, max, query, 0).await;
            i += 1;
            if i32::from(i) >= g32(cx, set.wrapping_add(0x30)) as i32 {
                break;
            }
        }
        return false;
    }
    let squads = g32(cx, scenario.wrapping_add(0x244));
    let definition = squads.wrapping_add((i32::from(scenario_squad as i16) * 0x7c) as u32);
    if g8(cx, definition.wrapping_add(0x24)) & 0x20 != 0 {
        let link = g16(cx, definition.wrapping_add(0x4e));
        if link != 0xffff {
            return Box::pin(walk(cx, actor, i32::from(link as i16) as u32, list, count, max, query)).await;
        }
    }
    // An order with a list for the actor's task walks that list's areas in
    // the same way ([`task_areas`]); anything else keeps retail's walk.
    let definition = task_areas(cx, actor, squad, scenario).map_or(definition, |(_, selection)| selection.order);
    let second = rd8(&l2::squad(cx.ai, slot).bytes, 0x60) != 0;
    let (counts, positions) = if second { (0x5c, 0x60) } else { (0x54, 0x58) };
    let counts = definition.wrapping_add(counts);
    let wants_target = a8(cx, actor, 0x3f2) != 0;
    let mut mode: u32 = if wants_target { 6 } else { 4 };
    if query == 0 || g8(cx, query.wrapping_add(0x69c)) == 0 {
        mode |= 1;
    }
    if mode & 4 != 0 && mode & 1 == 0 {
        let n = g32(cx, counts) as i32;
        let mut found = false;
        if n > 0 {
            let mut i = 0i16;
            loop {
                let table = g32(cx, definition.wrapping_add(positions));
                if g16(cx, table.wrapping_add((i32::from(i) * 8) as u32)) == 2 {
                    found = true;
                    break;
                }
                i += 1;
                if i32::from(i) >= n {
                    break;
                }
            }
        }
        if !found {
            mode |= 1;
        }
    }
    if query != 0 {
        s16(cx, query.wrapping_add(0x69e), mode as u16);
    }
    let mask = i32::from(mode as u16 as i16);
    let mut i = 0i16;
    if (g32(cx, counts) as i32) <= 0 {
        return true;
    }
    loop {
        let table = g32(cx, definition.wrapping_add(positions));
        let entry = table.wrapping_add((i32::from(i) * 8) as u32);
        let kind = g16(cx, entry);
        if mask & 1i32.wrapping_shl(u32::from(kind) & 31) != 0 {
            let block = i32::from(g16(cx, entry.wrapping_add(4)) as i16);
            let element = i32::from(g16(cx, entry.wrapping_add(6)) as i16);
            place(cx, actor, block, element, list, count, max, query, kind as i16).await;
        }
        i += 1;
        if i32::from(i) >= g32(cx, counts) as i32 {
            break;
        }
    }
    true
}

/// `261ec0` (stack 0 an actor, 1 a squad, 2 a list of entries, 3 a pointer to the count word, 4 the list's room, 5
/// a query or none; `ret 0x18`): fills the list with the positions the squad's actors may take, and whether it did.
/// A squad that holds its own positions (`+0x80` not none) walks them (`+0x30` of them, a block and an element each at
/// `+0x32`); one without a scenario squad (`+0x2a`) walks the elements of the scenario set its slot names; one whose
/// scenario squad has flag `0x20` and a link (`+0x4e`) walks the linked squad instead; the rest walk the scenario
/// squad's blocks of kinds the mask picks (a target (`+0x3f2`) or not, and the query's `+0x69c`), and the mask goes to
/// the query (`+0x69e`). A marked order with a list for the actor's task walks that list's blocks instead
/// ([`task_areas`]).
pub async fn squad_get_available_firing_positions(
    cx: &mut AiCx<'_>,
    actor: Handle,
    squad: u32,
    list: u32,
    count: u32,
    max: i32,
    query: u32,
) -> bool {
    walk(cx, actor, squad, list, &mut Count::Guest(count), max, query).await
}

/// `261d20` (stack 0 an actor, 1 a list of entries, 2 the list's room, 3 a query or none; `ret 0x10`): the number of
/// entries the actor's squad walk gives (`261ec0`), then, with the actor on a firing set (`+0x3f4`), those of the
/// set's dynamic positions that suit it: but not when the query is of kind 4, the actor has a squad with a
/// scenario squad that wants its own positions (flag `0x10`, or `0x20` with a link) and holds none itself, and
/// the walk found some. The word of the key for a dynamic position is `set | 0x8000` and its index; the entry's
/// word `+0x5c` is the set's word of that index (`+0x444`) when the set is of kind 1.
pub async fn actor_get_available_firing_positions(cx: &mut AiCx<'_>, actor: Handle, list: u32, max: i32, query: u32) -> i16 {
    let mut count = Count::Local(0);
    let squad = a32(cx, actor, 0x30);
    if squad != NONE {
        walk(cx, actor, squad, list, &mut count, max, query).await;
    }
    let set = a32(cx, actor, 0x3f4);
    if set == NONE {
        return count.get(cx);
    }
    if query != 0 && g16(cx, query) == 4 && squad != NONE && count.get(cx) > 0 {
        let slot = squad & 0xffff;
        let (scenario_squad, held) = {
            let b = &l2::squad(cx.ai, slot).bytes;
            (rd16(b, 0x2a), rd32(b, 0x80))
        };
        if scenario_squad != 0xffff && a8(cx, actor, 0x3c) == 0 {
            let scenario = g32(cx, SCENARIO);
            let squads = g32(cx, scenario.wrapping_add(0x244));
            let definition = squads.wrapping_add((i32::from(scenario_squad as i16) * 0x7c) as u32);
            let flags = g32(cx, definition.wrapping_add(0x24));
            let own = flags & 0x10 != 0 || (flags & 0x20 != 0 && g16(cx, definition.wrapping_add(0x4e)) != 0xffff);
            if own && held != NONE {
                return count.get(cx);
            }
        }
    }
    let (positions, kind) = {
        let b = &l2::firing_set(cx.ai, set).bytes;
        (rd16(b, 8) as i16, rd16(b, 2))
    };
    let mut i = 0i16;
    if positions <= 0 {
        return count.get(cx);
    }
    loop {
        if i32::from(count.get(cx)) >= max {
            break;
        }
        let key = ((set & 0xffff) | 0x8000) << 16 | u32::from(i as u16);
        if consider_firing_position(cx, query, actor, key).await {
            let entry = list.wrapping_add((i32::from(count.get(cx)) * ENTRY_BYTES as i32) as u32);
            if new_firing_position(cx, entry, key).await {
                if kind == 1 {
                    let word = rd16(&l2::firing_set(cx.ai, set).bytes, 0x444 + 2 * usize::from(i as u16));
                    s16(cx, entry.wrapping_add(0x5c), word);
                }
                count.inc(cx);
            }
        }
        i += 1;
        if i >= rd16(&l2::firing_set(cx.ai, set).bytes, 8) as i16 {
            break;
        }
    }
    count.get(cx)
}

/// `262590` (`eax` an actor, stack 0 a word pair, stack 1 a flag byte; `ret 8`): whether the pair is one of the
/// positions the actor's squad (`+0x30`) may take: the squad's walk (`204ec0` with mode 4 for a flag, else 5, `| 2`
/// with the actor's `+0x3f2`; and whether the actor has a target) over its positions (`205010`), `262640` of each.
/// A marked order with a list for the actor's task answers from that list ([`task_areas`]).
pub async fn firing_position_valid(cx: &mut AiCx<'_>, actor: Handle, pair: u32, flag: u8) -> bool {
    let squad = a32(cx, actor, 0x30);
    if squad == NONE {
        return false;
    }
    // The list the actor's task selects, the same one its walk takes ([`task_areas`]).
    let scenario = g32(cx, SCENARIO);
    if let Some((fields, selection)) = task_areas(cx, actor, squad, scenario)
        && let Some(found) = selection.contains(&mut Guest(cx), &fields, pair, flag != 0)
    {
        return found;
    }
    let mut mode: u32 = if flag != 0 { 4 } else { 5 };
    if a8(cx, actor, 0x3f2) != 0 {
        mode |= 2;
    }
    let target = u32::from(a32(cx, actor, 0x26c) != NONE);
    let it = x::ai::squad_area_iterator_new(cx, squad as u16, mode, target).await;
    let (mut ax, mut it) = x::ai::squad_area_iterator_next(cx, it).await;
    let mut found = false;
    while ax != 0xffff {
        let block = (it[1] >> 16) as u16 as i16;
        let element = (it[0] >> 16) as u16 as i16;
        found = area_valid_firing_positions(cx, block, element, pair);
        if found {
            break;
        }
        (ax, it) = x::ai::squad_area_iterator_next(cx, it).await;
    }
    found
}

// ---------------------------------------------------------------------------------------------
// The query
// ---------------------------------------------------------------------------------------------

/// `261280` (`eax` a query, stack 0 an actor, 1 a candidate entry or none, 2 a pointer to a word, 3 a word, 4 a
/// pointer to a byte; `ret 0x14`): the actor's held position kept against the query. The query's byte `+0x15` says
/// whether the held position is still wanted (the actor holds none, or `+0x3f0` is clear). `2605d0` settles the
/// position: a settled one (not none) is the answer. The actor's held position (`+0x418`) is checked when the
/// actor has none settled, holds one and has `+0x3f0` set: its entry is made (`2624d0`) in the given candidate, the
/// query's squared distance to it stored (`+0x30`, from the query's `+0x620`) or zero without the query's `+0x618`,
/// and `260160` decides whether it holds. The word and the byte the caller named are cleared (all ones, zero). The
/// position kept, none when the entry did not hold.
pub async fn actor_active_select_firing_position(
    cx: &mut AiCx<'_>,
    query: u32,
    actor: Handle,
    candidate: u32,
    out_word: u32,
    word: u32,
    out_byte: u32,
) -> u32 {
    let wants = a32(cx, actor, 0x418) != NONE && a8(cx, actor, 0x3f0) != 0;
    s8(cx, query.wrapping_add(0x15), u8::from(!wants));
    let settled = x::ai::actor_select_firing_position(cx, actor, query, candidate, out_word, word, out_byte).await;
    if settled != NONE {
        return settled;
    }
    let held = a32(cx, actor, 0x418);
    if held == NONE || a8(cx, actor, 0x3f0) == 0 {
        return settled;
    }
    let mut kept = held;
    if candidate != 0 && x::ai::firing_position_ref_get_definition(cx, held).await != 0 && new_firing_position(cx, candidate, held).await {
        if g8(cx, query.wrapping_add(0x618)) != 0 {
            let to = gvec(cx, candidate.wrapping_add(0xc));
            let from = gvec(cx, query.wrapping_add(0x620));
            let dz = to[2] - from[2];
            let dx = to[0] - from[0];
            let dy = to[1] - from[1];
            sf(cx, candidate.wrapping_add(0x30), dz * dz + dx * dx + dy * dy);
        } else {
            sf(cx, candidate.wrapping_add(0x30), 0.0);
        }
        if !x::ai::firing_position_forced_evaluation(cx, candidate, query, actor).await {
            kept = NONE;
        }
    }
    s32(cx, out_word, NONE);
    s8(cx, out_byte, 0);
    kept
}

/// A unit's place for `vec` as `1e3b00` gives it with its second word a pointer to a vector: for a biped or a
/// vehicle (`cb500`) the position for the vector, else the body's `+0x30`.
async fn unit_place(cx: &mut AiCx<'_>, unit: u32, vec: [f32; 3]) -> [f32; 3] {
    let kind = l2::body_u8(cx, unit, 0xaa);
    if (1u32 << (kind & 31)) & 3 != 0 {
        return x::obj::fcb500_vec(cx, unit, 1, vec).await;
    }
    [l2::body_f32(cx, unit, 0x30), l2::body_f32(cx, unit, 0x34), l2::body_f32(cx, unit, 0x38)]
}

/// `2613d0` (`eax` an actor, stack 0 a position key, 1 a query; `ret 8`): whether the search the query makes
/// (`261510`, then `260670` over a scratch buffer, with the position as the candidate) settles on the position. A
/// key with no position, one the query does not accept (`2623a0`) or one with no entry (`2624d0`) is no. The
/// entry's flags come from the position (`+0xe` bit 5, bit 6 clear, `+0x5a` set) or, for a dynamic position (bit 31
/// of the key), the set's word of its index in `+0x5c`.
pub async fn actor_firing_position_force_evaluation(cx: &mut AiCx<'_>, actor: Handle, key: u32, query: u32) -> bool {
    let record = x::ai::firing_position_ref_get_definition(cx, key).await;
    if record == 0 {
        return false;
    }
    actor_set_up_evaluation_context(cx, actor, query).await;
    if !consider_firing_position(cx, query, actor, key).await {
        return false;
    }
    let mut entry = vec![0u8; ENTRY_BYTES];
    if !init_entry(cx, &mut entry, key).await {
        return false;
    }
    if key >> 16 & 0x8000 != 0 {
        let set = key >> 16 & 0x7fff;
        let word = rd16(&l2::firing_set(cx.ai, set).bytes, 0x444 + 2 * usize::from(key as u16));
        wr16(&mut entry, 0x5c, word);
    } else {
        let flags = g16(cx, record.wrapping_add(0xe)) as i16;
        wr8(&mut entry, 0x5a, 1);
        wr8(&mut entry, 0x58, (flags >> 5 & 1) as u8);
        wr8(&mut entry, 0x59, (!(flags >> 6) & 1) as u8);
    }
    let scratch = ai_scratch_allocate(cx).await;
    // The entry, the best's copy, the holder's word and the byte are in the buffer past the path state, as retail's
    // stack holds them.
    let at = super::second::array_of(scratch);
    cx.mem_write(at, &entry);
    cx.mem_write(at.wrapping_add(ENTRY_BYTES as u32), &[0u8; ENTRY_BYTES]);
    let (holder, flag) = (at.wrapping_add(2 * ENTRY_BYTES as u32), at.wrapping_add(2 * ENTRY_BYTES as u32 + 4));
    s32(cx, holder, record);
    s8(cx, flag, 0);
    let settled =
        x::ai::actor_select_firing_position_internal(cx, actor, query, at, 1, at.wrapping_add(ENTRY_BYTES as u32), holder, scratch, flag).await;
    ai_scratch_free(cx, scratch).await;
    settled == key
}

/// `261510` (stack 0 an actor, stack 1 a query; `ret 8`): fills the query for the actor. Its radius (`+0x18`) is 80
/// with the actor's `+0x270` above zero, else 30 with its `+0x229` and 15 without, and `+0x1c` takes it when zero;
/// the actor's place (`1caa40`) goes to `+0x60c`. By the query's kind (word `+0`): a kind of 4 is left; with a
/// target (`+0x20`) the target's position and distance are taken; else the reference the actor holds (`+0x344` for
/// kind 1, else `+0x338`) is observed (`26c2d0`) and its observation taken; then the flags the kind and the
/// character's blocks decide, the held weapon's vector (`+0x5fc`, `+0x600`) and, for kinds 0, 2, 3 and 6 of an actor
/// in a clump of two or more, up to `0x20` entries of the references (`267840`) and the clump's other actors
/// (`1e1e50`) at `+0x27c`, `0x1c` bytes each.
pub async fn actor_set_up_evaluation_context(cx: &mut AiCx<'_>, actor: Handle, q: u32) {
    let radius: f32 = if a16(cx, actor, 0x270) as i16 > 0 {
        80.0
    } else if a8(cx, actor, 0x229) != 0 {
        30.0
    } else {
        15.0
    };
    sf(cx, q.wrapping_add(0x18), radius);
    if gf(cx, q.wrapping_add(0x1c)) == 0.0 {
        sf(cx, q.wrapping_add(0x1c), radius);
    }
    let mut at = a32(cx, actor, 0x26c);
    if at == NONE {
        at = a32(cx, actor, 0x18);
    }
    let place = x::ai::ai_get_center_of_mass(cx, at).await;
    svec(cx, q.wrapping_add(0x60c), place);
    let kind = g16(cx, q) as i16;
    s8(cx, q.wrapping_add(0x53), u8::from(matches!(kind, 3 | 5 | 8)));
    s8(cx, q.wrapping_add(0x618), 0);
    if kind != 4 {
        if g8(cx, q.wrapping_add(0x20)) != 0 {
            from_target(cx, actor, q).await;
        } else {
            from_reference(cx, actor, q, kind).await;
        }
    }
    flags_and_weapon(cx, actor, q).await;
    entries(cx, actor, q, kind).await;
    s16(cx, q.wrapping_add(0x754), 0);
}

/// `261510`, a query with a target (`+0x20`): the target's position `+0x24` and the rest of its block are the
/// query's (`+0x620`, `+0x650`), the distance from the actor to it is `+0x61c` (the x87, `dz*dz + dy*dy`, `+ dx*dx`,
/// `fsqrt`), and the unit's place for the position is `+0x62c` and `+0x638`.
async fn from_target(cx: &mut AiCx<'_>, actor: Handle, q: u32) {
    gcopy(cx, q.wrapping_add(0x620), q.wrapping_add(0x24), 12);
    gcopy(cx, q.wrapping_add(0x650), q.wrapping_add(0x30), 16);
    let word = g32(cx, q.wrapping_add(0x40));
    s32(cx, q.wrapping_add(0x64c), word);
    let w = g16(cx, q.wrapping_add(0x44));
    s8(cx, q.wrapping_add(0x618), 1);
    s16(cx, q.wrapping_add(0x660), w);
    let x87 = fp::x87();
    let target = gvec(cx, q.wrapping_add(0x620));
    let own = avec(cx, actor, 0x238);
    let d = |i: usize| x87.sub(fp::ld(&x87, target[i]), fp::ld(&x87, own[i]));
    let (dx, dy, dz) = (d(0), d(1), d(2));
    s32(cx, q.wrapping_add(0x664), NONE);
    s32(cx, q.wrapping_add(0x648), NONE);
    sf(cx, q.wrapping_add(0x678), 0.0);
    let sum = x87.add(x87.mul(dz, dz), x87.mul(dy, dy));
    let sum = x87.add(sum, x87.mul(dx, dx));
    let length = x87.sqrt(sum);
    s32(cx, q.wrapping_add(0x61c), x87.store32(length));
    let unit = a32(cx, actor, 0x18);
    let v = actor_estimate_position(cx, unit, [1, q.wrapping_add(0x620), 0, 0]).await;
    svec(cx, q.wrapping_add(0x62c), v);
    gcopy(cx, q.wrapping_add(0x638), q.wrapping_add(0x62c), 12);
}

/// `n` bytes of the observation block of the prop reference `r`, from `from`.
fn observed(cx: &AiCx, r: u32, from: usize, n: usize) -> Vec<u8> {
    f25d690(cx, r).bytes(cx.ai)[from..from + n].to_vec()
}

/// `261510`, a query without a target: the reference the actor holds, observed.
async fn from_reference(cx: &mut AiCx<'_>, actor: Handle, q: u32, kind: i16) {
    let r = if kind == 1 { a32(cx, actor, 0x344) } else { a32(cx, actor, 0x338) };
    if r == NONE {
        return;
    }
    let track = f25d740(cx, r);
    let object = rd32(&l2::prop_ref(cx.ai, r).bytes, 0x20);
    x::ai::prop_find_pathfinding_location(cx, r).await;
    let o4 = observed(cx, r, 4, 12);
    let o48 = observed(cx, r, 0x48, 16);
    let o44 = rd32(&observed(cx, r, 0x44, 4), 0);
    let o2c = rd16(&observed(cx, r, 0x2c, 2), 0);
    let o30 = observed(cx, r, 0x30, 12);
    let o28 = rd32(&l2::prop_ref(cx.ai, r).bytes, 0x28);
    s8(cx, q.wrapping_add(0x618), 1);
    cx.mem_write(q.wrapping_add(0x620), &o4);
    cx.mem_write(q.wrapping_add(0x650), &o48);
    s32(cx, q.wrapping_add(0x64c), o44);
    s16(cx, q.wrapping_add(0x660), o2c);
    s32(cx, q.wrapping_add(0x61c), o28);
    s32(cx, q.wrapping_add(0x664), r);
    cx.mem_write(q.wrapping_add(0x62c), &o30);
    s32(cx, q.wrapping_add(0x648), NONE);
    let body_kind = l2::body_u8(cx, object, 0xaa);
    let mut top = object;
    if body_kind == 0 {
        let parent = l2::body_u32(cx, object, 0x14);
        if parent != NONE {
            top = parent;
        }
    }
    let root = x::obj::object_get_ultimate_parent(cx, Handle::from_raw(top)).await;
    s32(cx, q.wrapping_add(0x648), root);
    let mut placed = false;
    if g16(cx, q) == 2 {
        let reference = &l2::prop_ref(cx.ai, r).bytes;
        let free = rd8(reference, 0x27) as i8;
        let point = track.map(|t| {
            let b = &l2::track(cx.ai, t).bytes;
            (rd32(b, 0x10) as i32, [rd32(b, 0x18), rd32(b, 0x1c), rd32(b, 0x20), rd32(b, 0x24)])
        });
        if (1u32 << (body_kind & 31)) & 3 != 0 && free < 1 {
            if let Some((state, point)) = point {
                if state >= 0 {
                    let place = x::game::ai_point_get_position(cx, point).await;
                    let v = unit_place(cx, object, place).await;
                    svec(cx, q.wrapping_add(0x638), v);
                    let table = g32(cx, NODES);
                    let node = x::coll::f14a280_in(cx, 0, table, v).await;
                    if node != NONE {
                        let bsp = g32(cx, BSP);
                        let nodes = g32(cx, bsp.wrapping_add(0x30));
                        let w = g16(cx, nodes.wrapping_add(node.wrapping_mul(8)));
                        s16(cx, q.wrapping_add(0x660), w);
                    }
                    placed = true;
                }
            }
        }
    }
    if !placed {
        let o10 = observed(cx, r, 0x10, 12);
        cx.mem_write(q.wrapping_add(0x638), &o10);
    }
    let character = a32(cx, actor, 0x54);
    let block = character_definition_vitality_properties_get(cx, character);
    let w = if block != 0 { g32(cx, block.wrapping_add(0x64)) } else { 0 };
    s32(cx, q.wrapping_add(0x678), w);
    let state = rd16(&l2::prop_ref(cx.ai, r).bytes, 0x24) as i16;
    if state >= 3 && g8(cx, q.wrapping_add(0x668)) == 0 {
        s8(cx, q.wrapping_add(0x668), 1);
        // A reference with no track is the low page, which reads zeros.
        let mut v = [0u8; 12];
        if let Some(t) = track {
            v.copy_from_slice(&l2::track(cx.ai, t).bytes[0x94..0xa0]);
        }
        cx.mem_write(q.wrapping_add(0x66c), &v);
    }
    let k = g16(cx, q) as i16;
    s8(cx, q.wrapping_add(0x644), u8::from(matches!(k, 4 | 6)));
}

/// `261510`, from `2618ed`: the query's flags from its kind, the actor and its character's blocks, and the held
/// weapon's vector.
async fn flags_and_weapon(cx: &mut AiCx<'_>, actor: Handle, q: u32) {
    if g8(cx, q.wrapping_add(0x618)) != 0 {
        let k = g16(cx, q);
        if matches!(k, 0 | 2 | 3 | 6) {
            s8(cx, q.wrapping_add(0x55), 1);
        }
    }
    let weapon = held_weapon_of_actor(cx, actor);
    let mut vector = None;
    if weapon != NONE {
        let definition = l2::body_u32(cx, weapon, 0);
        if let Some(w) = character_weapon_properties_get(cx, actor, definition) {
            let [x, y, z] = w.v60;
            let squared = x * x + y * y + z * z;
            if squared > f32::from_bits(0x38d1_b717) {
                vector = Some(w.v60);
            }
        }
    }
    match vector {
        Some(v) => {
            s8(cx, q.wrapping_add(0x5fc), 1);
            svec(cx, q.wrapping_add(0x600), v);
        }
        None => s8(cx, q.wrapping_add(0x5fc), 0),
    }
    if a16(cx, actor, 0x358) as i16 > 0 {
        let r = a32(cx, actor, 0x368);
        if rd16(&l2::prop_ref(cx.ai, r).bytes, 0x24) as i16 >= 1 {
            let lead = rdf(&cx.actor(actor).bytes, 0x39c) + 3.0;
            if lead > rdf(&cx.actor(actor).bytes, 0x394) {
                s8(cx, q.wrapping_add(0x51), 1);
            }
        }
    }
    if a16(cx, actor, 0x270) == 4 {
        s8(cx, q.wrapping_add(0x5b), 1);
        s8(cx, q.wrapping_add(0x5c), 1);
    }
    let cover = a8(cx, actor, 0x229);
    let b56 = g8(cx, q.wrapping_add(0x56));
    s8(cx, q.wrapping_add(0x56), b56 | cover);
    let character = a32(cx, actor, 0x54);
    let block = character_definition_movement_properties_get(cx, character);
    if block != 0 {
        let flags = g32(cx, block);
        if flags & 0x20 != 0 {
            let both = g8(cx, q.wrapping_add(0x59)) & (flags >> 4 & 1) as u8;
            s8(cx, q.wrapping_add(0x59), both);
            if both != 0 {
                s8(cx, q.wrapping_add(0x5a), 1);
            }
            s8(cx, q.wrapping_add(0x58), 1);
        } else {
            s8(cx, q.wrapping_add(0x59), 0);
        }
        let unit = a32(cx, actor, 0x18);
        let offset = i32::from(l2::body_u16(cx, unit, 0x346) as i16) + 0x36;
        // A word outside the body is another object's: not a state of 5 here.
        let from = offset as usize;
        let word = cx.obj(unit).body.get(from..from.wrapping_add(2)).map(|b| rd16(b, 0));
        if word == Some(5) {
            if let Some(first) = cx.tags.character_block_34_flags(character) {
                if first & 2 == 0 && flags & 0x20 != 0 {
                    s8(cx, q.wrapping_add(0x56), 1);
                }
            }
        }
    } else {
        s8(cx, q.wrapping_add(0x59), 0);
        s8(cx, q.wrapping_add(0x58), 0);
        s8(cx, q.wrapping_add(0x5a), 0);
    }
}

/// `261510`, from `261a83`: the list of places at `+0x27c` (`0x1c` bytes each: a word, the position at `+4` and a
/// vector at `+0x10`), filled for the kinds 0, 2, 3 and 6 of an actor whose update level (`+0x86`) is 5 or more and
/// whose clump has more than one actor: first the references the actor holds (`+0x58`, each `next` at `+0x2c`) the
/// reference's observation allows (`267840`), then the clump's other actors with a vector to give (`1e1e50`), up to
/// `0x20`.
async fn entries(cx: &mut AiCx<'_>, actor: Handle, q: u32, kind: i16) {
    s16(cx, q.wrapping_add(0x274), 0);
    s16(cx, q.wrapping_add(0x276), 0);
    s16(cx, q.wrapping_add(0x278), 0);
    let mut crowded = false;
    if a16(cx, actor, 0x86) as i16 >= 5 {
        let clump = a32(cx, actor, 0x7c);
        if clump != NONE && rd16(&l2::clump(cx.ai, clump).bytes, 0x10) as i16 > 1 {
            crowded = true;
        }
    }
    if !matches!(kind, 0 | 2 | 3 | 6) || !crowded {
        return;
    }
    let mut r = a32(cx, actor, 0x58);
    while r != NONE {
        let (next, prop, state) = {
            let b = &l2::prop_ref(cx.ai, r).bytes;
            (rd32(b, 0x2c), rd32(b, 0x8), rd16(b, 0x24) as i16)
        };
        let (cold, visible, usable) = {
            let obs = f25d690(cx, r);
            let p = &l2::prop(cx.ai, prop).bytes;
            (obs.bytes(cx.ai)[0x5e], rd8(p, 0x23), rd8(p, 0x25))
        };
        if state >= 1 && cold == 0 && visible == 0 && usable != 0 {
            let (ok, v) = x::ai::actor_perception_friend_prop_is_attacking(cx, r, actor).await;
            if ok {
                let obs = f25d690(cx, r).bytes(cx.ai)[4..16].to_vec();
                add_entry(cx, q, 1, &obs, v);
            }
        }
        r = next;
        if g16(cx, q.wrapping_add(0x274)) as i16 >= 0x20 {
            break;
        }
    }
    let clump = a32(cx, actor, 0x7c);
    if clump == NONE || g16(cx, q.wrapping_add(0x274)) as i16 >= 0x20 {
        return;
    }
    let mut other = rd32(&l2::clump(cx.ai, clump).bytes, 0x18);
    while other != NONE {
        let h = Handle::from_raw(other);
        let next = a32(cx, h, 0x80);
        if h.index() != actor.index() {
            let (ok, v) = actor_attacking_target(cx, h).await;
            if ok {
                let at = cx.actor(h).bytes[0x238..0x244].to_vec();
                add_entry(cx, q, 0, &at, v.unwrap_or([0.0; 3]));
            }
        }
        other = next;
        if g16(cx, q.wrapping_add(0x274)) as i16 >= 0x20 {
            break;
        }
    }
}

/// One `0x1c`-byte place of the query's list: the word, the position and the vector.
fn add_entry(cx: &mut AiCx, q: u32, word: u16, position: &[u8], vector: [f32; 3]) {
    let n = i32::from(g16(cx, q.wrapping_add(0x274)) as i16);
    let at = q.wrapping_add(0x27c).wrapping_add((n * 0x1c) as u32);
    s16(cx, at, word);
    cx.mem_write(at.wrapping_add(4), position);
    svec(cx, at.wrapping_add(0x10), vector);
    let c = g16(cx, q.wrapping_add(0x274)).wrapping_add(1);
    s16(cx, q.wrapping_add(0x274), c);
    let c = g16(cx, q.wrapping_add(0x276)).wrapping_add(1);
    s16(cx, q.wrapping_add(0x276), c);
}

// ---------------------------------------------------------------------------------------------
// The held position
// ---------------------------------------------------------------------------------------------

/// `2626b0` (stack 0 an actor, 1 a position key, 2 another actor, 3 a word, 4 and 5 flag bytes; `ret 0x18`): the actor
/// takes the position as the one it holds (`+0x418`), and the word it holds after. A key of none lets go (`1f4280`,
/// `2628f0`). Otherwise a held position that differs is remembered (`262800` with flag 1), another actor that is
/// live (`16bae0`) lets go of its own, the key is taken (`2628f0`; `+0x3f0` is then "flag 4 is clear", `+0x3f1`
/// zero), and with flag 5 set the unit is sent to it (`1f46f0`, mode 6 for a position with flag `0x20`, 5 without
/// `0x40`, else 4, the word if flag 4 is set); a unit that will not go lets the position go.
pub async fn actor_change_firing_position(
    cx: &mut AiCx<'_>,
    actor: Handle,
    key: u32,
    other: u32,
    word: u32,
    flag4: u8,
    flag5: u8,
) -> u32 {
    if key == NONE {
        x::ai::actor_move_halt(cx, actor).await;
        actor_set_current_firing_position(cx, actor, NONE).await;
        return a32(cx, actor, 0x418);
    }
    let held = a32(cx, actor, 0x418);
    if held != NONE && held != key {
        actor_discard_firing_position(cx, actor, 1, held);
    }
    if other != NONE && cx.ai.actors.get(Handle::from_raw(other)).is_some() {
        let o = Handle::from_raw(other);
        x::ai::actor_move_halt(cx, o).await;
        actor_set_current_firing_position(cx, o, NONE).await;
    }
    if a32(cx, actor, 0x418) != key {
        actor_set_current_firing_position(cx, actor, key).await;
        let a = &mut cx.actor_mut(actor).bytes;
        wr8(a, 0x3f0, u8::from(flag4 == 0));
        wr8(a, 0x3f1, 0);
    }
    if flag5 != 0 {
        let record = x::ai::firing_position_ref_get_definition(cx, key).await;
        let mut sent = false;
        if record != 0 {
            let flags = g16(cx, record.wrapping_add(0xe));
            let w = if flag4 != 0 { word } else { 0 };
            sent = if flags & 0x20 != 0 {
                x::ai::actor_move_to_firing_position_internal(cx, actor, 6, key, w, 0).await
            } else if flags & 0x40 == 0 {
                x::ai::actor_move_to_firing_position_internal(cx, actor, 5, key, w, 1).await
            } else {
                x::ai::actor_move_to_firing_position_internal(cx, actor, 4, key, w, 0).await
            };
        }
        if !sent {
            actor_set_current_firing_position(cx, actor, NONE).await;
        }
    }
    a32(cx, actor, 0x418)
}

/// `2628f0` (stack 0 an actor, stack 1 a position key, none to let go; `ret 8`): the actor holds the position
/// (`+0x418`). What it held is taken out of the sight cache (`13e320`). A position another actor holds (the cache's
/// data under the key) is taken from it: that actor's `+0x418` is none and the cache's entry is the actor. A free
/// one is put in (`13e270`).
pub async fn actor_set_current_firing_position(cx: &mut AiCx<'_>, actor: Handle, key: u32) {
    let old = a32(cx, actor, 0x418);
    if old != NONE {
        let cache = g32(cx, SIGHT_CACHE);
        x::cache::hash_table_remove(cx, cache, old).await;
    }
    if key == NONE {
        wr32(&mut cx.actor_mut(actor).bytes, 0x418, key);
        return;
    }
    let cache = g32(cx, SIGHT_CACHE);
    let found = x::cache::hash_table_find_internal(cx, cache, key).await;
    if found != 0 {
        let size = g32(cx, cache.wrapping_add(0x28));
        if size != 4 {
            return logging::gap!((), "sim-ai gap: a sight-cache entry of {size} bytes ({:#x})", 0x2628f0);
        }
        let owner = g32(cx, found.wrapping_add(0xc));
        if owner != NONE {
            wr32(&mut cx.actor_mut(Handle::from_raw(owner)).bytes, 0x418, NONE);
            let cache = g32(cx, SIGHT_CACHE);
            let again = x::cache::hash_table_find_internal(cx, cache, key).await;
            if again != 0 {
                cx.mem_write(again.wrapping_add(0xc), &actor.raw().to_le_bytes());
            }
            wr32(&mut cx.actor_mut(actor).bytes, 0x418, key);
            return;
        }
    }
    let cache = g32(cx, SIGHT_CACHE);
    x::cache::hash_table_add(cx, cache, key, actor.raw()).await;
    wr32(&mut cx.actor_mut(actor).bytes, 0x418, key);
}

#[cfg(test)]
#[path = "third_tests.rs"]
mod tests;
