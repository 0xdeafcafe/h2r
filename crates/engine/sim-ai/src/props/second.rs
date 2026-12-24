//! Props, second (lane 20): `25fb60` to `260670`, the candidate evaluation of the target and
//! position search, and the search itself (`2601f0`, `2605d0`, `260670`).
//!
//! The functions work on three guest blocks the callers build: a **context** (`ctx`, the search's
//! description: a kind byte at `+0`, flags from `+0x10`, the origin at `+0x620`, the score `+0x680`),
//! a **candidate** (`cand`, `0x78` bytes: the position record's address at `+0`, the second word at
//! `+4`, a kind word at `+8`, the valid byte `+0x4c`, the dropped byte `+0x4d`, the score `+0x54`)
//! and the actor's handle. All of it is guest memory the search owns, read and written through
//! `AiCx::mem_*`; the actor array is the AI's own store.
//!
//! Two callback tables are retail `.data`: `0x44ad94` (eleven rows of a kind mask and a function,
//! `260060` calls them) and `0x44adf4` (six rows, `2600a0` calls them). The second table's six
//! functions are this module's, so `2600a0` calls them directly; the first's are lane 19's and are
//! reached through `x::ai::props_first_table`.

use sim_world::Handle;

use super::third::{actor_set_up_evaluation_context, actor_get_available_firing_positions};
use crate::actor_helpers::character_definition_movement_properties_get;
use crate::cx::AiCx;
use crate::entry::Port;
use crate::fp;
use crate::l2;
use crate::path::build::path_input_set_start;
use crate::path::build2::{path_state_estimated_distance, path_state_new, path_state_find};
use crate::path::refs::{Located, ai_point_get_position};
use crate::top_tail::{ai_scratch_allocate, ai_scratch_free};
use crate::x;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x25fb60, "props::second::post_evaluator_flying"),
    (0x25fc30, "props::second::post_evaluator_pursuit"),
    (0x25fd50, "props::second::post_evaluator_hide"),
    (0x25fe50, "props::second::post_evaluator_vehicle_cover"),
    (0x25fee0, "props::second::post_evaluator_uncover"),
    (0x25ff90, "props::second::post_evaluator_attack"),
    (0x260060, "props::second::firing_position_pre_evaluate"),
    (0x2600a0, "props::second::firing_position_post_evaluate"),
    (0x2600e0, "props::second::firing_position_compare"),
    (0x260160, "props::second::firing_position_forced_evaluation"),
    (0x2601f0, "props::second::actor_nearby_firing_positions"),
    (0x260530, "props::second::path_distance_to_target_flying_point"),
    (0x2605d0, "props::second::actor_select_firing_position"),
    (0x260670, "props::second::actor_select_firing_position_internal"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[crate::entry::Entry] = &[];

/// `0x44ad94`'s rows, `(kind mask, function)`: the mask is a signed word, so `0xffff` is every kind.
/// The table ends at the row whose function is zero.
pub const FIRST_TABLE: &[(i16, u32)] = &[
    (-1, 0x25dd50),
    (0x1, 0x25eea0),
    (0x4d, 0x25f290),
    (0x1, 0x25eb00),
    (0x10, 0x25ec90),
    (0x100, 0x25ed60),
    (0x82, 0x25eb70),
    (0x20, 0x25e800),
    (0x8, 0x25e780),
    (0x6, 0x25edd0),
    (0xd, 0x25e430),
];

/// `0x44adf4`'s rows, `(kind mask, function)`.
pub const SECOND_TABLE: &[(i16, u32)] = &[
    (0x41, 0x25ff90),
    (0x8, 0x25fee0),
    (0x6, 0x25fd50),
    (0x20, 0x25fc30),
    (0x80, 0x25fe50),
    (-1, 0x25fb60),
];

/// `[0x51eca0]`: the base of the candidate array `2600e0` compares.
const CANDIDATES: u32 = 0x0051_eca0;
/// Bytes of one candidate.
const CANDIDATE_BYTES: u32 = 0x78;
/// `[0x4e0348]`: the structure bsp, whose block at `+0xc4` (count) and `+0xc8` (address) bounds a position's index.
const BSP: u32 = 0x004e_0348;
/// The float constants the scores add, from `.rdata`: `[0x45dbf0]` 5, `[0x45dbf4]` 2.5, `[0x45dbf8]` 15,
/// `[0x45dbfc]` 6, `[0x45dc00]` 10, `[0x45dc04]` 7.5, `[0x45dc08]` 20, `[0x45dc0c]` 2, `[0x45dc10]` 4,
/// `[0x45dc14]` 12, `[0x45dc18]` 8, `[0x45e17c]` 400.
const F5: f32 = 5.0;
const F2_5: f32 = 2.5;
const F15: f32 = 15.0;
const F6: f32 = 6.0;
const F10: f32 = 10.0;
const F7_5: f32 = 7.5;
const F20: f32 = 20.0;
const F2: f32 = 2.0;
const F4: f32 = 4.0;
const F12: f32 = 12.0;
const F8: f32 = 8.0;
const F400: f32 = 400.0;

fn rd8(cx: &mut AiCx<'_>, at: u32) -> u8 {
    let mut b = [0u8; 1];
    cx.mem_read(at, &mut b);
    b[0]
}

fn wr8(cx: &mut AiCx<'_>, at: u32, v: u8) {
    cx.mem_write(at, &[v]);
}

fn rd16(cx: &mut AiCx<'_>, at: u32) -> u16 {
    let mut b = [0u8; 2];
    cx.mem_read(at, &mut b);
    u16::from_le_bytes(b)
}

fn rdf(cx: &mut AiCx<'_>, at: u32) -> f32 {
    f32::from_bits(cx.mem_u32(at))
}

fn wrf(cx: &mut AiCx<'_>, at: u32, v: f32) {
    cx.set_mem_u32(at, v.to_bits());
}

/// What every callback of the second table answers: one for no candidate, else the candidate's valid byte.
fn verdict(cx: &mut AiCx<'_>, cand: u32) -> u8 {
    if cand == 0 { 1 } else { rd8(cx, cand.wrapping_add(0x4c)) }
}

/// `cand.score += by` (`+0x54`).
fn add_score(cx: &mut AiCx<'_>, cand: u32, by: f32) {
    let s = rdf(cx, cand.wrapping_add(0x54)) + by;
    wrf(cx, cand.wrapping_add(0x54), s);
}

/// The candidate is dropped: its dropped byte (`+0x4d`) is set, and its valid byte (`+0x4c`) clears unless
/// the context's byte `+0x14` holds.
fn drop_candidate(cx: &mut AiCx<'_>, ctx: u32, cand: u32) {
    wr8(cx, cand.wrapping_add(0x4d), 1);
    if rd8(cx, ctx.wrapping_add(0x14)) == 0 {
        wr8(cx, cand.wrapping_add(0x4c), 0);
    }
}

/// `ctx.penalty += by` (`+0x680`): what a search with no candidate pays.
fn add_penalty(cx: &mut AiCx<'_>, ctx: u32, by: f32) {
    let s = rdf(cx, ctx.wrapping_add(0x680)) + by;
    wrf(cx, ctx.wrapping_add(0x680), s);
}

/// The kind word of a candidate (`+8`), as the switches read it: sign extended.
fn kind(cx: &mut AiCx<'_>, cand: u32) -> i32 {
    i32::from(rd16(cx, cand.wrapping_add(8)) as i16)
}

/// `25fb60` (stack 0 an actor, stack 1 a context, stack 2 a candidate or none; `ret 0xc`): the second
/// table's catch-all row, for every kind. The candidate stands (the valid byte answers) unless nothing
/// asks for it: with the context's byte `+0x56` set, or `+0x5a` set and the candidate's `+0x58` set,
/// or `+0x58` set and the candidate's `+0x59` set, the context is the sight kind. Then no candidate
/// costs the context 15 (`+0x680`), and a candidate with its valid byte set is checked by `29e050` (the
/// position's line from the context's origin `+0x60c` and the block at `+0x6a0`, with the actor's word
/// `+0x26c` in `ebx`): seen, it scores 15 more (`+0x54`); not seen, it is dropped (`+0x4d` set, the valid
/// byte cleared unless the context's `+0x14` holds). Answers the valid byte, or one for no candidate.
pub async fn post_evaluator_flying(cx: &mut AiCx<'_>, actor: Handle, ctx: u32, cand: u32) -> u8 {
    #[derive(PartialEq)]
    enum Flow {
        Look,
        Penalty,
        End,
    }
    let flow = if rd8(cx, ctx.wrapping_add(0x56)) != 0 {
        Flow::Look
    } else {
        let mut chosen = None;
        if rd8(cx, ctx.wrapping_add(0x5a)) != 0 {
            if cand == 0 {
                chosen = Some(Flow::Penalty);
            } else if rd8(cx, cand.wrapping_add(0x58)) != 0 {
                chosen = Some(Flow::Look);
            }
        }
        match chosen {
            Some(f) => f,
            None => {
                if rd8(cx, ctx.wrapping_add(0x58)) == 0 {
                    Flow::End
                } else if cand == 0 {
                    Flow::Penalty
                } else if rd8(cx, cand.wrapping_add(0x59)) == 0 {
                    Flow::End
                } else {
                    Flow::Look
                }
            }
        }
    };
    let flow = match flow {
        Flow::Look if cand == 0 => Flow::Penalty,
        f => f,
    };
    match flow {
        Flow::Penalty => add_penalty(cx, ctx, F15),
        Flow::Look => {
            if rd8(cx, cand.wrapping_add(0x4c)) != 0 {
                let ebx = cx.actor(actor).o26c();
                let (p0, p1) = (cx.mem_u32(cand), cx.mem_u32(cand.wrapping_add(4)));
                if x::ai::path_3d_available(cx, ctx.wrapping_add(0x60c), ebx, p0, p1, ctx.wrapping_add(0x6a0)).await {
                    add_score(cx, cand, F15);
                } else {
                    wr8(cx, cand.wrapping_add(0x4d), 1);
                    if rd8(cx, ctx.wrapping_add(0x14)) == 0 {
                        wr8(cx, cand.wrapping_add(0x4c), 0);
                    }
                }
            }
        }
        Flow::End => {}
    }
    verdict(cx, cand)
}

/// `25fc30` (stack 1 a context, stack 2 a candidate; `ret 0xc`): the second table's row for kind 5. No
/// candidate answers 0. A context with its byte `+0x11` set answers the candidate's valid byte as it is.
/// Otherwise the candidate's stamp: when its kind word `+8` is 0 and its float `+0x18` is under 6 the
/// candidate is stamped with this tick (`[[0x510c54]+8]`) and rates 7 (`di`); any other has no stamp
/// (all ones) and rates 0. With the context's byte `+0x10` set an unstamped candidate scores 15 (`+0x54`);
/// with it clear a stamped one is dropped. A candidate still valid then adds a share to its score: 10 when
/// unstamped, or when the stamp plus `rate * 10` ticks (`fistp`) is before now; none when the stamp is not
/// before now; else the ticks since the stamp times `[[0x510c54]+4]`. A rating under 4 adds
/// `(4 - rating) * 5` as well. Answers the valid byte.
pub fn post_evaluator_pursuit(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
    if cand == 0 {
        return 0;
    }
    if rd8(cx, ctx.wrapping_add(0x11)) != 0 {
        return rd8(cx, cand.wrapping_add(0x4c));
    }
    let now = cx.tick.tick as i32;
    let mut stamp: i32 = -1;
    let mut rating: i16 = 0;
    // `dl`: the candidate has no stamp.
    let mut unstamped = true;
    if rd16(cx, cand.wrapping_add(8)) == 0 && 6.0f32 > rdf(cx, cand.wrapping_add(0x18)) {
        stamp = now;
        rating = 7;
        unstamped = false;
    }
    if rd8(cx, ctx.wrapping_add(0x10)) != 0 {
        if unstamped {
            add_score(cx, cand, F15);
        }
    } else if !unstamped {
        drop_candidate(cx, ctx, cand);
    }
    if rd8(cx, cand.wrapping_add(0x4c)) == 0 {
        return 0;
    }
    let share = if stamp == -1 {
        F10
    } else {
        let due = l2::ticks(cx, F10).wrapping_add(stamp);
        if due < now {
            F10
        } else if stamp >= now {
            0.0
        } else {
            (now.wrapping_sub(stamp) as f32) * cx.tick.dt
        }
    };
    let sum = rdf(cx, cand.wrapping_add(0x54)) + share;
    wrf(cx, cand.wrapping_add(0x54), sum);
    let extra = if rating >= 4 { 0.0 } else { ((4 - i32::from(rating)) as f32) * F5 };
    wrf(cx, cand.wrapping_add(0x54), sum + extra);
    rd8(cx, cand.wrapping_add(0x4c))
}

/// `25fd50` (stack 1 a context, stack 2 a candidate; `ret 0xc`): the second table's row for kinds 1 and 2.
/// With the context's byte `+0x618` clear nothing is asked. No candidate costs the context 15 and
/// answers 1. A candidate adds a share to its score by its kind word (`+8`, 0 to 4) and its byte `+0x58`:
/// with the byte set 6, 6, 15, 8, 12; clear, kind 0 drops it; kind 1 drops it unless its position record's
/// byte `+0xe` has bit `0x10`; 2 adds 12, 3 adds 4, 4 adds 10; any other kind adds nothing. Answers the
/// valid byte, or one for no candidate.
pub fn post_evaluator_hide(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
    if rd8(cx, ctx.wrapping_add(0x618)) != 0 {
        if cand == 0 {
            add_penalty(cx, ctx, F15);
            return 1;
        }
        let k = kind(cx, cand);
        let mut share = 0.0f32;
        if rd8(cx, cand.wrapping_add(0x58)) != 0 {
            share = match k as u32 {
                0 | 1 => F6,
                2 => F15,
                3 => F8,
                4 => F12,
                _ => 0.0,
            };
        } else {
            match k as u32 {
                0 | 1 => {
                    let seen = k == 1 && {
                        let point = cx.mem_u32(cand);
                        rd8(cx, point.wrapping_add(0xe)) & 0x10 != 0
                    };
                    if !seen {
                        drop_candidate(cx, ctx, cand);
                    }
                }
                2 => share = F12,
                3 => share = F4,
                4 => share = F10,
                _ => {}
            }
        }
        add_score(cx, cand, share);
    }
    verdict(cx, cand)
}

/// `25fe50` (stack 1 a context, stack 2 a candidate; `ret 0xc`): the second table's row for kind 7. With
/// the context's byte `+0x618` clear nothing is asked. No candidate costs the context 10 and answers 1. A
/// candidate adds 10 to its score for kind 0, 2 for kinds 1 and 4, nothing for the rest. Answers the valid
/// byte, or one for no candidate.
pub fn post_evaluator_vehicle_cover(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
    if rd8(cx, ctx.wrapping_add(0x618)) != 0 {
        if cand == 0 {
            add_penalty(cx, ctx, F10);
            return 1;
        }
        let share = match kind(cx, cand) as u32 {
            0 => F10,
            1 | 4 => F2,
            _ => 0.0,
        };
        add_score(cx, cand, share);
    }
    verdict(cx, cand)
}

/// `25fee0` (stack 1 a context, stack 2 a candidate; `ret 0xc`): the second table's row for kind 3. With
/// the context's byte `+0x618` clear nothing is asked. No candidate costs the context 20 and answers 1.
/// A candidate of kind 0 adds 20 to its score and one of kind 1 adds 10; any other kind measures the
/// context's float `+0x61c` less 7.5: when that is negative, or the candidate's float `+0x30` is above its
/// square, the candidate is dropped, and it adds nothing. Answers the valid byte, or one for no
/// candidate.
pub fn post_evaluator_uncover(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
    if rd8(cx, ctx.wrapping_add(0x618)) != 0 {
        if cand == 0 {
            add_penalty(cx, ctx, F20);
            return 1;
        }
        let share = match kind(cx, cand) {
            0 => F20,
            1 => F10,
            _ => {
                let reach = rdf(cx, ctx.wrapping_add(0x61c)) - F7_5;
                if 0.0 > reach || rdf(cx, cand.wrapping_add(0x30)) > reach * reach {
                    drop_candidate(cx, ctx, cand);
                }
                0.0
            }
        };
        let s = share + rdf(cx, cand.wrapping_add(0x54));
        wrf(cx, cand.wrapping_add(0x54), s);
    }
    verdict(cx, cand)
}

/// `25ff90` (stack 1 a context, stack 2 a candidate; `ret 0xc`): the second table's row for kinds 0 and 6.
/// With the context's byte `+0x618` clear nothing is asked. No candidate costs the context 6 when its byte
/// `+0x644` is set, else 15, and answers 1. A candidate adds by its kind word (`+8`) and that byte: kind 0
/// adds 6 or 15; kind 1 adds 2.5 or 5; any other kind drops the candidate when the byte is clear and adds
/// nothing. Answers the valid byte, or one for no candidate.
pub fn post_evaluator_attack(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
    if rd8(cx, ctx.wrapping_add(0x618)) != 0 {
        let flag = rd8(cx, ctx.wrapping_add(0x644)) != 0;
        if cand == 0 {
            add_penalty(cx, ctx, if flag { F6 } else { F15 });
            return 1;
        }
        let share = match kind(cx, cand) {
            0 => {
                if flag {
                    F6
                } else {
                    F15
                }
            }
            1 => {
                if flag {
                    F2_5
                } else {
                    F5
                }
            }
            _ => {
                if !flag {
                    drop_candidate(cx, ctx, cand);
                }
                0.0
            }
        };
        let s = rdf(cx, cand.wrapping_add(0x54)) + share;
        wrf(cx, cand.wrapping_add(0x54), s);
    }
    verdict(cx, cand)
}

/// Whether a table row of `mask` runs for a context of `kind`: the mask is a signed word, the bit `1 << (kind & 31)`.
pub fn row_applies(mask: i16, kind: u8) -> bool {
    i32::from(mask) & 1i32.wrapping_shl(u32::from(kind) & 31) != 0
}

/// `260060` (`edi` a context, `ebx` a candidate, stack 0 an actor, stack 1 a flag; `ret 8`): calls the
/// first table's rows (`0x44ad94`) whose kind mask holds the context's kind (the byte at `+0`; the mask is
/// a signed word, the bit is `1 << (kind & 31)`), in table order, each as `(actor, ctx, flag, cand)`.
pub async fn firing_position_pre_evaluate(cx: &mut AiCx<'_>, ctx: u32, cand: u32, actor: Handle, flag: u32) {
    for &(mask, function) in FIRST_TABLE {
        if row_applies(mask, rd8(cx, ctx)) {
            x::ai::props_first_table(cx, function, ctx, cand, actor, flag).await;
        }
    }
}

/// `2600a0` (`edi` a context, `ebx` a candidate, stack 0 an actor; `ret 4`): calls the second table's rows
/// (`0x44adf4`) whose kind mask holds the context's kind, in table order, each as `(actor, ctx, cand)`,
/// while the one before answered nonzero; the byte answered is the last call's, one when none was made.
pub async fn firing_position_post_evaluate(cx: &mut AiCx<'_>, ctx: u32, cand: u32, actor: Handle) -> u8 {
    let mut answer = 1u8;
    for &(mask, function) in SECOND_TABLE {
        if row_applies(mask, rd8(cx, ctx)) {
            answer = second_table_row(cx, function, actor, ctx, cand).await;
        }
        if answer == 0 {
            break;
        }
    }
    answer
}

/// The second table's functions, by address.
async fn second_table_row(cx: &mut AiCx<'_>, function: u32, actor: Handle, ctx: u32, cand: u32) -> u8 {
    match function {
        0x25ff90 => post_evaluator_attack(cx, ctx, cand),
        0x25fee0 => post_evaluator_uncover(cx, ctx, cand),
        0x25fd50 => post_evaluator_hide(cx, ctx, cand),
        0x25fc30 => post_evaluator_pursuit(cx, ctx, cand),
        0x25fe50 => post_evaluator_vehicle_cover(cx, ctx, cand),
        0x25fb60 => post_evaluator_flying(cx, actor, ctx, cand).await,
        other => panic!("sim-ai: the table at 0x44adf4 holds {other:#x}"),
    }
}

/// `2600e0` (stack 0 and 1 two indices into the candidate array `[0x51eca0]`, stack 2 unused; `ret 0xc`):
/// whether candidate `a` sorts before `b` (the sort `13da70` takes). A pair that differs in the valid byte
/// (`+0x4c`) puts the invalid one first; one that differs in the dropped byte (`+0x4d`) puts the dropped
/// one first; else the higher score (`+0x54`) is first.
pub fn firing_position_compare(cx: &mut AiCx<'_>, a: u32, b: u32) -> bool {
    let base = cx.mem_u32(CANDIDATES);
    let a = base.wrapping_add(a.wrapping_mul(CANDIDATE_BYTES));
    let b = base.wrapping_add(b.wrapping_mul(CANDIDATE_BYTES));
    let (a_valid, b_valid) = (rd8(cx, a.wrapping_add(0x4c)), rd8(cx, b.wrapping_add(0x4c)));
    if a_valid != b_valid {
        return a_valid == 0;
    }
    let (a_drop, b_drop) = (rd8(cx, a.wrapping_add(0x4d)), rd8(cx, b.wrapping_add(0x4d)));
    if a_drop != b_drop {
        return a_drop != 0;
    }
    let (sa, sb) = (rdf(cx, a.wrapping_add(0x54)), rdf(cx, b.wrapping_add(0x54)));
    if sa > sb {
        return false;
    }
    sb > sa
}

/// `260160` (`eax` a candidate, `ecx` a context, `esi` an actor): rates one candidate. It starts valid
/// (`+0x4c` 1, dropped `+0x4d` 0, scores `+0x54` and `+0x50` zero). Unless the context's byte `+0x56` is
/// set, a candidate whose position record's index (`[[cand]+0x14]`) is outside the structure bsp's block
/// (`[bsp+0xc8]`, `[bsp+0xc4]` entries; none when the count is not positive) is dropped. A valid
/// candidate goes through the first table (`260060`, flag 1), and when still valid through `25f7b0` (only
/// with the context's byte `+0x618` set), then its score is copied to `+0x50` and the second table
/// (`2600a0`) decides. Answers the valid byte.
pub async fn firing_position_forced_evaluation(cx: &mut AiCx<'_>, cand: u32, ctx: u32, actor: Handle) -> u8 {
    let bsp = cx.mem_u32(BSP);
    let count = cx.mem_u32(bsp.wrapping_add(0xc4)) as i32;
    let block = if count > 0 { cx.mem_u32(bsp.wrapping_add(0xc8)) } else { 0 };
    wrf(cx, cand.wrapping_add(0x54), 0.0);
    wrf(cx, cand.wrapping_add(0x50), 0.0);
    wr8(cx, cand.wrapping_add(0x4c), 1);
    wr8(cx, cand.wrapping_add(0x4d), 0);
    if rd8(cx, ctx.wrapping_add(0x56)) == 0 {
        let inside = if block == 0 {
            false
        } else {
            let point = cx.mem_u32(cand);
            let index = cx.mem_u32(point.wrapping_add(0x14)) as i32;
            index >= 0 && index < cx.mem_u32(block) as i32
        };
        if !inside {
            wr8(cx, cand.wrapping_add(0x4c), 0);
            wr8(cx, cand.wrapping_add(0x4d), 1);
        }
    }
    if rd8(cx, cand.wrapping_add(0x4c)) != 0 {
        firing_position_pre_evaluate(cx, ctx, cand, actor, 1).await;
        if rd8(cx, cand.wrapping_add(0x4c)) != 0 {
            if rd8(cx, ctx.wrapping_add(0x618)) != 0 {
                x::ai::firing_position_compute_line_of_sight(cx, actor, ctx, cand).await;
            }
            let score = cx.mem_u32(cand.wrapping_add(0x54));
            cx.set_mem_u32(cand.wrapping_add(0x50), score);
            let answer = firing_position_post_evaluate(cx, ctx, cand, actor).await;
            wr8(cx, cand.wrapping_add(0x4c), answer);
        }
    }
    rd8(cx, cand.wrapping_add(0x4c))
}

/// `260530` (`eax` a candidate, `edi` a context): the candidate's offset from the context's origin
/// (`+0x620`, the candidate's position at `+0xc`): the squared length summed z, y, x, and when under 400
/// the offset is normalised (`30bf0`), its length stored at `+0x28`, and with the context's byte `+0x54`
/// set the direction stored at `+0x34`.
pub fn path_distance_to_target_flying_point(cx: &mut AiCx<'_>, cand: u32, ctx: u32) {
    let at = |o: u32| cand.wrapping_add(o);
    let dz = rdf(cx, at(0x14)) - rdf(cx, ctx.wrapping_add(0x628));
    let dy = rdf(cx, at(0x10)) - rdf(cx, ctx.wrapping_add(0x624));
    let dx = rdf(cx, at(0xc)) - rdf(cx, ctx.wrapping_add(0x620));
    let sum = dz * dz + dy * dy + dx * dx;
    if F400 > sum {
        let mut v = [dx, dy, dz];
        let length = x::math::f30bf0(cx, &mut v);
        wrf(cx, at(0x28), length);
        if rd8(cx, ctx.wrapping_add(0x54)) != 0 {
            for (i, c) in v.iter().enumerate() {
                wrf(cx, at(0x34 + 4 * i as u32), *c);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The position search: `2601f0`, `2605d0`, `260670`
// ---------------------------------------------------------------------------------------------

/// `[0x4e0350]`: the scenario.
const SCENARIO: u32 = 0x004e_0350;
/// `[0x557c6c]`: the sight cache.
const SIGHT_CACHE: u32 = 0x0055_7c6c;
/// `[0x4f55d0]`: a pointer to the block whose byte `+3` the search sets.
const SEARCH_BLOCK: u32 = 0x004f_55d0;
/// `[0x502418]`: the datum array `260670` indexes (`0x3c` bytes each, the data at `+0x44`) for a held reference.
const HELD_ARRAY: u32 = 0x0050_2418;
/// `[0x51ec9c]` and `[0x51eca0]`: the candidate count and base `2600e0` sorts over.
const CANDIDATE_COUNT: u32 = 0x0051_ec9c;
/// What no position, holder or candidate is.
const NONE: u32 = u32::MAX;
/// `[0x45dbdc]`: `1e-4`, under which a length is not normalised.
const EPSILON: u32 = 0x38d1_b717;
/// `[0x45dc68]`: `0.1`, what `2601f0` lifts the look's start by.
const LIFT: f32 = f32::from_bits(0x3dcc_cccd);
/// What the path search keeps in a pool buffer: the state ends at `+0x1418a` (`271300`, `2715a0`).
const STATE_BYTES: u32 = 0x14200;
/// The top of a pool buffer, past the state and the candidate array: the locals retail keeps on the stack, the
/// request (`0x50` bytes), the movement words (`0x1c`), a vector and a word.
const FRAME_BYTES: u32 = 0x100;
/// The locals' offsets in the frame.
const F_REQUEST: u32 = 0;
const F_MOVEMENT: u32 = 0x50;
const F_VECTOR: u32 = 0x70;
const F_COST: u32 = 0x7c;

/// The bytes of the pool buffer that starts at `base` (the guest's two have `0x22974`).
fn buffer_bytes(cx: &AiCx<'_>, base: u32) -> u32 {
    cx.ai.scratch.buffers.iter().find(|b| b.base == base).map_or(crate::top_tail::ScratchLimits::RETAIL.bytes, |b| b.size)
}

/// The frame of locals at the top of the pool buffer `scratch`.
fn frame_of(cx: &AiCx<'_>, scratch: u32) -> u32 {
    scratch.wrapping_add(buffer_bytes(cx, scratch) - FRAME_BYTES)
}

/// Where the candidate array of a search over the pool buffer `scratch` starts: past the path state. Retail's
/// `2605d0` keeps it on its stack (`0xf000` bytes, room for `0x200` candidates); here it is in the buffer.
pub(crate) fn array_of(scratch: u32) -> u32 {
    scratch.wrapping_add(STATE_BYTES)
}

/// How many candidates fit between the array and the frame: `0x1eb` of retail's `0x200`.
pub(crate) fn array_room(cx: &AiCx<'_>, scratch: u32) -> i32 {
    ((buffer_bytes(cx, scratch) - FRAME_BYTES - STATE_BYTES) / CANDIDATE_BYTES) as i32
}

fn rd32(cx: &mut AiCx<'_>, at: u32) -> u32 {
    cx.mem_u32(at)
}

fn wr16(cx: &mut AiCx<'_>, at: u32, v: u16) {
    cx.mem_write(at, &v.to_le_bytes());
}

fn wr32(cx: &mut AiCx<'_>, at: u32, v: u32) {
    cx.set_mem_u32(at, v);
}

fn put_words(cx: &mut AiCx<'_>, at: u32, words: &[u32]) {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    cx.mem_write(at, &bytes);
}

fn copy_bytes(cx: &mut AiCx<'_>, to: u32, from: u32, n: usize) {
    let mut b = vec![0u8; n];
    cx.mem_read(from, &mut b);
    cx.mem_write(to, &b);
}

/// The byte `v` at the byte offset `at` of a request of twenty words.
fn set_byte(r: &mut [u32; 20], at: usize, v: u8) {
    let shift = 8 * (at % 4);
    r[at / 4] = r[at / 4] & !(0xff << shift) | u32::from(v) << shift;
}

/// The actor's speed as the first element of its character's block `+0x5c` gives it (`1e4a50`, `+4`); a character
/// without one is the low page, which reads 0.
fn character_speed(cx: &mut AiCx<'_>, actor: Handle) -> f32 {
    let character = cx.actor(actor).character();
    let block = character_definition_movement_properties_get(cx, character);
    if block == 0 { 0.0 } else { rdf(cx, block.wrapping_add(4)) }
}

/// The query's origin (`+0x620`).
fn origin_of(cx: &mut AiCx<'_>, ctx: u32) -> [f32; 3] {
    [rdf(cx, ctx.wrapping_add(0x620)), rdf(cx, ctx.wrapping_add(0x624)), rdf(cx, ctx.wrapping_add(0x628))]
}

/// `x*x + z*z + y*y`, as the SSE unit sums the three squares.
fn sum_xzy(d: [f32; 3]) -> f32 {
    d[0] * d[0] + d[2] * d[2] + d[1] * d[1]
}

/// `z*z + y*y + x*x`.
fn sum_zyx(d: [f32; 3]) -> f32 {
    d[2] * d[2] + d[1] * d[1] + d[0] * d[0]
}

/// `fld`, `fsqrt`, `fst dword`, `fabs`, the compare with `1e-4` (`ja`): the root of `sum` as the `f32` the store
/// leaves, and whether `1e-4` is above the root's magnitude.
fn root_of(sum: f32) -> (f32, bool) {
    let x = fp::x87();
    let root = x.sqrt(fp::ld(&x, sum));
    let length = f32::from_bits(x.store32(root));
    let epsilon = fp::ld(&x, f32::from_bits(EPSILON));
    (length, fp::above(&x, epsilon, x.abs(root)))
}

/// `fld`, `fsqrt`, `fstp dword` of an `f32`.
fn sqrt_stored(sum: f32) -> f32 {
    let x = fp::x87();
    f32::from_bits(x.store32(x.sqrt(fp::ld(&x, sum))))
}

/// The x87 length `260670` takes of an offset: `x*x + z*z`, `+ y*y`, `fsqrt`, `fst dword`, and whether `1e-4` is
/// above it.
fn xzy_length(v: [f32; 3]) -> (f32, bool) {
    let x = fp::x87();
    let (a, b, c) = (fp::ld(&x, v[0]), fp::ld(&x, v[1]), fp::ld(&x, v[2]));
    let sum = x.add(x.add(x.mul(a, a), x.mul(c, c)), x.mul(b, b));
    let root = x.sqrt(sum);
    let length = f32::from_bits(x.store32(root));
    let epsilon = fp::ld(&x, f32::from_bits(EPSILON));
    (length, fp::above(&x, epsilon, x.abs(root)))
}

/// The actor's four recent position keys (`+0x402`, `6` bytes each) are none and their count word is 3.
fn reset_keys(cx: &mut AiCx<'_>, actor: Handle) {
    let a = cx.actor_mut(actor);
    a.set_o3fe(3);
    for i in 0..4 {
        a.bytes[0x402 + 6 * i..0x406 + 6 * i].copy_from_slice(&NONE.to_le_bytes());
    }
}

/// `2601f0` (`eax` an actor, stack 0 a pointer to a scenario point of four words, stack 1 a position index, stack 2 a
/// radius, stack 3 a margin; `ret 0x10`): whether a position of the squad's blocks is within the radius of the
/// point and clear. Nothing without a squad (`+0x30`), or with a position index (a signed word) the structure bsp's
/// block does not hold, unless the actor's byte `+0x229` is set. A path buffer (`1caae0`) is held for the call.
/// With `+0x229` clear and a positive margin the actor's path state starts a search from the point (the request
/// of the character's speed, the point and the index; the actor's movement words `1f9240`; `271300`, `2715a0`).
/// The squad's positions (`204ec0` mode 15, the flag that the actor has a target `+0x26c`; `205010`) are walked,
/// each element of each block of the scenario's `+0x16c` (`0x38` bytes a block, the elements at `+0x34`, `0x88`
/// bytes each, with their first position and count at `+0x38` and `+0x3a`) in order, a position being `0x20` bytes
/// of the block's `+0x2c` below its count `+0x28`. A position within the radius (`z*z + y*y + x*x`, in the point's
/// frame when both name the same one, else in the world's) counts: with `+0x229` set when the look from the point
/// (`29e050`, the point lifted by `0.1`, from the unit `+0x18`) sees it; else a margin that is not above zero is a
/// yes, and a larger one needs the path cost to the position (`270750`) under it.
pub async fn actor_nearby_firing_positions(cx: &mut AiCx<'_>, actor: Handle, point: u32, key: i32, radius: f32, margin: f32) -> bool {
    let squad = cx.actor(actor).squad();
    let bsp = rd32(cx, BSP);
    let count = rd32(cx, bsp.wrapping_add(0xc4)) as i32;
    let block = if count > 0 { rd32(cx, bsp.wrapping_add(0xc8)) } else { 0 };
    if squad == NONE {
        return false;
    }
    let reaches = cx.actor(actor).o229();
    let inside = key >= 0 && block != 0 && key < rd32(cx, block) as i32;
    if !inside && reaches == 0 {
        return false;
    }
    let state = ai_scratch_allocate(cx).await;
    assert!(state != 0, "sim-ai: 2601f0: both path buffers are in use");
    let frame = frame_of(cx, state);
    if reaches == 0 && margin > 0.0 {
        let mut r = [0u32; 20];
        r[0] = character_speed(cx, actor).to_bits();
        r[1] = 1;
        r[2] = NONE;
        r[3] = NONE;
        r[4] = 1;
        for i in 0..4 {
            r[5 + i] = rd32(cx, point.wrapping_add(4 * i as u32));
        }
        r[9] = key as u32;
        set_byte(&mut r, 0x45, 1);
        r[18] = margin.to_bits();
        put_words(cx, frame + F_REQUEST, &r);
        let movement = x::ai::actor_special_movement_new(cx, actor).await;
        put_words(cx, frame + F_MOVEMENT, &movement);
        path_state_new(cx, state, 0, frame + F_MOVEMENT, frame + F_REQUEST, 0);
        path_state_find(cx, state).await;
    }
    let target = u32::from(cx.actor(actor).o26c() != NONE);
    let mut it = x::ai::squad_area_iterator_new(cx, squad as u16, 0xf, target).await;
    let mut found = false;
    'walk: loop {
        let (ax, next) = x::ai::squad_area_iterator_next(cx, it).await;
        it = next;
        if ax == 0xffff {
            break;
        }
        let block = (it[1] >> 16) as u16;
        let element = (it[0] >> 16) as u16 as i16;
        let scenario = rd32(cx, SCENARIO);
        let sets = rd32(cx, scenario.wrapping_add(0x16c));
        let set = sets.wrapping_add(u32::from(block).wrapping_mul(0x38));
        let elements = rd32(cx, set.wrapping_add(0x34));
        let at = elements.wrapping_add(i32::from(element).wrapping_mul(0x88) as u32);
        let first = rd16(cx, at.wrapping_add(0x38)) as i16;
        let n = rd16(cx, at.wrapping_add(0x3a)) as i16;
        let mut j = u32::from(first as u16);
        if i32::from(first) >= i32::from(n) + i32::from(first) {
            continue;
        }
        loop {
            let jj = j as u16 as i16;
            if jj >= 0 && i32::from(jj) < rd32(cx, set.wrapping_add(0x28)) as i32 {
                let list = rd32(cx, set.wrapping_add(0x2c));
                let position = list.wrapping_add((i32::from(jj) << 5) as u32);
                let here = [rdf(cx, point), rdf(cx, point.wrapping_add(4)), rdf(cx, point.wrapping_add(8))];
                let there = [rdf(cx, position), rdf(cx, position.wrapping_add(4)), rdf(cx, position.wrapping_add(8))];
                let sector = rd16(cx, point.wrapping_add(0xc));
                let position_sector = rd16(cx, position.wrapping_add(0xc));
                let d = if sector == position_sector {
                    [there[0] - here[0], there[1] - here[1], there[2] - here[2]]
                } else {
                    let a = ai_point_get_position(cx, Located { point: here, sector: sector as i16 }).await;
                    let b = ai_point_get_position(cx, Located { point: there, sector: position_sector as i16 }).await;
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
                };
                if radius * radius > sum_zyx(d) {
                    let yes = if reaches != 0 {
                        let mut start = ai_point_get_position(cx, Located { point: here, sector: sector as i16 }).await;
                        start[2] += LIFT;
                        for (i, c) in start.iter().enumerate() {
                            wrf(cx, frame + F_VECTOR + 4 * i as u32, *c);
                        }
                        let unit = cx.actor(actor).unit();
                        x::ai::path_3d_available(cx, frame + F_VECTOR, unit, position, NONE, 0).await
                    } else if !(margin > 0.0) {
                        true
                    } else {
                        let index = rd32(cx, position.wrapping_add(0x14));
                        path_state_estimated_distance(cx, position, index, state, frame + F_COST, 0, 0).await;
                        margin > rdf(cx, frame + F_COST)
                    };
                    if yes {
                        found = true;
                        break 'walk;
                    }
                }
            }
            j = j.wrapping_add(1);
            let first = rd16(cx, at.wrapping_add(0x38)) as i16;
            let n = rd16(cx, at.wrapping_add(0x3a)) as i16;
            if i32::from(j as u16 as i16) >= i32::from(first) + i32::from(n) {
                break;
            }
        }
    }
    ai_scratch_free(cx, state).await;
    found
}

/// `2605d0` (`edi` an actor, `ebx` a query, stack 0 a pointer to an entry the best candidate is copied to or none, stack 1
/// a pointer to the word the position's holder is put in or none, stack 2 a path buffer, stack 3 a pointer to a
/// byte; `ret 0x10`): the position the query settles the actor on, all ones for none. An actor whose byte `+7` is
/// set settles on none. The query is filled for the actor (`261510`); with the actor's `+0x220` set its `+0x3f2`
/// goes up; the candidates the actor's walk gives (`261d20`, into the buffer past the state) are searched
/// (`260670`). Retail's array is `0x200` candidates on the stack; here it is what [`array_room`] holds.
pub async fn actor_select_firing_position(cx: &mut AiCx<'_>, actor: Handle, query: u32, best: u32, holder: u32, scratch: u32, flag: u32) -> u32 {
    if cx.actor(actor).o7() != 0 {
        return NONE;
    }
    actor_set_up_evaluation_context(cx, actor, query).await;
    if cx.actor(actor).o220() != 0 {
        cx.actor_mut(actor).set_o3f2(1);
    }
    let array = array_of(scratch);
    let room = array_room(cx, scratch);
    let count = actor_get_available_firing_positions(cx, actor, array, room, query).await;
    actor_select_firing_position_internal(cx, actor, query, array, u32::from(count as u16), best, holder, scratch, flag).await
}

/// `260670` (stack 0 an actor, stack 1 a query, stack 2 an array of candidates, stack 3 their count (a word), stack 4 a
/// pointer to an entry the best is copied to or none, stack 5 a pointer to the word the holder goes in or none,
/// stack 6 a path buffer, stack 7 a pointer to a byte; `ret 0x20`): the position key of the best candidate, all
/// ones for none. The byte is cleared and the search block's byte `+3` (`[0x4f55d0]`) set; with no candidates the
/// actor's recent keys are cleared ([`reset_keys`]) and that is the answer.
///
/// 1. A query with `+0x618` and `+0x53` set measures the candidates: with the sight byte `+0x56` by `260530`,
///    else by the path state of the query's key (`+0x64c`, none skips it): the actor's request (`1f9240`, `270590`)
///    starts a search in a buffer of its own (`271300`, `2715a0`) and each candidate not named by the byte pairs
///    (`+0x58` with the query's `+0x5a`, `+0x59` with `+0x58`) gets the cost of reaching it (`270750`, `+0x28`,
///    the direction `+0x34` with `+0x54`). A query without them, with `+0x54`, normalises each candidate's offset
///    from the query's origin (`+0x34`, `30bf0`). With `+0x55` the offsets (`+0x40`) are normalised on the x87.
/// 2. Without the sight byte the request of the actor (`1f90f0`; the query's place when `+0x46` and `+0x618` hold,
///    else the actor's own when its `+0x358` is positive) starts the search in the buffer given (`271300`,
///    `2715a0`: the byte is set when it answers).
/// 3. Each candidate gets its squared distance from the origin (`+0x30`, with `+0x618`) and, within the query's
///    reach (`+0x1c`) of the actor, the cost to it (`270750`: `+0x18` the cost, `+0x2c` the near distance, `+0x1c`
///    the direction with `+0x51`) or, for the sight byte or its pairs, the straight distance (`+0x18`), direction
///    and the length from the actor's line to the query (`+0x2c`). A candidate whose distance is not within the
///    reach has its valid byte cleared. The actor's try counter (`+0x5e8`) counts up while no candidate came within
///    the reach, none stayed open, the actor has no `+0x264`, and its `+0x28c` is none or the path answered with
///    fewer than eight records; else it is cleared.
/// 4. A query with `+0x15` set and a candidate within the reach takes one at random (one draw of the shared stream)
///    and rates only it (`260160`); the actor's keys and the byte are cleared. Otherwise the first table rates
///    all (`260060`), the order of the candidates is the engine's quicksort over `2600e0`, the second table runs
///    once with no candidate (`2600a0`, its answer to `+0x67c`) and the candidates are taken in order while valid
///    and not under the best score: `25f7b0` with `+0x618`, the score copied to `+0x50`, the second table; the
///    highest answered score wins.
/// 5. The winner is copied out, its key (`+4`) answered, the holder is the actor of the sight cache's element for
///    the key (none when it is the actor's own), and the actor's `+0x3f2` clears when its `+0x220` and the
///    winner's `+0x5b` are clear. With the sight byte the buffer is made a state as `271300` would (`1f90f0`)
///    and the byte is set.
pub async fn actor_select_firing_position_internal(
    cx: &mut AiCx<'_>,
    actor: Handle,
    ctx: u32,
    cands: u32,
    count: u32,
    best_out: u32,
    holder_out: u32,
    scratch: u32,
    flag: u32,
) -> u32 {
    let count_w = count as u16 as i16;
    let n = u32::from(count as u16);
    let cand = |i: u32| cands.wrapping_add(i.wrapping_mul(CANDIDATE_BYTES));
    wr8(cx, flag, 0);
    let block = rd32(cx, SEARCH_BLOCK);
    wr8(cx, block.wrapping_add(3), 1);
    if count_w == 0 {
        reset_keys(cx, actor);
        return NONE;
    }
    let frame = frame_of(cx, scratch);
    if rd8(cx, ctx.wrapping_add(0x618)) != 0 && rd8(cx, ctx.wrapping_add(0x53)) != 0 {
        if rd8(cx, ctx.wrapping_add(0x56)) != 0 {
            if count_w > 0 {
                for i in 0..n {
                    path_distance_to_target_flying_point(cx, cand(i), ctx);
                }
            }
        } else {
            let key = rd32(cx, ctx.wrapping_add(0x64c));
            if key != NONE {
                let mut r = [0u32; 20];
                r[0] = character_speed(cx, actor).to_bits();
                r[1] = u32::from(cx.actor(actor).o3e4());
                r[2] = NONE;
                r[3] = NONE;
                put_words(cx, frame + F_REQUEST, &r);
                path_input_set_start(cx, ctx.wrapping_add(0x650), frame + F_REQUEST, key);
                wr8(cx, frame + F_REQUEST + 0x45, 1);
                wrf(cx, frame + F_REQUEST + 0x48, F20);
                wrf(cx, frame + F_REQUEST + 0x4c, 0.0);
                let movement = x::ai::actor_special_movement_new(cx, actor).await;
                put_words(cx, frame + F_MOVEMENT, &movement);
                let state = ai_scratch_allocate(cx).await;
                assert!(state != 0, "sim-ai: 260670: both path buffers are in use");
                path_state_new(cx, state, 0, frame + F_MOVEMENT, frame + F_REQUEST, 0);
                path_state_find(cx, state).await;
                for i in 0..n {
                    let c = cand(i);
                    let pairs = (rd8(cx, c.wrapping_add(0x58)) != 0 && rd8(cx, ctx.wrapping_add(0x5a)) != 0)
                        || (rd8(cx, c.wrapping_add(0x59)) != 0 && rd8(cx, ctx.wrapping_add(0x58)) != 0);
                    if pairs {
                        path_distance_to_target_flying_point(cx, c, ctx);
                    } else {
                        let direction = if rd8(cx, ctx.wrapping_add(0x54)) != 0 { c.wrapping_add(0x34) } else { 0 };
                        let position = rd32(cx, c);
                        let index = rd32(cx, position.wrapping_add(0x14));
                        path_state_estimated_distance(cx, position, index, state, c.wrapping_add(0x28), 0, direction).await;
                    }
                }
                ai_scratch_free(cx, state).await;
            }
        }
    } else if rd8(cx, ctx.wrapping_add(0x54)) != 0 && count_w > 0 {
        for i in 0..n {
            let c = cand(i);
            let o = origin_of(cx, ctx);
            let mut v = [rdf(cx, c.wrapping_add(0xc)) - o[0], rdf(cx, c.wrapping_add(0x10)) - o[1], rdf(cx, c.wrapping_add(0x14)) - o[2]];
            x::math::f30bf0(cx, &mut v);
            for (k, f) in v.iter().enumerate() {
                wrf(cx, c.wrapping_add(0x34 + 4 * k as u32), *f);
            }
        }
    }
    if rd8(cx, ctx.wrapping_add(0x55)) != 0 && count_w > 0 {
        for i in 0..n {
            let c = cand(i);
            let o = origin_of(cx, ctx);
            let mut v = [rdf(cx, c.wrapping_add(0xc)) - o[0], rdf(cx, c.wrapping_add(0x10)) - o[1], rdf(cx, c.wrapping_add(0x14)) - o[2]];
            let (length, tiny) = xzy_length(v);
            if !tiny {
                let inverse = 1.0f32 / length;
                v = [v[0] * inverse, v[1] * inverse, v[2] * inverse];
            }
            for (k, f) in v.iter().enumerate() {
                wrf(cx, c.wrapping_add(0x40 + 4 * k as u32), *f);
            }
        }
    }
    let sight = rd8(cx, ctx.wrapping_add(0x56)) != 0;
    if !sight {
        let mut r = x::ai::actor_path_input_new(cx, actor).await;
        set_byte(&mut r, 0x45, 1);
        r[0x48 / 4] = rd32(cx, ctx.wrapping_add(0x1c));
        if rd8(cx, ctx.wrapping_add(0x46)) != 0 && rd8(cx, ctx.wrapping_add(0x618)) != 0 {
            let held = rd32(cx, ctx.wrapping_add(0x664));
            let place = if held != NONE {
                let array = rd32(cx, HELD_ARRAY);
                let data = rd32(cx, array.wrapping_add(0x44));
                rd32(cx, data.wrapping_add((held & 0xffff).wrapping_mul(0x3c)).wrapping_add(0x20))
            } else {
                NONE
            };
            set_byte(&mut r, 0x28, 1);
            for i in 0..3 {
                r[0x2c / 4 + i] = rd32(cx, ctx.wrapping_add(0x620 + 4 * i as u32));
            }
            r[0x38 / 4] = place;
            r[0x3c / 4] = rd32(cx, ctx.wrapping_add(0x4c));
            r[0x40 / 4] = rd32(cx, ctx.wrapping_add(0x48));
            let wants = rd8(cx, ctx.wrapping_add(0x50)) == 0;
            set_byte(&mut r, 0x44, u8::from(wants));
        } else if (cx.actor(actor).o358() as i16) > 0 {
            let a = cx.actor(actor);
            let (float, object, at) = (a.o36c(), a.o360(), a.o370());
            set_byte(&mut r, 0x28, 1);
            for i in 0..3 {
                r[0x2c / 4 + i] = at[i].to_bits();
            }
            r[0x38 / 4] = object;
            r[0x3c / 4] = float;
            r[0x40 / 4] = F10.to_bits();
            set_byte(&mut r, 0x44, 1);
        }
        put_words(cx, frame + F_REQUEST, &r);
        let movement = x::ai::actor_special_movement_new(cx, actor).await;
        put_words(cx, frame + F_MOVEMENT, &movement);
        path_state_new(cx, scratch, 0, frame + F_MOVEMENT, frame + F_REQUEST, 0);
        if path_state_find(cx, scratch).await {
            wr8(cx, flag, 1);
        }
    }
    let (mut in_reach, mut open) = (false, false);
    if count_w > 0 {
        for i in 0..n {
            let c = cand(i);
            if rd8(cx, ctx.wrapping_add(0x618)) != 0 {
                let o = origin_of(cx, ctx);
                let d = [rdf(cx, c.wrapping_add(0xc)) - o[0], rdf(cx, c.wrapping_add(0x10)) - o[1], rdf(cx, c.wrapping_add(0x14)) - o[2]];
                wrf(cx, c.wrapping_add(0x30), sum_xzy(d));
            }
            let me = cx.actor(actor).o238();
            let d = [rdf(cx, c.wrapping_add(0xc)) - me[0], rdf(cx, c.wrapping_add(0x10)) - me[1], rdf(cx, c.wrapping_add(0x14)) - me[2]];
            let s = sum_xzy(d);
            let reach = rdf(cx, ctx.wrapping_add(0x1c));
            if reach * reach > s {
                let looked = sight
                    || (rd8(cx, c.wrapping_add(0x58)) != 0 && rd8(cx, ctx.wrapping_add(0x5a)) != 0)
                    || (rd8(cx, c.wrapping_add(0x59)) != 0 && rd8(cx, ctx.wrapping_add(0x58)) != 0);
                if !looked {
                    let direction = if rd8(cx, ctx.wrapping_add(0x51)) != 0 { c.wrapping_add(0x1c) } else { 0 };
                    let position = rd32(cx, c);
                    let index = rd32(cx, position.wrapping_add(0x14));
                    path_state_estimated_distance(cx, position, index, scratch, c.wrapping_add(0x18), c.wrapping_add(0x2c), direction).await;
                } else {
                    let o = origin_of(cx, ctx);
                    let to_origin = [o[0] - me[0], o[1] - me[1], o[2] - me[2]];
                    let sum = if s > f32::from_bits(EPSILON) {
                        let t = (to_origin[2] * d[2] + to_origin[1] * d[1] + to_origin[0] * d[0]) / s;
                        let u = if 0.0 > t {
                            0.0
                        } else if t > 1.0 {
                            1.0
                        } else {
                            t
                        };
                        let nu = 0.0 - u;
                        sum_zyx([nu * d[0] + to_origin[0], d[1] * nu + to_origin[1], d[2] * nu + to_origin[2]])
                    } else {
                        sum_zyx([me[0] - o[0], me[1] - o[1], me[2] - o[2]])
                    };
                    wrf(cx, c.wrapping_add(0x2c), sqrt_stored(sum));
                    let (length, tiny) = root_of(s);
                    let mut v = d;
                    let distance = if tiny {
                        0.0
                    } else {
                        let inverse = 1.0f32 / length;
                        v = [inverse * d[0], d[1] * inverse, d[2] * inverse];
                        length
                    };
                    wrf(cx, c.wrapping_add(0x18), distance);
                    if rd8(cx, ctx.wrapping_add(0x51)) != 0 {
                        for (k, f) in v.iter().enumerate() {
                            wrf(cx, c.wrapping_add(0x1c + 4 * k as u32), *f);
                        }
                    }
                }
            }
            let distance = rdf(cx, c.wrapping_add(0x18));
            if rdf(cx, ctx.wrapping_add(0x1c)) > distance {
                in_reach = true;
            } else {
                wr8(cx, c.wrapping_add(0x4c), 0);
                if f32::MAX > distance {
                    open = true;
                }
            }
        }
    }
    let retrying = !in_reach
        && !open
        && !sight
        && cx.actor(actor).o264() == 0
        && (cx.actor(actor).o28c() == NONE
            || (rd8(cx, flag) != 0 && count_w > 0 && (rd16(cx, scratch.wrapping_add(0xae)) as i16) < 8));
    let tries = if retrying { cx.actor(actor).o5e8().wrapping_add(1) } else { 0 };
    cx.actor_mut(actor).set_o5e8(tries);
    let mut chosen = NONE;
    let mut taken = false;
    if rd8(cx, ctx.wrapping_add(0x15)) != 0 && !in_reach {
        let r = cx.rng.next_u32() >> 16;
        chosen = ((r as i32).wrapping_mul(i32::from(count_w)) as u32) >> 16;
        wr8(cx, flag, 0);
        reset_keys(cx, actor);
        let c = cands.wrapping_add(i32::from(chosen as u16 as i16).wrapping_mul(0x78) as u32);
        if firing_position_forced_evaluation(cx, c, ctx, actor).await == 0 {
            return NONE;
        }
        taken = true;
    }
    if !taken {
        firing_position_pre_evaluate(cx, ctx, cands, actor, count).await;
        let mut order: Vec<u32> = (0..n).collect();
        cx.mem_write(CANDIDATE_COUNT, &(count as u16).to_le_bytes());
        wr32(cx, CANDIDATE_COUNT + 4, cands);
        {
            let shared = std::cell::RefCell::new(&mut *cx);
            x::math::qsort_elements(&mut order, &|a, b| firing_position_compare(&mut shared.borrow_mut(), a, b));
        }
        wrf(cx, ctx.wrapping_add(0x680), 0.0);
        let answer = firing_position_post_evaluate(cx, ctx, 0, actor).await;
        wr8(cx, ctx.wrapping_add(0x67c), answer);
        let mut best = 0.0f32;
        for i in 0..count_w.max(0) as usize {
            let index = order[i] as u16;
            let c = cands.wrapping_add(i32::from(index as i16).wrapping_mul(0x78) as u32);
            if rd8(cx, c.wrapping_add(0x4c)) == 0 {
                break;
            }
            if rd8(cx, ctx.wrapping_add(0x67c)) != 0 {
                let with_penalty = rdf(cx, c.wrapping_add(0x54)) + rdf(cx, ctx.wrapping_add(0x680));
                if best >= with_penalty {
                    break;
                }
            }
            if rd8(cx, ctx.wrapping_add(0x618)) != 0 {
                x::ai::firing_position_compute_line_of_sight(cx, actor, ctx, c).await;
            }
            let score = cx.mem_u32(c.wrapping_add(0x54));
            wr32(cx, c.wrapping_add(0x50), score);
            if firing_position_post_evaluate(cx, ctx, c, actor).await != 0 {
                let score = rdf(cx, c.wrapping_add(0x54));
                if score > best {
                    chosen = u32::from(index);
                    best = score;
                }
            }
        }
    }
    if chosen as u16 == 0xffff {
        return NONE;
    }
    let winner = cands.wrapping_add(i32::from(chosen as u16 as i16).wrapping_mul(0x78) as u32);
    if best_out != 0 {
        copy_bytes(cx, best_out, winner, 0x78);
    }
    let key = rd32(cx, winner.wrapping_add(4));
    if holder_out != 0 {
        let cache = rd32(cx, SIGHT_CACHE);
        let record = x::cache::hash_table_find_internal(cx, cache, key).await;
        let mut holder = NONE;
        if record != 0 {
            let size = rd32(cx, cache.wrapping_add(0x28));
            if size == 4 {
                holder = rd32(cx, record.wrapping_add(0xc));
            } else {
                logging::gap!((), "sim-ai gap: a sight-cache entry of {size} bytes ({:#x})", 0x260670);
            }
        }
        wr32(cx, holder_out, if holder == actor.raw() { NONE } else { holder });
    }
    let (pending, own) = {
        let a = cx.actor(actor);
        (a.o3f2() != 0, a.o220() != 0)
    };
    if pending && !own && rd8(cx, winner.wrapping_add(0x5b)) == 0 {
        cx.actor_mut(actor).set_o3f2(0);
    }
    if sight {
        let r = x::ai::actor_path_input_new(cx, actor).await;
        wr8(cx, scratch.wrapping_add(0x54), 0);
        wr16(cx, scratch.wrapping_add(0x90), 0xffff);
        wr16(cx, scratch.wrapping_add(0xae), 0);
        wr16(cx, scratch.wrapping_add(0x110b0), 0);
        wr16(cx, scratch.wrapping_add(0x70), 0);
        wr16(cx, scratch.wrapping_add(0x72), 0);
        let bsp = rd32(cx, BSP);
        let blocks = rd32(cx, bsp.wrapping_add(0xc4)) as i32;
        let element = if blocks > 0 { rd32(cx, bsp.wrapping_add(0xc8)) } else { 0 };
        wr32(cx, scratch.wrapping_add(0x8c), element);
        wr32(cx, scratch.wrapping_add(0x50), 0);
        wr8(cx, scratch.wrapping_add(0xac), 0);
        put_words(cx, scratch, &r);
        put_words(cx, scratch.wrapping_add(0x140b8), &[0; 7]);
        wr16(cx, scratch.wrapping_add(0x14188), 0);
        copy_bytes(cx, scratch.wrapping_add(0x140d4), ctx.wrapping_add(0x6a0), 0xb6);
        wr8(cx, flag, 1);
    }
    key
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use sim_world::{Rng, Tick};

    use super::*;
    use crate::cx::{Game, Objects, Players};
    use crate::entry::{Args, Ret};
    use crate::nav::Nav;
    use crate::records::Actor;
    use crate::store::Ai;
    use crate::tags::AiTags;
    use crate::x::{Host, HostFuture, Stores};

    const CTX: u32 = 0x1000;
    const CAND: u32 = 0x3000;
    const POINT: u32 = 0x5000;

    /// A host that records every callout (answering `answer`) and holds guest memory as bytes.
    #[derive(Default)]
    struct Probe {
        calls: Vec<(u32, Args)>,
        mem: BTreeMap<u32, u8>,
        answer: u32,
        /// Answers taken one by one before `answer` is.
        queue: Vec<u32>,
    }

    impl Host for Probe {
        fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
            self.calls.push((addr, args.clone()));
            let eax = if self.queue.is_empty() { self.answer } else { self.queue.remove(0) };
            Box::pin(async move { Ret::eax(eax) })
        }

        fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
            for (i, b) in out.iter_mut().enumerate() {
                *b = self.mem.get(&(addr + i as u32)).copied().unwrap_or(0);
            }
        }

        fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
            for (i, b) in bytes.iter().enumerate() {
                self.mem.insert(addr + i as u32, *b);
            }
        }
    }

    struct World {
        ai: Ai,
        objects: Objects,
        rng: Rng,
        tags: AiTags,
        probe: Probe,
        tick: u32,
    }

    impl World {
        fn new() -> Self {
            World { ai: Ai::new(), objects: Objects::default(), rng: Rng::new(1), tags: AiTags::default(), probe: Probe::default(), tick: 100 }
        }

        fn actor(&mut self) -> Handle {
            self.ai.actors.alloc(Actor::default()).expect("room")
        }

        fn put8(&mut self, at: u32, v: u8) {
            self.probe.mem.insert(at, v);
        }

        fn put16(&mut self, at: u32, v: u16) {
            for (i, b) in v.to_le_bytes().iter().enumerate() {
                self.probe.mem.insert(at + i as u32, *b);
            }
        }

        fn put32(&mut self, at: u32, v: u32) {
            for (i, b) in v.to_le_bytes().iter().enumerate() {
                self.probe.mem.insert(at + i as u32, *b);
            }
        }

        fn putf(&mut self, at: u32, v: f32) {
            self.put32(at, v.to_bits());
        }

        fn get8(&self, at: u32) -> u8 {
            self.probe.mem.get(&at).copied().unwrap_or(0)
        }

        fn get32(&self, at: u32) -> u32 {
            u32::from_le_bytes([0, 1, 2, 3].map(|i| self.get8(at + i)))
        }

        fn getf(&self, at: u32) -> f32 {
            f32::from_bits(self.get32(at))
        }

        /// A candidate that is valid, with the kind word `kind`, its position record at `POINT`.
        fn candidate(&mut self, kind: i16) {
            self.put8(CAND + 0x4c, 1);
            self.put8(CAND + 0x4d, 0);
            self.put16(CAND + 8, kind as u16);
            self.put32(CAND, POINT);
        }
    }

    fn drive<T>(f: impl Future<Output = T>) -> T {
        let mut f = std::pin::pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    macro_rules! with_cx {
        ($w:expr, $cx:ident, $body:expr) => {{
            let w = &mut $w;
            let players = Players::default();
            let game = Game::default();
            let nav = Nav::default();
            #[allow(unused_mut)]
            let mut $cx = AiCx {
                ai: &mut w.ai,
                objects: &mut w.objects,
                players: &players,
                game: &game,
                rng: &mut w.rng,
                tick: Tick::new(w.tick, 30),
                tags: &w.tags,
                nav: &nav,
                host: &mut w.probe,
            };
            drive(async { $body })
        }};
    }

    #[test]
    fn the_tables_are_the_guests() {
        assert_eq!(FIRST_TABLE.len(), 11);
        assert_eq!(SECOND_TABLE.len(), 6);
        assert_eq!(SECOND_TABLE[5], (-1, 0x25fb60));
        assert_eq!(FIRST_TABLE[0], (-1, 0x25dd50));
    }

    #[test]
    fn a_search_with_no_candidate_pays_and_answers_one() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        let r = with_cx!(w, cx, post_evaluator_hide(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 15.0));
        let r = with_cx!(w, cx, post_evaluator_vehicle_cover(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 25.0));
        let r = with_cx!(w, cx, post_evaluator_uncover(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 45.0));
        let r = with_cx!(w, cx, post_evaluator_attack(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 60.0));
        w.put8(CTX + 0x644, 1);
        let r = with_cx!(w, cx, post_evaluator_attack(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 66.0));
    }

    #[test]
    fn a_context_without_the_byte_asks_nothing() {
        let mut w = World::new();
        w.candidate(2);
        for f in [post_evaluator_hide, post_evaluator_vehicle_cover, post_evaluator_uncover, post_evaluator_attack] {
            assert_eq!(with_cx!(w, cx, f(&mut cx, CTX, CAND)), 1);
            assert_eq!(w.getf(CAND + 0x54), 0.0);
        }
        assert_eq!(with_cx!(w, cx, post_evaluator_hide(&mut cx, CTX, 0)), 1);
    }

    #[test]
    fn f25fd50_scores_by_kind_and_drops_a_clear_byte() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        for (kind, share) in [(0, 6.0), (1, 6.0), (2, 15.0), (3, 8.0), (4, 12.0), (5, 0.0), (-1, 0.0)] {
            w.candidate(kind);
            w.put8(CAND + 0x58, 1);
            w.putf(CAND + 0x54, 1.0);
            assert_eq!(with_cx!(w, cx, post_evaluator_hide(&mut cx, CTX, CAND)), 1);
            assert_eq!(w.getf(CAND + 0x54), 1.0 + share, "kind {kind}");
        }
        for (kind, share) in [(2, 12.0), (3, 4.0), (4, 10.0), (5, 0.0)] {
            w.candidate(kind);
            w.put8(CAND + 0x58, 0);
            w.putf(CAND + 0x54, 0.0);
            assert_eq!(with_cx!(w, cx, post_evaluator_hide(&mut cx, CTX, CAND)), 1);
            assert_eq!(w.getf(CAND + 0x54), share, "kind {kind}");
            assert_eq!(w.get8(CAND + 0x4d), 0);
        }
        w.candidate(0);
        assert_eq!(with_cx!(w, cx, post_evaluator_hide(&mut cx, CTX, CAND)), 0);
        assert_eq!((w.get8(CAND + 0x4c), w.get8(CAND + 0x4d)), (0, 1));
    }

    #[test]
    fn a_dropped_candidate_stays_valid_while_the_context_holds_its_byte() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        w.put8(CTX + 0x14, 1);
        w.candidate(0);
        assert_eq!(with_cx!(w, cx, post_evaluator_hide(&mut cx, CTX, CAND)), 1);
        assert_eq!((w.get8(CAND + 0x4c), w.get8(CAND + 0x4d)), (1, 1));
    }

    #[test]
    fn f25fd50_kind_one_drops_unless_the_position_has_its_bit() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        w.candidate(1);
        w.put8(POINT + 0xe, 0x10);
        assert_eq!(with_cx!(w, cx, post_evaluator_hide(&mut cx, CTX, CAND)), 1);
        w.put8(POINT + 0xe, 0);
        assert_eq!(with_cx!(w, cx, post_evaluator_hide(&mut cx, CTX, CAND)), 0);
    }

    #[test]
    fn f25fe50_scores_by_kind() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        for (kind, share) in [(0, 10.0), (1, 2.0), (2, 0.0), (3, 0.0), (4, 2.0), (9, 0.0)] {
            w.candidate(kind);
            w.putf(CAND + 0x54, 0.5);
            with_cx!(w, cx, post_evaluator_vehicle_cover(&mut cx, CTX, CAND));
            assert_eq!(w.getf(CAND + 0x54), 0.5 + share, "kind {kind}");
        }
    }

    #[test]
    fn f25fee0_scores_and_drops_by_the_reach() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        w.candidate(0);
        with_cx!(w, cx, post_evaluator_uncover(&mut cx, CTX, CAND));
        assert_eq!(w.getf(CAND + 0x54), 20.0);
        w.candidate(1);
        w.putf(CAND + 0x54, 0.0);
        with_cx!(w, cx, post_evaluator_uncover(&mut cx, CTX, CAND));
        assert_eq!(w.getf(CAND + 0x54), 10.0);
        // Reach 12.5 - 7.5 = 5, squared 25: a float of 30 is above it and drops, 20 does not.
        w.putf(CTX + 0x61c, 12.5);
        w.candidate(2);
        w.putf(CAND + 0x30, 20.0);
        assert_eq!(with_cx!(w, cx, post_evaluator_uncover(&mut cx, CTX, CAND)), 1);
        w.putf(CAND + 0x30, 30.0);
        assert_eq!(with_cx!(w, cx, post_evaluator_uncover(&mut cx, CTX, CAND)), 0);
        // A negative reach drops whatever the float.
        w.putf(CTX + 0x61c, 1.0);
        w.candidate(2);
        w.putf(CAND + 0x30, 0.0);
        assert_eq!(with_cx!(w, cx, post_evaluator_uncover(&mut cx, CTX, CAND)), 0);
    }

    #[test]
    fn f25ff90_scores_by_kind_and_the_context_byte() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        for (flag, k0, k1) in [(0u8, 15.0, 5.0), (1, 6.0, 2.5)] {
            w.put8(CTX + 0x644, flag);
            for (kind, share) in [(0, k0), (1, k1)] {
                w.candidate(kind);
                w.putf(CAND + 0x54, 0.0);
                with_cx!(w, cx, post_evaluator_attack(&mut cx, CTX, CAND));
                assert_eq!(w.getf(CAND + 0x54), share);
            }
        }
        w.put8(CTX + 0x644, 0);
        w.candidate(2);
        assert_eq!(with_cx!(w, cx, post_evaluator_attack(&mut cx, CTX, CAND)), 0);
        w.put8(CTX + 0x644, 1);
        w.candidate(2);
        assert_eq!(with_cx!(w, cx, post_evaluator_attack(&mut cx, CTX, CAND)), 1);
    }

    #[test]
    fn f25fc30_answers_and_stamps() {
        let mut w = World::new();
        assert_eq!(with_cx!(w, cx, post_evaluator_pursuit(&mut cx, CTX, 0)), 0);
        w.candidate(0);
        w.put8(CTX + 0x11, 1);
        assert_eq!(with_cx!(w, cx, post_evaluator_pursuit(&mut cx, CTX, CAND)), 1);
        assert_eq!(w.getf(CAND + 0x54), 0.0);
        w.put8(CTX + 0x11, 0);
        // The float +0x18 is 0 (under 6): stamped with this tick, rating 7. The context's byte +0x10 is clear,
        // so a stamped candidate is dropped (valid byte cleared) and answers 0.
        assert_eq!(with_cx!(w, cx, post_evaluator_pursuit(&mut cx, CTX, CAND)), 0);
        assert_eq!(w.get8(CAND + 0x4d), 1);
        // With the byte +0x14 held the drop leaves it valid; the stamp is this tick, so it adds nothing.
        w.candidate(0);
        w.put8(CTX + 0x14, 1);
        assert_eq!(with_cx!(w, cx, post_evaluator_pursuit(&mut cx, CTX, CAND)), 1);
        assert_eq!(w.getf(CAND + 0x54), 0.0);
    }

    #[test]
    fn f25fc30_unstamped_pays_and_rates_low() {
        let mut w = World::new();
        // A kind of 1 has no stamp: 15 for the context's byte +0x10, 10 for the stamp's share and
        // (4 - 0) * 5 for its rating.
        w.candidate(1);
        w.put8(CTX + 0x10, 1);
        assert_eq!(with_cx!(w, cx, post_evaluator_pursuit(&mut cx, CTX, CAND)), 1);
        assert_eq!(w.getf(CAND + 0x54), 45.0);
    }

    #[test]
    fn f2600e0_orders_candidates() {
        let mut w = World::new();
        w.put32(CANDIDATES, CAND);
        let at = |i: u32| CAND + i * CANDIDATE_BYTES;
        // Differing valid bytes: the invalid one first.
        w.put8(at(0) + 0x4c, 0);
        w.put8(at(1) + 0x4c, 1);
        assert!(with_cx!(w, cx, firing_position_compare(&mut cx, 0, 1)));
        assert!(!with_cx!(w, cx, firing_position_compare(&mut cx, 1, 0)));
        // Equal valid bytes, differing dropped bytes: the dropped one first.
        w.put8(at(0) + 0x4c, 1);
        w.put8(at(0) + 0x4d, 1);
        assert!(with_cx!(w, cx, firing_position_compare(&mut cx, 0, 1)));
        assert!(!with_cx!(w, cx, firing_position_compare(&mut cx, 1, 0)));
        // Equal flags: the higher score first.
        w.put8(at(0) + 0x4d, 0);
        w.putf(at(0) + 0x54, 1.0);
        w.putf(at(1) + 0x54, 2.0);
        assert!(with_cx!(w, cx, firing_position_compare(&mut cx, 0, 1)));
        assert!(!with_cx!(w, cx, firing_position_compare(&mut cx, 1, 0)));
        assert!(!with_cx!(w, cx, firing_position_compare(&mut cx, 1, 1)));
    }

    #[test]
    fn f260530_measures_a_near_candidate() {
        let mut w = World::new();
        w.putf(CTX + 0x620, 1.0);
        w.putf(CTX + 0x624, 2.0);
        w.putf(CTX + 0x628, 3.0);
        w.putf(CAND + 0xc, 4.0);
        w.putf(CAND + 0x10, 2.0);
        w.putf(CAND + 0x14, 3.0);
        with_cx!(w, cx, path_distance_to_target_flying_point(&mut cx, CAND, CTX));
        assert_eq!(w.getf(CAND + 0x28), 3.0);
        assert_eq!(w.getf(CAND + 0x34), 0.0);
        w.put8(CTX + 0x54, 1);
        with_cx!(w, cx, path_distance_to_target_flying_point(&mut cx, CAND, CTX));
        assert_eq!((w.getf(CAND + 0x34), w.getf(CAND + 0x38), w.getf(CAND + 0x3c)), (1.0, 0.0, 0.0));
    }

    #[test]
    fn f260530_leaves_a_far_candidate() {
        let mut w = World::new();
        w.putf(CAND + 0xc, 20.0);
        w.putf(CAND + 0x28, 7.0);
        with_cx!(w, cx, path_distance_to_target_flying_point(&mut cx, CAND, CTX));
        assert_eq!(w.getf(CAND + 0x28), 7.0);
    }

    #[test]
    fn f2600a0_runs_the_rows_of_the_kind_while_they_answer() {
        let mut w = World::new();
        let a = w.actor();
        w.candidate(0);
        // Kind 5 is in the rows `25fc30` (0x20) and `25fb60` (all). With the byte +0x10 clear, a stamped
        // candidate is dropped by `25fc30`, which answers 0 and stops before `25fb60`.
        w.put8(CTX, 5);
        assert_eq!(with_cx!(w, cx, firing_position_post_evaluate(&mut cx, CTX, CAND, a).await), 0);
        assert!(w.probe.calls.is_empty());
        // A kind with no row but the catch-all runs `25fb60`, which with every byte clear answers the valid byte.
        w.put8(CTX, 4);
        w.candidate(0);
        assert_eq!(with_cx!(w, cx, firing_position_post_evaluate(&mut cx, CTX, CAND, a).await), 1);
    }

    #[test]
    fn f25fb60_asks_the_look_of_a_sight_kind_context() {
        let mut w = World::new();
        let a = w.actor();
        w.candidate(0);
        w.put8(CTX + 0x56, 1);
        w.probe.answer = 1;
        w.put32(CAND + 4, 0x77);
        assert_eq!(with_cx!(w, cx, post_evaluator_flying(&mut cx, a, CTX, CAND).await), 1);
        assert_eq!(w.getf(CAND + 0x54), 15.0);
        let (addr, args) = w.probe.calls[0].clone();
        assert_eq!(addr, 0x29e050);
        assert_eq!((args.eax(), args.stack(0), args.stack(1), args.stack(2)), (CTX + 0x60c, POINT, 0x77, CTX + 0x6a0));
        // Not seen: dropped.
        w.probe.answer = 0;
        assert_eq!(with_cx!(w, cx, post_evaluator_flying(&mut cx, a, CTX, CAND).await), 0);
        assert_eq!(w.get8(CAND + 0x4d), 1);
        // No candidate: the context pays 15 and the answer is one.
        assert_eq!(with_cx!(w, cx, post_evaluator_flying(&mut cx, a, CTX, 0).await), 1);
        assert_eq!(w.getf(CTX + 0x680), 15.0);
    }

    #[test]
    fn f25fb60_has_no_look_without_its_bytes() {
        let mut w = World::new();
        let a = w.actor();
        w.candidate(0);
        assert_eq!(with_cx!(w, cx, post_evaluator_flying(&mut cx, a, CTX, CAND).await), 1);
        assert!(w.probe.calls.is_empty());
        // The sight byte +0x58 with the candidate's +0x59 clear asks nothing; set, it looks.
        w.put8(CTX + 0x58, 1);
        with_cx!(w, cx, post_evaluator_flying(&mut cx, a, CTX, CAND).await);
        assert!(w.probe.calls.is_empty());
        w.put8(CAND + 0x59, 1);
        with_cx!(w, cx, post_evaluator_flying(&mut cx, a, CTX, CAND).await);
        assert_eq!(w.probe.calls.len(), 1);
    }

    #[test]
    fn the_first_table_rows_of_a_kind_are_in_table_order() {
        let rows = |kind: u8| FIRST_TABLE.iter().filter(|r| row_applies(r.0, kind)).map(|r| r.1).collect::<Vec<_>>();
        assert_eq!(rows(5), vec![0x25dd50, 0x25e800]);
        // Kind 4: `25dd50` (all) and `25ec90` (0x10).
        assert_eq!(rows(4), vec![0x25dd50, 0x25ec90]);
    }

    #[test]
    fn f260160_drops_a_position_outside_the_bsp() {
        let mut w = World::new();
        let a = w.actor();
        const BSP_AT: u32 = 0x7000;
        const BLOCK: u32 = 0x7100;
        w.put32(BSP, BSP_AT);
        w.put32(BSP_AT + 0xc4, 1);
        w.put32(BSP_AT + 0xc8, BLOCK);
        w.put32(BLOCK, 2);
        w.put32(CAND, POINT);
        w.put32(POINT + 0x14, 2);
        assert_eq!(with_cx!(w, cx, firing_position_forced_evaluation(&mut cx, CAND, CTX, a).await), 0);
        assert_eq!((w.get8(CAND + 0x4c), w.get8(CAND + 0x4d)), (0, 1));
        assert!(w.probe.calls.is_empty());
        // An empty bsp block (count 0) drops a candidate too.
        w.put32(BSP_AT + 0xc4, 0);
        assert_eq!(with_cx!(w, cx, firing_position_forced_evaluation(&mut cx, CAND, CTX, a).await), 0);
        assert!(w.probe.calls.is_empty());
    }

    // The position search: `2601f0`, `2605d0`, `260670`. Guest addresses of the tests below stay apart: the pool
    // buffer is at `ARENA`, the scenario's blocks at `SCENE`.
    const ARENA: u32 = 0x4_0000;
    const SCENE: u32 = 0x8000;
    const FLAG: u32 = 0x9100;
    const SEARCH: u32 = 0x9200;

    /// The scenario with one block of one element of one position at `SCENE + 0x400` (at `x`, `y`, `z`), the
    /// structure bsp's block of four elements, and the arena the pool buffer takes.
    fn scene(w: &mut World, at: [f32; 3]) {
        const SETS: u32 = SCENE + 0x100;
        const ELEMENTS: u32 = SCENE + 0x200;
        const LIST: u32 = SCENE + 0x400;
        w.put32(0x4e0350, SCENE);
        w.put32(SCENE + 0x16c, SETS);
        w.put32(SETS + 0x28, 1);
        w.put32(SETS + 0x2c, LIST);
        w.put32(SETS + 0x34, ELEMENTS);
        w.put16(ELEMENTS + 0x38, 0);
        w.put16(ELEMENTS + 0x3a, 1);
        for (i, f) in at.iter().enumerate() {
            w.putf(LIST + 4 * i as u32, *f);
        }
        w.put16(LIST + 0xc, 0xffff);
        w.put32(LIST + 0x14, 1);
        w.put32(0x4e0348, SCENE + 0x600);
        w.put32(SCENE + 0x600 + 0xc4, 1);
        w.put32(SCENE + 0x600 + 0xc8, SCENE + 0x700);
        w.put32(SCENE + 0x700, 4);
        w.put32(0x510c44, ARENA);
        // The scenario point the search starts from: (1, 2, 3) in the world's frame.
        for (i, f) in [1.0f32, 2.0, 3.0].iter().enumerate() {
            w.putf(POINT + 4 * i as u32, *f);
        }
        w.put16(POINT + 0xc, 0xffff);
    }

    #[test]
    fn f2601f0_stops_without_a_squad_or_a_position() {
        let mut w = World::new();
        let a = w.actor();
        scene(&mut w, [1.0, 2.0, 3.0]);
        w.ai.actors.get_mut(a).unwrap().set_squad(u32::MAX);
        assert!(!with_cx!(w, cx, actor_nearby_firing_positions(&mut cx, a, POINT, 1, 5.0, 0.0).await));
        // A position index the bsp's block does not hold, with the byte `+0x229` clear.
        w.ai.actors.get_mut(a).unwrap().set_squad(5);
        assert!(!with_cx!(w, cx, actor_nearby_firing_positions(&mut cx, a, POINT, 4, 5.0, 0.0).await));
        assert!(!with_cx!(w, cx, actor_nearby_firing_positions(&mut cx, a, POINT, -1, 5.0, 0.0).await));
        assert!(w.probe.calls.is_empty());
    }

    #[test]
    fn f2601f0_walks_the_squads_positions_and_answers_a_clear_one() {
        let mut w = World::new();
        let a = w.actor();
        scene(&mut w, [1.0, 2.0, 3.0]);
        w.ai.actors.get_mut(a).unwrap().set_squad(5);
        w.probe.answer = 1;
        // No margin: a position within the radius answers at once, and no path state is started.
        assert!(with_cx!(w, cx, actor_nearby_firing_positions(&mut cx, a, POINT, 1, 5.0, 0.0).await));
        let calls: Vec<u32> = w.probe.calls.iter().map(|c| c.0).collect();
        assert_eq!(calls, vec![0x204ec0, 0x205010]);
        let (_, args) = &w.probe.calls[0];
        assert_eq!((args.edx(), args.stack(0), args.stack(1)), (5, 0xf, 1));
        assert!(!w.ai.scratch.ready, "the pool buffer is let go");
    }

    #[test]
    fn f2601f0_a_position_out_of_the_radius_is_not_taken() {
        let mut w = World::new();
        let a = w.actor();
        scene(&mut w, [10.0, 2.0, 3.0]);
        w.ai.actors.get_mut(a).unwrap().set_squad(5);
        // The walk gives the one position, then ends.
        w.probe.queue = vec![0, 1, 0xffff];
        assert!(!with_cx!(w, cx, actor_nearby_firing_positions(&mut cx, a, POINT, 1, 5.0, 0.0).await));
        assert_eq!(w.probe.calls.len(), 3);
        // Just inside: (4, 2, 3) is 3 away.
        scene(&mut w, [4.0, 2.0, 3.0]);
        w.probe.queue = vec![0, 1];
        assert!(with_cx!(w, cx, actor_nearby_firing_positions(&mut cx, a, POINT, 1, 5.0, 0.0).await));
    }

    #[test]
    fn f2601f0_looks_from_the_point_lifted_when_the_byte_is_set() {
        let mut w = World::new();
        let a = w.actor();
        scene(&mut w, [1.0, 2.0, 3.0]);
        {
            let rec = w.ai.actors.get_mut(a).unwrap();
            rec.set_squad(5);
            rec.set_o229(1);
            rec.set_unit(0x77);
        }
        w.probe.answer = 1;
        // The index is outside the block; the byte `+0x229` lets it stand.
        assert!(with_cx!(w, cx, actor_nearby_firing_positions(&mut cx, a, POINT, 9, 5.0, 3.0).await));
        let (addr, args) = w.probe.calls.last().unwrap().clone();
        assert_eq!(addr, 0x29e050);
        let frame = ARENA + 0x22974 - 0x100;
        assert_eq!((args.eax(), args.ebx(), args.stack(1), args.stack(2)), (frame + 0x70, 0x77, u32::MAX, 0));
        assert_eq!(args.stack(0), SCENE + 0x400);
        assert_eq!((w.getf(frame + 0x70), w.getf(frame + 0x74), w.getf(frame + 0x78)), (1.0, 2.0, 3.0 + LIFT));
    }

    #[test]
    fn f2605d0_an_actor_with_its_byte_set_settles_on_none() {
        let mut w = World::new();
        let a = w.actor();
        w.ai.actors.get_mut(a).unwrap().set_o7(1);
        assert_eq!(with_cx!(w, cx, actor_select_firing_position(&mut cx, a, CTX, 0, 0, ARENA, FLAG).await), NONE);
        assert!(w.probe.calls.is_empty());
    }

    #[test]
    fn the_array_sits_past_the_state_and_leaves_room_for_the_frame() {
        let mut w = World::new();
        assert_eq!(array_of(ARENA), ARENA + 0x14200);
        let (room, end, frame) = with_cx!(
            w,
            cx,
            (array_room(&cx, ARENA), array_of(ARENA) + array_room(&cx, ARENA) as u32 * CANDIDATE_BYTES, frame_of(&cx, ARENA))
        );
        assert_eq!(room, 0x1eb);
        assert!(end <= frame);
    }

    #[test]
    fn f260670_with_no_candidates_clears_the_keys() {
        let mut w = World::new();
        let a = w.actor();
        w.put32(0x4f55d0, SEARCH);
        w.put8(FLAG, 9);
        let r = with_cx!(w, cx, actor_select_firing_position_internal(&mut cx, a, CTX, CAND, 0, 0, 0, ARENA, FLAG).await);
        assert_eq!(r, NONE);
        assert_eq!((w.get8(SEARCH + 3), w.get8(FLAG)), (1, 0));
        let rec = w.ai.actors.get(a).unwrap();
        assert_eq!(rec.o3fe(), 3);
        for i in 0..4 {
            assert_eq!(&rec.bytes[0x402 + 6 * i..0x406 + 6 * i], &u32::MAX.to_le_bytes());
        }
    }

    #[test]
    fn f260670_normalises_the_offsets_and_leaves_an_invalid_candidate() {
        let mut w = World::new();
        let a = w.actor();
        w.put32(0x4f55d0, SEARCH);
        // The sight byte, the offset bytes `+0x54` and `+0x55`, kind 4: the first table's rows are `25dd50` and
        // `25ec90`, which pass over an invalid candidate.
        w.put8(CTX, 4);
        w.put8(CTX + 0x56, 1);
        w.put8(CTX + 0x54, 1);
        w.put8(CTX + 0x55, 1);
        for (i, f) in [1.0f32, 2.0, 3.0].iter().enumerate() {
            w.putf(CTX + 0x620 + 4 * i as u32, *f);
        }
        for (i, f) in [4.0f32, 6.0, 3.0].iter().enumerate() {
            w.putf(CAND + 0xc + 4 * i as u32, *f);
        }
        let r = with_cx!(w, cx, actor_select_firing_position_internal(&mut cx, a, CTX, CAND, 1, 0, 0, ARENA, FLAG).await);
        assert_eq!(r, NONE);
        let inverse = 1.0f32 / 5.0;
        // Retail has `30bf0` leave the vector unnormalised on a count of one candidate only through the sight
        // byte's own measure; here the offset is (3, 4, 0), length 5.
        for at in [0x34, 0x40] {
            assert_eq!((w.getf(CAND + at), w.getf(CAND + at + 4), w.getf(CAND + at + 8)), (3.0 * inverse, 4.0 * inverse, 0.0));
        }
        // The second table ran once with no candidate: the sight kind pays 15 and answers one.
        assert_eq!((w.getf(CTX + 0x680), w.get8(CTX + 0x67c)), (15.0, 1));
        // The candidates were set for the sort.
        assert_eq!((w.get32(CANDIDATE_COUNT), w.get32(CANDIDATE_COUNT + 4)), (1, CAND));
        assert_eq!(w.get8(CAND + 0x4c), 0);
    }

    #[test]
    fn set_byte_puts_a_byte_into_a_word() {
        let mut r = [0u32; 20];
        set_byte(&mut r, 0x45, 1);
        assert_eq!(r[0x44 / 4], 0x100);
        set_byte(&mut r, 0x45, 0);
        set_byte(&mut r, 0x47, 0xab);
        assert_eq!(r[0x44 / 4], 0xab00_0000);
    }

    #[test]
    fn the_x87_lengths_are_the_roots_of_their_sums() {
        assert_eq!(xzy_length([3.0, 4.0, 0.0]), (5.0, false));
        assert!(xzy_length([0.0, 0.0, 0.0]).1);
        assert_eq!(root_of(25.0), (5.0, false));
        assert_eq!(sqrt_stored(2.25), 1.5);
    }
}
