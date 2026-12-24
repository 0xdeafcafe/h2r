use super::*;
use guest_layout::entry::{self, Regs, Step};
use guest_layout::memory::FlatMemory;
use lifted::image::{Image, Rng};
use runtime::CpuAbi;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
/// The frames below the entry, dead at the return.
const DEAD: u32 = STACK - 0x2_0000;
const EXIT: u32 = 0xffff_fffc;
const T: u32 = 0x0060_0000;
const ALTERNATE_DATA: u32 = 0x0061_0000;
const RECORD_DATA: u32 = 0x0061_2000;
const ARENA: u32 = 0x0062_0000;

#[test]
fn every_registrar_has_its_table_and_every_stored_address_is_listed() {
    let agents: BTreeSet<u32> = GROUP_OPS
        .iter()
        .filter_map(|op| match *op {
            Op::Agent(at) if at != STANDARD => Some(at),
            _ => None,
        })
        .collect();
    assert_eq!(agents, REGISTRARS.iter().map(|r| r.0).collect());
    let stored = stored_addresses();
    for address in [
        0x17_5f40, 0x2d_aec0, 0x2e_e390, 0x2f_09b0, 0x2f_23c0, 0x2f_40e0,
    ] {
        assert!(stored.contains(&address), "{address:#x}");
    }
    assert_eq!(stored.len(), 126);
    assert!(!stored.contains(&ENTRY));
}

fn get(m: &[u8], at: u32) -> u32 {
    u32::from_le_bytes(m[at as usize..][..4].try_into().unwrap())
}

fn put(m: &mut [u8], at: u32, v: u32) {
    m[at as usize..][..4].copy_from_slice(&v.to_le_bytes());
}

/// The growth, as both sides see it: a new block, twice the count.
fn grow(m: &mut [u8], array: u32, stride: u32, next: &mut u32) {
    let (data, count) = (get(m, array), get(m, array + 4));
    let cap = (count * 2).max(1);
    let block = *next;
    *next += (cap * stride + 15) & !15;
    m.copy_within(
        data as usize..(data + count * stride) as usize,
        block as usize,
    );
    put(m, array, block);
    put(m, array + 8, cap);
}

/// A dispatcher with junk tables, earlier alternates and registrations (some
/// the island makes again), and arrays with little or no room.
fn world(r: &mut Rng, m: &mut [u8]) {
    for at in (T..T + 0x4da8).step_by(4) {
        put(m, at, r.u32());
    }
    m[(T + REGISTERED) as usize] = r.below(2) as u8;
    m[(T + WARN) as usize] = r.below(2) as u8;
    m[DEBUG as usize] = r.below(2) as u8;

    // Extra alternates use types no island pair names as a primary, so the
    // alternate chains stay acyclic.
    let alternates = r.below(6);
    for i in 0..alternates {
        let (a, b) = if r.below(2) == 0 {
            STANDARD_ALTERNATES[r.below(12) as usize]
        } else {
            (0x19 + r.below(7), r.below(4))
        };
        put(m, ALTERNATE_DATA + 8 * i, a);
        put(m, ALTERNATE_DATA + 8 * i + 4, b);
    }
    let records = r.below(6);
    for i in 0..records {
        let at = RECORD_DATA + RECORD_BYTES * i;
        for word in 0..7 {
            put(m, at + 4 * word, r.u32());
        }
        let ty = |r: &mut Rng| {
            if r.below(4) == 0 {
                WILDCARD
            } else {
                r.below(24)
            }
        };
        put(m, at, ty(r));
        put(m, at + 4, ty(r));
    }
    for (array, data, count) in [
        (ALTERNATES, ALTERNATE_DATA, alternates),
        (RECORDS, RECORD_DATA, records),
    ] {
        put(m, T + array, data);
        put(m, T + array + 4, count);
        let room = count + r.below(3);
        put(m, T + array + 8, room | (r.below(2) as u32) << 31);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_registrations_match_retail_byte_for_byte() {
    let image = Image::require();
    let mut code = image.original();
    let mut base = image.ram.clone();
    base.bytes.truncate(RAM);
    base.bytes.resize(RAM, 0);
    let mut grown = 0;
    for seed in 0..64u64 {
        let mut r = Rng(0x001c_3a40_0000 + seed);
        let mut ram = base.clone();
        world(&mut r, &mut ram.bytes);
        put(&mut ram.bytes, STACK, EXIT);

        let native = Arc::new(Mutex::new(FlatMemory {
            base: 0,
            bytes: ram.bytes.clone(),
        }));
        let cx = Cx::new(
            Arc::clone(&native),
            Regs {
                esi: T,
                esp: STACK,
                ..Default::default()
            },
        );
        let mut run = entry(cx.clone());
        let (mut native_grows, mut next) = (Vec::new(), ARENA);
        let ret = loop {
            match entry::poll(&mut run, &cx) {
                Step::Done(ret) => break ret.unwrap(),
                Step::Call(call) => {
                    assert_eq!(call.target, GROW);
                    native_grows.push((call.args[0], call.args[1]));
                    grow(
                        &mut native.lock().unwrap().bytes,
                        call.args[0],
                        call.args[1],
                        &mut next,
                    );
                    entry::resume(&cx, Regs::default());
                }
            }
        };
        assert_eq!(ret.pop, 0);

        let mut cpu = lifted::cpu::to_interp(&CpuAbi {
            eip: ENTRY,
            esp: STACK,
            esi: T,
            eflags: 2,
            ..CpuAbi::default()
        });
        let (mut lifted_grows, mut next) = (Vec::new(), ARENA);
        loop {
            lifted::code::run_until(&mut code, &mut cpu, &mut ram, 50_000_000, |c| {
                c.eip == EXIT || c.eip == GROW
            })
            .unwrap();
            if cpu.eip == EXIT {
                break;
            }
            let sp = lifted::cpu::from_interp(&cpu).esp;
            let (array, stride) = (get(&ram.bytes, sp + 4), get(&ram.bytes, sp + 8));
            lifted_grows.push((array, stride));
            grow(&mut ram.bytes, array, stride, &mut next);
            // Return from the cdecl stub.
            let mut abi = lifted::cpu::from_interp(&cpu);
            abi.eip = get(&ram.bytes, sp);
            abi.esp = sp + 4;
            cpu = lifted::cpu::to_interp(&abi);
        }
        let out = lifted::cpu::from_interp(&cpu);
        assert_eq!((out.esp, out.esi), (STACK + 4, T), "seed {seed}");
        assert_eq!(native_grows, lifted_grows, "seed {seed}: the growths");
        grown += lifted_grows.len();

        let native = native.lock().unwrap();
        let differs = (0..RAM)
            .filter(|&at| !(DEAD as usize..STACK as usize + 4).contains(&at))
            .find(|&at| native.bytes[at] != ram.bytes[at]);
        assert_eq!(differs, None, "seed {seed}: first differing address");
    }
    assert!(grown >= 64, "{grown} growths");
}
