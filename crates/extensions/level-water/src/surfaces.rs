//! The unchanged water mesh is the pick target. Presets change only the
//! material and the wave inputs used for drawing. The game has already
//! registered its simulation water before the authoring pass.
//!
//! A style in the document is drawn. Where it has none, a water is drawn as it
//! was made (`authored::ORIGINAL`), under every lighting.
use std::collections::{BTreeMap, HashSet};

use h3_water::Pictures;
use h3_water::looks::LAST_RESORT;
use level_packs::texture_pack::{Pack as Textures, Texture};
use level_packs::water_authored::{self as authored, Appended, ShoreKind};
use level_packs::water_pack::{Layout, Look, Pack, Surface};
use serde_json::{Value, json};
use water_shore::Ground;
use water_shore::sea::Sea;

use crate::sea::{self, Open};
use crate::shore::Wanted;
use crate::styles::KEYS;

type Point = [f32; 3];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuiltIn {
    pub id: String,
    pub look: String,
    /// What it is drawn as.
    pub style: String,
    pub centre: Point,
    bounds: (Point, Point),
    positions: Vec<Point>,
    indices: Vec<[u32; 3]>,
}

impl BuiltIn {
    fn new(id: String, look: String, surface: &Surface) -> Self {
        let (lo, hi) = surface.bounds().unwrap_or_default();
        let centre = std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5);
        Self {
            id,
            look,
            style: authored::ORIGINAL.into(),
            centre,
            bounds: (lo, hi),
            positions: surface.vertices.iter().map(|v| v.position).collect(),
            indices: surface.triangles.clone(),
        }
    }

    /// The open sea: `cover` is where it is, seen from above.
    fn of_sea(id: String, open: &Open, found: &Sea) -> Self {
        let (mut positions, mut indices) = (Vec::new(), Vec::new());
        for [lo, hi] in found.cover() {
            let n = positions.len() as u32;
            positions.extend([[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]].map(|[x, y]| [x, y, open.height]));
            indices.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
        }
        let corner = |of: fn(f32, f32) -> f32, from: f32| {
            positions.iter().fold([from, from, open.height], |to: Point, p| [of(to[0], p[0]), of(to[1], p[1]), open.height])
        };
        let bounds = (corner(f32::min, f32::INFINITY), corner(f32::max, f32::NEG_INFINITY));
        Self { id, look: open.look.clone(), style: authored::ORIGINAL.into(), centre: found.middle(), bounds, positions, indices }
    }

    /// Whether it is the open sea in another style than the level's: what the
    /// game draws of it then gives way.
    pub fn is_sea_replaced(&self) -> bool {
        self.style != authored::ORIGINAL && self.id.ends_with(":sea")
    }

    pub fn json(&self) -> Value {
        json!({"id":self.id,"look":self.look,"style":self.style,"centre":self.centre})
    }

    /// A short vertical segment through the contact. Lake mirror bounds
    /// include dry banks and omit sloped runs and cube-reflecting water.
    pub fn touches(&self, [x, y, z]: Point, above: f32, below: f32) -> bool {
        let (min, max) = self.bounds;
        let bounds = native_render::world::Aabb { min, max };
        let origin = [x, y, z + above];
        let down = [0., 0., -1.];
        let reach = above + below;
        self.style == "freshwater"
            && native_render::world_pick::ray_box(origin, down, &bounds, reach)
            && self.hit(origin, down).is_some_and(|d| d <= reach)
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

pub fn pick(rows: &[BuiltIn], eye: Point, dir: Point) -> Value {
    rows.iter()
        .filter_map(|row| Some((row.hit(eye, dir)?, &row.id)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(Value::Null, |(distance, id)| json!({"id":id,"distance":distance}))
}

/// Retain the level's bump and reflection images. The depth pass measures
/// the actual distance to the bed, including on a continuous lake/river part.
pub fn freshwater(source: &Look) -> Look {
    use level_packs::water_pack::param as q;
    let mut look = source.clone();
    look.options.refraction = 1;
    look.options.watercolor = 0;
    look.options.bank_alpha = 0;
    let p = &mut look.params;
    p[q::REFRACTION_TEXCOORD_SHIFT] = 0.045;
    p[q::REFRACTION_DEPTH_DOMINANT_RATIO] = 0.81;
    p[q::REFRACTION_EXTINCT_DISTANCE] = 1800.0;
    p[q::WATER_MURKINESS] = 1.15;
    p[q::WATER_COLOR_PURE..q::WATER_COLOR_PURE + 3].copy_from_slice(&[0.035, 0.21, 0.25]);
    p[q::WATERCOLOR_COEFFICIENT] = 1.0;
    p[q::REFLECTION_COEFFICIENT] = 0.58;
    p[q::FRESNEL_COEFFICIENT] = 0.034;
    p[q::SLOPE_RANGE..q::SLOPE_RANGE + 2].fill(0.37);
    p[q::WAVE_HEIGHT_AUX] = 0.49;
    p[q::LAYER..q::LAYER + q::LAYERS * q::LAYER_FLOATS].fill(0.0);
    // Cross the main current with a finer layer of the same ripple image.
    p[q::LAYER..q::LAYER + q::LAYER_FLOATS]
        .copy_from_slice(&[2.17, 3.13, 0.31, 0.14, -0.024, 0.017, 0.46]);
    p[q::SLOPE_SCROLL..q::SLOPE_SCROLL + 2].copy_from_slice(&[-0.031, -0.006]);
    look
}

/// Bind each requested material just once. Keep original look indices stable,
/// including when a package references a look on another surface.
///
/// `ground` is what the level has under its water: Halo 3's gets its shore from
/// it ([`crate::shore`]), and with none stays as it was made. Its maps are made
/// in code: [`apply_from`] takes the player's own.
pub fn apply(
    pack: &mut Pack,
    doc: &authored::Doc,
    plain: &dyn Fn() -> Look,
    ground: Option<&Ground>,
) -> (Appended, Vec<BuiltIn>, Vec<Texture>) {
    apply_from(pack, doc, plain, ground, None, &mut Pictures::none())
}

/// [`apply`], with the level's open sea where it has one, and Halo 3's maps
/// from `pictures`, which then says what of them was made in code. The sea is
/// the last of the level's own waters, and in no style it is only listed: the
/// game draws it.
pub fn apply_from(
    pack: &mut Pack,
    doc: &authored::Doc,
    plain: &dyn Fn() -> Look,
    ground: Option<&Ground>,
    open: Option<&Open>,
    pictures: &mut Pictures,
) -> (Appended, Vec<BuiltIn>, Vec<Texture>) {
    lay(pack, doc, plain, ground, open, pictures, crate::styles::make_from)
}

pub fn apply_with(
    pack: &mut Pack,
    doc: &authored::Doc,
    plain: &dyn Fn() -> Look,
    ground: Option<&Ground>,
    mut make: impl FnMut(&str, u64) -> Option<(Look, Vec<Texture>, [f32; 9])>,
) -> (Appended, Vec<BuiltIn>, Vec<Texture>) {
    lay(pack, doc, plain, ground, None, &mut Pictures::none(), |style, first, _| make(style, first))
}

fn lay(
    pack: &mut Pack,
    doc: &authored::Doc,
    plain: &dyn Fn() -> Look,
    ground: Option<&Ground>,
    open: Option<&Open>,
    pictures: &mut Pictures,
    mut make: impl FnMut(&str, u64, &mut Pictures) -> Option<(Look, Vec<Texture>, [f32; 9])>,
) -> (Appended, Vec<BuiltIn>, Vec<Texture>) {
    let mut done = Appended::default();
    let mut built = Vec::new();
    let mut extra = Vec::new();
    let mut known = BTreeMap::new();
    let mut used = map_keys(pack);
    let mut first = u64::MAX - KEYS + 1;
    let mut preset = |id: &str, style: &str, looks: &mut Vec<Look>, skipped: &mut Vec<String>| {
        if style == authored::ORIGINAL {
            return None;
        }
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
        let Some((look, textures, wave)) = make(style, first, pictures) else {
            skipped.push(format!("{id}: unknown water style {style:?}"));
            return None;
        };
        used.extend(textures.iter().map(|t| t.key));
        extra.extend(textures);
        looks.push(look);
        known.insert(style.to_owned(), (index, wave));
        Some((index, wave))
    };
    let mut fresh = BTreeMap::new();
    let mut wanted = Vec::new();
    // Halo 3's water where somebody chose it: its place in the pack.
    let mut chosen = Vec::new();
    let shore_of = |id: &str| doc.shores.get(id).copied().unwrap_or_default();
    for (i, s) in pack.surfaces.iter_mut().enumerate() {
        let id = format!("bsp:{:08x}:{i}", pack.structure_checksum);
        let Some(original) = pack.looks.get(usize::from(s.look)) else {
            continue;
        };
        let mut row = BuiltIn::new(id, original.name.clone(), s);
        let style = doc.styles.get(&row.id).map_or(authored::ORIGINAL, String::as_str);
        if style == "freshwater" {
            if let Some(&index) = fresh.get(&s.look) {
                s.look = index;
            } else if let Ok(index) = u16::try_from(pack.looks.len()) {
                pack.looks.push(freshwater(original));
                fresh.insert(s.look, index);
                s.look = index;
            } else {
                done.skipped.push(format!("{}: too many water looks", row.id));
                built.push(row);
                continue;
            }
            row.style = "freshwater".into();
        } else if let Some((look, wave)) = preset(&row.id, style, &mut pack.looks, &mut done.skipped) {
            paint(s, look, wave);
            row.style = style.to_owned();
        }
        if row.style == "halo3" {
            // A Halo 3 level's own water has the level's volumes.
            if !made_by_halo3(&row.look) {
                chosen.push(i);
            }
            wanted.push(Wanted { surface: i, shore: shore_of(&row.id), waves: LAST_RESORT.height() });
        } else if row.style == authored::ORIGINAL && made_by_halo3(&row.look) {
            // Its own map is Bungie's, and nothing measured is as good.
            let mut shore = shore_of(&row.id);
            if shore.kind == ShoreKind::Measured {
                shore.kind = ShoreKind::Made;
            }
            wanted.push(Wanted { surface: i, shore, waves: LAST_RESORT.height() });
        }
        built.push(row);
    }
    let mut seas = None;
    if let Some(open) = open {
        let id = authored::sea_id(pack.structure_checksum);
        let found = sea::find(open, ground);
        let mut row = BuiltIn::of_sea(id, open, &found);
        let style = doc.styles.get(&row.id).map_or(authored::ORIGINAL, String::as_str);
        // Clear water is made of the level's own maps, and the game's sea has
        // none for it: it is made of Halo 2's as a style.
        let from = if style == "freshwater" { "halo2" } else { style };
        let made = preset(&row.id, from, &mut pack.looks, &mut done.skipped);
        let look = made.and_then(|(look, wave)| Some((pack.looks.get(usize::from(look))?.clone(), wave)));
        let look = look.map(|(look, wave)| (if style == "freshwater" { freshwater(&look) } else { look }, wave));
        let laid = look.and_then(|(look, wave)| sea::lay(pack, open, &found, (look, wave), shore_of(&row.id), &mut done));
        if let Some(surface) = laid {
            row.style = style.to_owned();
            if style == "halo3" {
                wanted.push(Wanted { surface, shore: shore_of(&row.id), waves: LAST_RESORT.height() });
                seas = Some(found);
            }
        }
        built.push(row);
    }
    // Append in document order, including when the original look is absent
    // but an explicit portable preset can draw this particular surface.
    for s in &doc.surfaces {
        let id = format!("placed:{}", s.id);
        let style = doc.styles.get(&id).map_or(authored::ORIGINAL, String::as_str);
        if let Some((look, wave)) = preset(&id, style, &mut pack.looks, &mut done.skipped) {
            let mut surface = authored::surface_of(s, look);
            paint(&mut surface, look, wave);
            if style == "halo3" {
                chosen.push(pack.surfaces.len());
                wanted.push(Wanted { surface: pack.surfaces.len(), shore: shore_of(&id), waves: LAST_RESORT.height() });
            }
            pack.surfaces.push(surface);
            done.added += 1;
        } else {
            let one = authored::Doc {
                surfaces: vec![s.clone()],
                ..Default::default()
            };
            chosen.push(pack.surfaces.len());
            let result = authored::append(pack, &one, plain);
            done.added += result.added;
            done.skipped.extend(result.skipped);
        }
    }
    let (shores, sheets) = crate::sheets::lay(pack, doc, &mut done, &mut extra, pictures);
    wanted.extend(shores);
    crate::shore::lay(pack, &wanted, ground, &mut extra, &mut done);
    crate::volumes::lay(pack, &chosen, seas.as_ref(), sheets.into_iter().map(|(at, of)| (at, &doc.sheets[of])), ground);
    ripples(pack, &mut extra, pictures);
    (done, built, extra)
}

/// Gives a pack with Halo 3's water in it Halo 3's ripples, where it has none.
fn ripples(pack: &mut Pack, extra: &mut Vec<Texture>, pictures: &mut Pictures) {
    if pack.ripples.is_some() || of_halo3(pack).surfaces.is_empty() {
        return;
    }
    let mut used = map_keys(pack);
    used.extend(extra.iter().map(|t| t.key));
    let mut key = u64::MAX;
    while used.contains(&key) {
        key -= 1;
    }
    extra.push(h3_water::ripple::shapes(key, pictures));
    pack.ripples = Some(h3_water::ripple::packed(key));
}

/// The surfaces of `pack` drawn as Halo 3's water, with every look. No other
/// game's has an array of waves.
pub fn of_halo3(pack: &Pack) -> Pack {
    let surfaces: Vec<Surface> = pack.surfaces.iter().filter(|s| has_waves(pack, s)).cloned().collect();
    Pack { structure_checksum: pack.structure_checksum, looks: pack.looks.clone(), surfaces, ..Pack::default() }
}

/// Whether `surface` of `pack` is drawn as Halo 3's water.
pub fn has_waves(pack: &Pack, surface: &Surface) -> bool {
    pack.looks.get(usize::from(surface.look)).is_some_and(Look::has_waves)
}

/// `doc` with Halo 3's water alone, which is all of it a simulation has a use
/// for: no other game's water has anything float.
pub fn waves_of(doc: &authored::Doc) -> authored::Doc {
    let is_halo3 = |style: &String| style == "halo3";
    let mut out = doc.clone();
    // One with no style wears a look of the level's own, which may be Halo 3's.
    out.surfaces.retain(|s| doc.styles.get(&format!("placed:{}", s.id)).is_none_or(is_halo3));
    out.styles.retain(|_, style| is_halo3(style));
    out.sheets.retain(|s| s.look.style.as_ref().is_none_or(is_halo3));
    out
}

/// Whether the look `name` is one a Halo 3 level came with.
pub(crate) fn made_by_halo3(name: &str) -> bool {
    const FROM: &str = "halo3\\";
    name.get(..FROM.len()).is_some_and(|start| start.eq_ignore_ascii_case(FROM))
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

pub fn map_keys(pack: &Pack) -> HashSet<u64> {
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
pub fn water_maps(pack: &Pack, base: Option<&Textures>, mut extra: Vec<Texture>) -> Option<Textures> {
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

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use crate::styles;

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
        let plain = crate::h2::plain_look;
        let (done, _, extra) = apply(&mut pack, &doc, &plain, None);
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
        apply(&mut restored, &authored::Doc::default(), &plain, None);
        assert_eq!(restored, original);
    }

    #[test]
    fn freshwater_keeps_the_level_maps_and_enables_bed_depth() {
        use native_render::water::{Mode, look_block};
        let (source, _, _) = styles::make("halo2", KEYS).unwrap();
        let lake = freshwater(&source);
        assert_eq!(lake.maps, source.maps);
        assert_eq!(source.options.refraction, 2);
        assert_eq!(lake.options.refraction, 1);
        assert!(lake.params[level_packs::water_pack::param::WATER_MURKINESS] > 0.);
        // The reflection flag travels with the look, independently of
        // what else the BSP has placed and which mirrors the view draws.
        let river = |look: &Look, mode| look_block(look, 0., 1., mode, [0.; 3], [0.; 2])[24 * 4 + 2];
        for mode in [Mode::Retail, Mode::Planar, Mode::Full] {
            assert_eq!(river(&lake, mode), 1.);
            assert_eq!(river(&source, mode), 0.);
        }
        for preset in ["halo1", "halo3"] {
            let (other, _, _) = styles::make(preset, KEYS).unwrap();
            assert_eq!(river(&other, Mode::Full), 0.);
            assert_eq!(river(&freshwater(&other), Mode::Full), 0.);
        }
    }

    /// Halo 3's water is a choice of the map: with no style a level's own is as
    /// it was made, whichever game made it, and a pick of `halo3` is drawn and
    /// kept.
    #[test]
    fn a_levels_own_water_is_as_it_was_made_until_the_map_has_a_style_for_it() {
        let named = |name: &str| Look { name: name.into(), ..crate::h2::plain_look() };
        let (rect, _) = authored::Doc::default().add(None, [0., 0., 4., 4.], 1., "plain").unwrap();
        let original = Pack {
            structure_checksum: 0xaf,
            looks: vec![named("scenarios\\shaders\\lake"), named("halo1\\levels\\swat"), named("HALO3\\levels\\sea")],
            surfaces: [0, 1, 2, 0, 0].map(|look| authored::surface_of(&rect.surfaces[0], look)).to_vec(),
            underwater: vec![],
            ripples: None,
        };
        let laid = |doc: &authored::Doc| {
            let mut pack = original.clone();
            let (done, rows, _) = apply(&mut pack, doc, &crate::h2::plain_look, None);
            assert!(done.skipped.is_empty(), "{:?}", done.skipped);
            (pack, rows.into_iter().map(|r| r.style).collect::<Vec<_>>())
        };
        let (untouched, styles) = laid(&authored::Doc::default());
        assert_eq!(styles, ["original"; 5]);
        assert_eq!(untouched, original);

        let mut doc = authored::Doc::default();
        for (i, style) in [(0, "halo3"), (3, "original"), (4, "halo2")] {
            doc.styles.insert(format!("bsp:000000af:{i}"), style.into());
        }
        let doc = authored::Doc::parse(&doc.to_yaml().unwrap()).unwrap();
        let (picked, styles) = laid(&doc);
        assert_eq!(styles, ["halo3", "original", "original", "original", "halo2"]);
        assert_ne!(picked.surfaces[0], original.surfaces[0]);
        assert_eq!(picked.surfaces[1..4], original.surfaces[1..4]);
    }

    #[test]
    fn the_nearest_surface_is_picked_and_only_its_material_changes() {
        let mut pack = Pack {
            structure_checksum: 0xaf,
            looks: vec![crate::h2::plain_look()],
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
        let (done, rows, extra) = apply(&mut pack, &doc, &crate::h2::plain_look, None);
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
