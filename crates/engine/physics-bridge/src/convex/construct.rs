//! Building the convex vertices shape: copying source vertices into its
//! blocks of four, its bounds, and its construction record.

use x87::abi::arith_op;

use crate::shape_math::{M, R, Step};

const ALLOCATOR: u32 = 0x48_0118;
const RESERVE: u32 = 0x2d_9160;
const BLOCK: u32 = 0x30;
/// The memory class passed to the allocator.
const ARRAY_CLASS: u32 = 0x12;
const CAPACITY: u32 = 0x7fff_ffff;

/// The shape's bounds: its stored half extents and centre, grown by the
/// radius and a tolerance.
pub(super) fn bounds(m: &mut M, pc: u32) -> Step {
    if pc != 0x2f_d8a0 {
        m.c.esp = m.add(m.c.esp, 0x14);
        return m.ret(0x2f_d8c5, 0xc);
    }
    m.c.eax = m.stack(0x2f_d8a0, 0xc)?;
    m.fld(0x2f_d8a4, 0x144, m.sp(8))?;
    m.farith(0x2f_d8a8, 0x041, arith_op::ADD, m.c.ecx.wrapping_add(0xc))?;
    m.push(0x2f_d8ab, m.c.eax)?;
    m.c.eax = m.stack(0x2f_d8ac, 8)?;
    m.push(0x2f_d8b0, m.c.ecx)?;
    m.c.edx = m.c.ecx.wrapping_add(0x20);
    m.fst(0x2f_d8b4, 0x11c, m.sp(0), true)?;
    m.push(0x2f_d8b7, m.c.edx)?;
    m.c.ecx = m.add(m.c.ecx, 0x10);
    m.push(0x2f_d8bb, m.c.ecx)?;
    m.push(0x2f_d8bc, m.c.eax)?;
    m.call(0x2f_d8bd, 0x1c_e210, 0x2f_d8c2)
}

/// Where one vertex's three words are read, and written to the block array.
struct Store {
    /// For each of x, y and z: the source load, the block array load and the
    /// block store.
    words: [(u32, u32, u32); 3],
}

const UNROLLED: [Store; 4] = [
    Store {
        words: [
            (0x2f_db10, 0x2f_db22, 0x2f_db24),
            (0x2f_db27, 0x2f_db2a, 0x2f_db2c),
            (0x2f_db30, 0x2f_db33, 0x2f_db35),
        ],
    },
    Store {
        words: [
            (0x2f_db3c, 0x2f_db53, 0x2f_db55),
            (0x2f_db58, 0x2f_db5b, 0x2f_db5d),
            (0x2f_db61, 0x2f_db64, 0x2f_db66),
        ],
    },
    Store {
        words: [
            (0x2f_db71, 0x2f_db86, 0x2f_db88),
            (0x2f_db8b, 0x2f_db8e, 0x2f_db90),
            (0x2f_db94, 0x2f_db97, 0x2f_db99),
        ],
    },
    Store {
        words: [
            (0x2f_dba4, 0x2f_dbbb, 0x2f_dbbd),
            (0x2f_dbc0, 0x2f_dbc3, 0x2f_dbc5),
            (0x2f_dbc9, 0x2f_dbcc, 0x2f_dbce),
        ],
    },
];

const REMAINDER: Store = Store {
    words: [
        (0x2f_dbf7, 0x2f_dc09, 0x2f_dc0b),
        (0x2f_dc0e, 0x2f_dc11, 0x2f_dc13),
        (0x2f_dc17, 0x2f_dc1a, 0x2f_dc1c),
    ],
};

const PADDING: Store = Store {
    words: [
        (0x2f_dc40, 0x2f_dc52, 0x2f_dc54),
        (0x2f_dc59, 0x2f_dc57, 0x2f_dc5c),
        (0x2f_dc62, 0x2f_dc60, 0x2f_dc65),
    ],
};

/// Copy the vertex at EAX into slot `index` of the block array whose data
/// pointer is at ESI, returning its z word.
fn store_vertex(m: &mut M, at: &Store, index: u32) -> R<u32> {
    let slot = (index >> 2)
        .wrapping_mul(BLOCK)
        .wrapping_add((index & 3) * 4);
    let mut word = 0;
    for (i, &(load, array, store)) in at.words.iter().enumerate() {
        let i = i as u32;
        word = m.r32(load, m.c.eax.wrapping_add(i * 4))?;
        let data = m.r32(array, m.c.esi)?;
        m.w32(store, data.wrapping_add(slot).wrapping_add(i * 0x10), word)?;
    }
    Ok(word)
}

/// The capacity to reserve, in EAX, when the one there is short of the count in
/// EBX: double it, or take the count if that is larger.
fn grown(m: &mut M) -> bool {
    let count = m.c.ebx;
    m.cmp(m.c.eax, count);
    let short = m.less();
    if short {
        m.c.eax = m.add(m.c.eax, m.c.eax);
        m.cmp(count, m.c.eax);
        if !m.less() {
            m.c.eax = count;
        }
    }
    short
}

/// Copy `(source, stride, count)` into blocks of four, repeating the last
/// vertex to fill the final block, then take the bounds.
pub(super) fn copy_vertices(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_daa0 => begin_copy(m),
        0x2f_daee => {
            m.c.esp = m.add(m.c.esp, 0xc);
            copy(m)
        }
        _ => store_bounds(m),
    }
}

fn begin_copy(m: &mut M) -> Step {
    m.frame(0x2f_daa0)?;
    m.c.esp = m.sub(m.c.esp, 0x34);
    m.push(0x2f_daa9, m.c.ebx)?;
    m.push(0x2f_daaa, m.c.esi)?;
    m.push(0x2f_daab, m.c.edi)?;
    m.c.edi = m.arg(0x2f_daac, 0x10)?;
    m.c.eax = m.c.edi.wrapping_add(3);
    m.c.eax = m.and(m.c.eax, !3);
    m.w32(0x2f_dab5, m.sp(0x18), m.c.eax)?;
    m.c.edx = ((m.c.eax as i32) >> 31) as u32;
    m.c.edx = m.and(m.c.edx, 3);
    m.c.eax = m.add(m.c.eax, m.c.edx);
    m.c.ebx = m.c.eax;
    m.c.esi = m.c.ecx.wrapping_add(0x30);
    m.w32(0x2f_dac4, m.c.ecx.wrapping_add(0xd0), m.c.edi)?;
    m.c.eax = m.r32(0x2f_daca, m.c.esi.wrapping_add(8))?;
    m.c.ebx = m.sar(m.c.ebx, 2);
    m.c.eax = m.and(m.c.eax, CAPACITY);
    m.w32(0x2f_dad7, m.sp(0x1c), m.c.ecx)?;
    if grown(m) {
        m.push(0x2f_dae5, BLOCK)?;
        m.push(0x2f_dae7, m.c.eax)?;
        m.push(0x2f_dae8, m.c.esi)?;
        return m.call(0x2f_dae9, RESERVE, 0x2f_daee);
    }
    copy(m)
}

fn copy(m: &mut M) -> Step {
    m.c.eax = m.arg(0x2f_daf1, 8)?;
    m.c.ecx = 0;
    m.test(0);
    m.cmp(m.c.edi, 4);
    let few = m.less();
    m.w32(0x2f_daf9, m.c.esi.wrapping_add(4), m.c.ebx)?;
    if !few {
        copy_fours(m)?;
    }
    m.cmp(m.c.ecx, m.c.edi);
    if m.less() {
        // A counted loop up to the vertex count.
        loop {
            let index = m.c.ecx;
            store_vertex(m, &REMAINDER, index)?;
            m.c.ebx = m.arg(0x2f_dc20, 0xc)?;
            m.c.edi = m.arg(0x2f_dc23, 0x10)?;
            m.c.eax = m.add(m.c.eax, m.c.ebx);
            m.c.ecx = m.inc(m.c.ecx);
            m.cmp(m.c.ecx, m.c.edi);
            if !m.less() {
                break;
            }
        }
    }
    pad(m)?;
    bounds_call(m)
}

fn copy_fours(m: &mut M) -> R {
    m.w32(0x2f_db02, m.sp(0x14), 1)?;
    // A counted loop of four vertices a pass.
    loop {
        for (i, at) in UNROLLED.iter().enumerate() {
            let index = m.c.ecx.wrapping_add(i as u32);
            store_vertex(m, at, index)?;
            if i < 3 {
                m.c.edx = m.arg(0x2f_db39, 0xc)?;
                m.c.eax = m.add(m.c.eax, m.c.edx);
            }
        }
        m.c.edx = m.stack(0x2f_dbd2, 0x14)?;
        m.c.edi = m.arg(0x2f_dbd6, 0x10)?;
        m.c.ebx = m.arg(0x2f_dbd9, 0xc)?;
        m.c.edx = m.add(m.c.edx, 4);
        m.w32(0x2f_dbdf, m.sp(0x14), m.c.edx)?;
        m.c.ecx = m.add(m.c.ecx, 4);
        m.c.edx = m.c.edi.wrapping_sub(3);
        m.c.eax = m.add(m.c.eax, m.c.ebx);
        m.cmp(m.c.ecx, m.c.edx);
        if !m.less() {
            return Ok(());
        }
    }
}

/// Repeat the last vertex up to the next multiple of four.
fn pad(m: &mut M) -> R {
    m.c.ebx = m.arg(0x2f_dc2d, 0xc)?;
    m.c.edx = m.stack(0x2f_dc30, 0x18)?;
    m.c.eax = m.sub(m.c.eax, m.c.ebx);
    m.cmp(m.c.ecx, m.c.edx);
    if !m.less() {
        return Ok(());
    }
    // A counted loop of at most three vertices.
    loop {
        let index = m.c.ecx;
        m.c.ebx = store_vertex(m, &PADDING, index)?;
        m.c.edx = m.stack(0x2f_dc69, 0x18)?;
        m.c.ecx = m.inc(m.c.ecx);
        m.cmp(m.c.ecx, m.c.edx);
        if !m.less() {
            break;
        }
    }
    m.c.edi = m.arg(0x2f_dc72, 0x10)?;
    Ok(())
}

fn bounds_call(m: &mut M) -> Step {
    m.c.ecx = m.arg(0x2f_dc75, 0xc)?;
    m.c.edx = m.arg(0x2f_dc78, 8)?;
    m.c.eax = m.sp(0x20);
    m.push(0x2f_dc7f, m.c.eax)?;
    m.push(0x2f_dc80, m.c.ecx)?;
    m.push(0x2f_dc81, m.c.edi)?;
    m.push(0x2f_dc82, m.c.edx)?;
    m.call(0x2f_dc83, 0x2f_e730, 0x2f_dc88)
}

/// Turn the minimum and maximum on the stack into the centre at `+20h` and
/// half extents at `+10h`.
fn store_bounds(m: &mut M) -> Step {
    m.c.eax = m.stack(0x2f_dc88, 0x2c)?;
    let shape = m.c.eax;
    let (centre, extents) = (shape.wrapping_add(0x20), shape.wrapping_add(0x10));
    m.load_ps(0x2f_dc8c, 2, m.sp(0x30))?;
    m.load_ps(0x2f_dc91, 1, m.sp(0x40))?;
    m.movaps(0, 2);
    m.packed(0x2f_dc99, simd::addps, 0, m.x(1))?;
    m.store_ps(0x2f_dc9c, 0, centre)?;
    m.load_ps(0x2f_dca0, 3, centre)?;
    m.w32(0x2f_dca4, m.sp(0x2c), 0.5f32.to_bits())?;
    m.load_ss(0x2f_dcac, 0, m.sp(0x2c))?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.packed(0x2f_dcb5, simd::subps, 1, m.x(2))?;
    m.movaps(4, 0);
    m.shufps(4, 0, 0);
    m.packed(0x2f_dcbf, simd::mulps, 4, m.x(3))?;
    m.store_ps(0x2f_dcc2, 4, centre)?;
    m.c.edi = m.pop(0x2f_dcc6)?;
    m.store_ps(0x2f_dcc7, 1, extents)?;
    m.load_ps(0x2f_dccb, 1, extents)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0);
    m.c.esi = m.pop(0x2f_dcd6)?;
    m.packed(0x2f_dcd7, simd::mulps, 2, m.x(1))?;
    m.store_ps(0x2f_dcda, 2, extents)?;
    m.c.ebx = m.pop(0x2f_dcde)?;
    m.leave(0x2f_dcdf, 0xc)
}

/// The construction record: the base record, copies of the planes and, one
/// vertex at a time, of the vertices.
pub(super) fn record(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_d8d0 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x24);
            m.push(0x2f_d8d9, m.c.ebx)?;
            m.push(0x2f_d8da, m.c.esi)?;
            m.push(0x2f_d8db, m.c.edi)?;
            m.c.edi = m.arg(0x2f_d8dc, 8)?;
            m.push(0x2f_d8df, m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.call(0x2f_d8e2, 0x2f_c4e0, 0x2f_d8e7)
        }
        0x2f_d8e7 => size_planes(m),
        0x2f_d914 => allocate_planes(m),
        0x2f_d92b => {
            m.w32(pc, m.c.edi.wrapping_add(0x14), m.c.eax)?;
            m.c.eax = m.r32(0x2f_d92e, m.c.esi.wrapping_add(0xd8))?;
            m.w32(0x2f_d934, m.c.edi.wrapping_add(0x1c), m.c.eax)?;
            copy_planes(m)
        }
        _ => {
            m.c.edi = m.stack(pc, 0x1c)?;
            m.c.esp = m.add(m.c.esp, 0xc);
            copy_record_vertices(m)
        }
    }
}

fn size_planes(m: &mut M) -> Step {
    m.c.ecx = m.r32(0x2f_d8e7, m.c.edi.wrapping_add(0x1c))?;
    m.c.edx = m.r32(0x2f_d8ea, m.c.esi.wrapping_add(0xd8))?;
    m.c.eax = m.c.ecx;
    m.c.eax = m.and(m.c.eax, CAPACITY);
    m.cmp(m.c.eax, m.c.edx);
    if !m.less() {
        return copy_planes(m);
    }
    m.test(m.c.ecx);
    if m.sign_flag() {
        return allocate_planes(m);
    }
    m.c.ecx = m.r32(0x2f_d8ff, ALLOCATOR)?;
    m.c.edx = m.r32(0x2f_d905, m.c.ecx)?;
    m.push(0x2f_d907, ARRAY_CLASS)?;
    m.c.eax = m.shl(m.c.eax, 4);
    m.push(0x2f_d90c, m.c.eax)?;
    m.c.eax = m.r32(0x2f_d90d, m.c.edi.wrapping_add(0x14))?;
    m.push(0x2f_d910, m.c.eax)?;
    let target = m.r32(0x2f_d911, m.c.edx.wrapping_add(0x14))?;
    m.call(0x2f_d911, target, 0x2f_d914)
}

fn allocate_planes(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2f_d914, m.c.esi.wrapping_add(0xd8))?;
    m.c.ecx = m.r32(0x2f_d91a, ALLOCATOR)?;
    m.c.edx = m.r32(0x2f_d920, m.c.ecx)?;
    m.push(0x2f_d922, ARRAY_CLASS)?;
    m.c.eax = m.shl(m.c.eax, 4);
    m.push(0x2f_d927, m.c.eax)?;
    let target = m.r32(0x2f_d928, m.c.edx.wrapping_add(0x10))?;
    m.call(0x2f_d928, target, 0x2f_d92b)
}

fn copy_planes(m: &mut M) -> Step {
    m.c.ecx = m.r32(0x2f_d937, m.c.esi.wrapping_add(0xd8))?;
    m.c.eax = m.r32(0x2f_d93d, m.c.edi.wrapping_add(0x14))?;
    m.w32(0x2f_d940, m.c.edi.wrapping_add(0x18), m.c.ecx)?;
    m.c.edx = m.r32(0x2f_d943, m.c.esi.wrapping_add(0xd8))?;
    m.test(m.c.edx);
    m.c.ecx = m.r32(0x2f_d94b, m.c.esi.wrapping_add(0xd4))?;
    if !m.less_or_equal() {
        m.c.ecx = m.sub(m.c.ecx, m.c.eax);
        // A counted loop of EDX planes.
        loop {
            m.load_ps(0x2f_d955, 0, m.c.ecx.wrapping_add(m.c.eax))?;
            m.store_ps(0x2f_d959, 0, m.c.eax)?;
            m.c.eax = m.add(m.c.eax, 0x10);
            m.c.edx = m.dec(m.c.edx);
            if m.zero_flag() {
                break;
            }
        }
    }
    size_vertices(m)
}

/// Size the record's vertex array, whose header is at `+8`.
fn size_vertices(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2f_d962, m.c.edi.wrapping_add(0x10))?;
    m.c.ebx = m.r32(0x2f_d965, m.c.esi.wrapping_add(0xd0))?;
    m.c.edi = m.add(m.c.edi, 8);
    m.c.eax = m.and(m.c.eax, CAPACITY);
    m.cmp(m.c.eax, m.c.ebx);
    m.w32(0x2f_d975, m.sp(0x10), m.c.edi)?;
    if grown(m) {
        m.push(0x2f_d983, 0x10)?;
        m.push(0x2f_d985, m.c.eax)?;
        m.push(0x2f_d986, m.c.edi)?;
        return m.call(0x2f_d987, RESERVE, 0x2f_d98c);
    }
    copy_record_vertices(m)
}

/// Lane `lane` of the block vector at `at`, broadcast, stored at `to`.
fn gather(m: &mut M, pc: [u32; 2], at: u32, lane: u32, to: u32) -> R {
    m.load_ps(pc[0], 0, at)?;
    m.shufps(0, 0, 0x55 * lane as u8);
    m.store_ss(pc[1], 0, to)
}

fn copy_record_vertices(m: &mut M) -> Step {
    m.w32(0x2f_d993, m.c.edi.wrapping_add(4), m.c.ebx)?;
    m.c.eax = m.r32(0x2f_d996, m.c.esi.wrapping_add(0xd0))?;
    m.c.edi = 0;
    m.test(0);
    m.test(m.c.eax);
    if !m.less_or_equal() {
        m.w32(0x2f_d9a6, m.sp(0x2c), m.c.edi)?;
        m.c.ebx = 0;
        m.test(0);
        // A counted loop up to the vertex count.
        loop {
            record_vertex(m)?;
            m.c.eax = m.r32(0x2f_da7d, m.c.esi.wrapping_add(0xd0))?;
            m.c.edi = m.inc(m.c.edi);
            m.c.ebx = m.add(m.c.ebx, 0x10);
            m.cmp(m.c.edi, m.c.eax);
            if !m.less() {
                break;
            }
        }
    }
    m.c.edi = m.pop(0x2f_da8f)?;
    m.c.esi = m.pop(0x2f_da90)?;
    m.c.ebx = m.pop(0x2f_da91)?;
    m.leave(0x2f_da92, 4)
}

/// Gather vertex EDI from its block into `(x, y, z, 0)` and store it.
fn record_vertex(m: &mut M) -> R {
    let index = m.c.edi;
    let blocks = m.r32(0x2f_d9be, m.c.esi.wrapping_add(0x30))?;
    let block = blocks.wrapping_add(((index as i32) / 4) as u32 * BLOCK);
    let lane = index & 3;
    let (x, y, z) = (m.sp(0x14), m.sp(0x18), m.sp(0x1c));
    gather(m, [0x2f_d9c6, 0x2f_d9f7], block.wrapping_add(0x20), lane, z)?;
    gather(m, [0x2f_d9fb, 0x2f_da29], block.wrapping_add(0x10), lane, y)?;
    m.load_ps(0x2f_da2d, 0, block)?;
    m.shufps(0, 0, 0x55 * lane as u8);
    m.c.eax = m.r32(0x2f_da4e, y)?;
    m.store_ss(0x2f_da56, 0, x)?;
    m.c.edx = m.r32(0x2f_da5a, x)?;
    m.c.ecx = m.r32(0x2f_da5e, z)?;
    m.w32(0x2f_da62, m.sp(0x20), m.c.edx)?;
    m.c.edx = m.stack(0x2f_da66, 0x10)?;
    m.w32(0x2f_da6a, m.sp(0x24), m.c.eax)?;
    m.c.eax = m.r32(0x2f_da6e, m.c.edx)?;
    m.w32(0x2f_da70, m.sp(0x28), m.c.ecx)?;
    m.load_ps(0x2f_da74, 0, m.sp(0x20))?;
    m.store_ps(0x2f_da79, 0, m.c.eax.wrapping_add(m.c.ebx))
}
