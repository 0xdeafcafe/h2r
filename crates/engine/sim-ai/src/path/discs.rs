//! The discs of a route request (lane 5): `2c0bf0`, `2c0d00`, `2c1c70`, `2c1e70` and `2c1fb0`
//! (docs/engine/sim-ai/ai-boundary.md, "Lanes for B", row 5; the region is described in
//! [`super::search`]).
//!
//! ```text
//! 2c0d60 (not ported here) ──> add_disc (2c0d00) per obstacle
//! 2c1fb0 refine ──> per unlabelled disc: 2c1e70 mark_touching ──> the discs it reaches get its label
//! 2c1c70 first_hit: a ray from a point against the set's discs
//! 2c0bf0 find_named: a case-insensitive name lookup in a table of 0x34-byte elements
//! ```
//!
//! The animation codecs `2c4d60`, `2c4da0` and `2c4de0` lie in the same address range but are the
//! sampler's (docs/retail/engine-map/formats.md); `sim-anim` has them (`codec.rs`).
//!
//! The x87 sequence of `2c1c70` runs at 53-bit precision and stores to `f32`; the SSE ones are `f32`
//! operations in retail's operand order.

// A comparison written `!(a > b)` is retail's `comiss; jbe`: a NaN takes the branch.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::route::DiscSet;
use super::search::Disc;
use crate::fp;

/// `2c0bf0` (`esi` the table, `eax` the key): the index of the first element whose name equals the
/// key ignoring ASCII case (`11c920` compares byte by byte through `tolower` up to the NUL), or -1.
/// An element's name is the bytes at its start, a name with no NUL ends with the slice.
pub fn find_named(names: &[&[u8]], key: &[u8]) -> i16 {
    for (i, name) in names.iter().enumerate() {
        if names_equal(key, name) {
            return i as i16;
        }
    }
    -1
}

/// `11c920` is zero: the strings are equal up to their NULs, ignoring ASCII case.
fn names_equal(a: &[u8], b: &[u8]) -> bool {
    let mut i = 0;
    loop {
        let x = a.get(i).copied().unwrap_or(0).to_ascii_lowercase();
        let y = b.get(i).copied().unwrap_or(0).to_ascii_lowercase();
        if x != y {
            return false;
        }
        if x == 0 {
            return true;
        }
        i += 1;
    }
}

/// An append can fail partway through. Reserve the slot before updating
/// either count, then publish the disc with its initial sector.
pub trait DiscSink {
    type Error;

    fn reserve(&mut self, count_a: bool) -> Result<(), Self::Error>;
    fn increment_a(&mut self) -> Result<(), Self::Error>;
    fn increment_b(&mut self) -> Result<(), Self::Error>;
    fn store(&mut self, flags: u16, sector: i16) -> Result<(), Self::Error>;
}

/// Append one obstacle. The fixed-size set checks equality with its capacity.
/// A growable set supplies its length saturated at the requested limit.
pub fn append_disc<S: DiscSink>(sink: &mut S, count: usize, limit: usize, flags: u16) -> Result<bool, S::Error> {
    if count == limit {
        return Ok(false);
    }
    let count_a = flags & 1 != 0;
    sink.reserve(count_a)?;
    if count_a {
        sink.increment_a()?;
    }
    if flags & 8 != 0 {
        sink.increment_b()?;
    }
    sink.store(flags, -1)?;
    Ok(true)
}

struct PendingDisc<'a> {
    set: &'a mut DiscSet,
    centre: [f32; 2],
    tag: u32,
    radius: f32,
}

impl DiscSink for PendingDisc<'_> {
    type Error = std::convert::Infallible;

    fn reserve(&mut self, _: bool) -> Result<(), Self::Error> {
        self.set.items.reserve(1);
        Ok(())
    }

    fn increment_a(&mut self) -> Result<(), Self::Error> {
        self.set.counted_a = self.set.counted_a.wrapping_add(1);
        Ok(())
    }

    fn increment_b(&mut self) -> Result<(), Self::Error> {
        self.set.counted_b = self.set.counted_b.wrapping_add(1);
        Ok(())
    }

    fn store(&mut self, flags: u16, sector: i16) -> Result<(), Self::Error> {
        let [x, y] = self.centre;
        self.set.items.push(Disc { flags, sector, tag: self.tag, x, y, radius: self.radius });
        Ok(())
    }
}

/// `2c0d00` (`esi` the centre, `edx` the set, `bx` the flags, stack: the tag, the radius): appends a
/// disc with sector -1 and counts its flag bits 0 and 3 in the header. A set that holds `limit` discs
/// (retail's 64) takes none and the answer is false.
pub fn add_disc(set: &mut DiscSet, limit: usize, centre: [f32; 2], flags: u16, tag: u32, radius: f32) -> bool {
    let count = set.items.len().min(limit);
    let Ok(added) = append_disc(&mut PendingDisc { set, centre, tag, radius }, count, limit, flags);
    added
}

/// What [`first_hit`] leaves (retail's output at `ecx`: a float, the disc number and its sector).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// `+0`: the distance along the ray, the caller's start value when nothing is nearer.
    pub distance: f32,
    /// `+4`: the disc, -1 for none.
    pub disc: i16,
    /// `+6`: that disc's sector, -1 for none.
    pub sector: i16,
}

/// `2c1c70` (`ecx` the output, `edi` the set, `ebx` the unit direction, `dl` the flag, stack: the disc
/// to skip, the start point, the margin, the start distance): the nearest disc the ray from `from`
/// along `dir` enters, with the disc grown by `margin`. Discs with flag bit 0 are passed over when
/// `skip_flagged`. A disc behind the start (a projection that is not above zero) or one the ray
/// misses is passed over; one the start is inside gives distance 0; the others `proj - sqrt(proj^2 -
/// (d^2 - r^2))`, the root and the difference on the x87 and stored as an `f32`. A disc is taken when
/// its distance is under the best so far. Answers whether one was.
pub fn first_hit(
    set: &DiscSet,
    dir: [f32; 2],
    skip_flagged: bool,
    skip: i16,
    from: [f32; 2],
    margin: f32,
    start: f32,
) -> (bool, Hit) {
    let mut hit = Hit { distance: start, disc: -1, sector: -1 };
    for (i, d) in set.items.iter().enumerate() {
        let i = i as i16;
        if i == skip || (skip_flagged && d.flags & 1 != 0) {
            continue;
        }
        let dx = d.x - from[0];
        let dy = d.y - from[1];
        let proj = dir[1] * dy + dir[0] * dx;
        let reach = d.radius + margin;
        if !(proj > 0.0) {
            continue;
        }
        let h = dx * dx + dy * dy - reach * reach;
        let t = if !(0.0 >= h) {
            let disc = proj * proj - h;
            if !(disc >= 0.0) {
                continue;
            }
            // `fld disc; fsqrt; fsubr proj; fstp`.
            let x = fp::x87();
            let root = x.sqrt(fp::ld(&x, disc));
            f32::from_bits(x.store32(x.sub(fp::ld(&x, proj), root)))
        } else {
            0.0
        };
        if hit.distance > t {
            hit = Hit { distance: t, disc: i, sector: d.sector };
        }
    }
    (hit.disc != -1, hit)
}

/// `2c1e70` (`eax` the seed disc, `ebx` the bit set out, stack: the set, `xmm3` the margin): the bits
/// of the discs connected to the seed, one bit per disc in `((n + 31) >> 5)` words. Two discs are
/// connected when the squared sum of their radii and twice the margin is not under the squared
/// distance of their centres (a NaN is not connected). The seed is -1 for none: no bits.
pub fn mark_touching(set: &DiscSet, seed: i16, margin: f32) -> Vec<u32> {
    let n = set.items.len();
    let mut bits = vec![0u32; (n + 31) >> 5];
    if seed == -1 {
        return bits;
    }
    let set_bit = |bits: &mut Vec<u32>, i: usize| bits[i >> 5] |= 1 << (i & 31);
    let has = |bits: &Vec<u32>, i: usize| bits[i >> 5] & (1 << (i & 31)) != 0;
    set_bit(&mut bits, seed as usize);
    let mut stack = vec![seed as usize];
    while let Some(a) = stack.pop() {
        let da = set.items[a];
        for j in 0..n {
            if has(&bits, j) {
                continue;
            }
            let dj = set.items[j];
            let r1 = da.radius + margin;
            let r0 = dj.radius + margin + r1;
            let dy = dj.y - da.y;
            let dx = dj.x - da.x;
            let d2 = dx * dx + dy * dy;
            if r0 * r0 >= d2 {
                set_bit(&mut bits, j);
                stack.push(j);
            }
        }
    }
    bits
}

/// `2c1fb0` (`esi` the set, stack: the margin): labels the connected groups of the set. The kind is
/// cleared, every disc's sector set to -1, then each disc still at -1, in order, takes the next
/// number (the kind, then the kind is one more) together with the discs [`mark_touching`] reaches
/// from it (including ones an earlier group labelled, which it overwrites).
pub fn refine(set: &mut DiscSet, margin: f32) {
    set.kind = 0;
    for d in &mut set.items {
        d.sector = -1;
    }
    for i in 0..set.items.len() {
        if set.items[i].sector != -1 {
            continue;
        }
        let label = set.kind;
        set.kind = set.kind.wrapping_add(1);
        let bits = mark_touching(set, i as i16, margin);
        for (j, d) in set.items.iter_mut().enumerate() {
            if bits[j >> 5] & (1 << (j & 31)) != 0 {
                d.sector = label as i16;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disc(x: f32, y: f32, radius: f32) -> Disc {
        Disc { flags: 0, sector: -1, tag: 0, x, y, radius }
    }

    fn set(discs: &[Disc]) -> DiscSet {
        DiscSet { items: discs.to_vec(), ..DiscSet::default() }
    }

    #[test]
    fn find_named_ignores_case_and_stops_at_the_nul() {
        let names: [&[u8]; 3] = [b"alpha\0junk", b"Bravo\0", b"bravo2\0"];
        assert_eq!(find_named(&names, b"BRAVO"), 1);
        assert_eq!(find_named(&names, b"alpha"), 0);
        assert_eq!(find_named(&names, b"brav"), -1);
        assert_eq!(find_named(&names, b""), -1);
        assert_eq!(find_named(&[], b"x"), -1);
    }

    #[test]
    fn add_disc_counts_flags_and_stops_at_the_limit() {
        let mut s = DiscSet::default();
        assert!(add_disc(&mut s, 2, [1.0, 2.0], 9, 7, 0.5));
        assert!(add_disc(&mut s, 2, [3.0, 4.0], 1, 8, 1.5));
        assert!(!add_disc(&mut s, 2, [5.0, 6.0], 8, 9, 2.5));
        assert_eq!((s.counted_a, s.counted_b, s.items.len()), (2, 1, 2));
        assert_eq!(s.items[0], Disc { flags: 9, sector: -1, tag: 7, x: 1.0, y: 2.0, radius: 0.5 });
    }

    #[test]
    fn first_hit_takes_the_nearest_disc_ahead() {
        let s = set(&[disc(10.0, 0.0, 1.0), disc(5.0, 0.0, 1.0), disc(-5.0, 0.0, 1.0), disc(5.0, 4.0, 1.0)]);
        let (hit, out) = first_hit(&s, [1.0, 0.0], false, -1, [0.0, 0.0], 0.0, 100.0);
        assert!(hit);
        assert_eq!((out.disc, out.distance), (1, 4.0));
    }

    #[test]
    fn first_hit_respects_skip_flag_and_start() {
        let mut s = set(&[disc(5.0, 0.0, 1.0), disc(10.0, 0.0, 1.0)]);
        s.items[0].flags = 1;
        s.items[1].sector = 3;
        let (_, out) = first_hit(&s, [1.0, 0.0], true, -1, [0.0, 0.0], 0.0, 100.0);
        assert_eq!((out.disc, out.sector, out.distance), (1, 3, 9.0));
        let (_, out) = first_hit(&s, [1.0, 0.0], false, 0, [0.0, 0.0], 0.0, 100.0);
        assert_eq!(out.disc, 1);
        let (hit, out) = first_hit(&s, [1.0, 0.0], false, -1, [0.0, 0.0], 0.0, 1.0);
        assert!(!hit);
        assert_eq!((out.distance, out.disc, out.sector), (1.0, -1, -1));
    }

    #[test]
    fn first_hit_inside_a_disc_is_distance_zero() {
        let s = set(&[disc(1.0, 0.0, 3.0)]);
        let (hit, out) = first_hit(&s, [1.0, 0.0], false, -1, [0.0, 0.0], 0.0, 5.0);
        assert!(hit);
        assert_eq!(out.distance, 0.0);
    }

    #[test]
    fn first_hit_misses_a_disc_off_the_ray() {
        let s = set(&[disc(5.0, 3.0, 1.0)]);
        assert!(!first_hit(&s, [1.0, 0.0], false, -1, [0.0, 0.0], 0.0, 100.0).0);
        // The margin grows it enough to touch.
        assert!(first_hit(&s, [1.0, 0.0], false, -1, [0.0, 0.0], 2.5, 100.0).0);
    }

    #[test]
    fn first_hit_nan_is_passed_over() {
        let s = set(&[disc(f32::NAN, 0.0, 1.0)]);
        assert!(!first_hit(&s, [1.0, 0.0], false, -1, [0.0, 0.0], 0.0, 100.0).0);
    }

    #[test]
    fn mark_touching_follows_chains() {
        // 0-1 touch, 1-2 touch, 3 far away.
        let s = set(&[disc(0.0, 0.0, 1.0), disc(1.9, 0.0, 1.0), disc(3.8, 0.0, 1.0), disc(50.0, 0.0, 1.0)]);
        assert_eq!(mark_touching(&s, 0, 0.0), vec![0b0111]);
        assert_eq!(mark_touching(&s, 3, 0.0), vec![0b1000]);
        assert_eq!(mark_touching(&s, -1, 0.0), vec![0]);
    }

    #[test]
    fn mark_touching_margin_widens_the_reach() {
        let s = set(&[disc(0.0, 0.0, 1.0), disc(5.0, 0.0, 1.0)]);
        assert_eq!(mark_touching(&s, 0, 0.0), vec![0b01]);
        // r0 = (1 + 1) + (1 + 1) = 4 does not reach 5; with margin 1.5 it is 7.
        assert_eq!(mark_touching(&s, 0, 1.5), vec![0b11]);
    }

    #[test]
    fn mark_touching_sizes_the_bits_by_words() {
        let items: Vec<Disc> = (0..40).map(|i| disc(i as f32 * 100.0, 0.0, 1.0)).collect();
        assert_eq!(mark_touching(&set(&items), 35, 0.0), vec![0, 1 << 3]);
    }

    #[test]
    fn refine_numbers_the_groups_in_order() {
        let mut s = set(&[disc(0.0, 0.0, 1.0), disc(50.0, 0.0, 1.0), disc(1.5, 0.0, 1.0), disc(90.0, 0.0, 1.0)]);
        s.kind = 77;
        refine(&mut s, 0.0);
        assert_eq!(s.kind, 3);
        let sectors: Vec<i16> = s.items.iter().map(|d| d.sector).collect();
        assert_eq!(sectors, vec![0, 1, 0, 2]);
    }

    #[test]
    fn refine_of_an_empty_set_clears_the_kind() {
        let mut s = DiscSet { kind: 9, ..DiscSet::default() };
        refine(&mut s, 0.0);
        assert_eq!(s.kind, 0);
    }
}
