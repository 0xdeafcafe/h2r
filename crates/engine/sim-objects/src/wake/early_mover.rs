//! `109580 (mover: stack 0)`; `ret 4`: the early-mover wake
//! (docs/engine/sim-objects/object-update.md, "Slice 1: walks and
//! dispatchers"). Asks the spatial index for the objects in the mover's
//! sphere (`bb050`, a guest call: body `+28` location, `+30` centre, `+3c`
//! radius, all six lists, no type filter) into a `400`-entry buffer in its
//! frame, then, for each result that is ACTIVE, neither NEW nor DELETE and
//! not yet woken this tick (body `+c0` bit 2): sets that bit, stores the
//! mover at body `+b8`, wakes it ([`wake`]), and for a weapon, equipment,
//! garbage or projectile (type bits `0x3c`) also wakes it for the post
//! walk ([`wake_for_post`]) and sets NEW (header `+2` bit 3).
//!
//! The frame is retail's, `E` the entry `esp`: the stack probe `320560`
//! (inline: it stores its return address at `E-4` and `E-1008` and the
//! caller's `ecx` at `E-8`, and leaves `esp` at `E-1004`), `ebx` at
//! `E-1008`, `ebp` at `E-100c`, the count at `E-1004`, the buffer at
//! `E-1000`, then `esi` at `E-1010` and `edi` at `E-1014` once there is a
//! result. `bb050` is called below `E-100c`; the two wakes are entered at
//! `E-1018` with their return addresses there, and make their own pushes
//! below it with retail's `ebx` (the objects array), `esi` (the result's
//! header) and `edi` (its handle). The count is read back from its slot
//! each round, as retail does. The answer is the count (retail's `eax`).

use std::future::Future;

use guest_layout::entry::EntryError;
use guest_layout::memory::GuestMemory;
use guest_layout::{Fault, Mem, MemMut, Off};

use super::{Stack, wake, wake_for_post};

/// The stack probe retail makes the frame with (`eax` = [`FRAME`]).
pub const STACK_PROBE: u32 = 0x0032_0560;
/// The frame the probe makes.
pub const FRAME: u32 = 0x1004;
/// The most results the visit may return.
pub const RESULTS: u32 = 0x400;
/// All six partition lists.
pub const LISTS: u32 = 0x3f;
/// The bytes between the entry `esp` and the visit's arguments: the
/// frame and the pushes of `ebx` and `ebp`.
pub const VISIT_RESERVE: u32 = FRAME + 8;
/// The type bits woken for the post walk: weapon, equipment, garbage and
/// projectile.
pub const POST_TYPES: u32 = 0x3c;

/// The return addresses of the probe and the two wakes.
const AFTER_PROBE: u32 = 0x0010_958a;
const AFTER_WAKE: u32 = 0x0010_9622;
const AFTER_WAKE_FOR_POST: u32 = 0x0010_9638;

/// Header flags: ACTIVE, and NEW or DELETE.
const ACTIVE: u8 = 0x01;
const NEW_OR_DELETE: u8 = 0x18;
const NEW: u8 = 0x08;
/// Body `+c0` bit 2: woken by an early mover this tick.
const WOKEN: u8 = 0x04;

/// The registers `109580` is entered with that it stores: `esp` (at the
/// return address) and the caller's `ecx`, `ebx`, `ebp`, `esi` and `edi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub esp: u32,
    pub ecx: u32,
    pub ebx: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
}

/// Guest memory and the one guest call the kernel makes.
pub trait Host: Send {
    /// Runs `f` on guest memory.
    fn mem<R>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> R) -> R;
    /// `bb050` with these stack arguments, made `reserve` bytes below the
    /// entry `esp`; the `eax` it answers (the count in `ax`).
    fn spatial_visit(&mut self, args: [u32; 7], reserve: u32) -> impl Future<Output = Result<u32, EntryError>> + Send;
}

fn r8<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u8, Fault> {
    Off::<u8>::new(0).read(m, at)
}

fn w8<M: MemMut + ?Sized>(m: &mut M, at: u32, v: u8) -> Result<(), Fault> {
    Off::<u8>::new(0).write(m, at, v)
}

fn r32<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u32, Fault> {
    Off::<u32>::new(0).read(m, at)
}

fn w32<M: MemMut + ?Sized>(m: &mut M, at: u32, v: u32) -> Result<(), Fault> {
    Off::<u32>::new(0).write(m, at, v)
}

/// `[ebx+44]`: the objects array's element storage.
const DATA: u32 = 0x44;

/// `109580`. See the module docs.
pub async fn early_mover_wake<H: Host>(h: &mut H, e: Entry) -> Result<u32, EntryError> {
    let at = |down: u32| e.esp.wrapping_sub(down);
    let (array, args) = h.mem(|m| -> Result<(u32, [u32; 7]), Fault> {
        // `320560`: `call` pushes its return address, `push ecx`, then the
        // return address again at the new `esp`, which `ret` pops.
        w32(m, at(4), AFTER_PROBE)?;
        w32(m, at(8), e.ecx)?;
        w32(m, at(FRAME + 4), AFTER_PROBE)?;
        let mover = r32(m, e.esp.wrapping_add(4))?;
        w32(m, at(FRAME + 4), e.ebx)?;
        let array = r32(m, guest_layout::global::OBJECTS.base)?;
        let data = r32(m, array.wrapping_add(DATA))?;
        w32(m, at(FRAME + 8), e.ebp)?;
        let body = r32(m, data.wrapping_add((mover & 0xffff) * 12).wrapping_add(8))?;
        let radius = r32(m, body.wrapping_add(0x3c))?;
        Ok((array, [0, LISTS, body.wrapping_add(0x28), body.wrapping_add(0x30), radius, at(FRAME - 4), RESULTS]))
    })?;
    let found = h.spatial_visit(args, VISIT_RESERVE).await?;
    let count = found as u16 as i16 as i32 as u32;
    let out = h.mem(|m| -> Result<u32, Fault> {
        w32(m, at(FRAME), count)?;
        if (count as i32) <= 0 {
            return Ok(count);
        }
        w32(m, at(FRAME + 0xc), e.esi)?;
        w32(m, at(FRAME + 0x10), e.edi)?;
        let call = at(FRAME + 0x14);
        let mut i = 0u32;
        loop {
            let handle = r32(m, at(FRAME - 4).wrapping_add(i.wrapping_mul(4)))?;
            let header = r32(m, array.wrapping_add(DATA))?.wrapping_add((handle & 0xffff) * 12);
            let flags = r8(m, header.wrapping_add(2))?;
            if flags & ACTIVE != 0 && flags & NEW_OR_DELETE == 0 {
                let body = r32(m, header.wrapping_add(8))?;
                if r8(m, body.wrapping_add(0xc0))? & WOKEN == 0 {
                    let mover = r32(m, e.esp.wrapping_add(4))?;
                    let latch = r8(m, body.wrapping_add(0xc0))?;
                    w8(m, body.wrapping_add(0xc0), latch | WOKEN)?;
                    w32(m, body.wrapping_add(0xb8), mover)?;
                    let s = Stack { esp: call, ebx: array, esi: header, edi: handle };
                    w32(m, call, AFTER_WAKE)?;
                    wake(m, handle, s)?;
                    let kind = r8(m, header.wrapping_add(3))?;
                    if (1u32 << (kind & 31)) & POST_TYPES != 0 {
                        w32(m, call, AFTER_WAKE_FOR_POST)?;
                        wake_for_post(m, handle, s)?;
                        let f = r8(m, header.wrapping_add(2))?;
                        w8(m, header.wrapping_add(2), f | NEW)?;
                    }
                }
            }
            let n = r32(m, at(FRAME))?;
            i = i.wrapping_add(1);
            if (i as i32) >= (n as i32) {
                return Ok(n);
            }
        }
    })?;
    Ok(out)
}
