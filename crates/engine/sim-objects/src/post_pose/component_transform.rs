//! `bc5e0 (object: stack 0)`; `ret 4`: the physics component's transform
//! and velocities into the object, and body `+c1` bit 0 ("attached to an
//! early mover"), transcribed from the register-level body
//! (`engine::sim_objects::post`).
//!
//! The frame is `sub esp, 58`, `ebx` and `edi`; with the component active
//! (body `+c0` bit 6) also `ebp` and `esi`. `S` is `ESP` after all four
//! (`entry - 68`); retail keeps at `S+13` the moved answer, at `S+14` the
//! body, at `S+18` the up vector's address, at `S+1c` the angular and
//! `S+28` the linear velocity, at `S+34` the `34`-byte transform
//! `1d4360` fills (its forward at `S+38`, up at `S+50`, position at
//! `S+5c`).
//!
//! | Step | Calls |
//! |---|---|
//! | moved | `1d1c10(esi record)`; when it answers, component flags bit 16 cleared |
//! | placed | with rigid bodies (`+74` above 0) and component flags bit 8 clear, `1d1ca0(eax +74, edi record)`; when it answers, `1d4360(edi record; &S+34)`, `b91d0(eax object, esi &S+38, edi &S+50)` unless component flags bit 1, `b7430(object, &S+5c, forward, up, 0, 0, 0, 0, 1)` |
//! | velocities | moved: `1d09d0(eax 0, ecx &S+28, edx record)`, and `1d0ad0(eax 0, ecx &S+1c, edx record)` unless flags bit 1; `b7740(eax object, ecx linear, edi angular; 0)`, the zero vector `[4687a4]` for both when the component did not move or was not placed |
//! | settle | outside network mode 4, with body `+c0` bit 11: `1d96d0(eax component handle)` (after `esi` and `ebp` are popped), and body `+c1` bit 3 cleared |
//!
//! Without an active component, body `+c1` bit 0 becomes the parent's
//! (1 for none); with one, it is set when the component did not move.

use guest_layout::Datum;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::GuestCall;

use super::addr::*;
use super::NONE;
use crate::callout::Callout;

/// Bytes of the frame below the entry's `ESP` with all four registers
/// pushed, and with `esi` and `ebp` popped again.
pub const FRAME_BYTES: u32 = 0x68;
pub const SETTLE_FRAME_BYTES: u32 = 0x60;

/// `bc5e0`. `entry_esi` is `esi` at entry, which the settle call sees
/// after retail pops it.
pub async fn component_transform<H: Callout>(h: &mut H, entry: u32, object: u32, entry_esi: u32) {
    let s = entry.wrapping_sub(FRAME_BYTES);
    let l = move |o: u32| s.wrapping_add(o);
    let body = h.body(Datum(object));
    h.write_u32(l(0x14), body);
    let set = if (h.read_u8(body.wrapping_add(0xc0)) >> 6) & 1 == 0 {
        // `bc763`: the parent's bit, or 1 for none.
        let parent = h.read_u32(body.wrapping_add(0x14));
        parent == NONE || h.read_u8(h.body(Datum(parent)).wrapping_add(0xc1)) & 1 != 0
    } else {
        h.enter(s);
        let component = h.read_u32(body.wrapping_add(0xb4));
        let records = h.read_u32(h.read_u32(COMPONENTS).wrapping_add(DATA));
        let record = ((component & 0xffff).wrapping_mul(5) << 5).wrapping_add(records);
        let moved = h
            .call("component transform: moved 1d1c10", GuestCall::new(COMPONENT_MOVED).eax(component & 0xffff).esi(record))
            .await
            .eax as u8;
        h.write_u8(l(0x13), moved);
        let go = if moved != 0 {
            let flags = h.read_u32(record.wrapping_add(4)) & 0xfffe_ffff;
            h.write_u32(record.wrapping_add(4), flags);
            true
        } else {
            h.read_u8(body.wrapping_add(0xc1)) & 1 != 0
        };
        // `ebx`: the object, or the forward pointer `place` set.
        let mut ebx = object;
        if go {
            let bodies = h.read_u32(record.wrapping_add(0x74));
            if bodies as i32 > 0 {
                ebx = place(h, s, object, record, bodies).await;
            }
        }
        // `bc727`: `esi` and `ebp` are popped.
        let moved = h.read_u8(l(0x13));
        let mode = h.read_u8(h.read_u32(GAME_GLOBALS).wrapping_add(0xc));
        if mode != 4 && (h.read_u16(body.wrapping_add(0xc0)) >> 11) & 1 != 0 {
            h.enter(entry.wrapping_sub(SETTLE_FRAME_BYTES));
            let handle = h.read_u32(body.wrapping_add(0xb4));
            let ebx = (ebx & !0xff) | u32::from(moved == 0);
            h.call(
                "component transform: settle 1d96d0",
                GuestCall::new(COMPONENT_SETTLE).eax(handle).ebx(ebx).esi(entry_esi).edi(body),
            )
            .await;
            let c1 = h.read_u8(body.wrapping_add(0xc1)) & 0xf7;
            h.write_u8(body.wrapping_add(0xc1), c1);
        }
        moved == 0
    };
    let c1 = h.read_u8(body.wrapping_add(0xc1));
    h.write_u8(body.wrapping_add(0xc1), if set { c1 | 1 } else { c1 & 0xfe });
}

/// `bc657`..`bc723`: the transform and the velocities, with `bodies` the
/// record's rigid body count (above 0). Answers `ebx` as retail leaves it:
/// the forward pointer (`&S+38`, or 0 under component flags bit 1) once
/// placed, else the object.
async fn place<H: Callout>(h: &mut H, s: u32, object: u32, record: u32, bodies: u32) -> u32 {
    let l = move |o: u32| s.wrapping_add(o);
    let mut placed = false;
    if (h.read_u32(record.wrapping_add(4)) >> 8) & 1 == 0 {
        let has = h
            .call(
                "component transform: has transform 1d1ca0",
                GuestCall::new(COMPONENT_HAS_TRANSFORM).eax(bodies).esi(record).edi(record),
            )
            .await
            .eax as u8;
        if has != 0 {
            h.call(
                "component transform: transform 1d4360",
                GuestCall::new(COMPONENT_TRANSFORM).eax(l(0x34)).esi(record).edi(record).args([l(0x34)]),
            )
            .await;
            placed = true;
        }
    }
    let mut ebx = object;
    let (linear, angular) = if placed {
        h.write_u32(l(0x18), l(0x50));
        let (forward, up) = if (h.read_u32(record.wrapping_add(4)) >> 1) & 1 != 0 {
            ebx = 0;
            (0, 0)
        } else {
            ebx = l(0x38);
            h.call(
                "component transform: parent relative b91d0",
                GuestCall::new(PARENT_RELATIVE).eax(object).esi(l(0x38)).edi(l(0x50)),
            )
            .await;
            (l(0x38), h.read_u32(l(0x18)))
        };
        h.call(
            "component transform: set transform b7430",
            GuestCall::new(SET_TRANSFORM).args([object, l(0x5c), forward, up, 0, 0, 0, 0, 1]),
        )
        .await;
        if h.read_u8(l(0x13)) != 0 {
            h.call(
                "component transform: linear velocity 1d09d0",
                GuestCall::new(RIGID_LINEAR).eax(0).ecx(l(0x28)).edx(record).esi(object).edi(0),
            )
            .await;
            let angular = if (h.read_u32(record.wrapping_add(4)) >> 1) & 1 != 0 {
                0
            } else {
                // `bc704 mov edi, ecx`: the out pointer as the callee leaves `ecx`.
                h.call(
                    "component transform: angular velocity 1d0ad0",
                    GuestCall::new(RIGID_ANGULAR).eax(0).ecx(l(0x1c)).edx(record).esi(object).edi(0),
                )
                .await
                .ecx
            };
            (l(0x28), angular)
        } else {
            let zero = h.read_u32(ZERO_VECTOR);
            (zero, zero)
        }
    } else {
        let zero = h.read_u32(ZERO_VECTOR);
        (zero, zero)
    };
    h.call(
        "component transform: set velocity b7740",
        GuestCall::new(SET_VELOCITY).eax(object).ecx(linear).edi(angular).args([0]),
    )
    .await;
    ebx
}
