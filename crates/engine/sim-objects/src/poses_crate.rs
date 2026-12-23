//! The pose slots `f0f50` (`vehi`) and `107000` (`devi`), the scenery
//! after-root `10a390` and the crate update `11bce0`, as typed kernels
//! over a [`SlotHost`] (docs/engine/sim-bridge/lifted-to-rust-map.md, "Pose
//! slots, scenery after-root and crate"). Each keeps its callees as guest
//! calls, made where retail makes them: `E` is the entry `ESP`, and each
//! call's frame is the bytes retail pushed below `E` before it
//! ([`VEHICLE_FRAME`], [`DEVICE_FRAME`], [`SCENERY_FRAME`],
//! [`CRATE_FRAME`]), so the callee's `ESP` is retail's.
//!
//! | Kernel | Retail | Guest calls |
//! |---|---|---|
//! | [`vehicle_pose`] | `(object, s0, s1, s2)`; `ret 10` | `f0760(object, f06e0, E-c)` with `{s1, s2, s0}` at `E-c` |
//! | [`device_pose`] | `(object, s0, s1, s2)`; `ret 10` | `1c6f60(1.0, s0, s1, s2)` per live channel (`ebx` the channel) |
//! | [`scenery_after_root`] | `(object, matrix)`; `ret 8` | `badc0(eax parent; -1)`, then `142a60` as Rust ([`SlotHost::compose`]) |
//! | [`crate_update`] | `(object) -> al`; `ret 4` | `1d24a0(component, 1.0)` |

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, DatumArray, points};
use sim_tags::generated::layout::{Hlmt, Obje};

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::kinds::parts::SceneryPart;
use crate::object_core::ObjectCore;

const NONE: u32 = u32::MAX;
/// binary32 1.0: the weight `107000` and the value `11bce0` push.
const ONE: u32 = 0x3f80_0000;

/// `f0760 (object, callback, frame)`; `ret c`: the vehicle pose's channels.
pub const VEHICLE_POSE_CHANNELS: u32 = points::VEHICLE_POSE_CHANNELS.base;
/// `f06e0`: the per-channel callback `f0f50` hands `f0760`.
pub const VEHICLE_POSE_CALLBACK: u32 = points::VEHICLE_POSE_CALLBACK.base;
/// `1c6f60 (ebx channel; weight, s0, s1, s2)`; `ret 10`.
pub const CHANNEL_EVALUATE: u32 = points::ANIMATION_CHANNEL_EVALUATE.base;
/// `badc0 (eax handle; mask) -> eax`; `ret 4`.
pub const LOOKUP: u32 = points::OBJECT_GET_TYPED.base;
/// `1d24a0 (component, value)`; `ret 8`.
pub const COMPONENT_UPDATE: u32 = points::PHYSICS_COMPONENT_UPDATE.base;

/// Every guest function the four kernels call.
pub const GUEST_CALLS: [u32; 4] = [VEHICLE_POSE_CHANNELS, CHANNEL_EVALUATE, LOOKUP, COMPONENT_UPDATE];

/// `f0f50`'s frame below `E` at its call: `sub esp, c`, the three words
/// `f0760` reads through its frame pointer.
pub const VEHICLE_FRAME: u32 = 0xc;
/// `107000`'s at its calls: `esi`, `ebx`, `ebp`, `edi` saved.
pub const DEVICE_FRAME: u32 = 0x10;
/// `10a390`'s at its call: `esi`, `edi` saved.
pub const SCENERY_FRAME: u32 = 8;
/// `11bce0`'s at its call: `esi` saved.
pub const CRATE_FRAME: u32 = 4;

guest_layout::layout! {
    /// The words of `{s1, s2, s0}` that `f0760` reads through its frame
    /// pointer.
    pub struct VehiclePoseFrame: 0x0c {
        S1 s1 @ 0x00: u32,
        S2 s2 @ 0x04: u32,
        S0 s0 @ 0x08: u32,
    }
}

guest_layout::layout! {
    /// An animation channel of a device body.
    pub struct Channel: 0x08 {
        /// The channel's handle, none for no channel.
        HANDLE handle @ 0x00: u32,
        /// The channel's word, none (`ffff`) for no channel.
        WORD word @ 0x06: u16,
    }
}

/// The two channels `107000` evaluates, at these body offsets.
const DEVICE_CHANNELS: [u32; 2] = [0x18c, 0x1ac];

/// Guest memory, guest calls and the node matrix composition.
pub trait SlotHost: Callout {
    /// `142a60 (ecx parent, edx matrix; out matrix)`, run as Rust: the
    /// node matrix at `matrix` composed after the one at `parent`, written
    /// back over `matrix`.
    fn compose(&mut self, parent: u32, matrix: u32);
}

/// `f0f50 (object, s0, s1, s2)`; `ret 10`. Writes `{s1, s2, s0}` at
/// `E-c` and calls `f0760(object, f06e0, E-c)`.
pub async fn vehicle_pose<H: Callout>(h: &mut H, entry: u32, object: u32, s: [u32; 3]) {
    let frame = entry.wrapping_sub(VEHICLE_FRAME);
    h.set_field(frame, VehiclePoseFrame::S1, s[1]);
    h.set_field(frame, VehiclePoseFrame::S2, s[2]);
    h.set_field(frame, VehiclePoseFrame::S0, s[0]);
    h.call(
        "vehicle pose channels f0760",
        GuestCall::new(VEHICLE_POSE_CHANNELS).args([object, VEHICLE_POSE_CALLBACK, frame]),
    )
    .await;
}

/// `107000 (object, s0, s1, s2)`; `ret 10`. With a model (definition
/// `+38`) and its graph (model `+4`), stores the graph's definition over
/// its `object` argument (`E+4`); with an animation block (`+12a`) it
/// evaluates each channel at `+18c` and `+1ac` whose handle and word `+6`
/// are not none.
///
/// `1c6f60` reads `ebx` (the channel); `ecx`, `esi` and `edi` it saves, so
/// each holds what retail holds there: the graph's definition, or what the
/// first evaluate left in `ecx`; the body; `s2`.
pub async fn device_pose<H: Callout>(h: &mut H, entry: u32, object: u32, s: [u32; 3]) {
    let body = h.body(Datum(object));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let model = h.field(def, Obje::MODEL).0;
    if model == NONE {
        return;
    }
    let render_model = h.field(h.definition(model), Hlmt::RENDER_MODEL).0;
    if render_model == NONE {
        return;
    }
    let graph_def = h.definition(render_model);
    h.write_u32(entry.wrapping_add(4), graph_def);
    if h.field(body, ObjectCore::ANIMATION_MANAGER) == -1 {
        return;
    }
    let mut ecx = graph_def;
    for off in DEVICE_CHANNELS {
        let channel = body.wrapping_add(off);
        if h.field(channel, Channel::HANDLE) == NONE || h.field(channel, Channel::WORD) == 0xffff {
            continue;
        }
        let call = GuestCall::new(CHANNEL_EVALUATE).ebx(channel).ecx(ecx).esi(body).edi(s[2]).args([ONE, s[0], s[1], s[2]]);
        ecx = h.call("device pose channel evaluate 1c6f60", call).await.ecx;
    }
}

/// `10a390 (object, matrix)`; `ret 8`. The parent (scenery body `+138`),
/// when not none and `badc0(parent, -1)` answers an object, composes the
/// matrix after its root node matrix (the parent's body `+ [body+116]`).
pub async fn scenery_after_root<H: SlotHost>(h: &mut H, object: u32, matrix: u32) {
    let body = h.body(Datum(object));
    let parent = h.field(kind_part(body), SceneryPart::PARENT);
    if parent == NONE {
        return;
    }
    let found = h.call("scenery after root lookup badc0", GuestCall::new(LOOKUP).eax(parent).args([NONE])).await.eax;
    if found == 0 {
        return;
    }
    // Retail reads the parent's body from its slot, not from `badc0`.
    let parent_body = h.body(Datum(parent));
    let node = h.field(parent_body, ObjectCore::NODES_OFFSET) as i32 as u32;
    h.compose(parent_body.wrapping_add(node), matrix);
}

/// `11bce0 (object) -> al`; `ret 4`. With body `+c0` bit 12 and a physics
/// component (`+b4`), `1d24a0(component record, 1.0)` and the result is 1;
/// with body `+c1` bit 0 clear, the tick count (game time `+8`) is stored
/// at body `+bc` and the result is 1. Otherwise 0.
///
/// The component's record is `[[51e9b8] + 44] + index * a0`; at the call
/// `ecx` holds the array's data and `edx` the record.
pub async fn crate_update<H: Callout>(h: &mut H, object: u32) -> u8 {
    let body = h.body(Datum(object));
    let mut al = 0;
    if (h.field(body, ObjectCore::PHYSICS_FLAGS_2) >> 4) & 1 != 0 {
        let component = h.field(body, ObjectCore::PHYSICS);
        if component != NONE {
            let data = h.field(h.read_u32(points::PHYSICS_COMPONENTS.base), DatumArray::DATA);
            let record = data.wrapping_add((component & 0xffff) * 0xa0);
            let call = GuestCall::new(COMPONENT_UPDATE).ecx(data).edx(record).args([record, ONE]);
            h.call("crate component update 1d24a0", call).await;
            al = 1;
        }
    }
    if h.field(body, ObjectCore::PHYSICS_FLAGS_2) & 1 == 0 {
        let ticks = h.read_u32(h.read_u32(points::GAME_TIME.base).wrapping_add(8));
        h.set_field(body, ObjectCore::UPDATED_TICK, ticks);
        al = 1;
    }
    al
}
