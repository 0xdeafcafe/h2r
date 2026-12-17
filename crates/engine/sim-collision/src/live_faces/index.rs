//! Bounds over consecutive slots. Faces of one piece usually occupy adjacent
//! slots. Grouping by slot preserves the exact query order even after reuse.
use super::Slot;

const LEAF: usize = 8;
const FAN: usize = 16;

#[derive(Clone, Copy)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}

impl Bounds {
    const EMPTY: Self = Self {
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
    };

    fn union(mut self, other: Self) -> Self {
        for i in 0..3 {
            self.min[i] = self.min[i].min(other.min[i]);
            self.max[i] = self.max[i].max(other.max[i]);
        }
        self
    }

    fn meets(self, q: Self) -> bool {
        self.min[0] <= q.max[0]
            && self.max[0] >= q.min[0]
            && self.min[1] <= q.max[1]
            && self.max[1] >= q.min[1]
            && self.min[2] <= q.max[2]
            && self.max[2] >= q.min[2]
    }
}

pub(super) struct Index {
    groups: Vec<Bounds>,
    leaves: Vec<Bounds>,
}

impl Index {
    pub(super) const fn new() -> Self {
        Self {
            groups: Vec::new(),
            leaves: Vec::new(),
        }
    }

    pub(super) fn rebuild(&mut self, slots: &[Slot]) {
        self.leaves.clear();
        self.leaves.extend(slots.chunks(LEAF).map(|chunk| {
            chunk
                .iter()
                .filter_map(|s| s.face.as_ref())
                .map(|f| Bounds {
                    min: f.min,
                    max: f.max,
                })
                .fold(Bounds::EMPTY, Bounds::union)
        }));
        self.groups.clear();
        self.groups.extend(
            self.leaves
                .chunks(FAN)
                .map(|chunk| chunk.iter().copied().fold(Bounds::EMPTY, Bounds::union)),
        );
    }

    pub(super) fn query(&self, slots: &[Slot], min: [f32; 3], max: [f32; 3], out: &mut Vec<u32>) {
        let query = Bounds { min, max };
        for (i, group) in self.groups.iter().enumerate() {
            if !group.meets(query) {
                continue;
            }
            let first = i * FAN;
            let end = (first + FAN).min(self.leaves.len());
            for (j, leaf) in self.leaves[first..end].iter().enumerate() {
                if !leaf.meets(query) {
                    continue;
                }
                let start = (first + j) * LEAF;
                let stop = (start + LEAF).min(slots.len());
                for (offset, slot) in slots[start..stop].iter().enumerate() {
                    let Some(f) = &slot.face else { continue };
                    if (Bounds {
                        min: f.min,
                        max: f.max,
                    })
                    .meets(query)
                    {
                        out.push(super::key((start + offset) as u16, slot.generation));
                    }
                }
            }
        }
    }
}
