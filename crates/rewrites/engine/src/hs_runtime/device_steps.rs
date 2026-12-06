//! The device group walk's guest calls (`device_set_position`,
//! `device_set_power`, `device_group_set`; docs/rewrites/sim-objects/devices.md,
//! "Slices", slice 2): the per-device trigger `0x107980`, which starts an
//! effect (`0x176780`) or a sound (`0x189060`) on the device.
//!
//! A builtin body runs inside one `Cx::write` segment and cannot make a guest
//! call. The group walk (`host::leaves`) is a list of [`DeviceStep`]s in
//! retail's order; the leaf runs it up to the first trigger of an effect or a
//! sound and records the rest as a [`Pending`] with [`request`];
//! [`super::builtins::run`] hands it back as
//! [`super::builtins::Outcome::Device`], and the driver ([`super::finish`])
//! runs [`run`] and resumes the pass with the builtin's answer.
//!
//! The trigger is `sim_bridge::sim_device`'s (`DeviceCalls::trigger_eax`, the
//! device update's) over this segment's [`Cx`]: the same two callouts with the
//! same registers, the marker's three words in a frame below the entry.
use super::host::{DeviceStep, apply_device_step, device_trigger_kind};
use guest_layout::entry::{Cx, GuestCall};
use sim_objects::device::TriggerKind;
use std::sync::Mutex;

/// The rest of a device group walk, and what the builtin answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub steps: Vec<DeviceStep>,
    pub answer: u32,
}

/// What the leaf asked for, taken by [`take`] right after the body.
static REQUEST: Mutex<Option<Pending>> = Mutex::new(None);

/// The leaf asks the driver to run `pending`; the body stops after it.
pub fn request(pending: Pending) {
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(pending);
}

/// The walk the body just asked for.
pub fn take() -> Option<Pending> {
    REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// `176780` and `189060`, the effect and the sound `107980` starts.
pub const EFFECT_AT: u32 = 0x0017_6780;
pub const SOUND_ON_OBJECT: u32 = 0x0018_9060;
/// `189060`'s two register arguments (words in the data segment).
const SOUND_ARG_A: u32 = 0x0046_87a8;
const SOUND_ARG_B: u32 = 0x0046_8788;
const NONE: u32 = u32::MAX;
/// The object array pointer, its data at `+0x44`, 12 bytes a slot, the body
/// pointer at `+8`.
const OBJECTS: u32 = 0x004e_0300;

fn read(cx: &Cx, at: u32) -> u32 {
    cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("hs device walk: read {at:#x}: {e:?}"))
}

/// `0x00107980(eax = field, edx = device)` for a field naming an effect or a
/// sound; `low` is the lowest stack the run has handed out, lowered by the
/// frame the effect's marker words need.
async fn trigger(cx: &Cx, low: &mut u32, device: u32, field: u32, kind: TriggerKind) {
    let data = read(cx, read(cx, OBJECTS).wrapping_add(0x44));
    let body = read(cx, data.wrapping_add((device & 0xffff).wrapping_mul(12)).wrapping_add(8));
    match kind {
        TriggerKind::Effect => {
            // The marker `176780` reads through `ebx`: the words at `+c4`,
            // `+c8` and the half at `+c2`, in three consecutive locals.
            *low = low.wrapping_sub(16) & !15;
            let frame = *low;
            let c2 = cx.read(|m| m.u16(body.wrapping_add(0xc2))).unwrap_or_else(|e| panic!("hs device walk: read +c2: {e:?}"));
            let words = [read(cx, body.wrapping_add(0xc4)), read(cx, body.wrapping_add(0xc8)), u32::from(c2)];
            cx.write(|m| {
                for (i, w) in words.into_iter().enumerate() {
                    m.set_u32(frame.wrapping_add(4 * i as u32), w)?;
                }
                Ok::<_, guest_layout::memory::MemFault>(())
            })
            .unwrap_or_else(|e| panic!("hs device walk: the marker frame: {e:?}"));
            let reserve = cx.entry().esp.wrapping_sub(*low);
            let g = GuestCall::new(EFFECT_AT)
                .edx(device)
                .ebx(frame)
                .xmm0(u128::from(read(cx, body.wrapping_add(0x140))))
                .args([field, read(cx, body.wrapping_add(0x134)), 0, 0])
                .reserve(reserve);
            if let Err(e) = cx.call_as("device trigger effect 176780", g).await {
                panic!("hs device walk: effect 176780: the guest call failed: {e}");
            }
        }
        TriggerKind::Sound => {
            let reserve = cx.entry().esp.wrapping_sub(*low);
            let g = GuestCall::new(SOUND_ON_OBJECT)
                .eax(read(cx, SOUND_ARG_A))
                .ecx(read(cx, SOUND_ARG_B))
                .ebx(field)
                .edx(device)
                .args([device, NONE, 1.0f32.to_bits()])
                .reserve(reserve);
            if let Err(e) = cx.call_as("device trigger sound 189060", g).await {
                panic!("hs device walk: sound 189060: the guest call failed: {e}");
            }
        }
        TriggerKind::Nothing => {}
    }
}

/// Run `pending`'s steps in order, with `reserve` bytes of the driver's own
/// stack kept below the entry; the builtin's answer.
pub async fn run(cx: &Cx, reserve: u32, pending: Pending) -> u32 {
    let entry = cx.entry().esp.wrapping_sub(reserve);
    let mut low = entry;
    for step in pending.steps {
        match step {
            DeviceStep::Trigger { device, field } => {
                let kind = cx
                    .read(|m| device_trigger_kind(m, field))
                    .unwrap_or_else(|e| panic!("hs device walk: the trigger's tag {field:#x}: {e:?}"));
                if let Some(kind) = kind {
                    trigger(cx, &mut low, device, field, kind).await;
                }
            }
            step => cx
                .write(|m| apply_device_step(m, step))
                .unwrap_or_else(|e| panic!("hs device walk: {step:?}: {e:?}")),
        }
    }
    pending.answer
}
