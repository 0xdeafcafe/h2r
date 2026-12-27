use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.len(), 51);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 5377);
    let mut resumes = BTreeSet::new();
    for s in &SITES {
        let end = s.entry + s.len as u32;
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < end, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    let targets: Vec<_> = targets().collect();
    assert_eq!(targets.len(), targets.iter().collect::<BTreeSet<_>>().len());
    assert!(targets.iter().all(|&t| entries().all(|e| e != t)));
}

#[test]
fn a_fault_leaves_the_flags_retail_would() {
    // `dec dword [esp+4]` on a read only count: the increments have run.
    let mut mem = Guest::new();
    mem.map_zeroed(SP, 4096, Permissions::READ).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        edx: 0x1000,
        ..CpuAbi::default()
    };
    let site = SITES.iter().find(|s| s.entry == 0x22_d28d).unwrap();
    let pc = site.resumes[0];
    assert!(matches!(
        run(site, pc, &mut cpu, &mut mem),
        Err(Trap::Memory(fault)) if fault.addr == SP + 4
    ));
    assert_eq!((cpu.edx, cpu.esp), (0x1002, SP));
}

const BLOCK: u32 = 0x60_0000;
const VTABLE: u32 = 0x60_0100;
const OBJECT: u32 = 0x60_0200;
const VARIANT: u32 = 0x60_0500;
const RECT: u32 = 0x60_0600;
const COLORS: u32 = 0x60_0640;
const XFORM: u32 = 0x60_0680;
const GAME: u32 = 0x60_06c0;
const STATS: u32 = 0x60_0800;
const PLAYERS: u32 = 0x60_0a00;
const TABLE: u32 = 0x60_0b00;
/// A UI string with room to grow.
const STRING: u32 = 0x60_2000;
/// The strings of the named spellings.
const SPELLINGS: u32 = 0x60_4000;
const OUT: u32 = 0x60_5000;
const SP: u32 = 0x61_f000;
const HEAP: (u32, u32) = (0x60_0000, 0x2_0000);
const STUBS: u32 = 0x70_0000;
const INITIALIZE: u32 = STUBS + 0x10;
const TEXT: u32 = STUBS + 0x20;
const HANDLER: u32 = STUBS + 0x30;
/// Virtual methods and the placeholder handler, with the bytes each pops.
const INDIRECT: [(u32, u32); 3] = [(INITIALIZE, 4), (TEXT, 0), (HANDLER, 8)];
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
/// The switches' jump tables, which the bodies read from their own code.
const JUMP_TABLES: [(u32, usize); 2] = [(0x22_d4db, 10 * 4), (0x22_de60, (25 + 16) * 4)];
/// Constants and tables kept from the image, then scratch pages.
const IMAGE: [(u32, u32); 4] = [
    (0x44_5000, 0x1000),
    (0x44_a000, 0x1000),
    (0x45_d000, 0x2000),
    (0x47_0000, 0x1000),
];
const DATA: [(u32, u32); 7] = [
    (0x46_e000, 0x1000),
    (0x4b_9000, 0x1000),
    (0x4e_6000, 0x3000),
    (0x51_0000, 0x1000),
    (0x51_e000, 0x2000),
    (0x54_d000, 0x1_0000),
    HEAP,
];

/// Every stand-in callee and the bytes of arguments it pops.
fn callees() -> impl Iterator<Item = (u32, u32)> {
    CALLEES.into_iter().chain(INDIRECT)
}

type Writes = Vec<(u32, Vec<u8>)>;

fn dwords(writes: &mut Writes, at: u32, values: &[u32]) {
    writes.push((at, values.iter().flat_map(|v| v.to_le_bytes()).collect()));
}

fn units(text: &[u16]) -> Vec<u8> {
    text.iter()
        .chain(&[0])
        .flat_map(|u| u.to_le_bytes())
        .collect()
}

/// Sets what a callee leaves in the registers and returns what it writes.
/// `args` is the address of its first stack argument.
fn answer(
    target: u32,
    k: u32,
    n: u32,
    cpu: &mut CpuAbi,
    args: u32,
    read: &dyn Fn(u32) -> u32,
) -> Writes {
    let mix = (k.wrapping_mul(31) ^ n.wrapping_mul(7) ^ target).wrapping_mul(0x9e37_79b9) >> 24;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    let arg = |i: u32| read(args + 4 * i);
    let string = |at: u32| -> Vec<u16> {
        (0..0x400)
            .map(|i| read(at + 2 * i) as u16)
            .take_while(|&u| u != 0)
            .collect()
    };
    let mut writes = Writes::new();
    cpu.eax = match target {
        0x32_0870 => string(arg(0)).len() as u32,
        0x32_1ce4 => {
            let (a, b, count) = (string(arg(0)), string(arg(1)), arg(2) as usize);
            u32::from(a.iter().take(count).ne(b.iter().take(count)))
        }
        0x32_07ed => {
            let mut text = string(arg(1));
            text.truncate(arg(2) as usize);
            writes.push((arg(0), units(&text)));
            arg(0)
        }
        0x32_0890 => {
            let count = arg(2);
            if count <= 0x800 {
                let bytes = (0..count)
                    .map(|i| read(arg(1) + i) as u8)
                    .collect::<Vec<_>>();
                writes.push((arg(0), bytes));
            }
            arg(0)
        }
        // Bounded copy of ECX's string to EDI.
        0x13_fac0 => {
            let mut text = string(cpu.ecx);
            text.truncate((cpu.esi as usize).saturating_sub(1));
            writes.push((cpu.edi, units(&text)));
            mix
        }
        // The placeholder's replacement.
        HANDLER => {
            let length = pick(&[0, 1, 2, 3, 9]) as usize;
            writes.push((arg(1), units(&vec![0x61 + (mix % 5) as u16; length])));
            mix
        }
        INITIALIZE => mix,
        TEXT => {
            // `0x22d108` passes the text straight to `wcslen`, so it gets an
            // empty string rather than none.
            let none = if read(args - 4) == 0x22_d117 {
                STRING + 0x800
            } else {
                0
            };
            pick(&[none, STRING, STRING, STRING])
        }
        0x08_cc20 => {
            writes.push((cpu.esi, units(&[0x78])));
            mix
        }
        0x13_fc90 => {
            writes.push((cpu.ecx, units(&[0x79])));
            mix
        }
        0x14_0420 => pick(&[0, 1, 0x100]),
        0x14_8350 => pick(&[0, OBJECT, OBJECT]),
        0x06_49c0 => pick(&[0, VARIANT, VARIANT]),
        0x06_4a10 => pick(&[0, 1, 2, 3, 4, 0xffff, 0x1_0002]),
        0x19_989d => pick(&[0, 1, 2, 3, 4, 5, 6, 7]),
        0x19_9ef8 | 0x19_9ebc => pick(&[u32::MAX, 0, 1, 8, 16, 17]),
        0x05_9590 | 0x06_4b00 | 0x06_41f0 => pick(&[u32::MAX, 0, 30]),
        0x19_ac53 => pick(&[0xffff, 1, 0x1_ffff]),
        0x14_8d61 | 0x16_bae0 | 0x19_aaa5 => pick(&[0, OBJECT]),
        0x12_2dd0 => {
            cpu.xmm[0][..4].copy_from_slice(
                &pick(&[
                    0,
                    0x3f00_0000,
                    0x3f80_0000,
                    0xbf00_0000,
                    0x7fc0_0000,
                    0x7f00_0000,
                ])
                .to_le_bytes(),
            );
            mix
        }
        0x19_a84e => {
            dwords(&mut writes, arg(0), &[pick(&[u32::MAX, 0, 5, 7])]);
            dwords(&mut writes, arg(1), &[pick(&[3, u32::MAX, 0, 5])]);
            pick(&[0, 1, 1])
        }
        0x19_c1f0 | 0x19_c5f0 | 0x2a_fd10 | 0x2a_fd40 | 0x2a_fd70 => pick(&[0, OUT, OUT]),
        0x06_48b0 => {
            let value = |i: u32| (mix + i).wrapping_mul(0x0012_3457);
            let buffer: Vec<u32> = (0..8).map(value).collect();
            dwords(&mut writes, cpu.edx, &buffer);
            for i in 0..3 {
                let v = if mix % 3 == 0 { 0 } else { value(i + 8) };
                dwords(&mut writes, arg(i), &[v]);
            }
            pick(&[0, 1, 1, 1])
        }
        0x14_de70 => pick(&[u32::MAX, 0, 1, 2, 3, 0x1_0001]),
        0x14_887e => {
            let flag = pick(&[1, 2, 3]);
            dwords(&mut writes, cpu.eax, &[flag, mix & 1, mix & 2]);
            pick(&[0, OBJECT])
        }
        0x14_8956 => pick(&[0, OBJECT]),
        0x14_896e => {
            dwords(&mut writes, cpu.eax, &[mix & 1, mix & 2]);
            let level = (k / 3 + n) % 5;
            dwords(
                &mut writes,
                arg(0),
                &[mix & 4, mix & 8, 0, 0, 0, 0, 0, level],
            );
            mix
        }
        0x18_ffc3 => {
            let level = (k / 3 + n) % 5;
            dwords(
                &mut writes,
                cpu.ecx,
                &[mix & 4, mix & 8, 0, 0, 0, 0, 0, level],
            );
            pick(&[0, 1, 1])
        }
        0x1a_33c4 => {
            dwords(&mut writes, arg(4), &[pick(&[0, 5, 9])]);
            mix
        }
        // Transforms the rectangle at EAX.
        0x23_60c3 => {
            let value = |i: u32| {
                let values = [-40000.0, -3.5, -0.0, 0.5, 12.75, 640.0, 1e9_f32, f32::NAN];
                values[((mix + i * 3 + k) % 8) as usize].to_bits()
            };
            dwords(&mut writes, cpu.eax, &[value(0), value(1), value(2)]);
            mix
        }
        0x19_44c0 | 0x19_4540 | 0x19_a902 | 0x13_ee20 => pick(&[0, 1, 0x100]),
        // Signed results for the countdown's divide.
        0x19_a8d0 => pick(&[0, 59, 61, 3599, u32::MAX, 0x8000_0000, 0x7fff_ffff]),
        _ => mix.wrapping_mul(0x0101_0101),
    };
    writes
}

/// The retail unit a placeholder parser is asked for.
fn unit(entry: u32, k: u32) -> u32 {
    if entry == 0x22_dcbc {
        // The table holds nulls for units 16 to 23, which others parse.
        let index = k % 17;
        return 0xe446 + if index == 16 { 24 } else { index };
    }
    let (first, count) = match entry {
        0x22_d68f => (0xe40f, 5),
        0x22_d6ee => (0xe429, 5),
        0x22_d85f => (0xe416, 27),
        0x22_d9e0 => (0xe422, 2),
        0x22_da0d => (0xe458, 2),
        0x22_dc68 => (0xe433, 19),
        0x22_df04 => (0xe455, 4),
        0x22_e148 => (0xe43e, 2),
        0x22_e1ed => (0xe459, 3),
        _ => (0xe000, 0x100),
    };
    first + k % count
}

/// The strings, structures and globals of case `k`.
fn world(entry: u32, k: u32, names: &[u16], put: &mut dyn FnMut(u32, &[u8])) {
    let mut word = |at: u32, value: u32| put(at, &value.to_le_bytes());

    if entry == 0x22_d9b4 {
        word(0x46_eeb6, k % 3);
    }

    // The handlers become the stand-in, or nothing.
    for i in 0..131 {
        let handler = if (i + k) % 7 == 0 { 0 } else { HANDLER };
        word(0x47_0204 + 12 * i + 4, handler);
    }
    for i in 0..18 {
        word(0x44_a3f0 + 8 * i, SPELLINGS + 0x20 * i);
    }

    word(BLOCK, VTABLE);
    word(VTABLE + 4, INITIALIZE);
    word(VTABLE + 8, TEXT);
    word(BLOCK + 4, k);
    word(BLOCK + 0x14, k % 8 | (k % 3) << 16);
    word(BLOCK + 0x18, k);
    word(BLOCK + 0x1c, 2);
    word(
        BLOCK + 0x20,
        [1.0_f32, 0.5, 0.0, 3.0][(k % 4) as usize].to_bits(),
    );
    word(BLOCK + 0x28, 10 | 20 << 16);
    word(BLOCK + 0x2c, 30 | 40 << 16);
    word(BLOCK + 0x38, [0, 1, 3, u32::MAX][(k / 2 % 4) as usize]);
    let cursor = [0xffff, 0, 2, 0x3fe, 0x500][(k / 3 % 5) as usize];
    let limit = [0, 3, 0x3ff, 0x501][(k / 5 % 4) as usize];
    word(BLOCK + 0x3c, cursor | limit << 16);
    word(BLOCK + 0x40, [0, 1, 1000, 1001][(k % 4) as usize]);

    word(OBJECT + 8, k);
    word(OBJECT + 0x48, [0x20, 0xffff, 0][(k % 3) as usize] | 7 << 16);
    word(OBJECT + 0x14c, k);
    word(VARIANT + 0x44, k % 12);
    word(VARIANT + 0x48, k / 3);
    word(0x54_e4a0 + 0x44, k / 2 % 11);
    word(0x54_e4a0 + 0x48, k);

    let (top, left) = (k % 3 * 5, k % 5);
    let bottom = if k % 11 == 0 { top } else { 480 };
    let right = if k % 13 == 0 { left } else { 640 };
    word(RECT, top | left << 16);
    word(RECT + 4, bottom | right << 16);
    for i in 0..4 {
        word(COLORS + 4 * i, (0.25 * i as f32).to_bits());
    }

    word(0x4e_6948, GAME);
    word(GAME + 8, 1 + k % 2);
    word(0x51_0c4c, STATS);
    word(STATS + 0x1b0, k);
    word(STATS + 0x1b8, if k % 3 == 0 { u32::MAX } else { k });
    word(0x4e_8c24, PLAYERS);
    word(PLAYERS + 0x44, TABLE);
    for i in 0..4 {
        let profile = if (k + i) % 5 == 0 { u32::MAX } else { i };
        word(TABLE + 0x21c * i + 0x24, profile);
        // A bindings record: 16 button numbers, then the stick layout.
        for offset in (0..16).step_by(4) {
            let bytes = (0..4).fold(0, |all, b| all | ((k + i + offset + b) % 18) << (8 * b));
            word(0x51_ea18 + 0x1c * i + offset, bytes);
        }
        let layout = if (k + i) % 2 == 0 { 7 } else { 3 };
        word(0x51_ea18 + 0x1c * i + 12, layout << 24 | 0x0f_0e02);
        word(0x51_ea18 + 0x1c * i + 16, (k / 2 + i) % 5);
    }
    word(0x51_055d, k % 2);
    word(0x51_ec04, k % 3 % 2);
    word(
        0x54_d5b8,
        [0, 0xa6, 0x14d, 0x1f3, u32::MAX][(k % 5) as usize],
    );
    word(0x54_e7c0, if k % 4 == 0 { u32::MAX } else { 1 });
    word(0x54_e7c4, if k % 5 == 0 { u32::MAX } else { 2 });
    word(0x55_cae4, 1 + k % 16);

    for i in 0..18 {
        put(SPELLINGS + 0x20 * i, &units(&[0x3c, 0x41 + i as u16]));
    }
    // A string of plain units, placeholders and named spellings.
    let mut text = Vec::new();
    for i in 0..k % 5 {
        match (k / 5 + i) % 4 {
            0 => text.push(0x62),
            1 => text.push(names[((k + i * 17) % 131) as usize]),
            2 => text.extend([0x3c, 0x41 + ((k / 4 + i) % 18) as u16]),
            _ => text.push(if i % 2 == 0 { 0xe0ff } else { 0xf900 }),
        }
    }
    if entry == 0x22_d28d && k % 7 == 0 {
        text.clear();
    }
    // An emptied placeholder lets the expansion walk past the terminator.
    put(STRING, &[0; 0x1000]);
    put(SP - 0x2000, &[0; 0x2000]);
    put(STRING, &units(&text));
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 7] {
    let scale = [1.0_f32, 0.0, 0.75, -2.0][(k % 4) as usize].to_bits();
    let limit = [0, 1, 4, 64, u32::MAX][(k / 2 % 5) as usize];
    let count = k / 3 % 6;
    match entry {
        0x22_cc8e => {
            cpu.ecx = BLOCK;
            [0; 7]
        }
        0x22_cd0a => {
            cpu.ebx = BLOCK;
            [k, k + 1, COLORS, k + 2, k + 3, k + 4, k + 5]
        }
        0x22_cd48 => {
            cpu.ebx = BLOCK;
            let clip = if k % 2 == 0 { 0 } else { RECT };
            [RECT, clip, scale, scale, COLORS, 0, 0]
        }
        0x22_d0e3 => {
            cpu.ebx = BLOCK;
            [RECT, scale, XFORM, count, OUT, 0, 0]
        }
        0x22_d108 => {
            cpu.eax = BLOCK;
            [RECT, scale, XFORM, OUT, 0, 0, 0]
        }
        0x22_d13d => {
            cpu.ebx = BLOCK;
            [RECT, scale, XFORM, count, OUT + 0x20, OUT, 0]
        }
        0x22_d28d => {
            cpu.edx = STRING;
            let count = if k % 9 == 0 { u32::MAX } else { limit.min(64) };
            [count, 0, 0, 0, 0, 0, 0]
        }
        0x22_d2b7 => [STRING, 0, 0, 0, 0, 0, 0],
        0x22_d2ee => [STRING, limit, 0, 0, 0, 0, 0],
        _ => [unit(entry, k), OUT, 0, 0, 0, 0, 0],
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_text_display_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP.0..HEAP.0 + HEAP.1);
    let mut mem = Guest::new();
    for (start, len) in IMAGE.into_iter().chain(DATA) {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RWX)
        .unwrap();
    mem.map_zeroed(STUBS, 0x1000, Permissions::RX).unwrap();
    for (start, len) in JUMP_TABLES {
        let table = image.xbe.bytes_at(start, len).unwrap();
        mem.write_bytes(start, table, 1).unwrap();
    }
    let kept: Vec<(u32, Vec<u8>)> = IMAGE
        .into_iter()
        .map(|(start, len)| {
            let bytes = &ram.bytes[start as usize..(start + len) as usize];
            (start, bytes.to_vec())
        })
        .collect();
    let names: Vec<u16> = (0..131)
        .map(|i| ram.read_u32(0x47_0204 + 12 * i).unwrap() as u16)
        .collect();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    for s in &SITES {
        assert!(graph.functions.contains_key(&s.entry), "{:#x}", s.entry);
        assert!(
            graph.interior.get(&s.entry).is_none_or(|&o| o == s.entry),
            "{:#x}",
            s.entry
        );
        let node = &graph.functions[&s.entry];
        if s.entry == 0x22_d9b4 {
            assert!(node.targets.contains(&0x1a_3269));
            assert!(!targets().any(|target| target == 0x1a_3269));
        }
        let body = s.entry..s.entry + s.len as u32;
        for &pc in node.targets.union(&node.refs) {
            assert!(
                body.contains(&pc)
                    || entries().chain(targets()).any(|target| target == pc)
                    || (s.entry == 0x22_d9b4 && pc == 0x1a_3269),
                "{:#x} lost target {pc:#x}",
                s.entry
            );
        }
        let bytes = image.xbe.bytes_at(s.entry, s.len).unwrap();
        // Jump tables sit between bodies, not inside them.
        let returns: Vec<_> = Decoder::with_ip(32, bytes, s.entry.into(), DecoderOptions::NONE)
            .into_iter()
            .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
            .map(|ins| ins.next_ip32())
            .collect();
        if s.entry == 0x22_d9b4 {
            // The first call runs inline. Only the text copy still resumes.
            assert_eq!(returns, [0x22_d9c8, 0x22_d9db]);
            assert_eq!(s.resumes, &returns[1..]);
        } else {
            assert_eq!(returns.as_slice(), s.resumes, "{:#x}", s.entry);
        }
        let entry = s.entry;
        for k in 0..192u32 {
            let case = format!("{entry:#x} case {k}");
            let mut regions = kept.clone();
            regions.extend(DATA.into_iter().map(|(start, len)| {
                let noise = (start..start + len).step_by(4).flat_map(|at| {
                    (at ^ k)
                        .wrapping_mul(0x9e37_79b9)
                        .rotate_left(k)
                        .to_le_bytes()
                });
                (start, noise.collect())
            }));
            let mut put = |at: u32, value: &[u8]| {
                let (start, bytes) = regions
                    .iter_mut()
                    .find(|(start, bytes)| (*start..*start + bytes.len() as u32).contains(&at))
                    .unwrap();
                let offset = (at - *start) as usize;
                bytes[offset..offset + value.len()].copy_from_slice(value);
            };
            world(entry, k, &names, &mut put);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: SP + 0x100,
                eax: k,
                ebx: 0x1111,
                ecx: BLOCK,
                edx: 0x2222,
                esi: 0x3333,
                edi: 0x4444,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            let stack = arguments(entry, k, &mut cpu);
            put(SP, &HARNESS_EXIT.to_le_bytes());
            for (i, argument) in (1..).zip(stack) {
                put(SP + 4 * i, &argument.to_le_bytes());
            }
            for (start, bytes) in &regions {
                assert!(ram.load(*start, bytes));
                rt.memory().write_bytes(*start, bytes, 1).unwrap();
            }
            let calls = Arc::new(Mutex::new(Vec::new()));
            rt.edit_dispatch(|d| {
                for (target, pops) in callees() {
                    let calls = calls.clone();
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        let mut memory = ctx.memory();
                        let mut trace = calls.lock().unwrap();
                        let n = trace.len() as u32;
                        trace.push((target, memory.u32(c.esp)?, *c));
                        let args = c.esp.wrapping_add(4);
                        let writes = answer(target, k, n, c, args, &|at| {
                            memory.u32(at).expect("callee argument")
                        });
                        for (at, value) in writes {
                            memory.write_bytes(at, &value, 1)?;
                        }
                        memory.ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let mut n = 0;
            loop {
                assert!(n <= 4096, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 200_000, |c| {
                    c.eip == HARNESS_EXIT || callees().any(|(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = callees()
                    .find(|&(t, _)| t == at.eip)
                    .unwrap_or_else(|| panic!("{case}: stopped at {:#x}", at.eip));
                let args = at.esp.wrapping_add(4);
                let resume = ram.read_u32(at.esp).unwrap();
                expected_calls.push((target, resume, at));
                at.eip = resume;
                at.esp = args.wrapping_add(pops);
                let writes = answer(target, k, n, &mut at, args, &|from| {
                    ram.read_u32(from).expect("callee argument")
                });
                for (to, value) in writes {
                    assert!(ram.load(to, &value), "{case}: {to:#x}");
                }
                n += 1;
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 100_000,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?} {:?}",
                ctx.event(result.event_id)
            );
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{case}");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, bytes) in &regions {
                let retail = &ram.bytes[*start as usize..*start as usize + bytes.len()];
                crate::callback_abi::assert_memory(&rt.memory(), *start, retail, &case);
            }
        }
    }
}
