//! The unchanged water mesh is the pick target. Presets change only the
//! material and the wave inputs used for drawing. The game has already
//! registered its simulation water before the authoring pass.
use super::*;
use super::styles::KEYS;
use level_packs::texture_pack::{Pack as Textures, Texture};
use level_packs::water_pack::{Layout, Surface};
use std::collections::{BTreeMap, HashSet};

type Point = [f32; 3];

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct BuiltIn {
    pub id: String,
    pub look: String,
    pub style: String,
    pub centre: Point,
    positions: Vec<Point>,
    indices: Vec<[u32; 3]>,
}

impl BuiltIn {
    fn new(id: String, look: String, surface: &Surface) -> Self {
        let centre = surface
            .bounds()
            .map(|(lo, hi)| std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5))
            .unwrap_or_default();
        Self {
            id,
            look,
            style: "original".into(),
            centre,
            positions: surface.vertices.iter().map(|v| v.position).collect(),
            indices: surface.triangles.clone(),
        }
    }

    pub fn json(&self) -> Value {
        json!({"id":self.id,"look":self.look,"style":self.style,"centre":self.centre})
    }

    fn hit(&self, eye: Point, dir: Point) -> Option<f32> {
        self.indices
            .iter()
            .filter_map(|t| {
                let [a, b, c] = t.map(|i| self.positions.get(i as usize).copied());
                native_render::world_pick::ray_triangle(eye, dir, [a?, b?, c?]).filter(|v| v.is_finite())
            })
            .min_by(f32::total_cmp)
    }
}

pub(super) fn pick(rows: &[BuiltIn], eye: Point, dir: Point) -> Value {
    rows.iter()
        .filter_map(|row| Some((row.hit(eye, dir)?, &row.id)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(Value::Null, |(distance, id)| json!({"id":id,"distance":distance}))
}

/// Bind each requested material just once. Keep original look indices stable,
/// including when a package references a look on another surface.
pub(super) fn apply(
    pack: &mut Pack,
    doc: &authored::Doc,
    plain: &dyn Fn() -> Look,
) -> (Appended, Vec<BuiltIn>, Vec<Texture>) {
    let mut done = Appended::default();
    let mut built = Vec::new();
    let mut extra = Vec::new();
    let mut known = BTreeMap::new();
    let mut used = map_keys(pack);
    let mut first = u64::MAX - KEYS + 1;
    let mut preset = |id: &str, looks: &mut Vec<Look>, skipped: &mut Vec<String>| {
        let style = doc.styles.get(id)?;
        if let Some(hit) = known.get(style) {
            return Some(*hit);
        }
        let Ok(index) = u16::try_from(looks.len()) else {
            skipped.push(format!("{id}: too many water looks"));
            return None;
        };
        while (0..KEYS).any(|n| used.contains(&(first + n))) {
            first -= KEYS;
        }
        let Some((look, textures, wave)) = super::styles::make(style, first) else {
            skipped.push(format!("{id}: unknown water style {style:?}"));
            return None;
        };
        used.extend(textures.iter().map(|t| t.key));
        extra.extend(textures);
        looks.push(look);
        known.insert(style.clone(), (index, wave));
        Some((index, wave))
    };
    for (i, s) in pack.surfaces.iter_mut().enumerate() {
        let id = format!("bsp:{:08x}:{i}", pack.structure_checksum);
        let Some(original) = pack.looks.get(usize::from(s.look)) else {
            continue;
        };
        let mut row = BuiltIn::new(id, original.name.clone(), s);
        if let Some((look, wave)) = preset(&row.id, &mut pack.looks, &mut done.skipped) {
            paint(s, look, wave);
            row.style.clone_from(&doc.styles[&row.id]);
        }
        built.push(row);
    }
    // Append in document order, including when the original look is absent
    // but an explicit portable preset can draw this particular surface.
    for s in &doc.surfaces {
        if let Some((look, wave)) = preset(&format!("placed:{}", s.id), &mut pack.looks, &mut done.skipped) {
            let mut surface = authored::surface_of(s, look);
            paint(&mut surface, look, wave);
            pack.surfaces.push(surface);
            done.added += 1;
        } else {
            let one = authored::Doc {
                surfaces: vec![s.clone()],
                ..Default::default()
            };
            let result = authored::append(pack, &one, plain);
            done.added += result.added;
            done.skipped.extend(result.skipped);
        }
    }
    (done, built, extra)
}

fn paint(s: &mut Surface, look: u16, wave: [f32; 9]) {
    s.look = look;
    // Adjacent BSP parts can restart or rotate their original bump UVs.
    // Displacing those independently opens cracks along the shared edge.
    // Give flat lakes the same phase and axes as a Studio rectangle.
    let planar_waves = wave[0] > 0.0
        && s.bounds().is_some_and(|(lo, hi)| hi[2] - lo[2] <= native_render::world::WATER_FLAT);
    for vertex in &mut s.vertices {
        vertex.water = wave;
        if planar_waves {
            vertex.uv = [vertex.position[0] * authored::UV_PER_UNIT, vertex.position[1] * authored::UV_PER_UNIT];
            vertex.normal = [0.0, 0.0, 1.0];
            vertex.tangent = [1.0, 0.0, 0.0];
            vertex.binormal = [0.0, -1.0, 0.0];
        }
    }
}

fn map_keys(pack: &Pack) -> HashSet<u64> {
    pack.looks
        .iter()
        .flat_map(|l| &l.maps)
        .chain(pack.ripples.iter().map(|r| &r.pattern))
        .filter(|m| m.layout != Layout::None)
        .map(|m| m.key)
        .collect()
}

/// A shared level texture pack may be very large. Only copy maps referenced
/// by the water passes when combining it with the tiny preset textures.
pub(crate) fn water_maps(pack: &Pack, base: Option<&Textures>, mut extra: Vec<Texture>) -> Option<Textures> {
    if extra.is_empty() {
        return None;
    }
    if let Some(base) = base {
        let mut keys = map_keys(pack);
        for t in &extra {
            keys.remove(&t.key);
        }
        extra.extend(base.textures.iter().filter(|t| keys.contains(&t.key)).cloned());
    }
    Some(Textures {
        structure_checksum: pack.structure_checksum,
        textures: extra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halo3_waves_and_reflections_join_across_converted_lake_parts() {
        use level_packs::water_pack::map;
        use native_render::water;

        let (h1, _, _) = styles::make("halo1", 0).unwrap();
        let (h2, _, _) = styles::make("halo2", KEYS).unwrap();
        let (rects, _) = authored::Doc::default().add(None, [0., 0., 4., 4.], 1., "plain").unwrap();
        let (rects, _) = rects.add(None, [4., 0., 8., 4.], 1., "plain").unwrap();
        let left = authored::surface_of(&rects.surfaces[0], 0);
        let mut right = authored::surface_of(&rects.surfaces[1], 1);
        for v in &mut right.vertices {
            v.uv = [0., 0.];
            v.tangent = [0., 1., 0.];
            v.binormal = [1., 0., 0.];
        }
        let original = Pack {
            structure_checksum: 0xaf,
            looks: vec![h1, h2],
            surfaces: vec![left, right],
            underwater: vec![],
            ripples: None,
        };
        let mut doc = authored::Doc::default();
        for i in 0..2 {
            doc.styles.insert(format!("bsp:000000af:{i}"), "halo3".into());
        }
        let mut pack = original.clone();
        let plain = crate::native_water_h2::plain_look;
        let (done, _, extra) = apply(&mut pack, &doc, &plain);
        assert!(done.skipped.is_empty());
        let look = &pack.looks[2];
        assert_eq!(look.options.reflection, 1);
        assert!(!look.options.cube_reflection);
        for slot in [map::DISPLACEMENT, map::SLOPE, map::ENVIRONMENT] {
            assert!(extra.iter().any(|t| t.key == look.maps[slot].key));
        }
        let planes = water::planes(&pack);
        assert_eq!(planes.len(), 1);
        assert_eq!((planes[0].bounds.min[0], planes[0].bounds.max[0]), (0., 8.));
        for (i, s) in pack.surfaces.iter().enumerate() {
            assert_eq!(s.look, 2);
            let reference = authored::surface_of(&rects.surfaces[i], 2);
            for (v, r) in s.vertices.iter().zip(reference.vertices) {
                assert!(v.water[0] > 0.);
                assert_eq!((v.uv, v.tangent, v.binormal), (r.uv, r.tangent, r.binormal));
            }
        }
        let mut restored = original.clone();
        apply(&mut restored, &authored::Doc::default(), &plain);
        assert_eq!(restored, original);
    }

    #[test]
    fn the_nearest_surface_is_picked_and_only_its_material_changes() {
        let mut pack = Pack {
            structure_checksum: 0xaf,
            looks: vec![crate::native_water_h2::plain_look()],
            surfaces: vec![],
            underwater: vec![],
            ripples: None,
        };
        let (mut doc, _) = authored::Doc::default()
            .add(None, [0., 0., 4., 4.], 1., "plain")
            .unwrap();
        let lower = authored::surface_of(&doc.surfaces[0], 0);
        let mut upper = lower.clone();
        for v in &mut upper.vertices {
            v.position[2] += 1.;
        }
        pack.surfaces = vec![lower.clone(), upper.clone()];
        doc.styles.insert("bsp:000000af:1".into(), "halo3".into());
        doc.styles.insert("placed:water-1".into(), "halo3".into());
        let (done, rows, extra) = apply(&mut pack, &doc, &crate::native_water_h2::plain_look);
        assert_eq!(done.added, 1);
        assert_eq!(pack.surfaces[0], lower);
        assert_eq!(pack.surfaces[1].look, 1);
        assert_eq!(pack.surfaces[2].look, 1);
        assert_eq!(pack.looks.len(), 2);
        assert!(!extra.is_empty());
        assert_eq!(pick(&rows, [2., 2., 5.], [0., 0., -1.])["id"], "bsp:000000af:1");
        assert!(pick(&rows, [9., 9., 5.], [0., 0., -1.]).is_null());
        assert_eq!(rows[1].style, "halo3");
        assert_eq!(rows[1].look, "plain");
    }
}
