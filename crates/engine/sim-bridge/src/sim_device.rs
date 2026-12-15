//! The device update `106790` as typed Rust over typed guest callouts
//! (docs/engine/sim-objects/object-update.md, "Typed guest callouts"), replacing the
//! register-level body that was `engine::sim_objects::device`.
//!
//! The kernel is `sim_objects::device::update`, `async` over
//! [`DeviceHost`]. [`DeviceCalls`] is the live host: it reads the body, the
//! definition and the device groups through the entry's [`Cx`] and makes
//! each callout one awaited guest call ([`crate::callouts`]).
//!
//! `107cc0` (step toward, `sim_objects::device::step_toward`), `107980`
//! (trigger, `device::trigger_kind`) and `11eed0` (the limited step,
//! `engine::filter_step::step`) are Rust in the host; the guest callees
//! of the host's methods are:
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `176780` effect at the marker | `edx` object, `ebx` the marker, `xmm0` the position (`+140`), stack: trigger, the power (`+134`), 0, 0 | none |
//! | `189060` sound on the object | `eax`, `ecx` the globals `[4687a8]`, `[468788]`, `ebx` the trigger tag, `edx` object, stack: object, -1, `1.0` | none |
//! | `107520` notify | stack: object | none |
//! | `1c6620` animation set | `esi` the record, stack: the value | none |
//! | `1c6920` animation play | `esi` the record, stack: value, animation block, `0xbf600`, object | none |
//! | `b6760` animation valid | `eax` the record | `al` |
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
    self, CALLBACK, DeviceAnimation, DeviceBody, DeviceDefinition, DeviceHost, Limited, Step, StepConstants, at,
};

use crate::callouts::{Scratch, call};

/// The label of the entry.
pub const LABEL: &str = "device: typed";

/// The device group datum array (`0xc` per group, the value at `+4`).
pub const DEVICE_GROUPS: u32 = 0x004e_0328;
/// The definition's fields the update reads start here.
const DEFINITION_FROM: u32 = 0xbc;

const NOTIFY: u32 = 0x0010_7520;
/// The update's frame below its entry `ESP` where it calls `107980`: the
/// update's locals (`0x30`) and the return address the call pushes.
const UPDATE_DEPTH: u32 = 0x34;
/// `176780` and `189060`, the effect and the sound `107980` starts.
const EFFECT_AT: u32 = 0x0017_6780;
const SOUND_ON_OBJECT: u32 = 0x0018_9060;
/// The tag table's base, and `189060`'s two register arguments.
const TAG_TABLE: u32 = 0x004e_3b44;
const SOUND_ARG_A: u32 = 0x0046_87a8;
const SOUND_ARG_B: u32 = 0x0046_8788;
const NONE: u32 = u32::MAX;
/// `11eed0`'s `0.5` and `2.0`, and the game thread's x87 control word.
const FILTER_HALF: u32 = 0x0045_dbbc;
const FILTER_TWO: u32 = 0x0045_dc0c;
const FPU_CONTROL: u16 = 0x027f;
const ANIMATION_SET: u32 = 0x001c_6620;
const ANIMATION_PLAY: u32 = 0x001c_6920;
const ANIMATION_VALID: u32 = 0x000b_6760;
const MACHINE_WAKE: u32 = 0x000b_d020;
const MACHINE_WAKE_PATH: u32 = 0x0011_5b10;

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

    /// `107980`: nothing for none; else the tag's group decides. The `eax`
    /// it leaves: the trigger for none, the body's address for a group it
    /// ignores, the callee's answer otherwise. `depth` is how far below the
    /// entry's `ESP` the retail caller's stack was when it called `107980`
    /// (0 when it is the entry itself, [`UPDATE_DEPTH`] from the update): the
    /// marker's locals lie that far down.
    pub(crate) async fn trigger_eax(&mut self, object: u32, trigger: u32, depth: u32) -> u32 {
        if trigger == NONE {
            return trigger;
        }
        let tags = self.u32_at(TAG_TABLE);
        let group = self.u32_at(tags.wrapping_add((i32::from(trigger as u16 as i16) << 4) as u32));
        let body = self.u32_at(self.table().wrapping_add((object & 0xffff) * 12 + 8));
        match device::trigger_kind(group) {
            device::TriggerKind::Effect => {
                // The marker `176780` reads through `ebx`: the words at
                // `+c4`, `+c8` and the half at `+c2`, in the retail
                // frame's three locals (the entry's `esp - 12`).
                let frame = Scratch { base: self.cx.entry().esp.wrapping_sub(depth + 12), bytes: depth + 16 };
                let c4 = self.u32_at(body + 0xc4);
                let c8 = self.u32_at(body + 0xc8);
                let c2 = self
                    .cx
                    .read(|m| m.u16(body + 0xc2))
                    .unwrap_or_else(|e| panic!("device: read {:#x}: {e:?}", body + 0xc2));
                self.put(frame.base, &c4.to_le_bytes());
                self.put(frame.base + 4, &c8.to_le_bytes());
                self.put(frame.base + 8, &c2.to_le_bytes());
                let g = GuestCall::new(EFFECT_AT)
                    .edx(object)
                    .ebx(frame.base)
                    .xmm0(u128::from(self.u32_at(body + 0x140)))
                    .args([trigger, self.u32_at(body + 0x134), 0, 0]);
                call(&self.cx, "device trigger effect 176780", frame.below(g)).await.eax
            }
            device::TriggerKind::Sound => {
                let g = GuestCall::new(SOUND_ON_OBJECT)
                    .eax(self.u32_at(SOUND_ARG_A))
                    .ecx(self.u32_at(SOUND_ARG_B))
                    .ebx(trigger)
                    .edx(object)
                    .args([object, NONE, 1.0f32.to_bits()]);
                call(&self.cx, "device trigger sound 189060", g.reserve(depth)).await.eax
            }
            device::TriggerKind::Nothing => body,
        }
    }

    /// `107cc0` (`eax` the animation record, `ecx` the block, `xmm0` the
    /// input): the value moves toward its target, then the animation
    /// plays at it. `(bl, the value the out pointer gets)`; the input
    /// where the record names no animation.
    async fn step_toward(
        &mut self,
        object: u32,
        animation: Option<u32>,
        record: u32,
        block: u32,
        input: f32,
    ) -> (bool, f32) {
        let tag = self.u32_at(record);
        let index = self.cx.read(|m| m.u16(record + 6)).unwrap_or_else(|e| panic!("device: read {:#x}: {e:?}", record + 6));
        let named = tag != NONE && index != 0xffff;
        if !named {
            return (false, input);
        }
        let words = [0, 1, 2, 3, 4, 5, 6].map(|i| f32::from_bits(self.u32_at(block + 4 * i)));
        let c = StepConstants {
            near: f32::from_bits(self.u32_at(device::STEP_NEAR)),
            two: f32::from_bits(self.u32_at(device::STEP_TWO)),
            one: f32::from_bits(self.u32_at(device::STEP_ONE)),
        };
        let moved = device::step_toward(named, &words, self.dt(), &c).expect("a named animation");
        if let Some(rate) = moved.rate {
            self.put(block + 4, &rate.to_bits().to_le_bytes());
        }
        self.put(block, &moved.value.to_bits().to_le_bytes());
        self.animation_play(record, moved.value, animation.unwrap_or(0), object).await;
        let flags = self.u32_at(self.body + at::DEVICE);
        self.put(self.body + at::DEVICE, &(flags | 4).to_le_bytes());
        (moved.arrived, moved.value)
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

    fn set_position(&mut self, v: f32) {
        self.put(self.body + at::POSITION, &v.to_bits().to_le_bytes());
    }

    fn set_position_rate(&mut self, v: f32) {
        self.put(self.body + at::POSITION_RATE, &v.to_bits().to_le_bytes());
    }

    fn set_delay(&mut self, v: u16) {
        self.put(self.body + 0x148, &v.to_le_bytes());
    }

    async fn step_position(&mut self, object: u32, animation: Option<u32>, position: f32) -> Step {
        let (moved, value) = self
            .step_toward(object, animation, self.body + at::POSITION_ANIMATION, self.body + at::POSITION_TARGET, position)
            .await;
        Step { moved, value }
    }

    async fn step_power(&mut self, object: u32, animation: Option<u32>) -> bool {
        self.step_toward(object, animation, self.body + at::POWER_ANIMATION, self.body + at::POWER_TARGET, 0.0)
            .await
            .0
    }

    async fn notify(&mut self, object: u32) {
        call(&self.cx, "device notify 107520", GuestCall::new(NOTIFY).args([object])).await;
    }

    async fn trigger(&mut self, object: u32, trigger: u32) {
        self.trigger_eax(object, trigger, UPDATE_DEPTH).await;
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
        // `11eed0` on gathered state, the first-person filter's port
        // (`engine::filter_step`): `dl` the wrap flag, `xmm5` the speed
        // bound, the target, tick, acceleration bound, `lo` and `hi` on
        // the stack.
        use engine::filter_step::{In, step};
        let mut window = [0u32; 9];
        window[4..].copy_from_slice(&[c.target.to_bits(), c.dt.to_bits(), c.limit.to_bits(), 0, 1.0f32.to_bits()]);
        let mut xmm = [0u128; 8];
        xmm[5] = u128::from(c.scale.to_bits());
        let input = In {
            velocity: self.u32_at(c.step),
            position: self.u32_at(c.value),
            window,
            xmm,
            mxcsr: crate::callouts::MXCSR_DEFAULT,
            fpu: x87::abi::X87Abi { control: FPU_CONTROL, ..Default::default() },
            wrap: c.clamp,
            half: self.u32_at(FILTER_HALF),
            two: self.u32_at(FILTER_TWO),
        };
        let out = step(&input).unwrap_or_else(|d| panic!("device limited step 11eed0: {d}"));
        self.put(c.step, &out.velocity.to_le_bytes());
        self.put(c.value, &out.position.to_le_bytes());
        out.snapped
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
/// (docs/recompiler/emit/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[
    NOTIFY,
    EFFECT_AT,
    SOUND_ON_OBJECT,
    ANIMATION_SET,
    ANIMATION_PLAY,
    CALLBACK,
    ANIMATION_VALID,
    MACHINE_WAKE,
    MACHINE_WAKE_PATH,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::DEVICE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) }).replaces_guest();
}

#[cfg(test)]
mod leaf_tests;
#[cfg(test)]
mod tests;
