//! The pane break `0x184060` (`PANE_BREAK`), its shatter `0x184440` and
//! area damage on glass `0x184250` (`PANE_AREA`), typed, with the panes'
//! sync numbering `0x185630` ([`numbers`])
//! (docs/engine/wide-geometry.md, "Glass", "Area damage", "Pane numbers").
//!
//! Both read the BSP through `sim_collision_bridge::glass::PaneGeometry`:
//! a retail header at retail's addresses, a wide map's empty header as the
//! wide BSP it names. The x87 sequences run on the x87 model at the game's
//! 53-bit precision (`sim_objects::projectile_hit::fpu`), the SSE ones as
//! scalar instructions under the game's MXCSR (`sim_objects::sse`), each in
//! retail's operand order.
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | Checks | glass on (`[[0x4ed280]]`), a damage packet, the pane whole (`0x184000`) | the same reads |
//! | Seed's material | `[surfaces + 8 * seed + 6]`, the structure's material row, `0x188690` | the geometry's surface; `0x188690` a callout |
//! | Seed on a wide map | none (J writes no surface word) | `WideGeo::seed`: the tick's wide hit on the pane, else its first surface |
//! | Damage tag | `[[0x4e3b44] + 16 * index + 8]`, its words unchecked | the typed store's `Jpt` record (`tag_store::record`); a tag it does not hold as a `jpt!` is a gap and no break |
//! | Damage | `0x259d0` on stream word 0, then `- lo`, `* [packet+0x54]`, `+ lo` (x87) | the draw inline (`sim_effects::random`'s steps), the x87 model |
//! | Scale | `0xd5bc0` | a callout |
//! | Break | packet flag bit 8: `[0x45dc00] >= health`; else `0x259a0`'s draw at most the ratio | the same |
//! | Mask | `0x183fc0` and the bit cleared | inline |
//! | Shatter | `0x184440` | [`shatter`], in Rust |
//! | Monitor byte | `0x2e90a0(0)` | the store `[0x461f08] = 0` |
//! | Peers | `0xa87a0`, `0xa8ee0` | callouts |
//! | Key row | the structure's key table, `0x1c55e0` on the row | the search inline, `0x1c55e0` a callout |
//!
//! The shatter floods the pane's surfaces (same breakable index and
//! material, across shared edges), builds each surface's polygon (the
//! placement's matrix applied), and for each effect entry of the pane's
//! material makes a particle system (`0x173fd0`, `0x175180`) and one
//! particle per jittered grid cell inside the polygon (`0x23a220`, Rust;
//! `0x175430`), its velocity from the packet's point and direction
//! (`0x372d48` the CRT's `pow`). Then the sound at the panes' centre
//! (`0x188dd0`, `0x1895f0`). Its frame is retail's, below the entry `ESP`:
//! the particle's position and velocity and the sound's record are
//! written where retail writes them before the call that reads them.
//!
//! A polygon of more than eight vertices or a flood of more than 1021
//! surfaces would overrun retail's frame: the shatter stops there, a gap.
//! A wide BSP's index past its block is a gap and no shatter.

pub mod numbers;
#[cfg(test)]
mod tests;

use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret, f80_from_f32};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::Builder;
use sim_collision_bridge::glass::{Geometry, NONE, PaneGeometry, Unread, WideGeo};
use sim_collision_bridge::mopp::ray::callbacks::inside;
use sim_core::det::Fp;
use sim_objects::projectile_hit::fpu::Fpu;
use sim_objects::sse::Sse;
use sim_tags::generated::Jpt;
use sim_tags::generated::layout::{Bsdt, BsdtParticleEffects};
use x87::abi::arith_op;

use crate::callouts;

/// The label of the entry.
pub const LABEL: &str = "pane break: typed";

/// The glass mask's pointer and the structure index it is kept by.
pub const GLASS: u32 = 0x004e_d280;
pub const BSP_INDEX: u32 = 0x0046_86c4;
pub const STRUCTURE: u32 = 0x004e_0348;
pub const STRUCTURE_BSP: u32 = 0x004e_0340;
pub const GLOBALS: u32 = 0x004e_034c;
pub use guest_layout::tags::TAG_ENTRIES_GLOBAL as TAGS;
pub const RANDOM: u32 = 0x004e_7408;
/// Shards on (a byte).
pub const SHATTER_ON: u32 = 0x0046_dd50;
/// The byte `0x2e90a0` stores.
pub const MONITOR_BYTE: u32 = 0x0046_1f08;
/// The particle systems' datum array.
pub const SYSTEMS: u32 = 0x0051_0c74;
/// A pointer to the vector a shard's velocity starts from, and the word
/// `0x188dd0` takes.
pub const START_VELOCITY: u32 = 0x0046_87a4;
pub const SOUND_WORD: u32 = 0x0046_87a8;
/// The projection rows: per axis and sign, the two kept axes (`i16`).
pub const AXES: u32 = 0x0044_0b94;
/// The two tag objects a particle tag's class picks.
pub const PRT3_OBJECT: u32 = 0x0047_9868;
pub const PRTM_OBJECT: u32 = 0x0047_9874;
const PRT3: u32 = 0x7072_7433;
const PRTM: u32 = 0x5052_544d;

/// Constants the bodies read from the image (`f32`).
const ZERO: u32 = 0x0045_dbd8;
const ONE: u32 = 0x0045_dbc0;
const HALF: u32 = 0x0045_dbbc;
const EPSILON: u32 = 0x0045_dbdc;
const BIG: u32 = 0x0044_aed4;
const SMALL: u32 = 0x0044_09d4;
const SPACING: u32 = 0x0045_dc20;
const CELL_LOW: u32 = 0x0045_df28;
const CELL_HIGH: u32 = 0x0045_dccc;
const FORCED: u32 = 0x0045_dc00;
const DRAW_SCALE: u32 = 0x0045_dc50;
const JITTER_SCALE: u32 = 0x0043_ff08;
const JITTER_OFFSET: u32 = 0x0045_dc2c;

/// The callees.
pub const MATERIAL: u32 = 0x0018_8690;
pub const DAMAGE_SCALE: u32 = 0x000d_5bc0;
pub const MESSAGE: u32 = 0x000a_87a0;
pub const NOTIFY: u32 = 0x000a_8ee0;
pub const KEY_ROW: u32 = 0x001c_55e0;
pub const SYSTEM_NEW: u32 = 0x0017_3fd0;
pub const SYSTEM_PLACE: u32 = 0x0017_5180;
pub const PARTICLE: u32 = 0x0017_5430;
pub const POW: u32 = 0x0037_2d48;
pub const SOUND_PICK: u32 = 0x0018_8dd0;
pub const SOUND: u32 = 0x0018_95f0;
pub const FPU_SAVE: u32 = 0x0005_3f50;
pub const FPU_RESTORE: u32 = 0x0005_3f80;

/// The structure's second collision shape, which area damage queries
/// (none on a wide map), and the allocator object that frees its list.
pub const AREA_SHAPE: u32 = 0x004f_55b0;
pub const ALLOCATOR: u32 = 0x0048_0118;

/// Every guest function the entry calls at a fixed address (a particle
/// tag's object is also called through its table, `+0x50`).
pub const GUEST_CALLS: &[u32] =
    &[
    MATERIAL,
    DAMAGE_SCALE,
    MESSAGE,
    NOTIFY,
    KEY_ROW,
    SYSTEM_NEW,
    SYSTEM_PLACE,
    PARTICLE,
    POW,
    SOUND_PICK,
    SOUND,
    FPU_SAVE,
    FPU_RESTORE,
];

/// The break's frame: five registers pushed below the entry `ESP`.
const BREAK_FRAME: u32 = 20;
/// The shatter's frame: `and esp, -8`, `0x11cc` bytes, three registers.
const SHATTER_LOCALS: u32 = 0x11cc;
/// Its slots the callees read.
const POSITION: u32 = 0x74;
const VELOCITY: u32 = 0x4c;
const SOUND_RECORD: u32 = 0x138;
/// What retail's frame holds: eight vertices, 1021 flooded surfaces.
const MAX_VERTICES: usize = 8;
const MAX_FLOOD: usize = ((SHATTER_LOCALS - 0x1d8) / 4) as usize;
/// Area damage's frame: `and esp, -16`, `0x834` bytes, three registers.
const AREA_LOCALS: u32 = 0x834;
/// Its slots: the sphere (centre, radius), the hits' array (pointer,
/// count, capacity word) and the array's inline store.
const SPHERE: u32 = 0x20;
const HITS: u32 = 0x30;
const HITS_STORE: u32 = 0x3c;
/// A surface's breakable flag (`sim_collision::bsp::SURFACE_BREAKABLE`).
const BREAKABLE_FLAG: u8 = sim_collision::bsp::SURFACE_BREAKABLE;
/// A wide ring longer than this is a gap.
const MAX_RING: usize = 4096;

pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &[&points::PANE_BREAK, &points::PANE_AREA, &points::PANE_NUMBERS])],
    calls: &[GUEST_CALLS, numbers::CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::PANE_BREAK, LABEL, |cx| -> EntryFuture { Box::pin(pane_break_entry(cx)) })
        .optional()
        .replaces_guest();
    b.raw()
        .implement_async(&points::PANE_AREA, LABEL, |cx| -> EntryFuture { Box::pin(pane_area_entry(cx)) })
        .optional()
        .replaces_guest();
    b.raw()
        .implement_async(&points::PANE_NUMBERS, LABEL, |cx| -> EntryFuture { Box::pin(numbers::pane_numbers_entry(cx)) })
        .optional()
        .replaces_guest();
}

/// Guest memory through the entry's context; a fault stops the game with
/// the address named, as the other typed entries do.
struct G<'a>(&'a Cx);

impl G<'_> {
    fn u32(&self, at: u32) -> u32 {
        crate::sim_vehicle::fault("pane break: read", at, self.0.read(|m| m.u32(at)))
    }
    fn u16(&self, at: u32) -> u16 {
        crate::sim_vehicle::fault("pane break: read", at, self.0.read(|m| m.u16(at)))
    }
    fn u8(&self, at: u32) -> u8 {
        crate::sim_vehicle::fault("pane break: read", at, self.0.read(|m| m.u8(at)))
    }
    fn f(&self, at: u32) -> f32 {
        f32::from_bits(self.u32(at))
    }
    fn put(&self, at: u32, words: &[u32]) {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        crate::sim_vehicle::fault("pane break: write", at, self.0.write(|m| m.write(at, &bytes)));
    }
    fn put_u8(&self, at: u32, v: u8) {
        crate::sim_vehicle::fault("pane break: write", at, self.0.write(|m| m.write(at, &[v])));
    }
    /// The material's breakable surface stays live across particle calls.
    fn pane(&self, handle: u32) -> Bsdt {
        let slot = guest_layout::tags::entry_layout::data_field(self.u32(TAGS), handle);
        Bsdt::at(self.u32(slot))
    }
}

/// The packet's damage tag (`[packet]`) from the typed store. Retail reads
/// its words at `[[0x4e3b44] + index * 16 + 8]` unchecked; a tag the store
/// does not hold as a `jpt!` is a gap, and the site does nothing.
fn damage_of(cx: &Cx, tag: u32, site: &str) -> Option<std::sync::Arc<Jpt>> {
    let damage = crate::tag_store::record::<Jpt>(cx, Datum(tag));
    if damage.is_none() {
        logging::gap!((), "{site}: the damage {tag:#010x} is no jpt! tag the store holds");
    }
    damage
}

fn add(a: f32, b: f32) -> f32 {
    Sse::new().add(a, b)
}
fn sub(a: f32, b: f32) -> f32 {
    Sse::new().sub(a, b)
}
fn mul(a: f32, b: f32) -> f32 {
    Sse::new().mul(a, b)
}
fn div(a: f32, b: f32) -> f32 {
    Sse::new().div(a, b)
}
/// `comiss a, b; ja`.
fn above(a: f32, b: f32) -> bool {
    Sse::new().above(a, b)
}

/// A frame below the entry `ESP`: `base` is retail's `ESP` in the body,
/// and a call made from it reserves down to there.
#[derive(Clone, Copy)]
struct Frame {
    entry: u32,
    base: u32,
}

impl Frame {
    fn at(&self, offset: u32) -> u32 {
        self.base.wrapping_add(offset)
    }
    fn below(&self, call: GuestCall) -> GuestCall {
        call.reserve(self.entry.wrapping_sub(self.base))
    }
}

/// The word the pane's bit is in: `0x183fc0` for the instance (none: the
/// structure).
fn mask_words(g: &G, instance: u32) -> u32 {
    let structure = g.u16(BSP_INDEX) as i16 as i32 as u32;
    let table = g.u32(GLASS);
    if instance == NONE {
        (structure << 5).wrapping_add(table).wrapping_add(1)
    } else {
        (structure << 10).wrapping_add(table).wrapping_add(instance).wrapping_add(0x201)
    }
}

/// `0x184000`: whether the pane is whole (index none: yes).
fn whole(g: &G, breakable: u32, instance: u32) -> bool {
    if breakable == NONE {
        return true;
    }
    let word = mask_words(g, instance).wrapping_add(((breakable as i32 >> 5) as u32).wrapping_mul(4));
    g.u32(word) & (1 << (breakable & 31)) != 0
}

/// The BSP header of the instance's definition (none: the structure's,
/// `[structure + 0x18]`), and the placement (0 for the structure).
fn header_of(g: &G, structure_header: u32, instance: u32) -> (u32, u32) {
    if instance == NONE {
        return (structure_header, 0);
    }
    let s = g.u32(STRUCTURE);
    let placement = g.u32(s + 0x144).wrapping_add(instance.wrapping_mul(0x58));
    let definition = g.u16(placement.wrapping_add(0x34)) as i16 as i32 as u32;
    (g.u32(s + 0x13c).wrapping_add(definition.wrapping_mul(0xc8)).wrapping_add(0x70), placement)
}

/// A geometry read that does not answer: a guest fault stops the game as
/// retail's would; a wide BSP's is a gap and the break goes no further.
fn unread(what: &str, e: Unread) {
    match e {
        Unread::Guest(f) => panic!("pane break: {what}: guest word {:#010x} does not read", f.addr),
        Unread::Wide { .. } => logging::gap!((), "pane break: {what}: {e}; the pane does not break or shatter"),
    }
}

/// The surface the break reads, and the seed it floods from: on a wide BSP
/// whose caller passed none, [`sim_collision_bridge::glass::WideGeo::seed`].
fn seed_surface(cx: &Cx, header: u32, breakable: u32, seed: u32) -> Option<(u32, i32)> {
    cx.read(|m| {
        let geo = match Geometry::of(m, header) {
            Ok(g) => g,
            Err(e) => {
                unread("the BSP", e);
                return None;
            }
        };
        let seed = match (&geo, seed) {
            (Geometry::Wide(w), NONE) => match w.seed(breakable, crate::sim_hit_readers::game_tick(m)) {
                Some(s) => s,
                None => {
                    logging::gap!((), "pane break: wide BSP {} has no surface of pane {breakable}; it does not break", w.id);
                    return None;
                }
            },
            _ => seed,
        };
        match geo.surface(seed) {
            Ok(s) => Some((seed, s.material)),
            Err(e) => {
                unread("the seed surface", e);
                None
            }
        }
    })
}

/// `0x184060 (instance: eax; breakable, packet, seed: stack; ret 0xc)`.
pub async fn pane_break_entry(cx: Cx) -> EntryResult {
    let entry = cx.entry();
    let call = Break { instance: entry.eax, breakable: cx.arg(0)?, packet: cx.arg(1)?, seed: cx.arg(2)? };
    pane_break(&cx, entry.esp, call).await;
    // Callers read no register back.
    Ok(Ret::new(0, 12))
}

/// One call of the break: `0x184060`'s arguments.
#[derive(Clone, Copy, Debug)]
pub struct Break {
    pub instance: u32,
    pub breakable: u32,
    pub packet: u32,
    pub seed: u32,
}

/// `0x184060`, entered at `esp` (its return address) from an entry whose
/// `ESP` is `cx`'s. Whether the pane broke.
pub(crate) async fn pane_break(cx: &Cx, esp: u32, call: Break) -> bool {
    let Break { instance, breakable, packet, seed } = call;
    let done = || false;
    let g = G(cx);
    let frame = Frame { entry: cx.entry().esp, base: esp.wrapping_sub(BREAK_FRAME) };

    let table = g.u32(GLASS);
    if g.u8(table) == 0 {
        return done();
    }
    let damage_tag = g.u32(packet);
    if damage_tag == NONE || !whole(&g, breakable, instance) {
        return done();
    }
    let s = g.u32(STRUCTURE);
    let (header, _) = header_of(&g, g.u32(s + 0x18), instance);
    // The shatter floods from the seed found; peers get the caller's word
    // as it came (`a87a0` below), `NONE` on a wide map.
    let caller_seed = seed;
    let Some((seed, material)) = seed_surface(cx, header, breakable, seed) else { return done() };
    let row = g.u32(s + 0x10).wrapping_add((material as u32).wrapping_mul(0x14));
    let global = u32::from(g.u16(row.wrapping_add(8)));
    let definition = callouts::call(cx, "pane break 188690", frame.below(GuestCall::new(MATERIAL).args([global]))).await.eax;
    let effect = g.u32(definition.wrapping_add(0x34));
    if effect == NONE {
        return done();
    }
    let pane = g.pane(effect);
    let health = g.f(pane.addr_of(Bsdt::MAXIMUM_VITALITY));
    if !above(health, g.f(ZERO)) {
        return done();
    }
    let Some(damage) = damage_of(cx, damage_tag, "pane break") else { return done() };

    // `0x259d0(lo, hi)` on the stream's word 0, then the packet's scale.
    let stream = g.u32(RANDOM);
    let next = sim_effects::random::next(g.u32(stream));
    g.put(stream, &[next]);
    let lo = damage.damage_upper_bound[0].to_bits();
    let mut fpu = Fpu::new();
    fpu.ld_int((next >> 16) as i32);
    fpu.op_mem(arith_op::MUL, g.u32(DRAW_SCALE));
    fpu.ld(damage.damage_upper_bound[1].to_bits());
    fpu.op_mem(arith_op::SUB, lo);
    fpu.op_pop(arith_op::MUL, 1);
    fpu.op_mem(arith_op::ADD, lo);
    let base = damage.damage_lower_bound.to_bits();
    fpu.op_mem(arith_op::SUB, base);
    fpu.op_mem(arith_op::MUL, g.u32(packet + 0x54));
    fpu.op_mem(arith_op::ADD, base);
    let amount = f32::from_bits(fpu.store(true));

    let call = GuestCall::new(DAMAGE_SCALE)
        .ecx(damage.general_damage.0)
        .edx(damage.specific_damage.0)
        .args([g.u32(definition + 0x10), g.u32(definition + 0x14)]);
    let scale = f32::from_bits(callouts::call(cx, "pane break d5bc0", frame.below(call)).await.xmm0 as u32);
    let ratio = div(mul(scale, amount), health);
    if g.u32(packet + 4) >> 8 & 1 != 0 {
        if !Sse::new().at_least(g.f(FORCED), health) {
            return done();
        }
    } else {
        // `0x259a0`, then `fld ratio; fcomip; jb`.
        let stream = g.u32(RANDOM);
        let next = sim_effects::random::next(g.u32(stream));
        g.put(stream, &[next]);
        let mut fpu = Fpu::new();
        fpu.ld_int((next >> 16) as i32);
        fpu.op_mem(arith_op::MUL, g.u32(DRAW_SCALE));
        fpu.ld(ratio.to_bits());
        let below = fpu.below();
        fpu.drop_top();
        if below {
            return done();
        }
    }

    let word = mask_words(&g, instance).wrapping_add(((breakable as i32 >> 5) as u32).wrapping_mul(4));
    g.put(word, &[g.u32(word) & !(1 << (breakable & 31))]);
    // `0x184440` is called with four arguments from the frame.
    let shatter_esp = frame.base.wrapping_sub(16 + 4);
    shatter(cx, shatter_esp, Shatter { instance, breakable, packet, seed }).await;
    g.put_u8(MONITOR_BYTE, 0);
    let call = GuestCall::new(MESSAGE).edx(packet).args([instance, breakable, caller_seed]);
    let message = callouts::call(cx, "pane break a87a0", frame.below(call)).await;
    // 0x1841fd reloads only edx. The notification reads the ecx left
    // by the message call as well as the preserved instance in esi.
    let notify = GuestCall::new(NOTIFY).ecx(message.ecx).edx(breakable).esi(instance);
    callouts::call(cx, "pane break a8ee0", frame.below(notify)).await;

    let s = g.u32(STRUCTURE);
    let count = g.u32(s + 0x20c) as i32;
    let rows = g.u32(s + 0x210);
    for i in 0..count.max(0) as u32 {
        let row = rows.wrapping_add(i * 0x20);
        let same = |o: u32| g.u16(row.wrapping_add(o)) as i16 as i32 as u32;
        if same(0) == instance && same(2) == breakable {
            callouts::call(cx, "pane break 1c55e0", frame.below(GuestCall::new(KEY_ROW).eax(row + 8))).await;
            break;
        }
    }
    true
}

/// `0x184250 (packet: stack; ret 4)`: area damage on glass.
pub async fn pane_area_entry(cx: Cx) -> EntryResult {
    let packet = cx.arg(0)?;
    pane_area(&cx, packet).await;
    // Callers read no register back.
    Ok(Ret::new(0, 4))
}

/// `0x184250`'s body. Retail's frame: `and esp, -16`, the locals, three
/// registers; the sphere and the hits' array are written where retail
/// writes them, as the shape's query reads them there.
async fn pane_area(cx: &Cx, packet: u32) {
    let g = G(cx);
    let entry = cx.entry().esp;
    let frame = Frame { entry, base: (entry.wrapping_sub(4) & !15).wrapping_sub(AREA_LOCALS + 12) };
    if g.u8(g.u32(GLASS)) == 0 {
        return;
    }
    let Some(damage) = damage_of(cx, g.u32(packet), "pane area") else { return };
    // `ucomiss; lahf; test ah, 0x44; jp`: on unless both are ordered zero.
    if damage.damage_upper_bound == [0.0; 2] {
        return;
    }
    let shape = g.u32(AREA_SHAPE);
    let radius = damage.radius[1].to_bits();
    g.put(frame.at(0x18), &[radius]);
    g.put_u8(frame.at(0x17), 0);
    let broke = if shape == 0 {
        wide_area(cx, &frame, packet, f32::from_bits(radius)).await
    } else {
        retail_area(cx, &frame, packet, shape, f32::from_bits(radius)).await
    };
    if broke {
        // `0x2e90a0(0)`.
        g.put_u8(MONITOR_BYTE, 0);
    }
}

/// The retail path: the shape's query (`[[shape] + 0x28]`) lists the key
/// rows the sphere meets, each whole pane of them takes the break, and the
/// list is freed if the query grew it.
async fn retail_area(cx: &Cx, frame: &Frame, packet: u32, shape: u32, radius: f32) -> bool {
    let g = G(cx);
    let at = |o: u32| g.u32(packet + o);
    g.put(frame.at(SPHERE), &[at(0x30), at(0x34), at(0x38), 0]);
    g.put(frame.at(HITS), &[frame.at(HITS_STORE), 0, 0x8000_0200]);
    callouts::call(cx, "pane area 53f50", frame.below(GuestCall::new(FPU_SAVE))).await;
    // `comiss 0, r; jbe`: a negative radius is 0, a NaN kept.
    let radius = if above(0.0, radius) { 0.0 } else { radius };
    g.put(frame.at(SPHERE + 12), &[radius.to_bits()]);
    let query = GuestCall::new(g.u32(g.u32(shape).wrapping_add(0x28))).ecx(shape).args([frame.at(SPHERE), frame.at(HITS)]);
    callouts::call(cx, "pane area shape query (virtual 28)", frame.below(query)).await;
    callouts::call(cx, "pane area 53f80", frame.below(GuestCall::new(FPU_RESTORE))).await;

    let mut broke = false;
    if g.u32(frame.at(HITS + 4)) as i32 > 0 {
        let rows = g.u32(STRUCTURE).wrapping_add(0x210);
        g.put(frame.at(0x18), &[0, rows]);
        loop {
            let i = g.u32(frame.at(0x18));
            let item = g.u32(g.u32(frame.at(HITS)).wrapping_add(i.wrapping_mul(4)));
            let row = g.u32(rows).wrapping_add(item << 5);
            let breakable = g.u16(row.wrapping_add(2)) as i16 as i32 as u32;
            let instance = g.u16(row) as i16 as i32 as u32;
            if whole(&g, breakable, instance) {
                let seed = g.u32(row.wrapping_add(4));
                // Three arguments and the return address below the frame.
                pane_break(cx, frame.base.wrapping_sub(16), Break { instance, breakable, packet, seed }).await;
                g.put_u8(frame.at(0x17), 1);
                broke = true;
            }
            let next = i.wrapping_add(1);
            g.put(frame.at(0x18), &[next]);
            if next as i32 >= g.u32(frame.at(HITS + 4)) as i32 {
                break;
            }
        }
    }
    let capacity = g.u32(frame.at(HITS + 8));
    if capacity as i32 >= 0 {
        let allocator = g.u32(ALLOCATOR);
        let free = GuestCall::new(g.u32(g.u32(allocator).wrapping_add(0x14))).ecx(allocator).args([
            g.u32(frame.at(HITS)),
            (capacity & 0x7fff_ffff) << 2,
            0x12,
        ]);
        callouts::call(cx, "pane area free (virtual 14)", frame.below(free)).await;
    }
    broke
}

/// A wide map has no second shape: the panes the sphere meets are found on
/// the wide structure BSP and each instance's BSP, structure first, then
/// the instances in order; per pane, its first breakable surface whose
/// polygon the sphere meets is the seed. Each whole one takes the break.
/// On a retail map with no shape, nothing breaks, as retail.
async fn wide_area(cx: &Cx, frame: &Frame, packet: u32, radius: f32) -> bool {
    let g = G(cx);
    let s = g.u32(STRUCTURE);
    let header = g.u32(s + 0x18);
    match WideGeo::named(header) {
        Ok(Some(_)) => {}
        Ok(None) => return false,
        Err(e) => {
            unread("the BSP", e);
            return false;
        }
    }
    let centre = [g.f(packet + 0x30), g.f(packet + 0x34), g.f(packet + 0x38)];
    let radius = if radius > 0.0 { radius } else { 0.0 };
    let mut bsps = vec![(NONE, header, 0)];
    for i in 0..(g.u32(s + 0x140) as i32).max(0) as u32 {
        let (h, p) = header_of(&g, header, i);
        bsps.push((i, h, p));
    }
    let mut panes = Vec::new();
    for (instance, header, placement) in bsps {
        let placement = if placement == 0 {
            None
        } else {
            match cx.read(|m| Placement::read(m, placement)) {
                Ok(p) => Some(p),
                Err(e) => {
                    unread("a placement", e);
                    continue;
                }
            }
        };
        let found = cx.read(|m| -> Result<Vec<(u32, u32)>, Stop> {
            let geo = Geometry::of(m, header).map_err(|e| Stop::Unread("the BSP", e))?;
            panes_near(&geo, placement.as_ref(), centre, radius)
        });
        match found {
            Ok(v) => panes.extend(v.into_iter().map(|(breakable, seed)| (instance, breakable, seed))),
            Err(Stop::Unread(what, e)) => unread(what, e),
            Err(Stop::Overrun(what)) => {
                logging::gap!((), "pane area: {what}; instance {instance:#x}'s panes take no area damage");
            }
        }
    }
    let mut broke = false;
    for (instance, breakable, seed) in panes {
        if whole(&g, breakable, instance) {
            pane_break(cx, frame.base.wrapping_sub(16), Break { instance, breakable, packet, seed }).await;
            broke = true;
        }
    }
    broke
}

/// The panes of `geo` a sphere meets, as `(breakable index, seed)`: per
/// pane, the first breakable surface whose polygon (its ring, placed) is
/// within `radius` of `centre` ([`polygon_distance2`]), as the second
/// shape's sphere query answers for that surface.
fn panes_near(geo: &dyn PaneGeometry, placement: Option<&Placement>, centre: [f32; 3], radius: f32) -> Result<Vec<(u32, u32)>, Stop> {
    let read = |what| move |e| Stop::Unread(what, e);
    let mut out: Vec<(u32, u32)> = Vec::new();
    for surface in 0..geo.surface_count().map_err(read("the surface count"))? {
        let s = geo.surface(surface).map_err(read("a surface"))?;
        let breakable = u32::from(s.breakable);
        if s.flags & BREAKABLE_FLAG == 0 || out.iter().any(|&(b, _)| b == breakable) {
            continue;
        }
        let mut ring: Vec<[f64; 3]> = Vec::new();
        let mut e = s.first_edge;
        for step in 0.. {
            if step == MAX_RING {
                return Err(Stop::Overrun("a ring of more than 4096 edges"));
            }
            let edge = geo.edge(e).map_err(read("an edge"))?;
            let side = usize::from(edge.surface[1] == surface);
            let p = geo.vertex(edge.vertex[side]).map_err(read("a vertex"))?.map(f32::from_bits);
            let p = placement.map_or(p, |t| t.point(p));
            ring.push(p.map(f64::from));
            e = edge.edge[side];
            if e == s.first_edge {
                break;
            }
        }
        let r = f64::from(radius);
        if polygon_distance2(&ring, centre.map(f64::from)) <= r * r {
            out.push((breakable, surface));
        }
    }
    Ok(out)
}

/// The squared distance from `p` to the convex polygon `ring`: to its plane
/// (Newell's normal) when `p`'s foot lies inside every edge, else to the
/// nearest edge. A ring with no area is its edges.
fn polygon_distance2(ring: &[[f64; 3]], p: [f64; 3]) -> f64 {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let Some(&first) = ring.first() else { return f64::INFINITY };
    let next = |i: usize| ring[(i + 1) % ring.len()];
    let mut n = [0.0; 3];
    for (i, &a) in ring.iter().enumerate() {
        let b = next(i);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let len = dot(n, n).sqrt();
    if len > 1e-12 && ring.len() >= 3 {
        let n = n.map(|v| v / len);
        let h = dot(sub(p, first), n);
        let foot = [p[0] - h * n[0], p[1] - h * n[1], p[2] - h * n[2]];
        if ring.iter().enumerate().all(|(i, &a)| dot(cross(sub(next(i), a), sub(foot, a)), n) >= 0.0) {
            return h * h;
        }
    }
    let mut best = f64::INFINITY;
    for (i, &a) in ring.iter().enumerate() {
        let ab = sub(next(i), a);
        let t = if dot(ab, ab) > 0.0 { (dot(sub(p, a), ab) / dot(ab, ab)).clamp(0.0, 1.0) } else { 0.0 };
        let d = sub(p, [a[0] + t * ab[0], a[1] + t * ab[1], a[2] + t * ab[2]]);
        best = best.min(dot(d, d));
    }
    best
}

/// The shatter's arguments.
#[derive(Clone, Copy, Debug)]
pub struct Shatter {
    pub instance: u32,
    pub breakable: u32,
    pub packet: u32,
    pub seed: u32,
}

/// One surface's polygon, in world space.
struct Polygon {
    /// The plane, flipped and placed (`nx, ny, nz, d`).
    plane: [f32; 4],
    points: Vec<[f32; 3]>,
    /// The points by the plane's two kept axes.
    ring: Vec<[u32; 2]>,
    /// The projection row (`axis * 2 + sign`) and its two axes.
    axes: [usize; 2],
}

/// The placement's matrix: scale `+0`, forward `+4`, left `+0x10`, up
/// `+0x1c`, position `+0x28`.
struct Placement([f32; 13]);

impl Placement {
    fn read(m: &dyn GuestMemory, at: u32) -> Result<Placement, Unread> {
        let mut w = [0.0; 13];
        for (i, v) in w.iter_mut().enumerate() {
            *v = f32::from_bits(m.u32(at.wrapping_add(4 * i as u32))?);
        }
        Ok(Placement(w))
    }

    fn m(&self, offset: u32) -> f32 {
        self.0[offset as usize / 4]
    }

    /// The plane, as `0x184672..0x184741` turns it.
    fn plane(&self, p: [f32; 4]) -> [f32; 4] {
        let m = |o| self.m(o);
        let [px, py, pz, pw] = p;
        let nx = add(add(mul(m(4), px), mul(m(0x1c), pz)), mul(m(0x10), py));
        let ny = add(add(mul(m(8), px), mul(m(0x20), pz)), mul(m(0x14), py));
        let nz = add(add(mul(m(0x18), py), mul(m(0xc), px)), mul(m(0x24), pz));
        let nw = add(add(add(mul(m(0x30), nz), mul(m(0x2c), ny)), mul(m(0), pw)), mul(m(0x28), nx));
        [nx, ny, nz, nw]
    }

    /// A vertex, as `0x18487e..0x184940` places it: scaled unless the
    /// scale is exactly one.
    fn point(&self, v: [f32; 3]) -> [f32; 3] {
        let m = |o| self.m(o);
        let scale = m(0);
        let [x, y, z] =
            if Sse::new().differs(scale, f32::from_bits(0x3f80_0000)) { [mul(scale, v[0]), mul(scale, v[1]), mul(scale, v[2])] } else { v };
        [
            add(add(add(mul(m(0x1c), z), mul(m(0x10), y)), mul(m(4), x)), m(0x28)),
            add(add(add(mul(m(0x20), z), mul(m(0x14), y)), mul(m(8), x)), m(0x2c)),
            add(add(add(mul(m(0x24), z), mul(m(0x18), y)), mul(m(0xc), x)), m(0x30)),
        ]
    }
}

/// Why a polygon was not built.
enum Stop {
    Unread(&'static str, Unread),
    Overrun(&'static str),
}

/// `|x|` as `fld; fabs; fstp dword` leaves it.
fn x87_abs(x: f32) -> f32 {
    let mut f = Fpu::new();
    f.ld(x.to_bits());
    f.abs();
    f32::from_bits(f.store(true))
}

/// Surface `surface`'s polygon (`0x1845a1..0x1849dd`), and the flood: each
/// neighbour across an edge with the pane's index and material that is
/// not yet listed goes on `list`.
fn polygon(
    geo: &dyn PaneGeometry,
    m: &dyn GuestMemory,
    surface: u32,
    placement: Option<&Placement>,
    pane: (u32, i32),
    list: &mut Vec<u32>,
) -> Result<Polygon, Stop> {
    let read = |what| move |e| Stop::Unread(what, e);
    let s = geo.surface(surface).map_err(read("a surface"))?;
    let p = geo.plane(s.plane).map_err(read("a plane"))?.map(f32::from_bits);
    let p = if s.flipped { p.map(|w| sub(0.0, w)) } else { p };
    let plane = match placement {
        Some(t) => t.plane(p),
        None => p,
    };

    // The axis the plane faces most along (x87 `fabs`; ties to z, then y).
    let [ax, ay, az] = [x87_abs(plane[0]), x87_abs(plane[1]), x87_abs(plane[2])];
    let mut fpu = Fpu::new();
    fpu.ld(ay.to_bits());
    fpu.ld(az.to_bits());
    let z_below_y = fpu.below();
    fpu.drop_top();
    let axis = if !z_below_y && !Sse::new().below(az, ax) {
        2
    } else if !Sse::new().below(ay, ax) {
        1
    } else {
        0
    };
    let sign = usize::from(above(plane[axis], 0.0));
    let row = AXES + 6 * (axis * 2 + sign) as u32;
    let kept = |o: u32| -> Result<usize, Stop> {
        let a = m.u16(row + o).map_err(|e| Stop::Unread("the projection row", Unread::Guest(e)))? as i16;
        usize::try_from(a).ok().filter(|&a| a < 3).ok_or(Stop::Overrun("a projection row's axis"))
    };
    let axes = [kept(0)?, kept(2)?];

    let first = s.first_edge;
    let mut e = first;
    let mut points = Vec::new();
    let mut ring = Vec::new();
    loop {
        let edge = geo.edge(e).map_err(read("an edge"))?;
        let side = usize::from(edge.surface[1] == surface);
        let point = geo.vertex(edge.vertex[side]).map_err(read("a vertex"))?.map(f32::from_bits);
        let point = match placement {
            Some(t) => t.point(point),
            None => point,
        };
        if points.len() == MAX_VERTICES {
            return Err(Stop::Overrun("a polygon of more than eight vertices"));
        }
        ring.push([point[axes[0]].to_bits(), point[axes[1]].to_bits()]);
        points.push(point);
        let neighbour = edge.surface[1 - side];
        if !list.contains(&neighbour) && neighbour != NONE {
            let n = geo.surface(neighbour).map_err(read("a neighbour"))?;
            if u32::from(n.breakable) == pane.0 && n.material == pane.1 {
                if list.len() == MAX_FLOOD {
                    return Err(Stop::Overrun("a flood of more than 1021 surfaces"));
                }
                list.push(neighbour);
            }
        }
        e = edge.edge[side];
        if e == first {
            break;
        }
    }
    if points.len() < 2 {
        return Err(Stop::Overrun("a polygon of fewer than two vertices"));
    }
    Ok(Polygon { plane, points, ring, axes })
}

/// `[lo, hi]` as `0x184ec8..` clamps a cell index.
fn clamp_cell(x: f32, lo: f32, hi: f32) -> f32 {
    if above(lo, x) {
        lo
    } else if above(x, hi) {
        hi
    } else {
        x
    }
}

/// `cvttss2si`, then one less for a negative value with a fraction: the
/// floor, as `0x184fc5..0x184fe1` takes it (NaN and out of range give the
/// integer indefinite).
fn floor_cell(x: f32) -> i32 {
    let t = if x.is_nan() || x >= 2_147_483_648.0 || x < -2_147_483_648.0 { i32::MIN } else { x as i32 };
    let back = t as f32;
    let fraction = back != x || x.is_nan();
    t.wrapping_sub(i32::from(fraction && x < 0.0))
}

/// `[0, 1]` as `0x185386..` clamps a falloff.
fn clamp_unit(x: f32) -> f32 {
    if above(0.0, x) {
        0.0
    } else if above(x, 1.0) {
        1.0
    } else {
        x
    }
}

/// `pow(base, exponent)` through `0x372d48`, stored as an `f32`.
async fn pow(cx: &Cx, frame: &Frame, base: f32, exponent: f32) -> f32 {
    let call = GuestCall::new(POW).st(f80_from_f32(base)).st(f80_from_f32(exponent));
    let r = callouts::call(cx, "pane shatter pow 372d48", frame.below(call)).await;
    let st0 = r.st0.unwrap_or_else(|| panic!("pane shatter: pow 372d48 left nothing in st(0)"));
    let mut f = Fpu::new();
    f.ld_f80(st0);
    f32::from_bits(f.store(true))
}

/// `0x184440 (instance, breakable, packet, seed; ret 0x10)`, entered at
/// `esp` from an entry whose `ESP` is `cx`'s.
pub(crate) async fn shatter(cx: &Cx, esp: u32, a: Shatter) {
    let frame = Frame {
        entry: cx.entry().esp,
        base: (esp.wrapping_sub(4) & !7).wrapping_sub(SHATTER_LOCALS + 12),
    };
    let g = G(cx);
    if g.u8(SHATTER_ON) == 0 {
        return;
    }
    let (header, placement) = header_of(&g, g.u32(STRUCTURE_BSP), a.instance);
    let placement = if placement == 0 {
        None
    } else {
        match cx.read(|m| Placement::read(m, placement)) {
            Ok(p) => Some(p),
            Err(e) => return unread("the placement", e),
        }
    };
    let Some((_, material)) = seed_surface(cx, header, a.breakable, a.seed) else { return };
    let s = g.u32(STRUCTURE);
    let global = g.u16(g.u32(s + 0x10).wrapping_add((material as u32).wrapping_mul(0x14)).wrapping_add(8));
    let mut definition = 0;
    if global != 0xffff && (global as i16) >= 0 {
        let globals = g.u32(GLOBALS);
        if i32::from(global as i16) < g.u32(globals + 0x150) as i32 {
            definition = g.u32(globals + 0x154).wrapping_add(u32::from(global) * 0xb4);
        }
    }
    let effect = g.u32(definition.wrapping_add(0x34));
    if effect == NONE {
        return;
    }
    let pane = g.pane(effect);
    let (big, small) = (g.f(BIG), g.f(SMALL));
    // min x, max x, min y, max y, min z, max z.
    let mut world = [big, small, big, small, big, small];
    let eps = g.u32(EPSILON);
    let one = g.f(ONE);
    let packet = a.packet;
    let at = |o: u32| g.f(packet + o);

    let mut list = vec![a.seed];
    let mut next = 0usize;
    while next < list.len() {
        let surface = list[next];
        next += 1;
        let built = cx.read(|m| -> Result<Polygon, Stop> {
            let geo = Geometry::of(m, header).map_err(|e| Stop::Unread("the BSP", e))?;
            polygon(&geo, m, surface, placement.as_ref(), (a.breakable, material), &mut list)
        });
        let poly = match built {
            Ok(p) => p,
            Err(Stop::Unread(what, e)) => return unread(what, e),
            Err(Stop::Overrun(what)) => {
                logging::gap!((), "pane shatter: {what} would overrun retail's frame; the pane shatters no further");
                return;
            }
        };
        let [nx, ny, nz, nw] = poly.plane;

        // The origin: the packet's point on the plane for the seed, else
        // the first vertex.
        let origin = if surface == a.seed {
            let d = sub(add(add(mul(at(0x38), nz), mul(at(0x34), ny)), mul(nx, at(0x30))), nw);
            let t = sub(0.0, d);
            [add(mul(t, nx), at(0x30)), add(mul(ny, t), at(0x34)), add(mul(nz, t), at(0x38))]
        } else {
            poly.points[0]
        };

        // `u`, the first edge's direction (x87), normalised unless short.
        let [v0, v1] = [poly.points[0], poly.points[1]];
        let mut fpu = Fpu::new();
        let part = |fpu: &mut Fpu, i: usize| {
            fpu.ld(v1[i].to_bits());
            fpu.op_mem(arith_op::SUB, v0[i].to_bits());
        };
        part(&mut fpu, 0);
        let ux = fpu.store(true);
        part(&mut fpu, 1);
        let uy = fpu.store(true);
        part(&mut fpu, 2);
        let uz = fpu.store(false);
        fpu.op_mem(arith_op::MUL, uz);
        fpu.ld(uy);
        fpu.op_mem(arith_op::MUL, uy);
        fpu.faddp();
        fpu.ld(ux);
        fpu.op_mem(arith_op::MUL, ux);
        fpu.faddp();
        fpu.sqrt();
        let length = f32::from_bits(fpu.store(false));
        fpu.abs();
        fpu.ld(eps);
        let short = fpu.above();
        fpu.drop_top();
        let [mut ux, mut uy, mut uz] = [ux, uy, uz].map(f32::from_bits);
        if !short {
            let inv = div(one, length);
            ux = mul(inv, ux);
            uy = mul(uy, inv);
            uz = mul(uz, inv);
        }
        let vx = sub(mul(uz, ny), mul(uy, nz));
        let vy = sub(mul(nz, ux), mul(uz, nx));
        let vz = sub(mul(uy, nx), mul(ny, ux));
        let [ox, oy, oz] = origin;
        let du = add(add(mul(uz, oz), mul(uy, oy)), mul(ux, ox));
        let dv = add(add(mul(vz, oz), mul(vy, oy)), mul(vx, ox));

        // The polygon's bounds in (u, v), and the panes' in the world.
        let mut local = [big, small, big, small];
        for &[x, y, z] in &poly.points {
            let pu = sub(add(add(mul(uz, z), mul(uy, y)), mul(x, ux)), du);
            let pv = sub(add(add(mul(vz, z), mul(vy, y)), mul(x, vx)), dv);
            if above(local[0], pu) {
                local[0] = pu;
            }
            if above(pu, local[1]) {
                local[1] = pu;
            }
            if above(local[2], pv) {
                local[2] = pv;
            }
            if above(pv, local[3]) {
                local[3] = pv;
            }
            for (i, c) in [x, y, z].into_iter().enumerate() {
                if above(world[2 * i], c) {
                    world[2 * i] = c;
                }
                if above(c, world[2 * i + 1]) {
                    world[2 * i + 1] = c;
                }
            }
        }

        // Each effect entry of the pane: a system, and a shard per cell.
        let entries = g.u32(pane.addr_of(Bsdt::PARTICLE_EFFECTS));
        for j in 0..(g.u32(pane.addr_of(Bsdt::PARTICLE_EFFECTS_COUNT)) as i32).max(0) as u32 {
            let entry = BsdtParticleEffects::at(entries.wrapping_add(j * BsdtParticleEffects::SIZE));
            let tag = g.u32(entry.addr_of(BsdtParticleEffects::PARTICLE));
            if tag == NONE {
                continue;
            }
            let class = g.u32(g.u32(TAGS).wrapping_add((tag as u16 as i16 as i32 as u32).wrapping_mul(guest_layout::TagEntry::SIZE)));
            let object = match class {
                PRTM => PRTM_OBJECT,
                PRT3 => PRT3_OBJECT,
                _ => continue,
            };
            let table = g.u32(object);
            let target = g.u32(table + 0x50);
            let call = GuestCall::new(target).eax(tag).ecx(object).edx(table).args([tag]);
            callouts::call(cx, "pane shatter particle tag (virtual 50)", frame.below(call)).await;
            if g.u32(entry.addr_of(BsdtParticleEffects::EMITTERS_COUNT)) as i32 <= 0 {
                continue;
            }
            let call = GuestCall::new(SYSTEM_NEW).edi(entry.addr).args([NONE, g.u32(definition + 0x34), j, NONE]);
            let system = callouts::call(cx, "pane shatter 173fd0", frame.below(call)).await.eax;
            if system == NONE {
                continue;
            }
            let record = g.u32(g.u32(SYSTEMS) + 0x44).wrapping_add((system & 0xffff) * 0x54);
            // 0x184e57 reads the pane (esi). The same offset on the
            // particle effect (edi) is its LOD fade width.
            let mut spacing = g.f(pane.addr_of(Bsdt::PARTICLE_DENSITY));
            {
                let mut f = Fpu::new();
                f.ld(spacing.to_bits());
                f.abs();
                f.ld(eps);
                let tiny = f.above();
                f.drop_top();
                if tiny {
                    spacing = g.f(SPACING);
                }
            }
            let call = GuestCall::new(SYSTEM_PLACE).ecx(record).args([packet + 0x1c]);
            callouts::call(cx, "pane shatter 175180", frame.below(call)).await;

            // The cells: `[umin, umax] x [vmin, vmax]` over the spacing.
            let cells = if Sse::new().differs(spacing, 0.0) {
                let inv = div(one, spacing);
                let (lo, hi) = (g.f(CELL_LOW), g.f(CELL_HIGH));
                let u0 = engine::shadow_constants::ceiling(clamp_cell(mul(inv, local[0]), lo, hi).to_bits()) as i16;
                let v0 = engine::shadow_constants::ceiling(clamp_cell(mul(inv, local[2]), lo, hi).to_bits()) as i16;
                let u1 = floor_cell(clamp_cell(mul(inv, local[1]), lo, hi)) as i16;
                let v1 = floor_cell(clamp_cell(mul(inv, local[3]), lo, hi)) as i16;
                if v0 > v1 {
                    continue;
                }
                [u0, u1, v0, v1]
            } else if surface == a.seed {
                [0; 4]
            } else {
                continue;
            };
            let [u0, u1, v0, v1] = cells;
            let rows = (v1 as u16).wrapping_sub(v0 as u16).wrapping_add(1);
            let mut stream = g.u32(RANDOM);
            for r in 0..u32::from(rows) {
                if u0 > u1 {
                    continue;
                }
                let row = i32::from(v0).wrapping_add(r as i32) as f32;
                let cols = (u1 as u16).wrapping_sub(u0 as u16).wrapping_add(1);
                for c in 0..u32::from(cols) {
                    let col = i32::from(u0).wrapping_add(c as i32) as f32;
                    let mut draws = [0; 2];
                    for d in &mut draws {
                        let next = sim_effects::random::next(g.u32(stream + 4));
                        g.put(stream + 4, &[next]);
                        let mut f = Fpu::new();
                        f.ld_int((next >> 16) as i32);
                        f.op_mem(arith_op::MUL, g.u32(DRAW_SCALE));
                        f.op_mem(arith_op::MUL, g.u32(JITTER_SCALE));
                        f.op_mem(arith_op::SUB, g.u32(JITTER_OFFSET));
                        *d = f.store(true);
                    }
                    let [ju, jv] = draws.map(f32::from_bits);
                    let du = mul(add(col, ju), spacing);
                    let x1 = add(mul(du, ux), origin[0]);
                    let x2 = add(mul(uy, du), origin[1]);
                    let x3 = add(mul(uz, du), origin[2]);
                    let dv = mul(add(row, jv), spacing);
                    let position = [add(mul(dv, vx), x1), add(mul(vy, dv), x2), add(mul(vz, dv), x3)];
                    let point = [position[poly.axes[0]].to_bits(), position[poly.axes[1]].to_bits()];
                    if !inside(&mut Fp::guest(0x1f80), &poly.ring, point) {
                        continue;
                    }
                    let velocity = shard_velocity(cx, &g, &frame, packet, position, eps).await;
                    g.put(frame.at(POSITION), &position.map(f32::to_bits));
                    g.put(frame.at(VELOCITY), &velocity.map(f32::to_bits));
                    // 0x1854cd..0x1854df pushes ecx, edx and eax and leaves
                    // the particle system record live in eax at the call.
                    let call = GuestCall::new(PARTICLE)
                        .eax(record)
                        .args([record, frame.at(POSITION), frame.at(VELOCITY)]);
                    callouts::call(cx, "pane shatter 175430", frame.below(call)).await;
                    stream = g.u32(RANDOM);
                }
            }
        }
    }

    // The sound, at the centre of the panes' bounds.
    let sound = g.u32(pane.addr_of(Bsdt::SOUND));
    if sound == NONE {
        return;
    }
    let half = g.f(HALF);
    let centre = [0, 2, 4].map(|i| mul(add(world[i + 1], world[i]), half).to_bits());
    let pick = callouts::call(cx, "pane shatter 188dd0", frame.below(GuestCall::new(SOUND_PICK).eax(g.u32(SOUND_WORD)))).await.eax;
    let start = g.u32(START_VELOCITY);
    let record = [
        centre[0],
        centre[1],
        centre[2],
        pick,
        g.u32(start),
        g.u32(start + 4),
        g.u32(start + 8),
        g.u32(packet + 0x1c),
        g.u32(packet + 0x20),
    ];
    g.put(frame.at(SOUND_RECORD), &record);
    let call = GuestCall::new(SOUND).edx(frame.at(SOUND_RECORD)).xmm0(u128::from(g.u32(ONE))).args([sound]);
    callouts::call(cx, "pane shatter 1895f0", frame.below(call)).await;
}

/// A shard's velocity (`0x185266..0x1854c7`): from the start vector, out
/// from the packet's point by the damage's falloff, along the packet's
/// direction by its second.
async fn shard_velocity(cx: &Cx, g: &G<'_>, frame: &Frame, packet: u32, position: [f32; 3], eps: u32) -> [f32; 3] {
    let at = |o: u32| g.u32(packet + o);
    let mut fpu = Fpu::new();
    fpu.ld(position[0].to_bits());
    fpu.op_mem(arith_op::SUB, at(0x30));
    let dx = fpu.store(true);
    fpu.ld(position[1].to_bits());
    fpu.op_mem(arith_op::SUB, at(0x34));
    let dy = fpu.store(true);
    fpu.ld(position[2].to_bits());
    fpu.op_mem(arith_op::SUB, at(0x38));
    let dz = fpu.store(false);
    fpu.op_mem(arith_op::MUL, dz);
    fpu.ld(dy);
    fpu.op_mem(arith_op::MUL, dy);
    fpu.faddp();
    fpu.ld(dx);
    fpu.op_mem(arith_op::MUL, dx);
    fpu.faddp();
    fpu.sqrt();
    let length = fpu.store(false);
    fpu.abs();
    fpu.ld(eps);
    let short = fpu.above();
    fpu.drop_top();

    let start = g.u32(START_VELOCITY);
    let mut velocity = [g.f(start), g.f(start + 4), g.f(start + 8)];
    // The damage's forward and outward falloff (`+b0`..`+c4`); `pane_break` has read the tag already.
    let Some(d) = damage_of(cx, g.u32(packet), "pane shard velocity") else { return velocity };
    let one = g.f(ONE);
    let [mut dx, mut dy, mut dz] = [dx, dy, dz].map(f32::from_bits);
    let distance = if short {
        0.0
    } else {
        let length = f32::from_bits(length);
        let inv = div(one, length);
        dx = mul(inv, dx);
        dy = mul(dy, inv);
        dz = mul(dz, inv);
        length
    };
    let radius = d.outward_radius;
    if above(radius, 0.0) {
        let mut k = clamp_unit(sub(one, div(distance, radius)));
        let exponent = d.outward_exponent;
        if Sse::new().differs(exponent, 0.0) {
            k = pow(cx, frame, k, exponent).await;
        }
        let k = mul(d.outward_velocity, k);
        velocity = [add(mul(k, dx), velocity[0]), add(mul(dy, k), velocity[1]), add(mul(dz, k), velocity[2])];
    }
    let reach = d.forward_radius;
    if above(reach, 0.0) {
        let mut k = clamp_unit(sub(one, div(distance, reach)));
        let exponent = d.forward_exponent;
        if Sse::new().differs(exponent, 0.0) {
            k = pow(cx, frame, k, exponent).await;
        }
        let k = mul(d.forward_velocity, k);
        velocity = [
            add(mul(f32::from_bits(at(0x3c)), k), velocity[0]),
            add(mul(f32::from_bits(at(0x40)), k), velocity[1]),
            add(mul(f32::from_bits(at(0x44)), k), velocity[2]),
        ];
    }
    velocity
}
