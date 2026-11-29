//! The biped's crouch input, standing probe and latch on the lifted
//! instructions. The world-query boundary is a single horizontal ceiling:
//! use the capsule's upper support point from Rust and the lifted virtual.
//! These slices share the actual body and motion origin with the jump case.
use super::*;
use sim_havok::mem::{Journal, Words};
use sim_havok::shape_support;
use x87::abi::X87Abi;

const PHYSICS: u32 = 0x006e_0000; // the biped tag's character physics
const PILL_RECORDS: u32 = PHYSICS + 0x400;
const STANDING: u32 = PILL_RECORDS + 0x20;
const CROUCHING: u32 = STANDING + 0x50;
const INPUT: u32 = PHYSICS + 0x600;
const OUTPUT: u32 = PHYSICS + 0x800;
const COMPONENT_POOL: u32 = PHYSICS + 0xa00;
const COMPONENT: u32 = PHYSICS + 0xc00;
const BODIES: u32 = PHYSICS + 0xe00;
const ENTITY: u32 = PHYSICS + 0x1000;
const MOTION: u32 = PHYSICS + 0x1200;
const HEADER: u32 = PHYSICS + 0x1400;
const UP: u32 = PHYSICS + 0x1500;
const SUPPORT: u32 = PHYSICS + 0x1510;
const FRAME: u32 = 0x007d_0000;
const REQUEST_BIT: u32 = 1 << 23;

fn read(mem: &FlatMemory, addr: u32) -> u32 {
    mem.read_u32(addr).unwrap()
}

fn cpu(entry: u32) -> Cpu {
    let mut cpu = Cpu {
        eip: entry,
        mxcsr: 0x1f80,
        ..Default::default()
    };
    cpu.x87.control = 0x027f;
    cpu.gpr[4] = FRAME;
    cpu
}

fn until(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory, stops: &[u32]) {
    for _ in 0..1000 {
        if stops.contains(&cpu.eip) {
            return;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!(
        "standing-capsule fixture missed {stops:x?} at {:#x}",
        cpu.eip
    );
}

fn selected_pill(code: &mut lifted::Original, mem: &mut FlatMemory, crouching: bool) -> u32 {
    // 1d6d00 receives the crouch/lunge boolean on the stack.
    let mut c = cpu(0x1d6dd6);
    c.gpr[5] = FRAME;
    put(mem, FRAME + 0xc, PHYSICS);
    put(mem, FRAME + 0x1c, u32::from(crouching));
    until(code, &mut c, mem, &[0x1d6e06]);
    c.gpr[7]
}

struct CapsuleMemory<'a>(&'a FlatMemory);

impl Words for CapsuleMemory<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

fn hits_roof(
    code: &mut lifted::Original,
    mem: &mut FlatMemory,
    transform: u32,
    pill: u32,
    roof_z: f32,
) -> bool {
    put(mem, UP + 8, 1f32.to_bits());
    let native_z = {
        let view = CapsuleMemory(mem);
        let mut journal = Journal::new(&view);
        let mut x87 = X87Abi {
            control: 0x027f,
            ..Default::default()
        };
        let mut mxcsr = 0x1f80;
        shape_support::capsule(&mut journal, pill, UP, SUPPORT, &mut mxcsr, &mut x87).unwrap();
        journal.get(SUPPORT + 8).unwrap()
    };
    let mut c = cpu(shape_support::CAPSULE_SUPPORT);
    c.gpr[1] = pill;
    // The fit probe's caller keeps the capsule and matrix live on FRAME.
    c.gpr[4] = FRAME - 0x1000;
    for (i, w) in [EXIT, UP, SUPPORT].into_iter().enumerate() {
        put(mem, c.gpr[4] + 4 * i as u32, w);
    }
    until(code, &mut c, mem, &[EXIT]);
    assert_eq!(
        native_z,
        read(mem, SUPPORT + 8),
        "upper capsule endpoint versus lifted"
    );
    let z = f32::from_bits(read(mem, transform + 0x30));
    let radius = f32::from_bits(read(mem, pill + 0xc));
    z + f32::from_bits(native_z) + radius >= roof_z
}

/// Returns (crouch request, standing fits if the world query ran). Uses
/// ground-mode player tag dimensions, no lunge, and an upright moving body.
pub(super) fn update_crouch(
    code: &mut lifted::Original,
    mem: &mut FlatMemory,
    body: u32,
    held: bool,
    origin_z: f32,
    roof_z: f32,
) -> (bool, Option<bool>) {
    let old = read(mem, body + 0x134) & REQUEST_BIT != 0;
    let buttons = read(mem, body + 0x148);
    put(mem, body + 0x148, (buttons & !1) | u32::from(held));
    assert_eq!(mem.bytes[(body + 0x3dc) as usize], 1, "ground-mode biped");

    put(mem, PHYSICS + 0x28, 2);
    put(mem, PHYSICS + 0x2c, PILL_RECORDS);
    for (shape, height) in [(STANDING, 0.725f32), (CROUCHING, 0.5)] {
        put(mem, shape, 0x0045_5500);
        put(mem, shape + 0xc, 0.175f32.to_bits());
        put(mem, shape + 0x18, 0.175f32.to_bits());
        put(mem, shape + 0x28, (height - 0.175).to_bits());
    }
    let active = selected_pill(code, mem, old);
    assert_eq!(active, if old { CROUCHING } else { STANDING });

    // Candidate assembled at dc817..dc852, forwarded to input+14c by
    // 1e5d66. dc65d initializes the local before the button test.
    let mut c = cpu(0xdc817);
    c.gpr[3] = body;
    c.gpr[6] = PHYSICS - 0x264;
    put(mem, FRAME + 0x9c, 0);
    until(code, &mut c, mem, &[0xdc859]);
    let candidate = read(mem, FRAME + 0x9c);
    put(mem, INPUT + 0x14c, candidate);
    put(mem, INPUT + 0x18, 0);
    put(mem, OUTPUT, 0);

    // The component's first rigid body and its current Havok transform.
    // Restore the pool pointer afterward so this slice can share a world.
    let pool = guest_layout::points::PHYSICS_COMPONENTS.base;
    let saved_pool = read(mem, pool);
    put(mem, pool, COMPONENT_POOL);
    put(mem, COMPONENT_POOL + 0x44, COMPONENT);
    put(mem, COMPONENT + 0x70, BODIES);
    put(mem, BODIES + 0x40, ENTITY);
    put(mem, ENTITY + 0xc, active);
    put(mem, ENTITY + 0x3c, MOTION);
    for offset in [0x80, 0x94, 0xa8] {
        put(mem, MOTION + offset, 1f32.to_bits());
    }
    put(mem, MOTION + 0xb8, origin_z.to_bits());

    let mut c = cpu(0x1e5707);
    c.gpr[3] = OUTPUT;
    c.gpr[7] = INPUT;
    until(code, &mut c, mem, &[0x1c5210, 0x1e5764]);
    let queried = c.eip == 0x1c5210;
    if queried {
        let stack = c.gpr[4];
        let probe = read(mem, stack + 4);
        let hit = hits_roof(code, mem, c.gpr[0], probe, roof_z);
        c.gpr[0] = u32::from(hit);
        c.eip = read(mem, stack);
        c.gpr[4] += 16; // ret 0xc
        until(code, &mut c, mem, &[0x1e5764]);
    }
    put(mem, pool, saved_pool);
    assert_eq!(
        queried,
        old && !held,
        "standing probe on release from crouch"
    );
    let flags = read(mem, OUTPUT);

    // e28a3..e2941 consumes the *actual* output bit. At 1c3770 the
    // latch has been written and requests a physics-body rebuild.
    let mut c = cpu(0xe28a3);
    c.gpr[5] = body;
    c.gpr[6] = UNIT;
    c.gpr[7] = HEADER;
    put(mem, HEADER + 8, body);
    put(mem, FRAME + 0x30, flags);
    until(code, &mut c, mem, &[0x1c3770, 0xe2941]);
    let crouched = read(mem, body + 0x134) & REQUEST_BIT != 0;
    assert_eq!(c.eip == 0x1c3770, old != crouched);
    (crouched, queried.then_some(flags & 2 != 0))
}

#[test]
fn releasing_crouch_checks_the_standing_pill_at_the_rigid_body() {
    let Some(mut mem) = image_ram() else { return };
    let mut code = lifted::image::Image::get().unwrap().original();
    put8(&mut mem, UNIT_BODY + 0x3dc, &[1]);
    let ceiling = 0.77;
    let steps = [
        // Press, rise while crouched, try to stand, descend clear of the roof.
        (true, 0.04, (true, None)),
        (true, 0.08, (true, None)),
        (false, 0.12, (true, Some(false))),
        // Raw standing top 0.775. The narrowed, raised retail probe
        // tops out at 0.7581, so release succeeds at this height.
        (false, 0.05, (false, Some(true))),
        (false, 0.00, (false, None)),
    ];
    for (held, z, expected) in steps {
        assert_eq!(
            update_crouch(&mut code, &mut mem, UNIT_BODY, held, z, ceiling),
            expected,
            "z={z} held={held}"
        );
    }
}
