//! `x::math`: maths and the CRT, typed where the callee is small enough to read whole.

use super::call_mem;
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};
use crate::fp;

/// `2b400` (`eax` a pointer to two floats, normalised in place; the length in `xmm0`): as `30bf0`
/// for `x` and `y` alone: `sqrt(x*x + y*y)` on the x87, a magnitude under `1e-4` leaves them and
/// returns 0, otherwise each is multiplied by `1.0 / length` in the SSE unit.
pub fn f2b400(_cx: &mut AiCx, v: &mut [f32; 3]) -> f32 {
    let x = fp::x87();
    let (a, b) = (fp::ld(&x, v[0]), fp::ld(&x, v[1]));
    let sum = x.add(x.mul(a, a), x.mul(b, b));
    let root = x.sqrt(sum);
    let length = f32::from_bits(x.store32(root));
    let epsilon = fp::ld(&x, f32::from_bits(0x38d1_b717));
    if fp::above(&x, epsilon, x.abs(root)) {
        return 0.0;
    }
    let inverse = 1.0f32 / length;
    v[0] *= inverse;
    v[1] *= inverse;
    length
}

/// `30bf0` (`eax` a pointer to three floats, normalised in place; the length in `xmm0`): the
/// squared length is summed on the x87 in `x*x + y*y + z*z` order, its root is the length, and a
/// length whose magnitude is under `[0x45dbdc]` (`1e-4`) leaves the vector as it is and
/// returns 0. Otherwise each component is multiplied by `[0x45dbc0] / length` (`1.0`), the
/// length stored as an `f32`, in the SSE unit.
pub fn f30bf0(_cx: &mut AiCx, v: &mut [f32; 3]) -> f32 {
    fp::normalise3(v)
}

/// `11df30` (`ecx` a pointer to a direction of three floats, read; `eax` a pointer to two floats, written): the
/// direction's heading and pitch, `fpatan` of its second and first and of its third and its length in the plane.
pub async fn euler_angles2d_from_vector3d(cx: &mut AiCx<'_>, direction: [f32; 3]) -> [f32; 2] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), &[0; 2])), Some(Mem::floats(Slot::Reg(Reg::Ecx), &direction))];
    call_mem(cx, 0x11df30, &[], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<2>()
}

/// `11e000` (`eax` a segment's vector, `ecx` its origin, `edx` a point: three floats each, read; the answer in `xmm0`):
/// the squared distance from the point to the segment from the origin along the vector.
pub async fn point_to_line_distance_squared3d(cx: &mut AiCx<'_>, vector: [f32; 3], origin: [f32; 3], point: [f32; 3]) -> f32 {
    let mut mem = [
        Some(Mem::floats(Slot::Reg(Reg::Eax), &vector)),
        Some(Mem::floats(Slot::Reg(Reg::Ecx), &origin)),
        Some(Mem::floats(Slot::Reg(Reg::Edx), &point)),
    ];
    call_mem(cx, 0x11e000, &[], &[], &mut mem).await.float
}

/// `11e130` (`eax` and `esi` two vectors, `ecx` and `edi` two points: three floats each, read; the answer in `xmm0`):
/// the squared distance between the lines through the two points along the two vectors.
pub async fn vector_to_line_distance_squared3d(cx: &mut AiCx<'_>, first: [f32; 3], second: [f32; 3], first_point: [f32; 3], second_point: [f32; 3]) -> f32 {
    let mut mem = [
        Some(Mem::floats(Slot::Reg(Reg::Eax), &first)),
        Some(Mem::floats(Slot::Reg(Reg::Esi), &second)),
        Some(Mem::floats(Slot::Reg(Reg::Ecx), &first_point)),
        Some(Mem::floats(Slot::Reg(Reg::Edi), &second_point)),
    ];
    call_mem(cx, 0x11e130, &[], &[], &mut mem).await.float
}

/// `13da70` (`ecx` the count, `eax` the base, stack: the element size, the comparator, a context): the
/// engine's quicksort over `slots`, with the comparator as retail calls it: `after(a, b)` is whether
/// `a` sorts after `b`. A range of more than eight elements is partitioned around its middle element
/// (moved to the front), scanning in from both ends while the comparator does not fire, the smaller
/// side first; a short range moves its first greatest element to the end, repeatedly. Equal keys end
/// where those swaps leave them, which a stable sort would not give.
pub fn qsort_elements<T: Copy>(mut slots: &mut [T], after: &impl Fn(T, T) -> bool) {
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
            qsort_elements(lo, after);
            slots = hi;
        } else {
            qsort_elements(hi, after);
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

#[cfg(test)]
mod tests {
    use super::qsort_elements;

    #[test]
    fn a_short_range_moves_the_first_greatest_to_the_end() {
        // Keys equal in the first field: the first of the two greatest is the one moved to the end.
        let mut v = [(1, 'a'), (3, 'b'), (3, 'c'), (2, 'd')];
        qsort_elements(&mut v, &|a, b| a.0 > b.0);
        assert_eq!(v, [(1, 'a'), (2, 'd'), (3, 'c'), (3, 'b')]);
    }

    #[test]
    fn a_long_range_comes_out_ordered() {
        let mut v: Vec<u32> = (0..100).map(|i| (i * 37 + 11) % 101).collect();
        qsort_elements(&mut v, &|a, b| a > b);
        assert!(v.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn nothing_and_one_are_left_alone() {
        let mut none: [u8; 0] = [];
        qsort_elements(&mut none, &|a, b| a > b);
        let mut one = [7u8];
        qsort_elements(&mut one, &|a, b| a > b);
        assert_eq!(one, [7]);
    }
}
