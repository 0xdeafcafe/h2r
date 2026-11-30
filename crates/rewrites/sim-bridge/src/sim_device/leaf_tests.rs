//! The device update's leaves that are Rust in the host, each against the
//! lifted original on one memory (`crate::lifted_diff`): `107cc0`
//! ([`device::step_toward`] in `DeviceCalls::step_toward`) and `107980`
//! (`DeviceCalls::trigger_eax`). `11eed0` is the first-person filter's
//! port, `engine::filter_step`, differenced against the lifted function in
//! `engine`'s tests; here the whole update (`tests.rs`) runs it.
//! Needs the base XBE (`H2_XBE`); without it the cases pass untested.
//!
//! The harness starts the lifted side with every `xmm` register zero, so
//! the step's input value is 0.0 on both sides.

use super::tests::image_word;
use super::*;
use crate::lifted_diff::{Case, Stub, check};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TIME: u32 = 0x0060_3000;
const TAG_BASE: u32 = 0x0060_5000;
const OUT: u32 = 0x0060_6000;
const OBJECT: u32 = 0xe200_0001;
const BLOCK: u32 = BODY + at::POWER_TARGET;
const RECORD: u32 = BODY + at::POWER_ANIMATION;
const ANIMATION_BLOCK: u32 = 0x0060_7000;
const SIZE: usize = 0x200;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn pool() -> Vec<(u32, Vec<u8>)> {
    vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 3, vec![7]),
        (DATA_PTR + 12 + 8, le(BODY)),
        (BODY, vec![0x5a; SIZE]),
    ]
}

async fn step_entry(cx: Cx) -> EntryResult {
    let (record, block) = (cx.entry().eax, cx.entry().ecx);
    let (object, animation, out) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let body = cx.read(|m| -> Result<u32, MemFault> {
        let array = m.u32(points::OBJECTS.base)?;
        let data = m.u32(array.wrapping_add(DATA))?;
        m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
    })?;
    let mut host = DeviceCalls { cx: cx.clone(), object, body };
    let (arrived, value) = host.step_toward(object, (animation != 0).then_some(animation), record, block, 0.0).await;
    if out != 0 {
        host.put(out, &value.to_bits().to_le_bytes());
    }
    // `eax` is the out pointer over `bl`.
    Ok(Ret::new((out & !0xff) | u32::from(arrived), 12))
}

fn step_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(step_entry(cx))
}

#[test]
fn the_step_toward_matches_the_lifted_107cc0() {
    let nan = f32::NAN;
    // (name, the block, dt, whether the record names an animation, an
    // animation block, an out pointer)
    #[rustfmt::skip]
    let cases: [(&str, [f32; 7], f32, bool, bool, bool); 18] = [
        ("arrived already", [1.0, 0.5, 0.0, 1.0, 0.5, 0.25, 2.0], 0.5, true, true, true),
        ("near the target", [0.99999, 0.5, 0.0, 1.0, 0.5, 0.25, 2.0], 0.5, true, true, true),
        ("rate from the near threshold", [0.1, 0.3, 0.0, 1.0, 0.5, 0.2, 2.0], 0.0333, true, true, true),
        ("rate from the near threshold, passes the target", [0.25, 0.5, 0.0, 1.0, 0.5, 0.25, 2.0], 0.5, true, true, true),
        ("the near threshold is nearly met", [0.1, 0.3, 0.0, 1.0, 0.100_000_1, 0.2, 2.0], 0.0333, true, true, true),
        ("rate from the far threshold", [0.5, 0.3, 0.1, 1.0, 0.1, 0.2, 2.0], 0.0333, true, true, true),
        ("the far threshold is nearly met", [0.5, 0.3, 0.1, 1.0, 0.1, 0.2, 2.0], 0.0333, true, false, true),
        ("the acceleration", [0.5, 0.3, 0.45, 1.0, 0.0, 0.2, 2.0], 0.0333, true, true, false),
        ("falling", [0.8, -0.3, 0.9, 0.2, 0.0, 0.2, 2.0], 0.0333, true, true, true),
        ("falling past the target", [0.8, -5.0, 0.8, 0.2, 0.0, 0.2, 2.0], 1.0, true, true, true),
        ("clamped above", [1.5, 0.3, 1.0, 2.0, 0.0, 0.2, 2.0], 0.0333, true, true, true),
        ("clamped below", [-0.5, 0.3, -0.2, -1.0, 0.0, 0.2, -2.0], 0.0333, true, true, true),
        ("a zero tick", [0.5, 0.3, 0.45, 1.0, 0.0, 0.2, 2.0], 0.0, true, true, true),
        ("a nan value", [nan, 0.3, 0.45, 1.0, 0.0, 0.2, 2.0], 0.0333, true, true, true),
        ("a nan target", [0.5, 0.3, 0.45, nan, 0.0, 0.2, 2.0], 0.0333, true, true, true),
        ("a nan rate", [0.5, nan, 0.45, 1.0, 0.0, 0.2, 2.0], 0.0333, true, true, true),
        ("no animation", [0.25, 0.5, 0.0, 1.0, 0.5, 0.25, 2.0], 0.5, false, true, true),
        ("no animation, no out pointer", [0.25, 0.5, 0.0, 1.0, 0.5, 0.25, 2.0], 0.5, false, false, false),
    ];
    for (name, block, dt, named, animation, out) in cases {
        let mut writes = pool();
        writes.push((points::GAME_TIME.base, le(TIME)));
        writes.push((TIME + 4, le(dt.to_bits())));
        writes.push((BLOCK, block.iter().flat_map(|f| f.to_bits().to_le_bytes()).collect()));
        writes.push((RECORD, le(if named { 0x1234_0001 } else { u32::MAX })));
        writes.push((RECORD + 6, vec![2, 0]));
        writes.push((BODY + 0x12c, le(0x1000)));
        writes.push((device::STEP_NEAR, le(image_word(device::STEP_NEAR, 0x38d1_b717))));
        writes.push((device::STEP_TWO, le(image_word(device::STEP_TWO, 2.0f32.to_bits()))));
        writes.push((device::STEP_ONE, le(image_word(device::STEP_ONE, 1.0f32.to_bits()))));
        writes.push((OUT, le(0xdead_beef)));
        let stubs = [Stub::new(ANIMATION_PLAY, 4, 16, 0x4444_4444)];
        let case = Case {
            point: 0x0010_7cc0,
            writes: &writes,
            regs: Regs { eax: RECORD, ecx: BLOCK, edx: 0x2222, ..Default::default() },
            stack: &[OBJECT, if animation { ANIMATION_BLOCK } else { 0 }, if out { OUT } else { 0 }],
            stubs: &stubs,
            watch: &[(BLOCK, 0x1c), (BODY + 0x12c, 4), (OUT, 4)],
        };
        check(&format!("107cc0 {name}"), &case, &step_entry_fn);
    }
}

async fn trigger_entry(cx: Cx) -> EntryResult {
    let (trigger, object) = (cx.entry().eax, cx.entry().edx);
    let body = cx.read(|m| -> Result<u32, MemFault> {
        let array = m.u32(points::OBJECTS.base)?;
        let data = m.u32(array.wrapping_add(DATA))?;
        m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
    })?;
    let mut host = DeviceCalls { cx: cx.clone(), object, body };
    let eax = host.trigger_eax(object, trigger, 0).await;
    Ok(Ret::new(eax, 0))
}

fn trigger_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(trigger_entry(cx))
}

#[test]
fn the_trigger_matches_the_lifted_107980() {
    // (name, the trigger, the group of its tag)
    let cases: [(&str, u32, u32); 7] = [
        ("none", u32::MAX, 0),
        ("an effect", 0x11, device::GROUP_EFFECT),
        ("a sound", 0x22, device::GROUP_SOUND),
        ("another group", 0x33, 0x1234_5678),
        ("an effect, high bits set", 0xabcd_0044, device::GROUP_EFFECT),
        ("a sound, a negative index", 0x0000_fff0, device::GROUP_SOUND),
        ("a half-none trigger", 0xffff_ffff & !0x1_0000, device::GROUP_EFFECT),
    ];
    for (name, trigger, group) in cases {
        let mut writes = pool();
        writes.push((0x004e_3b44, le(TAG_BASE)));
        // The tag's slot: the low half of the trigger, signed, times 16.
        let at = TAG_BASE.wrapping_add((i32::from(trigger as u16 as i16) << 4) as u32);
        writes.push((at, le(group)));
        writes.push((BODY + 0xc0, vec![0x5a; 0x20]));
        writes.push((BODY + 0xc2, vec![0x34, 0x12]));
        writes.push((BODY + 0xc4, le(0x3f00_0001)));
        writes.push((BODY + 0xc8, le(0x3f00_0002)));
        writes.push((BODY + 0x134, le(0x0102_0304)));
        writes.push((BODY + 0x140, le(0x3e80_0000)));
        writes.push((0x0046_87a8, le(0x0071_0001)));
        writes.push((0x0046_8788, le(0x0071_0002)));
        let stubs = [Stub::new(EFFECT_AT, 4, 16, 0x7777_7777), Stub::new(SOUND_ON_OBJECT, 3, 12, 0x7878_7878)];
        let case = Case {
            point: 0x0010_7980,
            writes: &writes,
            regs: Regs { eax: trigger, ecx: 0x1111, edx: OBJECT, ebx: 0x3333, ..Default::default() },
            stack: &[],
            stubs: &stubs,
            watch: &[],
        };
        check(&format!("107980 {name}"), &case, &trigger_entry_fn);
    }
}

/// Retail `107980` keeps the trigger in `ebx` across its sound start:
/// `189060` reads the tag from `ebx` (`points::SOUND_START_ON_OBJECT`).
/// The differential above compares only the registers the typed call sets,
/// so it passes with `ebx` unset; this one needs no image.
#[test]
fn the_device_sound_start_gets_the_trigger_tag_in_ebx() {
    use crate::lifted_diff::STACK;
    use guest_layout::entry::testing;
    use guest_layout::testing::FakeGuest;

    const TRIGGER: u32 = 0xe123_0022;
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in pool() {
        g.put(at, &bytes);
    }
    g.put_u32(0x004e_3b44, TAG_BASE);
    g.put_u32(TAG_BASE.wrapping_add((i32::from(TRIGGER as u16 as i16) << 4) as u32), device::GROUP_SOUND);
    g.put_u32(0x0046_87a8, 0x0071_0001);
    g.put_u32(0x0046_8788, 0x0071_0002);
    let regs = Regs { eax: TRIGGER, edx: OBJECT, esp: STACK, ..Default::default() };
    let run = testing::run(&trigger_entry_fn, g, regs, |_, _| Regs { eax: 0x7878_7878, ..Default::default() });
    run.result.clone().expect("the trigger entry returns");
    let [call] = run.calls.as_slice() else { panic!("one callout, got {:?}", run.calls) };
    assert_eq!(call.target, SOUND_ON_OBJECT);
    assert_eq!(call.ebx, Some(TRIGGER), "the tag is passed in ebx");
    assert_eq!(call.edx, Some(OBJECT));
    assert_eq!(call.args, vec![OBJECT, u32::MAX, 1.0f32.to_bits()]);
}
