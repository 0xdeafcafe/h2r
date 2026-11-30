//! The vehicle pose's channels `f0760` and their callback `f06e0` as typed
//! entries (docs/rewrites/sim-objects/object-update.md, "Typed guest callouts"; slice K4
//! of docs/rewrites/sim-world/sim-world-design.md), replacing the register-level bodies
//! of `engine::sim_objects::vehicle_channels`.
//!
//! The kernels are `sim_objects::vehicle_pose::{channels, sample}`;
//! [`PoseCalls`] and [`SampleCalls`] are the live hosts. The channels'
//! frame is a [`Scratch`] below the entry's `ESP` at retail's offsets: the
//! root velocity at `+18`, the list channel's record at `+2c`, the main
//! record at `+4c`, the graph iterator at `+6c` (its entry's channel at
//! `+8c`, its animation at `+90`) and the find outs. The callee tables are
//! `sim_objects::vehicle_pose`'s docs.

use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryResult, GuestCall, Ret};
use guest_layout::points;
use sim_objects::ObjectRecord;
use sim_objects::vehicle_pose::{
    self, CALLBACK_SCALE, Constants, FIND_IDS, FIND_KIND, Facts, PoseHost, SampleHost, Slot,
};

use super::{K_ONE, NONE, VehicleCalls, fault};
use crate::callouts::Scratch;

/// `f0760`'s frame below its return address, and where its slots sit in it.
const FRAME: u32 = 0xb0;
const VELOCITY: u32 = 0x18;
const LIST: u32 = 0x2c;
const MAIN: u32 = 0x4c;
const ITERATOR: u32 = 0x6c;
const ITERATOR_CHANNEL: u32 = 0x8c;
const ITERATOR_ANIMATION: u32 = 0x90;
/// The named finds' outs, and the indexed finds'.
const FIND_OUT: [u32; 6] = [0x9c, 0xa0, 0xa4, 0x98, 0x24, 0xa8];
const INDEXED_OUT: u32 = 0x24;

const K_SCALE255: u32 = 0x0045_dbb4;
const K_HALF: u32 = 0x0045_dbbc;

const CHANNEL_INIT: u32 = 0x001c_62f0;
const CHANNEL_FIND: u32 = 0x001c_b9d0;
const CHANNEL_INDEXED: u32 = 0x001c_c1a0;
const CHANNEL_BIND: u32 = 0x001c_6470;
const GRAPH_NEXT: u32 = 0x001d_ceb0;
const ANIMATION_GET: u32 = 0x001d_aea0;
const SAMPLE: u32 = 0x001c_7100;
const SAMPLE_OVERLAY: u32 = 0x001c_7200;

/// Every guest function the typed entries call.
pub const GUEST_CALLS: &[u32] = &[
    points::OBJECT_ROOT_VELOCITY.base,
    CHANNEL_INIT,
    CHANNEL_FIND,
    CHANNEL_INDEXED,
    CHANNEL_BIND,
    GRAPH_NEXT,
    points::VEHICLE_POSE_CALLBACK.base,
    ANIMATION_GET,
    SAMPLE,
    SAMPLE_OVERLAY,
];

/// The channels' host: the object's body read and written through the
/// entry's `Cx` (the same sync as [`VehicleCalls`]), each callee one
/// awaited guest call.
pub(super) struct PoseCalls {
    host: VehicleCalls,
    callback: u32,
}

impl PoseCalls {
    fn put16(&self, at: u32, v: u16) {
        fault("write", at, self.host.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }
    fn put8(&self, at: u32, v: u8) {
        fault("write", at, self.host.cx.write(|m| m.write(at, &[v])));
    }

    fn record(&self, slot: Slot) -> u32 {
        self.host.s(match slot {
            Slot::Main => MAIN,
            Slot::List => LIST,
        })
    }

    /// The list channel's record and the graph iterator, in the state
    /// `f0d30` starts them in.
    fn list_init(&self) {
        let s = |o: u32| self.host.s(o);
        for o in [0x48, 0x74, 0x78, 0x7c] {
            self.host.put(s(o), &[0]);
        }
        for o in [ITERATOR, ITERATOR_CHANNEL, LIST, 0x34] {
            self.host.put(s(o), &[NONE]);
        }
        self.host.put(s(0x44), &[self.host.u32_at(K_ONE)]);
        for o in [0x3e, 0x40, 0x42] {
            self.put16(s(o), 0);
        }
        for o in [ITERATOR_ANIMATION, 0x92, 0x94, 0x96, 0x30, 0x32, 0x3a] {
            self.put16(s(o), 0xffff);
        }
        for o in [0x3c, 0x3d] {
            self.put8(s(o), 0);
        }
        for o in [0x38, 0x39] {
            self.put8(s(o), 0xff);
        }
    }
}

impl PoseHost for PoseCalls {
    fn pose_constants(&self) -> Constants {
        Constants {
            scale255: self.host.f32_at(K_SCALE255),
            half: self.host.f32_at(K_HALF),
            one: self.host.f32_at(K_ONE),
        }
    }

    fn facts(&self, datum: Datum) -> Facts {
        let h = &self.host;
        let definition = h.definition_address(datum.raw());
        let model = h.definition_address(h.u32_at(definition + 0x38));
        let graph = h.definition_address(h.u32_at(model + 4));
        Facts {
            graph,
            forward: h.f32_at(definition + 0x1f4),
            reverse: h.f32_at(definition + 0x1f8),
            rate: h.f32_at(definition + 0x20c),
        }
    }

    async fn pose_velocity(&mut self, body: &mut ObjectRecord, object: u32) -> [f32; 3] {
        let call =
            GuestCall::new(points::OBJECT_ROOT_VELOCITY.base).eax(object).ecx(self.host.s(VELOCITY)).args([0]);
        self.host.on(body, "pose root velocity ba1d0", call).await;
        self.host.vector_at(self.host.s(VELOCITY))
    }

    async fn record_init(&mut self, body: &mut ObjectRecord) {
        let call = GuestCall::new(CHANNEL_INIT).ecx(self.host.s(MAIN));
        self.host.on(body, "pose record init 1c62f0", call).await;
    }

    async fn find(&mut self, body: &mut ObjectRecord, block: u32, which: usize) -> u32 {
        let call = GuestCall::new(CHANNEL_FIND)
            .eax(block)
            .edx(FIND_KIND)
            .ebx(self.host.s(FIND_OUT[which]))
            .edi(FIND_IDS[which])
            .args([FIND_KIND]);
        let r = self.host.on(body, "pose find 1cb9d0", call).await;
        self.host.u32_at(r.eax)
    }

    async fn indexed(&mut self, body: &mut ObjectRecord, block: u32, index: u32) -> u32 {
        let call = GuestCall::new(CHANNEL_INDEXED).eax(block).edx(index).esi(self.host.s(INDEXED_OUT));
        let r = self.host.on(body, "pose indexed find 1cc1a0", call).await;
        self.host.u32_at(r.eax)
    }

    async fn bind(&mut self, body: &mut ObjectRecord, slot: Slot, graph_datum: u32, animation: u32) -> bool {
        let call = GuestCall::new(CHANNEL_BIND)
            .eax(self.record(slot))
            .ecx(graph_datum)
            .edx(0)
            .args([animation, NONE, NONE, NONE, NONE]);
        self.host.on(body, "pose bind 1c6470", call).await.eax as u8 != 0
    }

    async fn weigh(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        graph: u32,
        slot: Slot,
        weight: u32,
        frame: u32,
    ) {
        let call = GuestCall::new(self.callback).args([
            object,
            graph,
            self.record(slot),
            weight,
            0,
            CALLBACK_SCALE,
            frame,
        ]);
        self.host.on(body, "pose callback f06e0", call).await;
    }

    async fn list_begin(&mut self, body: &mut ObjectRecord, animation: u32) -> bool {
        self.list_init();
        let call = GuestCall::new(GRAPH_NEXT)
            .eax(self.host.s(ITERATOR))
            .edx(self.host.definition_address(animation));
        self.host.on(body, "pose list begin 1dceb0", call).await.eax as u8 != 0
    }

    async fn list_next(&mut self, body: &mut ObjectRecord, animation: u32) -> bool {
        let call = GuestCall::new(GRAPH_NEXT)
            .eax(self.host.s(ITERATOR))
            .edx(self.host.definition_address(animation));
        self.host.on(body, "pose list next 1dceb0", call).await.eax as u8 != 0
    }

    fn list_animation(&self) -> u32 {
        self.host.u32_at(self.host.s(ITERATOR_ANIMATION))
    }

    fn list_channel(&self) -> u32 {
        self.host.u32_at(self.host.s(ITERATOR_CHANNEL))
    }
}

/// The callback's host: it touches no body, only the guest's tags and the
/// two samples.
pub(super) struct SampleCalls(VehicleCalls);

impl SampleHost for SampleCalls {
    fn named(&self, record: u32) -> bool {
        self.0.u16_at(record.wrapping_add(6)) != 0xffff
    }

    async fn animation(&mut self, record: u32) -> u32 {
        let definition = self.0.definition_address(self.0.u32_at(record));
        let entry = self.0.u32_at(record.wrapping_add(4));
        self.0.off("pose animation 1daea0", GuestCall::new(ANIMATION_GET).edx(definition).args([entry])).await.eax
    }

    fn kind(&self, animation: u32) -> u8 {
        self.0.u8_at(animation.wrapping_add(0x12))
    }

    fn frame(&self, frame: u32) -> [u32; 3] {
        [0, 4, 8].map(|o| self.0.u32_at(frame.wrapping_add(o)))
    }

    async fn sample(&mut self, record: u32, weight: u32, a: u32, scale: u32, words: [u32; 3]) {
        // `1c7100` takes the record in `esi` (retail `f06e0` loads it from
        // its third argument and keeps it there). Left unset, `esi` is
        // whatever the last guest code held, and `1c7100` resolves a clip
        // of garbage through `1daf30` into the preload `1dd9d0`.
        let call = GuestCall::new(SAMPLE)
            .esi(record)
            .eax(weight)
            .ebx(NONE)
            .ecx(scale)
            .edx(a)
            .args([weight, a, scale, words[2], words[0], words[1]]);
        self.0.off("pose sample 1c7100", call).await;
    }

    async fn overlay(&mut self, record: u32, weight: u32, scale: u32, frame: u32, words: [u32; 3]) {
        let call = GuestCall::new(SAMPLE_OVERLAY)
            .eax(frame)
            .ebx(record)
            .ecx(scale)
            .edx(words[2])
            .args([weight, scale, words[0], words[1]]);
        self.0.off("pose overlay sample 1c7200", call).await;
    }
}

/// `f0760 (object, callback, frame: stack 0..2)`; `ret c`.
pub async fn channels_entry(cx: Cx) -> EntryResult {
    let (object, callback, frame) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    assert_eq!(
        callback,
        points::VEHICLE_POSE_CALLBACK.base,
        "vehicle pose: the channels' callback {callback:#x} is not f06e0, the one callee the typed entry declares"
    );
    let eax = cx.entry().eax;
    let (body_addr, mut body) = VehicleCalls::record(&cx, object);
    let scratch = Scratch::new(&cx, FRAME);
    let mut host = PoseCalls {
        host: VehicleCalls { cx, scratch, body_addr, synced: body.body.clone(), record: 0 },
        callback,
    };
    vehicle_pose::channels(&mut host, &mut body, object, frame).await;
    host.host.flush(&body);
    Ok(Ret::new(eax, 12))
}

/// `f06e0 (object, graph, record, weight, a, scale, frame: stack 0..6)`;
/// `ret 1c`.
pub async fn callback_entry(cx: Cx) -> EntryResult {
    let (record, weight, a, scale, frame) = (cx.arg(2)?, cx.arg(3)?, cx.arg(4)?, cx.arg(5)?, cx.arg(6)?);
    let eax = cx.entry().eax;
    let scratch = Scratch::new(&cx, 16);
    let mut host = SampleCalls(VehicleCalls { cx, scratch, body_addr: 0, synced: Vec::new(), record: 0 });
    vehicle_pose::sample(&mut host, record, weight, a, scale, frame).await;
    Ok(Ret::new(eax, 0x1c))
}
