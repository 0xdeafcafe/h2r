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
/// (docs/engine/native-render/world/native-transparents.md, "The list").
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

/// Primitive list selection at `0x00040de0`. The main view uses list 0.
/// In light views the receiver list takes precedence. A part that also
/// casts is submitted separately to list 2 before this selection.
pub fn primitive_list_index(view_kind: u32, receiver: bool, caster: bool) -> i16 {
    if view_kind == 0 {
        return 0;
    }
    if receiver {
        return 1;
    }
    if !caster { -1 } else { 2 }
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

/// The class of an effect's entry: `0x0001e4e0` keys a particle system's
/// location (`0x001748cc`, handler `0x00173c90`), and `0x0001e5e0` a
/// contrail's polygon, with class 3 and the depth of its position, no
/// radius (`render_bridge::native_scene_lists::transparents`).
pub const EFFECT_CLASS: i32 = 3;

/// The effects' place in `order` (the list's order of `keys`,
/// [`transparent_order`]), as an index into `order`: before the first
/// entry whose class does not sort before [`EFFECT_CLASS`], so every
/// entry of a lower class draws before the effects, as the comparator's
/// class word puts it. The guest interleaves its class-3 geometry with
/// each effect entry by depth; the frame graph draws the view's effects
/// as one stage, at the head of that class.
pub fn effects_place(order: &[usize], keys: &[SortKey]) -> usize {
    order
        .iter()
        .position(|&i| EFFECT_CLASS.wrapping_sub(keys[i].class) <= 0)
        .unwrap_or(order.len())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn key(class: i32, depth: f32) -> SortKey {
        SortKey {
            class,
            depth,
            tie: 0,
            plane: None,
            position: [0.0; 3],
        }
    }

    #[test]
    fn primitive_lists_cover_main_view_and_light_flags() {
        for (receiver, caster, expected) in [
            (false, false, -1), (false, true, 2), (true, false, 1), (true, true, 1),
        ] {
            assert_eq!(primitive_list_index(0, receiver, caster), 0);
            for kind in [1, 2, 3, u32::MAX] {
                assert_eq!(primitive_list_index(kind, receiver, caster), expected);
            }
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

    /// The effects follow every entry of a lower class, whatever its
    /// depth, and lead the effects' own class: a near class-2 glass panel
    /// still draws before them, a far class-3 part after them.
    #[test]
    fn the_effects_go_after_the_lower_classes() {
        // A glass panel reaching under the camera (class 2, near), a far
        // class-0 part, and class-3 parts far and near.
        let keys = [key(2, -0.5), key(3, -40.0), key(0, -60.0), key(3, -2.0)];
        let order = transparent_order(&keys, [0.0; 3]);
        assert_eq!(order, [2, 0, 1, 3]);
        assert_eq!(effects_place(&order, &keys), 2, "after the class-2 glass, before the class-3 parts");
        let lower = [key(2, -1.0), key(1, -9.0)];
        let order = transparent_order(&lower, [0.0; 3]);
        assert_eq!(effects_place(&order, &lower), 2, "after the whole list");
        assert_eq!(effects_place(&[], &[]), 0, "an empty list");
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
