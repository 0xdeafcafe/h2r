//! The manager's transition install `0x1cd070(eax word3, ecx manager; word0,
//! word1, word2, flags, setup)`, `ret 0x14`, and the small channel functions
//! it calls. `al` is the answer: whether it installed anything. Read from
//! `h2 disasm`:
//!
//! | Function | Entry | Does |
//! |---|---|---|
//! | [`Manager::install_transition`] | `1cd070` | selects the action for the four words (`+0x70`, `+0x74`, `+0x78`, `+0x7c` of the manager); installs it on the primary channel and the overlay on the secondary; keeps the playback fraction of the outgoing clip; stores the words and, when the mode, class or weapon type changed, asks for the state's resources |
//! | [`select_clip`] | `1c6470(eax channel, ecx graph, edx flags; clip, name, b0, b1, b2)`, `ret 0x14` | binds a clip to a channel, 0 when the graph or the clip's element is none |
//! | [`Manager::setup_clip`] | `1cb410(eax manager, ebx flags; channel, clip, name, b0, b1, b2)`, `ret 0x18` | [`remap_clip`](crate::graph_clips::remap_clip) (flag `0x10`), [`select_clip`], the frame 0 (`4`), the speed 1 (`8`) |
//! | [`channel_ready`] | `1c7300(esi channel)` | true for a channel with no clip, else whether bit 0 of its element's `+0x18` is clear |
//! | [`channel_running`] | `e6800(eax channel)`, inverted | playing (playback bit 0) and neither stopped nor ended (status bits 0 and 3 clear) |
//! | [`Manager::clear_channels`] | `1ccba0(eax manager)` | the three channels reset |
//!
//! The flags the install tests (`flags`): `0x10` clears the channels first,
//! `0x4` installs even when the selection fails (the words are stored),
//! `0x8` makes a selection fail, `0x20` and `0x40` keep the old clip's
//! position (`0x40` mirrored), `0x100` skips the overlay search, `0x200`
//! skips the transition search, `0x400` lets a running primary channel hold
//! the transition. The frame is `0x60` below the entry (`sub esp, 38h` and
//! four pushes under the five arguments and the return word), where the
//! guest callees read and write the words (`+0x28`..`+0x34`), the out words
//! (`+0x38`..`+0x44`), the clip (`+0x18`), the overlay clip (`+0x1c`,
//! `+0x20`), the playback fraction (`+0x4c`) and the flag (`+0x50`); every
//! guest call is made at `below + 0x60`.
//!
//! The guest calls left are the declared callees [`SELECT_ACTION`],
//! [`FIND_TRANSITION`], [`FIND_OVERLAY`], [`REARM_OVERLAY`] and
//! [`STATE_PREDICT`].

use std::cmp::Ordering::Greater;

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::TAG_ENTRIES;
use sim_core::det::comiss;

use super::{Channel, Manager, ONE, SMALL};
use crate::graph_clips::{remap_clip, resolve_element};
use crate::players_phases::Host;

/// `1cc3f0(eax manager, ecx &out words, edx &words; word0, word1, word2, word3, flags, &clip)`, `ret 0x18`: the action selection.
pub const SELECT_ACTION: u32 = 0x001c_c3f0;
/// `1ccda0(ebx manager; &fraction, word0, word3, &flag)`, `ret 0x10`: the transition search, `eax` a pointer to its clip.
pub const FIND_TRANSITION: u32 = 0x001c_cda0;
/// `1cccd0(ecx word3, ebx &flag; manager, word0, word1, word2, &clip)`, `ret 0x14`: the overlay search, `eax` a pointer to its clip.
pub const FIND_OVERLAY: u32 = 0x001c_ccd0;
/// `1ce010(ebx manager)`: the overlay's offset from the primary's position.
pub const REARM_OVERLAY: u32 = 0x001c_e010;
/// `1ce180(ecx word1, edx word2, edi manager; word0, 1, 1)`, `ret 0xc`: the state's resource requests.
pub const STATE_PREDICT: u32 = 0x001c_e180;

const NONE: u32 = u32::MAX;
const NONE16: u16 = u16::MAX;
const EPSILON: u32 = 0x0045_dbd8;

/// The arguments of `1cd070`.
#[derive(Clone, Copy)]
pub struct Transition {
    /// The manager's `+0x70`, `+0x74`, `+0x78` words (the stack words) and
    /// `+0x7c` (`eax`).
    pub words: [u32; 4],
    pub flags: u32,
    /// `1cb410`'s `ebx`.
    pub setup: u32,
}

/// `1c6470`: a clip bound to `channel`. `flags` is `edx`; the bytes are the
/// three stack words after the name, the first two as bytes, the last as a
/// signed byte.
pub(crate) fn select_clip(
    mem: &mut dyn GuestMemory,
    channel: u32,
    graph: u32,
    flags: u32,
    clip: u32,
    name: u32,
    bytes: [u32; 3],
) -> Result<bool, MemFault> {
    if graph == NONE || (clip >> 16) as u16 == NONE16 {
        return Ok(false);
    }
    let at = |o: u32| channel.wrapping_add(o);
    mem.set_u16(at(4), NONE16)?;
    mem.set_u16(at(6), NONE16)?;
    mem.set_u8(at(0x10), 0)?;
    mem.set_u8(at(0x11), 0)?;
    mem.set_u16(at(0x14), 0)?;
    mem.set_u16(at(0x16), 0)?;
    mem.set_u32(at(8), name)?;
    mem.set_u8(at(0xc), bytes[0] as u8)?;
    mem.set_u16(at(0x12), flags as u16)?;
    mem.set_u8(at(0xd), bytes[1] as u8)?;
    mem.set_u32(at(0), graph)?;
    mem.set_u32(at(0x1c), 0)?;
    let one = mem.u32(ONE)?;
    mem.set_u32(at(4), clip)?;
    mem.set_u32(at(0x18), one)?;
    mem.set_u16(at(0xe), i16::from(bytes[2] as i8) as u16)?;
    mem.set_u8(at(0x10), ((flags >> 14) & 2) as u8)?;
    Ok(true)
}

/// `1c7300(esi channel)`: whether the channel may take a transition.
pub(crate) async fn channel_ready(cx: &impl Host, below: u32, channel: u32) -> Result<bool, EntryError> {
    let (handle, index, clip) = cx.read(|mem| -> Result<_, MemFault> {
        Ok((mem.u32(channel)?, mem.u16(channel.wrapping_add(6))?, mem.u32(channel.wrapping_add(4))?))
    })?;
    if handle == NONE || index == NONE16 {
        return Ok(true);
    }
    let graph = cx.read(|mem| -> Result<u32, MemFault> {
        let tags = mem.u32(TAG_ENTRIES.base)?;
        mem.u32(tags.wrapping_add((handle & 0xffff) << 4).wrapping_add(8))
    })?;
    let element = resolve_element(cx, below.wrapping_add(16), graph, clip).await?;
    Ok(cx.read(|mem| mem.u8(element.wrapping_add(0x18)))? & 1 == 0)
}

/// `e6800(eax channel)` is the negation: the channel plays and has neither
/// stopped nor ended.
fn channel_running(mem: &dyn GuestMemory, channel: u32) -> Result<bool, MemFault> {
    Ok(mem.u8(channel.wrapping_add(0x12))? & 1 != 0 && mem.u8(channel.wrapping_add(0x11))? & 9 == 0)
}

/// The channel's status `+0x11` bit 0 cleared when it is bound and its
/// playback (`+0x12`) bit 0 is set (`1cd495`, `1cd4a8`).
fn release(mem: &mut dyn GuestMemory, channel: u32) -> Result<(), MemFault> {
    if mem.u32(channel)? != NONE
        && mem.u16(channel.wrapping_add(6))? != NONE16
        && mem.u8(channel.wrapping_add(0x12))? & 1 != 0
    {
        let status = channel.wrapping_add(0x11);
        mem.set_u8(status, mem.u8(status)? & 0xfe)?;
    }
    Ok(())
}

/// The element's frame count as a float less the small constant.
fn span(mem: &dyn GuestMemory, element: u32) -> Result<u32, MemFault> {
    let count = mem.u16(element.wrapping_add(0x14))? as i16;
    let frames = sim_core::det::from_int(i32::from(count));
    let mut mxcsr = 0x1f80;
    Ok(simd::subss(&mut mxcsr, frames.into(), mem.u32(SMALL)?).expect("masked SSE") as u32)
}

impl Manager {
    /// `1ccba0`: the three channels reset.
    pub(crate) fn clear_channels(self, mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
        for offset in [0, 0x20, 0x40] {
            Channel(self.0.wrapping_add(offset)).reset(mem)?;
        }
        Ok(())
    }

    /// `1cb410`: the clip bound to `channel`, remapped when `flags` has bit
    /// 4 (`0x10`), at frame 0 (flag `4`), at speed 1 (flag `8`). `below`
    /// is the reserve of the guest call it replaces.
    pub(crate) async fn setup_clip(
        self,
        cx: &impl Host,
        below: u32,
        flags: u32,
        channel: u32,
        clip: u32,
        name: u32,
        bytes: [u32; 3],
    ) -> Result<bool, EntryError> {
        if cx.read(|mem| mem.u32(self.0.wrapping_add(0x68)))? == NONE {
            return Ok(false);
        }
        let clip = if flags & 0x10 != 0 {
            remap_clip(cx, below.wrapping_add(40), self.0, clip).await?
        } else {
            clip
        };
        let graph = cx.read(|mem| mem.u32(self.0.wrapping_add(0x68)))?;
        if !cx.write(|mem| select_clip(mem, channel, graph, flags, clip, name, bytes))? {
            return Ok(false);
        }
        if flags & 4 != 0 {
            Channel(channel).set_frame(cx, below.wrapping_add(36), 0).await?;
        }
        if flags & 8 != 0 {
            cx.write(|mem| mem.set_u32(channel.wrapping_add(0x18), mem.u32(ONE)?))?;
        }
        Ok(true)
    }

    /// `1cd070`: the answer is `al`. `below` is the reserve of the guest
    /// call it replaces.
    #[allow(clippy::too_many_lines)]
    pub(crate) async fn install_transition(
        self,
        cx: &impl Host,
        below: u32,
        t: Transition,
    ) -> Result<bool, EntryError> {
        let m = self.0;
        let at = |o: u32| m.wrapping_add(o);
        let p = cx.esp().wrapping_sub(below).wrapping_sub(0x60);
        let l = |o: u32| p.wrapping_add(o);
        let reserve = below.wrapping_add(0x60);
        let flags = t.flags;
        let rd8 = |a: u32| cx.read(|mem| mem.u8(a));
        let rd16 = |a: u32| cx.read(|mem| mem.u16(a));
        let rd32 = |a: u32| cx.read(|mem| mem.u32(a));
        let wr8 = |a: u32, v: u8| cx.write(|mem| mem.set_u8(a, v));
        let wr16 = |a: u32, v: u16| cx.write(|mem| mem.set_u16(a, v));
        let wr32 = |a: u32, v: u32| cx.write(|mem| mem.set_u32(a, v));
        let bound = |ch: u32| -> Result<bool, MemFault> {
            Ok(rd32(ch)? != NONE && rd16(ch.wrapping_add(6))? != NONE16)
        };

        // The frame: the answer, the clip, the words, the old clip's flag.
        wr8(l(0x54), 0)?;
        wr16(l(0x18), NONE16)?;
        wr16(l(0x1a), NONE16)?;
        wr32(l(0x2c), t.words[1])?;
        wr32(l(0x30), t.words[2])?;
        wr32(l(0x34), t.words[3])?;
        wr32(l(0x28), t.words[0])?;
        wr8(l(0x13), 1)?;
        if bound(m)? {
            let graph = cx.read(|mem| -> Result<u32, MemFault> {
                let tags = mem.u32(TAG_ENTRIES.base)?;
                mem.u32(tags.wrapping_add((mem.u32(m)? & 0xffff) << 4).wrapping_add(8))
            })?;
            let clip = rd32(at(4))?;
            let element = resolve_element(cx, reserve.wrapping_add(16), graph, clip).await?;
            // Bit 1 of the old element's flags clear.
            let held = rd8(element.wrapping_add(0x18))?;
            wr8(l(0x13), !(held >> 1) & 1)?;
        }
        if flags & 0x10 != 0 {
            cx.write(|mem| self.clear_channels(mem))?;
        }
        wr8(at(0x6e), rd8(at(0x6e))? & 0xfe)?;

        let selected = cx
            .call(
                GuestCall::new(SELECT_ACTION)
                    .reserve(reserve)
                    .eax(m)
                    .ecx(l(0x38))
                    .edx(l(0x28))
                    .args([t.words[0], t.words[1], t.words[2], t.words[3], flags, l(0x18)]),
            )
            .await?
            .eax as u8
            != 0;
        // `ebp`: the fourth word as the frame holds it after the selection.
        let word3 = rd32(l(0x34))?;

        // Whether the install ran to its words (`1cd3fa`); not, `1cd4ce`.
        let mut installed = false;
        'select: {
            if !selected || rd16(l(0x1a))? == NONE16 || flags & 8 != 0 {
                break 'select;
            }
            wr16(l(0x14), NONE16)?;
            wr16(l(0x16), NONE16)?;
            wr8(l(0x50), 0)?;
            if flags & 0x200 == 0 {
                let word0 = rd32(l(0x28))?;
                let found = cx
                    .call(
                        GuestCall::new(FIND_TRANSITION)
                            .reserve(reserve)
                            .ebx(m)
                            .args([l(0x4c), word0, word3, l(0x50)]),
                    )
                    .await?
                    .eax;
                let still = !rd8(at(0x6c))? & 1;
                wr32(l(0x14), rd32(found)?)?;
                wr8(l(0x50), rd8(l(0x50))? & still)?;
                let running = if bound(m)? {
                    u8::from(cx.read(|mem| channel_running(mem, m))?)
                } else {
                    0
                };
                let hold = (flags >> 10) as u8 & running & 1;
                let both = rd8(l(0x50))? & hold;
                wr8(l(0x50), both)?;
                let state = at(0x6e);
                if both != 0 {
                    wr8(state, rd8(state)? | 1)?;
                } else {
                    wr8(state, rd8(state)? & 0xfe)?;
                }
            } else {
                wr8(at(0x6e), rd8(at(0x6e))? & 0xfe)?;
            }
            if rd16(l(0x16))? == NONE16 && rd8(l(0x50))? != 0 {
                break 'select;
            }

            // The old clip's position as a fraction of its length.
            wr32(l(0x4c), 0)?;
            let keep = flags & 0x20;
            wr32(l(0x24), keep)?;
            if (keep != 0 || flags & 0x40 != 0) && bound(m)? {
                let element = Channel(m).element(cx, reserve.wrapping_add(4)).await?.unwrap_or(0);
                let frames = cx.read(|mem| span(mem, element))?;
                if comiss(frames, cx.read(|mem| mem.u32(EPSILON))?) == Some(Greater) {
                    let position = rd32(at(0x1c))?;
                    let (one, mut mxcsr) = (rd32(ONE)?, 0x1f80);
                    let clamped = if comiss(0, position) == Some(Greater) {
                        0
                    } else if comiss(position, frames) == Some(Greater) {
                        frames
                    } else {
                        position
                    };
                    let mut fraction = simd::divss(&mut mxcsr, clamped.into(), frames).expect("masked SSE") as u32;
                    wr32(l(0x4c), fraction)?;
                    if flags & 0x40 != 0 {
                        fraction = simd::subss(&mut mxcsr, one.into(), fraction).expect("masked SSE") as u32;
                        wr32(l(0x4c), fraction)?;
                    }
                    if comiss(0, fraction) == Some(Greater) {
                        wr32(l(0x4c), 0)?;
                    } else if comiss(fraction, one) == Some(Greater) {
                        wr32(l(0x4c), one)?;
                    }
                }
            }

            // The overlay.
            wr16(l(0x1c), NONE16)?;
            wr16(l(0x1e), NONE16)?;
            wr32(l(0x20), NONE)?;
            if flags & 0x100 == 0 {
                let (word0, word1, word2) = (rd32(l(0x28))?, rd32(l(0x2c))?, rd32(l(0x30))?);
                let found = cx
                    .call(
                        GuestCall::new(FIND_OVERLAY)
                            .reserve(reserve)
                            .ecx(word3)
                            .ebx(l(0x50))
                            .args([m, word0, word1, word2, l(0x20)]),
                    )
                    .await?
                    .eax;
                wr32(l(0x1c), rd32(found)?)?;
            }
            cx.write(|mem| self.clear_channels(mem))?;
            let (name, clip) = (rd32(l(0x44))?, rd32(l(0x18))?);
            let set = self
                .setup_clip(cx, reserve, t.setup, m, clip, name, [NONE, NONE, 0])
                .await?;
            if !set {
                break 'select;
            }
            wr8(l(0x54), 1)?;
            let ready = channel_ready(cx, reserve, m).await?;
            wr8(l(0x50), u8::from(ready) & rd8(l(0x13))?)?;
            if rd16(l(0x16))? != NONE16 && rd32(at(0x68))? != NONE {
                let third = at(0x40);
                let remapped = remap_clip(cx, reserve.wrapping_add(8), m, rd32(l(0x14))?).await?;
                wr32(l(0x5c), remapped)?;
                let graph = rd32(at(0x68))?;
                // `1c6470(third; remapped, word3, -1, -1, 3)`, flags `0x15`.
                if cx.write(|mem| select_clip(mem, third, graph, 0x15, remapped, word3, [NONE, NONE, 3]))? {
                    Channel(third).set_frame(cx, reserve, 0).await?;
                    if rd8(at(0x12))? & 1 != 0 {
                        wr8(at(0x11), rd8(at(0x11))? | 1)?;
                    }
                    let ready = channel_ready(cx, reserve, third).await?;
                    let both = rd8(l(0x50))? & u8::from(ready);
                    wr8(l(0x50), both)?;
                    if both != 0 {
                        cx.call(GuestCall::new(REARM_OVERLAY).reserve(reserve).ebx(m)).await?;
                    }
                }
            }
            // The position the old clip had, kept on the primary channel.
            if !cx.read(|mem| Channel(at(0x40)).is_bound(mem))?
                && (rd32(l(0x24))? != 0 || flags & 0x40 != 0)
            {
                let fraction = rd32(l(0x4c))?;
                if comiss(fraction, rd32(EPSILON)?) == Some(Greater) {
                    let element = Channel(m).element(cx, reserve.wrapping_add(4)).await?.unwrap_or(0);
                    let frames = cx.read(|mem| span(mem, element))?;
                    let mut mxcsr = 0x1f80;
                    let target = simd::mulss(&mut mxcsr, frames.into(), fraction).expect("masked SSE") as u32;
                    Channel(m).set_frame(cx, reserve, target).await?;
                }
            }
            let hold = at(0x6c);
            if rd8(l(0x50))? != 0 {
                wr8(hold, rd8(hold)? & 0xef)?;
            } else {
                wr8(hold, rd8(hold)? | 0x10)?;
            }
            // The overlay channel.
            if rd16(l(0x1e))? != NONE16 && rd32(at(0x68))? != NONE {
                let graph = rd32(at(0x68))?;
                let (clip, name) = (rd32(l(0x1c))?, rd32(l(0x20))?);
                if cx.write(|mem| select_clip(mem, at(0x20), graph, 0x3c0, clip, name, [NONE, NONE, 0]))? {
                    wr32(at(0x80), 0)?;
                }
            }
            wr8(hold, rd8(hold)? & 0xfe)?;
            installed = true;
        }
        if !installed {
            // `1cd4ce`: flag 4 stores the words all the same.
            if flags & 4 == 0 {
                return Ok(rd8(l(0x54))? != 0);
            }
            wr8(l(0x54), 1)?;
        }

        // `1cd3fa`: the words, and what a change of them asks for.
        let words = [rd32(l(0x28))?, rd32(l(0x2c))?, rd32(l(0x30))?, rd32(l(0x34))?];
        let mut changed = false;
        for i in 0..3u32 {
            changed |= rd32(at(0x70 + 4 * i))? != words[i as usize];
        }
        cx.write(|mem| -> Result<(), MemFault> {
            for (i, word) in words.into_iter().enumerate() {
                mem.set_u32(at(0x70 + 4 * i as u32), word)?;
            }
            Ok(())
        })?;
        if changed {
            if rd32(at(0x68))? != NONE && rd8(at(0x6c))? & 1 == 0 {
                let (word0, word1, word2) = (rd32(at(0x70))?, rd32(at(0x74))?, rd32(at(0x78))?);
                cx.call(
                    GuestCall::new(STATE_PREDICT)
                        .reserve(reserve)
                        .ecx(word1)
                        .edx(word2)
                        .edi(m)
                        .args([word0, 1, 1]),
                )
                .await?;
            }
            // The tertiary channel unbound: the others stop being held.
            if rd32(at(0x40))? == NONE || rd16(at(0x46))? == NONE16 {
                cx.write(|mem| -> Result<(), MemFault> {
                    release(mem, m)?;
                    release(mem, at(0x20))
                })?;
            }
        }
        Ok(rd8(l(0x54))? != 0)
    }
}
