//! Draw order shared by render layers and the transparent queue.

/// The layer sort at `0x0013da70` moves the middle pivot to the first slot, then scans
/// until the boolean comparator fires on each side. The larger partition
/// goes on the stack. Short partitions move the first maximum to the end.
/// Exact swaps matter both for equal keys and for the plane comparator.
pub fn sort<T: Copy>(mut slots: &mut [T], after: &impl Fn(T, T) -> bool) {
    while slots.len() > 8 {
        slots.swap(0, slots.len() / 2);
        let pivot = slots[0];
        let (mut left, mut right) = (0, slots.len());
        loop {
            left += 1;
            while left < slots.len() && !after(slots[left], pivot) {
                left += 1;
            }
            right -= 1;
            while right > 0 && !after(pivot, slots[right]) {
                right -= 1;
            }
            if right < left {
                break;
            }
            slots.swap(left, right);
        }
        slots.swap(0, right);
        let (lo, tail) = slots.split_at_mut(right);
        let hi = &mut tail[left - right..];
        if lo.len() < hi.len() {
            sort(lo, after);
            slots = hi;
        } else {
            sort(hi, after);
            slots = lo;
        }
    }
    for end in (1..slots.len()).rev() {
        let mut largest = 0;
        for i in 1..=end {
            if after(slots[i], slots[largest]) {
                largest = i;
            }
        }
        slots.swap(largest, end);
    }
}

/// A transparent list entry's key, as the comparator `0x0001e700` reads
/// it: `+0` the class, `+4` the view depth, `+8` the tie word, the plane
/// at `+0x10` when `+0xc` is set, and `+0x64` the position
/// (docs/rewrites/native-render/world/native-transparents.md, "The list").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SortKey {
    pub class: i32,
    pub depth: f32,
    pub tie: i32,
    pub plane: Option<([f32; 3], f32)>,
    pub position: [f32; 3],
}

impl SortKey {
    /// `0x0001e700`: whether `self` sorts after `other`, `camera` the
    /// view position the plane test reads (`[0x004b9da0]`). The plane
    /// comparator uses an ordered SSE `>` and adds Z, Y, X in that order.
    /// Its two branches need not define a total order.
    pub fn after(&self, other: &Self, camera: [f32; 3]) -> bool {
        fn side(n: [f32; 3], d: f32, p: [f32; 3]) -> bool {
            d > (n[2] * p[2] + n[1] * p[1]) + n[0] * p[0]
        }
        if self.class != other.class {
            return self.class.wrapping_sub(other.class) > 0;
        }
        if let Some((n, d)) = self.plane {
            return side(n, d, camera) != side(n, d, other.position);
        }
        if let Some((n, d)) = other.plane {
            return side(n, d, camera) == side(n, d, self.position);
        }
        if self.depth > other.depth {
            return true;
        }
        if other.depth > self.depth {
            return false;
        }
        self.tie.wrapping_sub(other.tie) > 0
    }
}

/// `0x00040e10`: a geometry entry's class from its shader's flags `+0x16`
/// (bit 0 and bit 1).
pub fn geometry_class(flags: u8) -> i32 {
    [3, 1, 2, 0][usize::from(flags & 3)]
}

/// The view depth a geometry entry at `position` is keyed by, as
/// `0x00041390` and the BSP's queue make it: the position along the
/// view's `forward` from `camera`, summed Z, Y, X, negated, less
/// `radius` (the record's depth bias; 0 for the structure).
pub fn view_depth(position: [f32; 3], camera: [f32; 3], forward: [f32; 3], radius: f32) -> f32 {
    let [x, y, z] = std::array::from_fn(|i| position[i] - camera[i]);
    (0.0 - ((z * forward[2] + y * forward[1]) + x * forward[0])) - radius
}

/// The order `TRANSPARENT_SORT` (`0x0013df80`) with the comparator
/// `0x0001e700` leaves `keys` in, given in the list's order: indices into
/// `keys`, first drawn first.
pub fn transparent_order(keys: &[SortKey], camera: [f32; 3]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..keys.len()).collect();
    if order.len() > 1 {
        sort(&mut order, &|a, b| keys[a].after(&keys[b], camera));
    }
    order
}

/// The dispatch order of world and object sort slots. Layer 5 compares the
/// inherited distance word, packed model/section and source index. The other
/// opaque layers compare the selected program, shader, group and vertex class.
pub fn geometry(slots: &mut [[u8; 24]], layer: u32) {
    let half = |s: &[u8; 24], at| u16::from_le_bytes([s[at], s[at + 1]]);
    let word = |s: &[u8; 24], at| u32::from_le_bytes(s[at..at + 4].try_into().unwrap());
    if layer == 5 {
        let key = |s: &[u8; 24]| {
            (
                s[5],
                half(s, 6),
                word(s, 16),
                half(s, 2),
                word(s, 12),
                half(s, 0),
            )
        };
        sort(slots, &|a, b| key(&a) > key(&b));
    } else {
        let key = |s: &[u8; 24]| (word(s, 16), half(s, 2), s[5], half(s, 8));
        sort(slots, &|a, b| key(&a) > key(&b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_order_uses_inherited_words_and_breaks_final_ties_by_source_slot() {
        let mut entries = [[0u8; 24]; 4];
        for (s, (id, distance, model_section)) in
            entries
                .iter_mut()
                .zip([(9u16, 31u16, 1u32), (4, 7, 2), (5, 7, 1), (2, 7, 1)])
        {
            s[..2].copy_from_slice(&id.to_le_bytes());
            s[6..8].copy_from_slice(&distance.to_le_bytes());
            s[12..16].copy_from_slice(&model_section.to_le_bytes());
        }
        geometry(&mut entries, 5);
        assert_eq!(entries.map(|s| s[0]), [2, 5, 4, 9]);
    }

    #[test]
    fn opaque_program_order_preserves_the_partition_swaps_for_equal_keys() {
        let mut entries: [[u8; 24]; 9] = std::array::from_fn(|i| {
            let mut slot = [0u8; 24];
            slot[0] = i as u8;
            slot
        });
        geometry(&mut entries, 3);
        assert_eq!(entries.map(|s| s[0]), [4, 1, 2, 3, 0, 5, 6, 7, 8]);
    }

    fn key(class: i32, depth: f32) -> SortKey {
        SortKey {
            class,
            depth,
            tie: 0,
            plane: None,
            position: [0.0; 3],
        }
    }

    /// The class sorts first (`0x00040e10`'s 0 before 3), then the view
    /// depth, farthest (most negative) first: a structure part and an
    /// object part of one class interleave by depth alone.
    #[test]
    fn transparents_sort_by_class_then_far_to_near() {
        let keys = [key(3, -2.0), key(3, -9.0), key(0, -1.0), key(3, -5.0)];
        assert_eq!(transparent_order(&keys, [0.0; 3]), [2, 1, 3, 0]);
        assert_eq!(geometry_class(0), 3);
        assert_eq!(geometry_class(1), 1);
        assert_eq!(geometry_class(2), 2);
        assert_eq!(geometry_class(3), 0);
    }

    /// The depth is the position along the view, negated, less the
    /// radius: in front of the camera it is negative, and a bias draws a
    /// part as if it were farther.
    #[test]
    fn the_view_depth_is_negated_distance_along_the_view_less_the_radius() {
        let depth = view_depth([1.0, 4.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0);
        assert_eq!(depth, -4.0);
        assert_eq!(
            view_depth([1.0, 4.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.5),
            -4.5
        );
    }
}
