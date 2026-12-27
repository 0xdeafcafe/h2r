use super::super::OBJECTS;
use super::*;
use crate::hs_runtime::host::GuestHost;
use guest_layout::datum::layout;
use guest_layout::testing::FakeGuest;
use hs::vm::Cell;
use ir::IrInsn;
use ir::interp::{Cpu, FlatMemory};
use lifted::code::{Assembled, Code, run_until};
use lifted::image::Image;
use std::ops::Range;

const RIDERS: u32 = 0x0011_b040;
const SHADOW: u32 = 0x0003_0e30;
const VEHICLE_RIDERS_EVALUATOR: u32 = 0x002a_4230;
const CINEMATIC_SHADOW_EVALUATOR: u32 = 0x002a_2f80;
const SCRATCH: u32 = 0x0100_0000;
const STACK: u32 = SCRATCH + 0x3f00;
const RETURN: u32 = 0xffff_fffc;

struct RetailCode(Vec<Assembled>);

impl RetailCode {
    // Decode the original image by address so entries outside the current
    // lifted graph, including both leaves, execute with their own callees.
    fn new(image: &Image, ranges: &[Range<u32>]) -> Self {
        Self(
            ranges
                .iter()
                .map(|r| {
                    Assembled::new(r.start, &image.ram.bytes[r.start as usize..r.end as usize])
                })
                .collect(),
        )
    }
}

impl Code for RetailCode {
    fn insn(&mut self, pc: u32) -> Option<&IrInsn> {
        self.0.iter_mut().find_map(|part| part.insn(pc))
    }
}

fn put(ram: &mut FlatMemory, addr: u32, word: u32) {
    ram.bytes[addr as usize..addr as usize + 4].copy_from_slice(&word.to_le_bytes());
}

fn run_retail(code: &mut RetailCode, ram: &mut FlatMemory, cpu: &mut Cpu) {
    cpu.gpr[4] = STACK;
    put(ram, STACK, RETURN);
    run_until(code, cpu, ram, 100_000, |cpu| cpu.eip == RETURN).unwrap();
}

fn run_rust(guest: &mut FakeGuest, evaluator: u32, words: &[u32]) -> u32 {
    let args: Vec<_> = words.iter().copied().map(Cell).collect();
    let spec = sim_script::natives::lookup(evaluator).unwrap();
    (spec.body)(&mut GuestHost::new(guest), &args).unwrap().0
}

fn native_memory(ram: &FlatMemory, regions: &[(u32, usize)]) -> FakeGuest {
    let mut guest = FakeGuest::new();
    for &(base, len) in regions {
        guest.put(base, &ram.bytes[base as usize..][..len]);
    }
    guest
}

fn compare(guest: &FakeGuest, ram: &FlatMemory, regions: &[(u32, usize)], case: &str) {
    for &(base, len) in regions {
        let mut bytes = vec![0; len];
        guest.read(base, &mut bytes).unwrap();
        let expected = &ram.bytes[base as usize..][..len];
        if let Some(offset) = bytes
            .iter()
            .zip(expected)
            .position(|(actual, want)| actual != want)
        {
            let addr = base + offset as u32;
            assert_eq!(bytes[offset], expected[offset], "{case}: byte at {addr:#x}");
        }
    }
}

#[test]
fn cinematic_shadow_table_matches_original_image() {
    let Some(image) = Image::get() else { return };
    let mut code = RetailCode::new(image, &[SHADOW..0x0003_0ecd]);
    let mut ram = image.fixture_ram(SCRATCH..SCRATCH + 0x4000);
    let regions = [(SHADOW_ROWS, 16 * 12 + 4)];
    for word in 0..48u32 {
        put(&mut ram, SHADOW_ROWS + 4 * word, 0x1234_0000 | word);
    }
    put(&mut ram, SHADOW_COUNT, 0);
    let mut native = native_memory(&ram, &regions);

    // Empty erase, none, append to capacity, full insert, full update,
    // removal by swap, tail removal, and reinsertion.
    let mut cases = vec![(0x100, 1, 0, 0), (1, u32::MAX, 1, 0)];
    cases.extend((1..=16).map(|object| (1, object, 0x1020_0000 | object, 0x3f80_0000)));
    cases.extend([
        (1, 17, 0, 0),
        (0x1ff, 8, 77, 0x8000_0000),
        (1, 9, 78, 0x7f80_0001),
        (0x100, 8, 0, 0),
        (0, 15, 0, 0),
        (1, 17, 71, 0x3f00_0000),
    ]);
    for (enabled, object, marker, scale) in cases {
        let mut cpu = Cpu {
            eip: SHADOW,
            ..Cpu::default()
        };
        cpu.gpr[3] = enabled;
        cpu.gpr[6] = object;
        cpu.gpr[7] = marker;
        put(&mut ram, STACK + 4, scale);
        run_retail(&mut code, &mut ram, &mut cpu);
        assert_eq!(
            run_rust(
                &mut native,
                CINEMATIC_SHADOW_EVALUATOR,
                &[enabled, object, marker, scale]
            ),
            0
        );
        compare(
            &native,
            &ram,
            &regions,
            &format!("shadow {object:#x} enabled {enabled:#x}"),
        );
    }
}

const OBJECT_ARRAY: u32 = SCRATCH;
const OBJECT_SLOTS: u32 = SCRATCH + 0x100;
const BODIES: u32 = SCRATCH + 0x200;
const LIST_ARRAY: u32 = SCRATCH + 0x1000;
const NODE_ARRAY: u32 = SCRATCH + 0x1300;
const POOL_DATA: u32 = 0x100;
const POOL_BITMAP: u32 = 0x200;
const ROOT: u32 = 0xdead_0000;
const FIRST_RIDER: u32 = 0x8000_0001;

fn pool(ram: &mut FlatMemory, at: u32, stride: u32, capacity: u32, live: u32) {
    for (offset, value) in [
        (layout::MAXIMUM_COUNT, capacity),
        (layout::ELEMENT_SIZE, stride),
        (layout::FLAGS, 0),
        (layout::FREE_SCAN_START, live),
        (layout::HIGH_WATER, live),
        (layout::ACTIVE_COUNT, live),
        (layout::NEXT_SALT, 0x8000 + live),
        (layout::DATA, at + POOL_DATA),
        (layout::BITMAP, at + POOL_BITMAP),
        (POOL_BITMAP, (1 << live) - 1),
    ] {
        put(ram, at + offset, value);
    }
}

#[test]
fn rider_list_and_allocation_match_original_image() {
    let Some(image) = Image::get() else { return };
    let mut code = RetailCode::new(
        image,
        &[
            RIDERS..0x0011_b0b7,
            0x001d_ed60..0x001d_eda4, // list allocation
            0x001d_edb0..0x001d_ee00, // prepend
            0x001d_eed0..0x001d_efab, // sweep before allocation retry
            0x0029_63b0..0x0029_63e1, // free node chain
            0x0016_b840..0x0016_b901, // allocate datum
            0x0016_ba40..0x0016_bad2, // free datum
            0x0016_bc00..0x0016_bc39, // next live datum
        ],
    );
    let lists = crate::hs_object_lists::LISTS;
    let nodes = crate::hs_object_lists::NODES;
    let regions = [(OBJECTS, 4), (lists, 4), (nodes, 4), (SCRATCH, 0x1600)];
    for (name, unit, first, list_capacity, node_capacity, old_list_references) in [
        ("none unit", u32::MAX, FIRST_RIDER, 1, 2, None),
        ("empty list", ROOT, u32::MAX, 1, 2, None),
        ("mixed child chain", ROOT, FIRST_RIDER, 1, 2, None),
        ("nodes exhausted", ROOT, FIRST_RIDER, 1, 1, None),
        ("reclaim unused list", ROOT, FIRST_RIDER, 1, 2, Some(0)),
        (
            "referenced list keeps pool full",
            ROOT,
            FIRST_RIDER,
            1,
            2,
            Some(1),
        ),
    ] {
        let mut ram = image.fixture_ram(SCRATCH..SCRATCH + 0x4000);
        put(&mut ram, OBJECTS, OBJECT_ARRAY);
        put(&mut ram, OBJECT_ARRAY + layout::DATA, OBJECT_SLOTS);
        put(&mut ram, lists, LIST_ARRAY);
        put(&mut ram, nodes, NODE_ARRAY);
        let live = u32::from(old_list_references.is_some());
        pool(&mut ram, LIST_ARRAY, 12, list_capacity, live);
        pool(&mut ram, NODE_ARRAY, 16, node_capacity, live);
        if let Some(references) = old_list_references {
            let list = LIST_ARRAY + POOL_DATA;
            put(&mut ram, list, 0x8000);
            put(&mut ram, list + 4, 0x0001_0000 | references);
            put(&mut ram, list + 8, 0x8000_0000);
            let node = NODE_ARRAY + POOL_DATA;
            put(&mut ram, node, 0x8000);
            put(&mut ram, node + 4, FIRST_RIDER);
            put(&mut ram, node + 8, u32::MAX);
        }

        // Two seated units. A non-unit and an unseated unit are interleaved.
        for (index, kind, seat, sibling) in [
            (0, 1, 0xffff, u32::MAX),
            (1, 0, 0, 0x8000_0002),
            (2, 6, 2, 0x8000_0003),
            (3, 0, 0xffff, 0x8000_0004),
            (4, 1, 3, u32::MAX),
        ] {
            let body = BODIES + 0x200 * index;
            put(&mut ram, OBJECT_SLOTS + 12 * index + 8, body);
            put(&mut ram, body + NEXT_SIBLING, sibling);
            put(&mut ram, body + BODY_UNIT_SEAT, seat);
            ram.bytes[(body + OBJECT_TYPE) as usize] = kind;
        }
        put(&mut ram, BODIES + FIRST_CHILD, first);

        let mut native = native_memory(&ram, &regions);
        let mut cpu = Cpu {
            eip: RIDERS,
            ..Cpu::default()
        };
        cpu.gpr[1] = unit;
        run_retail(&mut code, &mut ram, &mut cpu);
        assert_eq!(
            run_rust(&mut native, VEHICLE_RIDERS_EVALUATOR, &[unit]),
            cpu.gpr[0],
            "{name}"
        );
        compare(&native, &ram, &regions, name);
    }
}
