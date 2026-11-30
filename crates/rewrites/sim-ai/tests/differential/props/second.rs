//! Differential cases for `props::second` (`25fb60` to `260160`, `260530`): a context block, a candidate
//! block and the candidate's position record are the guest's own memory, seeded as raw blocks.

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::Args;

use crate::seed::{self, CHAR, NONE};

/// The context (`0x700` bytes), the candidate array (four `0x78` candidates) and the position record the first
/// candidate names.
const CTX: u32 = RAW_BASE + 0x100;
const CAND: u32 = RAW_BASE + 0x1000;
const POINT: u32 = RAW_BASE + 0x2000;
/// The structure bsp (`[0x4e0348]`) and the block its `+0xc8` names.
const BSP_PTR: u32 = 0x004e_0348;
const BSP_AT: u32 = RAW_BASE + 0x3000;
const BLOCK: u32 = RAW_BASE + 0x3100;
/// The candidate array's base (`[0x51eca0]`).
const ARRAY_PTR: u32 = 0x0051_eca0;

fn f32b(v: f32) -> [u8; 4] {
    v.to_le_bytes()
}

fn put(b: &mut [u8], at: usize, v: &[u8]) {
    b[at..at + v.len()].copy_from_slice(v);
}

fn word(f: &mut Fixture, at: u32, v: u32) {
    f.raw.push((at, v.to_le_bytes().to_vec()));
}

/// An actor in slot 0; the context and the candidates; the position record (sector none, index 1).
fn scene(f: &mut Fixture, ctx: &[(usize, &[u8])], cand: &[(usize, &[u8])]) {
    seed::actor(f, NONE, CHAR);
    let mut c = vec![0u8; 0x700];
    for &(o, v) in ctx {
        put(&mut c, o, v);
    }
    f.raw.push((CTX, c));
    let mut k = vec![0u8; 0x78 * 4];
    put(&mut k, 0, &POINT.to_le_bytes());
    put(&mut k, 0x4c, &[1]);
    for &(o, v) in cand {
        put(&mut k, o, v);
    }
    f.raw.push((CAND, k));
    let mut p = vec![0u8; 0x20];
    put(&mut p, 0xc, &0xffffu16.to_le_bytes());
    put(&mut p, 0x14, &1u32.to_le_bytes());
    f.raw.push((POINT, p));
    word(f, BSP_PTR, BSP_AT);
    word(f, BSP_AT + 0xc4, 1);
    word(f, BSP_AT + 0xc8, BLOCK);
    word(f, BLOCK, 4);
    word(f, ARRAY_PTR, CAND);
}

macro_rules! scenes {
    ($($name:ident: ctx [$(($co:expr, $cv:expr)),* $(,)?], cand [$(($ko:expr, $kv:expr)),* $(,)?];)*) => {
        $(fn $name(f: &mut Fixture) {
            scene(f, &[$(($co, &$cv)),*], &[$(($ko, &$kv)),*]);
        })*
    };
}

scenes! {
    // The callbacks' contexts: `+0x618` the byte they test, the candidate's kind word at `+8`.
    ctx_off: ctx [], cand [(8, 2i16.to_le_bytes())];
    ctx_on_kind0: ctx [(0x618, [1u8])], cand [(8, 0i16.to_le_bytes())];
    ctx_on_kind1: ctx [(0x618, [1u8])], cand [(8, 1i16.to_le_bytes())];
    ctx_on_kind2: ctx [(0x618, [1u8])], cand [(8, 2i16.to_le_bytes())];
    ctx_on_kind3: ctx [(0x618, [1u8])], cand [(8, 3i16.to_le_bytes())];
    ctx_on_kind4: ctx [(0x618, [1u8])], cand [(8, 4i16.to_le_bytes())];
    ctx_on_kind9: ctx [(0x618, [1u8])], cand [(8, 9i16.to_le_bytes())];
    ctx_on_kind2_sight: ctx [(0x618, [1u8])], cand [(8, 2i16.to_le_bytes()), (0x58, [1u8])];
    ctx_on_kind0_held: ctx [(0x618, [1u8]), (0x14, [1u8])], cand [(8, 0i16.to_le_bytes())];
    ctx_on_kind1_bit: ctx [(0x618, [1u8])], cand [(8, 1i16.to_le_bytes())];
    ctx_flag_kind0: ctx [(0x618, [1u8]), (0x644, [1u8])], cand [(8, 0i16.to_le_bytes())];
    ctx_flag_kind1: ctx [(0x618, [1u8]), (0x644, [1u8])], cand [(8, 1i16.to_le_bytes())];
    ctx_flag_kind2: ctx [(0x618, [1u8]), (0x644, [1u8])], cand [(8, 2i16.to_le_bytes())];
    ctx_reach_far: ctx [(0x618, [1u8]), (0x61c, f32b(12.5))], cand [(8, 2i16.to_le_bytes()), (0x30, f32b(30.0))];
    ctx_reach_near: ctx [(0x618, [1u8]), (0x61c, f32b(12.5))], cand [(8, 2i16.to_le_bytes()), (0x30, f32b(20.0))];
    ctx_reach_negative: ctx [(0x618, [1u8]), (0x61c, f32b(1.0))], cand [(8, 2i16.to_le_bytes()), (0x30, f32b(0.0))];
    // The look: the sight byte `+0x56`, and the byte pairs that stand for it.
    sight: ctx [(0x56, [1u8])], cand [(8, 0i16.to_le_bytes()), (0x4c, [0u8])];
    sight_none: ctx [(0x56, [1u8])], cand [];
    sight_pair_58_clear: ctx [(0x58, [1u8])], cand [];
    sight_pair_5a: ctx [(0x5a, [1u8])], cand [(0x58, [1u8]), (0x4c, [0u8])];
    nothing_asked: ctx [], cand [];
    // `25fc30`: the stamp and its share.
    stamp_context_byte: ctx [(0x11, [1u8])], cand [];
    stamp_dropped: ctx [], cand [(8, 0i16.to_le_bytes())];
    stamp_dropped_held: ctx [(0x14, [1u8])], cand [(8, 0i16.to_le_bytes())];
    stamp_none_pays: ctx [(0x10, [1u8])], cand [(8, 1i16.to_le_bytes())];
    stamp_none_free: ctx [], cand [(8, 1i16.to_le_bytes())];
    stamp_old_float: ctx [(0x10, [1u8])], cand [(8, 0i16.to_le_bytes()), (0x18, f32b(7.0))];
    // The tables: a kind byte at the context's `+0`.
    kind5: ctx [(0, [5u8])], cand [(8, 0i16.to_le_bytes())];
    kind4: ctx [(0, [4u8])], cand [(8, 0i16.to_le_bytes())];
    kind7: ctx [(0, [7u8]), (0x618, [1u8])], cand [(8, 0i16.to_le_bytes())];
    kind1_none_dropped: ctx [(0, [1u8])], cand [(8, 0i16.to_le_bytes())];
    // The sort: three candidates of different bytes and scores.
    sort: ctx [], cand [(0x54, f32b(3.0)), (0x78 + 0x4c, [1u8]), (0x78 + 0x4d, [1u8]), (0x78 + 0x54, f32b(1.0)), (0xf0 + 0x4c, [1u8]), (0xf0 + 0x54, f32b(2.0))];
    // `260530`.
    near: ctx [(0x620, f32b(1.0)), (0x624, f32b(2.0)), (0x628, f32b(3.0)), (0x54, [1u8])], cand [(0xc, f32b(4.0)), (0x10, f32b(2.0)), (0x14, f32b(5.0))];
    near_unstored: ctx [(0x620, f32b(1.0)), (0x624, f32b(2.0)), (0x628, f32b(3.0))], cand [(0xc, f32b(4.0)), (0x10, f32b(2.0)), (0x14, f32b(5.0))];
    far: ctx [], cand [(0xc, f32b(30.0)), (0x28, f32b(7.0))];
    on_the_origin: ctx [(0x620, f32b(1.0)), (0x624, f32b(2.0)), (0x628, f32b(3.0))], cand [(0xc, f32b(1.0)), (0x10, f32b(2.0)), (0x14, f32b(3.0)), (0x28, f32b(9.0))];
    // `260160`: the bound on the position's index.
    rate_kind4: ctx [(0, [4u8])], cand [(0x54, f32b(9.0))];
    rate_sight_skips_bound: ctx [(0, [4u8]), (0x56, [1u8])], cand [];
}

/// The search block `[0x4f55d0]` names (its byte `+3` is set by `260670`) and the byte the search clears.
const SEARCH_BLOCK_PTR: u32 = 0x004f_55d0;
const SEARCH_BLOCK: u32 = RAW_BASE + 0x4000;
const FLAG: u32 = RAW_BASE + 0x4100;

/// The actor in slot 0, with `+0x30` (the squad) none.
fn no_squad(f: &mut Fixture) {
    scene(f, &[], &[]);
    let h = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(h).expect("live").bytes[0x30..0x34].copy_from_slice(&NONE.to_le_bytes());
}

/// The actor in slot 0, with its byte `+7` set.
fn byte_seven(f: &mut Fixture) {
    scene(f, &[], &[]);
    let h = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(h).expect("live").bytes[7] = 1;
}

/// A search with no candidates: the search block and the flag byte (set) are in memory.
fn no_candidates(f: &mut Fixture) {
    scene(f, &[], &[]);
    word(f, SEARCH_BLOCK_PTR, SEARCH_BLOCK);
    f.raw.push((SEARCH_BLOCK, vec![0u8; 16]));
    f.raw.push((FLAG, vec![9u8; 4]));
}

/// The handle of the actor in slot 0 of `seed`.
fn first(seed: fn(&mut Fixture)) -> u32 {
    let mut f = Fixture::new();
    seed(&mut f);
    f.ai.actors.handle_at(0).expect("seeded").raw()
}

fn callback(ctx: u32, cand: u32) -> Args {
    Args::none().with_stack(0, 0).with_stack(1, ctx).with_stack(2, cand)
}

fn table(ctx: u32, cand: u32) -> Args {
    use sim_ai::entry::Reg;
    Args::none().with_reg(Reg::Edi, ctx).with_reg(Reg::Ebx, cand).with_stack(0, 0)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    use sim_ai::entry::Reg;
    vec![
        sim_ai::case!(0x25fb60, "no look asked of a plain context", seed: nothing_asked, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fb60, "a sight context with no candidate pays", seed: sight_none, args: callback(CTX, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x25fb60, "a sight context, an invalid candidate", seed: sight, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fb60, "the sight pair 58, the candidate's 59 clear", seed: sight_pair_58_clear, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fb60, "the sight pair 5a with no candidate", seed: sight_pair_5a, args: callback(CTX, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x25fb60, "the sight pair 5a, an invalid candidate", seed: sight_pair_5a, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fc30, "no candidate", seed: nothing_asked, args: callback(CTX, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x25fc30, "the context's byte 11 answers the valid byte", seed: stamp_context_byte, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fc30, "a stamped candidate is dropped", seed: stamp_dropped, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fc30, "a stamped candidate the context holds", seed: stamp_dropped_held, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fc30, "an unstamped candidate pays 15", seed: stamp_none_pays, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fc30, "an unstamped candidate, the byte clear", seed: stamp_none_free, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fc30, "a kind-0 candidate with an old float", seed: stamp_old_float, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "the context's byte clear", seed: ctx_off, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "no candidate", seed: ctx_on_kind0, args: callback(CTX, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "kind 0, sight byte clear: dropped", seed: ctx_on_kind0, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "kind 0, dropped but held", seed: ctx_on_kind0_held, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "kind 1, position without the bit", seed: ctx_on_kind1_bit, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "kind 2, sight byte clear", seed: ctx_on_kind2, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "kind 2, sight byte set", seed: ctx_on_kind2_sight, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "kind 3", seed: ctx_on_kind3, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "kind 4", seed: ctx_on_kind4, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fd50, "a kind past the table", seed: ctx_on_kind9, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fe50, "the context's byte clear", seed: ctx_off, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fe50, "no candidate", seed: ctx_on_kind0, args: callback(CTX, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x25fe50, "kind 0", seed: ctx_on_kind0, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fe50, "kind 1", seed: ctx_on_kind1, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fe50, "kind 3", seed: ctx_on_kind3, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fe50, "kind 4", seed: ctx_on_kind4, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fe50, "a kind past the table", seed: ctx_on_kind9, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fee0, "the context's byte clear", seed: ctx_off, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fee0, "no candidate", seed: ctx_on_kind0, args: callback(CTX, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x25fee0, "kind 0", seed: ctx_on_kind0, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fee0, "kind 1", seed: ctx_on_kind1, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fee0, "another kind, out of reach", seed: ctx_reach_far, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fee0, "another kind, in reach", seed: ctx_reach_near, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25fee0, "another kind, a negative reach", seed: ctx_reach_negative, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "the context's byte clear", seed: ctx_off, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "no candidate, flag clear", seed: ctx_on_kind0, args: callback(CTX, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "no candidate, flag set", seed: ctx_flag_kind0, args: callback(CTX, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "kind 0, flag clear", seed: ctx_on_kind0, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "kind 0, flag set", seed: ctx_flag_kind0, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "kind 1, flag clear", seed: ctx_on_kind1, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "kind 1, flag set", seed: ctx_flag_kind1, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "another kind, flag clear: dropped", seed: ctx_on_kind2, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x25ff90, "another kind, flag set", seed: ctx_flag_kind2, args: callback(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x260060, "kind 5 through the first table", seed: kind5, args: table(CTX, CAND).with_stack(1, 1), compare: [Raw]),
        sim_ai::case!(0x2600a0, "kind 5: the stamp row stops the table", seed: kind5, args: table(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x2600a0, "kind 4: only the catch-all", seed: kind4, args: table(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x2600a0, "kind 7: three rows", seed: kind7, args: table(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x2600a0, "kind 1: a dropped candidate", seed: kind1_none_dropped, args: table(CTX, CAND), compare: [Ret, Raw]),
        sim_ai::case!(0x2600e0, "the invalid first", seed: sort, args: Args::none().with_stack(0, 3).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x2600e0, "the invalid first, reversed", seed: sort, args: Args::none().with_stack(0, 0).with_stack(1, 3), compare: [Ret]),
        sim_ai::case!(0x2600e0, "the dropped first", seed: sort, args: Args::none().with_stack(0, 1).with_stack(1, 2), compare: [Ret]),
        sim_ai::case!(0x2600e0, "the dropped first, reversed", seed: sort, args: Args::none().with_stack(0, 2).with_stack(1, 1), compare: [Ret]),
        sim_ai::case!(0x2600e0, "the lower score is not first", seed: sort, args: Args::none().with_stack(0, 2).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x2600e0, "the higher score first", seed: sort, args: Args::none().with_stack(0, 0).with_stack(1, 2), compare: [Ret]),
        sim_ai::case!(0x2600e0, "a candidate against itself", seed: sort, args: Args::none().with_stack(0, 1).with_stack(1, 1), compare: [Ret]),
        sim_ai::case!(0x260160, "a candidate rated by the tables", seed: rate_kind4, args: Args::none().with_reg(Reg::Eax, CAND).with_reg(Reg::Ecx, CTX).with_reg(Reg::Esi, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x260160, "the sight byte skips the bound", seed: rate_sight_skips_bound, args: Args::none().with_reg(Reg::Eax, CAND).with_reg(Reg::Ecx, CTX).with_reg(Reg::Esi, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x2601f0, "a squad of none", seed: no_squad, args: Args::none().with_reg(Reg::Eax, first(no_squad)).with_stack(0, POINT).with_stack(1, 1).with_stack(2, 5.0f32.to_bits()).with_stack(3, 0), compare: [Ret]),
        sim_ai::case!(0x2605d0, "an actor with its byte 7 set", seed: byte_seven, args: Args::none().with_reg(Reg::Edi, first(byte_seven)).with_reg(Reg::Ebx, CTX), compare: [Ret, Raw]),
        sim_ai::case!(0x260670, "no candidates clears the keys and the byte", seed: no_candidates, args: Args::none().with_stack(0, first(no_candidates)).with_stack(1, CTX).with_stack(2, CAND).with_stack(3, 0).with_stack(7, FLAG), compare: [Ret, Raw]),
        sim_ai::case!(0x260530, "a near candidate, direction kept", seed: near, args: Args::none().with_reg(Reg::Eax, CAND).with_reg(Reg::Edi, CTX), compare: [Raw]),
        sim_ai::case!(0x260530, "a near candidate, direction not kept", seed: near_unstored, args: Args::none().with_reg(Reg::Eax, CAND).with_reg(Reg::Edi, CTX), compare: [Raw]),
        sim_ai::case!(0x260530, "a far candidate", seed: far, args: Args::none().with_reg(Reg::Eax, CAND).with_reg(Reg::Edi, CTX), compare: [Raw]),
        sim_ai::case!(0x260530, "a candidate at the origin", seed: on_the_origin, args: Args::none().with_reg(Reg::Eax, CAND).with_reg(Reg::Edi, CTX), compare: [Raw]),
    ]
}
