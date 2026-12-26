//! A view's packet: how retail gathers candidates from its three
//! replication clients, orders them and writes them (`0x97ab0`, the
//! packet builder; read from the image, not yet differential-tested).
//!
//! ```text
//!  for each client (view +0xc, +0x10, +0x14):          0x97ab0
//!      if client.has_pending (slot 0)                   0x98120
//!          n += client.fill(.., 2000 - n, out + n)      slot 1, 0x98150
//!  qsort(out, n, 20, by_priority_descending)            0x321460, cmp 0x97a80
//!  for the first min(n, 256) candidates, in order:
//!      if cand.bits > remaining: skip it, take the next
//!      client.write(cand ..)                            slot 3, 0x984d0
//!      remaining -= the bits it wrote (not the estimate)
//!      if remaining <= 0: stop
//! ```
//!
//! A candidate is five words: the client's id, the priority (float), the
//! bits the update is expected to take, a tag and the entity slot. The tag
//! picks the writer in `0x984d0` (jump table `0x98608`).
//!
//! The order of equal priorities is the order of the C runtime's `qsort`
//! (`0x321460`), which is not stable: the sort here is Microsoft's
//! quicksort with its shortsort under 9 elements, written from the
//! algorithm, so it is **S** until a paired run confirms ties.

use crate::priority::Priority;

/// The candidate array holds at most this many (`0x97ab0`: `0x7d0`).
pub const MAX_CANDIDATES: usize = 2000;
/// Only this many of the sorted candidates are tried (`0x97b4b`).
pub const TRIED: usize = 0x100;

/// Which writer takes a candidate (`0x984d0`, jump table `0x98608`). The
/// bodies are in [`crate::tags`]; the fill's own use is below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// `0x98620`: a row in state 1 without the multi flag.
    Create = 1,
    /// `0x986d0`: the fill sets 2 for a row in state 3 the machine's player
    /// mask covers (`0x983a5`), without the multi flag.
    Delete = 2,
    /// `0x98750`: the fill's tag for a row in state 1 with the multi flag
    /// (`0x981e5`).
    CreateWithParents = 3,
    /// `0x988f0`: a row in state 3 the player mask covers, with the multi
    /// flag (`0x98307`).
    DeleteWithParents = 4,
    /// `0x989f0`: set by the fill (`0x983f3`) for a row in state 3 that the
    /// machine's player mask does not cover.
    Update = 5,
}

impl Tag {
    pub fn from_word(w: u32) -> Self {
        match w {
            1 => Tag::Create,
            2 => Tag::Delete,
            3 => Tag::CreateWithParents,
            4 => Tag::DeleteWithParents,
            5 => Tag::Update,
            _ => panic!("sim-net: candidate tag {w} (retail's writer indexes 1 to 5)"),
        }
    }
}

/// One entry of the candidate array.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// Which client wrote it (`+0`: the client's id).
    pub client: u32,
    pub priority: Priority,
    /// The bits it is expected to take (`+8`).
    pub bits: u32,
    /// `+0xc`.
    pub tag: Tag,
    /// The entity slot, or the row index for the control client (`+0x10`).
    pub slot: usize,
}

/// `0x97a80`: the sort's comparison, `b.priority - a.priority` as a sign.
/// Equal and unordered (NaN) compare equal.
pub fn compare(a: &Candidate, b: &Candidate) -> i32 {
    compare_priority_difference(b.priority.value - a.priority.value)
}

/// Order requests by the signed difference of their priorities.
pub fn compare_priority_difference(d: f32) -> i32 {
    if d > 0.0 {
        1
    } else if 0.0 > d {
        -1
    } else {
        0
    }
}

/// Microsoft's `qsort`: median of three, a partition that keeps equal keys
/// in the middle, the smaller side recursed and the larger looped, and a
/// selection sort for a part of 8 or fewer. `cmp` is called as retail's
/// is.
pub fn msvc_qsort<T, F: FnMut(&T, &T) -> i32>(v: &mut [T], mut cmp: F) {
    const CUTOFF: usize = 8;
    if v.len() < 2 {
        return;
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let (mut lo, mut hi) = (0usize, v.len() - 1);
    loop {
        let size = hi - lo + 1;
        if size <= CUTOFF {
            // shortsort: move the greatest to the end, shrink.
            let mut h = hi;
            while h > lo {
                let mut max = lo;
                for p in lo + 1..=h {
                    if cmp(&v[p], &v[max]) > 0 {
                        max = p;
                    }
                }
                v.swap(max, h);
                h -= 1;
            }
        } else {
            let mut mid = lo + size / 2;
            if cmp(&v[lo], &v[mid]) > 0 {
                v.swap(lo, mid);
            }
            if cmp(&v[lo], &v[hi]) > 0 {
                v.swap(lo, hi);
            }
            if cmp(&v[mid], &v[hi]) > 0 {
                v.swap(mid, hi);
            }
            // Indices are kept one past, so `usize` never underflows.
            let mut loguy = lo;
            let mut higuy = hi;
            loop {
                if mid > loguy {
                    loop {
                        loguy += 1;
                        if !(loguy < mid && cmp(&v[loguy], &v[mid]) <= 0) {
                            break;
                        }
                    }
                }
                if mid <= loguy {
                    loop {
                        loguy += 1;
                        if !(loguy <= hi && cmp(&v[loguy], &v[mid]) <= 0) {
                            break;
                        }
                    }
                }
                loop {
                    higuy -= 1;
                    if !(higuy > mid && cmp(&v[higuy], &v[mid]) > 0) {
                        break;
                    }
                }
                if higuy < loguy {
                    break;
                }
                v.swap(loguy, higuy);
                if mid == higuy {
                    mid = loguy;
                }
            }
            higuy += 1;
            if mid < higuy {
                loop {
                    higuy -= 1;
                    if !(higuy > mid && cmp(&v[higuy], &v[mid]) == 0) {
                        break;
                    }
                }
            }
            if mid >= higuy {
                loop {
                    // higuy can reach lo; the C loop stops there.
                    if higuy == 0 {
                        break;
                    }
                    higuy -= 1;
                    if !(higuy > lo && cmp(&v[higuy], &v[mid]) == 0) {
                        break;
                    }
                }
            }
            // Pointer differences in the C: signed, and `loguy` may sit past `hi`.
            if higuy as isize - lo as isize >= hi as isize - loguy as isize {
                if lo < higuy {
                    stack.push((lo, higuy));
                }
                if loguy < hi {
                    lo = loguy;
                    continue;
                }
            } else {
                if loguy < hi {
                    stack.push((loguy, hi));
                }
                if lo < higuy {
                    hi = higuy;
                    continue;
                }
            }
        }
        match stack.pop() {
            Some((l, h)) => {
                lo = l;
                hi = h;
            }
            None => return,
        }
    }
}

/// The packet's selection: sort `all` as retail does, then walk the first
/// 256 and let `write` take each one that fits. `write(candidate, left)`
/// returns the bits it wrote, or `None` if it wrote nothing; the walk
/// ends once the bits left are zero or less. A candidate whose estimate is
/// over what is left is passed over (`0x97c53`: `cmp [bits], left; jg`).
///
/// Panics past [`MAX_CANDIDATES`]: retail's array is fixed at 2000 and a
/// bigger world needs the constant to move, not a silent cut.
pub fn select<F: FnMut(&Candidate, i32) -> Option<i32>>(all: &mut [Candidate], budget: i32, mut write: F) -> Vec<usize> {
    assert!(all.len() <= MAX_CANDIDATES, "sim-net: {} candidates, retail's array holds {MAX_CANDIDATES}", all.len());
    msvc_qsort(all, compare);
    let mut left = budget;
    let mut out = Vec::new();
    for (i, c) in all.iter().take(TRIED).enumerate() {
        if c.bits as i32 > left {
            continue;
        }
        if let Some(bits) = write(c, left) {
            left -= bits;
            out.push(i);
        }
        if left <= 0 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(slot: usize, value: f32, bits: u32) -> Candidate {
        Candidate { client: 1, priority: Priority { value, relevance: 1.0, period: 0 }, bits, tag: Tag::CreateWithParents, slot }
    }

    #[test]
    fn the_sort_is_descending_and_complete() {
        let mut v: Vec<Candidate> = (0..300).map(|i| c(i, ((i * 7919) % 101) as f32, 8)).collect();
        msvc_qsort(&mut v, compare);
        assert!(v.windows(2).all(|w| w[0].priority.value >= w[1].priority.value));
        let mut slots: Vec<usize> = v.iter().map(|x| x.slot).collect();
        slots.sort();
        assert_eq!(slots, (0..300).collect::<Vec<_>>());
    }

    #[test]
    fn a_short_run_is_a_selection_sort() {
        let mut v = vec![c(1, 0.2, 1), c(2, 0.9, 1), c(3, 0.5, 1), c(4, 0.5, 1)];
        msvc_qsort(&mut v, compare);
        assert_eq!(v.iter().map(|x| x.slot).collect::<Vec<_>>(), vec![2, 3, 4, 1]);
    }

    #[test]
    fn a_misfit_is_passed_over_and_the_walk_ends_when_the_packet_is_full() {
        let mut v = vec![c(1, 0.9, 300), c(2, 0.8, 300), c(3, 0.7, 50), c(4, 0.6, 50)];
        let got = select(&mut v, 400, |cand, _| Some(cand.bits as i32));
        assert_eq!(got.iter().map(|&i| v[i].slot).collect::<Vec<_>>(), vec![1, 3, 4]);
        let mut v = vec![c(1, 0.9, 400), c(2, 0.8, 50)];
        assert_eq!(select(&mut v, 400, |cand, _| Some(cand.bits as i32)).len(), 1);
    }

    #[test]
    #[should_panic(expected = "candidate tag 9")]
    fn a_tag_outside_retails_table_panics() {
        Tag::from_word(9);
    }
}
