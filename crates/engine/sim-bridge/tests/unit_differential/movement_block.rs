//! The movement out block's builders (`sim_objects::biped::movement_block`)
//! run through the typed movement input against the lifted `dc5c0`, whose
//! `1e5bb0` and per-state finishers run as lifted code. Only the services
//! below them are stubs, so all of RAM but the dead stack must match.
//! `sim_biped::movement_input_tests` covers `dc5c0`'s own branches, with the
//! prepare stopping at a part that plays nothing.

use super::*;
use sim_bridge::sim_biped::BipedCalls;
use sim_objects::biped::BipedHost;

const OUT: u32 = 0x0062_0000;
const CLOCK_AT: u32 = 0x0062_1000;
const CELLS: u32 = 0x0062_1100;
const MODE: u32 = 0x0062_1200;
const UNIT_TABLE: u32 = 0x0062_1300;
const UNIT_ROWS: u32 = 0x0062_1400;
const VIEW: u32 = 0x0062_1c00;
const UP: u32 = 0x0062_1d00;
const GLOBALS: u32 = 0x0062_2000;
const SPEEDS: u32 = 0x0062_2400;
const PART: u32 = 0x600;
const AIM: u32 = 0x700;

fn entry(cx: entry::Cx) -> EntryFuture {
    Box::pin(async move {
        let (object, out) = (cx.arg(0)?, cx.arg(1)?);
        BipedCalls::new(cx, object).movement_input(object, out).await;
        Ok(entry::Ret::new(0, 8))
    })
}

fn putf(mem: &mut FlatMemory, at: u32, v: f32) {
    put(mem, at, v.to_bits());
}

/// A value in `-4..4` in steps of a sixty-fourth, often zero.
fn value(r: &mut Rng) -> f32 {
    let any = (r.below(512) as f32 - 256.0) / 64.0;
    r.pick(&[0.0, 1.0, any])
}

fn floats_at(mem: &mut FlatMemory, r: &mut Rng, at: u32, n: u32) {
    for i in 0..n {
        let v = value(r);
        putf(mem, at + 4 * i, v);
    }
}

fn dress(mem: &mut FlatMemory, r: &mut Rng, state: u8) {
    world(mem, r);
    let body = UNIT_BODY;
    for at in (0x18..0x5c0).step_by(4) {
        let v = value(r);
        putf(mem, body + at, v);
    }
    floats_at(mem, r, OUT, 0x60);
    floats_at(mem, r, VIEW, 0x40);
    floats_at(mem, r, SPEEDS, 0x40);
    floats_at(mem, r, VECTOR, 4);

    // The tick, the clock, the mode record and the unit's row and view.
    put(mem, 0x0051_0c54, CLOCK_AT);
    put8(mem, CLOCK_AT + 2, &30u16.to_le_bytes());
    putf(mem, CLOCK_AT + 4, 1.0 / 30.0);
    put(mem, CLOCK_AT + 8, r.next());
    put(mem, 0x0051_e9c4, CELLS);
    put(mem, CELLS, r.next());
    put(mem, 0x004e_6948, MODE);
    put(mem, MODE + 8, r.pick(&[1, 2]));
    put(mem, 0x0051_e9b8, UNIT_TABLE);
    put(mem, UNIT_TABLE + 0x44, UNIT_ROWS);
    let row = UNIT_ROWS + 3 * 160;
    put(mem, row + 4, r.pick(&[0, 2]));
    put(mem, row + 0x70, VIEW);
    put(mem, VIEW + 0x40, VIEW + 0x80);
    put8(mem, VIEW + 0x80 + 0x40, &[r.pick(&[0, 1]) as u8]);
    put(mem, VIEW + 0x80 + 0x3c, VIEW);
    put(mem, 0x004e_034c, GLOBALS);
    put(mem, GLOBALS + 0x134, SPEEDS);
    floats_at(mem, r, UP, 3);
    put(mem, 0x0046_87b0, UP);
    put8(mem, 0x0046_fcc4, &[r.pick(&[0, 1]) as u8]);
    put8(mem, 0x0051_e9bc, &[r.pick(&[0, 1]) as u8]);

    // The body, its part and aim byte.
    put(mem, body + 0xb4, 0xe200_0003);
    put8(mem, body + 0x12a, &(PART as u16).to_le_bytes());
    put8(mem, body + 0x33e, &(AIM as u16).to_le_bytes());
    put(mem, body + PART, r.pick(&[1, 2, NONE]));
    put8(mem, body + PART + 6, &(r.pick(&[3, 3, 0xffff]) as u16).to_le_bytes());
    put(mem, body + PART + 0x68, r.pick(&[1, 1, 1, NONE]));
    put(mem, body + PART + 0x70, r.pick(&[0x0600_0085, 0]));
    put(mem, body + PART + 0x7c, r.pick(&[0, 0, 0x0e00_00c2, 0x0900_000e, 0x0a00_000f]));
    put8(mem, body + AIM, &[r.pick(&[0, 0, 0, 4]) as u8]);
    // Exercise both zero and nonzero throttle. The definition below
    // disables the separate crouch gate for the nonzero case.
    let word = r.pick(&[0, 1, 2]);
    put8(mem, body + 0x34c, &(word as u16).to_le_bytes());
    put8(mem, body + 0x3dc, &[state]);
    put8(mem, body + 0x3f9, &[r.pick(&[0, 1]) as u8]);
    put8(mem, body + 0x39d, &[r.pick(&[0, 1, 3]) as u8]);
    put8(mem, body + 0x34b, &[r.pick(&[0, 1]) as u8]);
    put8(mem, body + 0x348, &[r.pick(&[0, 1, 2, 3, 0x80]) as u8]);
    put8(mem, body + 0xc0, &(r.next() as u16).to_le_bytes());
    put(mem, body + 0x134, r.pick(&[0, 1 << 23]));
    put(mem, body + 0x148, r.pick(&[0, 1, 8, 9]));
    put(mem, body + 0x390, NONE);
    // Forwards near the velocity, so the turn is often across it.
    for i in 0..3 {
        let w = mem.read_u32(body + 0x70 + 4 * i).unwrap();
        if r.below(2) == 0 {
            put(mem, body + 0x150 + 4 * i, w);
        }
    }

    let tag = mem.read_u32(body).unwrap() & 0xffff;
    let def = DEFS + tag * 0x400;
    put(mem, def + 0xbc, r.pick(&[0, 0x800]));
    put(mem, def + 0x1f0, 0);
    let flags = if state == 1 && word != 1 { 0 } else { r.pick(&[0, 4]) };
    put(mem, def + 0x264, flags);
    putf(mem, def + 0x214, 2.0);
    put(mem, def + 0x28c, 1);
    put(mem, def + 0x290, VECTOR);
    // The air block's numbers, from the definition's `+264`.
    floats_at(mem, r, def + 0x264 + 0x78, 7);
}

fn callees() -> Vec<Callee> {
    fn c(target: u32, args: usize, regs: &'static [usize], masks: &'static [(usize, u32)]) -> Callee {
        Callee { target, args, regs, masks, reads: &[] }
    }
    vec![
        // Compare the object, part and movement block directly. The
        // answer below checks the two frame-relative output pointers.
        c(0x1cd6c0, 1, &[EAX, EBX, EDI], &[(0, 0)]),
        c(0xb9dd0, 0, &[EAX], &[]),
        // `e59e0` runs inline on the typed side and lifted on the other;
        // its matrix and frame test are these two, the frame pointers masked.
        c(0xba160, 1, &[EAX], &[(0, 0)]),
        c(0x1cdcd0, 2, &[EDI], &[(0, 0), (1, 0)]),
        c(0x1d0870, 0, &[], &[]),
        c(0x1cd510, 0, &[ECX], &[]),
    ]
}

#[test]
fn the_movement_block_builders_match_the_lifted_ones() {
    if image_ram().is_none() {
        return;
    }
    for seed in 1..=150u64 {
        for state in 1..=6u8 {
            let mut mem = image_ram().expect("image");
            let mut r = Rng(seed * 0x9e37 + u64::from(state));
            dress(&mut mem, &mut r, state);
            let answer = move |n: usize, s: &Raw, ram: &mut dyn Ram| {
                let mut r = Rng(u64::from(mix(seed, n, s.target)) | 1);
                let mut vector = |ram: &mut dyn Ram, at: u32| {
                    for i in 0..3 {
                        ram.put(at + 4 * i, value(&mut r).to_bits());
                    }
                };
                match s.target {
                    0x1cd6c0 => {
                        // The bridge reserves 16 bytes for the movement
                        // call itself. Compare both slots relative to its
                        // frame, even though the stack is dead on return.
                        let sp = STACK - 0x10c;
                        let slots = (s.regs[ESI], s.args[0]);
                        assert!([sp, sp - 16].into_iter().any(|base| {
                            slots == (base - 0x58 - 0x18, base - 0x58 + 0x10)
                                || (state == 2 && slots == (base - 0xc - 0x24, base - 0xc + 8))
                        }), "seed {seed} state {state}: root motion slots {slots:x?}");
                        if seed % 5 == 0 {
                            for i in 0..3 {
                                ram.put(s.regs[ESI] + 4 * i, 0);
                            }
                        } else {
                            vector(ram, s.regs[ESI]);
                        }
                        let rate = r.pick(&[0.0f32, 0.000_01, 0.5, -3.0, 12.0]);
                        ram.put(s.args[0], rate.to_bits());
                        0
                    }
                    0xb9dd0 => {
                        vector(ram, s.regs[ESI]);
                        0
                    }
                    0xba160 => {
                        for i in 0..13 {
                            ram.put(s.args[0] + 4 * i, value(&mut r).to_bits());
                        }
                        0
                    }
                    0x1cdcd0 => r.pick(&[0, 1]),
                    0x1d0870 => {
                        vector(ram, s.regs[EDI]);
                        0
                    }
                    0x1cd510 => VECTOR,
                    _ => 0,
                }
            };
            case(0xdc5c0, &entry, &[UNIT, OUT], Init::default(), Cmp::Skip, &callees(), &answer, &mem, &format!("seed {seed} state {state}"));
        }
    }
}

fn original_leaf(mut cpu: Cpu, mem: &mut FlatMemory, stack: &[u32]) -> Cpu {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(cpu.eip);
    cpu.gpr[4] = STACK;
    cpu.x87.control = 0x027f;
    cpu.mxcsr = 0x1f80;
    put(mem, STACK, EXIT);
    for (offset, word) in (4u32..).step_by(4).zip(stack) {
        put(mem, STACK + offset, *word);
    }
    for _ in 0..5_000 {
        lifted::code::step(&mut code, &mut cpu, mem).expect("original leaf instruction");
        if cpu.eip == EXIT {
            return cpu;
        }
    }
    panic!("original leaf did not return");
}

#[test]
fn the_move_input_record_matches_the_original() {
    use sim_objects::biped::movement_block::{MoveInput, initialize_move};

    let Some(seed) = image_ram() else { return };
    let (state, position, direction, throttle) = (UNIT_BODY, VECTOR, VECTOR + 0x10, VECTOR + 0x20);
    for flags in 0..32u32 {
        let mut mem = seed.clone();
        let mut r = Rng(u64::from(flags) + 1);
        for at in [state, position, direction, throttle] {
            for offset in [0, 4, 8, 12] {
                put(&mut mem, at + offset, r.next());
            }
        }
        for offset in (0..0x50).step_by(4) {
            put(&mut mem, OUT + offset, r.next());
        }
        let profile = DEFS + 0x264;
        let component = 0xf355_0006;
        let early_mover = 0xffff_ffff;
        let mut ours = FakeGuest::new();
        ours.put(0, &mem.bytes);
        let flag = |bit: u32| 0x8000_0000 | ((flags >> bit) & 1);
        let mut cpu = Cpu { eip: 0x001e_68a0, ..Default::default() };
        cpu.gpr[0] = OUT;
        cpu.gpr[1] = state;
        cpu.gpr[3] = flag(0);
        original_leaf(cpu, &mut mem, &[profile, component, early_mover, flag(1), flag(2), flag(3), flag(4), position, direction, throttle]);
        initialize_move(&mut ours, OUT, state, MoveInput {
            profile,
            component,
            early_mover,
            flags: std::array::from_fn(|bit| flag(bit as u32) as u8 != 0),
            position,
            direction,
            throttle,
        }).unwrap();
        same_ram(&mem, &ours, &format!("move input flags {flags:#x}"));
    }
}

#[test]
fn the_actor_damage_velocity_matches_the_original() {
    use sim_ai::actor_helpers::maximum_damage_velocity_at;
    use sim_world::Handle;

    let Some(seed) = image_ram() else { return };
    let (actors, records, character, parent, movement) = (VIEW, VIEW + 0x100, DEFS, DEFS + 0x400, DEFS + 0x800);
    let actor = 0xaaaa_0001;
    for class in [-1i16, 0, 1, 2, 5, 6, 7, 8] {
        let mut mem = seed.clone();
        put(&mut mem, guest_layout::points::ACTORS.base, actors);
        put(&mut mem, actors + guest_layout::datum::layout::DATA, records);
        put(&mut mem, records + 0x888 + 0x54, 2);
        put(&mut mem, guest_layout::points::TAG_ENTRIES.base, TAGS);
        put(&mut mem, TAGS + 2 * 16 + 8, character);
        put(&mut mem, TAGS + 3 * 16 + 8, parent);
        put(&mut mem, character + 8, 3);
        put(&mut mem, character + 0x5c, 0);
        put(&mut mem, parent + 8, NONE);
        put(&mut mem, parent + 0x5c, 1);
        put(&mut mem, parent + 0x60, movement);
        put8(&mut mem, movement + 0x1a, &class.to_le_bytes());
        put(&mut mem, 0x004e_034c, GLOBALS);
        put(&mut mem, GLOBALS + 0xc8, 1);
        put(&mut mem, GLOBALS + 0xcc, SPEEDS);
        for i in 0..6 {
            putf(&mut mem, SPEEDS + 0x98 + 4 * i, (i + 1) as f32 * 0.125);
        }
        let mut ours = FakeGuest::new();
        ours.put(0, &mem.bytes);
        let mut cpu = Cpu { eip: 0x001e_20b0, ..Default::default() };
        cpu.gpr[0] = actor;
        let cpu = original_leaf(cpu, &mut mem, &[]);
        let speed = maximum_damage_velocity_at(&ours, Handle::from_raw(actor)).unwrap();
        assert_eq!(speed.to_bits(), cpu.xmm[0] as u32, "speed class {class}");
    }
}

#[test]
fn the_creature_ground_record_matches_the_original() {
    use sim_bridge::sim_creature::CreatureCalls;
    use sim_objects::creature::CreatureHost;

    let Some(seed) = image_ram() else { return };
    let entry = |cx: entry::Cx| -> EntryFuture {
        Box::pin(async move {
            let (out, state, flag) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
            CreatureCalls::new(cx, 0).ai_idle(out, state, flag).await;
            Ok(entry::Ret::new(0, 12))
        })
    };
    for (profile_flags, flags, x) in [(0, 0, 0.0), (0, 8, 1.0), (4, 0, 3.0), (4, 4, -0.5)] {
        let mut mem = seed.clone();
        let state = UNIT_BODY;
        let mut r = Rng(u64::from(flags) + 1);
        for at in (0..0x150).step_by(4) {
            put(&mut mem, OUT + at, r.next());
            put(&mut mem, state + at, r.next());
        }
        put(&mut mem, OUT + 8, DEFS);
        put(&mut mem, OUT + 0x14, flags);
        put(&mut mem, DEFS, profile_flags);
        put(&mut mem, 0x004e_034c, GLOBALS);
        put(&mut mem, GLOBALS + 0x134, SPEEDS);
        for i in 0..19 {
            putf(&mut mem, SPEEDS + 4 * i, (i + 1) as f32 * 0.125);
        }
        for (i, v) in (0u32..).zip([x, 0.25, 0.125]) {
            putf(&mut mem, OUT + 0xdc + 4 * i, v);
        }
        let (_, _, native) = ours(&entry, &[OUT, state, 0x1234_5678], Init::default(), &[], &|_, _, _| 0, &mem);
        let mut cpu = Cpu { eip: 0x001e_6120, ..Default::default() };
        cpu.gpr[0] = OUT;
        cpu.gpr[2] = state;
        original_leaf(cpu, &mut mem, &[0, 0, 0x1234_5678, 0]);
        same_ram(&mem, &native, &format!("ground profile {profile_flags:#x}, flags {flags:#x}"));
    }
}
