//! The light link `0xc2d00` (`LIGHT_LINK`, `(light: stack 0)`, `ret 4`) as
//! a typed kernel over a [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Objects, units, weapons, vehicles"): a caller
//! that holds guest memory and can make a guest call (the attachment refresh
//! of a script builtin) links a light by running it. Every callee is one
//! guest call, in retail's order; the kernel keeps no state.
//!
//! `E` is the entry `ESP`, `S = E - 0x8c` the `ESP` after the prologue
//! (`sub esp, 7c`, four pushes). The frame holds a scratch word at `S+18`
//! (`16a8e0`'s out word), a byte at `S+13` (the list add's overflow byte)
//! and the `b8d30` block at `S+1c`.
//!
//! With `L` the light's element (`[[4e030c] + 44] + (light & ffff) * 110`),
//! `D` its definition (the tag datum at `L+4`, `[[4e3b44] + (tag & ffff) *
//! 10 + 8]`) and `F` the flag byte `L+2`:
//!
//! 1. Without bit 1 (active) of `F`, nothing happens.
//! 2. With bit 2 of `F`, `c0840(eax L+90, esi L+84; L+a0, L+9c)`.
//! 3. With the marker word `L+54` not `ffff`: `b8c40(eax marker, ecx owner
//!    L+4c)` answers the marker name. With bit 5 of `D`'s first dword,
//!    `16640f(ecx owner; name, L+84, L+ac, L+b8)` and, when it answers yes,
//!    the position `L+90` is `L+84 + L+ac`. Otherwise `b8d30(ebx block, cl
//!    0; owner, name, 1)` and the block's `+60`, `+3c`, `+54` vectors are
//!    copied to `L+84`, `L+ac`, `L+b8`, the position being `L+ac + L+84`.
//! 4. With the marker word `ffff` and a parent (`L+58`) that is not none:
//!    the parent's node matrix (body `+116` words in, `L+5c` nodes of `34`
//!    bytes) goes through `142570(eax L+60, edx L+84; matrix)`, `L+6c` and
//!    `L+78` rotate by its rows into `L+ac` and `L+b8`, and the position is
//!    `L+84 + L+ac`.
//! 5. `c28b0(eax light)`. Then, when `F` has no bit 3 (linked), the
//!    location word `L+48` is `ffff`, `D`'s bit 15 is set and the radius
//!    `L+24` is above `[45dbd8]`: `16a8e0(0d800001, L+18, radius, light,
//!    none, L+18, &scratch)` and `L+18` is copied to `L+38`.
//! 6. `11bed0(edx L+38, esi L+44)`. With the word `L+48` still `ffff`, and
//!    `F` bit 0 clear or `D`'s bit 3 set: `ba300(eax L+44, ecx owner)` (the
//!    parent for an owner of none), or with neither `11bed0(edx L+18, esi
//!    L+44)`.
//! 7. `1cac60(eax 0; 4e0310, light, L+10, L+18, radius, L+44, 0, 0,
//!    &byte)`; bit 3 of `F` is set.

use guest_layout::entry::GuestCall;

use crate::callout::Callout;

/// The entry `ESP` to `S`: the frame below the entry.
pub const FRAME_BYTES: u32 = 0x8c;

/// The guest functions.
pub mod addr {
    pub const LINK: u32 = 0x000c_2d00;
    /// `eax` the marker word, `ecx` the object; `eax` the name.
    pub const NAME: u32 = 0x000b_8c40;
    /// `(eax L+90, esi L+84; L+a0, L+9c)`; `ret 8`.
    pub const C0840: u32 = 0x000c_0840;
    /// `ecx` the owner; `(name, L+84, L+ac, L+b8)`; `al` yes; `ret 10`.
    pub const MARKER_FRAME: u32 = 0x0016_640f;
    /// `ebx` the block, `cl` 0; `(owner, name, 1)`; `ret c`.
    pub const MARKER_TRANSFORMS: u32 = 0x000b_8d30;
    /// `eax` the point, `edx` the out vector; `(matrix)`; `ret 4`.
    pub const TRANSFORM_POINT: u32 = 0x0014_2570;
    /// `eax` the light.
    pub const C28B0: u32 = 0x000c_28b0;
    /// `(0d800001, centre, radius, light, none, centre, &out)`; `ret 1c`.
    pub const SPHERE_CONTACT: u32 = 0x0016_a8e0;
    /// `edx` the point, `esi` the location out.
    pub const LOCATION: u32 = 0x0011_bed0;
    /// `eax` the location out, `ecx` the object.
    pub const OBJECT_LOCATION: u32 = 0x000b_a300;
    /// `eax` 0; `(lists, light, L+10, L+18, radius, L+44, 0, 0, &byte)`; `ret 24`.
    pub const LIST_ADD: u32 = 0x001c_ac60;
}
use addr::*;

/// Every guest function the link calls.
pub const GUEST_CALLS: &[u32] = &[
    NAME,
    C0840,
    MARKER_FRAME,
    MARKER_TRANSFORMS,
    TRANSFORM_POINT,
    C28B0,
    SPHERE_CONTACT,
    LOCATION,
    OBJECT_LOCATION,
    LIST_ADD,
];

const NONE: u32 = 0xffff_ffff;
/// The lights array pointer, the object array pointer and the light lists.
const LIGHTS: u32 = 0x004e_030c;
const OBJECTS: u32 = 0x004e_0300;
const LIGHT_LISTS: u32 = 0x004e_0310;
/// `[45dbd8]`: `0.0`.
const ZERO: u32 = 0x0045_dbd8;
/// The light element's size.
const STRIDE: u32 = 0x110;
/// The sphere contact's first argument.
const CONTACT_FLAGS: u32 = 0x0d80_0001;

/// `0xc2d00(light)`; `entry` is the callee's `ESP` at its first instruction.
pub async fn link<H: Callout>(h: &mut H, entry: u32, light: u32) {
    let s = entry.wrapping_sub(FRAME_BYTES);
    h.enter(s);
    let scratch = s.wrapping_add(0x18);
    let overflow = s.wrapping_add(0x13);
    let block = s.wrapping_add(0x1c);

    let array = h.read_u32(LIGHTS);
    let data = h.read_u32(array.wrapping_add(0x44));
    let l = data.wrapping_add((light & 0xffff).wrapping_mul(STRIDE));
    let at = |off: u32| l.wrapping_add(off);
    let definition = h.definition(h.read_u32(at(4)));
    if h.read_u8(at(2)) & 2 == 0 {
        return;
    }
    if h.read_u8(at(2)) & 4 != 0 {
        h.call("light link c0840", GuestCall::new(C0840).eax(at(0x90)).esi(at(0x84)).args([at(0xa0), at(0x9c)])).await;
    }
    let marker = h.read_u16(at(0x54));
    if marker != 0xffff {
        let owner = h.read_u32(at(0x4c));
        let name = h.call("light link b8c40", GuestCall::new(NAME).eax(u32::from(marker)).ecx(owner)).await.eax;
        let mut placed = false;
        if h.read_u8(definition) & 0x20 != 0 {
            let r = h
                .call(
                    "light link 16640f",
                    GuestCall::new(MARKER_FRAME).ecx(owner).args([name, at(0x84), at(0xac), at(0xb8)]),
                )
                .await;
            if r.eax & 0xff != 0 {
                for i in 0..3 {
                    let sum = h.f32_at(at(0x84 + i * 4)) + h.f32_at(at(0xac + i * 4));
                    h.put_f32(at(0x90 + i * 4), sum);
                }
                placed = true;
            }
        }
        if !placed {
            h.call("light link b8d30", GuestCall::new(MARKER_TRANSFORMS).ecx(0).ebx(block).args([owner, name, 1])).await;
            for (from, to) in [(0x60, 0x84), (0x3c, 0xac), (0x54, 0xb8)] {
                for i in 0..3 {
                    let v = h.read_u32(block.wrapping_add(from + i * 4));
                    h.write_u32(at(to + i * 4), v);
                }
            }
            for i in 0..3 {
                let sum = h.f32_at(at(0xac + i * 4)) + h.f32_at(at(0x84 + i * 4));
                h.put_f32(at(0x90 + i * 4), sum);
            }
        }
    } else {
        let parent = h.read_u32(at(0x58));
        if parent != NONE {
            let objects = h.read_u32(OBJECTS);
            let slots = h.read_u32(objects.wrapping_add(0x44));
            let body = h.read_u32(slots.wrapping_add((parent & 0xffff).wrapping_mul(12)).wrapping_add(8));
            let node = i32::from(h.read_u16(at(0x5c)) as i16).wrapping_mul(0x34) as u32;
            let m = body
                .wrapping_add(node)
                .wrapping_add(i32::from(h.read_u16(body.wrapping_add(0x116)) as i16) as u32);
            h.call("light link 142570", GuestCall::new(TRANSFORM_POINT).eax(at(0x60)).edx(at(0x84)).args([m])).await;
            // The rows of the matrix turn the two vectors into the two
            // out vectors: (`L+6c`, `L+70`, `L+74`) into `L+ac`, and
            // (`L+78`, `L+7c`, `L+80`) into `L+b8`.
            for (from, to) in [(0x6c, 0xac), (0x78, 0xb8)] {
                let x0 = h.f32_at(at(from));
                let x1 = h.f32_at(at(from + 4));
                let x2 = h.f32_at(at(from + 8));
                let f = |h: &H, off: u32| h.f32_at(m.wrapping_add(off));
                let a = f(h, 0x1c) * x2 + f(h, 0x10) * x1 + f(h, 0x04) * x0;
                let b = f(h, 0x08) * x0 + f(h, 0x20) * x2 + f(h, 0x14) * x1;
                let c = f(h, 0x0c) * x0 + f(h, 0x24) * x2 + f(h, 0x18) * x1;
                h.put_f32(at(to), a);
                h.put_f32(at(to + 4), b);
                h.put_f32(at(to + 8), c);
            }
            for i in 0..3 {
                let sum = h.f32_at(at(0x84 + i * 4)) + h.f32_at(at(0xac + i * 4));
                h.put_f32(at(0x90 + i * 4), sum);
            }
        }
    }
    h.call("light link c28b0", GuestCall::new(C28B0).eax(light)).await;
    if h.read_u8(at(2)) & 8 == 0
        && h.read_u16(at(0x48)) == 0xffff
        && h.read_u32(definition) & 0x8000 != 0
        && h.f32_at(at(0x24)) > h.f32_at(ZERO)
    {
        let radius = h.read_u32(at(0x24));
        h.call(
            "light link 16a8e0",
            GuestCall::new(SPHERE_CONTACT).ebx(0).esi(0).edi(0).args([CONTACT_FLAGS, at(0x18), radius, light, NONE, at(0x18), scratch]),
        )
        .await;
        for i in 0..3 {
            let v = h.read_u32(at(0x18 + i * 4));
            h.write_u32(at(0x38 + i * 4), v);
        }
    }
    h.call("light link 11bed0", GuestCall::new(LOCATION).edx(at(0x38)).esi(at(0x44))).await;
    if h.read_u16(at(0x48)) == 0xffff && (h.read_u8(at(2)) & 1 == 0 || h.read_u8(definition) & 8 != 0) {
        let mut object = h.read_u32(at(0x4c));
        if object == NONE {
            object = h.read_u32(at(0x58));
        }
        if object != NONE {
            h.call("light link ba300", GuestCall::new(OBJECT_LOCATION).eax(at(0x44)).ecx(object)).await;
        } else {
            h.call("light link 11bed0 centre", GuestCall::new(LOCATION).edx(at(0x18)).esi(at(0x44))).await;
        }
    }
    let radius = h.read_u32(at(0x24));
    h.call(
        "light link 1cac60",
        GuestCall::new(LIST_ADD).eax(0).args([LIGHT_LISTS, light, at(0x10), at(0x18), radius, at(0x44), 0, 0, overflow]),
    )
    .await;
    let flags = h.read_u8(at(2));
    h.write_u8(at(2), flags | 8);
}

#[cfg(test)]
mod tests;
