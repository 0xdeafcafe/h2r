//! Convex casters and footing for one immutable lighting scene.
use super::{Instance, dot, sub};
use sim_collision::hulls::{self, Hull};

/// One convex solid of an instance and its box.
struct Solid {
    hull: Hull,
    opaque: bool,
    lo: [f32; 3],
    hi: [f32; 3],
}

pub(super) fn opaque(piece: &agent::hot::instances::Hull) -> bool {
    piece.faces.iter().any(|f| f.material != "starter/forerunner_glass")
}

impl Solid {
    /// The solid of `faces` (rings, counter-clockwise seen from outside);
    /// `None` with no face of three points.
    fn of(piece: &agent::hot::instances::Hull) -> Option<Self> {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let mut planes = Vec::new();
        // A window frame can share the instance with its panes. Only a
        // wholly glazed hull passes light. Keep its planes for footing.
        let opaque = opaque(piece);
        for face in &piece.faces {
            let ring = &face.ring;
            if ring.len() < 3 {
                continue;
            }
            for p in ring {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            let (a, b, c) = (ring[0], ring[1], ring[2]);
            let (u, v) = (sub(b, a), sub(c, a));
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let len = dot(n, n).sqrt();
            if len > 1e-9 && len.is_finite() {
                let n = n.map(|x| x / len);
                planes.push([n[0], n[1], n[2], dot(n, a)]);
            }
        }
        (planes.len() >= 4).then_some(Self {
            hull: Hull { planes },
            opaque,
            lo,
            hi,
        })
    }
}

/// Preorder, with an escape index just past each subtree. The ground bakes
/// trace millions of short segments. No per-ray stack or allocation.
struct Node {
    lo: [f32; 3],
    hi: [f32; 3],
    skip: usize,
    leaf: std::ops::Range<usize>,
}

pub(super) struct Solids {
    pieces: Vec<Solid>,
    nodes: Vec<Node>,
}

impl Solids {
    pub(super) fn new(instances: &[Instance]) -> Self {
        let pieces = instances
            .iter()
            .flat_map(|i| &i.hulls)
            .filter_map(Solid::of)
            .collect();
        let mut tree = Self {
            pieces,
            nodes: Vec::new(),
        };
        if !tree.is_empty() {
            tree.build(0, tree.pieces.len());
        }
        tree
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    fn build(&mut self, start: usize, end: usize) {
        let pieces = &mut self.pieces[start..end];
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for s in pieces.iter() {
            for k in 0..3 {
                lo[k] = lo[k].min(s.lo[k]);
                hi[k] = hi[k].max(s.hi[k]);
            }
        }
        let here = self.nodes.len();
        if pieces.len() <= 6 {
            self.nodes.push(Node {
                lo,
                hi,
                skip: here + 1,
                leaf: start..end,
            });
            return;
        }
        self.nodes.push(Node {
            lo,
            hi,
            skip: 0,
            leaf: 0..0,
        });
        let axis = (0..3)
            .max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b])))
            .unwrap();
        let middle = pieces.len() / 2;
        let centre = |s: &Solid| s.lo[axis] + s.hi[axis];
        pieces.select_nth_unstable_by(middle, |a, b| centre(a).total_cmp(&centre(b)));
        self.build(start, start + middle);
        self.build(start + middle, end);
        self.nodes[here].skip = self.nodes.len();
    }

    pub(super) fn blocks(&self, from: [f32; 3], delta: [f32; 3]) -> bool {
        self.trace::<true>(from, delta).is_some()
    }

    pub(super) fn nearest(&self, from: [f32; 3], delta: [f32; 3]) -> Option<f32> {
        self.trace::<false>(from, delta)
    }

    /// Light stops at the first opaque hit. Footing takes the closest hit
    /// on any solid, including glazing. Keep the original inclusive box
    /// test at leaves so touching a face still reaches the hull test.
    fn trace<const LIGHT: bool>(&self, from: [f32; 3], delta: [f32; 3]) -> Option<f32> {
        let lo = [0, 1, 2].map(|i| from[i].min(from[i] + delta[i]));
        let hi = [0, 1, 2].map(|i| from[i].max(from[i] + delta[i]));
        let outside = |a: [f32; 3], b: [f32; 3]| {
            hi[0] < a[0]
                || lo[0] > b[0]
                || hi[1] < a[1]
                || lo[1] > b[1]
                || hi[2] < a[2]
                || lo[2] > b[2]
        };
        let mut best = None;
        let mut i = 0;
        while let Some(node) = self.nodes.get(i) {
            if outside(node.lo, node.hi) {
                i = node.skip;
                continue;
            }
            i += 1;
            for s in &self.pieces[node.leaf.clone()] {
                if (LIGHT && !s.opaque) || outside(s.lo, s.hi) {
                    continue;
                }
                if let Some(hit) = hulls::enter(&s.hull, from, delta, 1.0) {
                    if LIGHT {
                        return Some(hit.fraction);
                    }
                    best = Some(best.map_or(hit.fraction, |d: f32| d.min(hit.fraction)));
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::built_light::tests::cube;

    #[test]
    fn indexed_light_and_footing_agree_with_full_scan() {
        let empty = Solids::new(&[]);
        assert!(!empty.blocks([0.; 3], [1.; 3]));
        assert_eq!(empty.nearest([0.; 3], [1.; 3]), None);
        let mut instances = Vec::new();
        for i in 0..103 {
            let at = [
                (i % 7) as f32 * 4.,
                ((i / 7) % 5) as f32 * 4.,
                (i / 35) as f32 * 4.,
            ];
            let mut item = cube(&i.to_string(), at, at.map(|x| x + 2.));
            if i % 3 == 0 {
                for face in &mut item.hulls[0].faces {
                    face.material = "starter/forerunner_glass".into();
                }
            }
            instances.push(item);
        }
        let tree = Solids::new(&instances);
        let check = |from: [f32; 3], delta: [f32; 3]| {
            let mut light = false;
            let mut nearest = None;
            for piece in &tree.pieces {
                if (0..3).any(|k| {
                    let (a, b) = (from[k], from[k] + delta[k]);
                    a.max(b) < piece.lo[k] || a.min(b) > piece.hi[k]
                }) {
                    continue;
                }
                if let Some(hit) = hulls::enter(&piece.hull, from, delta, 1.0) {
                    light |= piece.opaque;
                    nearest = Some(nearest.map_or(hit.fraction, |d: f32| d.min(hit.fraction)));
                }
            }
            assert_eq!(tree.blocks(from, delta), light, "{from:?} + {delta:?}");
            assert_eq!(tree.nearest(from, delta), nearest, "{from:?} + {delta:?}");
        };
        for x in 0..32 {
            for y in 0..24 {
                let from = [x as f32, y as f32, 12.];
                for delta in [[0., 0., -14.], [-13., 7., -18.], [7., -15., -2.], [0.; 3]] {
                    check(from, delta);
                }
            }
        }
        let from = [1., 1., 3.];
        assert!(!tree.blocks(from, [0., 0., -2.]));
        assert_eq!(tree.nearest(from, [0., 0., -2.]), Some(0.5));
    }
}
