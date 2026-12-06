//! Inherited tags, clip chains with a mutating cache callback, sampling
//! views and signed name lookups with duplicate and missing keys.
use super::*;

const GRAPH: u32 = DATA + 0x1000;
const PARENT: u32 = DATA + 0x2000;
const CLIPS: u32 = DATA + 0x3000;
const TAGS: u32 = DATA + 0x4000;
const RESOURCES: u32 = DATA + 0x5000;
const VIEW: u32 = DATA + 0x6000;
const PARENTS: u32 = DATA + 0x7000;

fn graphs(mem: &mut FlatMemory) {
    word(mem, GRAPH + 0x2c, 4);
    word(mem, GRAPH + 48, CLIPS);
    word(mem, PARENT + 0x2c, 4);
    word(mem, PARENT + 48, CLIPS);
    word(mem, GRAPH + 76, 1);
    word(mem, GRAPH + 80, PARENTS);
    word(mem, PARENTS + 4, 0x7934_0001);
    word(mem, 0x4e3b44, TAGS);
    word(mem, TAGS + 16 + 8, PARENT);
    for index in 0..4 {
        let clip = CLIPS + index * 108;
        half(mem, clip + 48, 0xffff);
        half(mem, clip + 50, 0xffff);
    }
}

pub(super) fn cases(h: &mut Harness<'_>) {
    for (entry, offset) in [(0x1db170, 4), (0x1dbc80, 12)] {
        lookup_cases(h, entry, offset);
    }
    for seed in 0..4 {
        h.case(0x1dd4c0, seed, |c, m| {
            graphs(m);
            c.eax = 2;
            word(m, TAGS + 2 * 16 + 8, PARENT);
            word(m, PARENT + 0x48, if seed == 0 { 0 } else { 3 });
            word(m, PARENT + 0x4c, CLIPS);
            word(m, GRAPH + 12, if seed == 1 { 0 } else { 3 });
            word(m, GRAPH + 16, PARENTS);
            for (n, name) in [0x0700_0110, 0x0700_0120, 0x0700_0130].into_iter().enumerate() {
                word(m, PARENTS + 32 * n as u32, name);
                word(m, CLIPS + 96 * n as u32, if n == 1 && seed == 3 { 0 } else { name });
            }
            word(m, STACK + 4, GRAPH);
            word(m, STACK + 8, VIEW);
            word(m, STACK + 12, VIEW + 4);
        }, |target, _, _, _| panic!("model node remap called {target:#x}"));
    }

    for seed in 0..3 {
        h.case(0x1dafc0, seed, |c, m| {
            graphs(m);
            c.ecx = if seed == 0 { 1 } else { 0 };
            c.edx = GRAPH;
            if seed == 1 {
                word(m, PARENTS + 4, u32::MAX);
            }
        }, |target, _, _, _| panic!("inherited graph called {target:#x}"));
    }

    for seed in 0..4 {
        h.case(0x1dd840, seed, |c, m| {
            graphs(m);
            c.eax = if seed == 0 { u32::MAX } else { 1 };
            c.edx = GRAPH;
            word(m, GRAPH + 176, RESOURCES);
            word(m, CLIPS + 108 + 36, 2);
            m.bytes[22] = 0;
            m.bytes[(CLIPS + 108 + 22) as usize] = if seed < 2 { 0 } else { 0x10 };
            m.bytes[(RESOURCES + 40 + 16) as usize] = u8::from(seed == 3) * 0x80;
        }, |target, _, _, _| panic!("resource preload called {target:#x}"));
    }

    for (seed, handle) in [0xffff_ffff, 0x0001_ffff, 0x0002_0000].into_iter().enumerate() {
        h.case(0x1daea0, seed as u32, |c, m| {
            graphs(m);
            c.edx = GRAPH;
            word(m, STACK + 4, handle);
        }, |target, _, c, _| {
            assert_eq!(target, 0x1dd9d0);
            c.eax = 0x6314_00af;
            4
        });
    }

    for seed in 0..5 {
        h.case(0x1dd9d0, seed, |c, m| {
            graphs(m);
            c.edx = GRAPH;
            // The original clip aliases 1, which chains through 2 to 3.
            half(m, CLIPS + 48, 1);
            half(m, CLIPS + 108 + 50, 2);
            half(m, CLIPS + 2 * 108 + 50, 3);
            for graph in [GRAPH, PARENT] {
                word(m, graph + 176, RESOURCES);
            }
            m.bytes[(CLIPS + 2 * 108 + 22) as usize] = 16;
            m.bytes[(RESOURCES + 16) as usize] = u8::from(seed != 3);
            m.bytes[0x510c20] = u8::from(seed != 0);
            m.bytes[0x510c21] = u8::from(seed != 1);
            word(m, CLIPS + 2 * 108 + 36, 0);
            let handle = match seed { 2 => 0xffff_ffff, 3 => 0x0000_ffff, _ => 0 };
            word(m, STACK + 4, handle);
        }, |target, _, c, m| {
            match target {
                0x1dafc0 => c.eax = PARENT,
                0x1dd840 => c.eax = 0x2573_7789,
                0x1236f0 => {
                    // Reload the current link on return: the resource
                    // request can change which clip follows this one.
                    half(m, CLIPS + 108 + 50, 3);
                    c.ecx = 0xdead_cafe;
                }
                _ => panic!("unexpected graph call {target:#x}"),
            }
            0
        });
    }

    for (seed, handle) in [u32::MAX, 0x0001_ffff, 0x0001_0001, 0x0001_0000, 0x0001_0000]
        .into_iter()
        .enumerate()
    {
        h.case(0x1daff0, seed as u32, |c, m| {
            graphs(m);
            c.edi = GRAPH;
            word(m, STACK + 4, handle);
            if seed == 4 {
                for (offset, value) in [(8, 1), (0xc, VIEW), (0x10, 2), (0x14, VIEW + 4)] {
                    word(m, PARENTS + offset, value);
                }
            }
        }, |target, _, _, m| {
            assert!([0x1dd9d0, 0x1daea0].contains(&target));
            if target == 0x1dd9d0 && seed == 3 {
                word(m, PARENTS + 0x10, 2);
            }
            4
        });
    }

    for (seed, handle) in [0x0001_ffff, 0x0001_0000, 0x0001_0001, u32::MAX]
        .into_iter()
        .enumerate()
    {
        h.case(0x1dd7c0, seed as u32, |c, m| {
            graphs(m);
            c.ecx = GRAPH;
            word(m, STACK + 4, handle);
            let clip = CLIPS + 108;
            word(m, clip + 0x38, DATA + 0x7800);
            word(m, PARENT + 0xb0, RESOURCES);
            word(m, clip, 0x0700_0123);
            word(m, clip + 0x24, 2);
            if seed == 1 {
                m.bytes[(clip + 0x16) as usize] = 0x10;
            }
            if seed == 2 {
                // The retail load uses graph zero when the slot is invalid.
                word(m, 0x30, CLIPS);
            }
        }, |target, _, c, m| {
            assert_eq!(target, 0x1237e0);
            assert_eq!((c.eax, c.ecx, c.edx, c.esi), (RESOURCES + 40, 0x0700_0123, 10, CLIPS + 108));
            word(m, c.esi + 0x28, 0x90);
            c.eax = DATA + 0x7800;
            4
        });
    }

    for seed in 0..3 {
        h.case(0x1ddb40, seed, |c, m| {
            // The first view store can overwrite the saved ESI. The
            // register must be popped before the remaining stores.
            c.edi = if seed == 2 { STACK - 16 } else { VIEW };
            word(m, VIEW, 0xacab_5310);
            word(m, VIEW + 4, 0xacab_5311);
            word(m, VIEW + 8, 0xacab_5312);
            word(m, STACK + 4, GRAPH);
            word(m, STACK + 8, if seed == 0 { 0xffff_ffff } else { 0x0001_ffff });
            m.bytes[(CLIPS + 17) as usize] = 0xe9;
            m.bytes[(CLIPS + 19) as usize] = 17;
            half(m, CLIPS + 20, 0x8701);
        }, |target, _, c, _| {
            c.eax = match target {
                0x1daea0 => CLIPS,
                0x1dd7c0 => DATA + 0x7800,
                _ => panic!("unexpected sample-view call {target:#x}"),
            };
            4
        });
    }

    let names = [-20, -5, -1, 0, 3, 17, 102];
    for (seed, wanted) in [-20, -5, 102, 3, -21, 4, 103, 0, -1].into_iter().enumerate() {
        h.case(0x1dd560, seed as u32, |_, m| {
            word(m, STACK + 4, GRAPH);
            word(m, STACK + 8, wanted as u32);
            word(m, STACK + 12, 20);
            word(m, GRAPH, if seed == 8 { 0 } else { names.len() as u32 });
            word(m, GRAPH + 4, CLIPS);
            for (i, &name) in names.iter().enumerate() {
                word(m, CLIPS + 20 * i as u32, name as u32);
            }
            if seed == 7 {
                word(m, CLIPS + 40, 0); // both indices 2 and 3 match
            }
        }, |target, _, _, _| panic!("lookup called {target:#x}"));
    }
}

/// Each graph contains exact and wildcard names at all three levels.
/// Requests visit all five dependency paths in both graphs twice.
fn lookup_tree(mem: &mut FlatMemory, graph: u32, tree: u32, only_any_overlay: bool, offset: u32) {
    const ANY: u32 = 0x0300_00d9;
    word(mem, graph + 0xb0, RESOURCES);
    word(mem, graph + 0x34, 2);
    word(mem, graph + 0x38, tree);
    for (mode_index, mode_name) in [1, ANY].into_iter().enumerate() {
        let mode = tree + mode_index as u32 * 0x14;
        let classes = tree + 0x80 + mode_index as u32 * 0x40;
        word(mem, mode, mode_name);
        word(mem, mode + 4, 2);
        word(mem, mode + 8, classes);
        for (class_index, class_name) in [2, ANY].into_iter().enumerate() {
            let class = classes + class_index as u32 * 0x14;
            let types = tree + 0x100 + (mode_index * 2 + class_index) as u32 * 0x80;
            word(mem, class, class_name);
            word(mem, class + 4, 2);
            word(mem, class + 8, types);
            for (type_index, type_name) in [3, ANY].into_iter().enumerate() {
                let kind = types + type_index as u32 * 0x34;
                let overlay = tree + 0x400;
                word(mem, kind, type_name);
                word(mem, kind + offset, u32::from(!only_any_overlay || type_name == ANY));
                word(mem, kind + offset + 4, overlay);
                word(mem, overlay, 4);
                word(mem, overlay + 4, 0x0002_ffff);
                word(mem, kind + 0x24, 2);
                word(mem, kind + 0x28, tree + 0x420);
                word(mem, tree + 0x420, 0);
                word(mem, tree + 0x424, 1);
            }
        }
    }
}

fn lookup_cases(h: &mut Harness<'_>, entry: u32, offset: u32) {
    const ANY: u32 = 0x0300_00d9;
    for (seed, class, kind, wildcard_type) in [
        (0, 2, 3, false),
        (1, 2, 3, true),
        (2, u32::MAX, 3, false),
        (3, 2, 99, true),
    ] {
        let mut requests = 0;
        let mem = h.lookup_case(entry, seed, |c, m| {
            graphs(m);
            lookup_tree(m, GRAPH, DATA + 0x8000, wildcard_type, offset);
            lookup_tree(m, PARENT, DATA + 0x9000, false, offset);
            m.bytes[(RESOURCES + 0x10) as usize] = 0;
            m.bytes[(RESOURCES + 20 + 0x10) as usize] = 1;
            m.bytes[0x510c20] = 0; // bypass the streaming cache for the clip
            c.eax = 4;
            for (i, value) in [GRAPH, VIEW, 1, class, kind, VIEW + 4, VIEW + 8, VIEW + 12].into_iter().enumerate() {
                word(m, STACK + 4 + i as u32 * 4, value);
            }
        }, |regs| {
            requests += 1;
            assert_eq!(regs.eax, RESOURCES + 20);
            assert_eq!(regs.ecx as u8, 1);
        });
        if seed == 2 {
            assert_eq!(mem.read_u32(VIEW), Some(u32::MAX));
            assert_eq!(requests, 0);
        } else {
            assert_eq!(mem.read_u32(VIEW), Some(0x0002_ffff));
            assert_eq!(mem.read_u32(VIEW + 4), Some(1));
            assert_eq!(mem.read_u32(VIEW + 8), Some(2));
            assert_eq!(mem.read_u32(VIEW + 12), Some(if wildcard_type { ANY } else { 3 }));
            if seed == 0 {
                assert_eq!(requests, 20);
            }
        }
    }
    // A wholly empty hierarchy exhausts the exact/any cursor.
    let mem = h.lookup_case(entry, 4, |c, m| {
        c.eax = 4;
        word(m, GRAPH + 0x34, 0);
        for (i, value) in [GRAPH, VIEW, 1, 2, 3, VIEW + 4, VIEW + 8, VIEW + 12].into_iter().enumerate() {
            word(m, STACK + 4 + i as u32 * 4, value);
        }
    }, |_| unreachable!("missing overlay requested a resource"));
    assert_eq!(mem.read_u32(VIEW), Some(u32::MAX));
}
