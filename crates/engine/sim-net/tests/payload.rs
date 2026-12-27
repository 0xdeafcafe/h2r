//! Payloads against the game's own zlib, `compress3` (`0x2cb510`) and
//! `uncompress2` (`0x2cb5b0`), on the interpreter. Needs `H2_XBE`.

use ir::Gpr;
use ir::interp::{Cpu, FlatMemory};
use lifted::code::step;
use lifted::image::Image;
use sim_net::payload::Payload;

const COMPRESS: u32 = 0x002c_b510;
const UNCOMPRESS: u32 = 0x002c_b5b0;
// Addresses with no code: the test answers calls to them.
const ALLOC: u32 = 0xf000_0000;
const FREE: u32 = 0xf000_0010;
const DONE: u32 = 0xf000_0020;

const STACK: u32 = 0x0100_0000;
const SIZE: u32 = 0x0100_1000;
const SOURCE: u32 = 0x0110_0000;
const TARGET: u32 = 0x0140_0000;
const HEAP: u32 = 0x0170_0000;
const END: u32 = 0x0190_0000;
const ROOM: u32 = 0x0010_0000;

/// Runs the original and gives its status and what it wrote.
fn original(entry: u32, source: &[u8], args: &[u32], set: impl FnOnce(&mut Cpu)) -> (u32, Vec<u8>) {
    let image = Image::require();
    let mut code = image.original();
    let mut mem: FlatMemory = image.fixture_ram(STACK - 0x1_0000..END);
    assert!(mem.load(SOURCE, source));
    assert!(mem.load(SIZE, &ROOM.to_le_bytes()));
    let words: Vec<u8> = [DONE].iter().chain(args).flat_map(|w| w.to_le_bytes()).collect();
    assert!(mem.load(STACK, &words));
    let mut cpu = Cpu { eip: entry, ..Cpu::default() };
    cpu.set_reg(Gpr::Esp, STACK);
    set(&mut cpu);
    let mut heap = HEAP;
    for _ in 0..200_000_000u64 {
        let esp = cpu.reg(Gpr::Esp);
        let pops = match cpu.eip {
            DONE => {
                let size = mem.read_u32(SIZE).unwrap() as usize;
                let at = TARGET as usize;
                return (cpu.reg(Gpr::Eax), mem.bytes[at..at + size].to_vec());
            }
            ALLOC => {
                let items = mem.read_u32(esp + 8).unwrap();
                let size = mem.read_u32(esp + 12).unwrap();
                cpu.set_reg(Gpr::Eax, heap);
                heap += (items * size).next_multiple_of(16);
                assert!(heap <= END);
                12
            }
            FREE => 8,
            _ => {
                step(&mut code, &mut cpu, &mut mem).unwrap();
                continue;
            }
        };
        cpu.eip = mem.read_u32(esp).unwrap();
        cpu.set_reg(Gpr::Esp, esp + 4 + pops);
    }
    panic!("the original did not return");
}

fn samples() -> Vec<Vec<u8>> {
    let text = b"Slayer on Lockout. ".repeat(400);
    let mixed = (0..20_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 27) as u8).collect();
    vec![b"halo".to_vec(), text, mixed, vec![0; 30_000]]
}

#[test]
#[ignore = "needs H2_XBE"]
fn the_original_unpacks_ours() {
    for data in samples() {
        for level in [3, 9] {
            let packed = Payload::pack(&data, level, ROOM as usize).unwrap();
            let (status, unpacked) = original(UNCOMPRESS, &packed, &[ALLOC, FREE, 0], |cpu| {
                cpu.set_reg(Gpr::Eax, SOURCE + 4);
                cpu.set_reg(Gpr::Ecx, packed.len() as u32);
                cpu.set_reg(Gpr::Edx, TARGET);
                cpu.set_reg(Gpr::Edi, SIZE);
            });
            assert_eq!(status, 0);
            assert!(unpacked == data, "{} bytes at level {level}", data.len());
        }
    }
}

#[test]
#[ignore = "needs H2_XBE"]
fn we_unpack_the_originals() {
    for data in samples() {
        for level in [3, 9] {
            let (status, stream) = original(COMPRESS, &data, &[SIZE, level, ALLOC, FREE, 0], |cpu| {
                cpu.set_reg(Gpr::Eax, SOURCE);
                cpu.set_reg(Gpr::Ecx, data.len() as u32);
                cpu.set_reg(Gpr::Edx, TARGET);
            });
            assert_eq!(status, 0);
            let mut packed = (data.len() as u32).to_be_bytes().to_vec();
            packed.extend(stream);
            assert!(Payload::new(&packed).unpack().unwrap() == data);
            let ours = Payload::pack(&data, level, ROOM as usize).unwrap();
            println!("{} bytes, level {level}: original {}, ours {}", data.len(), packed.len(), ours.len());
        }
    }
}
