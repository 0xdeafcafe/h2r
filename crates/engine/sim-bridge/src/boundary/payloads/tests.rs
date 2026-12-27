use runtime::{CpuAbi, Guest, guest::Permissions};

const BASE: u32 = 0x80_0000;
const SP: u32 = BASE + 0x1000;
const SIZE: u32 = BASE + 0x2000;
const DATA: u32 = BASE + 0x1_0000;
const PACKED: u32 = BASE + 0x4_0000;
const BACK: u32 = BASE + 0x8_0000;
const RETURN: u32 = 0x1234_5678;

/// Calls the registered site: its AL, the size word and how far ESP moved.
fn call(g: &mut Guest, entry: u32, edi: u32, args: &[u32]) -> (bool, u32, u32) {
    let site = super::super::SITES.iter().find(|site| site.entry == entry).unwrap();
    g.set_u32(SIZE, 0xdead).unwrap();
    g.set_u32(SP, RETURN).unwrap();
    for (at, arg) in (SP + 4..).step_by(4).zip(args) {
        g.set_u32(at, *arg).unwrap();
    }
    let mut cpu = CpuAbi { eip: entry, esp: SP, eax: 0xffff_ff55, ebx: 1, esi: 2, ebp: 3, edi, ..CpuAbi::default() };
    (site.run)(entry, &mut cpu, g).unwrap();
    assert_eq!((cpu.ebx, cpu.esi, cpu.ebp, cpu.edi), (1, 2, 3, edi));
    assert_eq!(cpu.eax >> 8, 0xff_ffff);
    (cpu.eax & 0xff == 1, g.u32(SIZE).unwrap(), cpu.esp - SP)
}

#[test]
fn a_payload_goes_through_guest_memory_and_back() {
    let mut g = Guest::new();
    g.map_zeroed(BASE, 0x10_0000, Permissions::RW).unwrap();
    let data = b"Slayer on Lockout. ".repeat(500);
    let length = data.len() as u32;
    g.write_bytes(DATA, &data, 1).unwrap();

    let (ok, size, popped) = call(&mut g, 0x0019_95a0, length, &[DATA, PACKED, SIZE, 0x4_0000, 9]);
    assert!(ok && size < length);
    assert_eq!(popped, 24);

    let (ok, unpacked, popped) = call(&mut g, 0x0019_9740, 0, &[PACKED, size, BACK, SIZE]);
    assert!(ok);
    assert_eq!((unpacked, popped), (length, 20));
    let mut back = vec![0; data.len()];
    g.read_bytes(BACK, &mut back, 1).unwrap();
    assert!(back == data);

    // Too little room, then half a stream. Neither reports a size.
    assert_eq!(call(&mut g, 0x0019_95a0, length, &[DATA, PACKED, SIZE, size - 1, 9]), (false, 0xdead, 24));
    assert_eq!(call(&mut g, 0x0019_9740, 0, &[PACKED, size / 2, BACK, SIZE]), (false, 0xdead, 20));
}
