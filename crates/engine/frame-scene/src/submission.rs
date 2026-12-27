//! Decisions shared by section parts and callback geometry. The caller owns
//! the item storage and resolves shader references before submitting.

use crate::{LodScales, layer_sort::primitive_list_index};

const TRANSPARENT: u32 = 1 << 15;
pub const TRANSPARENT_CAPACITY: u32 = 1024;

/// A section part's identity is also the argument passed to its draw callback.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub record: u32,
    pub part: u32,
    pub pixel_size: u8,
}

impl Part {
    pub fn argument(self) -> u32 {
        ((u32::from(self.pixel_size) << 16 | self.record) << 8) | self.part
    }

    pub fn pixels(self, size: f32, screen: f32, alpha: f32) -> f32 {
        ((f32::from(self.pixel_size) * size) * screen) * alpha
    }

    pub fn drawable(kind: u16) -> bool {
        !matches!(kind, 0 | 5)
    }
}

/// A material whose own layers require the override's first level to be
/// checked. Keep the read lazy: many materials have no override.
pub fn skip_override<E>(material: u32, first_level: impl FnOnce() -> Result<u32, E>) -> Result<bool, E> {
    Ok(material & 0x8080 != 0 && material & 0xa == 0 && first_level()? & (1 << 21) != 0)
}

/// When both bits are set, submit to the caster list before the receiver list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Destinations {
    pub main: bool,
    pub caster: bool,
    pub receiver: bool,
    pub sorted: bool,
}

impl Destinations {
    pub fn reserve_sorted(self, count: &mut u32) -> Option<u32> {
        if !self.sorted {
            return None;
        }
        reserve_node(count)
    }

    /// Section submission (0x41040). Grouped parts keep even empty item
    /// masks, but their group supplies the sorted entry.
    pub fn section(view: u32, flags: u32, layers: u32, grouped: bool) -> Self {
        let receiver = flags & 2 != 0;
        let caster = flags & 4 != 0 && view != 3;
        let list = primitive_list_index(view, receiver, caster);
        let item = grouped || layers & !TRANSPARENT != 0;
        Self {
            main: item && list == 0,
            caster: item && (list == 2 || (list == 1 && caster)),
            receiver: item && list == 1,
            sorted: view == 0 && !grouped && layers & TRANSPARENT != 0,
        }
    }

    /// Callback submission (0x41490) takes its list directly. Its narrower
    /// mask is independent of whether the main view also needs a sorted node.
    pub fn callback(list: u16, layers: u32) -> Self {
        let item = layers & 0x0010_006e != 0;
        Self {
            main: item && list == 0,
            receiver: item && list == 1,
            caster: item && list == 2,
            sorted: list == 0 && layers & TRANSPARENT != 0,
        }
    }
}

/// The callback path adds Z, X, Y. Section geometry adds Z, Y, X in
/// `layer_sort::view_depth`. Reassociating these terms changes sorting.
pub fn callback_depth(position: [f32; 3], camera: [f32; 3], forward: [f32; 3]) -> f32 {
    let [x, y, z] = std::array::from_fn(|i| position[i] - camera[i]);
    0.0 - ((z * forward[2] + x * forward[0]) + y * forward[1])
}

/// A full transparent list leaves the cursor unchanged.
pub fn reserve_node(count: &mut u32) -> Option<u32> {
    if *count >= TRANSPARENT_CAPACITY {
        return None;
    }
    let slot = *count;
    *count += 1;
    Some(slot)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrimitiveList {
    pub capacity: i32,
    pub count: i32,
    pub layers: u32,
}

impl PrimitiveList {
    /// Claim one item and accumulate its final layer mask (0x3b9d0).
    pub fn append(&mut self, layers: u32) -> Option<u32> {
        if self.count >= self.capacity {
            return None;
        }
        let index = self.count as u32;
        self.count += 1;
        self.layers |= layers;
        Some(index)
    }
}

impl LodScales {
    /// Select a nonempty shader table's first reached threshold, or its
    /// last level. Bias 5 bypasses all scale and threshold reads.
    pub fn shader_level(
        &self,
        bias: u32,
        pixels: f32,
        count: u32,
        extra_scale: impl FnOnce(u32) -> Option<f32>,
        mut threshold: impl FnMut(u32) -> Option<f32>,
    ) -> Option<u32> {
        let last = count.checked_sub(1)?;
        if bias == 5 {
            return Some(0);
        }
        let size = if self.double? != 0 { pixels * self.two? } else { pixels };
        let scale = match self.scales.get(bias as usize) {
            Some(value) => (*value)?,
            None => extra_scale(bias)?,
        };
        let size = scale * size;
        for level in 0..count {
            if size >= threshold(level)? {
                return Some(level);
            }
        }
        Some(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_and_callback_masks_are_distinct() {
        let empty = Destinations::default();
        for bit in 0..32 {
            let layers = 1u32 << bit;
            let section = Destinations::section(0, 6, layers, false);
            let callback = Destinations::callback(0, layers);
            assert_eq!(section, Destinations { main: bit != 15, sorted: bit == 15, ..empty });
            assert_eq!(callback, Destinations {
                main: matches!(bit, 1 | 2 | 3 | 5 | 6 | 20),
                sorted: bit == 15,
                ..empty
            });
        }
        assert_eq!(Destinations::section(0, 0, TRANSPARENT, true), Destinations { main: true, ..empty });
        assert_eq!(Destinations::section(1, 6, 1, false), Destinations { receiver: true, caster: true, ..empty });
        assert_eq!(Destinations::section(3, 6, 1, false), Destinations { receiver: true, ..empty });
        assert_eq!(Destinations::section(3, 4, 1, false), empty);
        assert_eq!(Destinations::callback(1, u32::MAX), Destinations { receiver: true, ..empty });
        assert_eq!(Destinations::callback(2, u32::MAX), Destinations { caster: true, ..empty });
        assert_eq!(Destinations::callback(u16::MAX, u32::MAX), empty);
    }

    #[test]
    fn level_selection_preserves_read_order_and_nan_fallthrough() {
        let mut view = LodScales::default();
        let unused = |_: u32| -> Option<f32> { panic!("unexpected scale read") };
        assert_eq!(view.shader_level(5, 0.0, 1, unused, |_| panic!()), Some(0));
        assert_eq!(view.shader_level(5, 1.0, 0, unused, |_| panic!()), None);
        view.double = Some(1);
        view.two = Some(2.0);
        view.scales[0] = Some(0.5);
        let mut reads = Vec::new();
        let selected = view.shader_level(0, 8.0, 3, unused, |i| {
            reads.push(i);
            [f32::NAN, 8.0].get(i as usize).copied()
        });
        assert_eq!(reads, [0, 1]);
        assert_eq!(selected, Some(1));
        assert_eq!(view.shader_level(0, f32::NAN, 3, unused, |_| Some(1.0)), Some(2));
        assert_eq!(view.shader_level(0, 1.0, 3, unused, |_| None), None);
        assert_eq!(view.shader_level(9, 1.0, 2, |i| (i == 9).then_some(2.0), |_| Some(4.0)), Some(0));
    }

    #[test]
    fn overrides_read_level_zero_only_when_needed() {
        for mask in [0, 0x82, 0x8008] {
            assert_eq!(skip_override::<()>(mask, || panic!()), Ok(false));
        }
        assert_eq!(skip_override::<()>(0x80, || Ok(1 << 21)), Ok(true));
        assert_eq!(skip_override::<()>(0x8000, || Err(())), Err(()));
    }

    #[test]
    fn full_lists_and_sorted_nodes_exhaust_independently() {
        let part = Part { record: 0x1234, part: 0x56, pixel_size: 0xab };
        assert_eq!(part.argument(), 0xab12_3456);
        assert_eq!(part.pixels(2.0, 3.0, 0.5), 513.0);
        let mut list = PrimitiveList { capacity: 1, count: 0, layers: 2 };
        assert_eq!(list.append(4), Some(0));
        assert_eq!(list.append(8), None);
        assert_eq!((list.count, list.layers), (1, 6));
        let mut cursor = 1023;
        let dest = Destinations::section(0, 0, TRANSPARENT, false);
        assert_eq!(Destinations::default().reserve_sorted(&mut cursor), None);
        assert_eq!(dest.reserve_sorted(&mut cursor), Some(1023));
        assert_eq!(dest.reserve_sorted(&mut cursor), None);
        assert_eq!(cursor, 1024);
    }

    #[test]
    fn callback_depth_adds_x_before_y() {
        let position = [-1.0e20, 1.0, 1.0e20];
        assert_eq!(callback_depth(position, [0.0; 3], [1.0; 3]), -1.0);
        assert_eq!(crate::layer_sort::view_depth(position, [0.0; 3], [1.0; 3], 0.0), 0.0);
    }
}
