//! Absolute channel advance. Callbacks can replace the live clip and
//! mutate the element's loop metadata, so only the outgoing clip identity
//! and the initial interval survive the first event call.

use super::*;
use sim_anim::manager_channels::WrappedInterval;

pub const DISPATCH_EVENTS: u32 = 0x1c7450;

#[derive(Clone, Copy)]
pub(super) struct Advance {
    pub manager: u32,
    pub callback: u32,
    pub context: u32,
}

struct EventRange {
    owner: u32,
    element: u32,
    start: u32,
    end: u32,
}

impl Advance {
    async fn events(
        self,
        cx: &impl Host,
        below: u32,
        playback: Playback,
        range: EventRange,
    ) -> Result<u16, EntryError> {
        let mask = cx
            .call(
                GuestCall::new(DISPATCH_EVENTS)
                    .reserve(below)
                    .ebx(self.callback)
                    .args([
                        range.owner,
                        range.element,
                        u32::from(playback.0),
                        range.start,
                        range.end,
                        self.context,
                    ]),
            )
            .await?
            .eax;
        Ok(mask as u16)
    }
}

impl Channel {
    fn clip(self, memory: &dyn GuestMemory) -> Result<ClipRef, MemFault> {
        Ok(ClipRef(memory.u32(self.at(4))?))
    }

    fn playback(self, memory: &dyn GuestMemory) -> Result<Playback, MemFault> {
        Ok(Playback(memory.u16(self.at(0x12))?))
    }

    fn owner(self, memory: &dyn GuestMemory) -> Result<u32, MemFault> {
        let handle = memory.u32(self.0)?;
        let slot = memory.u16(self.at(4))?;
        let graph = GraphBinding::read(handle, |addr| memory.u32(addr))?;
        if slot == u16::MAX {
            return Ok(graph.graph);
        }
        let slot = i32::from(slot as i16);
        let count = memory.u32(graph.graph.wrapping_add(0x4c))? as i32;
        if slot >= count {
            return Ok(0);
        }
        let parents = memory.u32(graph.graph.wrapping_add(0x50))?;
        let parent = memory.u32(parents.wrapping_add((slot as u32) << 5).wrapping_add(4))?;
        if parent == u32::MAX {
            return Ok(0);
        }
        let record = graph.table.wrapping_add((parent & 0xffff) << 4);
        memory.u32(record.wrapping_add(8))
    }

    fn end_frame(memory: &dyn GuestMemory, element: u32, mxcsr: &mut u32) -> Result<u32, MemFault> {
        let count = memory.u16(element.wrapping_add(0x14))? as i16;
        let count = sim_core::det::from_int(i32::from(count));
        let small = memory.u32(SMALL)?;
        Ok(simd::subss(mxcsr, count.into(), small).expect("masked SSE") as u32)
    }

    fn merge_events(self, memory: &mut dyn GuestMemory, mask: u16) -> Result<(), MemFault> {
        let address = self.at(0x14);
        memory.set_u16(address, memory.u16(address)? | mask)
    }

    /// The frame setter recalculates the pending event mask and observes
    /// whichever clip is live after the last event callout.
    async fn commit(
        self,
        cx: &impl Host,
        below: u32,
        clip: ClipRef,
        target: u32,
    ) -> Result<(), EntryError> {
        if cx.read(|memory| self.clip(memory))? == clip {
            self.set_frame(cx, below, target).await?;
        }
        Ok(())
    }

    pub(super) async fn advance_to(
        self,
        cx: &impl Host,
        below: u32,
        advance: Advance,
        requested: u32,
    ) -> Result<(), EntryError> {
        let below = below.wrapping_add(48);
        let (saved, owner) = cx.read(|memory| -> Result<_, MemFault> {
            Ok((self.clip(memory)?, self.owner(memory)?))
        })?;
        let mut active = saved;
        let mut element = self.element(cx, below).await?.unwrap_or(0);
        let mut mxcsr = 0x1f80;
        let (start, clip_end, playback) = cx.write(|memory| -> Result<_, MemFault> {
            let start = memory.u32(self.at(0x1c))?;
            memory.set_u16(self.at(0x14), 0)?;
            memory.set_u16(self.at(0x16), 0)?;
            let end = Self::end_frame(memory, element, &mut mxcsr)?;
            let status = ChannelStatus(memory.u8(self.at(0x11))?);
            let playback = self.playback(memory)?;
            memory.set_u8(self.at(0x11), status.begin_step())?;
            Ok((start, end, playback))
        })?;
        let mut target = if simd::comiss(&mut mxcsr, 0, requested).expect("masked SSE") == 0 {
            0
        } else {
            requested
        };
        let first = EventRange {
            owner,
            element,
            start,
            end: target,
        };
        let mask = advance.events(cx, below, playback, first).await?;
        if cx.read(|memory| self.clip(memory))? != active {
            return Ok(());
        }
        cx.write(|memory| self.merge_events(memory, mask))?;
        if simd::comiss(&mut mxcsr, target, clip_end).expect("masked SSE") & 1 != 0 {
            return self.commit(cx, below, active, target).await;
        }

        let (playback, end) = cx.read(|memory| -> Result<_, MemFault> {
            Ok((self.playback(memory)?, memory.u32(0x1c6794)?))
        })?;
        let tail = EventRange {
            owner,
            element,
            start,
            end,
        };
        let mask = advance.events(cx, below, playback, tail).await?;
        if cx.read(|memory| self.clip(memory))? != active {
            return Ok(());
        }
        let playback = cx.write(|memory| -> Result<_, MemFault> {
            self.merge_events(memory, mask)?;
            self.playback(memory)
        })?;
        if !playback.looping() {
            target = cx.write(|memory| -> Result<_, MemFault> {
                let status = self.at(0x11);
                memory.set_u8(status, ChannelStatus(memory.u8(status)?).finish())?;
                Self::end_frame(memory, element, &mut mxcsr)
            })?;
            return self.commit(cx, below, active, target).await;
        }

        if playback.selects_loop_variant()
            && cx.read(|memory| memory.u16(element.wrapping_add(0x2e)))? == 0
        {
            // The remapper writes a packed clip through ESI and returns
            // the result pointer. It may choose an alternate clip by RNG.
            let result = cx.esp().wrapping_sub(below).wrapping_add(40);
            let pointer = cx
                .call(
                    GuestCall::new(REMAP_CLIP)
                        .reserve(below)
                        .eax(active.0)
                        .edi(advance.manager)
                        .esi(result)
                        .args([active.0]),
                )
                .await?
                .eax;
            active = ClipRef(cx.read(|memory| memory.u32(pointer))?);
            cx.write(|memory| -> Result<(), MemFault> {
                let playback = self.playback(memory)?;
                memory.set_u32(self.at(4), active.0)?;
                if playback.resets_speed() {
                    memory.set_u32(self.at(0x18), memory.u32(ONE)?)?;
                }
                Ok(())
            })?;
            element = self.element(cx, below).await?.unwrap_or(0);
        }

        let (loop_frame, playback) = cx.read(|memory| -> Result<_, MemFault> {
            Ok((
                memory.u16(element.wrapping_add(0x2e))? as i16,
                self.playback(memory)?,
            ))
        })?;
        let wrapped = WrappedInterval::new(target, clip_end, loop_frame, &mut mxcsr);
        let range = EventRange {
            owner,
            element,
            start: wrapped.start,
            end: wrapped.end,
        };
        let mask = advance.events(cx, below, playback, range).await?;
        if cx.read(|memory| self.clip(memory))? == active {
            cx.write(|memory| -> Result<(), MemFault> {
                self.merge_events(memory, mask)?;
                let status = self.at(0x11);
                memory.set_u8(status, ChannelStatus(memory.u8(status)?).wrap())
            })?;
        }
        self.commit(cx, below, active, wrapped.end).await
    }
}
