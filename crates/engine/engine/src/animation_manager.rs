//! Shared channel and graph operations for unit and first-person animation.

use guest_layout::entry::EntryError;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::TAG_ENTRIES;
use guest_layout::tags::entry_layout;
use sim_tags::generated::layout::{Jmad, JmadAnimations as Clip, JmadAnimationsFrameEvents as FrameEvent, JmadNodes};

use crate::players_phases::{Host, blend};
mod advance;
mod dispatch;
mod graph_lookup;
mod transition;
pub use dispatch::dispatch_events;
pub use graph_lookup::{Block, Lookup, REQUEST_RESOURCE, find_record, lookup_graph_clip};
pub use transition::{
    FIND_OVERLAY, FIND_TRANSITION, REARM_OVERLAY, SELECT_ACTION, STATE_PREDICT, Transition, channel_ready,
    channel_running, select_clip,
};
use advance::Advance;
pub use advance::DISPATCH_EVENTS;

use sim_anim::manager_channels::{BlendSide, BlendTimer, ChannelStatus, ClipRef, EventWindow, Playback, clip_duration};

const ONE: u32 = 0x45dbc0;
pub use crate::graph_clips::{PRELOAD, REMAP_CLIP, RESOLVE_ELEMENT};
pub(crate) const SECONDS_PER_FRAME: u32 = 0x45dc6c;
pub const CHANNEL_EVENT_MASK: u32 = 0x1c69b0;
const FRAME_RATE: u32 = 0x45dcfc;
const SMALL: u32 = 0x45dbdc;

/// Address of a live channel record. A callback can change the record, so
/// each operation reads its inputs at the point of use.
#[derive(Clone, Copy)]
pub struct Channel(pub u32);

impl Channel {
    fn at(self, offset: u32) -> u32 {
        self.0.wrapping_add(offset)
    }

    /// Retail 0xb6760 short-circuits on an absent graph.
    pub fn is_bound(self, memory: &dyn GuestMemory) -> Result<bool, MemFault> {
        Ok(memory.u32(self.0)? != u32::MAX && memory.u16(self.at(6))? != u16::MAX)
    }

    /// Resolve a channel to its clip element, if an index is present.
    pub async fn element(self, cx: &impl Host, below: u32) -> Result<Option<u32>, EntryError> {
        let Some((graph, clip)) = cx.read(|memory| -> Result<_, MemFault> {
            if memory.u16(self.at(6))? == u16::MAX {
                return Ok(None);
            }
            let handle = memory.u32(self.0)?;
            let table = memory.u32(TAG_ENTRIES.base)?;
            let clip = ClipRef(memory.u32(self.at(4))?);
            let graph = memory.u32(entry_layout::data_field(table, handle))?;
            Ok(Some((graph, clip)))
        })?
        else {
            return Ok(None);
        };
        let element = crate::graph_clips::resolve_element(cx, below, graph, clip.0).await?;
        Ok(Some(element))
    }

    /// Clip duration in seconds, returned by 0x1c6ea0.
    pub(crate) async fn duration(self, cx: &impl Host, below: u32) -> Result<u32, EntryError> {
        let Some(element) = self.element(cx, below.wrapping_add(4)).await? else {
            return Ok(0);
        };
        let (frames, scale) = cx.read(|memory| -> Result<_, MemFault> {
            Ok((
                memory.u16(Clip::FRAME_COUNT.at(element))? as i16,
                memory.u32(SECONDS_PER_FRAME)?,
            ))
        })?;
        let mut mxcsr = 0x1f80;
        Ok(clip_duration(frames, scale, 0, &mut mxcsr).expect("masked SSE") as u32)
    }

    /// Set a channel's absolute frame and recompute its pending event mask.
    pub(crate) async fn set_frame(
        self,
        cx: &impl Host,
        below: u32,
        requested: u32,
    ) -> Result<(), EntryError> {
        let below = below.wrapping_add(12);
        let element = self.element(cx, below).await?.unwrap_or(0);
        cx.write(|memory| -> Result<(), MemFault> {
            let mut mxcsr = 0x1f80;
            let negative = simd::comiss(&mut mxcsr, 0, requested).expect("masked SSE") == 0;
            let small = memory.u32(SMALL)?;
            let end = |memory: &dyn GuestMemory, mxcsr: &mut u32| -> Result<u32, MemFault> {
                let frames = memory.u16(Clip::FRAME_COUNT.at(element))? as i16;
                let frames = sim_core::det::from_int(i32::from(frames));
                Ok(simd::subss(mxcsr, frames.into(), small).expect("masked SSE") as u32)
            };
            let frame = if negative {
                0
            } else {
                let limit = end(memory, &mut mxcsr)?;
                if simd::comiss(&mut mxcsr, requested, limit).expect("masked SSE") == 0 {
                    limit
                } else {
                    requested
                }
            };
            let playing = Playback(memory.u8(self.at(0x12))?.into()).playing();
            memory.set_u32(self.at(0x1c), frame)?;
            if playing {
                let status = ChannelStatus(memory.u8(self.at(0x11))?);
                if !status.stopped() {
                    let time = memory.u32(guest_layout::points::GAME_TIME.base)?;
                    let dt = memory.u32(time.wrapping_add(4))?;
                    let speed = memory.u32(self.at(0x18))?;
                    let delta = simd::mulss(&mut mxcsr, dt.into(), speed).expect("masked SSE");
                    let clip_frames = memory.u16(Clip::FRAME_COUNT.at(element))? as i16;
                    let fps = memory.u32(FRAME_RATE)?;
                    let scaled = simd::mulss(&mut mxcsr, delta, fps).expect("masked SSE");
                    let next = simd::addss(&mut mxcsr, scaled, frame).expect("masked SSE") as u32;
                    let clip_frames = sim_core::det::from_int(i32::from(clip_frames));
                    let limit = simd::subss(&mut mxcsr, clip_frames.into(), small)
                        .expect("masked SSE") as u32;
                    let reached =
                        simd::comiss(&mut mxcsr, next, limit).expect("masked SSE") & 1 == 0;
                    memory.set_u8(self.at(0x11), status.reached_end(reached))?;
                }
            }
            Ok(())
        })?;
        self.update_event_mask(cx, below).await
    }

    /// Recompute the pending event mask from the active clip's frame events.
    pub async fn update_event_mask(self, cx: &impl Host, below: u32) -> Result<(), EntryError> {
        cx.write(|memory| memory.set_u16(self.at(0x16), 0))?;
        let Some(element) = self.element(cx, below.wrapping_add(16)).await? else {
            return Ok(());
        };
        cx.write(|memory| self.scan_frame_events(memory, element))?;
        Ok(())
    }

    fn scan_frame_events(self, memory: &mut dyn GuestMemory, element: u32) -> Result<(), MemFault> {
        let mut mxcsr = 0x1f80;
        let speed = memory.u32(self.at(0x18))?;
        let current = memory.u32(self.at(0x1c))?;
        let limit = if simd::comiss(&mut mxcsr, speed, 0).expect("masked SSE") == 0 {
            let count = memory.u16(Clip::FRAME_COUNT.at(element))? as i16;
            let frames = sim_core::det::from_int(i32::from(count));
            simd::addss(&mut mxcsr, frames.into(), memory.u32(ONE)?).expect("masked SSE") as u32
        } else {
            0
        };
        let window = EventWindow::new(current, limit, &mut mxcsr);
        let count = memory.i32(Clip::FRAME_EVENTS_COUNT.at(element))?;
        for i in 0..count {
            let table = memory.u32(Clip::FRAME_EVENTS.at(element))?;
            let event = table.wrapping_add((i as u32).wrapping_mul(FrameEvent::SIZE));
            let frame = memory.u16(FrameEvent::FRAME.at(event))? as i16;
            if window.contains(frame, &mut mxcsr) {
                let event_bit = 1u32 << (memory.u8(FrameEvent::EVENT_TYPE.at(event))? & 31);
                let mask = self.at(0x16);
                memory.set_u16(mask, memory.u16(mask)? | event_bit as u16)?;
            }
        }
        Ok(())
    }

    /// Shift a channel by the current simulation tick and dispatch its
    /// events. Clear the masks even when the channel is paused or delayed.
    pub async fn tick(
        self,
        cx: &impl Host,
        below: u32,
        manager: u32,
        callback: u32,
        context: u32,
    ) -> Result<(), EntryError> {
        let target = cx.write(|memory| -> Result<Option<u32>, MemFault> {
            let delay = memory.u8(self.at(0x10))?;
            memory.set_u16(self.at(0x14), 0)?;
            memory.set_u16(self.at(0x16), 0)?;
            if delay != 0 {
                memory.set_u8(self.at(0x10), delay - 1)?;
                return Ok(None);
            }
            let playback = Playback(memory.u8(self.at(0x12))?.into());
            if !playback.playing() || ChannelStatus(memory.u8(self.at(0x11))?).stopped() {
                return Ok(None);
            }
            let time = memory.u32(guest_layout::points::GAME_TIME.base)?;
            let dt = memory.u32(time.wrapping_add(4))?;
            let rate = memory.u32(self.at(0x18))?;
            let mut mxcsr = 0x1f80;
            let scaled = simd::mulss(&mut mxcsr, dt.into(), rate).expect("masked SSE");
            let fps = memory.u32(FRAME_RATE)?;
            let frames = simd::mulss(&mut mxcsr, scaled, fps).expect("masked SSE");
            let frame = memory.u32(self.at(0x1c))?;
            let target = simd::addss(&mut mxcsr, frames, frame).expect("masked SSE");
            Ok(Some(target as u32))
        })?;
        if let Some(target) = target {
            self.advance_to(
                cx,
                below.wrapping_add(16),
                Advance {
                    manager,
                    callback,
                    context,
                },
                target,
            )
            .await?;
        }
        Ok(())
    }

    /// Retail 0x1c63f0 leaves the channel's graph and clip unbound.
    pub fn reset(self, memory: &mut dyn GuestMemory) -> Result<(), MemFault> {
        let speed = memory.u32(ONE)?;
        self.reset_at_speed(memory, speed)
    }

    fn reset_at_speed(self, memory: &mut dyn GuestMemory, speed: u32) -> Result<(), MemFault> {
        memory.set_u32(self.0, u32::MAX)?;
        memory.set_u16(self.at(4), ClipRef::NONE.slot())?;
        memory.set_u16(self.at(6), ClipRef::NONE.index())?;
        memory.set_u32(self.at(0x1c), 0)?;
        memory.set_u8(self.at(0x10), 0)?;
        memory.set_u8(self.at(0x11), 0)?;
        memory.set_u16(self.at(0x12), 0)?;
        memory.set_u32(self.at(0x18), speed)?;
        memory.set_u16(self.at(0x14), 0)?;
        memory.set_u16(self.at(0x16), 0)?;
        memory.set_u32(self.at(8), u32::MAX)?;
        memory.set_u8(self.at(0xc), u8::MAX)?;
        memory.set_u8(self.at(0xd), u8::MAX)?;
        memory.set_u16(self.at(0xe), u16::MAX)
    }
}

/// Advance a four-byte animation timer (0x1d9320).
pub(crate) fn tick_timer(memory: &mut dyn GuestMemory, address: u32) -> Result<bool, MemFault> {
    let duration = memory.u8(address.wrapping_add(1))?;
    if duration == 0 {
        return Ok(false);
    }
    let flags_at = address.wrapping_add(3);
    let timer = BlendTimer {
        duration,
        flags: memory.u8(flags_at)?,
    };
    if !timer.active() {
        return Ok(false);
    }
    let step = timer.step(memory.u8(address)?);
    memory.set_u8(address, step.elapsed)?;
    if let Some(stop) = step.stop_at {
        memory.set_u8(address, stop)?;
        memory.set_u8(flags_at, timer.flags | 2)?;
    }
    Ok(true)
}

/// Address of the manager containing the three channel records.
#[derive(Clone, Copy)]
pub struct Manager(pub u32);

pub(crate) struct GraphBinding {
    pub table: u32,
    #[cfg(feature = "runtime-glue")]
    pub offset: u32,
    pub graph: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct ClipQuery {
    pub name: u32,
    pub seat: u32,
    pub weapon: u32,
}

struct GraphQuery {
    graph: GraphBinding,
    mode: u32,
    clip: ClipQuery,
}

impl GraphQuery {
    /// `1dbc80`, Rust ([`graph_lookup`]).
    async fn resolve(self, cx: &impl Host, below: u32, result: u32) -> Result<ClipRef, EntryError> {
        let lookup = Lookup {
            graph: self.graph.graph,
            result,
            mode: self.mode,
            seat: self.clip.seat,
            weapon: self.clip.weapon,
            shown: [0; 3],
        };
        let clip = lookup_graph_clip(cx, below, Block::Overlay, self.clip.name, lookup).await?;
        Ok(ClipRef(clip))
    }
}

/// Manager update 0x1cb710 receives the event callback and context plus
/// the size and addresses of the outgoing and transition pose banks.
#[derive(Clone, Copy)]
pub struct Update {
    pub callback: u32,
    pub context: u32,
    pub nodes: u32,
    pub saved_pose: u32,
    pub live_pose: u32,
}

impl From<[u32; 5]> for Update {
    fn from([callback, context, nodes, saved_pose, live_pose]: [u32; 5]) -> Self {
        Self {
            callback,
            context,
            nodes,
            saved_pose,
            live_pose,
        }
    }
}

pub const BEGIN_BLEND: u32 = 0x1cb5f0;
pub const BLEND_FLAGS: u32 = 0x1cb680;

/// Every function the manager and channel operations still call as a guest
/// call. Their callers' lists leave these out.
pub const GUEST_CALLS: &[u32] = &[
    PRELOAD,
    REQUEST_RESOURCE,
    SELECT_ACTION,
    FIND_TRANSITION,
    FIND_OVERLAY,
    REARM_OVERLAY,
    STATE_PREDICT,
];

impl Manager {
    /// Snapshot the outgoing node transforms and start their crossfade.
    pub fn begin_blend(
        self,
        memory: &mut dyn GuestMemory,
        nodes: u32,
        duration: u32,
        live_pose: u32,
        saved_pose: u32,
    ) -> Result<bool, MemFault> {
        if (nodes as i32) <= 0
            || sim_core::det::comiss(duration, memory.u32(0x45dbd8)?) != Some(std::cmp::Ordering::Greater)
        {
            return Ok(false);
        }
        let seconds = f32::from_bits(duration);
        let timer = self.0.wrapping_add(0x64);
        let previous = blend::read(memory, timer)?;
        if previous.active() && !blend::accepts(memory, previous, seconds)? {
            return Ok(false);
        }
        let fresh = Default::default();
        blend::write(memory, timer, fresh)?;
        blend::copy(memory, live_pose, saved_pose, nodes)?;
        blend::restart(memory, timer, fresh, seconds)?;
        Ok(true)
    }

    /// Update the playback bits used by the first-person pose crossfade.
    pub fn update_blend_flags(self, memory: &mut dyn GuestMemory) -> Result<(), MemFault> {
        let primary = Channel(self.0);
        let secondary = Channel(self.0.wrapping_add(32));
        let primary_flags = memory.u16(primary.at(0x12))?;
        let secondary_flags = memory.u16(secondary.at(0x12))?;
        let blend = if memory.u8(0x46fbf4)? != 0 && secondary.is_bound(memory)? {
            let weight = memory.u32(self.0.wrapping_add(0x80))?;
            BlendSide::for_weight(weight, memory.u32(0x45de20)?, memory.u32(0x45dd24)?)
        } else {
            Some(BlendSide::Primary)
        };
        let Some(blend) = blend else { return Ok(()) };
        let mode = self.0.wrapping_add(0x6c);
        let (mode_flags, primary_flags, secondary_flags) =
            blend.flags(memory.u8(mode)?, primary_flags, secondary_flags);
        memory.set_u8(mode, mode_flags)?;
        if primary.is_bound(memory)? {
            memory.set_u16(primary.at(0x12), primary_flags)?;
        }
        if secondary.is_bound(memory)? {
            memory.set_u16(secondary.at(0x12), secondary_flags)?;
        }
        Ok(())
    }

    /// Initialise a weapon manager, which has no model compatibility check
    /// and starts with inherited graph lookup disabled.
    pub(crate) async fn initialize_weapon(
        self,
        cx: &impl Host,
        below: u32,
        graph: u32,
    ) -> Result<(), EntryError> {
        let at = |off: u32| self.0.wrapping_add(off);
        cx.write(|memory| -> Result<(), MemFault> {
            memory.set_u8(at(0x6c), memory.u8(at(0x6c))? & !2)?;
            for off in [0x70, 0x7c, 0x74, 0x78] {
                memory.set_u32(at(off), u32::MAX)?;
            }
            memory.set_u32(at(0x68), graph)?;
            let speed = memory.u32(ONE)?;
            for offset in [0, 0x20, 0x40] {
                Channel(at(offset)).reset_at_speed(memory, speed)?;
            }
            Ok(())
        })?;
        const DEFAULT_MODE: u32 = 0x0700_0001;
        self.install_transition(
            cx,
            below.wrapping_add(12),
            Transition {
                words: [DEFAULT_MODE; 4],
                flags: 0x317,
                setup: 0x3f,
            },
        )
        .await?;
        cx.write(|memory| -> Result<(), MemFault> {
            for off in [0x65, 0x64, 0x67] {
                memory.set_u8(at(off), 0)?;
            }
            memory.set_u8(at(0x66), 1)?;
            for off in [0x61, 0x60, 0x63] {
                memory.set_u8(at(off), 0)?;
            }
            memory.set_u16(at(0x6e), 0)?;
            memory.set_u32(at(0x80), 0)
        })?;
        Ok(())
    }

    /// Advance the bound channels, retire an ending override and align
    /// the outgoing blend's frame with the primary clip.
    pub async fn update(self, cx: &impl Host, below: u32, update: Update) -> Result<bool, EntryError> {
        let below = below.wrapping_add(40);
        let at = |offset| self.0.wrapping_add(offset);
        let read = |address| cx.read(|memory| memory.u32(address));
        let primary = Channel(self.0);
        let secondary = Channel(at(0x20));
        let third = Channel(at(0x40));

        let mut updated = true;
        for channel in [primary, secondary, third] {
            if !cx.read(|memory| channel.is_bound(memory))? {
                continue;
            }
            if read(at(0x68))? == u32::MAX {
                updated = false;
                break;
            }
            if cx.read(|memory| memory.u8(at(0x6c)))? & 1 == 0 {
                channel
                    .tick(cx, below, self.0, update.callback, update.context)
                    .await?;
            }
        }

        let retire = cx.read(|memory| -> Result<bool, MemFault> {
            Ok(third.is_bound(memory)? && memory.u8(third.at(0x11))? & 10 != 0)
        })?;
        if retire {
            let resolved = third.element(cx, below).await?;
            let save_pose = match resolved {
                Some(element) => cx.read(|memory| memory.u8(Clip::PLAYBACK_OPTIONS.at(element)))? & 2 == 0,
                None => true,
            };
            if save_pose {
                let duration = read(0x1cb7c8)?;
                cx.write(|memory| {
                    self.begin_blend(memory, update.nodes, duration, update.live_pose, update.saved_pose)
                })?;
            }
            cx.write(|memory| -> Result<(), MemFault> {
                third.reset(memory)?;
                if primary.is_bound(memory)?
                    && Playback(memory.u8(primary.at(0x12))?.into()).playing()
                {
                    let flags = primary.at(0x11);
                    memory.set_u8(flags, memory.u8(flags)? & !1)?;
                }
                Ok(())
            })?;
        }

        cx.write(|memory| self.update_blend_flags(memory))?;
        if cx.read(|memory| memory.u8(0x46fbf4))? == 0
            || !cx.read(|memory| secondary.is_bound(memory))?
        {
            return Ok(updated);
        }
        let primary_element = primary.element(cx, below).await?.unwrap_or(0);
        let primary_count =
            cx.read(|memory| memory.u16(Clip::FRAME_COUNT.at(primary_element)))? as i16;
        let mut mxcsr = 0x1f80;
        let fraction = if primary_count > 0 {
            let frame = read(primary.at(0x1c))?;
            let count = sim_core::det::from_int(i32::from(primary_count));
            let fraction = simd::divss(&mut mxcsr, frame.into(), count).expect("masked SSE") as u32;
            if simd::comiss(&mut mxcsr, 0, fraction).expect("masked SSE") == 0 {
                0
            } else {
                let one = read(ONE)?;
                if simd::comiss(&mut mxcsr, fraction, one).expect("masked SSE") == 0 {
                    one
                } else {
                    fraction
                }
            }
        } else {
            0
        };
        let secondary_element = secondary.element(cx, below).await?.unwrap_or(0);
        let frames = cx.read(|memory| memory.u16(Clip::FRAME_COUNT.at(secondary_element)))? as i16;
        let frames = sim_core::det::from_int(i32::from(frames));
        let target = simd::mulss(&mut mxcsr, frames.into(), fraction).expect("masked SSE");
        secondary
            .advance_to(
                cx,
                below,
                Advance {
                    manager: self.0,
                    callback: update.callback,
                    context: update.context,
                },
                target as u32,
            )
            .await?;
        Ok(updated)
    }

    pub(crate) async fn lookup_named(
        self,
        cx: &impl Host,
        below: u32,
        name: u32,
    ) -> Result<ClipRef, EntryError> {
        let query = cx.read(|memory| -> Result<_, MemFault> {
            let weapon = memory.u32(self.0.wrapping_add(0x78))?;
            let seat = memory.u32(self.0.wrapping_add(0x74))?;
            let mode = memory.u32(self.0.wrapping_add(0x70))?;
            let graph = self.graph(|addr| memory.u32(addr))?;
            Ok(GraphQuery {
                graph,
                mode,
                clip: ClipQuery { name, seat, weapon },
            })
        })?;
        let result = cx.esp().wrapping_sub(below).wrapping_sub(4);
        cx.write(|memory| memory.set_u32(result, name))?;
        query.resolve(cx, below.wrapping_add(8), result).await
    }

    /// Resolve the named action in the requested graph state and bind its
    /// clip to a live channel. The graph lookup can change guest state,
    /// so the selector reads the manager again on entry.
    pub(crate) async fn bind(
        self,
        cx: &impl Host,
        below: u32,
        mut query: ClipQuery,
        channel: Channel,
        flags: u32,
    ) -> Result<bool, EntryError> {
        let saved_seat = query.seat;
        let request = cx.read(|memory| -> Result<_, MemFault> {
            const DEFAULT: u32 = 0x0700_0101;
            if matches!(query.seat, DEFAULT | u32::MAX) {
                query.seat = memory.u32(self.0.wrapping_add(0x74))?;
            }
            if matches!(query.weapon, DEFAULT | u32::MAX) {
                query.weapon = memory.u32(self.0.wrapping_add(0x78))?;
            }
            let handle = memory.u32(self.0.wrapping_add(0x68))?;
            if handle == u32::MAX {
                return Ok(None);
            }
            let mode = memory.u32(self.0.wrapping_add(0x70))?;
            let graph = GraphBinding::read(handle, |addr| memory.u32(addr))?;
            Ok(Some(GraphQuery {
                graph,
                mode,
                clip: query,
            }))
        })?;
        let Some(request) = request else {
            return Ok(false);
        };
        let below = below.wrapping_add(20);
        let result = cx.esp().wrapping_sub(below).wrapping_add(4);
        cx.write(|memory| memory.set_u32(result, saved_seat))?;
        let clip = request.resolve(cx, below, result).await?;
        if !clip.is_bound() {
            return Ok(false);
        }
        self.bind_clip(cx, below, channel, clip, query.name, Playback(flags as u16))
            .await
    }

    async fn bind_clip(
        self,
        cx: &impl Host,
        below: u32,
        channel: Channel,
        mut clip: ClipRef,
        name: u32,
        playback: Playback,
    ) -> Result<bool, EntryError> {
        let graph_at = self.0.wrapping_add(0x68);
        if cx.read(|memory| memory.u32(graph_at))? == u32::MAX {
            return Ok(false);
        }
        if playback.0 & 0x10 != 0 {
            let result = cx.esp().wrapping_sub(below).wrapping_sub(20);
            cx.write(|memory| memory.set_u32(result, clip.0))?;
            // `1cb3b0` writes its answer through `esi` and returns it.
            let remapped = crate::graph_clips::remap_clip(cx, below.wrapping_add(40), self.0, clip.0).await?;
            cx.write(|memory| memory.set_u32(result, remapped))?;
            clip = ClipRef(remapped);
        }

        let bound = cx.write(|memory| -> Result<bool, MemFault> {
            let graph = memory.u32(graph_at)?;
            if graph == u32::MAX || !clip.is_bound() {
                return Ok(false);
            }
            let at = |offset| channel.at(offset);
            memory.set_u16(at(4), ClipRef::NONE.slot())?;
            memory.set_u16(at(6), ClipRef::NONE.index())?;
            memory.set_u8(at(0x10), 0)?;
            memory.set_u8(at(0x11), 0)?;
            memory.set_u16(at(0x14), 0)?;
            memory.set_u16(at(0x16), 0)?;
            memory.set_u32(at(8), name)?;
            memory.set_u8(at(0xc), u8::MAX)?;
            memory.set_u16(at(0x12), playback.0)?;
            memory.set_u8(at(0xd), u8::MAX)?;
            memory.set_u32(at(0), graph)?;
            memory.set_u32(at(0x1c), 0)?;
            let one = memory.u32(ONE)?;
            memory.set_u32(at(4), clip.0)?;
            memory.set_u32(at(0x18), one)?;
            memory.set_u16(at(0xe), 1)?;
            memory.set_u8(at(0x10), ((playback.0 >> 14) & 2) as u8)?;
            Ok(true)
        })?;
        if !bound {
            return Ok(false);
        }
        if playback.0 & 4 != 0 {
            channel.set_frame(cx, below.wrapping_add(36), 0).await?;
        }
        if playback.resets_speed() {
            cx.write(|memory| memory.set_u32(channel.at(0x18), memory.u32(ONE)?))?;
        }
        Ok(true)
    }

    /// Track lookup binds to an empty temporary channel with special
    /// playback flags cleared, then returns the packed clip word.
    pub(crate) async fn track(
        self,
        cx: &impl Host,
        below: u32,
        query: ClipQuery,
    ) -> Result<ClipRef, EntryError> {
        if cx.read(|memory| memory.u32(self.0.wrapping_add(0x68)))? == u32::MAX {
            return Ok(ClipRef::NONE);
        }
        let below = below.wrapping_add(48);
        let channel = Channel(cx.esp().wrapping_sub(below).wrapping_add(8));
        cx.write(|memory| channel.reset(memory))?;
        if self.bind(cx, below, query, channel, 0).await? {
            Ok(ClipRef(cx.read(|memory| memory.u32(channel.at(4)))?))
        } else {
            Ok(ClipRef::NONE)
        }
    }

    pub(crate) async fn step_channel(
        self,
        cx: &impl Host,
        below: u32,
        channel: Channel,
        callback: u32,
        context: u32,
    ) -> Result<(), EntryError> {
        let graph = cx.read(|memory| memory.u32(self.0.wrapping_add(0x68)))?;
        let should_tick = cx.read(|memory| -> Result<bool, MemFault> {
            Ok(graph != u32::MAX
                && channel.is_bound(memory)?
                && memory.u8(self.0.wrapping_add(0x6c))? & 1 == 0)
        })?;
        if should_tick {
            channel
                .tick(cx, below.wrapping_add(16), self.0, callback, context)
                .await?;
        }
        Ok(())
    }

    pub(crate) fn tick_blends(self, memory: &mut dyn GuestMemory) -> Result<bool, MemFault> {
        let secondary = self.0.wrapping_add(0x64);
        let advanced = tick_timer(memory, secondary)?;
        if memory.u8(secondary.wrapping_add(3))? & 2 != 0 {
            memory.set_u8(secondary.wrapping_add(1), 0)?;
            memory.set_u8(secondary, 0)?;
            memory.set_u8(secondary.wrapping_add(3), 0)?;
        }
        Ok(tick_timer(memory, self.0.wrapping_add(0x60))? | advanced)
    }

    /// Retail 0x1cc2d0: the manager's graph tag and its data.
    pub(crate) fn graph<E>(self, read: impl Fn(u32) -> Result<u32, E>) -> Result<GraphBinding, E> {
        GraphBinding::read(read(self.0.wrapping_add(0x68))?, read)
    }

    /// Retail 0x1cbde0: the index of the manager graph's node named `name`.
    /// A node table past `0xffff` entries is a fault on its count.
    pub(crate) fn node_index(self, memory: &dyn GuestMemory, name: u32) -> Result<Option<u32>, MemFault> {
        let read = |addr| memory.u32(addr);
        let graph = self.graph(read)?;
        let count = Jmad::NODES_COUNT.at(graph.graph);
        let found = graph.find_node(name, read, || MemFault { addr: count, len: 4, write: false })?;
        Ok(found.index)
    }
}

impl GraphBinding {
    fn read<E>(handle: u32, read: impl Fn(u32) -> Result<u32, E>) -> Result<Self, E> {
        let table = read(TAG_ENTRIES.base)?;
        let graph = read(entry_layout::data_field(table, handle))?;
        Ok(GraphBinding {
            table,
            #[cfg(feature = "runtime-glue")]
            offset: (handle & 0xffff) * entry_layout::STRIDE,
            graph,
        })
    }
}

/// A graph node lookup retains the final cursor for the retail ABI adapter.
pub(crate) struct NodeLookup {
    pub index: Option<u32>,
    #[cfg(feature = "runtime-glue")]
    pub cursor: u32,
    #[cfg(feature = "runtime-glue")]
    pub count: u32,
}

impl GraphBinding {
    pub(crate) fn find_node<E>(
        &self,
        name: u32,
        read: impl Fn(u32) -> Result<u32, E>,
        invalid_count: impl FnOnce() -> E,
    ) -> Result<NodeLookup, E> {
        let count = read(Jmad::NODES_COUNT.at(self.graph))?;
        let mut cursor = if count as i32 > 0 { read(Jmad::NODES.at(self.graph))? } else { self.graph };
        if count as i32 > 0 {
            for index in 0..count {
                if read(JmadNodes::NAME.at(cursor))? == name {
                    return Ok(NodeLookup {
                        index: Some(index),
                        #[cfg(feature = "runtime-glue")]
                        cursor,
                        #[cfg(feature = "runtime-glue")]
                        count,
                    });
                }
                cursor = cursor.wrapping_add(JmadNodes::SIZE);
                if index == 0xffff {
                    return Err(invalid_count());
                }
            }
        }
        Ok(NodeLookup {
            index: None,
            #[cfg(feature = "runtime-glue")]
            cursor,
            #[cfg(feature = "runtime-glue")]
            count,
        })
    }
}
