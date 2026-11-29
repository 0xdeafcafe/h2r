// A free motion under one ceiling triangle. The test starts with upward
// velocity and operates to the first head contact; no collision impulse is
// supplied. The request bit is the output of the input/rebuild stage.
use super::*;
use sim_havok::gjk;
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};
use sim_havok::motion_solve::{self as motion, field};

const PILL: u32 = 0x0064_0000;
const CEILING: u32 = PILL + 0x100;
const TRANSFORM: u32 = PILL + 0x200;
const CACHE: u32 = PILL + 0x300;
const OUT: u32 = PILL + 0x400;
const GJK: u32 = PILL + 0x500;
const MOTION: u32 = PILL + 0x1000;
const STEP: u32 = PILL + 0x1200;
const ACCELERATION: u32 = PILL + 0x1300;
const RADIUS: f32 = 0.175;
const CEILING_Z: f32 = 0.81;
const FPU: Fpu = Fpu {
    mxcsr: 0x1f80,
    control: 0x027f,
};
const STANDING: f32 = 0.725;
const CROUCHING: f32 = 0.5;

struct Memory<'a>(&'a FlatMemory);
impl Words for Memory<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

fn xyz(mem: &FlatMemory, at: u32) -> [u32; 3] {
    [0, 4, 8].map(|k| mem.read_u32(at + k).unwrap())
}

fn float(mem: &FlatMemory, at: u32) -> f32 {
    f32::from_bits(mem.read_u32(at).unwrap())
}

fn seed(mem: &mut FlatMemory) {
    world(mem, &mut Rng(5));
    put(mem, UNIT_BODY, 0xe300_0000);
    put(mem, UNIT_BODY + 0xb4, 3);
    put8(mem, UNIT_BODY + 0xc0, &[0x40, 0]);
    put(mem, UNIT_BODY + 0x12c, NONE);
    put8(mem, UNIT_BODY + 0x348, &[1]);
    put8(mem, UNIT_BODY + 0x399, &[12]); // beyond the airborne threshold
    put8(mem, UNIT_BODY + 0x3dc, &[1]);
    put(mem, points::PHYSICS_COMPONENTS.base, COMP_ARRAY);
    put(mem, COMP_ARRAY + DATA, COMP_DATA);
    put(mem, points::GAME_TIME.base, TIME);
    put8(mem, TIME + 2, &30u16.to_le_bytes());
    for (at, v) in [
        (TIME + 4, 1.0 / 30.0),
        (STEP, 1.0 / 30.0),
        (STEP + 4, 30.0),
        (DEFS + 0x250, 5.0),
        (DEFS + 0x268, STANDING),
        (DEFS + 0x26c, CROUCHING),
        (MOTION + field::ORIENTATION + 12, 1.0),
        (MOTION + field::CENTER + 12, 1.0),
        (MOTION + field::LINEAR + 8, 1.6),
        (ACCELERATION + 8, -4.5),
    ] {
        f32s(mem, at, v);
    }

    // Local vertices of the downward-facing ceiling; B's transform places
    // its face at the ceiling height relative to A's moving origin.
    put(mem, CEILING, 0x0045_60b8);
    put(mem, CEILING + 0x14, 3);
    for (i, [x, y]) in [[-1.0, -1.0], [0.0, 2.0], [2.0, -1.0]]
        .into_iter()
        .enumerate()
    {
        let at = CEILING + 0x20 + 16 * i as u32;
        f32s(mem, at, x);
        f32s(mem, at + 4, y);
        put(mem, at + 12, i as u32);
    }
    for off in [0, 0x14, 0x28] {
        f32s(mem, TRANSFORM + off, 1.0);
    }
    put(mem, PILL, 0x0045_5500);
    for off in [0xc, 0x18, 0x1c, 0x2c] {
        f32s(mem, PILL + off, RADIUS);
    }
}

fn until(code: &mut lifted::Original, mem: &mut FlatMemory, cpu: &mut Cpu, end: u32) {
    for _ in 0..100_000 {
        if cpu.eip == end {
            return;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("did not reach {end:#x} from {:#x}", cpu.eip);
}

fn pose_and_forces(mem: &mut FlatMemory, code: Option<&mut lifted::Original>) {
    let class = motion::FreeClass::Sphere;
    if let Some(code) = code {
        for (entry, args) in [
            (class.slots().0, &[STEP, ACCELERATION][..]),
            (class.slots().1, &[STEP][..]),
        ] {
            put(mem, STACK, EXIT);
            for (i, &arg) in args.iter().enumerate() {
                put(mem, STACK + 4 + 4 * i as u32, arg);
            }
            let mut cpu = Cpu {
                eip: entry,
                mxcsr: FPU.mxcsr,
                ..Default::default()
            };
            cpu.gpr[1] = MOTION;
            cpu.gpr[4] = STACK;
            cpu.x87.control = FPU.control;
            until(code, mem, &mut cpu, EXIT);
        }
    } else {
        let view = Memory(mem);
        let mut j = Journal::new(&view);
        motion::forces(&mut j, class, MOTION, STEP, ACCELERATION, FPU).unwrap();
        motion::pose(&mut j, class, MOTION, STEP, FPU).unwrap();
        for (at, v) in j.finish() {
            put(mem, at, v);
        }
    }
}

fn ceiling_gap(mem: &mut FlatMemory, height: f32, code: Option<&mut lifted::Original>) -> f32 {
    f32s(mem, PILL + 0x28, height - RADIUS);
    let z = float(mem, MOTION + field::TRANSLATION + 8);
    f32s(mem, TRANSFORM + 0x38, CEILING_Z - z);
    // Cache starts at the top endpoint and the ceiling triangle's three vertices.
    put(mem, CACHE, 0x10);
    put(mem, CACHE + 4, 0x0002_0001);
    put(mem, CACHE + 8, 0x0302_0301);
    put(mem, GJK + gjk::state::SETTLE, 1);
    let distance = if let Some(code) = code {
        let mut cpu = Cpu {
            eip: 0x3048a0,
            mxcsr: FPU.mxcsr,
            ..Default::default()
        };
        cpu.gpr[1] = GJK;
        cpu.gpr[4] = STACK;
        cpu.x87.control = FPU.control;
        for (i, arg) in [EXIT, PILL, CEILING, TRANSFORM, CACHE, OUT]
            .into_iter()
            .enumerate()
        {
            put(mem, STACK + 4 * i as u32, arg);
        }
        until(code, mem, &mut cpu, EXIT);
        assert_eq!(cpu.gpr[0], 0, "the capsule core and ceiling are separated");
        float(mem, OUT + 12)
    } else {
        let view = Memory(mem);
        let mut j = Journal::new(&view);
        let args = gjk::Args {
            a: PILL,
            b: CEILING,
            transform: TRANSFORM,
            cache: CACHE,
            out: OUT,
        };
        let q = sim_havok::closest::query(&mut j, GJK, STACK, args, FPU).unwrap();
        assert_eq!(q.eax, 0, "the capsule core and ceiling are separated");
        let distance = f32::from_bits(j.get(OUT + 12).unwrap());
        for (at, v) in j.finish() {
            put(mem, at, v);
        }
        distance
    };
    let gap = distance - RADIUS;
    assert!(
        (gap - (CEILING_Z - z - height)).abs() < 0.0001,
        "gap {gap} z {z} height {height}"
    );
    gap
}

// The post-update's velocity accessors operate on this motion; no contact,
// AI, wake side effects or queued component update in the free-flight part.
fn answer_motion(_: usize, s: &Raw, ram: &mut dyn Ram) -> u32 {
    match s.target {
        0xbaf80 => return UNIT,
        0xba1d0 | 0xb7740 => {
            for k in [0, 4, 8] {
                let v = MOTION + field::LINEAR + k;
                let arg = s.regs[ECX] + k;
                let (from, to) = if s.target == 0xba1d0 {
                    (v, arg)
                } else {
                    (arg, v)
                };
                let value = ram.get(from);
                ram.put(to, value);
            }
        }
        0x1ec500 | 0x1c4b00 | 0xb9b90 | 0xb7360 | 0xbba20 | 0x1d1c10 => {}
        other => panic!("unexpected call {other:#x}"),
    }
    0
}

#[test]
fn rising_biped_crouches_below_a_ceiling_until_head_contact() {
    let Some(mut model) = image_ram() else { return };
    seed(&mut model);
    let mut reference = model.clone();
    let mut code = lifted::image::Image::get().unwrap().original();
    let callees = callees();
    for tick in 0..12 {
        // In production the controller supplies the request to the native
        // post-update. Run that retail boundary with the position from the
        // previous tick; release the button while the standing pill overlaps.
        let held = (1..=2).contains(&tick);
        let z = float(&reference, MOTION + field::TRANSLATION + 8);
        let (requested, fits) = crate::standing_fit::update_crouch(
            &mut code,
            &mut reference,
            UNIT_BODY,
            held,
            z,
            CEILING_Z,
        );
        if tick >= 3 {
            assert_eq!(
                (requested, fits),
                (true, Some(false)),
                "tick {tick}: blocked release"
            );
        }
        let height = if requested { CROUCHING } else { STANDING };
        put(&mut model, UNIT_BODY + 0x134, u32::from(requested) << 23);
        put8(&mut model, UNIT_BODY + 0x148, &[u8::from(held)]);

        // Pre-physics crouch speed: exercise retail's enclosing add to
        // the already rising velocity (e29c7..e2a40).
        let mut cpu = Cpu {
            eip: 0xe29c7,
            mxcsr: FPU.mxcsr,
            ..Default::default()
        };
        cpu.gpr[4..8].copy_from_slice(&[STACK, UNIT_BODY, UNIT, DEFS]);
        cpu.x87.control = FPU.control;
        put(&mut reference, STACK + 0xe8, RECORD_BLOCK);
        put8(&mut reference, STACK + 0x13, &[0]);
        let vz = reference.read_u32(MOTION + field::LINEAR + 8).unwrap();
        put(&mut reference, STACK + 0x44, vz);
        until(&mut code, &mut reference, &mut cpu, 0xe2a40);
        let moved = reference.read_u32(STACK + 0x44).unwrap();
        put(&mut reference, MOTION + field::LINEAR + 8, moved);

        let height_term = |cx: entry::Cx| -> EntryFuture {
            Box::pin(async move {
                let mut host = typed::BipedCalls::new(cx, UNIT);
                let v = sim_objects::biped::post::crouch_height(&mut host, UNIT).await;
                Ok(entry::Ret::new(v.unwrap_or(0.0).to_bits(), 0))
            })
        };
        let (_, offset, _) = ours(
            &height_term,
            &[],
            Init::default(),
            &[],
            &answer_motion,
            &model,
        );
        let vz = float(&model, MOTION + field::LINEAR + 8) + f32::from_bits(offset);
        f32s(&mut model, MOTION + field::LINEAR + 8, vz);

        pose_and_forces(&mut model, None);
        pose_and_forces(&mut reference, Some(&mut code));
        for off in [field::TRANSLATION, field::LINEAR] {
            assert_eq!(
                xyz(&model, MOTION + off),
                xyz(&reference, MOTION + off),
                "tick {tick} motion {off:#x}"
            );
        }
        let gap = ceiling_gap(&mut model, height, None);
        let original_gap = ceiling_gap(&mut reference, height, Some(&mut code));
        assert_eq!(
            gap.to_bits(),
            original_gap.to_bits(),
            "tick {tick} head clearance"
        );

        let post = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::post_update(cx)) };
        let (seen, _, next) = ours(
            &post,
            &[UNIT],
            Init::default(),
            &callees,
            &answer_motion,
            &model,
        );
        let (original_seen, _) = lifted(
            0xdd990,
            &[UNIT],
            Init::default(),
            &callees,
            &answer_motion,
            &mut reference,
        );
        assert_eq!(seen, original_seen, "tick {tick} post-physics calls");
        next.read(0, &mut model.bytes).unwrap();
        assert_eq!(
            xyz(&model, MOTION + field::LINEAR),
            xyz(&reference, MOTION + field::LINEAR),
            "tick {tick} restored velocity"
        );
        assert_eq!(
            model.read_u32(UNIT_BODY + 0x2c4),
            reference.read_u32(UNIT_BODY + 0x2c4),
            "tick {tick} crouch fraction"
        );

        if gap <= 0.0 {
            assert!(
                !held && requested && tick >= 3 && vz > 0.0,
                "tick {tick}: the shortened pill hits while rising"
            );
            return;
        }
    }
    panic!("the head never reached the ceiling");
}
