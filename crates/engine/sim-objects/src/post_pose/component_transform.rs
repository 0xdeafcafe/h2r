//! `bc5e0 (object: stack 0)`; `ret 4`: the physics component's transform
//! and velocities into the object, and body `+c1` bit 0 ("attached to an
//! early mover"), transcribed from
//! retail's function.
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
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use super::component_nodes::Component;

guest_layout::layout! {
    /// `bc6a0`'s frame at `S` (`entry - 68`).
    pub struct Frame: 0x68 {
        /// The answer of `1d1c10`: the component moved.
        MOVED moved @ 0x13: u8,
        /// The body.
        BODY body @ 0x14: u32,
        /// The up vector's address.
        UP up @ 0x18: u32,
        /// The angular velocity out.
        ANGULAR angular @ 0x1c: [u32; 3],
        /// The linear velocity out.
        LINEAR linear @ 0x28: [u32; 3],
        /// The transform `1d4360` fills (`34` bytes).
        TRANSFORM transform @ 0x34: [u32; 13],
        /// The transform's forward vector.
        FORWARD forward @ 0x38: [u32; 3],
        /// The transform's up vector.
        TRANSFORM_UP transform_up @ 0x50: [u32; 3],
        /// The transform's position.
        POSITION position @ 0x5c: [u32; 3],
    }
}

guest_layout::layout! {
    /// The game globals.
    pub struct Globals: 0x10 {
        /// The network mode.
        MODE mode @ 0xc: u8,
    }
}

/// Bytes of the frame below the entry's `ESP` with all four registers
/// pushed, and with `esi` and `ebp` popped again.
pub const FRAME_BYTES: u32 = 0x68;
pub const SETTLE_FRAME_BYTES: u32 = 0x60;

/// `bc5e0`. `entry_esi` is `esi` at entry, which the settle call sees
/// after retail pops it.
pub async fn component_transform<H: Callout>(h: &mut H, entry: u32, object: u32, entry_esi: u32) {
    let s = entry.wrapping_sub(FRAME_BYTES);
    let body = h.body(Datum(object));
    h.set_field(s, Frame::BODY, body);
    let set = if (h.field(body, ObjectCore::PHYSICS_FLAGS) >> 6) & 1 == 0 {
        // `bc763`: the parent's bit, or 1 for none.
        let parent = h.field(body, ObjectCore::PARENT).0;
        parent == NONE || h.field(h.body(Datum(parent)), ObjectCore::PHYSICS_FLAGS_2) & 1 != 0
    } else {
        h.enter(s);
        let component = h.field(body, ObjectCore::PHYSICS);
        let records = h.read_u32(h.read_u32(COMPONENTS).wrapping_add(DATA));
        let record = ((component & 0xffff).wrapping_mul(5) << 5).wrapping_add(records);
        let moved = h
            .call("component transform: moved 1d1c10", GuestCall::new(COMPONENT_MOVED).eax(component & 0xffff).esi(record))
            .await
            .eax as u8;
        h.set_field(s, Frame::MOVED, moved);
        let go = if moved != 0 {
            let flags = h.field(record, Component::FLAGS) & 0xfffe_ffff;
            h.set_field(record, Component::FLAGS, flags);
            true
        } else {
            h.field(body, ObjectCore::PHYSICS_FLAGS_2) & 1 != 0
        };
        // `ebx`: the object, or the forward pointer `place` set.
        let mut ebx = object;
        if go {
            let bodies = h.field(record, Component::RIGID_COUNT);
            if bodies as i32 > 0 {
                ebx = place(h, s, object, record, bodies).await;
            }
        }
        // `bc727`: `esi` and `ebp` are popped.
        let moved = h.field(s, Frame::MOVED);
        let mode = h.field(h.read_u32(GAME_GLOBALS), Globals::MODE);
        if mode != 4 && (h.field(body, ObjectCore::PHYSICS_FLAGS_2) >> 3) & 1 != 0 {
            h.enter(entry.wrapping_sub(SETTLE_FRAME_BYTES));
            let handle = h.field(body, ObjectCore::PHYSICS);
            let ebx = (ebx & !0xff) | u32::from(moved == 0);
            h.call(
                "component transform: settle 1d96d0",
                GuestCall::new(COMPONENT_SETTLE).eax(handle).ebx(ebx).esi(entry_esi).edi(body),
            )
            .await;
            let c1 = h.field(body, ObjectCore::PHYSICS_FLAGS_2) & 0xf7;
            h.set_field(body, ObjectCore::PHYSICS_FLAGS_2, c1);
        }
        moved == 0
    };
    let c1 = h.field(body, ObjectCore::PHYSICS_FLAGS_2);
    h.set_field(body, ObjectCore::PHYSICS_FLAGS_2, if set { c1 | 1 } else { c1 & 0xfe });
}

/// `bc657`..`bc723`: the transform and the velocities, with `bodies` the
/// record's rigid body count (above 0). Answers `ebx` as retail leaves it:
/// the forward pointer (`&S+38`, or 0 under component flags bit 1) once
/// placed, else the object.
async fn place<H: Callout>(h: &mut H, s: u32, object: u32, record: u32, bodies: u32) -> u32 {
    let l = move |o: u32| s.wrapping_add(o);
    let mut placed = false;
    if (h.field(record, Component::FLAGS) >> 8) & 1 == 0 {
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
                GuestCall::new(COMPONENT_TRANSFORM).eax(l(Frame::TRANSFORM.offset)).esi(record).edi(record).args([l(Frame::TRANSFORM.offset)]),
            )
            .await;
            placed = true;
        }
    }
    let mut ebx = object;
    let (linear, angular) = if placed {
        h.set_field(s, Frame::UP, l(Frame::TRANSFORM_UP.offset));
        let (forward, up) = if (h.field(record, Component::FLAGS) >> 1) & 1 != 0 {
            ebx = 0;
            (0, 0)
        } else {
            ebx = l(Frame::FORWARD.offset);
            h.call(
                "component transform: parent relative b91d0",
                GuestCall::new(PARENT_RELATIVE).eax(object).esi(l(Frame::FORWARD.offset)).edi(l(Frame::TRANSFORM_UP.offset)),
            )
            .await;
            (l(Frame::FORWARD.offset), h.field(s, Frame::UP))
        };
        h.call(
            "component transform: set transform b7430",
            GuestCall::new(SET_TRANSFORM).args([object, l(Frame::POSITION.offset), forward, up, 0, 0, 0, 0, 1]),
        )
        .await;
        if h.field(s, Frame::MOVED) != 0 {
            h.call(
                "component transform: linear velocity 1d09d0",
                GuestCall::new(RIGID_LINEAR).eax(0).ecx(l(Frame::LINEAR.offset)).edx(record).esi(object).edi(0),
            )
            .await;
            let angular = if (h.field(record, Component::FLAGS) >> 1) & 1 != 0 {
                0
            } else {
                // `bc704 mov edi, ecx`: the out pointer as the callee leaves `ecx`.
                h.call(
                    "component transform: angular velocity 1d0ad0",
                    GuestCall::new(RIGID_ANGULAR).eax(0).ecx(l(Frame::ANGULAR.offset)).edx(record).esi(object).edi(0),
                )
                .await
                .ecx
            };
            (l(Frame::LINEAR.offset), angular)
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
