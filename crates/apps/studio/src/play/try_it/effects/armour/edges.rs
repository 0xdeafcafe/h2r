//! Bake the player's mesh seams into the private armour pictures. Keep the
//! outer edges of each UV island and sharp folds, ignoring the diagonals
//! inside a panel. Only the highest visible detail contributes lines.

use std::collections::HashMap;

use content_kit::stage::texture::Image;
use tags::defs::{self, Defs, Val};
use tags::model_loose;
use tags::repo::{LooseTag, TagSource};

use super::finish::SIDE;
use crate::app::pose_background::Background;

type Point = [f32; 3];
type Line = [[f32; 2]; 2];

#[derive(Default)]
pub(super) struct Edges(HashMap<u32, Vec<Line>>);

/// A section can lack a readable local resource. Its shader still gets
/// the texture highlights and the visor still gets its reflection.
pub(super) fn of(src: &mut dyn TagSource, tag: &LooseTag) -> Edges {
    let mut edges = Edges::default();
    let Some(def) = Defs::builtin().group(tag.key.group) else { return edges };
    let Ok(rec) = defs::decode(def, tag) else { return edges };
    let Some(Val::Block(sections)) = rec.get("sections") else { return edges };
    for index in model_loose::visible_sections(&rec, sections.len()) {
        let Ok((geo, v)) = model_loose::section(&rec, index, &mut |r| src.raw(r).map_err(|e| e.to_string()))
            else { continue };
        let mut sides = Sides::default();
        for part in geo.parts.iter().filter(|p| p.is_drawn()) {
            for tri in geo.part_triangles(part) {
                let ids = tri.map(usize::from);
                if ids.iter().any(|&i| i >= v.positions.len() || i >= v.texcoords.len()) {
                    continue;
                }
                sides.add(u32::from(part.material), ids, ids.map(|i| v.positions[i]));
            }
        }
        for ((slot, a, b), (_, show)) in sides.0 {
            if show {
                edges.0.entry(slot).or_default().push([v.texcoords[a], v.texcoords[b]]);
            }
        }
    }
    edges
}

#[derive(Default)]
struct Sides(HashMap<(u32, usize, usize), (Point, bool)>);

impl Sides {
    fn add(&mut self, slot: u32, ids: [usize; 3], [a, b, c]: [Point; 3]) {
        let diff = |p: Point| [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
        let [x, y, z] = diff(b);
        let [u, v, w] = diff(c);
        let n = [y * w - z * v, z * u - x * w, x * v - y * u];
        let length = n.iter().map(|x| x * x).sum::<f32>().sqrt();
        if !length.is_finite() || length < 1e-10 {
            return;
        }
        let normal = n.map(|x| x / length);
        for i in 0..3 {
            let (a, b) = (ids[i], ids[(i + 1) % 3]);
            self.0.entry((slot, a.min(b), a.max(b)))
                .and_modify(|(first, show)| {
                    // A shared edge needs a fold of at least 60 degrees.
                    *show = (0..3).map(|j| first[j] * normal[j]).sum::<f32>() < 0.5;
                })
                .or_insert((normal, true));
        }
    }
}

impl Edges {
    pub(super) fn draw(&self, slot: u32, image: &mut Image) {
        // Only the plate atlas has this resolution. Leave glass smooth.
        if image.width != SIDE as u32 || image.height != SIDE as u32 {
            return;
        }
        let Some(lines) = self.0.get(&slot) else { return };
        let ink = Background::grid_colours().floor.map(|c| (c * 132.0) as u8);
        for &[a, b] in lines {
            let [du, dv] = [b[0] - a[0], b[1] - a[1]];
            let span = du.abs().max(dv.abs()) * SIDE as f32;
            // Avoid degenerate UVs and tiled detail maps.
            if !(1.0..=SIDE as f32).contains(&span) || !du.is_finite() || !dv.is_finite() {
                continue;
            }
            let steps = span.ceil() as u32;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let texel = |x: f32| ((x * SIDE as f32).floor() as i32).rem_euclid(SIDE as i32) as u32;
                let (x, y) = (texel(a[0] + du * t), texel(a[1] + dv * t));
                let mut rgba = image.get(x, y);
                for i in 0..3 {
                    rgba[i] = rgba[i].max(ink[i]);
                }
                image.set(x, y, rgba);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edge_marks_one_texel_on_its_own_plate() {
        let mut edges = Edges::default();
        edges.0.insert(2, vec![[[0.25, 0.5], [0.75, 0.5]]]);
        let dark = [6, 9, 13, 255];
        let mut plate = Image::new(SIDE as u32, SIDE as u32, dark);
        let m = SIDE as u32 / 2;
        edges.draw(0, &mut plate);
        assert_eq!(plate.get(m, m), dark);
        edges.draw(2, &mut plate);
        assert_ne!(plate.get(m, m), dark);
        assert_eq!(plate.get(m, m - 1), dark);
        assert_eq!(plate.get(m, m + 1), dark);
    }

    #[test]
    fn a_flat_panel_loses_its_diagonal_but_a_fold_keeps_it() {
        for (corner, folded) in [([1.0, 1.0, 0.0], false), ([0.5, 0.5, 1.0], true)] {
            let mut sides = Sides::default();
            let (b, c) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
            sides.add(0, [0, 1, 2], [[0.0; 3], b, c]);
            sides.add(0, [2, 1, 3], [c, b, corner]);
            assert!(sides.0[&(0, 0, 1)].1);
            assert_eq!(sides.0[&(0, 1, 2)].1, folded);
        }
    }
}
