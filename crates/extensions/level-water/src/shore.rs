//! The shore of Halo 3's water where no one painted one: a map measured from
//! the ground (`water_shore`), bound where the shader takes Bungie's
//! (docs/engine/native-render/water.md, "The shore").
//!
//! ```text
//!  surfaces with a shore ─> bodies ─> one map each ─┬─ red, green: waves   ┐ the shape map
//!  the level's faces ───────────────────────────────┤  blue: foam          ┘
//!                                                   └─ alpha: how clear      the watercolour map
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};

use level_packs::texture_pack::{Curve, Format, Texture};
use level_packs::water_authored::{Appended, Shore, ShoreKind};
use level_packs::water_pack::{Layout, Look, MapRef, Pack, Surface, map, param as q};
use native_render::world::{WATER_FLAT, World, WorldVertex};
use water_shore::Triangle;

pub use water_shore::Ground;

/// Of the light of the bed, what is left at the depth a water is clear to.
pub(crate) const HARDLY: f32 = 0.05;
/// Two flat waters this near in height are one body where they touch.
const LEVEL: f32 = 0.02;

/// A surface of the pack drawn as Halo 3's water, and how it meets its bank.
pub(crate) struct Wanted {
    /// Its place in the pack.
    pub surface: usize,
    pub shore: Shore,
    /// From trough to crest of its waves, world units.
    pub waves: f32,
}

/// The faces of `world` water lies on: all it draws that is not seen through.
pub fn ground_of(world: &World) -> Ground {
    faces_of(&world.vertices, &world.indices, world.draws.iter().map(|d| (d.first_index, d.index_count)))
}

/// The faces of the ranges `parts` (first index and count) of a world.
pub fn faces_of(vertices: &[WorldVertex], indices: &[u32], parts: impl IntoIterator<Item = (u32, u32)>) -> Ground {
    let mut ground = Ground::default();
    for (first, count) in parts {
        let range = first as usize..(first as usize).saturating_add(count as usize);
        for t in indices.get(range).unwrap_or_default().chunks_exact(3) {
            let [Some(a), Some(b), Some(c)] = [t[0], t[1], t[2]].map(|i| vertices.get(i as usize)) else { continue };
            let facing = std::array::from_fn(|k| a.normal[k] + b.normal[k] + c.normal[k]);
            ground.face([a.position, b.position, c.position], facing);
        }
    }
    ground
}

/// Gives the `wanted` surfaces their shores. Water with a measured one keeps
/// its look as it is where there is no `ground`, and where none is near.
pub(crate) fn lay(pack: &mut Pack, wanted: &[Wanted], ground: Option<&Ground>, extra: &mut Vec<Texture>, done: &mut Appended) {
    let mut looks = BTreeMap::new();
    for one in wanted {
        let clear = one.shore.clear;
        if one.shore.kind != ShoreKind::None && clear.is_none() {
            continue;
        }
        let none = one.shore.kind == ShoreKind::None;
        let from = pack.surfaces[one.surface].look;
        let to = match looks.get(&(from, none, clear.map(f32::to_bits))) {
            Some(&to) => to,
            None => {
                let mut look = pack.looks[usize::from(from)].clone();
                if none {
                    look.options.global_shape = 0;
                    look.options.foam &= 1;
                    look.options.bank_alpha = 0;
                }
                if let Some(clear) = clear {
                    look.params[q::WATER_MURKINESS] = -HARDLY.ln() / clear;
                }
                let Some(to) = push(pack, look, done) else { return };
                looks.insert((from, none, clear.map(f32::to_bits)), to);
                to
            }
        };
        pack.surfaces[one.surface].look = to;
    }
    let Some(ground) = ground.filter(|g| !g.is_empty()) else { return };
    let measured: Vec<&Wanted> = wanted.iter().filter(|w| w.shore.kind == ShoreKind::Measured).collect();
    let bodies: Vec<Body> = bodies(pack, &measured).into_iter().filter_map(|of| Body::of(pack, &measured, of, ground)).collect();
    let texel = water_shore::texel_for(bodies.iter().map(|b| (b.on[1][0] - b.on[0][0]) * (b.on[1][1] - b.on[0][1])));
    let mut used: HashSet<u64> = crate::surfaces::map_keys(pack);
    used.extend(extra.iter().map(|t| t.key));
    let mut key = u64::MAX;
    for body in bodies {
        while used.contains(&key) {
            key -= 1;
        }
        let made = water_shore::paint(ground, &body.water, body.on, texel, &body.shore);
        let mut look = pack.looks[usize::from(body.look)].clone();
        look.options.global_shape = 1;
        look.options.foam |= 2;
        look.options.bank_alpha = 2;
        // The map's red, green and blue are no colour of the water's.
        look.options.watercolor = 0;
        let bound = MapRef { key, layout: Layout::Flat, layers: 1, clamp: true };
        look.maps[map::SHAPE] = bound;
        look.maps[map::WATERCOLOR] = bound;
        let Some(to) = push(pack, look, done) else { return };
        used.insert(key);
        for &at in &body.surfaces {
            let surface = &mut pack.surfaces[at];
            surface.look = to;
            for v in &mut surface.vertices {
                [v.water[6], v.water[7]] = made.frame.uv([v.position[0], v.position[1]]);
            }
        }
        extra.push(Texture {
            key,
            width: made.frame.width as u32,
            height: made.frame.height as u32,
            format: Format::Rgba8,
            curve: Curve::Linear,
            levels: made.levels,
        });
    }
}

fn push(pack: &mut Pack, look: Look, done: &mut Appended) -> Option<u16> {
    let Ok(at) = u16::try_from(pack.looks.len()) else {
        done.skipped.push(format!("{}: too many water looks for a shore of its own", look.name));
        return None;
    };
    pack.looks.push(look);
    Some(at)
}

/// Surfaces that are one water: they share a map, so nothing shows where one
/// ends and the next begins.
struct Body {
    surfaces: Vec<usize>,
    look: u16,
    water: Vec<Triangle>,
    shore: water_shore::Shore,
    /// The box its map is over.
    on: [[f32; 2]; 2],
}

impl Body {
    /// None where no ground is near.
    fn of(pack: &Pack, wanted: &[&Wanted], of: Vec<usize>, ground: &Ground) -> Option<Self> {
        let first = wanted[*of.first()?];
        let surfaces: Vec<usize> = of.into_iter().map(|i| wanted[i].surface).collect();
        let water: Vec<Triangle> = surfaces.iter().flat_map(|&at| triangles(&pack.surfaces[at])).collect();
        let shore = water_shore::Shore { reach: first.shore.reach, foam: first.shore.foam, waves: first.waves };
        let on = water_shore::reaches(ground, &water, &shore)?;
        Some(Self { look: pack.surfaces[first.surface].look, surfaces, water, shore, on })
    }
}

fn triangles(s: &Surface) -> impl Iterator<Item = Triangle> + '_ {
    s.triangles.iter().filter_map(|t| {
        let [a, b, c] = t.map(|i| s.vertices.get(i as usize).map(|v| v.position));
        Some([a?, b?, c?])
    })
}

/// `wanted` by the body of water each is of, in order: flat ones at one height
/// that touch, and sloped ones that meet at a corner, with one look and one
/// shore.
fn bodies(pack: &Pack, wanted: &[&Wanted]) -> Vec<Vec<usize>> {
    let mut root: Vec<usize> = (0..wanted.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    let alike = |a: usize, b: usize| {
        let (a, b) = (wanted[a], wanted[b]);
        pack.surfaces[a.surface].look == pack.surfaces[b.surface].look && a.shore == b.shore && a.waves == b.waves
    };
    let boxes: Vec<_> = wanted.iter().map(|w| pack.surfaces[w.surface].bounds().unwrap_or_default()).collect();
    let mut corners: HashMap<[u32; 3], usize> = HashMap::new();
    for (i, (lo, hi)) in boxes.iter().enumerate() {
        let mut meets = Vec::new();
        if hi[2] - lo[2] <= WATER_FLAT {
            meets.extend((0..i).filter(|&j| {
                let (a, b) = boxes[j];
                b[2] - a[2] <= WATER_FLAT
                    && (a[2] - lo[2]).abs() <= LEVEL
                    && (0..2).all(|k| a[k] <= hi[k] + LEVEL && b[k] >= lo[k] - LEVEL)
            }));
        }
        for v in &pack.surfaces[wanted[i].surface].vertices {
            let other = *corners.entry(v.position.map(f32::to_bits)).or_insert(i);
            if other != i && meets.last() != Some(&other) {
                meets.push(other);
            }
        }
        for j in meets {
            if alike(i, j) {
                let (a, b) = (find(&mut root, i), find(&mut root, j));
                root[a.max(b)] = a.min(b);
            }
        }
    }
    let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..wanted.len() {
        let of = find(&mut root, i);
        out.entry(of).or_default().push(i);
    }
    out.into_values().collect()
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use crate::surfaces;
    use level_packs::water_authored::{self as authored, Doc};

    /// A beach that falls from x = 0, one down for every four along, under
    /// water at height 1 from x = 0 on.
    fn beach() -> Ground {
        let mut ground = Ground::default();
        let at = |x: f32, y: f32| [x, y, 2.0 - x * 0.25];
        ground.face([at(0.0, 0.0), at(16.0, 0.0), at(16.0, 8.0)], [0.0, 0.0, 1.0]);
        ground.face([at(0.0, 0.0), at(16.0, 8.0), at(0.0, 8.0)], [0.0, 0.0, 1.0]);
        ground
    }

    /// One lake in two parts, as a level's clusters cut it.
    fn lake(name: &str) -> Pack {
        let look = Look { name: name.into(), ..crate::h2::plain_look() };
        let (doc, _) = Doc::default().add(None, [0.0, 0.0, 8.0, 8.0], 1.0, "plain").unwrap();
        let (doc, _) = doc.add(None, [8.0, 0.0, 16.0, 8.0], 1.0, "plain").unwrap();
        Pack {
            structure_checksum: 0xaf,
            looks: vec![look],
            surfaces: doc.surfaces.iter().map(|s| authored::surface_of(s, 0)).collect(),
            ..Pack::default()
        }
    }

    fn laid(pack: &Pack, doc: &Doc) -> (Pack, Vec<Texture>) {
        let mut pack = pack.clone();
        let (done, _, extra) = surfaces::apply(&mut pack, doc, &crate::h2::plain_look, Some(&beach()));
        assert!(done.skipped.is_empty(), "{:?}", done.skipped);
        (pack, extra)
    }

    fn shored(kind: ShoreKind, clear: Option<f32>) -> Doc {
        let shore = Shore { kind, clear, ..Shore::default() };
        Doc { shores: (0..2).map(|i| (format!("bsp:000000af:{i}"), shore)).collect(), ..Doc::default() }
    }

    /// `doc`, with Halo 3's water picked for both parts of the lake.
    fn picked(doc: Doc) -> Doc {
        Doc { styles: (0..2).map(|i| (format!("bsp:000000af:{i}"), "halo3".to_owned())).collect(), ..doc }
    }

    #[test]
    fn both_parts_of_a_lake_share_one_map_bound_where_bungie_s_would_be() {
        let (pack, extra) = laid(&lake("lake"), &picked(Doc::default()));
        assert_eq!(pack.surfaces[0].look, pack.surfaces[1].look);
        let look = &pack.looks[usize::from(pack.surfaces[0].look)];
        assert_eq!((look.options.global_shape, look.options.foam, look.options.bank_alpha, look.options.watercolor), (1, 3, 2, 0));
        assert_eq!(look.maps[map::SHAPE], look.maps[map::WATERCOLOR]);
        let made: Vec<&Texture> = extra.iter().filter(|t| t.key == look.maps[map::SHAPE].key).collect();
        assert_eq!(made.len(), 1);
        // The way out from the beach at x = 4, read as the shader does.
        let read = |x: f32| {
            let t = made[0];
            let corner = pack.surfaces.iter().flat_map(|s| &s.vertices).find(|v| v.position[0] == 0.0).unwrap();
            let far = pack.surfaces.iter().flat_map(|s| &s.vertices).find(|v| v.position[0] == 16.0).unwrap();
            let u = corner.water[6] + (far.water[6] - corner.water[6]) * x / 16.0;
            let at = (u * t.width as f32) as usize + (t.height / 2 * t.width) as usize;
            [0, 1, 2, 3].map(|c| t.levels[0][at * 4 + c])
        };
        let (bank, near, open) = (read(4.05), read(4.6), read(12.0));
        assert!(bank[3] < 10, "clear at the bank: {bank:?}");
        assert!(near[2] > 80 && near[3] > bank[3], "foam along the beach: {near:?}");
        assert_eq!(open, [255, 255, 0, 255], "the open water is as it was");
        assert_eq!(Pack::parse(&pack.to_bytes().unwrap()).unwrap(), pack);
        assert_eq!(laid(&lake("lake"), &picked(Doc::default())).1, extra, "the same on every run");
    }

    #[test]
    fn water_with_no_style_and_halo_3_s_own_stay_as_they_were_made() {
        let of_ours = lake("lake");
        for doc in [Doc::default(), shored(ShoreKind::Measured, None)] {
            assert_eq!(laid(&of_ours, &doc), (of_ours.clone(), Vec::new()));
        }
        let mut painted = lake("halo3\\levels\\multi\\chill\\water");
        (painted.looks[0].options.global_shape, painted.looks[0].options.bank_alpha, painted.looks[0].options.foam) = (2, 2, 3);
        for doc in [Doc::default(), shored(ShoreKind::Measured, None), shored(ShoreKind::Made, None)] {
            assert_eq!(laid(&painted, &doc), (painted.clone(), Vec::new()));
        }
        let (bare, extra) = laid(&painted, &shored(ShoreKind::None, None));
        let options = &bare.looks[usize::from(bare.surfaces[1].look)].options;
        assert_eq!((options.global_shape, options.bank_alpha, options.foam, extra.len()), (0, 0, 1, 0));
    }

    #[test]
    fn as_made_none_and_clear_to_are_as_asked() {
        let made = |doc: Doc| {
            let (pack, extra) = laid(&lake("lake"), &picked(doc));
            (pack.looks[usize::from(pack.surfaces[0].look)].clone(), extra.len())
        };
        let (preset, maps) = made(shored(ShoreKind::Made, None));
        assert_eq!((preset.options.global_shape, preset.options.bank_alpha), (2, 2), "as Last Resort's");
        let (none, same) = made(shored(ShoreKind::None, None));
        assert_eq!((none.options.foam, none.options.bank_alpha, same), (preset.options.foam & 1, 0, maps));
        for kind in [ShoreKind::Measured, ShoreKind::Made, ShoreKind::None] {
            let (look, _) = made(shored(kind, Some(2.0)));
            assert!(((-look.params[q::WATER_MURKINESS] * 2.0).exp() - HARDLY).abs() < 1e-4, "{kind:?}");
        }
    }

    #[test]
    fn water_apart_or_with_another_shore_is_a_body_of_its_own() {
        let mut doc = picked(shored(ShoreKind::Measured, None));
        doc.shores.get_mut("bsp:000000af:1").unwrap().foam = 0.2;
        let (pack, extra) = laid(&lake("lake"), &doc);
        assert_ne!(pack.surfaces[0].look, pack.surfaces[1].look);
        let one = laid(&lake("lake"), &picked(Doc::default())).1.len();
        assert_eq!(extra.len(), one + 1);
    }

    #[test]
    fn the_faces_of_a_world_are_those_it_draws_whole() {
        let corner = |x: f32, y: f32| WorldVertex { position: [x, y, 0.0], normal: [0.0, 0.0, 1.0], ..WorldVertex::default() };
        let vertices = [corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0)];
        let indices = [0, 1, 2, 2, 1, 3, 0, 1, 9];
        assert_eq!(faces_of(&vertices, &indices, [(0, 3)]).len(), 1);
        assert_eq!(faces_of(&vertices, &indices, [(0, 6)]).len(), 2);
        assert!(faces_of(&vertices, &indices, [(6, 3), (9, 3)]).is_empty(), "a corner or a range it has not");
    }
}
