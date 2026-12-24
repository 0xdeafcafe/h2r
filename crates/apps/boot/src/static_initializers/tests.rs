use super::*;
use lifted::image::Image;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

#[test]
fn copies_have_distinct_entries_and_require_the_whole_body() {
    let list: BTreeSet<_> = entries().collect();
    assert_eq!(list.len(), 275);
    assert_eq!(entries().count(), list.len());
    let mut body = [0xa1, 1, 0, 0, 0, 0xa3, 2, 0, 0, 0, 0xc3];
    assert_eq!(
        CopyWord::bind(&body),
        Some(CopyWord {
            source: 1,
            destination: 2,
            via: Via::Eax
        })
    );
    assert!(CopyWord::bind(&body[..10]).is_none());
    body[10] = 0xc2;
    assert!(CopyWord::bind(&body).is_none());
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn static_copies_leave_the_retail_registers_and_memory() {
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    const SP: u32 = 0x610000;
    const STOP: u32 = 0xffff_fffc;
    const SIZE: u32 = SP + 4096;
    assert_eq!(ram.base, 0);
    ram.bytes.resize(SIZE as usize, 0);
    assert!(ram.load(SP, &STOP.to_le_bytes()));
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut remaining: BTreeSet<_> = entries().chain(DIRECT_SOUND).collect();
    let mut counts = [0; 3];
    // Walk the actual callback table in order, not the layout of .text.
    for slot in CRT_SLOTS.step_by(4) {
        let entry = image.xbe.read_u32(slot).unwrap();
        if !remaining.remove(&entry) {
            continue;
        }
        let copy = CopyWord::bind(image.xbe.bytes_at(entry, 17).unwrap()).unwrap();
        assert_eq!(copy.via == Via::Immediate, DIRECT_SOUND.contains(&entry));
        counts[copy.via as usize] += 1;
        // A second pass uses live bits that differ from the disc constant.
        for value in [
            image.ram.read_u32(copy.source).unwrap(),
            0xff80_0001 ^ entry,
        ] {
            mem.set_u32(copy.source, value).unwrap();
            assert!(ram.load(copy.source, &value.to_le_bytes()));
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: !value,
                eflags: 0xad7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 3, |c| c.eip == STOP)
                .unwrap();
            let ret = copy.run(&mut cpu, &mut mem).unwrap();
            assert_eq!(ret, TransferAbi::ret(STOP), "{entry:#x}");
            cpu.eip = ret.target_pc;
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x}");
            assert_eq!(
                mem.u32(copy.destination).unwrap(),
                ram.read_u32(copy.destination).unwrap(),
                "{entry:#x}"
            );
        }
    }
    assert!(remaining.is_empty(), "not in CRT table: {remaining:x?}");
    assert_eq!(counts, [78, 197, 4]);
    let mut actual = vec![0; SIZE as usize];
    mem.read_bytes(0, &mut actual, 1).unwrap();
    assert!(actual == ram.bytes);
}
