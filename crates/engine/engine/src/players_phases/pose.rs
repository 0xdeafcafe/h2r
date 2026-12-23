//! The first-person pose `0x16760c(user, slot)` (`ret 8`), the finish's
//! step 6 for a slot that animates, as typed Rust over guest calls.
//!
//! `B` is the user's block (`[0x4e9bc8] + 0x20cc * user`), `S` the slot
//! (`B + 0xc + 0x1010 * slot`), `M = S + 8` its animation manager, `U` the
//! slot's weapon handle (`S+4`), `W` the weapon object, `T` the weapon's
//! tag data, `E2` the weapon model's tag data (the entry of `T+0x2ac` that
//! [`weapon_model_index`] picks) and `E1` the selection's
//! (`[session+0x13c] + 0xbc * selection`). `pal` is the slot's palette bank, `[0x4e9bc4] +
//! ((slot + 2 user) << 12)`, `n` the node count `S+0x300`, `tmp` a scratch
//! channel record and `matrix` a scratch 13-word matrix, both on the
//! pose's frame. Read from `h2 disasm 0x16760c`:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | `U` `-1`: return. `W`, `T`, `E2`, `E1`; `tmp` reset (`1c62f0`, [`Channel::reset`]); `S+f4 != E2+48` or `S+f8 != E1+48`: the slot refresh | [`slot::refresh`] |
//! | 2 | `S+300` = the node count of `M`'s graph (`1cbd30`, [`node_count`]); `n` palette records filled from the identity record `[0x4687d8]`, then each model's nodes (`E2` over the indices `S+fc`, `E1` over `S+1fc`) laid over the slot their index names ([`overlay`]) | |
//! | 3 | `M` valid (`b6780`, [`manager_valid`]): the manager's base pose and the weapon's, then the element of `M` (`1c6440`, [`Channel::element`]); flag `b11` set | `1cd590`, `bd970` |
//! | 4 | the block timer `B+202c` restarted (`1d9240`, [`restart_timer`]) for `[45dc5c]` forward when the element has bit `0x10` at `+0x18`, else `[45dd30]` backward | |
//! | 5 | `B+202d` set and the timer's weight (`1d9370`) above `[45dbdc]`: the channels `S+98` and `S+b8` evaluated at the weight (the second at `(W+188 + [45dbbc]) * weight`) | `1d9370`, `1c6f60` |
//! | 6 | `S+da` set and the track `S+d8` found (`1cb490`): evaluated with the block's two aim floats (`1c7100`), `b11` on. `S+de` set and the track `S+dc` found with at least 9 frames (else both words `-1`): the four axes `B+2030`, `+2034`, `+2040`, `+2044` (the last two skipped when `b11`) each set a frame on `tmp` (`1c6560`, [`Channel::set_frame`]) and evaluate it at `weight * axis` (negated for a negative axis); then `S+e4` above `[45dbd8]` likewise | `1cb490`, `1c7100`, `1c6f60` |
//! | 7 | `S+e2` set and the track `S+e0` found: the frame (the weapon's reload counter from `W+226..22c`, or its clip's last frame) set on `tmp` and evaluated at 1.0 | `1cb490`, `100b40`, `1c6f60` |
//! | 8 | `B` bit 1 and the manager's `+65`: the manager's blend pose | `1cc2b0` |
//! | 9 | `B` bit 1 on; the matrix of `T+308` built (`1416c0`, [`identity_matrix`]); `S+304` = `n`; the slot's node matrices (`S+308`, 52 bytes each) from `1cbd80` (`S+2fc` and `S+2fe` both set) or `1cbd50` | `1cbd80`, `1cbd50` |
//! | 10 | slot 0: the unit's node `B+2094` `-1` clears `B` bit 2; else its matrix is copied to `B+2098` and its translation less `T+308` (`B+20c0`, `+20c4`, `+20c8`), `B` bit 2 on | |
//!
//! The animation evaluators and the matrix builders under it stay guest
//! calls ([`GUEST_CALLS`]); the manager's own are Rust in
//! [`crate::animation_manager`].
//!
//! **Registers.** Each call sets what its callee reads: `1cd590` reads `esi`
//! (the node count), `1c6f60` and `1c7100` take the channel in `ebx` and `esi`
//! respectively. The other saved values at `1c6f60` are listed at [`evaluate`].
//! `1cb490` reads `eax` (the manager) and `ebx` (0), `1cbd80`/`1cbd50`/`1cc2b0`
//! pass their `eax`, `ecx` and `edx` on as arguments, so each is set as retail
//! holds it (`ecx` of `1cbd80` is `S+2fc` in its low half over the third word
//! of `T+308`, which `1416c0` leaves; `edx` of `1cc2b0` is `S+300` in its
//! low half over `S`). `100b40` is called with `xmm0` and `xmm1` as retail
//! leaves them, and `xmm0` afterwards is the call's.
//!
//! **Floats.** SSE arithmetic is the Pentium III's ([`Sse`], MXCSR `0x1f80`).
//! A float retail passes through the x87 (`fld dword; fstp dword`) is
//! [`spill`]. The block timer is [`PoseBlend`](sim_players::seats::first_person::PoseBlend).
//!
//! **Frame.** The pose's frame lies under the caller's: the return word,
//! `ebp`, `0x78` bytes of locals and three saved registers ([`FRAME`]); `tmp`
//! is at `ebp - 0x44` and `matrix` at `ebp - 0x78`.
//!
//! **Not as retail.** The identity and node copies read each record whole
//! before writing it (retail's `movsd` runs word by word, which differs only
//! when a palette record overlaps its source).

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{GLOBALS_TAG, TAG_ENTRIES};
use guest_layout::tags::entry_layout;
use sim_players::seats::first_person::weapon_model_index;
use sim_tags::generated::layout::{
    Jmad, JmadAnimations, Matg, MatgPlayerRepresentations, Mode, ModeNodes, Weap, WeapFirstPerson, WeapMagazines,
};

use super::finish::{fp, half, put, put_half, spill, word};
use super::slot::{self, ONE};
use super::{BLOCK, ENGINE, Host, SLOT_STRIDE, USER_SIZE, blend, leaves, object_of};
use crate::animation_manager::{Channel, Manager};
use crate::light_constants::Sse;

/// `1cb490(eax manager, ebx 0; channel, name)`, `ret 8`: finds the manager's
/// animation for a name and binds it to the channel; `al` is whether it did.
pub const FIND_TRACK: u32 = 0x001c_b490;
/// `1cd590(esi nodes; manager, 0, weight, 0, bank, 0, 0)`, `ret 1c`: the
/// manager's base pose into the bank.
pub const BASE_POSE: u32 = 0x001c_d590;
/// `bd970(unit, model, manager, 0, nodes, bank)`: the weapon's pose layers.
pub const WEAPON_LAYERS: u32 = 0x000b_d970;
/// `1d9370(eax timer)`: the block timer's weight, in `xmm0`.
pub const TIMER_WEIGHT: u32 = 0x001d_9370;
/// `1c6f60(ebx channel; value, 0, nodes, bank)`, `ret 10`: evaluates a
/// channel into the bank.
pub const EVALUATE: u32 = 0x001c_6f60;
/// `1c7100(esi channel, ebx 0; a, b, weight, 0, nodes, bank)`: the aim
/// track's evaluation.
pub const EVALUATE_AIM: u32 = 0x001c_7100;
/// `100b40(eax 0, edx unit; 0)`, `ret 4`: the reload frame, in `ax`.
pub const RELOAD_FRAME: u32 = 0x0010_0b40;
/// `1cc2b0(eax bank + 800, ecx 0, edx nodes; manager, bank)`, `ret 8`.
pub const BLEND_POSE: u32 = 0x001c_c2b0;
/// `1cbd80(eax node, ecx, edx matrix; manager, matrices, bank)`, `ret c`.
pub const NODE_MATRICES: u32 = 0x001c_bd80;
/// `1cbd50(eax matrix, ecx bank, edx matrices; manager)`, `ret 4`.
pub const MATRICES: u32 = 0x001c_bd50;

/// Every function the pose calls as a guest call, less the slot refresh's
/// ([`slot::GUEST_CALLS`]) and the manager's
/// ([`crate::animation_manager::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    FIND_TRACK,
    BASE_POSE,
    WEAPON_LAYERS,
    TIMER_WEIGHT,
    EVALUATE,
    EVALUATE_AIM,
    RELOAD_FRAME,
    BLEND_POSE,
    NODE_MATRICES,
    MATRICES,
];

/// The frame the guest keeps under its caller's: the return word, `ebp`,
/// `0x78` bytes of locals and three saved registers.
pub const FRAME: u32 = 0x8c;

const NONE: u32 = u32::MAX;
const PALETTES: u32 = 0x004e_9bc4;
const IDENTITY: u32 = 0x0046_87d8;
const TIME: u32 = 0x0051_0c54;
const MXCSR: u32 = 0x1f80;
const F_ONE: u32 = 0x3f80_0000;

const TIMER_FORWARD: u32 = 0x0045_dc5c;
const TIMER_BACK: u32 = 0x0045_dd30;
const SMALL: u32 = 0x0045_dbdc;
const OFFSET: u32 = 0x0045_dbbc;
const AIM_FLOOR: u32 = 0x0045_dbd8;
const AIM_FRAME: u32 = 0x0045_dc18;
const RELOAD_SCALE: u32 = 0x0045_dc5c;
const RELOAD_ID_A: u32 = 0x0c00_0064;
const RELOAD_ID_B: u32 = 0x0b00_0065;
/// Frames a reload clip is held before it plays on, and a clip's least
/// aim length: the immediates of retail's `cmp ax, 2Ch` and `cmp [..], 9`.
const RELOAD_HOLD: i32 = 0x2c;
const AIM_FRAMES: i16 = 9;

/// The four axes: block offset, the frame for a positive and a negative
/// axis, and whether the weight is the first operand of the product.
enum Frame {
    Zero,
    One,
    At(u32),
}
const AXES: [(u32, Frame, Frame, bool); 4] = [
    (0x2030, Frame::Zero, Frame::One, true),
    (0x2034, Frame::At(0x0045_dbd4), Frame::At(0x0045_dc0c), false),
    (0x2040, Frame::At(0x0045_dc10), Frame::At(0x0045_dbf0), false),
    (0x2044, Frame::At(0x0045_dda8), Frame::At(0x0045_dbfc), false),
];

/// `1cbd30(eax manager) -> ax`: the node count of the manager's graph,
/// the word at `+0xc` of its tag data.
pub fn node_count(m: &dyn GuestMemory, manager: u32) -> Result<u32, MemFault> {
    let graph = Manager(manager).graph(|addr| m.u32(addr))?.graph;
    Ok(m.u16(Jmad::NODES_COUNT.at(graph))? as i16 as u32)
}

/// `b6780(eax manager) -> al`: the manager has a graph and its channel is
/// bound.
pub fn manager_valid(m: &dyn GuestMemory, manager: u32) -> Result<bool, MemFault> {
    if m.u32(manager.wrapping_add(0x68))? == NONE || m.u32(manager)? == NONE {
        return Ok(false);
    }
    Ok(m.u16(manager.wrapping_add(6))? != u16::MAX)
}

/// `1416c0(eax out, ecx vector)`: the 13-word matrix of a unit scale and
/// rotation (words 0, 1, 5 and 9 are 1.0, the rest 0) and the vector's three
/// words at `+0x28`.
pub fn identity_matrix(m: &mut dyn GuestMemory, out: u32, vector: u32) -> Result<(), MemFault> {
    let one = m.u32(ONE)?;
    for (i, v) in [one, one, 0, 0, 0, one, 0, 0, 0, one].into_iter().enumerate() {
        m.set_u32(out.wrapping_add(4 * i as u32), v)?;
    }
    for k in 0..3u32 {
        let v = m.u32(vector.wrapping_add(4 * k))?;
        m.set_u32(out.wrapping_add(0x28 + 4 * k), v)?;
    }
    Ok(())
}

/// The identity fill: `nodes` 32-byte records at `bank` from the identity
/// record.
pub fn fill(m: &mut dyn GuestMemory, bank: u32, nodes: u32) -> Result<(), MemFault> {
    let identity = m.u32(IDENTITY)?;
    for i in 0..nodes {
        let record = m.bytes(identity, 32)?;
        m.write(bank.wrapping_add(i.wrapping_mul(32)), &record)?;
    }
    Ok(())
}

/// One model's nodes over the palette: node `j` (96 bytes at `[model+0x4c]`)
/// lands in the slot the word at `indices + 4 j` names, unless that is
/// `0xffff`: its rotation (`+0x18`, 16 bytes), its translation (`+0xc`, 12
/// bytes) at `+0x10`, and 1.0 at `+0x1c`. The counter is a signed word.
pub fn overlay(m: &mut dyn GuestMemory, bank: u32, model: u32, indices: u32) -> Result<(), MemFault> {
    let model = Mode::at(model);
    let count = m.i32(model.addr_of(Mode::NODES_COUNT))?;
    let mut j = 0i16;
    while count > 0 && i32::from(j) < count {
        let step = i32::from(j) as u32;
        let name = m.u16(indices.wrapping_add(step.wrapping_mul(4)))?;
        let node = leaves::model_node(m, model, step)?;
        if name != u16::MAX {
            let at = bank.wrapping_add((i32::from(name as i16) as u32) << 5);
            let rotation = m.bytes(node.addr_of(ModeNodes::ORIENTATION), 16)?;
            m.write(at, &rotation)?;
            let translation = m.bytes(node.addr_of(ModeNodes::TRANSLATION), 12)?;
            m.write(at.wrapping_add(0x10), &translation)?;
            let one = m.u32(ONE)?;
            m.set_u32(at.wrapping_add(0x1c), one)?;
        }
        j = j.wrapping_add(1);
    }
    Ok(())
}

/// `1d9240(ecx timer; seconds, forward in bl)`: [`PoseBlend::restart`]
/// at the game time's ticks per second. Retail writes the three bytes on
/// every path but the untouched one, and never the third.
///
/// [`PoseBlend::restart`]: sim_players::seats::first_person::PoseBlend::restart
pub fn restart_timer(m: &mut dyn GuestMemory, timer: u32, seconds: u32, forward: bool) -> Result<(), MemFault> {
    let rate = m.u16(m.u32(TIME)?.wrapping_add(2))? as i16;
    let state = blend::read(m, timer)?;
    let new = state.restart(f32::from_bits(seconds), rate, forward);
    if new == state && state.duration != 0 {
        return Ok(());
    }
    blend::write(m, timer, new)
}

/// What a find call tells: `al`.
fn found(eax: u32) -> bool {
    eax & 0xff != 0
}

/// The pose of `user`'s slot. `below` is the stack the caller keeps below
/// its entry, its two argument words included; the pose's frame lies under
/// it.
pub async fn run(cx: &impl Host, below: u32, user: u32, slot: u32) -> Result<(), EntryError> {
    let inner = below.wrapping_add(FRAME);
    let call = |target: u32| GuestCall::new(target).reserve(inner);
    let ebp = cx.esp().wrapping_sub(below).wrapping_sub(8);
    let tmp = ebp.wrapping_sub(0x44);
    let matrix = ebp.wrapping_sub(0x78);
    let mut sse = Sse { mxcsr: MXCSR };

    let b = word(cx, BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE));
    let s = b.wrapping_add(0xc).wrapping_add(slot.wrapping_mul(SLOT_STRIDE));
    let unit = word(cx, s.wrapping_add(4))?;
    if unit == NONE {
        return Ok(());
    }
    let mgr = s.wrapping_add(8);

    // Step 1.
    let w = cx.read(|m| object_of(m, unit))?;
    // The guest captures the tag table before reading the weapon datum,
    // then reuses that table to resolve both render models.
    let tags = word(cx, TAG_ENTRIES.base)?;
    let weapon = Weap::at(word(cx, entry_layout::data_field(tags, word(cx, w)?))?);
    let selection = word(cx, b.wrapping_add(8))?;
    let mode = word(cx, word(cx, ENGINE)?.wrapping_add(8))?;
    let entry = slot::weapon_entry(cx, weapon, weapon_model_index(mode, selection))?;
    let globals = Matg::at(word(cx, GLOBALS_TAG.base)?);
    let player = slot::representation(cx, globals, selection)?;
    let model = |at| word(cx, entry_layout::data_field(tags, word(cx, at)?));
    let weapon_model = model(entry.addr_of(WeapFirstPerson::MODEL))?;
    let hands_model = model(player.addr_of(MatgPlayerRepresentations::FIRST_PERSON_HANDS))?;
    cx.write(|m| Channel(tmp).reset(m))?;
    if word(cx, s.wrapping_add(0xf4))? != word(cx, Mode::NODES_COUNT.at(weapon_model))?
        || word(cx, s.wrapping_add(0xf8))? != word(cx, Mode::NODES_COUNT.at(hands_model))?
    {
        slot::refresh(cx, inner.wrapping_add(8), user, slot).await?;
    }

    // Step 2.
    let nodes = cx.read(|m| node_count(m, mgr))?;
    let bank = word(cx, PALETTES)?.wrapping_add(slot.wrapping_add(user.wrapping_mul(2)) << 12);
    put(cx, s.wrapping_add(0x300), nodes)?;
    if (nodes as i32) > 0 {
        cx.write(|m| fill(m, bank, nodes))?;
    }
    cx.write(|m| overlay(m, bank, weapon_model, s.wrapping_add(0xfc)))?;
    cx.write(|m| overlay(m, bank, hands_model, s.wrapping_add(0x1fc)))?;

    // Steps 3 to 8, for a manager with a graph and a bound channel.
    if cx.read(|m| manager_valid(m, mgr))? {
        let count = word(cx, s.wrapping_add(0x300))?;
        cx.call(call(BASE_POSE).esi(count).args([mgr, 0, F_ONE, 0, bank, 0, 0])).await?;
        let count = word(cx, s.wrapping_add(0x300))?;
        cx.call(call(WEAPON_LAYERS).args([unit, weapon_model, mgr, 0, count, bank])).await?;
        let element = Channel(mgr).element(cx, inner).await?.unwrap_or(0);
        let live = element != 0 && cx.read(|m| m.u8(JmadAnimations::PLAYBACK_OPTIONS.at(element)))? & 0x10 != 0;

        // Step 4: the block timer.
        let seconds = spill(word(cx, if live { TIMER_FORWARD } else { TIMER_BACK })?);
        cx.write(|m| restart_timer(m, b.wrapping_add(0x202c), seconds, !live))?;

        // Step 5.
        let weighed = if cx.read(|m| m.u8(b.wrapping_add(0x202d)))? != 0 {
            let regs = cx.call(call(TIMER_WEIGHT).eax(b.wrapping_add(0x202c))).await?;
            let weight = regs.xmm0 as u32;
            fp("the weight", sse.above(weight, word(cx, SMALL)?)).then_some((weight, regs.ecx))
        } else {
            None
        };
        if let Some((weight, mut ecx)) = weighed {
            for channel in [s.wrapping_add(0x98), s.wrapping_add(0xb8)] {
                if !cx.read(|m| Channel(channel).is_bound(m))? {
                    continue;
                }
                let value = if channel == s.wrapping_add(0x98) {
                    spill(weight)
                } else {
                    let base = word(cx, w.wrapping_add(0x188))?;
                    let sum = fp("the weapon offset", sse.add(base, word(cx, OFFSET)?));
                    fp("the weapon offset", sse.mul(sum, weight))
                };
                // The channel check (b6760) only writes eax. Each evaluation
                // inherits ecx from the timer or the previous evaluation.
                ecx = evaluate(cx, inner, channel, value, [b, s, ecx], bank).await?;
            }

            // Step 6: `b11` is retail's flag byte `[ebp+0b]`.
            let mut b11 = false;
            if half(cx, s.wrapping_add(0xda))? != u16::MAX {
                let name = word(cx, s.wrapping_add(0xd8))?;
                if found(cx.call(call(FIND_TRACK).eax(mgr).ebx(0).args([tmp, name])).await?.eax) {
                    let args = [
                        spill(word(cx, b.wrapping_add(0x2040))?),
                        spill(word(cx, b.wrapping_add(0x2054))?),
                        spill(weight),
                        0,
                        word(cx, s.wrapping_add(0x300))?,
                        bank,
                    ];
                    cx.call(call(EVALUATE_AIM).esi(tmp).ebx(0).args(args)).await?;
                    b11 = true;
                }
            }
            if half(cx, s.wrapping_add(0xde))? != u16::MAX {
                let name = word(cx, s.wrapping_add(0xdc))?;
                if found(cx.call(call(FIND_TRACK).eax(mgr).ebx(0).args([tmp, name])).await?.eax) {
                    let element = Channel(tmp).element(cx, inner).await?.unwrap_or(0);
                    let frames = half(cx, JmadAnimations::FRAME_COUNT.at(element))? as i16;
                    if frames < AIM_FRAMES {
                        put_half(cx, s.wrapping_add(0xdc), u16::MAX)?;
                        put_half(cx, s.wrapping_add(0xde), u16::MAX)?;
                    } else {
                        axes(cx, inner, &mut sse, [b, s, tmp, bank, weight, element], b11).await?;
                    }
                }
            }
        }

        // Step 7.
        if half(cx, s.wrapping_add(0xe2))? != u16::MAX {
            let name = word(cx, s.wrapping_add(0xe0))?;
            if found(cx.call(call(FIND_TRACK).eax(mgr).ebx(0).args([tmp, name])).await?.eax) {
                let element = Channel(tmp).element(cx, inner).await?.unwrap_or(0);
                let frame = reload_frame(cx, inner, &mut sse, weapon, [w, mgr, unit, element]).await?;
                let seconds = fp("the frame", sse.int(frame));
                Channel(tmp).set_frame(cx, inner, seconds).await?;
                evaluate(cx, inner, tmp, F_ONE, [b, s, event_count(cx, element)?], bank).await?;
            }
        }

        // Step 8.
        if word(cx, b)? & 2 != 0 && cx.read(|m| m.u8(mgr.wrapping_add(0x65)))? != 0 {
            let edx = (s & !0xffff) | u32::from(half(cx, s.wrapping_add(0x300))?);
            cx.call(call(BLEND_POSE).eax(bank.wrapping_add(0x800)).ecx(0).edx(edx).args([mgr, bank])).await?;
        }
    }

    // Step 9.
    put(cx, b, word(cx, b)? | 2)?;
    let vector = weapon.addr_of(Weap::FIRST_PERSON_WEAPON_OFFSET);
    cx.write(|m| identity_matrix(m, matrix, vector))?;
    let third = word(cx, vector.wrapping_add(8))?;
    let node = half(cx, s.wrapping_add(0x2fc))?;
    let count = word(cx, s.wrapping_add(0x300))?;
    put(cx, s.wrapping_add(0x304), count)?;
    let matrices = s.wrapping_add(0x308);
    let flagged = half(cx, s.wrapping_add(0x2fe))?;
    if node != u16::MAX && flagged != u16::MAX {
        let ecx = (third & !0xffff) | u32::from(node);
        cx.call(call(NODE_MATRICES).eax(u32::from(flagged)).ecx(ecx).edx(matrix).args([mgr, matrices, bank])).await?;
    } else {
        cx.call(call(MATRICES).eax(matrix).ecx(bank).edx(matrices).args([mgr])).await?;
    }

    // Step 10.
    if slot == 0 {
        let at = word(cx, b.wrapping_add(0x2094))?;
        if at == NONE {
            put(cx, b, word(cx, b)? & !4)?;
        } else {
            let from = at.wrapping_mul(0x34).wrapping_add(s).wrapping_add(0x308);
            cx.write(|m| -> Result<(), MemFault> {
                for k in 0..13u32 {
                    let v = m.u32(from.wrapping_add(4 * k))?;
                    m.set_u32(b.wrapping_add(0x2098 + 4 * k), v)?;
                }
                Ok(())
            })?;
            for k in 0..3u32 {
                let here = b.wrapping_add(0x20c0 + 4 * k);
                let moved = fp("the node", sse.sub(word(cx, here)?, word(cx, vector.wrapping_add(4 * k))?));
                put(cx, here, moved)?;
            }
            put(cx, b, word(cx, b)? | 4)?;
        }
    }
    Ok(())
}

/// The bound channel's set-frame (1c6560) ends with 1c69b0. It stores
/// the event count over the saved ecx at 1c6a1f and pops it at 1c6ba1.
fn event_count(cx: &impl Host, element: u32) -> Result<u32, EntryError> {
    Ok(word(cx, JmadAnimations::FRAME_EVENTS_COUNT.at(element))?)
}

/// At 1678d7 through 167d67 the caller keeps the user block in esi
/// (167888), slot in edi (1678b1 or 167c46) and channel in ebx. The
/// weight overwrites the pushed ecx on the stack, not the register.
async fn evaluate(cx: &impl Host, inner: u32, channel: u32, value: u32, [b, s, ecx]: [u32; 3], bank: u32) -> Result<u32, EntryError> {
    let nodes = word(cx, s.wrapping_add(0x300))?;
    let call = GuestCall::new(EVALUATE).reserve(inner).ebx(channel).esi(b).edi(s).ecx(ecx);
    Ok(cx.call(call.args([value, 0, nodes, bank])).await?.ecx)
}

/// The four axes then the aim channel: each live axis sets a frame on
/// `tmp` and evaluates it at the weight times the axis (negated below 0).
async fn axes(
    cx: &impl Host,
    inner: u32,
    sse: &mut Sse,
    [b, s, tmp, bank, weight, element]: [u32; 6],
    skip_last: bool,
) -> Result<(), EntryError> {
    let constant = |c: &Frame| -> Result<u32, EntryError> {
        Ok(spill(match c {
            Frame::Zero => 0,
            Frame::One => F_ONE,
            Frame::At(at) => word(cx, *at)?,
        }))
    };
    for (k, (offset, positive, negative, weight_first)) in AXES.iter().enumerate() {
        if k == 2 && skip_last {
            break;
        }
        let axis = word(cx, b.wrapping_add(*offset))?;
        let up = fp("an axis", sse.above(axis, 0));
        if !up && !fp("an axis", sse.above(0, axis)) {
            continue;
        }
        let frame = constant(if up { positive } else { negative })?;
        Channel(tmp).set_frame(cx, inner, frame).await?;
        let axis = word(cx, b.wrapping_add(*offset))?;
        let product = if *weight_first {
            fp("an axis", sse.mul(weight, axis))
        } else {
            fp("an axis", sse.mul(axis, weight))
        };
        let value = if up { product } else { fp("an axis", sse.sub(0, product)) };
        evaluate(cx, inner, tmp, value, [b, s, event_count(cx, element)?], bank).await?;
    }
    let position = word(cx, s.wrapping_add(0xe4))?;
    if fp("the position", sse.above(position, word(cx, AIM_FLOOR)?)) {
        let frame = spill(word(cx, AIM_FRAME)?);
        Channel(tmp).set_frame(cx, inner, frame).await?;
        let value = fp("the position", sse.mul(position, weight));
        evaluate(cx, inner, tmp, value, [b, s, event_count(cx, element)?], bank).await?;
    }
    Ok(())
}

/// Step 7's frame: for a reload of the weapon's two reload clips the
/// counter `W+22c`, moved on toward the reload's end by the weapon's frame
/// (`100b40`) once it is held `0x2c` ticks; else the counter capped to the
/// clip's last frame (0 for a negative counter).
async fn reload_frame(
    cx: &impl Host,
    inner: u32,
    sse: &mut Sse,
    weapon: Weap,
    [w, mgr, unit, element]: [u32; 4],
) -> Result<i32, EntryError> {
    let reloading = half(cx, weapon.addr_of(Weap::WEAPON_TYPE))? == 2 && {
        let clip = word(cx, mgr.wrapping_add(0x7c))?;
        clip == RELOAD_ID_A || clip == RELOAD_ID_B
    };
    if !reloading {
        let counter = half(cx, w.wrapping_add(0x22c))? as i16;
        if counter < 0 {
            return Ok(0);
        }
        let last = i32::from(half(cx, JmadAnimations::FRAME_COUNT.at(element))? as i16) - 1;
        return Ok(last.min(i32::from(counter)));
    }
    let mut var = half(cx, w.wrapping_add(0x22c))?;
    let elapsed = half(cx, w.wrapping_add(0x228))?.wrapping_sub(half(cx, w.wrapping_add(0x226))?) as i16;
    if i32::from(elapsed) < RELOAD_HOLD {
        return Ok(i32::from(var as i16));
    }
    let one = word(cx, ONE)?;
    let magazine = word(cx, weapon.addr_of(Weap::MAGAZINES))?;
    let held = fp("the reload", sse.int(i32::from(elapsed) - RELOAD_HOLD));
    let scaled = fp("the reload", sse.mul(held, word(cx, RELOAD_SCALE)?));
    let scale = if fp("the reload", sse.above(scaled, one)) { one } else { scaled };
    let regs = cx
        .call(GuestCall::new(RELOAD_FRAME).reserve(inner).eax(0).edx(unit).xmm0(u128::from(scale)).xmm1(u128::from(one)).args([0]))
        .await?;
    let scale = regs.xmm0 as u32;
    let last = i32::from(half(cx, WeapMagazines::ROUNDS_LOADED_MAXIMUM.at(magazine))? as i16);
    let mut frame = regs.eax;
    if (frame as i16) > (last as i16) {
        frame = last as u32;
    }
    let delta = i32::from(frame as i16) - i32::from(var as i16);
    let moved = fp("the reload", sse.int(delta));
    let moved = fp("the reload", sse.mul(moved, scale));
    let step = simd::cvttss2si(&mut sse.mxcsr, moved).expect("masked SSE");
    var = u32::from(var).wrapping_add(step) as u16;
    Ok(i32::from(var as i16))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn overlay_reloads_the_node_table_after_each_palette_write() {
        let mut m = FakeGuest::new();
        let (model, first, second, indices) = (0x10000, 0x20000, 0x30000, 0x40000);
        m.put_u32(model + 0x48, 2).put_u32(model + 0x4c, first);
        m.put_u16(indices, 0).put_u16(indices + 4, 1).put_f32(ONE, 1.0);

        // Alias the first palette slot with the model's node pointer so the
        // first orientation copy redirects the lookup of node 1.
        let bank = model + 0x4c;
        m.put_u32(first + 0x18, second);
        m.put_f32(first + 0x60 + 0xc, 2.0).put_f32(second + 0x60 + 0xc, 3.0);
        overlay(&mut m, bank, model, indices).unwrap();
        assert_eq!(m.f32(bank + 0x20 + 0x10), Ok(3.0));
        assert_eq!(m.f32(bank + 0x20 + 0x1c), Ok(1.0));
    }
}
