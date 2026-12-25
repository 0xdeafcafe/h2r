use super::*;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

/// The static records and the name pool's type data.
const STATICS: (u32, usize) = (0x46_1000, 0x1000);
const GLOBALS: (u32, usize) = (0x48_0000, 0x1000);
const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
const REGIONS: [(u32, usize); 3] = [STATICS, GLOBALS, HEAP];
const SP: u32 = 0x60_f000;
const CASES: u32 = 384;

const STREAM: u32 = 0x60_0000;
/// A writer used as a stream's writer or a buffered writer's sink.
const SINK: u32 = 0x60_0100;
const SINK_VT: u32 = 0x60_0140;
const BUFFERED: u32 = 0x60_0200;
const POOL_OBJECT: u32 = 0x60_0300;
const NAMED: u32 = 0x60_0400;
const ALLOCATOR: u32 = 0x60_0500;
const ALLOCATOR_VT: u32 = 0x60_0540;
const FS: u32 = 0x60_0600;
const CREATED: u32 = 0x60_0700;
const RESULT: u32 = 0x60_0800;
const TEXT: u32 = 0x60_0900;
/// Bytes a sink's status query points into.
const STATUS: u32 = 0x60_0a00;
const BUFFER: u32 = 0x60_1000;
const CHUNK: u32 = 0x60_2000;

const DELETE: u32 = 0x30_0000;
const SINK_GOOD: u32 = 0x30_0010;
const SINK_WRITE: u32 = 0x30_0020;
const SINK_FLUSH: u32 = 0x30_0030;
const CHUNK_ALLOCATE: u32 = 0x30_0040;
const CHUNK_FREE: u32 = 0x30_0050;
const BUFFER_ALLOCATE: u32 = 0x30_0060;
const BUFFER_FREE: u32 = 0x30_0070;
const OBJECT_ALLOCATE: u32 = 0x30_0080;
const VIRTUALS: [(u32, u32); 9] = [
    (DELETE, 4),
    (SINK_GOOD, 4),
    (SINK_WRITE, 8),
    (SINK_FLUSH, 0),
    (CHUNK_ALLOCATE, 8),
    (CHUNK_FREE, 4),
    (BUFFER_ALLOCATE, 12),
    (BUFFER_FREE, 4),
    (OBJECT_ALLOCATE, 8),
];

/// `esp` on entry to the map's validity query, one value per method.
const NAME_QUERY: u32 = SP - 0x14;
const SET_NAME_QUERY: u32 = SP - 0x18;
const POOL_QUERY: u32 = SP - 0x2c;
/// `esp` on entry to the sink's write from the two buffering loops.
const FLUSH_WRITE: u32 = SP - 0x18;
const DRAIN_WRITE: u32 = SP - 0x1c;

type Put<'a> = &'a mut dyn FnMut(u32, u32);

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut write = None;
    let eax = match target {
        0x27_9740 => 0x5500_0000 | (k / 7 % 2),
        0x2d_9370 => k % 5,
        0x2d_9240 => 0,
        0x2d_92a0 => cpu.esi.wrapping_add(1),
        0x2d_92d0 => {
            write = Some(match cpu.esp {
                NAME_QUERY => (SP + 4, k % 2),
                SET_NAME_QUERY => (cpu.eax, k % 2),
                POOL_QUERY => (cpu.eax, u32::from(cpu.esi < k % 3)),
                _ => unreachable!("validity query"),
            });
            0x5500_0000 | k
        }
        0x2d_8d80 => k % 9,
        0x2d_8e10 => TEXT + 0x40,
        SINK_GOOD => STATUS + k / 2 % 4,
        SINK_WRITE if matches!(cpu.esp, FLUSH_WRITE | DRAIN_WRITE) => {
            let written = match cpu.esp {
                FLUSH_WRITE => cpu.esi,
                _ => cpu.edi,
            };
            let left = cpu.ebx.wrapping_sub(written);
            match k % 11 {
                9 if written != 0 => 0,
                9 => left.min(1),
                10 => 0,
                _ => left.min(1 + k % 5),
            }
        }
        SINK_WRITE => 0,
        CHUNK_ALLOCATE => CHUNK,
        BUFFER_ALLOCATE => BUFFER,
        OBJECT_ALLOCATE => CREATED,
        _ => 0x5500_0000 | k,
    };
    cpu.eax = eax;
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    write
}

/// A referenced object's `{memory size, count}` word.
fn counted(at: u32, count: u32, put: Put) {
    put(at + 4, 0x40 | count << 16);
}

fn shared(k: u32, put: Put) {
    put(MEMORY, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VT);
    for (slot, target) in [
        CHUNK_ALLOCATE,
        CHUNK_FREE,
        BUFFER_ALLOCATE,
        BUFFER_FREE,
        OBJECT_ALLOCATE,
    ]
    .into_iter()
    .enumerate()
    {
        put(ALLOCATOR_VT + slot as u32 * 4, target);
    }
    for (slot, target) in [DELETE, SINK_GOOD, SINK_WRITE, SINK_FLUSH]
        .into_iter()
        .enumerate()
    {
        put(SINK_VT + slot as u32 * 4, target);
    }
    put(SINK, SINK_VT);
    counted(SINK, k % 3, put);
    put(STREAM + 8, SINK);
    put(0x48_011c, POOL_OBJECT);
    for i in 0..4 {
        put(STATUS + i * 4, 0x0100_0100 >> (i * 8));
    }
}

fn buffered(entry: u32, k: u32, put: Put) {
    let sink = if k % 4 == 3 { 0 } else { SINK };
    let capacity = 1 + k % 7;
    let fill = k / 7 % (capacity + 1);
    put(BUFFERED + 8, sink);
    put(BUFFERED + 0xc, BUFFER);
    put(BUFFERED + 0x10, fill);
    put(BUFFERED + 0x14, capacity);
    put(BUFFERED + 0x18, k / 5 % 2);
    if entry == 0x2d_9ce0 {
        put(BUFFERED + 0x10, k / 3 % 12);
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    cpu.fs_base = FS;
    put(SP, HARNESS_EXIT);
    shared(k, put);
    let mut args = [k, k + 1, k + 2];
    match entry {
        0x2d_7120 => {
            cpu.ecx = POOL_OBJECT;
            args = [NAMED, TEXT, k % 40];
        }
        0x2d_7180 => {
            cpu.ecx = POOL_OBJECT;
            args[0] = NAMED;
            args[1] = if k / 2 % 2 == 0 { 0 } else { TEXT };
        }
        0x2d_7210 => {
            cpu.ecx = NAMED;
            put(NAMED + 4, (k % 2) << 15 | 0x21);
            args = [TEXT, k % 40, 0];
        }
        0x2d_7240 => {
            cpu.ecx = NAMED;
            args[0] = if k % 3 == 0 { 0 } else { TEXT };
        }
        0x2d_7270 | 0x2d_72f0 => cpu.ecx = POOL_OBJECT,
        0x2d_88a0 => cpu.ecx = CREATED,
        0x2d_8910 => {
            put(0x48_0150, CHUNK);
            put(0x48_015c, CHUNK + 0x100 * (k % 3));
            args[0] = 0x100 * (k / 3 % 3);
        }
        0x2d_8e70 => {
            cpu.ecx = STREAM;
            if k % 4 == 3 {
                put(STREAM + 8, 0);
            }
        }
        0x2d_8ef0 | 0x2d_8f60 | 0x2d_8fb0 | 0x2d_9060 => cpu.ecx = STREAM,
        0x2d_8f10 => {
            cpu.ecx = STREAM;
            args[0] = if k % 3 == 0 { 0 } else { TEXT };
        }
        0x2d_9000 => args = [STREAM, TEXT, k],
        0x2d_9070 => args[0] = STREAM,
        0x2d_9090 => {
            cpu.ecx = STREAM;
            args[0] = SINK;
        }
        0x2d_90e0 => {
            cpu.ecx = STREAM;
            args = [BUFFER, k % 32, k % 2];
        }
        0x2d_9ce0 | 0x2d_9e00 | 0x2d_9e40 => {
            cpu.ecx = BUFFERED;
            buffered(entry, k, put);
            args[0] = RESULT;
        }
        0x2d_9d30 => {
            cpu.ecx = BUFFERED;
            buffered(entry, k, put);
            args = [TEXT, k / 3 % 20, 0];
        }
        0x2d_9f00 => {
            cpu.ecx = BUFFERED;
            args = [BUFFER, k % 32, 0xaabb_cc00 | (k / 2 % 2)];
        }
        0x2d_9f80 => {
            cpu.ecx = BUFFERED;
            args = [if k % 3 == 0 { 0 } else { SINK }, k % 64, 0];
        }
        _ => {}
    }
    for (i, value) in args.into_iter().enumerate() {
        put(SP + 4 + i as u32 * 4, value);
    }
}

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 2282);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc < end));
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_io_method_matches_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: CASES,
            world,
            answer,
        },
    );
}
