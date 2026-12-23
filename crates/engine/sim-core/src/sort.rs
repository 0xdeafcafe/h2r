//! The Xbox C runtime sort shared by UI draw order and AI candidate selection.

/// Retail `qsort` (`0x00321460`). A negative result puts the first argument
/// first. Some callers compare equal scores inconsistently, so both comparison
/// order and the resulting permutation of ties matter.
///
/// The median-of-three quicksort uses an explicit stack and finishes partitions
/// of up to eight entries by selection sort.
pub fn crt_qsort<T>(v: &mut [T], cmp: &dyn Fn(&T, &T) -> i32) {
    const CUTOFF: usize = 8;
    if v.len() < 2 {
        return;
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let (mut lo, mut hi) = (0usize, v.len() - 1);
    loop {
        let size = hi - lo + 1;
        if size <= CUTOFF {
            short_sort(v, lo, hi, cmp);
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
            let mut loguy = lo;
            // Signed: the guest's pointer can step one entry below `lo`.
            let mut higuy = hi as isize;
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
                    if !(higuy > mid as isize && cmp(&v[higuy as usize], &v[mid]) > 0) {
                        break;
                    }
                }
                if higuy < loguy as isize {
                    break;
                }
                v.swap(loguy, higuy as usize);
                if mid as isize == higuy {
                    mid = loguy;
                }
            }
            higuy += 1;
            if (mid as isize) < higuy {
                loop {
                    higuy -= 1;
                    if !(higuy > mid as isize && cmp(&v[higuy as usize], &v[mid]) == 0) {
                        break;
                    }
                }
            }
            if mid as isize >= higuy {
                loop {
                    higuy -= 1;
                    if !(higuy > lo as isize && cmp(&v[higuy as usize], &v[mid]) == 0) {
                        break;
                    }
                }
            }
            if higuy - lo as isize >= hi as isize - loguy as isize {
                if (lo as isize) < higuy {
                    stack.push((lo, higuy as usize));
                }
                if loguy < hi {
                    lo = loguy;
                    continue;
                }
            } else {
                if loguy < hi {
                    stack.push((loguy, hi));
                }
                if (lo as isize) < higuy {
                    hi = higuy as usize;
                    continue;
                }
            }
        }
        match stack.pop() {
            Some((l, h)) => (lo, hi) = (l, h),
            None => return,
        }
    }
}

/// Move the first maximum to the end of each shrinking range.
fn short_sort<T>(v: &mut [T], lo: usize, mut hi: usize, cmp: &dyn Fn(&T, &T) -> i32) {
    while hi > lo {
        let mut max = lo;
        for p in lo + 1..=hi {
            if cmp(&v[p], &v[max]) > 0 {
                max = p;
            }
        }
        v.swap(max, hi);
        hi -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::crt_qsort;

    #[test]
    fn equal_keys_straddle_the_eight_entry_cutoff() {
        let cases: &[&[usize]] = &[
            &[],
            &[0],
            &[1, 2, 3, 4, 5, 6, 0],
            &[1, 2, 3, 4, 5, 6, 7, 0],
            &[0, 1, 2, 3, 4, 5, 6, 7, 8],
        ];
        for &expected in cases {
            let mut ids: Vec<_> = (0..expected.len()).collect();
            crt_qsort(&mut ids, &|_, _| 0);
            assert_eq!(ids, expected);
        }
    }

    #[test]
    fn the_first_partition_compares_in_retail_order() {
        let mut ids = [0, 1, 2, 3, 4, 5, 6, 7, 8];
        let calls = std::cell::RefCell::new(Vec::new());
        crt_qsort(&mut ids, &|&a, &b| {
            calls.borrow_mut().push((a, b));
            0
        });
        // The right scan and the equal-key scan both compare (7, 4).
        assert_eq!(
            calls.into_inner(),
            [
                (0, 4),
                (0, 8),
                (4, 8),
                (1, 4),
                (2, 4),
                (3, 4),
                (5, 4),
                (6, 4),
                (7, 4),
                (8, 4),
                (7, 4),
                (7, 4),
                (6, 4),
                (5, 4),
                (3, 4),
                (2, 4),
                (1, 4),
            ]
        );
    }

    #[test]
    fn repeated_keys_keep_the_same_ids_after_partition_and_short_sort() {
        let mut ids: Vec<i32> = (0..19).collect();
        crt_qsort(&mut ids, &|&a, &b| a % 3 - b % 3);
        assert_eq!(
            ids,
            [
                0, 15, 12, 3, 9, 6, 18, 7, 1, 4, 10, 16, 13, 14, 8, 11, 2, 17, 5
            ]
        );
    }
}
