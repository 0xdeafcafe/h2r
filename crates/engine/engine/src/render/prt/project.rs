//! `0x00023ca0`: one region's rotated SH, three channels, over the PRT
//! block's cluster basis: the region's vertex-shader coefficients.
//!
//! EAX the PRT block (`mode` +0x78 element), EDX the level's basis, stack
//! `(r, g, b, out)`, `ret 10h`; called from `0x00023a84..0x00023aa2`.
//!
//! The basis is `clusters` blocks of `(pca + 1) * 3` vectors of `order²`
//! words: the mean's R, G, B, then each PCA vector's R, G, B. Each cluster
//! `c` writes `3 * pca + 4` words from `out + 4 * c * (3 * pca + 4)`:
//!
//! | Word | Value |
//! |---|---|
//! | 0, 1, 2 | mean R·r, mean G·g, mean B·b |
//! | 3 | not written |
//! | `4 + j` | PCA vector `j`'s R·r |
//! | `4 + pca + j` | its G·g |
//! | `4 + 2 * pca + j` | its B·b |
//!
//! Every dot is the inlined nine-word SSE dot ([`dot`]), so it reads the
//! first nine words whatever the order: an order below 3 is refused. The
//! counts are re-read from the block where the original re-reads them.

use super::{Channel, Error, Sse};
use guest_layout::memory::GuestMemory;

/// The block's words (`prt_info`): i16 each.
const SH_ORDER: u32 = 0;
const CLUSTERS: u32 = 2;
const PCA: u32 = 4;
/// The SH words each dot reads: order 3.
const DOT_WORDS: i32 = 9;
/// The port's bound on the cluster and PCA counts (the original's is
/// i16): a vertex-shader block of coefficients is far smaller.
const MAX_COUNT: i32 = 1024;

/// `0x00023ca0`. `control` is unused: the function has no x87 code.
#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    m: &mut dyn GuestMemory,
    sse: &mut Sse,
    _control: u16,
    prt: u32,
    basis: u32,
    r: &Channel,
    g: &Channel,
    b: &Channel,
    out: u32,
) -> Result<(), Error> {
    // 0x00023ca0..0x00023cbd: n = order², esi = 3n, ebx = (pca + 1) * 3n.
    let order = word(m, prt.wrapping_add(SH_ORDER))?;
    let n = order.wrapping_mul(order);
    let pca = word(m, prt.wrapping_add(PCA))?;
    let three_n = n.wrapping_mul(3);
    let cluster_words = pca.wrapping_add(1).wrapping_mul(three_n);
    let clusters = word(m, prt.wrapping_add(CLUSTERS))?;
    if clusters <= 0 {
        return Ok(());
    }
    if n < DOT_WORDS || !(0..=MAX_COUNT).contains(&pca) || clusters > MAX_COUNT {
        return Err(Error::Data);
    }

    // 0x00023cc4..0x00023cfe: ebp the cluster stride, [50h] the vector
    // stride; [1Ch] [20h] [24h] the mean's R G B, [2Ch] [30h] [28h] PCA
    // vector 0's.
    let cluster_stride = (cluster_words as u32).wrapping_mul(4);
    let vector_stride = (three_n as u32).wrapping_mul(4);
    let nb = (n as u32).wrapping_mul(4);
    let mut mean = [basis, basis.wrapping_add(nb), basis.wrapping_add(nb.wrapping_mul(2))];
    let mut first = [
        basis.wrapping_add(nb.wrapping_mul(3)),
        basis.wrapping_add(nb.wrapping_mul(4)),
        basis.wrapping_add(nb.wrapping_mul(5)),
    ];
    let sh = [r, g, b];

    let mut c: i32 = 0;
    loop {
        // 0x00023d02..0x00023e07: the mean's dots, [34h] [38h] [3Ch].
        let mut means = [0u32; 3];
        for (k, v) in means.iter_mut().enumerate() {
            *v = dot(m, sse, mean[k], sh[k])?;
        }

        // 0x00023e0d..0x00023e66: each store at (3 * pca + 4) * c words,
        // pca re-read for each; ebx the PCA words' base.
        let block = |p: i32| out.wrapping_add((p.wrapping_mul(3).wrapping_add(4).wrapping_mul(c) as u32).wrapping_mul(4));
        let p = count(m, prt)?;
        m.set_u32(block(p), means[0])?;
        let p = count(m, prt)?;
        m.set_u32(block(p).wrapping_add(4), means[1])?;
        let p = count(m, prt)?;
        m.set_u32(block(p).wrapping_add(8), means[2])?;
        let p = count(m, prt)?;
        let base = block(p).wrapping_add(0x10);

        // 0x00023e70..0x00023fe6: [10h] [14h] [18h] PCA vector j's R G B.
        if count(m, prt)? > 0 {
            let mut at = first;
            let mut j: i32 = 0;
            loop {
                let red = dot(m, sse, at[0], r)?;
                let green = dot(m, sse, at[1], g)?;
                let blue = dot(m, sse, at[2], b)?;
                m.set_u32(base.wrapping_add((j as u32).wrapping_mul(4)), red)?;
                let p = count(m, prt)?;
                m.set_u32(base.wrapping_add((p.wrapping_add(j) as u32).wrapping_mul(4)), green)?;
                let p = count(m, prt)?;
                m.set_u32(base.wrapping_add((j.wrapping_add(p.wrapping_mul(2)) as u32).wrapping_mul(4)), blue)?;
                for a in &mut at {
                    *a = a.wrapping_add(vector_stride);
                }
                let p = count(m, prt)?;
                j += 1;
                if j >= p {
                    break;
                }
            }
        }

        // 0x00023fec..0x0002402f: every pointer on a cluster, clusters re-read.
        for a in mean.iter_mut().chain(first.iter_mut()) {
            *a = a.wrapping_add(cluster_stride);
        }
        let clusters = word(m, prt.wrapping_add(CLUSTERS))?;
        if clusters > MAX_COUNT {
            return Err(Error::Data);
        }
        c += 1;
        if c >= clusters {
            return Ok(());
        }
    }
}

/// A `movsx` of one of the block's words.
fn word(m: &dyn GuestMemory, at: u32) -> Result<i32, Error> {
    Ok(m.u16(at)? as i16 as i32)
}

/// The PCA count (+4) as re-read; a negative or absurd one is refused.
fn count(m: &dyn GuestMemory, prt: u32) -> Result<i32, Error> {
    let p = word(m, prt.wrapping_add(PCA))?;
    if !(0..=MAX_COUNT).contains(&p) {
        return Err(Error::Data);
    }
    Ok(p)
}

/// The nine-word dot the original inlines six times (`0x00023d0a..0x00023d51`):
/// `(s1 + s3) + (b8 * c8 + (s0 + s2))` with `s = b[0..4] * c[0..4] + b[4..8] * c[4..8]`,
/// packed, so the flags of the unused lanes are raised as the original's are.
fn dot(m: &dyn GuestMemory, sse: &mut Sse, at: u32, sh: &Channel) -> Result<u32, Error> {
    let load = |i: u32| m.u32(at.wrapping_add(4 * i));
    let mx = &mut sse.mxcsr;
    // movlps/movhps xmm0..xmm3
    let x0 = pack([load(0)?, load(1)?, load(2)?, load(3)?]);
    let x1 = pack([sh[0], sh[1], sh[2], sh[3]]);
    let x2 = pack([load(4)?, load(5)?, load(6)?, load(7)?]);
    let x3 = pack([sh[4], sh[5], sh[6], sh[7]]);
    let x0 = xm(simd::mulps(mx, x0, x1))?;
    let x2 = xm(simd::mulps(mx, x2, x3))?;
    let x0 = xm(simd::addps(mx, x0, x2))?;
    // movss xmm1, [ecx+20h]: the upper lanes zero.
    let x1 = load(8)? as u128;
    // movhlps xmm2, xmm0: lanes 0, 1 from xmm0's 2, 3; lanes 2, 3 kept.
    let x2 = (x2 & !(u64::MAX as u128)) | (x0 >> 64);
    let x1 = xm(simd::mulss(mx, x1, sh[8]))?;
    let x0 = xm(simd::addps(mx, x0, x2))?;
    let x1 = xm(simd::addss(mx, x1, x0 as u32))?;
    // shufps xmm0, xmm0, 55h: lane 1 everywhere.
    let s = (x0 >> 32) as u32;
    let x0 = pack([s, s, s, s]);
    let x0 = xm(simd::addss(mx, x0, x1 as u32))?;
    Ok(x0 as u32)
}

fn pack(w: [u32; 4]) -> u128 {
    w.iter().rev().fold(0u128, |v, &x| (v << 32) | x as u128)
}

fn xm(r: Result<u128, simd::Xm>) -> Result<u128, Error> {
    r.map_err(|_| Error::Simd)
}
