//! The resource cache's request, starter, wait and get paths: dedupe and
//! age refresh, the two starter passes, the wait's sleep and yield, and
//! the resident and blocking arms of the get.
use super::*;

const RECORD: u32 = DATA + 0x100;
const R: u32 = DATA + 0x2000;
const P: u32 = DATA + 0x2400;
const C: u32 = DATA + 0x2800;
const ENTRIES: u32 = DATA + 0x2c00;
const CACHE_DATA: u32 = 0x0070_0000;
/// Every request stub answers with `find` first: -1, no pending request.
const NO_REQUEST: u32 = u32::MAX;

/// A datum array header of `size`-byte elements with `live` slots.
fn array(mem: &mut FlatMemory, header: u32, base: u32, size: u32, live: &[u32]) {
    word(mem, header + 0x24, size);
    word(mem, header + 0x38, live.iter().max().map_or(0, |&i| i + 1));
    word(mem, header + 0x44, base);
    word(mem, header + 0x48, header + 0x80);
    for &i in live {
        let bit = header + 0x80 + 4 * (i / 32);
        let mask = mem.read_u32(bit).unwrap_or(0) | 1 << (i % 32);
        word(mem, bit, mask);
        half(mem, base + size * i, (0x8000 + i) as u16);
    }
}

fn element(mem: &mut FlatMemory, base: u32, size: u32, i: u32, priority: u32, target: u32) {
    word(mem, base + size * i + 4, priority);
    word(mem, base + size * i + 8, target);
}

pub(super) fn cases(h: &mut Harness<'_>) {
    find_cases(h);
    request_cases(h);
    finish_cases(h);
    get_cases(h);
    start_cases(h);
}

fn find_cases(h: &mut Harness<'_>) {
    for (seed, entry, live, targets) in [
        (0, u32::MAX, &[0u32, 1][..], &[RECORD + 0x40, RECORD + 0x50][..]),
        (1, u32::MAX, &[1], &[RECORD]),
        (2, 3, &[], &[]),
        (3, u32::MAX, &[0, 1], &[RECORD, RECORD + 0x60]),
        (4, u32::MAX, &[], &[]),
        (5, u32::MAX, &[32], &[RECORD]),
    ] {
        h.case(0x123680, seed, |c, m| {
            c.ebx = RECORD;
            word(m, RECORD + 0xc, entry);
            word(m, 0x4e3b4c, R);
            array(m, R, R + 0x100, 0x10, live);
            for (i, &target) in targets.iter().enumerate() {
                element(m, R + 0x100, 0x10, live[i], 2, target);
            }
        }, |target, _, _, _| panic!("find called {target:#x}"));
    }
}

fn request_cases(h: &mut Harness<'_>) {
    // The cache off: nothing happens.
    h.case(0x1236f0, 0, |c, m| {
        c.eax = RECORD;
        m.bytes[0x510c21] = 0;
    }, |target, _, _, _| panic!("idle request called {target:#x}"));

    // A held entry: the age refresh, span over and under the cost.
    for (seed, age, priority) in [(1, 50u32, 1), (2, 95, 1), (7, 90, 0), (8, 101, 0)] {
        h.case(0x1236f0, seed, |c, m| {
            c.eax = RECORD;
            c.ecx = priority;
            m.bytes[0x510c21] = 1;
            word(m, RECORD + 0xc, 2);
            word(m, 0x4e3b54, C);
            word(m, C + 0x64, ENTRIES);
            word(m, ENTRIES + 0x44, ENTRIES + 0x100);
            word(m, C + 0x38, 100);
            word(m, ENTRIES + 0x100 + 2 * 0x18 + 0x14, age);
            word(m, 0x468814 + if priority == 0 { 24 } else { 12 }, 10);
        }, |target, _, _, _| panic!("refresh called {target:#x}"));
    }

    // A pending request already targets the record.
    h.case(0x1236f0, 3, |c, m| {
        c.eax = RECORD;
        m.bytes[0x510c21] = 1;
        word(m, RECORD + 0xc, u32::MAX);
    }, |target, site, c, _| {
        assert_eq!((target, site), (0x123680, 0x123718));
        c.eax = 0x8001_0000;
        0
    });

    // A fresh request: the enqueue fills it and tail-jumps the starter.
    h.case(0x1236f0, 4, |c, m| {
        c.eax = RECORD;
        c.ecx = 5;
        m.bytes[0x510c21] = 1;
        word(m, RECORD + 0xc, u32::MAX);
        word(m, 0x4e3b4c, R);
        word(m, R + 0x44, R + 0x100);
    }, |target, site, c, _| match target {
        0x123680 => {
            c.eax = NO_REQUEST;
            0
        }
        _ => {
            assert_eq!((target, site), (0x16b840, 0x123728));
            c.eax = 0x8002_0003;
            0
        }
    });

    // The array is full: the warning is throttled by the clock.
    for (seed, now, until) in [(5, 90u32, 100u32), (6, 0x1000, 0x100)] {
        h.case(0x1236f0, seed, |c, m| {
            c.eax = RECORD;
            m.bytes[0x510c21] = 1;
            word(m, RECORD + 0xc, u32::MAX);
            word(m, 0x55e71c, until);
        }, move |target, site, c, _| match target {
            0x123680 => {
                c.eax = NO_REQUEST;
                0
            }
            0x16b840 => {
                c.eax = NO_REQUEST;
                0
            }
            _ => {
                assert_eq!(target, 0x3314b0);
                assert!(site == 0x12374d || (seed == 6 && site == 0x12375a));
                c.eax = now;
                0
            }
        });
    }
}

fn finish_cases(h: &mut Harness<'_>) {
    // No block: nothing to wait on.
    h.case(0x1237a0, 0, |c, m| {
        c.edi = P + 0x40;
        word(m, P + 0x48, u32::MAX);
    }, |target, _, _, _| panic!("detached wait called {target:#x}"));

    // The read already finished: detach without sleeping.
    h.case(0x1237a0, 1, |c, m| {
        c.edi = P + 0x40;
        word(m, P + 0x48, 2);
        m.bytes[(P + 0x44) as usize] = 1;
    }, |target, _, _, _| panic!("done wait called {target:#x}"));

    // One sleep finishes it.
    h.case(0x1237a0, 2, |c, m| {
        c.edi = P + 0x40;
        word(m, P + 0x48, 2);
        m.bytes[(P + 0x44) as usize] = 0;
    }, |target, site, _, m| {
        assert_eq!((target, site), (0x120ce0, 0x1237b9));
        m.bytes[(P + 0x44) as usize] = 1;
        4
    });

    // The sleep does not; the yield's turn does.
    h.case(0x1237a0, 3, |c, m| {
        c.edi = P + 0x40;
        word(m, P + 0x48, 2);
        m.bytes[(P + 0x44) as usize] = 0;
    }, |target, site, _, m| {
        if target == 0x120ce0 {
            assert_eq!(site, 0x1237b9);
            4
        } else {
            assert_eq!((target, site), (0x2d2084, 0x1237cc));
            m.bytes[(P + 0x44) as usize] = 1;
            0
        }
    });
}

fn get_cases(h: &mut Harness<'_>) {
    let cache = |m: &mut FlatMemory| {
        word(m, 0x4e3b54, C);
        word(m, 0x4e3b50, CACHE_DATA);
        word(m, C + 0x34, 5);
        word(m, C + 0x38, 100);
        word(m, C + 0x64, ENTRIES);
        word(m, ENTRIES + 0x44, ENTRIES + 0x100);
        word(m, ENTRIES + 0x100 + 2 * 0x18 + 0x14, 7);
        word(m, ENTRIES + 0x100 + 2 * 0x18 + 8, 3);
    };

    // Resident: the pending request drops, the wait detaches, the age
    // touches and the data address returns.
    h.case(0x1237e0, 0, |c, m| {
        c.eax = RECORD;
        cache(m);
        word(m, RECORD + 0xc, 2);
        word(m, 0x4e3b48, P);
        word(m, P + 0x44, P + 0x100);
        word(m, P + 0x100 + 2 * 0x10 + 8, 9);
        m.bytes[(P + 0x100 + 2 * 0x10 + 4) as usize] = 1;
    }, |target, site, c, _| match target {
        0x123680 => {
            assert_eq!(site, 0x1237ec);
            c.eax = 0x8001_0000;
            0
        }
        0x16ba40 => {
            assert_eq!(site, 0x1237fc);
            0
        }
        0x1237a0 => {
            assert_eq!(site, 0x123860);
            c.eax = 1;
            0
        }
        _ => panic!("resident get called {target:#x}"),
    });

    // Blocking: the load coordinator places and reads the entry.
    h.case(0x1237e0, 1, |c, m| {
        c.eax = RECORD;
        cache(m);
        word(m, RECORD + 0xc, u32::MAX);
        word(m, 0x4e3b48, P);
        word(m, P + 0x44, P + 0x100);
    }, |target, site, c, m| match target {
        0x123680 => {
            c.eax = NO_REQUEST;
            0
        }
        0x1234a0 => {
            assert_eq!(site, 0x12380e);
            c.eax = 0x9000_0004;
            8
        }
        0x16b910 => {
            assert_eq!(site, 0x12381b);
            c.eax = 0x8002_0004;
            0
        }
        0x1235b0 => {
            assert_eq!(site, 0x123845);
            // The read completes the entry the record names.
            word(m, RECORD + 0xc, 2);
            8
        }
        _ => panic!("blocking get called {target:#x}"),
    });
}

fn start_cases(h: &mut Harness<'_>) {
    // Not accepting, and the queue too deep: straight out.
    for (seed, accepting, depth) in [(0, 0u8, 0u32), (1, 1, 0x1a)] {
        h.case(0x1239d0, seed, |c, m| {
            word(m, 0x4e3b4c, R);
            m.bytes[(R + 0x29) as usize] = accepting;
            word(m, 0x4e28f0, depth);
        }, |target, _, _, _| panic!("idle starter called {target:#x}"));
    }

    // Pass one filters to priority one, places and reads; pass two takes
    // the rest at their own priority. The count stops a pass at eight.
    let mut indices = [0u32, 1, 2, 5, u32::MAX, 1, 2, u32::MAX].into_iter();
    let mut placed = 0;
    h.case(0x1239d0, 2, |c, m| {
        word(m, 0x4e3b4c, R);
        m.bytes[(R + 0x29) as usize] = 1;
        word(m, 0x4e28f0, 0);
        array(m, R, R + 0x100, 0x10, &[0, 1, 2, 5]);
        element(m, R + 0x100, 0x10, 0, 1, RECORD);
        element(m, R + 0x100, 0x10, 1, 7, RECORD + 0x20);
        element(m, R + 0x100, 0x10, 2, 2, RECORD + 0x10);
        element(m, R + 0x100, 0x10, 5, 1, RECORD + 0x30);
        // The first target has an entry; the others do not.
        word(m, RECORD + 0xc, 4);
        word(m, RECORD + 0x10 + 0xc, u32::MAX);
        word(m, RECORD + 0x20 + 0xc, 4);
        word(m, RECORD + 0x30 + 0xc, u32::MAX);
        m.bytes[0x510c21] = 1;
    }, move |target, site, c, _| match target {
        0x123970 => {
            assert_eq!(site, 0x1239f8);
            c.eax = 0;
            0
        }
        0x16bc00 => {
            assert!([0x123a0b, 0x123a8c].contains(&site));
            c.eax = indices.next().unwrap();
            0
        }
        0x123550 => {
            assert!([0x123a52, 0x123ace].contains(&site));
            placed += 1;
            c.eax = 0x6000_0000 + placed;
            0
        }
        0x1235b0 => {
            assert!([0x123a62, 0x123add].contains(&site), "read site {site:#x}");
            8
        }
        0x16ba40 => {
            assert!([0x123a6f, 0x123aea].contains(&site));
            0
        }
        _ => panic!("starter called {target:#x}"),
    });

    // A count of eight stops each pass before it starts one.
    let mut full = [5u32, 5].into_iter();
    h.case(0x1239d0, 3, |c, m| {
        word(m, 0x4e3b4c, R);
        m.bytes[(R + 0x29) as usize] = 1;
        word(m, 0x4e28f0, 0);
        array(m, R, R + 0x100, 0x10, &[5]);
        element(m, R + 0x100, 0x10, 5, 1, RECORD + 0x30);
        word(m, RECORD + 0x30 + 0xc, u32::MAX);
        m.bytes[0x510c21] = 1;
    }, move |target, site, c, _| match target {
        0x123970 => {
            c.eax = 8;
            0
        }
        0x16bc00 => {
            assert!([0x123a0b, 0x123a8c].contains(&site));
            c.eax = full.next().unwrap();
            0
        }
        _ => panic!("full starter called {target:#x}"),
    });

    // A refused place in pass two, and a live-switch refusal, both leave
    // the request for the next frame.
    for (seed, live, priority) in [(4u32, 0u8, 1), (5, 1, 3), (6, 1, 1)] {
        let mut indices = [1u32, u32::MAX, 1, u32::MAX].into_iter();
        h.case(0x1239d0, seed, |c, m| {
            word(m, 0x4e3b4c, R);
            m.bytes[(R + 0x29) as usize] = 1;
            word(m, 0x4e28f0, 0);
            array(m, R, R + 0x100, 0x10, &[1]);
            element(m, R + 0x100, 0x10, 1, priority, RECORD);
            word(m, RECORD + 0xc, u32::MAX);
            m.bytes[0x510c21] = live;
        }, move |target, site, c, _| match target {
            0x123970 => {
                c.eax = 0;
                0
            }
            0x16bc00 => {
                assert!([0x123a0b, 0x123a8c].contains(&site));
                c.eax = indices.next().unwrap();
                0
            }
            0x123550 => {
                assert!(site == 0x123ace || (seed == 6 && site == 0x123a52));
                c.eax = 0;
                0
            }
            _ => panic!("refused starter called {target:#x}"),
        });
    }
}
