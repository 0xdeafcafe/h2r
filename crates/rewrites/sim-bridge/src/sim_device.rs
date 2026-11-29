//! The device update `106790` as typed Rust over typed guest callouts
//! (docs/engine/object-update.md, "Typed guest callouts"), replacing the
//! register-level body that was `engine::sim_objects::device`.
//!
//! The kernel is `sim_objects::device::update`, `async` over
//! [`DeviceHost`]. [`DeviceCalls`] is the live host: it reads the body, the
//! definition and the device groups through the entry's [`Cx`] and makes
//! each callout one awaited guest call ([`crate::callouts`]).
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `107cc0` step toward | `eax` the animation record, `ecx` the target block, `xmm0` the value, stack: object, animation block or 0, out pointer or 0 | `al`, the value through the pointer |
//! | `107520` notify | stack: object | none |
//! | `107980` trigger | `edx` object, `eax` the trigger | none |
//! | `1c6620` animation set | `esi` the record, stack: the value | none |
//! | `1c6920` animation play | `esi` the record, stack: value, animation block, `0xbf600`, object | none |
//! | `b6760` animation valid | `eax` the record | `al` |
//! | `11eed0` limited step | `dl` clamp, `esi` the rate field, `edi` the value field, `xmm5`, stack: target, dt, limit, 0, `1.0` | `al` |
//! | `bd020` machine wake | stack: object | none |
//! | `115b10` machine wake path | `eax` object, stack: 1 | `eax` |
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_00106.c` (the
//! caller) and `shard_00107.c`, `shard_0011e.c`, `shard_001c6.c`.

use guest_layout::RecordImage;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_objects::ObjectCore;
use sim_objects::device::{
    self, CALLBACK, DeviceAnimation, DeviceBody, DeviceDefinition, DeviceHost, Limited, Step, at,
};

use crate::callouts::{Scratch, call};

/// The label of the entry.
pub const LABEL: &str = "device: typed";

/// The device group datum array (`0xc` per group, the value at `+4`).
pub const DEVICE_GROUPS: u32 = 0x004e_0328;
/// The definition's fields the update reads start here.
const DEFINITION_FROM: u32 = 0xbc;

const STEP_TOWARD: u32 = 0x0010_7cc0;
const NOTIFY: u32 = 0x0010_7520;
const TRIGGER: u32 = 0x0010_7980;
const ANIMATION_SET: u32 = 0x001c_6620;
const ANIMATION_PLAY: u32 = 0x001c_6920;
const ANIMATION_VALID: u32 = 0x000b_6760;
const LIMITED_STEP: u32 = 0x0011_eed0;
const MACHINE_WAKE: u32 = 0x000b_d020;
const MACHINE_WAKE_PATH: u32 = 0x0011_5b10;
/// The step's out pointer: one word, in a block under the entry's stack.
const SCRATCH: u32 = 16;

/// The live host: the object, and its body, read through the entry's `Cx`.
pub struct DeviceCalls {
    pub cx: Cx,
    pub object: u32,
    pub body: u32,
}

impl DeviceCalls {
    fn u32_at(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("device: read {addr:#x}: {e:?}"))
    }

    fn bytes_at(&self, addr: u32, len: usize) -> Vec<u8> {
        self.cx.read(|m| m.bytes(addr, len)).unwrap_or_else(|e| panic!("device: read {addr:#x}+{len:#x}: {e:?}"))
    }

    fn put(&self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("device: write {addr:#x}: {e:?}"));
    }

    /// The object table's data pointer.
    fn table(&self) -> u32 {
        self.cx
            .read(|m| -> Result<u32, MemFault> {
                let array = m.u32(points::OBJECTS.base)?;
                m.u32(array.wrapping_add(DATA))
            })
            .unwrap_or_else(|e| panic!("device: the object table: {e:?}"))
    }

    /// The object's header offset (`slot * 0xc`).
    fn header(&self) -> u32 {
        (self.object & 0xffff) * 12
    }

    fn scratch(&self) -> Scratch {
        Scratch::new(&self.cx, SCRATCH)
    }
}

impl DeviceHost for DeviceCalls {
    fn object(&self) -> u32 {
        self.object
    }

    fn body_address(&self) -> u32 {
        self.body
    }

    fn body(&self) -> DeviceBody {
        DeviceBody::from_retail(&self.bytes_at(self.body + at::DEVICE, DeviceBody::SIZE))
    }

    fn definition(&self) -> DeviceDefinition {
        let at = self
            .cx
            .read(|m| -> Result<u32, MemFault> {
                let datum = m.u32(self.body)?;
                let entries = m.u32(points::TAG_ENTRIES.base)?;
                m.u32(entries.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
            })
            .unwrap_or_else(|e| panic!("device: the definition: {e:?}"));
        DeviceDefinition::from_retail(&self.bytes_at(at + DEFINITION_FROM, DeviceDefinition::SIZE))
    }

    fn animation_record(&self, offset: u32) -> DeviceAnimation {
        DeviceAnimation::from_retail(&self.bytes_at(self.body + offset, DeviceAnimation::SIZE))
    }

    fn animation(&self) -> Option<u32> {
        let at = ObjectCore::ANIMATION_MANAGER.at(self.body);
        let manager = self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("device: read {at:#x}: {e:?}"));
        (manager != 0xffff).then(|| self.body.wrapping_add(manager as i16 as i32 as u32))
    }

    fn dt(&self) -> f32 {
        let time = self.u32_at(points::GAME_TIME.base);
        f32::from_bits(self.u32_at(time.wrapping_add(4)))
    }

    fn group_value(&self, group: u32) -> f32 {
        let array = self.u32_at(DEVICE_GROUPS);
        let data = self.u32_at(array.wrapping_add(DATA));
        f32::from_bits(self.u32_at(data.wrapping_add((group & 0xffff) * 12 + 4)))
    }

    fn kind(&self) -> u8 {
        let at = self.table().wrapping_add(self.header() + 3);
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("device: read {at:#x}: {e:?}"))
    }

    fn data(&self) -> u32 {
        self.table()
    }

    fn sleep(&self) -> (u32, u8) {
        let body = self.u32_at(self.table().wrapping_add(self.header() + 8));
        let at = ObjectCore::SLEEP_TIMER.at(body);
        (body, self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("device: read {at:#x}: {e:?}")))
    }

    fn set_flags(&mut self, flags: u32) {
        self.put(self.body + at::DEVICE, &flags.to_le_bytes());
    }

    fn set_power(&mut self, v: f32) {
        self.put(self.body + at::POWER, &v.to_bits().to_le_bytes());
    }

    fn set_power_rate(&mut self, v: f32) {
        self.put(self.body + at::POWER_RATE, &v.to_bits().to_le_bytes());
    }

    fn set_delay(&mut self, v: u16) {
        self.put(self.body + 0x148, &v.to_le_bytes());
    }

    async fn step_power(&mut self, object: u32, animation: Option<u32>, power: f32) -> Step {
        let scratch = self.scratch();
        let r = call(
            &self.cx,
            "device step toward 107cc0",
            scratch.below(
                GuestCall::new(STEP_TOWARD)
                    .eax(self.body + at::POWER_ANIMATION)
                    .ecx(self.body + at::POWER_TARGET)
                    .xmm0(u128::from(power.to_bits()))
                    .args([object, animation.unwrap_or(0), scratch.at(0)]),
            ),
        )
        .await;
        Step { moved: r.eax as u8 != 0, value: f32::from_bits(self.u32_at(scratch.at(0))) }
    }

    async fn step_position(&mut self, object: u32, animation: Option<u32>) -> bool {
        let r = call(
            &self.cx,
            "device step toward 107cc0",
            GuestCall::new(STEP_TOWARD)
                .eax(self.body + at::POSITION_ANIMATION)
                .ecx(self.body + at::POSITION_TARGET)
                .xmm0(0)
                .args([object, animation.unwrap_or(0), 0]),
        )
        .await;
        r.eax as u8 != 0
    }

    async fn notify(&mut self, object: u32) {
        call(&self.cx, "device notify 107520", GuestCall::new(NOTIFY).args([object])).await;
    }

    async fn trigger(&mut self, object: u32, trigger: u32) {
        call(&self.cx, "device trigger 107980", GuestCall::new(TRIGGER).edx(object).eax(trigger)).await;
    }

    async fn animation_set(&mut self, record: u32, value: f32) {
        call(
            &self.cx,
            "device animation set 1c6620",
            GuestCall::new(ANIMATION_SET).esi(record).args([value.to_bits()]),
        )
        .await;
    }

    async fn animation_play(&mut self, record: u32, value: f32, animation: u32, object: u32) {
        call(
            &self.cx,
            "device animation play 1c6920",
            GuestCall::new(ANIMATION_PLAY).esi(record).args([value.to_bits(), animation, CALLBACK, object]),
        )
        .await;
    }

    async fn animation_valid(&mut self, record: u32) -> bool {
        call(&self.cx, "device animation valid b6760", GuestCall::new(ANIMATION_VALID).eax(record)).await.eax as u8
            != 0
    }

    async fn limited_step(&mut self, c: Limited) -> bool {
        call(
            &self.cx,
            "device limited step 11eed0",
            GuestCall::new(LIMITED_STEP)
                .edx(u32::from(c.clamp))
                .esi(c.step)
                .edi(c.value)
                .xmm(5, u128::from(c.scale.to_bits()))
                .args([c.target.to_bits(), c.dt.to_bits(), c.limit.to_bits(), 0, 1.0f32.to_bits()]),
        )
        .await
        .eax as u8
            != 0
    }

    async fn wake_machine(&mut self, object: u32) {
        call(&self.cx, "device machine wake bd020", GuestCall::new(MACHINE_WAKE).args([object])).await;
    }

    async fn wake_path(&mut self, object: u32) -> u32 {
        call(&self.cx, "device machine wake path 115b10", GuestCall::new(MACHINE_WAKE_PATH).eax(object).args([1]))
            .await
            .eax
    }
}

/// `106790 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let body = cx.read(|m| -> Result<u32, MemFault> {
        let array = m.u32(points::OBJECTS.base)?;
        let data = m.u32(array.wrapping_add(DATA))?;
        m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
    })?;
    let mut host = DeviceCalls { cx: cx.clone(), object, body };
    let eax = device::update(&mut host).await;
    Ok(Ret::new(eax, 4))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::DEVICE_UPDATE];

/// The guest functions the entry calls out to, and the callback it hands
/// the animation play. Declared so the lift keeps them
/// (docs/lifter/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[
    STEP_TOWARD,
    NOTIFY,
    TRIGGER,
    ANIMATION_SET,
    ANIMATION_PLAY,
    CALLBACK,
    ANIMATION_VALID,
    LIMITED_STEP,
    MACHINE_WAKE,
    MACHINE_WAKE_PATH,
];

pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(GUEST_CALLS);
    b.raw().implement_async(&points::DEVICE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) }).replaces_guest();
}

#[cfg(test)]
mod tests;
