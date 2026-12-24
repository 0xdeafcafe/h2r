use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT as STOP};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

const HEAP: u32 = 0x600000;
const DATA: u32 = HEAP + 0x800;
const CLOCK: u32 = HEAP + 0x900;
const ACTOR: u32 = HEAP + 0x1000;
const CLUMP: u32 = HEAP + 0x2000;
const PROP: u32 = HEAP + 0x2400;
const REFERENCE: u32 = HEAP + 0x2600;
const HEADER: u32 = HEAP + 0x2800;
const OBJECT: u32 = HEAP + 0x2a00;
const CONTEXT: u32 = HEAP + 0x3000;
const POS: u32 = HEAP + 0x4000;
const SQUAD: u32 = HEAP + 0x5300;
const ZONE: u32 = HEAP + 0x5500;
const AREA: u32 = HEAP + 0x5600;
const ORDER: u32 = HEAP + 0x5700;
const SCRIPT: u32 = HEAP + 0x5800;
const SCENE: u32 = HEAP + 0x6000;
const COUNT: u32 = HEAP + 0x6400;
const POINT: u32 = HEAP + 0x5000;
const SP: u32 = HEAP + 0x7800;
const HANDLE: u32 = 0xaffe0000;
const PAGES: [u32; 10] = [
    0x44a000, 0x45d000, 0x45e000, 0x470000, 0x4e0000, 0x4e6000, 0x4e8000, 0x4f5000, 0x502000,
    0x510000,
];

fn regions() -> impl Iterator<Item = (u32, u32)> {
    PAGES
        .into_iter()
        .chain([
            0x51e000, 0x468000, 0x4de000, 0x504000, 0x4e3000, 0x440000, 0x43f000, 0x557000,
            0x4e7000, 0x608000, 0x619000, 0x61c000,
        ])
        .map(|a| (a, 0x1000))
        .chain([(HEAP, 0x8000)])
}
fn memory() -> Guest {
    let mut m = Guest::new();
    m.map_zeroed(0x020000, 0x310000, Permissions::RX).unwrap();
    for (base, len) in regions() {
        m.map_zeroed(base, len, Permissions::RW).unwrap();
    }
    m
}

fn start(m: &mut Guest, entry: u32, v: u32) -> CpuAbi {
    for (base, len) in regions() {
        m.write_bytes(base, &[0; 0x8000][..len as usize], 1)
            .unwrap()
    }
    let s = SP + 4 * (v & 1);
    let mut c = CpuAbi {
        eip: entry,
        esp: s,
        eax: HANDLE,
        ecx: HANDLE,
        edx: HANDLE,
        esi: 0x10101010,
        edi: 0x55556666,
        ebp: 0x33333333,
        ebx: 0xabcdaaaa,
        eflags: if v & 1 == 0 { 2 } else { 0x8d7 },
        xmm: [[0x5a; 16]; 8],
        ..CpuAbi::default()
    };
    let mut w = |a, x| m.set_u32(a, x).unwrap();
    let pick = |values: &[u32]| values[v as usize % values.len()];
    for (i, (a, records, size)) in [
        (ACTORS, ACTOR, 0x888),
        (CLUMPS, CLUMP, 0x50),
        (PROPS, PROP, 0xc4),
        (REFS, REFERENCE, 0x3c),
        (OBJECTS, HEADER, 12),
    ]
    .into_iter()
    .enumerate()
    {
        let p = HEAP + i as u32 * 0x100;
        w(a, p);
        w(p + 0x20, 4);
        w(p + 0x24, size);
        w(p + 0x38, 2);
        w(p + 0x44, records);
        w(p + 0x48, p + 0x60);
        w(p + 0x60, pick(&[1, 3, 2, 0, 1]));
    }
    w(0x51eca0, POS);
    w(AI, DATA);
    w(DATA + 1, u32::from(v % 13 != 0));
    w(TIME, CLOCK);
    w(CLOCK + 2, 30);
    w(CLOCK + 4, (1f32 / 30.).to_bits());
    w(CLOCK + 8, pick(&[30, 15, 7, 30, 15, 45]));
    w(0x4e6948, DATA + 0x20);
    w(DATA + 0x28, pick(&[1, 2, 0]));
    w(0x4f55ec, DATA + 0x40);
    w(0x4e8c24, HEAP);
    w(ACTOR + 0x58, if v % 3 == 0 { NONE } else { HANDLE | 1 });
    w(ACTOR + 0x7c, if v % 11 == 0 { NONE } else { HANDLE });
    w(ACTOR + 0x80, NONE);
    w(ACTOR + 0x338, pick(&[NONE, HANDLE]));
    w(ACTOR + 0x26c, 0x2211_0001);
    w(REFERENCE + 4, if v % 3 != 0 { HANDLE } else { NONE });
    w(REFERENCE + 0x34, NONE);
    w(REFERENCE + 0x24, v % 4);
    for i in 0..2 {
        let p = CLUMP + 0x50 * i;
        w(p, 0xaffe);
        w(p + 16, ((1 + i) << 16) | 3);
        w(p + 20, if v % 7 == 0 { NONE } else { HANDLE });
        w(p + 24, if v % 5 == 0 { NONE } else { HANDLE });
        w(p + 28, u32::from(v % 11 != 0));
        w(p + 32, 100 - i);
        w(p + 0x3e, v % 10);
    }
    w(PROP + 4, 1);
    w(PROP + 8, pick(&[HANDLE, 0x11000000, HANDLE]));
    w(PROP + 20, NONE);
    w(PROP + 24, HANDLE);
    w(PROP + 0x23, v % 2);
    w(PROP + 0x34, u32::from(v % 13 == 0));
    w(HEADER, 0xaffe);
    w(HEADER + 8, OBJECT);
    w(OBJECT + 0xaa, pick(&[0, 12, 3, 12]));
    w(OBJECT + 0x10a, if v % 11 == 0 { 4 } else { 0 });
    w(OBJECT + 0x134, pick(&[0x180, 0, 1, 2]));
    w(OBJECT + 0x138, 0x01600002);
    w(OBJECT + 0x13c, NONE);
    for i in 0..3 {
        w(ACTOR + 0x238 + 4 * i, ((i + 1) as f32).to_bits());
        w(POINT + 4 * i, (i as f32).to_bits())
    }
    for (a, value) in [
        (0x44ae88, 0.5f32),
        (0x44aed4, 8.),
        (0x45dbbc, 0.25),
        (0x45dbc0, 1.),
        (0x45dbf0, 0.5),
        (0x45dbf4, 0.75),
        (0x45dbf8, 3.),
        (0x45dbfc, 2.),
        (0x45dc00, 5.),
        (0x45dc04, 1.),
        (0x45dc08, 6.),
        (0x45dc0c, 2.),
        (0x45dc10, 7.),
        (0x45dc14, 8.),
        (0x45dc18, 9.),
        (0x45dc1c, 0.25),
        (0x45dc5c, 0.25),
        (0x45dc68, 0.5),
        (0x45e17c, 100.),
    ] {
        w(a, value.to_bits())
    }
    w(CONTEXT + 8, 2f32.to_bits());
    w(CONTEXT + 12, 1f32.to_bits());
    w(CONTEXT + 16, 5f32.to_bits());
    w(CONTEXT + 24, 7f32.to_bits());
    if entry == 0x25fc30 {
        w(CONTEXT + 16, (v / 2) % 2 | u32::from(v % 9 == 0) << 8)
    }
    w(CONTEXT + 0x14, (v / 3) % 2);
    w(CONTEXT + 0x54, v % 2);
    w(CONTEXT + 0x56, pick(&[1, 0x10000, 0]));
    w(CONTEXT + 0x5a, (v / 2) % 2);
    w(CONTEXT + 0x618, u32::from(v % 7 != 0));
    w(
        CONTEXT + 0x61c,
        pick(&[0, 4f32.to_bits(), 0x7fc00000, 1f32.to_bits()]),
    );
    w(CONTEXT + 0x644, v % 2);
    w(CONTEXT + 0x668, u32::from(v % 5 != 0));
    w(CONTEXT + 0x66c, 1f32.to_bits());
    w(CONTEXT + 0x670, 2f32.to_bits());
    w(CONTEXT + 0x674, 3f32.to_bits());
    w(CONTEXT + 0x684, v % 3);
    w(CONTEXT + 0x688, v % 4);
    w(CONTEXT + 0x68c, v % 2);
    w(CONTEXT + 0x690, 2);
    for i in 0..3 {
        let p = POS + i * 0x78;
        w(p, POINT);
        w(p + 4, if v % 2 == 0 { 0 } else { 0xffff0000 });
        w(p + 8, (v + i) % 6);
        w(
            p + 12,
            if v % 5 == 0 {
                0x7fc00000
            } else {
                2f32.to_bits()
            },
        );
        w(p + 16, 3f32.to_bits());
        w(p + 20, 1f32.to_bits());
        w(
            p + 24,
            pick(&[0, 3f32.to_bits(), 5f32.to_bits(), 0x7fc00000, 1, 0x80000000]),
        );
        w(p + 0x28, ((v % 7) as f32).to_bits());
        w(p + 0x2c, ((v % 9) as f32).to_bits());
        w(p + 0x30, ((v % 30) as f32).to_bits());
        w(p + 0x34, 1f32.to_bits());
        w(p + 0x38, 0xc0000000);
        w(p + 0x3c, 0x3f000000);
        w(
            p + 0x4c,
            u32::from((v + i) % 5 != 0) | (u32::from((v + i) % 3 == 0) << 8),
        );
        w(
            p + 0x54,
            if v % 11 == 0 {
                0x7fc00000
            } else {
                (i as f32).to_bits()
            },
        );
        w(p + 0x58, (v / 6) % 2 | (v % 2) << 8);
    }
    w(POINT + 14, if v % 3 == 0 { 0x10 } else { 0 });
    w(POINT + 16, 2);
    for i in 1..=0x50 {
        w(s - i * 4, 0xdead0000 + i)
    }
    w(s, STOP);
    w(s + 4, HANDLE);
    w(s + 8, CONTEXT);
    w(s + 12, POINT);
    w(s + 16, POS);
    w(0x470fa0, NONE);
    w(0x51e9d8, HEAP + 0x500);
    w(HEAP + 0x544, SQUAD);
    w(0x51eca4, HEAP + 0x600);
    w(HEAP + 0x644, SCRIPT);
    w(SCRIPT + 2, 1);
    w(SCRIPT + 8, 2);
    w(SCRIPT + 0x444, 0x13572468);
    w(0x4e0350, SCENE);
    w(SCENE + 0x164, SCENE + 0x300);
    w(SCENE + 0x16c, ZONE);
    w(SCENE + 0x244, ORDER);
    w(ZONE + 0x30, 2);
    w(ZONE + 0x34, AREA);
    w(AREA + 0x38, 0x20000);
    w(AREA + 0x20, (v / 4) % 4);
    w(ACTOR + 0x26c, if v % 3 == 0 { NONE } else { HANDLE });
    w(ACTOR + 0x3f0, 1);
    w(ACTOR + 0x418, if v % 4 == 0 { NONE } else { 0x1010 });
    w(ACTOR + 0x30, if v % 5 == 0 { NONE } else { HANDLE });
    w(ACTOR + 0x3f4, if v % 7 == 0 { NONE } else { HANDLE });
    w(SQUAD + 0x80, if v % 4 == 0 { HANDLE } else { NONE });
    w(SQUAD + 0x30, 2);
    w(SQUAD + 0x2a, if v % 4 == 1 { 0xffff } else { 0 });
    w(ORDER + 0x24, if v % 4 == 2 { 32 } else { 0 });
    w(ORDER + 0x4e, 1);
    w(ORDER + 0x54, 2);
    w(ORDER + 0x58, ORDER + 0x80);
    w(ORDER + 0x80, 2);
    match entry {
        0x260670 => {
            w(s + 12, POS);
            w(s + 16, pick(&[3, 3, 3, 3, 3, 3, 3, 0]));
            w(s + 20, if v % 3 == 0 { 0 } else { ORDER });
            w(s + 24, COUNT + 4);
            w(s + 28, 0x608000);
            w(s + 32, COUNT);
            w(0x4e7408, DATA + 0x60);
            w(DATA + 0x60, 0x11773522);
            w(0x557c6c, SCRIPT);
            w(SCRIPT + 40, 4 + v % 3);
            w(SCRIPT + 12, if v % 2 == 0 { HANDLE } else { HANDLE | 1 });
            w(0x4e0348, SCENE);
            w(SCENE + 0xc4, 1);
            w(SCENE + 0xc8, AREA);
            w(ACTOR + 0x3f2, 1);
            w(ACTOR + 0x358, (v / 2) % 2);
            w(CONTEXT, v % 8);
            w(CONTEXT + 0x15, u32::from(v % 7 == 3));
            w(CONTEXT + 28, if v % 7 == 3 { 0 } else { 8f32.to_bits() });
            w(CONTEXT + 70, v % 2);
            w(CONTEXT + 81, v % 2);
            w(CONTEXT + 83, u32::from(v % 3 != 2));
            w(CONTEXT + 84, 1);
            w(CONTEXT + 85, 1);
            w(CONTEXT + 86, u32::from(v % 3 == 0));
            w(CONTEXT + 90, 1);
            w(CONTEXT + 0x618, u32::from(v % 5 != 0));
            w(CONTEXT + 0x64c, HANDLE);
            w(CONTEXT + 0x664, if v % 3 == 2 { NONE } else { HANDLE });
            w(CONTEXT + 0x6a0, 0xdeadbeef);
            w(0x45dbdc, 0x35000000);
            w(0x44adf0, 0xffff);
            w(0x44adf4, 0x25ff90);
            for i in 0..3 {
                let p = POS + 120 * i;
                w(p + 84, ((4 - i) as f32).to_bits());
                w(p + 88, u32::from(i == 0));
                w(p + 76, 1);
                w(
                    p + 24,
                    if v % 7 == 3 {
                        10f32.to_bits()
                    } else {
                        1f32.to_bits()
                    },
                )
            }
        }
        0x261510 => {
            w(CONTEXT, v % 9);
            w(CONTEXT + 28, pick(&[0, 0x3f800000, 0x7fc00000]));
            w(CONTEXT + 32, u32::from(v % 5 == 1));
            w(ACTOR + 24, HANDLE);
            w(ACTOR + 88, HANDLE);
            w(ACTOR + 0x86, 6);
            w(ACTOR + 0x270, v % 6);
            w(ACTOR + 0x338, HANDLE);
            w(ACTOR + 0x344, HANDLE);
            w(ACTOR + 0x358, 1);
            w(ACTOR + 0x368, HANDLE);
            w(REFERENCE + 8, HANDLE);
            w(REFERENCE + 32, HANDLE);
            w(REFERENCE + 36, 3);
            w(REFERENCE + 44, NONE);
            w(PROP + 35, 0x10000);
            w(CLUMP + 24, HANDLE | 1);
            w(ACTOR + 0x888 + 128, NONE);
            w(OBJECT + 0xaa, 0);
            w(OBJECT + 54, 5);
            w(SCENE + 48, POINT);
            w(0x4e0348, SCENE);
            w(0x4e033c, SCENE);
            w(0x45e310, 0x3f800000);
            w(0x45dcfc, 0x40000000);
            w(SCRIPT + 96, 1f32.to_bits());
        }
        0x25dd50 => {
            w(s + 12, if v % 13 == 0 { 0 } else { 3 });
            w(CONTEXT + 81, 1);
            w(CONTEXT + 91, v % 4);
            w(CONTEXT + 92, (v / 2) % 2);
            w(CONTEXT + 112, 2);
            w(CONTEXT + 116, 6f32.to_bits());
            w(CONTEXT + 132, 1f32.to_bits());
            w(CONTEXT + 0x692, v % 2);
            w(CONTEXT + 0x694, 0);
            w(CONTEXT + 0x698, 0xffff0001);
            w(ACTOR + 24, HANDLE);
            w(ACTOR + 0x388, if v % 11 == 0 { 0 } else { 1f32.to_bits() });
            w(ACTOR + 0x39c, 10f32.to_bits());
            w(ACTOR + 0x394, 5f32.to_bits());
            w(ACTOR + 0x36c, 1f32.to_bits());
            w(OBJECT + 0x70, 1f32.to_bits());
            w(OBJECT + 0x88, 1f32.to_bits());
            w(0x45dbd4, 0x3f000000);
            w(0x45dbdc, 0x35000000);
            w(0x45dfd8, 0x3f000000);
            w(0x45e0c0, 0x43000000);
            w(0x45dc90, 0x42c80000);
            w(0x45e22c, 0x3f800000);
            for i in 0..3 {
                w(POS + 120 * i + 28, 2f32.to_bits())
            }
        }
        0x25eea0 | 0x25f290 => {
            w(s + 12, if v % 13 == 0 { 0 } else { 3 });
            w(OBJECT + 0xaa, 0);
            w(OBJECT + 0x12c, NONE);
            w(SCRIPT + 12, 1f32.to_bits());
            for off in [20, 36, 44] {
                w(SCRIPT + off, 1f32.to_bits());
                w(SCRIPT + off + 4, 6f32.to_bits())
            }
            w(CONTEXT + 0x274, 0x10002);
            w(CONTEXT + 0x278, 1);
            w(CONTEXT + 0x27c, if entry == 0x25eea0 { 2 } else { 0 });
            w(CONTEXT + 0x28c, 1f32.to_bits());
            w(CONTEXT + 0x298, 1);
            w(CONTEXT + 0x55, 1);
            w(0x45e184, 16f32.to_bits());
            w(0x45e180, 0x3f800000);
            w(0x45dc20, 0x3f000000);
            w(0x43ff08, 0x40000000);
            w(0x45dbd4, 0x3f000000);
            w(0x45dcf0, 0x3e800000);
            w(0x4e3b44, COUNT);
            w(COUNT + 8, AREA);
            w(AREA + 92, 1);
            w(AREA + 96, DATA);
            w(DATA, 4);
            w(ACTOR + 84, if v % 9 == 0 { NONE } else { HANDLE });
            w(ORDER + 36, 16);
            w(SQUAD + 128, HANDLE);
            w(ORDER + 49, v % 5);
        }
        0x25f7b0 => {
            w(s + 12, POS);
            w(CONTEXT, if v < 30 { 5 } else { v % 5 });
            w(CONTEXT + 0x11, 0);
            w(CONTEXT + 0x5fc, (v / 2) % 2);
            w(POINT + 14, if v % 4 < 2 { 8 } else { 16 });
            w(POINT + 18, 2);
            w(POS + 0x5c, 3);
            w(0x4e0348, SCENE);
            w(ACTOR + 0x254, if v % 7 == 0 { NONE } else { 2 });
            w(SCRIPT, 2);
        }
        0x2601f0 => {
            w(s + 4, POINT);
            w(s + 8, pick(&[0, 1, 2, NONE, 0]));
            w(s + 12, if v % 13 == 0 { 0 } else { 25f32.to_bits() });
            w(s + 16, if v % 7 == 0 { 0 } else { 5f32.to_bits() });
            w(0x4e0348, SCENE);
            w(SCENE + 0xc4, 1);
            w(SCENE + 0xc8, ORDER);
            w(ORDER, 2);
            w(ZONE + 40, 2);
            w(ZONE + 44, POS);
            w(ACTOR + 0x229, v % 2);
            w(POINT + 12, v % 3);
            w(POS + 12, 0);
            w(POS + 0x78 + 12, 1);
        }
        0x25e430 => {
            w(0x4e0348, SCENE);
            w(SCENE + 0xc4, 1);
            w(SCENE + 0xc8, AREA);
            w(AREA + 12, ORDER);
            w(ORDER + 5, 8);
            w(CONTEXT + 0x55, 1);
            w(CONTEXT + 0x64, SCRIPT);
            w(s + 12, 1);
            w(POINT + 14, 16);
            w(POS + 0x40, 1f32.to_bits());
            w(POS + 0x5c, 2);
            w(SCRIPT + 0x54, 1f32.to_bits());
            w(0x45dc20, 0x3f000000);
            w(0x4407b8, 0x3e800000);
            w(0x45dbcc, 0x3f000000);
        }
        0x25e800 => {
            w(s + 12, 3);
            w(CONTEXT + 4, u32::from(v % 3 != 0));
            w(CONTEXT + 8, HANDLE);
            w(CONTEXT + 0x54, 0x101);
            w(0x45dc20, 0x3f000000);
            w(0x45dfe4, 0x3e800000);
        }

        0x269e60 => {
            w(s + 8, CLUMP);
            w(s + 12, if v % 3 == 0 { NONE } else { HANDLE });
            w(s + 16, if v % 7 == 0 { 0 } else { COUNT });
            w(s + 20, v % 2);
            w(0x45e14c, 0x40600000);
            w(0x45dc64, 0x3f800000);
            w(0x45dcf8, 0x3f000000);
            w(CLUMP + 0x2c, 5f32.to_bits());
            w(OBJECT + 0xaa, pick(&[0, 1, 12, 5, 0, 9]));
            w(OBJECT + 0x12c, if v % 4 == 0 { NONE } else { HANDLE });
            w(OBJECT + 0x134, 0);
            w(OBJECT + 0x13a, 0x160);
            w(OBJECT + 0x13c, if v % 8 == 0 { NONE } else { HANDLE });
            w(OBJECT + 0x168, HANDLE);
            w(0x5044c8, HEAP + 0x700);
            w(HEAP + 0x744, AREA);
            w(0x4e3b44, SCENE);
            w(SCENE + 8, POINT);
            w(POINT + 0xd0, 2f32.to_bits());
        }
        0x269870 => {
            w(0x4e0348, SCENE);
            w(SCENE + 0x9c, 2);
            w(SCENE + 0x58, AREA);
            w(AREA, 1);
            w(ACTOR + 0x254, if v % 3 == 0 { NONE } else { 0 });
            w(ACTOR + 24, HANDLE | 1);
            w(PROP, 0xaffe);
            w(REFERENCE + 20, HANDLE);
            w(0x470f24, v % 2);
            w(CLUMP + 0x24, u32::from(v % 6 == 0));
            w(OBJECT + 0x2c, 0);
        }
        0x26b290 => {
            w(CLUMP + 0x26, v % 4);
            w(ACTOR + 0x328, v % 13);
            w(0x45dcc4, 0x3ff00000);
            for (a, target) in [
                (0x470fb4, 0x26b630),
                (0x470fc0, 0x26b660),
                (0x470fc8, 0x26b6e0),
                (0x470fcc, 0x26b6b0),
                (0x470fd4, 0x26b750),
                (0x470fd8, 0x26b700),
            ] {
                w(a, target)
            }
        }

        0x268c90 => {
            w(CLUMP + 0x3c, 1);
            w(CLUMP + 0x38, if v % 4 == 0 { NONE } else { 0xfffffe00 });
            w(CLUMP + 16, if v % 4 == 2 { 0 } else { 3 });
            w(ACTOR + 9, v % 2);
            w(ACTOR + 12, 1);
            w(ACTOR + 0x18, if v % 4 == 0 { NONE } else { HANDLE | 1 });
            w(ACTOR + 0x1c, HANDLE);
            w(ACTOR + 0x26c, HANDLE);
            w(0x45e624, if v % 4 == 1 { 100f32.to_bits() } else { 0 });
            w(ACTOR + 0x2c, HANDLE | 1);
            w(ACTOR + 0x888 + 0x2c, NONE);
        }
        0x269580 => {
            c.ecx = HANDLE | 1;
            w(PROP, 0xaffe);
            w(CLUMP + 0x14, if v % 3 == 0 { HANDLE } else { NONE });
            w(CLUMP + 0x64, HANDLE);
            w(CLUMP + 0x7c, 2f32.to_bits());
            w(CLUMP + 0x76, 4);
            // A live type-12 object reaches this branch every twelve cases.
            // Exercise no swarm, an empty swarm, a singleton and two members.
            let swarm = (v / 12) % 4;
            w(0x5044c8, HEAP + 0x700);
            w(HEAP + 0x744, AREA);
            w(AREA + 0x18, if swarm < 2 { NONE } else { HANDLE });
            w(OBJECT + 0x168, if swarm == 0 { NONE } else { HANDLE });
            w(OBJECT + 0x16c, if swarm == 3 { HANDLE | 1 } else { NONE });
            if swarm == 3 {
                let other = OBJECT + 0x200;
                w(HEADER + 12, 0xaffe);
                w(HEADER + 20, other);
                w(other + 0xaa, 12);
                w(other + 0x13a, 0x160);
                w(other + 0x168, HANDLE);
                w(other + 0x16c, NONE);
            }
        }
        0x26ae30 => {
            w(OBJECT + 0xaa, if v % 3 == 0 { 0 } else { 3 });
            w(PROP + 0x94, HANDLE);
        }

        0x261280 => {
            c.eax = CONTEXT;
            w(ACTOR + 0x3f0, u32::from(v % 11 != 10));
            w(s + 8, if v % 17 == 7 { 0 } else { POS });
            w(s + 12, COUNT);
            w(s + 20, COUNT + 4)
        }
        0x2613d0 => w(s + 4, if v % 2 == 0 { 0x80000000 } else { 0 }),
        0x261d20 => {
            w(s + 8, POS);
            w(s + 12, 2);
            w(s + 16, CONTEXT);
            w(CONTEXT, 4)
        }
        0x261ec0 => {
            w(s + 8, HANDLE);
            w(s + 12, POS);
            w(s + 16, COUNT);
            w(s + 20, 3);
            w(s + 24, CONTEXT)
        }
        0x262180 => {
            w(s + 8, 0);
            w(s + 12, 0);
            w(s + 16, POS);
            w(s + 20, COUNT);
            w(s + 24, 2);
            w(s + 28, CONTEXT);
            w(s + 32, v % 3)
        }
        0x2623a0 => {
            c.eax = if v % 7 == 0 { 0 } else { CONTEXT };
            w(s + 8, ACTOR);
            w(s + 12, 0);
            w(POINT + 14, pick(&[0x40, 0x20, 0]));
            w(CONTEXT + 0x59, 1)
        }

        0x25e780..=0x25edd0 => w(s + 12, pick(&[0xffff, 0, 1, 2, 3, 3])),
        0x25fb60..=0x25ff90 => w(s + 12, if v % 13 == 0 { 0 } else { POS }),
        0x2600e0 => {
            w(s + 4, 0);
            w(s + 8, 1)
        }
        0x260530 => {
            c.eax = POS;
            c.edi = CONTEXT
        }
        0x2689d0 => {
            w(ACTOR + 0x24, 1);
            w(ACTOR + 0x7c, if v % 3 == 0 { NONE } else { HANDLE | 1 });
        }
        0x269250 => {
            w(s + 8, HANDLE);
            w(ACTOR + 0x58, if v % 3 == 0 { NONE } else { HANDLE | 1 });
            w(REFERENCE + 0x3c + 0x2c, NONE);
            w(REFERENCE + 0x3c + 0x20, 1);
            w(
                REFERENCE + 0x3c + 0x14,
                if v % 5 == 0 { NONE } else { HANDLE },
            );
        }
        0x26a4f0 => {
            w(s + 4, CLUMP);
            w(s + 8, 3);
            w(0x45dc64, 0x3e800000);
            w(0x45e144, 0x3f800000);
            w(0x45e140, 0x41000000);
        }
        0x269040 => {
            w(s + 4, POINT);
            w(s + 8, v)
        }
        0x26a310 => {
            c.edi = PROP;
            c.ecx = 0;
            c.edx = CLUMP
        }
        0x26a860 => {
            c.eax = PROP;
            c.ebx = CLUMP
        }
        0x26b900 => {
            w(s + 4, HANDLE | 1);
            c.ecx = 0x66667777
        }
        0x26ba40 => {
            c.ecx = if v % 3 == 0 { NONE } else { HANDLE };
            w(s + 8, HANDLE)
        }
        0x26ba60 => w(s + 8, if v % 7 == 0 { NONE } else { HANDLE }),
        _ => {}
    }
    c
}

/// Return identical volatile registers and memory edits to both runs.
/// The real callee entry state, including stack writes, was compared first.
fn answer(c: &mut CpuAbi, back: u32, v: u32, turn: u32) -> Vec<(u32, u32)> {
    let target = c.eip;
    let cleanup = CALLEES.iter().find(|&&(t, _)| target == t).unwrap().1;
    let mut edits = vec![];
    let mut value = 0xdead0000 | ((turn + v) % 2);
    match target {
        0x13e2d0 => value = if v % 4 == 0 { 0 } else { SCRIPT },
        0x2600a0 | 0x25ff90 | 0x260160 => value = u32::from(v % 13 != 0),
        0x270750 if matches!(back, 0x260889 | 0x260c6e) => edits.push((
            if back == 0x260889 {
                c.ebx - 49
            } else {
                c.edi + 4
            },
            1f32.to_bits(),
        )),
        0x25d690 if matches!(back, 0x2616f8 | 0x261b2c) => value = POINT,
        0x25d740 => value = AREA,
        0x14a280 => value = if v % 3 == 0 { NONE } else { 0 },
        0x1e4a10 | 0x1e4990 => value = SCRIPT,
        0x267840 | 0x1e1e50 => {
            value = u32::from(v % 5 != 0);
            edits.extend([
                (c.esp + 12 + 32, 0x3f800000),
                (c.esp + 12 + 36, 0x40000000),
                (c.esp + 12 + 40, 0),
            ])
        }
        0x11e000 | 0x11e130 => load_ss(c, 0, if v % 3 == 0 { 0 } else { 4f32.to_bits() }),
        0x262890 => value = u32::from(v % 7 == 0),
        0xd0690 if matches!(back, 0x25ef1f | 0x25efa2) => {
            value = u32::from(back == 0x25ef1f || turn < 7);
            edits.push((c.edx + 16, HANDLE))
        }
        0xe5280 => value = HANDLE,
        0x272a00 => value = if v % 4 == 0 { 0 } else { ORDER },
        0x1e5240 => value = SCRIPT,
        0x1df560 if back == 0x25f450 => value = u32::from(v % 7 == 0),
        0x1b0710 => edits.extend([(c.esi, 0x42000000), (c.edx, 0x3f800000)]),
        0x267a80 => {
            value = (v + turn) % 3;
            if c.ecx != 0 {
                edits.push((c.ecx, 1f32.to_bits()))
            }
        }
        0x1e3b00 => edits.extend([
            (c.edi, 2f32.to_bits()),
            (c.edi + 4, 0),
            (c.edi + 8, 3f32.to_bits()),
        ]),
        0x11c010 => value = u32::from(v % 13 != 0),
        0x1697c0 => {
            value = u32::from(v % 4 != 0);
            edits.push((c.ecx + 4, if v % 3 == 0 { 0 } else { 1f32.to_bits() }))
        }
        0x1e1f20 => value = if v % 2 == 0 { NONE } else { HANDLE },
        0x1e5280 => value = SCRIPT,
        0x2b400 => load_ss(c, 0, if v % 2 == 0 { 0 } else { 1f32.to_bits() }),
        0x205010 => {
            value = if turn > 6 { NONE } else { 0 };
            edits.extend([(c.edx, 0), (c.edx + 4, 0)])
        }
        0x1e4a50 => value = ACTOR,
        0x210850 if matches!(back, 0x2603fc | 0x260407 | 0x26047b) => {
            edits.extend([(c.eax, 2f32.to_bits()), (c.eax + 4, 0), (c.eax + 8, 0)])
        }
        0x270750 => edits.push((
            c.esp + 16 + 36,
            if v % 3 == 0 { 10f32.to_bits() } else { 0 },
        )),
        0x26c590 => {
            value = u32::from(v % 3 != 0);
            edits.extend([(c.esi, 1), (c.esi + 20, 0)])
        }
        0x29d7b0 => {
            value = 1;
            edits.extend([
                (c.esp + 28 + 0x70, v % 3),
                (c.esp + 28 + 16, 1f32.to_bits()),
                (c.esp + 28 + 20, 0),
                (c.esp + 28 + 24, 0),
            ])
        }
        0x210690 | 0x210770 => value = 1,

        0x1df560 if matches!(back, 0x26a008 | 0x26a07c) => value = u32::from(v % 3 != 0),
        0x0badc0 if back == 0x269e7c => value = if v % 11 == 0 { 0 } else { OBJECT },
        0x290c80 => value = u32::from(back == 0x26a0c9),
        0x1e51a0 => value = POINT,
        0x269e60 => {
            value = if v % 6 == 0 { 0 } else { 3 };
            edits.extend([
                (c.ecx, 1),
                (c.ecx + 4, HANDLE),
                (c.ecx + 8, 3),
                (c.ecx + 12, HANDLE),
            ])
        }
        0x0baeb0 => value = if back == 0x269b3f { OBJECT } else { 0 },
        0x269de0 => {
            let count = if v % 5 == 1 { 22 } else { 2 };
            edits.push((c.eax, count));
            for i in 1..count {
                let dst = c.ecx + 16 * i;
                edits.extend([
                    (dst, 1),
                    (dst + 4, HANDLE),
                    (dst + 8, 2),
                    (dst + 12, if i == 1 { NONE } else { HANDLE }),
                ]);
            }
        }
        0x25d690 => value = if v % 3 == 0 { 0 } else { POINT },

        0x0d0690 => {
            value = u32::from(back == 0x268fc4 && v % 3 != 0);
            edits.push((c.edx + 0x10, HANDLE))
        }
        0x0bba80 => value = u32::from(v % 13 == 0),
        0x26a860 => value = if v % 4 != 0 { HANDLE | 1 } else { NONE },
        0x0badc0 => value = u32::from(v % 7 != 0),

        0x2605d0 => value = if v % 3 == 0 { 0 } else { NONE },
        0x2624d0 | 0x2623a0 => value = u32::from(v % 7 != 0),
        0x262a30 => value = if v % 3 == 0 { NONE } else { HANDLE | 1 },
        0x1e46c0 => {
            value = if back == 0x268a04 && v % 7 != 0 {
                ACTOR
            } else {
                0
            };
            edits.push((c.esi + 0x14, HANDLE))
        }
        0x269040 | 0x26a8d0 => value = if v % 4 == 0 { NONE } else { HANDLE },
        0x26a480 => value = u32::from(v % 3 != 0),
        0x03ea30 | 0x268bb0 => {
            c.x87.tag = 0xfffc;
            c.x87.st[0] = [0, 0, 0, 0, 0, 0, 0, 0x80, 0, 0x40];
        }

        0x030bf0 => load_ss(c, 0, if v % 3 == 0 { 0 } else { 2f32.to_bits() }),
        DEFINITION => value = if v % 5 == 0 { 0 } else { POINT },
        0x06b380 => {
            value = u32::from(back != 0x26bbaa && turn < 3 && v % 7 != 0);
            if value != 0 {
                edits.extend([(c.esi, CLUMP), (c.esi + 8, HANDLE)])
            }
        }
        0x16b840 => {
            value = if (back == 0x269052 || back == 0x26a514) && v % 2 != 0 || v % 7 == 0 {
                NONE
            } else {
                HANDLE
            }
        }
        0x16bc00 => value = if c.edx == 0 && v % 5 != 0 { 0 } else { NONE },
        0x1c8180 => value = if v % 3 == 0 { 0 } else { DATA },
        0x20f040 => value = 1,
        0x26a4f0 | 0x26a740 | 0x26b230 => value = if v % 3 == 0 { NONE } else { HANDLE },
        0x26b120 => value = if v % 2 == 0 { HANDLE } else { NONE },
        0x26b8a0 => value = u32::from(back == 0x26ba05 || v % 3 == 0),
        0x26bda0 => edits.push((c.ecx + 4, HANDLE)),
        0x0b9dd0 => edits.extend([
            (c.esi, 0x3f800000),
            (c.esi + 4, 0x40100000),
            (c.esi + 8, 0x3fc00000),
        ]),
        _ => {}
    }
    c.eax = value;
    c.edx = if target == 0x16b840 {
        HEAP + 0x100
    } else {
        0x77665544
    };
    c.ecx = 0x11223344;
    c.esp += 4 + cleanup;
    c.eip = back;
    c.eflags = if v % 2 == 0 { 2 } else { 0x8d7 };
    c.eflags_defined = u32::MAX;
    edits
}

#[test]
fn unique_methods_and_resumes() {
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert!(CALLEES.windows(2).all(|p| p[0].0 < p[1].0));
    let mut addresses = BTreeSet::new();
    for method in METHODS {
        assert!(addresses.insert(method.entry));
        for &pc in method.resumes {
            assert!(
                pc > method.entry && pc < method.entry + method.len as u32 && addresses.insert(pc)
            )
        }
    }
}

#[test]
fn selector_stops_at_first_unmapped_output() {
    let mut m = memory();
    let mut c = start(&mut m, 0x260670, 1);
    m.set_u32(c.esp + 32, 0x900000).unwrap();
    let before = m.u8(DATA + 3).unwrap();
    let fault = select::select(c.eip, &mut c, &mut m).unwrap_err();
    assert_eq!(
        fault,
        GuestFault {
            addr: 0x900000,
            len: 1,
            access: Access::Write,
            reason: FaultReason::Unmapped
        }
    );
    assert_eq!(m.u8(DATA + 3).unwrap(), before);
    assert_eq!(c.esp, SP + 4 - 0x8a8);
    assert_eq!(m.u32(c.esp).unwrap(), 0x10101010);
    assert_eq!(m.u32(c.esp + 4).unwrap(), 0x33333333);
}

#[test]
fn numerical_exceptions_precede_later_memory_access() {
    let mut m = memory();
    let mut c = start(&mut m, 0x268510, 2);
    c.x87.status = ir::x87::SW_ES;
    assert_eq!(
        clump::update(c.eip, &mut c, &mut m),
        Err(pending_x87(0x26852a))
    );
    let mut c = start(&mut m, 0x2600e0, 1);
    c.mxcsr = 0x1f00;
    m.set_u32(POS + 0x54, 0x7fc00000).unwrap();
    assert_eq!(
        position::compare(c.eip, &mut c, &mut m),
        Err(simd_fault(0x26013b))
    );
    let mut c = start(&mut m, 0x268510, 13);
    m.set_u32(CLOCK + 2, 0).unwrap();
    assert_eq!(
        clump::update(c.eip, &mut c, &mut m),
        Err(divide_fault(0x268617))
    );
}

fn sync_memory(m: &Guest, ram: &mut ir::interp::FlatMemory) {
    let mut bytes = [0; 0x8000];
    for (base, len) in regions() {
        let data = &mut bytes[..len as usize];
        m.read_bytes(base, data, 1).unwrap();
        assert!(ram.load(base, data))
    }
}
fn check_memory(m: &Guest, ram: &ir::interp::FlatMemory, label: &str) {
    for (base, len) in regions() {
        crate::callback_abi::assert_memory(
            m,
            base,
            &ram.bytes[base as usize..(base + len) as usize],
            label,
        )
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn unmapped_candidate_stops_before_distance_writes() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + 0x1d000);
    let mut m = memory();
    let mut c = start(&mut m, 0x260530, 0);
    c.eax = 0x900000;
    sync_memory(&m, &mut ram);
    let mut oracle = lifted::cpu::to_interp(&c);
    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 32, |cpu| {
        cpu.eip == 0x260536
    })
    .unwrap();
    let fault = position::flying_distance(c.eip, &mut c, &mut m).unwrap_err();
    assert_eq!(
        fault,
        GuestFault {
            addr: 0x900014,
            len: 4,
            access: Access::Read,
            reason: FaultReason::Unmapped
        }
    );
    c.eip = oracle.eip;
    assert_eq!(c, lifted::cpu::from_interp(&oracle));
    check_memory(&m, &ram, "unmapped candidate");
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn spatial_methods_match_retail_and_resume_through_dispatch() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + 0x1d000);
    let mut m = memory();
    for method in METHODS {
        let entry = method.entry;
        let mut seen = BTreeSet::new();
        for v in 0..96 {
            let mut c = start(&mut m, entry, v);
            // The exhausted-pool retry normally returns on its first positive
            // removal count. A saved continuation may still be at the second exit.
            if entry == 0x26a4f0 && v == 95 {
                c.esp -= 0x38;
                c.eip = 0x26a71b;
                seen.insert(c.eip);
            }
            sync_memory(&m, &mut ram);
            let label = format!("{entry:#x} case {v}");
            let mut trace = VecDeque::new();
            let mut replay = v == 0;
            for turn in 0..64 {
                let pc = c.eip;
                let mut oracle = lifted::cpu::to_interp(&c);
                let transfer = (method.run)(pc, &mut c, &mut m)
                    .unwrap_or_else(|e| panic!("{label} from {pc:#x}: {e:?}"));
                let expected = lifted::code::segment_with_tails(
                    &mut code,
                    &mut oracle,
                    &mut ram,
                    100000,
                    &|t| t == 0x268c90,
                )
                .unwrap_or_else(|e| panic!("{label} from {pc:#x}: {e:?}"));
                assert_eq!(transfer, expected, "{label} from {pc:#x}");
                c.eip = transfer.target_pc;
                assert_eq!(c, lifted::cpu::from_interp(&oracle), "{label} from {pc:#x}");
                check_memory(&m, &ram, &label);
                if transfer == TransferAbi::ret(STOP) {
                    break;
                }
                assert!(turn < 63, "{label}");
                trace.push_back((c.clone(), turn));
                if transfer == TransferAbi::jump(0x268c90) {
                    c.eip = STOP;
                    c.esp += 4;
                    break;
                }
                let resume = transfer.resume_pc;
                assert!(method.resumes.contains(&resume), "{label} {resume:#x}");
                replay |= seen.insert(resume);
                for (a, value) in answer(&mut c, resume, v, turn) {
                    m.set_u32(a, value).unwrap();
                    assert!(ram.load(a, &value.to_le_bytes()));
                }
            }
            if !replay || trace.iter().any(|(cpu, _)| cpu.eip == entry) {
                continue;
            }
            let mut dispatch = Dispatch::default();
            let root = Root {
                entry,
                feature: FEATURE.into(),
                point: NAME.into(),
            };
            install(&mut dispatch, image.xbe, &[root]).unwrap();
            let trace = Arc::new(Mutex::new(trace));
            for target in targets().filter(|&t| t != entry) {
                let trace = trace.clone();
                dispatch.register_override(target, "spatial test callee", move |cpu, ctx, _| {
                    let (mut expected, turn) = trace.lock().unwrap().pop_front().unwrap();
                    assert_eq!(expected.eip, target);
                    expected.eip = cpu.eip;
                    assert_eq!(*cpu, expected, "callee {target:#x}");
                    let mut mem = ctx.memory();
                    if target == 0x268c90 {
                        return mem.ret(cpu, 0);
                    }
                    let back = mem.u32(cpu.esp)?;
                    cpu.eip = target;
                    for (a, value) in answer(cpu, back, v, turn) {
                        mem.set_u32(a, value)?
                    }
                    Ok(TransferAbi::ret(back))
                });
            }
            let mut mem = memory();
            let mut cpu = start(&mut mem, entry, v);
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let result = Runner { max_transfers: 128 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label} {result:?}"
            );
            assert!(trace.lock().unwrap().is_empty());
            cpu.eip = STOP;
            assert_eq!(cpu, c, "{label} through dispatch");
            check_memory(&rt.memory(), &ram, &label);
        }
        for resume in method.resumes {
            assert!(seen.contains(resume), "{entry:#x} missing {resume:#x}")
        }
    }
}
