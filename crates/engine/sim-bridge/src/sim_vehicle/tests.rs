//! The typed entries over fake callees: the registers and stack each
//! callout is given, the body the callee changes read back, and the
//! answers. The lifted original is the differential's reference
//! (`engine/tests/sim_vehicle_differential.rs`).

use super::*;
use guest_layout::entry::{Regs, testing};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;

const STACK: u32 = 0x0070_4000;
const ARRAY: u32 = 0x0071_0000;
const DATA_AT: u32 = 0x0071_0100;
const BODY: u32 = 0x0072_0000;
const TAGS: u32 = 0x0073_0000;
const DEF: u32 = 0x0074_0000;
const OBJECT: u32 = 0x8001_0001;
const BODY_SIZE: u16 = 0x500;

/// One vehicle in slot 1 whose definition is tag `12`, type `kind`.
fn image(kind: u16, damage: u16) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(points::OBJECTS.base, 4)
        .map(points::TAG_ENTRIES.base, 4)
        .map(STACK - 0x3000, 0x4000)
        .map(ARRAY, 0x1000)
        .map(BODY, 0x1000)
        .map(TAGS, 0x1000)
        .map(DEF, 0x1000);
    for (at, len) in [(K_ONE, 0x40), (K_POW_BASE, 8), (IDLE_NAME, 4), (PAIR, 4)] {
        g.map(at & !3, len);
    }
    // The game time, a block in its page: the update notes the tick it moved the vehicle at
    // (`movers::mover`).
    g.map(points::GAME_TIME.base & !0xfff, 0x1000);
    g.set_u32(STACK + 4, OBJECT).unwrap();
    g.set_u32(points::OBJECTS.base, ARRAY).unwrap();
    g.set_u32(points::GAME_TIME.base, (points::GAME_TIME.base & !0xfff) + 0x100).unwrap();
    g.set_u32(ARRAY + DATA, DATA_AT).unwrap();
    let header = DATA_AT + 12;
    g.set_u8(header + 2, 0x10).unwrap();
    g.set_u8(header + 3, 1).unwrap();
    g.set_u16(header + 6, BODY_SIZE).unwrap();
    g.set_u32(header + 8, BODY).unwrap();
    g.set_u32(BODY, 0xe000_0012).unwrap();
    g.set_u16(BODY + 0x10a, damage).unwrap();
    g.set_u32(points::TAG_ENTRIES.base, TAGS).unwrap();
    g.set_u32(TAGS + (0x12 << 4) + 8, DEF).unwrap();
    g.set_u16(DEF + 0x1f0, kind).unwrap();
    g.set_u16(DEF + 0x218, 1).unwrap();
    // Every link in the body is none.
    for at in [0xc, 0x10, 0x14] {
        g.set_u32(BODY + at, u32::MAX).unwrap();
    }
    g.set_u32(BODY + 0xb4, u32::MAX).unwrap();
    g.set_u16(BODY + 0x12a, 0x440).unwrap();
    g.set_u32(IDLE_NAME, 7).unwrap();
    g.set_u32(PAIR, 9).unwrap();
    g.set_u32(K_ONE, 1.0f32.to_bits()).unwrap();
    g
}

#[test]
fn changes_cross_block_edges_without_splitting_or_widening_a_store() {
    let synced = [0; 99];
    for start in 0..=synced.len() {
        for end in start..=synced.len() {
            let mut body = synced;
            body[start..end].fill(1);
            let mut runs = Vec::new();
            changed_runs(&body, &synced, |at, bytes| runs.push(at..at + bytes.len()));
            assert_eq!(runs, (start < end).then_some(start..end).into_iter().collect::<Vec<_>>());
        }
    }
}

#[test]
fn record_and_flush_leave_intervening_guest_writes_alone() {
    let cx = Cx::new(std::sync::Mutex::new(image(1, 5)), Regs::default());
    let (addr, mut body) = VehicleCalls::record(&cx, OBJECT);
    assert_eq!((addr, body.flags, body.kind, body.body_size), (BODY, 0x10, 1, BODY_SIZE));
    let mut host = VehicleCalls::new(cx.clone(), addr, &body);
    cx.write(|m| m.set_u8(BODY + 32, 9).unwrap());
    host.flush(&body);
    body.body[31] = 1;
    body.body[33] = 2;
    host.flush(&body);
    host.reload(&mut body);
    assert_eq!(&body.body[31..34], &[1, 9, 2]);
    assert_eq!(host.synced, body.body);
}

/// The vehicle's parent (slot 3) is a root with no model instance, so
/// `b9ef0` falls to `b9dd0`.
fn parent_root(g: &mut FakeGuest) {
    const ROOT_BODY: u32 = 0x0076_0000;
    g.map(ROOT_BODY, 0x1000);
    g.set_u32(DATA_AT + 3 * 12 + 8, ROOT_BODY).unwrap();
    g.set_u32(ROOT_BODY + 0x14, u32::MAX).unwrap();
    g.set_u32(ROOT_BODY + 0xb4, u32::MAX).unwrap();
}

#[test]
fn the_gate_answers_for_the_type_and_keeps_the_tag_offset_in_eax() {
    for (damage, kind, yes) in [(4, 5, true), (4, 4, true), (0, 5, false), (4, 2, false)] {
        let g = image(kind, damage);
        let f = |cx: Cx| -> EntryFuture { Box::pin(gate_entry(cx)) };
        let run = testing::run(&f, g, Regs { esp: STACK, eax: OBJECT, ..Default::default() }, |c, _| {
            panic!("the gate calls nothing: {:#x}", c.target)
        });
        assert_eq!(run.result, Ok(Ret::new(0x100 | u32::from(yes), 0)), "damage {damage:#x} type {kind}");
    }
}

#[test]
fn the_contact_reset_marks_sixteen_records_and_leaves_eax() {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x100, 0x200).map(0x0080_0000, 0x2000);
    let f = |cx: Cx| -> EntryFuture { Box::pin(reset_entry(cx)) };
    let run = testing::run(&f, g, Regs { esp: STACK, eax: 0x0080_0000, ..Default::default() }, |_, _| Regs::default());
    assert_eq!(run.result, Ok(Ret::new(0x0080_0000, 0)));
    for i in 0..16 {
        assert_eq!(run.guest.u16(0x0080_0000 + 0xbc0 + 0xd8 * i).unwrap(), 0xffff);
    }
}

/// A vehicle with a parent: no physics, `b9b90`, the wake query, the two
/// unit calls and `b9ef0`, each given the registers the table gives it.
#[test]
fn a_parented_vehicle_makes_the_callouts_with_their_registers() {
    let mut g = image(2, 0);
    g.set_u8(BODY + 0xc0, 0x40).unwrap();
    g.set_u32(BODY + 0x14, 0x8002_0003).unwrap();
    g.set_u8(BODY + 0xc1, 1).unwrap();
    parent_root(&mut g);
    let f = |cx: Cx| -> EntryFuture { Box::pin(update_entry(cx)) };
    let mut seen = Vec::new();
    let run = testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, m| {
        seen.push(c.target);
        match c.target {
            REATTACH => {
                assert_eq!((c.edx, c.args.clone()), (Some(1), vec![OBJECT]));
                Regs::default()
            }
            POST_STATE => {
                assert_eq!(c.eax, Some(OBJECT));
                Regs { eax: 0, ..Default::default() }
            }
            t if t == points::UNIT_ACTIONS_UPDATE.base => {
                assert_eq!(c.args, vec![OBJECT]);
                Regs { eax: 1, ..Default::default() }
            }
            UNIT_ANIMATION => {
                assert_eq!(c.args[0], OBJECT);
                // `f0646` and `f064a` store the word after `push ebp`, so the
                // request is `[name, name, 0]` (781fd9355).
                assert_eq!(m.u32(c.args[1]).unwrap(), 9);
                assert_eq!(m.u32(c.args[1] + 4).unwrap(), 9);
                assert_eq!(m.u32(c.args[1] + 8).unwrap(), 0);
                Regs::default()
            }
            OBJECT_GET_ORIGIN => {
                assert_eq!((c.eax, c.esi), (Some(OBJECT), Some(BODY + 0x3d0)));
                // The four links were written before the call.
                for at in [0x3bc, 0x3c4, 0x3c8, 0x3cc] {
                    assert_eq!(m.u32(BODY + at).unwrap(), u32::MAX);
                }
                Regs { eax: 0x7700, ..Default::default() }
            }
            t => panic!("an unexpected callout {t:#x}"),
        }
    });
    assert_eq!(seen[0], REATTACH);
    assert_eq!(seen.last(), Some(&OBJECT_GET_ORIGIN));
    // `b9ef0` answers its out block, `+3d0` of the body.
    assert_eq!(run.result, Ok(Ret::new(0x0072_0301, 4)));
}

/// A callee's write to the body is read back, and the kernel's writes land
/// before the next call.
#[test]
fn the_body_is_flushed_before_a_callout_and_reloaded_after() {
    let mut g = image(2, 0);
    g.set_u8(BODY + 0xc0, 0x40).unwrap();
    g.set_u32(BODY + 0x14, 0x8002_0003).unwrap();
    // Unlatched: the update stamps the tick into body `+bc`.
    g.map(points::GAME_TIME.base, 4).map(0x0075_0000, 0x10);
    g.set_u32(points::GAME_TIME.base, 0x0075_0000).unwrap();
    g.set_u32(0x0075_0008, 77).unwrap();
    parent_root(&mut g);
    let f = |cx: Cx| -> EntryFuture { Box::pin(update_entry(cx)) };
    let run = testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, m| match c.target {
        REATTACH => {
            assert_eq!(m.u32(BODY + 0xbc).unwrap(), 77, "the stamp is written before the first call");
            Regs::default()
        }
        POST_STATE => Regs::default(),
        UNIT_ANIMATION | OBJECT_GET_ORIGIN => Regs::default(),
        t if t == points::UNIT_ACTIONS_UPDATE.base => Regs::default(),
        t => panic!("an unexpected callout {t:#x}"),
    });
    assert!(run.result.is_ok());
    assert_eq!(run.guest.u32(BODY + 0xbc).unwrap(), 77);
}

/// The pose channels of a vehicle whose model has no graph: the root
/// velocity is the only call, with the registers the table gives it.
#[test]
fn the_pose_channels_of_a_graphless_vehicle_ask_only_the_velocity() {
    let mut g = image(2, 0);
    g.set_u32(DEF + 0x38, 0x13).unwrap();
    g.set_u32(TAGS + (0x13 << 4) + 8, DEF + 0x400).unwrap();
    g.set_u32(DEF + 0x404, 0x14).unwrap();
    g.set_u32(TAGS + (0x14 << 4) + 8, 0).unwrap();
    for (i, v) in [OBJECT, points::VEHICLE_POSE_CALLBACK.base, 0x7000].into_iter().enumerate() {
        g.set_u32(STACK + 4 + 4 * i as u32, v).unwrap();
    }
    let f = |cx: Cx| -> EntryFuture { Box::pin(pose::channels_entry(cx)) };
    let mut seen = Vec::new();
    let run = testing::run(&f, g, Regs { esp: STACK, eax: 5, ..Default::default() }, |c, _| {
        seen.push(c.target);
        assert_eq!((c.eax, c.args.clone()), (Some(OBJECT), vec![0]));
        assert!(c.ecx.is_some());
        Regs::default()
    });
    assert_eq!(seen, [ROOT_VELOCITY]);
    assert_eq!(run.result, Ok(Ret::new(5, 12)));
}

#[test]
fn the_pose_bind_pairs_the_clip_key_with_the_manager_graph() {
    const MANAGER_GRAPH: u32 = 0xe101_0015;
    const CLIP: u32 = 0x0002_ffff;
    const CALLBACK: u32 = points::VEHICLE_POSE_CALLBACK.base;
    const FRAME: u32 = 0x7000;
    let mut g = image(2, 0);
    g.put_u32(DEF + 0x38, 0x13)
        .put_u32(TAGS + (0x13 << 4) + 8, DEF + 0x400)
        .put_u32(DEF + 0x404, 0x14)
        .put_u32(TAGS + (0x14 << 4) + 8, DEF + 0x600)
        .put_u32(TAGS + (0x15 << 4) + 8, DEF + 0x800)
        .put_u32(BODY + 0x440 + 0x68, MANAGER_GRAPH)
        .put_u32(BODY + 0x400, MANAGER_GRAPH)
        .put_u32(BODY + 0x404, CLIP);
    for index in 1..9 {
        g.set_u32(BODY + 0x404 + 4 * index, u32::MAX).unwrap();
    }
    for (i, value) in [OBJECT, CALLBACK, FRAME].into_iter().enumerate() {
        g.set_u32(STACK + 4 + 4 * i as u32, value).unwrap();
    }

    let f = |cx: Cx| -> EntryFuture { Box::pin(pose::channels_entry(cx)) };
    let mut seen = Vec::new();
    let run = testing::run(&f, g, Regs { esp: STACK, ecx: 0x8001_000a, ..Default::default() }, |c, m| {
        seen.push(c.target);
        match c.target {
            ROOT_VELOCITY | 0x001c_62f0 | 0x001d_ceb0 => Regs::default(),
            0x001c_6470 => {
                assert_eq!(c.ecx, Some(MANAGER_GRAPH));
                assert_eq!(c.args, [CLIP, u32::MAX, u32::MAX, u32::MAX, u32::MAX]);
                let record = c.eax.unwrap();
                m.set_u32(record, c.ecx.unwrap()).unwrap();
                m.set_u32(record + 4, c.args[0]).unwrap();
                Regs { eax: 1, ..Default::default() }
            }
            CALLBACK => {
                assert_eq!(c.args[1], DEF + 0x600);
                let record = c.args[2];
                assert_eq!(m.u32(record).unwrap(), MANAGER_GRAPH);
                assert_eq!(m.u32(record + 4).unwrap(), CLIP);
                Regs::default()
            }
            t => panic!("an unexpected callout {t:#x}"),
        }
    });
    assert_eq!(run.result, Ok(Ret::new(0, 12)));
    assert_eq!(seen, [ROOT_VELOCITY, 0x001c_62f0, 0x001c_6470, CALLBACK, 0x001d_ceb0]);
}

/// The callback resolves its record's animation (`1daea0` with the
/// definition in `edx`) and samples it with `1c7100`, each register the
/// retail code leaves for it set.
#[test]
fn the_pose_callback_looks_up_its_animation_and_samples_it() {
    let (record, frame, animation) = (0x0076_0000, 0x0076_0100, 0x0076_0400);
    let mut g = FakeGuest::new();
    g.map(STACK - 0x100, 0x200).map(points::TAG_ENTRIES.base, 4).map(TAGS, 0x1000).map(record, 0x1000);
    g.set_u32(points::TAG_ENTRIES.base, TAGS).unwrap();
    g.set_u32(TAGS + (3 << 4) + 8, 0x0076_0800).unwrap();
    g.set_u32(record, 3).unwrap();
    g.set_u32(record + 4, 0x55).unwrap();
    g.set_u16(record + 6, 1).unwrap();
    for (i, v) in [0xf0, 0xf1, 0xf2].into_iter().enumerate() {
        g.set_u32(frame + 4 * i as u32, v).unwrap();
    }
    for (i, v) in [OBJECT, 0x6200, record, 0x33, 0x44, 0x3f80_0000, frame].into_iter().enumerate() {
        g.set_u32(STACK + 4 + 4 * i as u32, v).unwrap();
    }
    let f = |cx: Cx| -> EntryFuture { Box::pin(pose::callback_entry(cx)) };
    let run = testing::run(&f, g, Regs { esp: STACK, eax: 7, ..Default::default() }, |c, _| match c.target {
        0x001d_aea0 => {
            assert_eq!((c.edx, c.args.clone()), (Some(0x0076_0800), vec![0x1_0055]));
            Regs { eax: animation, ..Default::default() }
        }
        0x001c_7100 => {
            assert_eq!((c.eax, c.ebx, c.ecx, c.edx), (Some(0x33), Some(u32::MAX), Some(0x3f80_0000), Some(0x44)));
            // The record is `1c7100`'s channel: it reads `[esi]`, `[esi+4]`
            // and `[esi+6]`, so `esi` must name it.
            assert_eq!(c.esi, Some(record));
            assert_eq!(c.args, vec![0x33, 0x44, 0x3f80_0000, 0xf2, 0xf0, 0xf1]);
            Regs::default()
        }
        t => panic!("an unexpected callout {t:#x}"),
    });
    assert_eq!(run.result, Ok(Ret::new(7, 0x1c)));
}

#[test]
fn a_stepped_vehicles_contacts_end_when_not_asked_for_or_stale() {
    // Object numbers no other test uses.
    let (a, b) = (0xe7a1_0f31, 0xe7a1_0f33);
    let held = |tick| Contact { kind: ROLLING, material: 4, ticks: 3, ..Contact::pending(tick) };
    contacts::put((a, 0), held(100));
    contacts::put((a, 1), held(99));
    contacts::put((b, 0), held(99));
    let ended = contacts::ended(a, 100);
    assert_eq!(ended, [held(99)], "a's point 1 was not asked for at 100; b's waits for its own step");
    assert_eq!(contacts::take((a, 0)), Some(held(100)), "a's point 0 holds");
    assert!(contacts::ended(a, 101).is_empty(), "nothing of a's left");
    assert_eq!(contacts::ended(a, 99 + contacts::STALE + 1), [held(99)], "b has not stepped for longer than the stale ticks");
    assert_eq!(contacts::take((b, 0)), None);
}

#[test]
fn a_point_with_no_friction_point_plays_the_vehicle_material_effects() {
    let foot = 0xe1f0_0123;
    // A wheel within the definition's friction points is Halo 2's.
    assert_eq!(point_contact(Some(1), 4, foot, false), PointContact::Friction(1));
    assert_eq!(point_contact(Some(3), 4, NONE, true), PointContact::Friction(3));
    // A converted Halo 1 vehicle's definition has none: its four wheels
    // (the live "wheel 0 has no friction point (the definition has 0)",
    // wheels 0 to 3) play its vehicle material effects as `0x37330`
    // plays every sliding point, the slide kind (Halo 1's 9), a metallic
    // point the metal kind (Halo 1's 10).
    for wheel in 0..4 {
        assert_eq!(point_contact(Some(wheel), 0, foot, false), PointContact::Foot { foot, kind: FOOT_SLIDE });
    }
    assert_eq!(point_contact(None, 0, foot, true), PointContact::Foot { foot, kind: FOOT_METAL }, "a metallic hull point");
    assert_eq!(point_contact(Some(4), 4, foot, false), PointContact::Foot { foot, kind: FOOT_SLIDE }, "a wheel past them");
    // A Halo 2 vehicle's vehicle material effects are null: a hull point,
    // or a wheel past its friction points, plays nothing.
    assert_eq!(point_contact(None, 4, NONE, false), PointContact::None);
    assert_eq!(point_contact(Some(0), 0, NONE, false), PointContact::None);
    assert_eq!((FOOT_SLIDE, FOOT_METAL), (11, 12), "h1_objects::rebuild::FOOT_KINDS puts Halo 1's 9 and 10 there");
}

#[test]
fn a_friction_point_rolls_moving_without_slip_and_skids_slipping() {
    // Still, or slipping no more than 0.05: neither (kind 1).
    assert_eq!(sort_point(0.0, 0.0), None);
    assert_eq!(sort_point(0.04, 0.0), None);
    assert_eq!(sort_point(0.0, 0.05), None);
    // Moving with no slip: rolling at the speed's share of 0.05 to 7.
    let (kind, level) = sort_point(3.525, 0.0).unwrap();
    assert_eq!(kind, ROLLING);
    assert!((level - 0.5).abs() < 1e-6, "{level}");
    assert_eq!(sort_point(20.0, 0.0), Some((ROLLING, 1.0)), "past 7 the level is full");
    // Moving more than 8 times the slip still rolls.
    assert_eq!(sort_point(9.0, 1.0).map(|k| k.0), Some(ROLLING));
    // Slipping past an eighth of the speed: skidding at the slip's share
    // of 0.05 to 4.
    let (kind, level) = sort_point(8.0, 2.025).unwrap();
    assert_eq!(kind, SKIDDING);
    assert!((level - 0.5).abs() < 1e-3, "{level}");
    assert_eq!(sort_point(0.0, 10.0).map(|k| k.0), Some(SKIDDING), "a still body whose point slips skids");
}

#[test]
fn a_material_pair_skids_when_as_many_skid_as_roll() {
    assert_eq!(sort_pair(&[]), None);
    assert_eq!(sort_pair(&[(ROLLING, 0.25), (ROLLING, 0.75), (SKIDDING, 0.875)]), Some((ROLLING, 0.5)));
    assert_eq!(sort_pair(&[(ROLLING, 0.25), (SKIDDING, 0.5), (SKIDDING, 1.0)]), Some((SKIDDING, 0.75)));
    assert_eq!(sort_pair(&[(ROLLING, 0.25), (SKIDDING, 0.625)]), Some((SKIDDING, 0.625)), "a tie skids");
    assert_ne!(pair_key(5, 48) & 0xffff_ff00, 0, "past every mass point's key");
    assert_ne!(pair_key(5, 48), pair_key(5, 69));
}

/// Exercise the same phase as the native tick with an imported object
/// table and the entry harness's guest callouts.
#[test]
fn the_water_phase_pushes_a_wet_vehicle_and_body_and_leaves_a_dry_vehicle_and_a_wading_biped() {
    use crate::object_writes::ObjectReads;
    use guest_layout::{DatumArray, object::Object};
    use sim_core::water::{Bodies, Sample, WaveSurfaces};
    use sim_objects::ObjectTable;
    use std::sync::{Arc, Mutex};

    struct Sheet(f32);

    impl WaveSurfaces for Sheet {
        fn sample(&self, _position: [f32; 3], tick: u32) -> Option<Sample> {
            assert_eq!(tick, 90);
            Some(Sample { height: self.0, normal: [0.0, 0.0, 1.0], ..Default::default() })
        }
    }

    fn set_vector(mem: &mut dyn GuestMemory, at: u32, xyz: [f32; 3]) {
        for (i, value) in xyz.into_iter().enumerate() {
            mem.set_u32(at + i as u32 * 4, value.to_bits()).unwrap();
        }
    }

    fn copy_vector(mem: &mut dyn GuestMemory, from: u32, to: u32) {
        let mut bytes = [0; 12];
        mem.read(from, &mut bytes).unwrap();
        mem.write(to, &bytes).unwrap();
    }

    const BITMAP: u32 = DATA_AT + 0x100;
    const VELOCITY: u32 = BODY + Object::VELOCITY.offset;
    const SPIN: u32 = BODY + Object::ANGULAR_VELOCITY.offset;

    // Object header types, and the damage flags' "body depleted".
    const BIPED: u8 = 0;
    const VEHICLE: u8 = 1;
    const DEAD: u16 = 1 << 2;
    const PUSHED: &[u32] = &[ROOT_VELOCITY, OBJECT_SET_VELOCITIES_INTERNAL, HAVOK_OBJECT_SET_VELOCITIES];

    for (kind, damage, surface, want_calls) in [
        (VEHICLE, 0, None, &[][..]),
        (VEHICLE, 0, Some(0.0), &[ROOT_VELOCITY][..]),
        (VEHICLE, 0, Some(10.0), PUSHED),
        (BIPED, 0, Some(10.0), &[][..]),
        (BIPED, DEAD, Some(10.0), PUSHED),
    ] {
        let mut guest = image(0, damage);
        guest.set_u8(DATA_AT + 12 + 3, kind).unwrap();
        let array = DatumArray::at(ARRAY);
        array.set(&mut guest, DatumArray::MAXIMUM_COUNT, 2).unwrap();
        array.set(&mut guest, DatumArray::ELEMENT_SIZE, 12).unwrap();
        array.set(&mut guest, DatumArray::HIGH_WATER, 2).unwrap();
        array.set(&mut guest, DatumArray::ACTIVE_COUNT, 1).unwrap();
        array.set(&mut guest, DatumArray::BITMAP, BITMAP).unwrap();
        guest
            .put_u16(ARRAY + 0x40, 0x8002)
            .put_u16(DATA_AT + 12, 0x8001)
            .put_u32(BITMAP, 2)
            .put_u32(BODY + ObjectCore::PHYSICS.offset, 1)
            .put_f32(DEF + 4, 0.5)
            .put_f32(K_WAKE, 1000.0);
        let clock = guest.u32(points::GAME_TIME.base).unwrap();
        guest.put_f32(clock + 4, 1.0 / 30.0).put_u32(clock + 8, 90);
        set_vector(&mut guest, BODY + ObjectCore::POSITION.offset, [3.0, 2.0, 5.0]);
        set_vector(&mut guest, BODY + ObjectCore::FORWARD.offset, [1.0, 0.0, 0.0]);
        set_vector(&mut guest, BODY + ObjectCore::UP.offset, [0.0, 0.0, 1.0]);

        let mut original = [0; BODY_SIZE as usize];
        guest.read(BODY, &mut original).unwrap();
        let objects = Arc::new(Mutex::new(ObjectTable::import(&guest).unwrap().unwrap()));
        let reads = Arc::new(Mutex::new(ObjectReads::new("water phase fixture")));
        let waves = Arc::new(Bodies::default());
        if let Some(height) = surface {
            waves.register(Arc::new(Sheet(height)));
        }

        let phase_objects = Arc::clone(&objects);
        let entry = move |cx: Cx| -> EntryFuture {
            let objects = Arc::clone(&phase_objects);
            let reads = Arc::clone(&reads);
            let waves = Arc::clone(&waves);
            Box::pin(async move {
                let moved = super::water::phase_in(&cx, &waves, &objects, &reads).await?;
                Ok(Ret::new(moved as u32, 0))
            })
        };
        let run = testing::run(&entry, guest, Regs { esp: STACK, ..Default::default() }, |call, mem| {
            assert_eq!(call.eax, Some(OBJECT));
            match call.target {
                ROOT_VELOCITY => {
                    copy_vector(mem, VELOCITY, call.ecx.unwrap());
                    copy_vector(mem, SPIN, call.args[0]);
                }
                OBJECT_SET_VELOCITIES_INTERNAL => {
                    assert_eq!(call.args, [0]);
                    copy_vector(mem, call.ecx.unwrap(), VELOCITY);
                    copy_vector(mem, call.edi.unwrap(), SPIN);
                }
                HAVOK_OBJECT_SET_VELOCITIES => {
                    assert_eq!(call.args[1], 1);
                    assert_eq!(mem.u32(call.ebx.unwrap() + 8).unwrap(), mem.u32(VELOCITY + 8).unwrap());
                    assert!(f32::from_bits(mem.u32(VELOCITY + 8).unwrap()) > 0.0);
                }
                pc => panic!("unexpected water-phase call {pc:#010x}"),
            }
            Regs::default()
        });

        let calls: Vec<_> = run.calls.iter().map(|call| call.target).collect();
        assert_eq!(calls, want_calls);
        let mut body = [0; BODY_SIZE as usize];
        run.guest.read(BODY, &mut body).unwrap();
        let wet = want_calls == PUSHED;
        assert_eq!(run.result, Ok(Ret::new(u32::from(wet), 0)));
        if wet {
            let velocity_z = f32::from_bits(run.guest.u32(VELOCITY + 8).unwrap());
            assert!(velocity_z > 0.0 && velocity_z.is_finite(), "{velocity_z}");
            let table = sim_objects::store::lock_objects(&objects);
            let record = table.get(sim_world::Handle::from_raw(OBJECT)).unwrap();
            assert_eq!(record.body.as_slice(), body.as_slice());
        } else {
            assert_eq!(body, original);
        }
    }
}
