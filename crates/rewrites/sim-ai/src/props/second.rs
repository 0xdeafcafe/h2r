//! Props, second (lane 20): `25fb60` to `260670`, the candidate evaluation of the target and
//! position search.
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

use crate::cx::AiCx;
use crate::entry::Port;
use crate::l2;
use crate::x;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x25fb60, "props::second::f25fb60"),
    (0x25fc30, "props::second::f25fc30"),
    (0x25fd50, "props::second::f25fd50"),
    (0x25fe50, "props::second::f25fe50"),
    (0x25fee0, "props::second::f25fee0"),
    (0x25ff90, "props::second::f25ff90"),
    (0x260060, "props::second::f260060"),
    (0x2600a0, "props::second::f2600a0"),
    (0x2600e0, "props::second::f2600e0"),
    (0x260160, "props::second::f260160"),
    (0x260530, "props::second::f260530"),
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
pub async fn f25fb60(cx: &mut AiCx<'_>, actor: Handle, ctx: u32, cand: u32) -> u8 {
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
                if x::ai::f29e050(cx, ctx.wrapping_add(0x60c), ebx, p0, p1, ctx.wrapping_add(0x6a0)).await {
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
pub fn f25fc30(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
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
pub fn f25fd50(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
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
pub fn f25fe50(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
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
pub fn f25fee0(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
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
pub fn f25ff90(cx: &mut AiCx<'_>, ctx: u32, cand: u32) -> u8 {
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

/// `260060` (`edi` a context, `ebx` a candidate, stack 0 an actor, stack 1 a flag; `ret 8`): calls the
/// first table's rows (`0x44ad94`) whose kind mask holds the context's kind (the byte at `+0`; the mask is
/// a signed word, the bit is `1 << (kind & 31)`), in table order, each as `(actor, ctx, flag, cand)`.
pub async fn f260060(cx: &mut AiCx<'_>, ctx: u32, cand: u32, actor: Handle, flag: u32) {
    for &(mask, function) in FIRST_TABLE {
        let bit = 1i32.wrapping_shl(u32::from(rd8(cx, ctx)) & 31);
        if i32::from(mask) & bit != 0 {
            x::ai::props_first_table(cx, function, ctx, cand, actor, flag).await;
        }
    }
}

/// `2600a0` (`edi` a context, `ebx` a candidate, stack 0 an actor; `ret 4`): calls the second table's rows
/// (`0x44adf4`) whose kind mask holds the context's kind, in table order, each as `(actor, ctx, cand)`,
/// while the one before answered nonzero; the byte answered is the last call's, one when none was made.
pub async fn f2600a0(cx: &mut AiCx<'_>, ctx: u32, cand: u32, actor: Handle) -> u8 {
    let mut answer = 1u8;
    for &(mask, function) in SECOND_TABLE {
        let bit = 1i32.wrapping_shl(u32::from(rd8(cx, ctx)) & 31);
        if i32::from(mask) & bit != 0 {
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
        0x25ff90 => f25ff90(cx, ctx, cand),
        0x25fee0 => f25fee0(cx, ctx, cand),
        0x25fd50 => f25fd50(cx, ctx, cand),
        0x25fc30 => f25fc30(cx, ctx, cand),
        0x25fe50 => f25fe50(cx, ctx, cand),
        0x25fb60 => f25fb60(cx, actor, ctx, cand).await,
        other => panic!("sim-ai: the table at 0x44adf4 holds {other:#x}"),
    }
}

/// `2600e0` (stack 0 and 1 two indices into the candidate array `[0x51eca0]`, stack 2 unused; `ret 0xc`):
/// whether candidate `a` sorts before `b` (the sort `13da70` takes). A pair that differs in the valid byte
/// (`+0x4c`) puts the invalid one first; one that differs in the dropped byte (`+0x4d`) puts the dropped
/// one first; else the higher score (`+0x54`) is first.
pub fn f2600e0(cx: &mut AiCx<'_>, a: u32, b: u32) -> bool {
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
pub async fn f260160(cx: &mut AiCx<'_>, cand: u32, ctx: u32, actor: Handle) -> u8 {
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
        f260060(cx, ctx, cand, actor, 1).await;
        if rd8(cx, cand.wrapping_add(0x4c)) != 0 {
            if rd8(cx, ctx.wrapping_add(0x618)) != 0 {
                x::ai::f25f7b0(cx, actor, ctx, cand).await;
            }
            let score = cx.mem_u32(cand.wrapping_add(0x54));
            cx.set_mem_u32(cand.wrapping_add(0x50), score);
            let answer = f2600a0(cx, ctx, cand, actor).await;
            wr8(cx, cand.wrapping_add(0x4c), answer);
        }
    }
    rd8(cx, cand.wrapping_add(0x4c))
}

/// `260530` (`eax` a candidate, `edi` a context): the candidate's offset from the context's origin
/// (`+0x620`, the candidate's position at `+0xc`): the squared length summed z, y, x, and when under 400
/// the offset is normalised (`30bf0`), its length stored at `+0x28`, and with the context's byte `+0x54`
/// set the direction stored at `+0x34`.
pub fn f260530(cx: &mut AiCx<'_>, cand: u32, ctx: u32) {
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
    }

    impl Host for Probe {
        fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
            self.calls.push((addr, args.clone()));
            let eax = self.answer;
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
        let r = with_cx!(w, cx, f25fd50(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 15.0));
        let r = with_cx!(w, cx, f25fe50(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 25.0));
        let r = with_cx!(w, cx, f25fee0(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 45.0));
        let r = with_cx!(w, cx, f25ff90(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 60.0));
        w.put8(CTX + 0x644, 1);
        let r = with_cx!(w, cx, f25ff90(&mut cx, CTX, 0));
        assert_eq!((r, w.getf(CTX + 0x680)), (1, 66.0));
    }

    #[test]
    fn a_context_without_the_byte_asks_nothing() {
        let mut w = World::new();
        w.candidate(2);
        for f in [f25fd50, f25fe50, f25fee0, f25ff90] {
            assert_eq!(with_cx!(w, cx, f(&mut cx, CTX, CAND)), 1);
            assert_eq!(w.getf(CAND + 0x54), 0.0);
        }
        assert_eq!(with_cx!(w, cx, f25fd50(&mut cx, CTX, 0)), 1);
    }

    #[test]
    fn f25fd50_scores_by_kind_and_drops_a_clear_byte() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        for (kind, share) in [(0, 6.0), (1, 6.0), (2, 15.0), (3, 8.0), (4, 12.0), (5, 0.0), (-1, 0.0)] {
            w.candidate(kind);
            w.put8(CAND + 0x58, 1);
            w.putf(CAND + 0x54, 1.0);
            assert_eq!(with_cx!(w, cx, f25fd50(&mut cx, CTX, CAND)), 1);
            assert_eq!(w.getf(CAND + 0x54), 1.0 + share, "kind {kind}");
        }
        for (kind, share) in [(2, 12.0), (3, 4.0), (4, 10.0), (5, 0.0)] {
            w.candidate(kind);
            w.put8(CAND + 0x58, 0);
            w.putf(CAND + 0x54, 0.0);
            assert_eq!(with_cx!(w, cx, f25fd50(&mut cx, CTX, CAND)), 1);
            assert_eq!(w.getf(CAND + 0x54), share, "kind {kind}");
            assert_eq!(w.get8(CAND + 0x4d), 0);
        }
        w.candidate(0);
        assert_eq!(with_cx!(w, cx, f25fd50(&mut cx, CTX, CAND)), 0);
        assert_eq!((w.get8(CAND + 0x4c), w.get8(CAND + 0x4d)), (0, 1));
    }

    #[test]
    fn a_dropped_candidate_stays_valid_while_the_context_holds_its_byte() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        w.put8(CTX + 0x14, 1);
        w.candidate(0);
        assert_eq!(with_cx!(w, cx, f25fd50(&mut cx, CTX, CAND)), 1);
        assert_eq!((w.get8(CAND + 0x4c), w.get8(CAND + 0x4d)), (1, 1));
    }

    #[test]
    fn f25fd50_kind_one_drops_unless_the_position_has_its_bit() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        w.candidate(1);
        w.put8(POINT + 0xe, 0x10);
        assert_eq!(with_cx!(w, cx, f25fd50(&mut cx, CTX, CAND)), 1);
        w.put8(POINT + 0xe, 0);
        assert_eq!(with_cx!(w, cx, f25fd50(&mut cx, CTX, CAND)), 0);
    }

    #[test]
    fn f25fe50_scores_by_kind() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        for (kind, share) in [(0, 10.0), (1, 2.0), (2, 0.0), (3, 0.0), (4, 2.0), (9, 0.0)] {
            w.candidate(kind);
            w.putf(CAND + 0x54, 0.5);
            with_cx!(w, cx, f25fe50(&mut cx, CTX, CAND));
            assert_eq!(w.getf(CAND + 0x54), 0.5 + share, "kind {kind}");
        }
    }

    #[test]
    fn f25fee0_scores_and_drops_by_the_reach() {
        let mut w = World::new();
        w.put8(CTX + 0x618, 1);
        w.candidate(0);
        with_cx!(w, cx, f25fee0(&mut cx, CTX, CAND));
        assert_eq!(w.getf(CAND + 0x54), 20.0);
        w.candidate(1);
        w.putf(CAND + 0x54, 0.0);
        with_cx!(w, cx, f25fee0(&mut cx, CTX, CAND));
        assert_eq!(w.getf(CAND + 0x54), 10.0);
        // Reach 12.5 - 7.5 = 5, squared 25: a float of 30 is above it and drops, 20 does not.
        w.putf(CTX + 0x61c, 12.5);
        w.candidate(2);
        w.putf(CAND + 0x30, 20.0);
        assert_eq!(with_cx!(w, cx, f25fee0(&mut cx, CTX, CAND)), 1);
        w.putf(CAND + 0x30, 30.0);
        assert_eq!(with_cx!(w, cx, f25fee0(&mut cx, CTX, CAND)), 0);
        // A negative reach drops whatever the float.
        w.putf(CTX + 0x61c, 1.0);
        w.candidate(2);
        w.putf(CAND + 0x30, 0.0);
        assert_eq!(with_cx!(w, cx, f25fee0(&mut cx, CTX, CAND)), 0);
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
                with_cx!(w, cx, f25ff90(&mut cx, CTX, CAND));
                assert_eq!(w.getf(CAND + 0x54), share);
            }
        }
        w.put8(CTX + 0x644, 0);
        w.candidate(2);
        assert_eq!(with_cx!(w, cx, f25ff90(&mut cx, CTX, CAND)), 0);
        w.put8(CTX + 0x644, 1);
        w.candidate(2);
        assert_eq!(with_cx!(w, cx, f25ff90(&mut cx, CTX, CAND)), 1);
    }

    #[test]
    fn f25fc30_answers_and_stamps() {
        let mut w = World::new();
        assert_eq!(with_cx!(w, cx, f25fc30(&mut cx, CTX, 0)), 0);
        w.candidate(0);
        w.put8(CTX + 0x11, 1);
        assert_eq!(with_cx!(w, cx, f25fc30(&mut cx, CTX, CAND)), 1);
        assert_eq!(w.getf(CAND + 0x54), 0.0);
        w.put8(CTX + 0x11, 0);
        // The float +0x18 is 0 (under 6): stamped with this tick, rating 7. The context's byte +0x10 is clear,
        // so a stamped candidate is dropped (valid byte cleared) and answers 0.
        assert_eq!(with_cx!(w, cx, f25fc30(&mut cx, CTX, CAND)), 0);
        assert_eq!(w.get8(CAND + 0x4d), 1);
        // With the byte +0x14 held the drop leaves it valid; the stamp is this tick, so it adds nothing.
        w.candidate(0);
        w.put8(CTX + 0x14, 1);
        assert_eq!(with_cx!(w, cx, f25fc30(&mut cx, CTX, CAND)), 1);
        assert_eq!(w.getf(CAND + 0x54), 0.0);
    }

    #[test]
    fn f25fc30_unstamped_pays_and_rates_low() {
        let mut w = World::new();
        // A kind of 1 has no stamp: 15 for the context's byte +0x10, 10 for the stamp's share and
        // (4 - 0) * 5 for its rating.
        w.candidate(1);
        w.put8(CTX + 0x10, 1);
        assert_eq!(with_cx!(w, cx, f25fc30(&mut cx, CTX, CAND)), 1);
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
        assert!(with_cx!(w, cx, f2600e0(&mut cx, 0, 1)));
        assert!(!with_cx!(w, cx, f2600e0(&mut cx, 1, 0)));
        // Equal valid bytes, differing dropped bytes: the dropped one first.
        w.put8(at(0) + 0x4c, 1);
        w.put8(at(0) + 0x4d, 1);
        assert!(with_cx!(w, cx, f2600e0(&mut cx, 0, 1)));
        assert!(!with_cx!(w, cx, f2600e0(&mut cx, 1, 0)));
        // Equal flags: the higher score first.
        w.put8(at(0) + 0x4d, 0);
        w.putf(at(0) + 0x54, 1.0);
        w.putf(at(1) + 0x54, 2.0);
        assert!(with_cx!(w, cx, f2600e0(&mut cx, 0, 1)));
        assert!(!with_cx!(w, cx, f2600e0(&mut cx, 1, 0)));
        assert!(!with_cx!(w, cx, f2600e0(&mut cx, 1, 1)));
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
        with_cx!(w, cx, f260530(&mut cx, CAND, CTX));
        assert_eq!(w.getf(CAND + 0x28), 3.0);
        assert_eq!(w.getf(CAND + 0x34), 0.0);
        w.put8(CTX + 0x54, 1);
        with_cx!(w, cx, f260530(&mut cx, CAND, CTX));
        assert_eq!((w.getf(CAND + 0x34), w.getf(CAND + 0x38), w.getf(CAND + 0x3c)), (1.0, 0.0, 0.0));
    }

    #[test]
    fn f260530_leaves_a_far_candidate() {
        let mut w = World::new();
        w.putf(CAND + 0xc, 20.0);
        w.putf(CAND + 0x28, 7.0);
        with_cx!(w, cx, f260530(&mut cx, CAND, CTX));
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
        assert_eq!(with_cx!(w, cx, f2600a0(&mut cx, CTX, CAND, a).await), 0);
        assert!(w.probe.calls.is_empty());
        // A kind with no row but the catch-all runs `25fb60`, which with every byte clear answers the valid byte.
        w.put8(CTX, 4);
        w.candidate(0);
        assert_eq!(with_cx!(w, cx, f2600a0(&mut cx, CTX, CAND, a).await), 1);
    }

    #[test]
    fn f25fb60_asks_the_look_of_a_sight_kind_context() {
        let mut w = World::new();
        let a = w.actor();
        w.candidate(0);
        w.put8(CTX + 0x56, 1);
        w.probe.answer = 1;
        w.put32(CAND + 4, 0x77);
        assert_eq!(with_cx!(w, cx, f25fb60(&mut cx, a, CTX, CAND).await), 1);
        assert_eq!(w.getf(CAND + 0x54), 15.0);
        let (addr, args) = w.probe.calls[0].clone();
        assert_eq!(addr, 0x29e050);
        assert_eq!((args.eax(), args.stack(0), args.stack(1), args.stack(2)), (CTX + 0x60c, POINT, 0x77, CTX + 0x6a0));
        // Not seen: dropped.
        w.probe.answer = 0;
        assert_eq!(with_cx!(w, cx, f25fb60(&mut cx, a, CTX, CAND).await), 0);
        assert_eq!(w.get8(CAND + 0x4d), 1);
        // No candidate: the context pays 15 and the answer is one.
        assert_eq!(with_cx!(w, cx, f25fb60(&mut cx, a, CTX, 0).await), 1);
        assert_eq!(w.getf(CTX + 0x680), 15.0);
    }

    #[test]
    fn f25fb60_has_no_look_without_its_bytes() {
        let mut w = World::new();
        let a = w.actor();
        w.candidate(0);
        assert_eq!(with_cx!(w, cx, f25fb60(&mut cx, a, CTX, CAND).await), 1);
        assert!(w.probe.calls.is_empty());
        // The sight byte +0x58 with the candidate's +0x59 clear asks nothing; set, it looks.
        w.put8(CTX + 0x58, 1);
        with_cx!(w, cx, f25fb60(&mut cx, a, CTX, CAND).await);
        assert!(w.probe.calls.is_empty());
        w.put8(CAND + 0x59, 1);
        with_cx!(w, cx, f25fb60(&mut cx, a, CTX, CAND).await);
        assert_eq!(w.probe.calls.len(), 1);
    }

    #[test]
    fn f260060_calls_the_rows_of_the_context_kind_in_order() {
        let mut w = World::new();
        let a = w.actor();
        w.put8(CTX, 5);
        with_cx!(w, cx, f260060(&mut cx, CTX, CAND, a, 1).await);
        let called: Vec<u32> = w.probe.calls.iter().map(|c| c.0).collect();
        assert_eq!(called, vec![0x25dd50, 0x25e800]);
        let args = &w.probe.calls[1].1;
        assert_eq!((args.stack(0), args.stack(1), args.stack(2), args.stack(3)), (a.raw(), CTX, 1, CAND));
        assert_eq!((args.edi(), args.ebx()), (CTX, CAND));
    }

    #[test]
    fn f260160_rates_a_candidate_through_both_tables() {
        let mut w = World::new();
        let a = w.actor();
        // The structure bsp holds a block of 4 positions; the candidate's position has index 2.
        const BSP_AT: u32 = 0x7000;
        const BLOCK: u32 = 0x7100;
        w.put32(BSP, BSP_AT);
        w.put32(BSP_AT + 0xc4, 1);
        w.put32(BSP_AT + 0xc8, BLOCK);
        w.put32(BLOCK, 4);
        w.put32(CAND, POINT);
        w.put32(POINT + 0x14, 2);
        w.putf(CAND + 0x54, 9.0);
        // Kind 4: the first table's rows with the bit: `25dd50` (all) and `25ec90` (0x10).
        w.put8(CTX, 4);
        assert_eq!(with_cx!(w, cx, f260160(&mut cx, CAND, CTX, a).await), 1);
        let called: Vec<u32> = w.probe.calls.iter().map(|c| c.0).collect();
        assert_eq!(called, vec![0x25dd50, 0x25ec90]);
        assert_eq!((w.get8(CAND + 0x4c), w.get8(CAND + 0x4d)), (1, 0));
        assert_eq!((w.getf(CAND + 0x54), w.getf(CAND + 0x50)), (0.0, 0.0));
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
        assert_eq!(with_cx!(w, cx, f260160(&mut cx, CAND, CTX, a).await), 0);
        assert_eq!((w.get8(CAND + 0x4c), w.get8(CAND + 0x4d)), (0, 1));
        assert!(w.probe.calls.is_empty());
        // The context's byte +0x56 skips the bound; kind 0 goes through the tables.
        w.put8(CTX + 0x56, 1);
        w.put32(POINT + 0x14, 9);
        with_cx!(w, cx, f260160(&mut cx, CAND, CTX, a).await);
        assert!(!w.probe.calls.is_empty());
        // An empty bsp block (count 0) drops a candidate too.
        w.put8(CTX + 0x56, 0);
        w.put32(BSP_AT + 0xc4, 0);
        w.probe.calls.clear();
        assert_eq!(with_cx!(w, cx, f260160(&mut cx, CAND, CTX, a).await), 0);
        assert!(w.probe.calls.is_empty());
    }
}
