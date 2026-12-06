//! A standing launch at 0xe4770 followed by unconstrained 30 Hz Havok
//! steps. Each side keeps its own motion across the apex. Contacts and
//! player steering are outside this fixture.
use super::*;
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};
use sim_havok::motion_solve::{self, FreeClass, field};

const MOTION: u32 = 0x0063_0000;
const STEP: u32 = MOTION + 0x200;
const GRAVITY: u32 = MOTION + 0x210;

struct MotionMemory<'a>(&'a FakeGuest);

impl Words for MotionMemory<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

fn fixture(mem: &mut FlatMemory, initial_z: f32, slowdown: f32) {
    world(mem, &mut Rng(19));
    put(mem, UNIT_BODY, 0xe300_0000);
    let time = MOTION + 0x300;
    let globals = MOTION + 0x400;
    let controls = MOTION + 0x600;
    put(mem, guest_layout::points::GAME_TIME.base, time);
    put8(mem, time + 2, &30i16.to_le_bytes());
    put(mem, time + 4, (1f32 / 30.0).to_bits());
    put(mem, guest_layout::points::GLOBALS_TAG.base, globals);
    put(mem, globals + 0x134, controls);
    put(mem, controls + 0x7c, 0.8f32.to_bits());
    put(mem, UNIT_BODY + 0x13c, 0); // player
    put(mem, UNIT_BODY + 0x2e4, slowdown.to_bits());
    put(mem, UNIT_BODY + 0x12c, NONE);
    put(mem, UNIT_BODY + 0x84, 1f32.to_bits()); // object's up vector
    put(mem, DEFS + 0x1f8, 3.08f32.to_bits()); // masterchief_mp in shared.map
    put(mem, MOTION + field::ORIENTATION + 12, 1f32.to_bits());
    put(mem, MOTION + field::CENTER + 12, 1f32.to_bits());
    for (i, v) in [0.75, -0.25, initial_z].into_iter().enumerate() {
        put(mem, MOTION + field::LINEAR + 4 * i as u32, v.to_bits());
    }
    put(mem, STEP, (1f32 / 30.0).to_bits());
    put(mem, STEP + 4, 30f32.to_bits());
    // Standard gravity loaded when retail initialises physics at 0x1eb584.
    let gravity = f32::from_bits(mem.read_u32(0x0044_55d8).unwrap());
    put(mem, GRAVITY + 8, (-gravity).to_bits());
}

// The moving-support query, velocity access, effects and wakes are the
// service boundary. No stub computes the impulse, gravity or position. The
// fall impact `e4d90` is typed and runs as the lifted body on the other
// side; the body's state byte is not 1, so it calls nothing.
fn launch_services() -> Vec<Callee> {
    let service = |target, args, masks: &'static [(usize, u32)]| Callee {
        target,
        args,
        regs: &[],
        masks,
        reads: &[],
    };
    vec![
        service(0x109e00, 3, &[(1, 0)]),
        service(0xba1d0, 1, &[]),
        service(0xb7740, 1, &[]),
        service(0x1c4b00, 2, &[]),
        service(0xb9b90, 1, &[]),
        service(0xb7360, 0, &[]),
        service(0xbba20, 0, &[]),
    ]
}

fn launch_answer(support_z: f32, raw: &Raw, ram: &mut dyn Ram) -> u32 {
    for offset in [0, 4, 8] {
        let velocity = MOTION + field::LINEAR + offset;
        match raw.target {
            0x109e00 => ram.put(
                raw.args[1] + offset,
                if offset == 8 { support_z.to_bits() } else { 0 },
            ),
            0xba1d0 => ram.put(raw.regs[ECX] + offset, ram.get(velocity)),
            0xb7740 => ram.put(velocity, ram.get(raw.regs[ECX] + offset)),
            _ => {}
        }
    }
    u32::from(raw.target == 0x109e00 && support_z != 0.0)
}

#[test]
fn biped_launch_and_free_flight_match_lifted_through_the_apex() {
    let Some(base) = image_ram() else { return };
    let fpu = Fpu {
        mxcsr: 0x1f80,
        control: 0x027f,
    };
    let mut code = lifted::image::Image::get().unwrap().original();
    let services = launch_services();
    let entry = |cx: entry::Cx| -> EntryFuture { Box::pin(sim_bridge::sim_biped::jump(cx)) };

    // Launch while descending, preserve a faster ascent, and launch from a
    // rising support with a nonzero movement penalty.
    for (initial_z, support_z, slowdown) in [(-0.25, 0.0, 0.0), (3.5, 0.0, 0.0), (-0.25, 0.5, 0.5)]
    {
        let answer = |_: usize, raw: &Raw, ram: &mut dyn Ram| launch_answer(support_z, raw, ram);
        let mut retail = base.clone();
        fixture(&mut retail, initial_z, slowdown);
        let (calls, result, mut native) = ours(
            &entry,
            &[UNIT],
            Init::default(),
            &services,
            &answer,
            &retail,
        );
        let (reference_calls, reference_result) = lifted(
            0xe4770,
            &[UNIT],
            Init::default(),
            &services,
            &answer,
            &mut retail,
        );
        assert_eq!(calls, reference_calls);
        assert_eq!((result as u8, reference_result as u8), (1, 1));
        same_ram(&retail, &native, "takeoff");
        let vz = MOTION + field::LINEAR + 8;
        assert_ne!(
            native.u8(UNIT_BODY + 0x348).unwrap() & 1,
            0,
            "launch sets airborne"
        );
        if support_z == 0.0 {
            assert_eq!(native.f32(vz).unwrap(), initial_z.max(3.08));
        } else {
            assert!((2.3..2.4).contains(&native.f32(vz).unwrap()));
        }

        let class = FreeClass::Sphere;
        let (forces, pose) = class.slots();
        for tick in 1..=32 {
            let view = MotionMemory(&native);
            let mut journal = Journal::new(&view);
            motion_solve::forces(&mut journal, class, MOTION, STEP, GRAVITY, fpu).unwrap();
            motion_solve::pose(&mut journal, class, MOTION, STEP, fpu).unwrap();
            for (addr, value) in journal.finish() {
                native.put_u32(addr, value);
            }
            for (address, args) in [(forces, &[STEP, GRAVITY][..]), (pose, &[STEP][..])] {
                put(&mut retail, STACK, EXIT);
                for (i, arg) in args.iter().enumerate() {
                    put(&mut retail, STACK + 4 + 4 * i as u32, *arg);
                }
                let mut cpu = Cpu {
                    eip: address,
                    ..Default::default()
                };
                cpu.gpr[1] = MOTION;
                cpu.gpr[4] = STACK;
                cpu.mxcsr = fpu.mxcsr;
                cpu.x87.control = fpu.control;
                lifted::code::run_until(&mut code, &mut cpu, &mut retail, 10_000, |c| {
                    c.eip == EXIT
                })
                .unwrap();
            }
            for offset in [field::CENTER, field::TRANSLATION, field::LINEAR] {
                for lane in [0, 4, 8] {
                    let at = MOTION + offset + lane;
                    assert_eq!(
                        native.u32(at).unwrap(),
                        retail.read_u32(at).unwrap(),
                        "tick {tick}, motion+{:#x}",
                        offset + lane
                    );
                }
            }
            if tick == 1 {
                assert!(native.f32(MOTION + field::CENTER + 8).unwrap() > 0.0);
            }
        }
        assert!(
            native.f32(vz).unwrap() < 0.0,
            "the trace must pass the apex"
        );
    }
}
