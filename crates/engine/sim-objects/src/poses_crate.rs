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

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use guest_layout::points;

use crate::callout::Callout;

const NONE: u32 = u32::MAX;
/// binary32 1.0: the weight `107000` and the value `11bce0` push.
const ONE: u32 = 0x3f80_0000;
/// The objects' and the physics components' data pointer (`+44`).
const DATA: u32 = 0x44;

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

/// The two channels `107000` evaluates, at these body offsets: a handle,
/// then the word at `+6`.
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
    h.write_u32(frame, s[1]);
    h.write_u32(frame.wrapping_add(4), s[2]);
    h.write_u32(frame.wrapping_add(8), s[0]);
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
    let def = h.definition(h.read_u32(body));
    let model = h.read_u32(def.wrapping_add(0x38));
    if model == NONE {
        return;
    }
    let graph = h.read_u32(h.definition(model).wrapping_add(4));
    if graph == NONE {
        return;
    }
    let graph_def = h.definition(graph);
    h.write_u32(entry.wrapping_add(4), graph_def);
    if h.read_u16(body.wrapping_add(0x12a)) == 0xffff {
        return;
    }
    let mut ecx = graph_def;
    for off in DEVICE_CHANNELS {
        let channel = body.wrapping_add(off);
        if h.read_u32(channel) == NONE || h.read_u16(channel.wrapping_add(6)) == 0xffff {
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
    let parent = h.read_u32(body.wrapping_add(0x138));
    if parent == NONE {
        return;
    }
    let found = h.call("scenery after root lookup badc0", GuestCall::new(LOOKUP).eax(parent).args([NONE])).await.eax;
    if found == 0 {
        return;
    }
    // Retail reads the parent's body from its slot, not from `badc0`.
    let parent_body = h.body(Datum(parent));
    let node = h.read_u16(parent_body.wrapping_add(0x116)) as i16 as i32 as u32;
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
    if (h.read_u16(body.wrapping_add(0xc0)) >> 12) & 1 != 0 {
        let component = h.read_u32(body.wrapping_add(0xb4));
        if component != NONE {
            let data = h.read_u32(h.read_u32(points::PHYSICS_COMPONENTS.base).wrapping_add(DATA));
            let record = data.wrapping_add((component & 0xffff) * 0xa0);
            let call = GuestCall::new(COMPONENT_UPDATE).ecx(data).edx(record).args([record, ONE]);
            h.call("crate component update 1d24a0", call).await;
            al = 1;
        }
    }
    if h.read_u8(body.wrapping_add(0xc1)) & 1 == 0 {
        let ticks = h.read_u32(h.read_u32(points::GAME_TIME.base).wrapping_add(8));
        h.write_u32(body.wrapping_add(0xbc), ticks);
        al = 1;
    }
    al
}
