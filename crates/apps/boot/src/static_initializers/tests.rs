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
            through_xmm: false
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
    let mut remaining: BTreeSet<_> = entries().collect();
    let mut counts = [0; 2];
    // Walk the actual callback table in order, not the layout of .text.
    for slot in (0x4612b8..=0x461804).step_by(4) {
        let entry = image.xbe.read_u32(slot).unwrap();
        if !remaining.remove(&entry) {
            continue;
        }
        let copy = CopyWord::bind(image.xbe.bytes_at(entry, 17).unwrap()).unwrap();
        counts[copy.through_xmm as usize] += 1;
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
    assert_eq!(counts, [78, 197]);
    let mut actual = vec![0; SIZE as usize];
    mem.read_bytes(0, &mut actual, 1).unwrap();
    assert!(actual == ram.bytes);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn only_the_static_copies_leave_the_shared_image() {
    let image = Image::require();
    let mut plan = crate::registration::lift_replaced();
    plan.entries
        .retain(|entry, _| image.analysis.functions.contains_key(entry));
    plan.declared
        .retain(|entry, _| image.analysis.functions.contains_key(entry));
    let after = plan.keep(image.xbe, image.analysis);
    let roots: Vec<_> = entries().map(|addr| plan.entries[&addr].clone()).collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &[]).unwrap();
    assert!(entries().all(|addr| dispatch.override_name(addr).is_none()));
    install(&mut dispatch, image.xbe, &roots).unwrap();
    for entry in entries() {
        assert_eq!(dispatch.override_name(entry), Some(NAME));
        assert!(dispatch.is_context_only(entry));
        assert_eq!(plan.entries.remove(&entry).unwrap().feature, FEATURE);
    }
    let before = plan.keep(image.xbe, image.analysis);
    let lifted = |keep| {
        emit::lifted_entries(image.analysis, Some(keep))
            .into_iter()
            .collect::<BTreeSet<_>>()
    };
    let (old, new) = (lifted(&before), lifted(&after));
    let removed: BTreeSet<_> = old.difference(&new).copied().collect();
    assert_eq!(removed, entries().collect());
    assert!(new.is_subset(&old));
    let bytes: u32 = removed.iter().map(|entry| after.dropped[entry].bytes).sum();
    assert_eq!(bytes, 78 * 11 + 197 * 17);
    eprintln!(
        "static copies: {} -> {} lifted functions, {} guest bytes removed",
        old.len(),
        new.len(),
        bytes
    );
}
