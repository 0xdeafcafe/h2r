use frame_scene::Owner;
use level_packs::water_pack::{Layout, map as slot, param};
use map::TagId;
use tags_material::{Origin, Register, StageTexture, TextureSource};

use super::look::*;
use super::pack::*;
use super::surface::*;

fn stage(source: TextureSource) -> Option<StageTexture> {
    Some(StageTexture { source, size: None, stage_size: None })
}

fn bitmap(id: u32, image: u32) -> TextureSource {
    TextureSource::Bitmap { bitmap: TagId(id), image, lod_offset: 0.0 }
}

fn register(index: u8, value: [f32; 4], written: u8) -> Register {
    Register { index, value, written, origin: Origin::Instance }
}

/// A pool's pass as the retail instances have it: the ripple at stage 0, a
/// reflection bitmap at stage 1, the tile at `c[20]`.
#[test]
fn a_pool_shader_reads_its_ripple_reflection_and_tile() {
    let textures = [stage(bitmap(7, 2)), stage(bitmap(9, 0)), None, None];
    let regs = [register(1, [9.0, 9.0, 0.0, 0.0], 3), register(TILE_REGISTER, [4.0, 5.0, 0.0, 0.0], 3)];
    let s = source_of(Kind::Pool, &textures, &regs, None).unwrap();
    assert_eq!(s.ripple, (TagId(7), 2));
    assert_eq!(s.reflection, Some((TagId(9), 0)));
    assert_eq!(s.tile, [4.0, 5.0]);
    assert_eq!(s.colour, None);
}

/// The ocean's stage 1 is the mirror target, not a bitmap: no reflection
/// bitmap, and no tile register leaves the tile 1.
#[test]
fn an_ocean_shader_has_no_reflection_bitmap() {
    let textures = [stage(bitmap(3, 0)), stage(TextureSource::Engine(19)), stage(TextureSource::Engine(20)), None];
    let s = source_of(Kind::Ocean, &textures, &[], Some([0.1, 0.2, 0.3])).unwrap();
    assert_eq!(s.reflection, None);
    assert_eq!(s.tile, [1.0, 1.0]);
    assert_eq!(s.colour, Some([0.1, 0.2, 0.3]));
}

/// A shader whose stage 0 is no bitmap is a named gap, not a panic.
#[test]
fn a_shader_with_no_ripple_bitmap_is_a_gap() {
    let none = source_of(Kind::Pool, &[None, None, None, None], &[], None).unwrap_err();
    assert!(none.contains("pool water") && none.contains("no texture"), "{none}");
    let engine = source_of(Kind::Ocean, &[stage(TextureSource::Engine(19)), None, None, None], &[], None).unwrap_err();
    assert!(engine.contains("not the ripple bitmap"), "{engine}");
}

/// A tile register must have x and y written, finite and above 0.
#[test]
fn a_tile_needs_both_components_finite_and_positive() {
    assert_eq!(tile_of(&[register(TILE_REGISTER, [2.0, 3.0, 0.0, 0.0], 0b11)]), Some([2.0, 3.0]));
    assert_eq!(tile_of(&[register(TILE_REGISTER, [2.0, 3.0, 0.0, 0.0], 0b01)]), None);
    assert_eq!(tile_of(&[register(TILE_REGISTER, [f32::NAN, 3.0, 0.0, 0.0], 0b11)]), None);
    assert_eq!(tile_of(&[register(TILE_REGISTER, [0.0, 3.0, 0.0, 0.0], 0b11)]), None);
    assert_eq!(tile_of(&[register(5, [2.0, 3.0, 0.0, 0.0], 0b11)]), None);
}

/// The look: the ripple as the slope array, the flat displacement, the tile
/// in the transforms, the flat colour; the cube only when given.
#[test]
fn the_look_maps_the_shader_to_the_neutral_values() {
    let s = Source { kind: Kind::Pool, ripple: (TagId(7), 2), reflection: None, tile: [4.0, 5.0], colour: Some([0.1, 0.2, 0.3]) };
    let look = look_of("pool", &s, None);
    let p = &look.params;
    assert_eq!(look.maps[slot::SLOPE].key, key(TagId(7), 2));
    assert_eq!(look.maps[slot::SLOPE].layout, Layout::Array);
    assert_eq!(look.maps[slot::DISPLACEMENT].key, FLAT_KEY);
    assert_eq!(look.maps[slot::ENVIRONMENT].layout, Layout::None);
    assert_eq!(look.options.reflection, 0);
    assert_eq!(look.options.watercolor, 0, "the flat colour");
    assert_eq!(&p[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 2], &[4.0, 5.0]);
    assert_eq!(&p[param::SLOPE_XFORM..param::SLOPE_XFORM + 2], &[4.0 * AUX_SCALE, 5.0 * AUX_SCALE]);
    assert_eq!(&p[param::WATER_COLOR_PURE..param::WATER_COLOR_PURE + 3], &[0.1, 0.2, 0.3]);
    assert_eq!(&p[param::DISPLACEMENT_RANGE..param::DISPLACEMENT_RANGE + 3], &[0.0; 3], "no displacement");
    let with_cube = look_of("pool", &s, Some(0xc0be));
    assert_eq!(with_cube.maps[slot::ENVIRONMENT].layout, Layout::Cube);
    assert_eq!(with_cube.maps[slot::ENVIRONMENT].key, 0xc0be);
    assert_eq!(with_cube.options.reflection, 1);
    let none = look_of("pool", &Source { colour: None, ..s }, None);
    assert_eq!(&none.params[param::WATER_COLOR_PURE..param::WATER_COLOR_PURE + 3], &POOL_COLOUR);
}

/// Keys differ by bitmap and image, and never meet the flat slice's.
#[test]
fn texture_keys_are_distinct() {
    assert_ne!(key(TagId(1), 0), key(TagId(1), 1));
    assert_ne!(key(TagId(1), 0), key(TagId(2), 0));
    assert_ne!(key(TagId(u32::MAX), 0xffff), FLAT_KEY);
}

fn flat_bounds() -> ([f32; 3], [f32; 3]) {
    ([-10.0, -20.0, -5.0], [30.0, 40.0, 15.0])
}

/// The ocean is a flat plane at the definition's height, upward, over the
/// bounds and the margin, whose frame is the shader's: `cross(t, -b)` is up.
#[test]
fn the_ocean_is_a_flat_plane_at_the_definitions_height() {
    let s = ocean_surface(3, 2.5, flat_bounds()).unwrap();
    assert_eq!(s.look, 3);
    assert_eq!(s.vertices.len(), (OCEAN_CELLS + 1) * (OCEAN_CELLS + 1));
    assert_eq!(s.triangles.len(), 2 * OCEAN_CELLS * OCEAN_CELLS);
    assert!(s.vertices.iter().all(|v| v.position[2] == 2.5));
    let (lo, hi) = s.bounds().unwrap();
    // The longer side is 60, half 30, plus the margin, about the centre (10, 10).
    assert_eq!([lo[0], hi[0]], [10.0 - 30.0 - OCEAN_MARGIN, 10.0 + 30.0 + OCEAN_MARGIN]);
    for v in &s.vertices {
        let side = [-v.binormal[0], -v.binormal[1], -v.binormal[2]];
        let n = cross3(v.tangent, side);
        assert!((n[2] - 1.0).abs() < 1e-5 && n[0].abs() < 1e-5 && n[1].abs() < 1e-5, "{n:?}");
        assert_eq!(v.water[1], DEPTH);
    }
    // Every triangle faces up (counter-clockwise from above).
    for t in &s.triangles {
        let p = t.map(|k| s.vertices[k as usize].position);
        let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
        assert!(area > 0.0);
    }
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[test]
fn an_ocean_that_does_not_read_is_a_gap() {
    assert!(ocean_surface(0, f32::NAN, flat_bounds()).unwrap_err().contains("ocean water"));
    assert!(ocean_surface(0, 0.0, ([f32::INFINITY; 3], [0.0; 3])).is_err());
}

fn quad() -> Vec<PartVertex> {
    let p = |x: f32, y: f32| PartVertex { position: [x, y, 1.0], uv: [x, y], normal: [0.0, 0.0, 1.0], tangent: [1.0, 0.0, 0.0] };
    vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0), p(9.0, 9.0)]
}

/// A pool keeps the triangles it is given, copies only the vertices they
/// name and keeps the uv.
#[test]
fn a_pool_surface_keeps_its_triangles_and_names_only_its_vertices() {
    let s = pool_surface(1, 4, &quad(), &[0, 1, 2, 0, 2, 3]).unwrap();
    assert_eq!((s.look, s.cluster, s.page), (1, 4, -1));
    assert_eq!(s.vertices.len(), 4, "the unused vertex is left out");
    assert_eq!(s.triangles, [[0, 1, 2], [0, 2, 3]]);
    assert_eq!(s.vertices[2].uv, [1.0, 1.0]);
    assert_eq!(s.vertices[2].water[6..8], [1.0, 1.0]);
}

#[test]
fn a_pool_that_does_not_read_is_a_gap() {
    assert!(pool_surface(0, 0, &quad(), &[]).unwrap_err().contains("whole triangles"));
    assert!(pool_surface(0, 0, &quad(), &[0, 1]).unwrap_err().contains("whole triangles"));
    assert!(pool_surface(0, 0, &quad(), &[0, 1, 9]).unwrap_err().contains("past"));
}

/// The frame is orthonormal for a tilted normal and a tangent not square to
/// it, and survives a degenerate pair.
#[test]
fn the_frame_is_square_and_the_shaders_cross_gives_the_normal() {
    let (n, t, b) = frame([0.0, 0.6, 0.8], [1.0, 0.0, 0.3]);
    let dot = |a: [f32; 3], c: [f32; 3]| a[0] * c[0] + a[1] * c[1] + a[2] * c[2];
    assert!(dot(n, t).abs() < 1e-5 && dot(n, b).abs() < 1e-5 && dot(t, b).abs() < 1e-5);
    let side = [-b[0], -b[1], -b[2]];
    let c = cross3(t, side);
    for i in 0..3 {
        assert!((c[i] - n[i]).abs() < 1e-5);
    }
    let (n, t, _) = frame([0.0; 3], [0.0; 3]);
    assert_eq!(n, [0.0, 0.0, 1.0]);
    assert!((dot(t, t) - 1.0).abs() < 1e-5 && dot(t, n).abs() < 1e-5);
}

#[test]
fn textures_are_checked_and_their_chains_cut_where_the_bytes_stop() {
    let base = vec![0u8; 4 * 4 * 4];
    let t = ripple_texture(5, 4, 4, base.clone(), vec![vec![0; 2 * 2 * 4], vec![0; 4], vec![0; 99]]).unwrap();
    assert_eq!(t.levels.len(), 3, "the third mip is not 1x1");
    assert!(ripple_texture(5, 4, 2, base.clone(), vec![]).unwrap_err().contains("not square"));
    assert!(ripple_texture(5, 4, 4, vec![0; 3], vec![]).unwrap_err().contains("bytes"));
    let faces = vec![0u8; 6 * 2 * 2 * 4];
    let cube = cube_texture(6, 2, 2, faces.clone(), vec![vec![0; 6 * 4]]).unwrap();
    assert_eq!((cube.width, cube.height, cube.levels.len()), (2, 12, 2));
    assert!(cube_texture(6, 2, 2, vec![0; 5], vec![]).is_err());
}

/// The assembly shares an equal look and a texture key, and holds the flat
/// slice from the start.
#[test]
fn an_assembly_shares_looks_and_textures() {
    let s = Source { kind: Kind::Pool, ripple: (TagId(7), 0), reflection: None, tile: [1.0, 1.0], colour: None };
    let mut a = Assembly::new(0xabc);
    assert!(a.textures.get(FLAT_KEY).is_some());
    assert!(a.is_empty());
    let (x, y) = (a.add_look(look_of("p", &s, None)), a.add_look(look_of("p", &s, None)));
    assert_eq!((x, y), (0, 0));
    assert_eq!(a.add_look(look_of("q", &s, None)), 1);
    let before = a.textures.textures.len();
    a.add_texture(flat_displacement());
    assert_eq!(a.textures.textures.len(), before);
    a.add_surface(ocean_surface(0, 0.0, flat_bounds()).unwrap());
    assert!(!a.is_empty());
    assert_eq!(a.water.structure_checksum, 0xabc);
}

/// A map with no water has no covers, so the sorted list's parts are the
/// retail ones, in order; the covered parts alone leave.
#[test]
fn covers_remove_only_the_covered_parts() {
    let parts = vec![(Owner::Cluster(0), 1), (Owner::Cluster(0), 2), (Owner::Instance(3), 1)];
    assert_eq!(Covers::uncovered(None, parts.clone()), parts, "no water");
    assert_eq!(Covers::uncovered(Some(&Covers::default()), parts.clone()), parts, "nothing covered");
    assert!(Covers::default().is_empty());
    let c = Covers { ocean: true, parts: [(Owner::Cluster(0), 2)].into_iter().collect() };
    assert!(!c.is_empty());
    assert_eq!(Covers::uncovered(Some(&c), parts), [(Owner::Cluster(0), 1), (Owner::Instance(3), 1)]);
}

/// The fallback: a pool that is a gap leaves its parts uncovered (retail
/// draws them), while the ocean that read is covered.
#[test]
fn a_surface_that_is_a_gap_stays_retail() {
    let mut covers = Covers::default();
    let parts = [(Owner::Cluster(1), 0u8), (Owner::Cluster(1), 1)];
    let results = [pool_surface(0, 1, &quad(), &[0, 1, 2]), pool_surface(0, 1, &quad(), &[0, 1])];
    for (part, result) in parts.iter().zip(&results) {
        if result.is_ok() {
            covers.parts.insert(*part);
        }
    }
    covers.ocean = ocean_surface(0, 0.0, flat_bounds()).is_ok();
    assert_eq!(Covers::uncovered(Some(&covers), parts.to_vec()), [(Owner::Cluster(1), 1)]);
    assert!(covers.ocean);
}
