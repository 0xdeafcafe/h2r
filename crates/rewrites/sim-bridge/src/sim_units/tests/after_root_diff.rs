//! The after-root slot `112dc0`: the typed entry against the lifted body,
//! its lookup `badc0` and its composition `142a60` run in the interpreter.

use super::*;

/// The matrix the after-root slot composes in place.
const AFTER_MATRIX: u32 = 0x0063_1000;

/// The after-root slot's world: the unit's parent handle (a live slot, a
/// stale salt, a free slot, one past the high-water mark or none), the
/// parent's root node (one of three matrices), and the matrix to compose.
fn world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0xa24b_aed4_963e_e407) | 1);
    let ub = body_at(UNIT);
    w16(&mut g, ub + 0x33e, 0x200);
    let live = handle(r.pick(&[VEHICLE, VEHICLE, WEAPON_A, DRIVER_SLOT]));
    let parent = r.pick(&[live, live, live, NONE, live.wrapping_add(0x1_0000), handle(7), handle(9), handle(0x1_0001)]);
    w32(&mut g, ub + 0x200 + 0x28, parent);
    // Slot 7 is free (its salt zero), the rest live.
    w16(&mut g, DATA + 7 * 12, 0);
    for slot in [VEHICLE, WEAPON_A, DRIVER_SLOT] {
        let b = body_at(slot);
        w16(&mut g, b + 0x116, [0x100u16, 0x134, 0x168][r.below(3) as usize]);
        for k in 0..(3 * 0x34 / 4) {
            w32(&mut g, b + 0x100 + 4 * k, r.float());
        }
    }
    for k in 0..13 {
        let v = r.float();
        w32(&mut g, AFTER_MATRIX + 4 * k, if r.chance(16) { f32::NAN.to_bits() } else { v });
    }
    g
}

#[test]
fn the_typed_after_root_matches_112dc0() {
    let Some(image) = Image::get() else { return };
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM as usize);
    let mut composed = 0;
    for seed in 1..=600u64 {
        let unit = handle(UNIT);
        let mut lifted_g = world(&ram, seed);
        let typed_g = world(&ram, seed);
        let mut code = image.original();
        for root in [points::UNIT_AFTER_ROOT.base, 0xbadc0, 0x142a60] {
            code.prime(root);
        }
        let mut cpu = Cpu {
            gpr: [unit, 0x9876_5432, 0xfe3420, 0x7b1c, STACK, 0xaabbcc, 0x5151, 0xe37],
            eip: points::UNIT_AFTER_ROOT.base,
            eflags: 0xa93,
            ..Default::default()
        };
        cpu.x87.control = 0x027f;
        w32(&mut lifted_g, STACK, HARNESS_EXIT);
        w32(&mut lifted_g, STACK + 4, unit);
        w32(&mut lifted_g, STACK + 8, AFTER_MATRIX);
        let mut done = false;
        for _ in 0..STEPS {
            if cpu.eip == HARNESS_EXIT {
                done = true;
                break;
            }
            let flow = lifted::code::step(&mut code, &mut cpu, &mut OnGuest(&mut lifted_g))
                .unwrap_or_else(|e| panic!("112dc0 seed {seed}: {e}"));
            if let Flow::Call { target, .. } = flow {
                assert!([0xbadc0, 0x142a60].contains(&target), "112dc0 seed {seed} called {target:#x}");
            }
        }
        assert!(done, "112dc0 seed {seed}: no end in {STEPS} steps");
        assert_eq!(cpu.gpr[4], STACK + 12, "seed {seed}: the slot pops its return address and two arguments");

        let mem = Arc::new(Mutex::new(typed_g));
        {
            let mut m = mem.lock().unwrap();
            w32(&mut m, STACK + 4, unit);
            w32(&mut m, STACK + 8, AFTER_MATRIX);
        }
        typed_leaf(&mem, Regs { esp: STACK, eax: unit, ..Default::default() }, |cx| after_root::after_root_entry(cx));
        let t = mem.lock().unwrap();
        assert_eq!(words(&lifted_g, AFTER_MATRIX, 13), words(&t, AFTER_MATRIX, 13), "seed {seed}: the composed matrix");
        assert!(objects(&lifted_g) == objects(&t), "seed {seed}: the objects");
        let before = world(&ram, seed);
        if words(&before, AFTER_MATRIX, 13) != words(&t, AFTER_MATRIX, 13) {
            composed += 1;
        }
    }
    assert!(composed > 100, "the cases compose a matrix ({composed} of 600)");
}
