//! Queries on the convex vertices shape. Its vertices are stored four to a
//! block of 48 bytes, x lanes then y then z, with the block array at `+30h`,
//! the block count at `+34h` and the vertex count at `+D0h`. Its planes are
//! at `+D4h`, their count at `+D8h`.

use x87::abi::arith_op;

use crate::shape_math::{M, R, Step};

/// The bytes of one block, and of one lane within it.
const BLOCK: u32 = 0x30;
const Y: u32 = 0x10;
const Z: u32 = 0x20;
const COUNT: u32 = 0xd0;
const BLOCKS: u32 = 0x30;
const PLANES: u32 = 0xd4;
/// The bits OR'ed into a vertex id to make its `w`.
const ID_BITS: u32 = 0x3f00_0000;

/// The x lane of vertex `index` within the blocks at `base`.
fn vertex_at(base: u32, index: u32) -> u32 {
    base.wrapping_add((index >> 2).wrapping_mul(BLOCK))
        .wrapping_add((index & 3) * 4)
}

/// The first vertex, with a zero `w`.
pub(super) fn first_vertex(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(0x2f_d230, m.c.ecx.wrapping_add(BLOCKS))?;
    m.c.edx = m.r32(0x2f_d233, m.c.eax)?;
    m.c.eax = m.stack(0x2f_d235, 4)?;
    let out = m.c.eax;
    m.w32(0x2f_d239, out, m.c.edx)?;
    m.c.edx = m.r32(0x2f_d23b, m.c.ecx.wrapping_add(BLOCKS))?;
    m.c.edx = m.r32(0x2f_d23e, m.c.edx.wrapping_add(Y))?;
    m.w32(0x2f_d241, out.wrapping_add(4), m.c.edx)?;
    m.c.ecx = m.r32(0x2f_d244, m.c.ecx.wrapping_add(BLOCKS))?;
    m.c.edx = m.r32(0x2f_d247, m.c.ecx.wrapping_add(Z))?;
    m.w32(0x2f_d24a, out.wrapping_add(8), m.c.edx)?;
    m.w32(0x2f_d24d, out.wrapping_add(0xc), 0)?;
    m.ret(0x2f_d254, 4)
}

/// The instructions that compare the leading lane with a later one, `fld` then
/// `fcomp` then `fnstsw`.
fn compare_at(best: u32, other: u32) -> u32 {
    match (best, other) {
        (0, 1) => 0x2f_d320,
        (0, 2) => 0x2f_d32f,
        (0, _) => 0x2f_d33e,
        (1, 2) => 0x2f_d356,
        (1, _) => 0x2f_d365,
        _ => 0x2f_d37d,
    }
}

/// The `fld` that takes a winning lane.
const TAKE: [u32; 4] = [0x2f_d34d, 0x2f_d374, 0x2f_d38c, 0x2f_d395];

/// Where the compare chain starts for a mask of lanes above the best: the
/// leading lane and the first lane it has to beat.
fn chain(mask: u32) -> (u32, u32) {
    match mask {
        1 => (0, 4),
        2 => (1, 4),
        4 => (2, 4),
        8 => (3, 4),
        13 => (0, 2),
        14 => (1, 2),
        _ => (0, 1),
    }
}

/// Run the retail x87 compares over the four dot products at `dots`, leaving
/// the winner on the stack, and return its lane.
fn largest(m: &mut M, mask: u32) -> R<u32> {
    let dots = m.sp(0x10);
    let (mut best, mut other) = chain(mask);
    // Each round raises `other`, so the chain ends within three compares.
    while other < 4 {
        let pc = compare_at(best, other);
        m.fld(pc, 0x144, dots.wrapping_add(best * 4))?;
        m.fcomp(pc + 4, 0x05c, dots.wrapping_add(other * 4))?;
        m.fnstsw();
        if !m.test_ah(0x41) {
            other += 1;
        } else {
            best = other;
            other = best + 1;
        }
    }
    m.fld(TAKE[best as usize], 0x144, dots.wrapping_add(best * 4))?;
    Ok(best)
}

/// The vertex with the largest dot product with a direction, its index in the
/// `w` lane.
pub(super) fn support_vertex(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_d260)?;
    m.c.esp = m.sub(m.c.esp, 0x14);
    m.push(0x2f_d269, m.c.ebx)?;
    m.c.ebx = m.r32(0x2f_d26a, m.c.ecx.wrapping_add(BLOCKS))?;
    m.push(0x2f_d26d, m.c.esi)?;
    m.push(0x2f_d26e, m.c.edi)?;
    m.c.edi = m.r32(0x2f_d26f, m.c.ecx.wrapping_add(0x34))?;
    m.w32(0x2f_d272, m.sp(0xc), (-f32::MAX).to_bits())?;
    m.load_ss(0x2f_d27a, 4, m.sp(0xc))?;
    m.c.edi = m.shl(m.c.edi, 2);
    m.c.eax = 0;
    m.test(0);
    m.test(m.c.edi);
    m.shufps(4, 4, 0);
    m.c.esi = m.c.ebx;
    if !m.less_or_equal() {
        search(m)?;
    }
    m.c.esi = m.arg(0x2f_d3bd, 0xc)?;
    m.c.ecx = m.sar(m.c.eax, 2);
    m.c.ecx = m.c.ecx.wrapping_add(m.c.ecx.wrapping_mul(2));
    m.c.ecx = m.shl(m.c.ecx, 4);
    m.c.ecx = m.add(m.c.ecx, m.c.ebx);
    m.c.edx = m.c.eax;
    m.c.edx = m.and(m.c.edx, 3);
    let (vertex, out) = (m.c.ecx.wrapping_add(m.c.edx.wrapping_mul(4)), m.c.esi);
    m.c.edi = m.r32(0x2f_d3d2, vertex)?;
    m.w32(0x2f_d3d5, out, m.c.edi)?;
    m.c.edi = m.r32(0x2f_d3d7, vertex.wrapping_add(Y))?;
    m.w32(0x2f_d3db, out.wrapping_add(4), m.c.edi)?;
    m.c.ecx = m.r32(0x2f_d3de, vertex.wrapping_add(Z))?;
    m.w32(0x2f_d3e2, out.wrapping_add(8), m.c.ecx)?;
    m.c.eax = m.or(m.c.eax, ID_BITS);
    m.c.edi = m.pop(0x2f_d3ea)?;
    m.w32(0x2f_d3eb, out.wrapping_add(0xc), m.c.eax)?;
    m.c.esi = m.pop(0x2f_d3ee)?;
    m.c.ebx = m.pop(0x2f_d3ef)?;
    m.leave(0x2f_d3f0, 8)
}

/// Visit each block, keeping in `xmm4` the best dot product and in EAX its
/// vertex.
fn search(m: &mut M) -> R {
    m.c.ecx = m.arg(0x2f_d293, 8)?;
    let direction = m.c.ecx;
    let scratch = m.sp(0xc);
    m.c.edx = m.r32(0x2f_d296, direction)?;
    m.w32(0x2f_d298, scratch, m.c.edx)?;
    m.c.edx = m.r32(0x2f_d29c, direction.wrapping_add(4))?;
    m.load_ss(0x2f_d29f, 3, scratch)?;
    m.c.ecx = m.r32(0x2f_d2a5, direction.wrapping_add(8))?;
    m.w32(0x2f_d2a8, scratch, m.c.edx)?;
    m.load_ss(0x2f_d2ac, 2, scratch)?;
    m.w32(0x2f_d2b2, scratch, m.c.ecx)?;
    m.load_ss(0x2f_d2b6, 1, scratch)?;
    for register in [1, 2, 3] {
        m.shufps(register, register, 0);
    }
    m.c.ecx = 3;
    // A counted loop: ECX rises by four a block towards the signed EDI.
    loop {
        let block = m.c.esi;
        for (load, multiply, at, direction, product) in [
            (0x2f_d2d0, 0x2f_d2d7, Z, 1, 5),
            (0x2f_d2da, 0x2f_d2e1, Y, 2, 6),
            (0x2f_d2e4, 0x2f_d2ea, 0, 3, 7),
        ] {
            m.load_ps(load, 0, block.wrapping_add(at))?;
            m.movaps(product, direction);
            m.packed(multiply, simd::mulps, product, m.x(0))?;
        }
        m.movaps(0, 7);
        m.packed(0x2f_d2f0, simd::addps, 0, m.x(6))?;
        m.packed(0x2f_d2f3, simd::addps, 0, m.x(5))?;
        m.movaps(5, 4);
        m.cmpltps(0x2f_d2f9, 5, 0)?;
        m.c.edx = m.movmskps(5);
        m.test(m.c.edx);
        m.store_ps(0x2f_d302, 0, m.sp(0x10))?;
        if m.c.edx != 0 {
            take_best(m)?;
        }
        m.c.ecx = m.add(m.c.ecx, 4);
        m.c.edx = m.c.ecx.wrapping_sub(3);
        m.c.esi = m.add(m.c.esi, BLOCK);
        m.cmp(m.c.edx, m.c.edi);
        if !m.less() {
            return Ok(());
        }
    }
}

/// Pick the block's best lane among those above the best so far.
fn take_best(m: &mut M) -> R {
    let mask = m.c.edx;
    m.cmp(mask, 0xe);
    if mask <= 0xe {
        // The switch's byte table leaves its case number in EDX.
        m.c.edx = match mask {
            1 => 0,
            2 => 1,
            4 => 2,
            8 => 3,
            13 => 4,
            14 => 5,
            _ => 6,
        };
    }
    let lane = largest(m, mask)?;
    m.c.eax = m.c.ecx.wrapping_sub(3 - lane);
    m.fst(0x2f_d39b, 0x15c, m.sp(0xc), true)?;
    m.load_ss(0x2f_d39f, 0, m.sp(0xc))?;
    m.shufps(0, 0, 0);
    m.movaps(4, 0);
    Ok(())
}

/// The instructions that copy one vertex: its id, the block array, and each
/// lane's load and store.
struct Copy {
    id: u32,
    blocks: u32,
    pairs: [(u32, u32); 3],
    w: u32,
}

/// Copy the vertex whose id is at `[ebx + offset]` to `out`, leaving the id's
/// `w` in `scratch`.
fn convert_one(m: &mut M, at: &Copy, offset: u32, out: u32) -> R<(u32, u32)> {
    let id = u32::from(m.r16(at.id, m.c.ebx.wrapping_add(offset))?);
    let blocks = m.r32(at.blocks, m.c.ecx.wrapping_add(BLOCKS))?;
    let vertex = vertex_at(blocks, id);
    let mut z = 0;
    for (i, &(load, store)) in at.pairs.iter().enumerate() {
        z = m.r32(load, vertex.wrapping_add(i as u32 * Y))?;
        m.w32(store, out.wrapping_add(i as u32 * 4), z)?;
    }
    let w = m.or(id, ID_BITS);
    m.w32(at.w, out.wrapping_add(0xc), w)?;
    Ok((w, z))
}

const UNROLLED: [Copy; 4] = [
    Copy {
        id: 0x2f_d468,
        blocks: 0x2f_d465,
        pairs: [
            (0x2f_d47d, 0x2f_d480),
            (0x2f_d483, 0x2f_d487),
            (0x2f_d48a, 0x2f_d48e),
        ],
        w: 0x2f_d49b,
    },
    Copy {
        id: 0x2f_d49e,
        blocks: 0x2f_d4a2,
        pairs: [
            (0x2f_d4b7, 0x2f_d4ba),
            (0x2f_d4bd, 0x2f_d4c1),
            (0x2f_d4c4, 0x2f_d4c8),
        ],
        w: 0x2f_d4d4,
    },
    Copy {
        id: 0x2f_d4d7,
        blocks: 0x2f_d4db,
        pairs: [
            (0x2f_d4f0, 0x2f_d4f3),
            (0x2f_d4f6, 0x2f_d4fa),
            (0x2f_d4fd, 0x2f_d505),
        ],
        w: 0x2f_d50e,
    },
    Copy {
        id: 0x2f_d511,
        blocks: 0x2f_d515,
        pairs: [
            (0x2f_d52a, 0x2f_d52d),
            (0x2f_d530, 0x2f_d534),
            (0x2f_d537, 0x2f_d545),
        ],
        w: 0x2f_d548,
    },
];

const REMAINDER: Copy = Copy {
    id: 0x2f_d570,
    blocks: 0x2f_d573,
    pairs: [
        (0x2f_d588, 0x2f_d58b),
        (0x2f_d58e, 0x2f_d592),
        (0x2f_d595, 0x2f_d599),
    ],
    w: 0x2f_d5a6,
};

/// Write the vertex of each 16-bit id, `(ids, count, out)`, four at a time
/// and then one at a time.
pub(super) fn convert_vertex_ids(m: &mut M, _: u32) -> Step {
    m.push(0x2f_d430, m.c.ecx)?;
    m.push(0x2f_d431, m.c.ebx)?;
    m.c.ebx = m.stack(0x2f_d432, 0xc)?;
    m.push(0x2f_d436, m.c.ebp)?;
    m.c.ebp = m.stack(0x2f_d437, 0x18)?;
    m.push(0x2f_d43b, m.c.esi)?;
    m.c.esi = m.stack(0x2f_d43c, 0x18)?;
    m.c.esi = m.dec(m.c.esi);
    m.c.edx = m.c.esi.wrapping_add(1);
    m.cmp(m.c.edx, 4);
    let few = m.less();
    m.push(0x2f_d447, m.c.edi)?;
    m.w32(0x2f_d448, m.sp(0x10), m.c.ecx)?;
    if !few {
        convert_fours(m)?;
    }
    m.test(m.c.esi);
    if !m.sign_flag() {
        m.c.esi = m.inc(m.c.esi);
        m.w32(0x2f_d56c, m.sp(0x20), m.c.esi)?;
        // A counted loop over the remaining ids.
        loop {
            let out = m.c.ebp;
            let (w, _) = convert_one(m, &REMAINDER, 0, out)?;
            m.c.edx = w;
            m.c.eax = m.stack(0x2f_d59c, 0x20)?;
            m.c.ebx = m.add(m.c.ebx, 2);
            m.c.ebp = m.add(m.c.ebp, 0x10);
            m.c.eax = m.dec(m.c.eax);
            m.w32(0x2f_d5b0, m.sp(0x20), m.c.eax)?;
            if m.zero_flag() {
                break;
            }
        }
    }
    m.c.edi = m.pop(0x2f_d5b6)?;
    m.c.esi = m.pop(0x2f_d5b7)?;
    m.c.ebp = m.pop(0x2f_d5b8)?;
    m.c.ebx = m.pop(0x2f_d5b9)?;
    m.c.ecx = m.pop(0x2f_d5ba)?;
    m.ret(0x2f_d5bb, 0xc)
}

/// The unrolled loop. It keeps its group count and leftover in the caller's
/// argument slots.
fn convert_fours(m: &mut M) -> R {
    m.c.edx = m.shr(m.c.edx, 2);
    m.w32(0x2f_d455, m.sp(0x20), m.c.edx)?;
    m.c.edx = 0u32.wrapping_sub(m.c.edx);
    m.c.edx = m.c.esi.wrapping_add(m.c.edx.wrapping_mul(4));
    m.c.eax = m.c.ebp.wrapping_add(0x18);
    m.w32(0x2f_d461, m.sp(0x1c), m.c.edx)?;
    // A counted loop over the groups of four.
    loop {
        let out = m.c.ebp;
        for (i, copy) in UNROLLED.iter().enumerate() {
            let at = i as u32;
            let (w, z) = convert_one(m, copy, at * 2, out.wrapping_add(at * 0x10))?;
            (m.c.esi, m.c.edx) = (w, z);
        }
        m.c.ecx = m.stack(0x2f_d53b, 0x20)?;
        m.c.ebx = m.add(m.c.ebx, 8);
        m.c.ebp = m.add(m.c.ebp, 0x40);
        m.c.eax = m.add(m.c.eax, 0x40);
        m.c.ecx = m.dec(m.c.ecx);
        m.w32(0x2f_d555, m.sp(0x20), m.c.ecx)?;
        m.c.ecx = m.stack(0x2f_d559, 0x10)?;
        if m.zero_flag() {
            break;
        }
    }
    m.c.esi = m.stack(0x2f_d563, 0x1c)?;
    Ok(())
}

/// Clip a ray against the planes, keeping the latest entry and earliest exit,
/// and report the entry's plane normal and fraction.
pub(super) fn cast_ray(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_d5c0)?;
    m.c.esp = m.sub(m.c.esp, 0x28);
    m.c.edx = m.r32(0x2f_d5c9, m.c.ecx.wrapping_add(0xd8))?;
    m.c.edx = m.dec(m.c.edx);
    m.push(0x2f_d5d0, m.c.esi)?;
    m.push(0x2f_d5d1, m.c.edi)?;
    m.c.edi = m.arg(0x2f_d5d2, 0x10)?;
    m.c.eax = m.r32(0x2f_d5d5, m.c.edi.wrapping_add(0x14))?;
    m.w32(0x2f_d5d8, m.sp(0x14), (-1.0f32).to_bits())?;
    m.w32(0x2f_d5e0, m.sp(0x1c), m.c.eax)?;
    if m.sign_flag() || !clip(m)? {
        m.c.eax = m.arg(0x2f_d6f4, 8)?;
        m.w8(0x2f_d6f7, m.c.eax, 0)?;
        m.c.edi = m.pop(0x2f_d6fa)?;
        m.c.esi = m.pop(0x2f_d6fb)?;
        return m.leave(0x2f_d6fc, 0xc);
    }
    m.c.ecx = m.stack(0x2f_d702, 0x14)?;
    m.c.eax = m.arg(0x2f_d706, 8)?;
    m.store_ps(0x2f_d709, 5, m.c.edi)?;
    m.w32(0x2f_d70c, m.c.edi.wrapping_add(0x14), m.c.ecx)?;
    m.w32(0x2f_d70f, m.c.edi.wrapping_add(0x10), u32::MAX)?;
    m.c.edi = m.pop(0x2f_d716)?;
    m.w8(0x2f_d717, m.c.eax, 1)?;
    m.c.esi = m.pop(0x2f_d71a)?;
    m.leave(0x2f_d71b, 0xc)
}

/// The plane walk: whether the ray enters the hull at a fraction of zero or
/// more before it leaves.
fn clip(m: &mut M) -> R<bool> {
    m.c.eax = m.arg(0x2f_d5ea, 0xc)?;
    m.load_ps(0x2f_d5ed, 3, m.c.eax)?;
    m.load_ps(0x2f_d5f0, 4, m.c.eax.wrapping_add(0x10))?;
    m.c.eax = m.r32(0x2f_d5f4, m.c.ecx.wrapping_add(PLANES))?;
    m.load_ps(0x2f_d5fa, 5, m.sp(0x20))?;
    m.c.esi = m.c.edx;
    m.c.esi = m.shl(m.c.esi, 4);
    m.c.esi = m.add(m.c.esi, m.c.eax);
    // A counted loop: EDX falls from the last plane to zero.
    loop {
        if !clip_plane(m)? {
            return Ok(false);
        }
        m.c.edx = m.dec(m.c.edx);
        m.c.esi = m.sub(m.c.esi, 0x10);
        m.test(m.c.edx);
        if m.sign_flag() {
            break;
        }
    }
    let entry = m.sp(0x14);
    m.fld(0x2f_d6e3, 0x144, entry)?;
    m.fcomp(0x2f_d6e7, 0x01d, 0x45_dbd8)?;
    m.fnstsw();
    m.test_ah(5);
    Ok(m.parity())
}

/// Narrow the interval by the plane at ESI; false once it misses.
fn clip_plane(m: &mut M) -> R<bool> {
    let (from, to) = (m.sp(0x10), m.sp(0x18));
    distances(m)?;
    m.test_ah(1);
    m.fnstsw();
    let from_inside = !m.zero_flag();
    if !from_inside {
        if !m.test_ah(1) {
            return Ok(false);
        }
        // Entering: keep the latest entry and its normal.
        fraction(m, 0x2f_d680, from, to)?;
        let entry = m.sp(0x14);
        m.fld(0x2f_d68c, 0x144, entry)?;
        m.fcomp_next(0x2f_d690)?;
        m.fnstsw();
        m.test_ah(0x41);
        if m.parity() {
            m.fdrop(0x2f_d6c6)?;
        } else {
            m.fst(0x2f_d699, 0x15c, entry, true)?;
            m.movaps(5, 1);
        }
    } else {
        if m.test_ah(1) {
            return Ok(true);
        }
        // Leaving: keep the earliest exit.
        fraction(m, 0x2f_d6a7, from, to)?;
        let exit = m.sp(0x1c);
        m.fld(0x2f_d6b3, 0x144, exit)?;
        m.fcomp_next(0x2f_d6b7)?;
        m.fnstsw();
        m.test_ah(5);
        if m.parity() {
            m.fst(0x2f_d6c0, 0x15c, exit, true)?;
        } else {
            m.fdrop(0x2f_d6c6)?;
        }
    }
    let (entry, exit) = (m.sp(0x14), m.sp(0x1c));
    m.fld(0x2f_d6c8, 0x144, exit)?;
    m.fcomp(0x2f_d6cc, 0x05c, entry)?;
    m.fnstsw();
    m.test_ah(5);
    Ok(m.parity())
}

/// The signed distances of both ray ends from the plane, at `esp + 10h` and
/// `esp + 18h`, with EAX holding the status word of the first compare.
fn distances(m: &mut M) -> R {
    m.load_ps(0x2f_d606, 1, m.c.esi)?;
    m.movaps(0, 1);
    m.packed(0x2f_d60c, simd::mulps, 0, m.x(3))?;
    m.movaps(7, 0);
    m.shufps(7, 0, 0x55);
    m.movaps(6, 0);
    m.shufps(6, 0, 0xaa);
    m.scalar(0x2f_d61d, simd::addss, 7, 0)?;
    m.movaps(2, 1);
    m.shufps(2, 1, 0xff);
    m.scalar(0x2f_d628, simd::addss, 6, 2)?;
    m.packed(0x2f_d62c, simd::addps, 7, m.x(6))?;
    m.movaps(0, 1);
    m.packed(0x2f_d632, simd::mulps, 0, m.x(4))?;
    m.c.ecx = m.sp(0x10);
    m.movaps(6, 0);
    m.store_ss(0x2f_d63c, 7, m.c.ecx)?;
    m.fld(0x2f_d640, 0x144, m.sp(0x10))?;
    m.fcomp(0x2f_d644, 0x01d, 0x45_dbd8)?;
    m.shufps(6, 0, 0xaa);
    m.scalar(0x2f_d64e, simd::addss, 6, 2)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0x55);
    m.c.eax = m.sp(0x18);
    m.scalar(0x2f_d65d, simd::addss, 2, 0)?;
    m.packed(0x2f_d661, simd::addps, 2, m.x(6))?;
    m.store_ss(0x2f_d664, 2, m.c.eax)?;
    m.fld(0x2f_d668, 0x144, m.sp(0x18))?;
    m.fnstsw();
    m.fcomp(0x2f_d66e, 0x01d, 0x45_dbd8)
}

/// `from / (from - to)` on the x87 stack.
fn fraction(m: &mut M, pc: u32, from: u32, to: u32) -> R {
    m.fld(pc, 0x144, from)?;
    m.farith(pc + 4, 0x064, arith_op::SUB, to)?;
    m.farith(pc + 8, 0x07c, arith_op::DIVR, from)
}

/// Where one lane of a block is gathered into the scratch vector.
struct Gather {
    loads: [(u32, u32); 3],
    /// The radius load and its store into the scratch vector.
    radius: (u32, u32),
    store: u32,
}

/// Write vertex `lane` of the block at EDX to ESI as a sphere of the shape's
/// radius, through the scratch vector at `esp + 10h`.
fn sphere(m: &mut M, lane: u32, at: &Gather) -> R {
    let scratch = m.sp(0x10);
    let source = m.c.edx.wrapping_add(lane * 4);
    for (i, &(load, store)) in at.loads.iter().enumerate() {
        let i = i as u32;
        let value = m.r32(load, source.wrapping_add(i * Y))?;
        m.w32(store, scratch.wrapping_add(i * 4), value)?;
        m.c.edi = value;
    }
    m.c.edi = m.r32(at.radius.0, m.c.ecx.wrapping_add(0xc))?;
    m.w32(at.radius.1, scratch.wrapping_add(0xc), m.c.edi)?;
    m.load_ps(at.store, 0, scratch)
}

const SPHERES: [Gather; 3] = [
    Gather {
        loads: [
            (0x2f_d761, 0x2f_d763),
            (0x2f_d767, 0x2f_d76a),
            (0x2f_d76e, 0x2f_d771),
        ],
        radius: (0x2f_d775, 0x2f_d778),
        store: 0x2f_d77c,
    },
    Gather {
        loads: [
            (0x2f_d786, 0x2f_d789),
            (0x2f_d78d, 0x2f_d790),
            (0x2f_d794, 0x2f_d797),
        ],
        radius: (0x2f_d79b, 0x2f_d79e),
        store: 0x2f_d7a2,
    },
    Gather {
        loads: [
            (0x2f_d7af, 0x2f_d7b2),
            (0x2f_d7b6, 0x2f_d7b9),
            (0x2f_d7bd, 0x2f_d7c0),
        ],
        radius: (0x2f_d7c4, 0x2f_d7c7),
        store: 0x2f_d7cb,
    },
];

const FOURTH: Gather = Gather {
    loads: [
        (0x2f_d7d8, 0x2f_d7db),
        (0x2f_d7df, 0x2f_d7e2),
        (0x2f_d7e6, 0x2f_d7e9),
    ],
    radius: (0x2f_d7ed, 0x2f_d7f3),
    store: 0x2f_d7f7,
};

const TAIL: [Gather; 2] = [
    Gather {
        loads: [
            (0x2f_d815, 0x2f_d817),
            (0x2f_d81b, 0x2f_d81e),
            (0x2f_d822, 0x2f_d825),
        ],
        radius: (0x2f_d829, 0x2f_d82c),
        store: 0x2f_d830,
    },
    Gather {
        loads: [
            (0x2f_d842, 0x2f_d845),
            (0x2f_d849, 0x2f_d84c),
            (0x2f_d850, 0x2f_d853),
        ],
        radius: (0x2f_d857, 0x2f_d85a),
        store: 0x2f_d85e,
    },
];

/// Every vertex as a sphere of the shape's radius, returning the buffer.
pub(super) fn collision_spheres(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_d730)?;
    m.c.esp = m.sub(m.c.esp, 0x14);
    m.c.eax = m.r32(0x2f_d739, m.c.ecx.wrapping_add(COUNT))?;
    m.c.edx = m.r32(0x2f_d73f, m.c.ecx.wrapping_add(BLOCKS))?;
    m.push(0x2f_d742, m.c.ebx)?;
    m.c.ebx = m.arg(0x2f_d743, 8)?;
    m.push(0x2f_d746, m.c.esi)?;
    m.c.eax = m.dec(m.c.eax);
    m.cmp(m.c.eax, 3);
    let few = m.less();
    m.push(0x2f_d74b, m.c.edi)?;
    m.c.esi = m.c.ebx;
    if !few {
        sphere_fours(m)?;
    }
    m.test(m.c.eax);
    if !m.sign_flag() {
        sphere(m, 0, &TAIL[0])?;
        m.c.edi = m.c.esi;
        m.c.esi = m.add(m.c.esi, 0x10);
        m.store_ps(0x2f_d83a, 0, m.c.edi)?;
    }
    m.cmp(m.c.eax, 1);
    if !m.less() {
        sphere(m, 1, &TAIL[1])?;
        m.c.edi = m.c.esi;
        m.c.esi = m.add(m.c.esi, 0x10);
        m.store_ps(0x2f_d868, 0, m.c.edi)?;
    }
    m.cmp(m.c.eax, 2);
    if !m.less() {
        last_sphere(m)?;
    }
    m.c.edi = m.pop(0x2f_d894)?;
    m.c.esi = m.pop(0x2f_d895)?;
    m.c.eax = m.c.ebx;
    m.c.ebx = m.pop(0x2f_d898)?;
    m.leave(0x2f_d899, 4)
}

/// The third leftover vertex, which gathers through EAX and EDX.
fn last_sphere(m: &mut M) -> R {
    let scratch = m.sp(0x10);
    m.c.eax = m.r32(0x2f_d870, m.c.edx.wrapping_add(8))?;
    m.w32(0x2f_d873, scratch, m.c.eax)?;
    m.c.eax = m.r32(0x2f_d877, m.c.edx.wrapping_add(8 + Y))?;
    m.c.edx = m.r32(0x2f_d87a, m.c.edx.wrapping_add(8 + Z))?;
    m.w32(0x2f_d87d, scratch.wrapping_add(4), m.c.eax)?;
    m.c.eax = m.r32(0x2f_d881, m.c.ecx.wrapping_add(0xc))?;
    m.w32(0x2f_d884, scratch.wrapping_add(8), m.c.edx)?;
    m.w32(0x2f_d888, scratch.wrapping_add(0xc), m.c.eax)?;
    m.load_ps(0x2f_d88c, 0, scratch)?;
    m.store_ps(0x2f_d891, 0, m.c.esi)
}

/// Whole blocks, four spheres at a time.
fn sphere_fours(m: &mut M) -> R {
    m.c.ebx = m.c.eax.wrapping_add(1);
    m.c.ebx = m.shr(m.c.ebx, 2);
    m.c.edi = m.c.ebx;
    m.c.edi = 0u32.wrapping_sub(m.c.edi);
    m.c.eax = m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4));
    // A counted loop over the blocks.
    loop {
        for (lane, gather) in SPHERES.iter().enumerate() {
            sphere(m, lane as u32, gather)?;
            if lane > 0 {
                m.c.esi = m.add(m.c.esi, 0x10);
            }
            // The later lanes advance ESI between the load and the store.
            let store = gather.store + if lane > 0 { 0xa } else { 7 };
            m.c.edi = m.c.esi;
            m.store_ps(store, 0, m.c.edi)?;
        }
        sphere(m, 3, &FOURTH)?;
        m.c.esi = m.add(m.c.esi, 0x10);
        m.c.edi = m.c.esi;
        m.c.esi = m.add(m.c.esi, 0x10);
        m.c.edx = m.add(m.c.edx, BLOCK);
        m.c.ebx = m.dec(m.c.ebx);
        m.store_ps(0x2f_d805, 0, m.c.edi)?;
        if m.zero_flag() {
            break;
        }
    }
    m.c.ebx = m.arg(0x2f_d80e, 8)?;
    Ok(())
}
