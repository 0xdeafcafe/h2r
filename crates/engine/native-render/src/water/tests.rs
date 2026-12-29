use level_packs::water_pack::{Look, MAPS, MapRef, Options, Pack, Surface, Vertex, param};

use super::reference::*;
use super::*;

fn vertex(p: [f32; 3]) -> Vertex {
    Vertex { position: p, uv: [p[0], p[1]], water: [3.0, 0.5, 0.0, 0.0, 0.0, 0.0, p[0], p[1], 0.0], ..Default::default() }
}

/// Two triangles sharing the edge 1-2, wound against each other.
fn quad(z: [f32; 4]) -> Surface {
    Surface {
        vertices: vec![vertex([0.0, 0.0, z[0]]), vertex([1.0, 0.0, z[1]]), vertex([0.0, 1.0, z[2]]), vertex([1.0, 1.0, z[3]])],
        triangles: vec![[0, 1, 2], [3, 2, 1]],
        ..Default::default()
    }
}

/// A triangle splits into level² triangles over (level + 1)(level + 2) / 2
/// points; level 1 is the triangle itself.
#[test]
fn tessellation_splits_each_triangle_into_level_squared() {
    let s = quad([0.0; 4]);
    let (v, i) = tessellate(&s, 1);
    assert_eq!((v.len(), i.len()), (6, 6));
    assert_eq!(v[0].position, s.vertices[0].position);
    for n in [2u32, 5, 15] {
        let (v, i) = tessellate(&s, n);
        assert_eq!(i.len(), 2 * 3 * (n * n) as usize, "level {n}");
        assert_eq!(v.len(), 2 * ((n + 1) * (n + 2) / 2) as usize);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
    }
}

/// The two triangles that share an edge make its points bit for bit
/// alike, whatever their winding: the displaced surface has no cracks.
#[test]
fn a_shared_edge_tessellates_alike_from_both_sides() {
    let s = quad([0.1, 0.37, 0.91, 0.5]);
    let (v, _) = tessellate(&s, 7);
    let on_edge = |p: &GpuVertex| (p.position[0] + p.position[1] - 1.0).abs() < 1e-5;
    let half = v.len() / 2;
    let mut a: Vec<[u32; 3]> = v[..half].iter().filter(|p| on_edge(p)).map(|p| p.position.map(f32::to_bits)).collect();
    let mut b: Vec<[u32; 3]> = v[half..].iter().filter(|p| on_edge(p)).map(|p| p.position.map(f32::to_bits)).collect();
    a.sort_unstable();
    b.sort_unstable();
    assert_eq!(a.len(), 8);
    assert_eq!(a, b);
    // The water values ride along: the shape coordinates are the position's.
    assert!(v.iter().all(|p| (p.water[2] - p.position[0]).abs() < 1e-6 && p.water[0] == 3.0));
}

/// The level keeps a level's tessellated water under the budget, 1 to 15.
#[test]
fn the_level_keeps_the_water_under_its_budget() {
    assert_eq!(level_for(0), 1);
    assert_eq!(level_for(1), MAX_LEVEL);
    let l = level_for(4000);
    assert!(4000 * (l * l) as usize <= TRIANGLE_BUDGET && 4000 * ((l + 1) * (l + 1)) as usize > TRIANGLE_BUDGET);
    assert_eq!(level_for(10_000_000), 1);
}

/// A `cells` x `cells` grid of unit squares in the plane z = 0, each two
/// triangles wound counter-clockwise seen from above, sharing every inner
/// edge (so the water vertices are shared, as the converter's are).
fn grid(cells: u32) -> Surface {
    let side = cells + 1;
    let vertices = (0..side * side).map(|k| vertex([(k % side) as f32, (k / side) as f32, 0.0])).collect();
    let mut triangles = Vec::new();
    for y in 0..cells {
        for x in 0..cells {
            let a = y * side + x;
            triangles.push([a, a + 1, a + side]);
            triangles.push([a + 1, a + side + 1, a + side]);
        }
    }
    Surface { vertices, triangles, ..Default::default() }
}

/// The edge of each triangle of a tessellation, keyed by the bits of the
/// positions it joins, with how many triangles use it; and the signed
/// area over x and y.
fn edge_use(v: &[GpuVertex], i: &[u32]) -> (std::collections::HashMap<([u32; 3], [u32; 3]), u32>, f64) {
    let mut uses = std::collections::HashMap::new();
    let mut area = 0.0f64;
    for t in i.chunks(3) {
        let p: Vec<[f32; 3]> = t.iter().map(|&k| v[k as usize].position).collect();
        for e in 0..3 {
            let (a, b) = (p[e].map(f32::to_bits), p[(e + 1) % 3].map(f32::to_bits));
            *uses.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1;
        }
        let (a, b, c) = (p[0], p[1], p[2]);
        let cross = f64::from(b[0] - a[0]) * f64::from(c[1] - a[1]) - f64::from(c[0] - a[0]) * f64::from(b[1] - a[1]);
        assert!(cross > 0.0, "a triangle is wound against its source: {p:?}");
        area += 0.5 * cross;
    }
    (uses, area)
}

/// Per-edge tessellation by distance never cracks: whatever the eye, every
/// edge of the result not on the grid's rim is shared by exactly two
/// triangles (a crack or a T-junction would leave an edge used once), the
/// triangles keep their winding and they tile the grid (area 16).
#[test]
fn per_edge_tessellation_by_distance_has_no_cracks() {
    let s = grid(4);
    let on_rim = |p: [u32; 3]| {
        let (x, y) = (f32::from_bits(p[0]), f32::from_bits(p[1]));
        (x == 0.0 || x == 4.0 || y == 0.0 || y == 4.0, x, y)
    };
    for eye in [[0.2, 0.3, 0.5], [2.0, 2.0, 1.0], [3.9, 0.1, 5.0], [1.0, 3.0, 30.0], [100.0, 0.0, 0.0]] {
        let (v, i) = edges::tessellate_for(&s, eye, 1.0);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
        let (uses, area) = edge_use(&v, &i);
        assert!((area - 16.0).abs() < 1e-3, "eye {eye:?}: the triangles cover {area}");
        for ((a, b), n) in &uses {
            let (ra, rb) = (on_rim(*a), on_rim(*b));
            let rim_edge = (ra.1 == rb.1 && (ra.1 == 0.0 || ra.1 == 4.0)) || (ra.2 == rb.2 && (ra.2 == 0.0 || ra.2 == 4.0));
            assert_eq!(*n, if rim_edge { 1 } else { 2 }, "eye {eye:?}: edge {a:?} {b:?}");
        }
    }
    // The eye near one corner does split unevenly: near edges more than far.
    let near = edges::edge_factor([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.2, 0.3, 0.5], 1.0);
    let far = edges::edge_factor([3.0, 3.0, 0.0], [4.0, 3.0, 0.0], [0.2, 0.3, 0.5], 1.0);
    assert!(near > far && near > 3, "{near} {far}");
}

/// The two triangles that share an edge with different other edges'
/// factors still make the shared edge's points alike, bit for bit.
#[test]
fn a_shared_edge_has_the_same_points_whatever_the_other_edges_factors() {
    let s = quad([0.1, 0.37, 0.91, 0.5]);
    let eye = [-0.1, -0.1, 0.3];
    let f0 = edges::triangle_factors(&s, [0, 1, 2], eye, 1.0);
    let f1 = edges::triangle_factors(&s, [3, 2, 1], eye, 1.0);
    // Edge 1-2 is corner 1 to 2 of the first and 1 to 2 of the second.
    assert_eq!(f0[1], f1[1]);
    assert_ne!(f0, f1, "the triangles' other edges differ");
    let (v, i) = edges::tessellate_for(&s, eye, 1.0);
    assert_eq!(i.len() / 3, edges::triangles_in(f0) + edges::triangles_in(f1));
    let on_edge = |p: &GpuVertex| (p.position[0] + p.position[1] - 1.0).abs() < 1e-5;
    let (first, second) = v.split_at(vertex_count(f0));
    let mut a: Vec<[u32; 3]> = first.iter().filter(|p| on_edge(p)).map(|p| p.position.map(f32::to_bits)).collect();
    let mut b: Vec<[u32; 3]> = second.iter().filter(|p| on_edge(p)).map(|p| p.position.map(f32::to_bits)).collect();
    a.sort_unstable();
    b.sort_unstable();
    assert_eq!(a.len() as u32, f0[1] + 1);
    assert_eq!(a, b);
}

/// The vertices a triangle of factors `f` makes (`edges::triangle`'s).
fn vertex_count(f: [u32; 3]) -> usize {
    let n = f.into_iter().max().unwrap() as usize;
    let ring: usize = f.iter().map(|&x| x as usize).sum();
    match n {
        1 => 3,
        2 => ring + 1,
        _ => ring + (n - 2) * (n - 1) / 2,
    }
}

/// The counted triangles are the made ones, and past [`edges::REACH`] an
/// edge is not split.
#[test]
fn the_counted_triangles_are_the_made_ones() {
    let s = grid(3);
    for eye in [[1.5, 1.5, 0.4], [0.0, 0.0, 3.0], [500.0, 0.0, 0.0]] {
        for detail in [1.0, 0.25] {
            let (_, i) = edges::tessellate_for(&s, eye, detail);
            assert_eq!(i.len() / 3, edges::surface_triangles(&s, eye, detail), "eye {eye:?} detail {detail}");
        }
    }
    assert_eq!(edges::edge_factor([0.0; 3], [10.0, 0.0, 0.0], [0.0, 0.0, 50.0], 1.0), 1);
    for f in [[1, 1, 1], [2, 1, 1], [2, 2, 2], [3, 3, 3], [4, 4, 4], [15, 1, 7], [15, 15, 15], [5, 2, 9]] {
        let src: Vec<GpuVertex> = grid(1).vertices.iter().map(GpuVertex::of).collect();
        let (mut vs, mut is) = (Vec::new(), Vec::new());
        edges::triangle(&src, [0, 1, 2], f, &mut vs, &mut is);
        assert_eq!(is.len() / 3, edges::triangles_in(f), "factors {f:?}");
        assert_eq!(vs.len(), vertex_count(f), "factors {f:?}");
        assert!(is.iter().all(|&k| (k as usize) < vs.len()));
        // The triangle is tiled: its area is the source's, 0.5.
        let (_, area) = edge_use(&vs, &is);
        assert!((area - 0.5).abs() < 1e-4, "factors {f:?}: area {area}");
    }
}

/// The tessellated water of a level stays under its budget: the detail
/// halves until the triangles fit, an eye far from the water costs
/// nothing, and the level's own budget is [`TRIANGLE_BUDGET`].
#[test]
fn per_edge_tessellation_keeps_the_triangle_budget() {
    assert_eq!(TRIANGLE_BUDGET, 600_000);
    let s = [grid(20)];
    let eye = [10.0, 10.0, 0.5];
    let base = s[0].triangles.len();
    let wanted = edges::surface_triangles(&s[0], eye, 1.0);
    let budget = 1200;
    assert!(base <= budget && wanted > budget, "fixture: {base} {wanted}");
    let plain = |_: &Surface| 1.0;
    let detail = edges::detail_under(&s, &plain, eye, budget);
    assert!(detail < 1.0);
    let made = edges::surface_triangles(&s[0], eye, detail);
    assert!(made <= budget, "{made} over {budget}");
    let (_, i) = edges::tessellate_for(&s[0], eye, detail);
    assert_eq!(i.len() / 3, made);
    // Under the budget the detail is not cut; far away it is not either.
    assert_eq!(edges::detail_under(&s, &plain, eye, 10_000_000), 1.0);
    assert_eq!(edges::detail_for(&s, &plain, [1000.0, 0.0, 0.0]), 1.0);
    assert_eq!(edges::detail_for(&[], &plain, eye), 1.0);
    // Triangles over the budget even untessellated: the search ends.
    assert!(edges::detail_under(&s, &plain, eye, 10) < 1e-6);
}

/// Water with an array of waves is cut finer near the eye than flat water,
/// and what it takes is counted in the budget.
#[test]
fn water_with_waves_is_cut_finer_within_the_same_budget() {
    let mut waved = look();
    waved.maps[level_packs::water_pack::map::DISPLACEMENT].layout = level_packs::water_pack::Layout::Array;
    let flat = look();
    assert_eq!((edges::gain(&waved), edges::gain(&flat)), (6.4, 1.0));
    let s = [grid(8)];
    let eye = [4.0, 4.0, 3.0];
    let [fine, coarse] = [&waved, &flat].map(|l| edges::surface_triangles(&s[0], eye, edges::gain(l)));
    assert!(fine > 4 * coarse, "{fine} and {coarse}");
    let budget = fine / 2;
    let gain = |_: &Surface| edges::gain(&waved);
    let detail = edges::detail_under(&s, &gain, eye, budget);
    assert!(edges::surface_triangles(&s[0], eye, detail * edges::gain(&waved)) <= budget);
}

fn look() -> Look {
    let mut params = [0.0; param::COUNT];
    params[param::SLOPE_XFORM..param::SLOPE_XFORM + 4].copy_from_slice(&[2.0, 2.0, 0.0, 0.0]);
    params[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2].copy_from_slice(&[-1.0 / 30.0, 1.0 / 20.0]);
    params[param::TIME_WARP_PERIOD] = 0.8;
    params[param::TIME_WARP_AUX_PERIOD] = 1.2;
    params[param::FRESNEL_COEFFICIENT] = 0.1;
    Look { name: "w".into(), options: Options { global_shape: 1, foam: 3, reflection: 1, refraction: 1, bank_alpha: 1, watercolor: 1, no_dynamic_lights: false, cube_reflection: false }, params, maps: [MapRef::default(); MAPS] }
}

#[test]
fn paired_slopes_limit_xy_independently_and_only_reconstruct_the_base_z() {
    assert_eq!(paired_slope([0.0; 2], [0.5, 0.0]), [0.5, 0.0]);
    assert_eq!(paired_slope([0.6, 0.0], [-0.6, 0.0]), [0.0; 2]);
    let v = paired_slope([0.6, 0.0], [1.0, 1.0]);
    let q = std::f32::consts::FRAC_1_SQRT_2;
    assert!((v[0] - (0.6 + q) / 0.8).abs() < 1e-6 && (v[1] - q / 0.8).abs() < 1e-6);
    let v = paired_slope([1.0, 1.0], [0.0; 2]);
    assert!((v[0] - q / 0.01).abs() < 1e-5 && v[0] == v[1]);
}

#[test]
fn paired_normal_maps_scroll_independently_without_changing_array_looks() {
    use level_packs::water_pack::{Layout, map};

    let mut l = look();
    l.params[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 4].copy_from_slice(&[0.09, 0.09, 0.0, 0.0]);
    l.params[param::NORMAL_SCROLL..param::NORMAL_SCROLL + 2].copy_from_slice(&[1.0 / 30.0, 1.0 / 30.0]);
    l.params[param::SLOPE_XFORM..param::SLOPE_XFORM + 4].copy_from_slice(&[0.07, 0.07, 0.0, 1.0]);
    l.params[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2].copy_from_slice(&[1.0 / 30.0, -1.0 / 40.0]);
    for layout in [Layout::Array, Layout::Flat] {
        for slot in [map::DISPLACEMENT, map::SLOPE] {
            l.maps[slot].layout = layout;
        }
        let block = look_block(&l, 15.0, 1.0, Mode::Retail, [0.0; 3], [0.0; 2]);
        let paired = layout == Layout::Flat;
        assert_eq!(block[2], f32::from(paired));
        let base = if paired { 0.5 } else { 0.0 };
        assert_eq!(&block[4..8], &[0.09, 0.09, base, base]);
        assert_eq!(&block[8..12], &[0.07, 0.07, 0.5, 0.625]);
    }
}

/// An array look's main wave scrolls by its own displacement scroll.
#[test]
fn an_array_look_s_displacement_offset_scrolls() {
    let mut l = look();
    l.params[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 4].copy_from_slice(&[1.0, 3.0, 0.0, 0.25]);
    l.params[param::DISPLACEMENT_SCROLL..param::DISPLACEMENT_SCROLL + 2].copy_from_slice(&[1.0 / 30.0, -1.0 / 40.0]);
    let block = look_block(&l, 15.0, 1.0, Mode::Retail, [0.0; 3], [0.0; 2]);
    assert_eq!(&block[4..8], &[1.0, 3.0, 0.5, 0.875]);
}

/// The block steps the animation: the slices' positions are the time over
/// their periods' fractions, the slope map's offset scrolls and wraps.
#[test]
fn the_look_block_steps_its_animation() {
    let b = look_block(&look(), 10.0, 0.7, Mode::Full, [1.0, 2.0, 3.0], [1.0, 0.0]);
    let row = |r: usize| &b[4 * r..4 * r + 4];
    assert!((row(6)[3] - (10.0f32 / 0.8).fract()).abs() < 1e-5, "time_warp");
    assert!((row(9)[3] - (10.0f32 / 1.2).fract()).abs() < 1e-5, "time_warp_aux");
    assert!((row(2)[2] - (1.0 - 10.0 / 30.0)).abs() < 1e-5, "x scrolls back and wraps");
    assert!((row(2)[3] - 0.5).abs() < 1e-5);
    assert_eq!(row(9)[1..3], [0.1, RETAIL_FRESNEL_POWER]);
    assert_eq!(row(14)[..2], [0.7, 2.0], "exposure and mode");
    assert_eq!(row(16)[..3], [1.0, 2.0, 3.0]);
    assert_eq!(row(17)[0], 1.0);
}

/// Flat stretches of water are mirror planes, one per height; a sloped
/// stretch is none.
#[test]
fn flat_water_makes_mirror_planes_by_height() {
    let mut low = quad([1.0; 4]);
    low.vertices.iter_mut().for_each(|v| v.position[0] += 5.0);
    let pack = Pack { looks: vec![look()], surfaces: vec![quad([1.0; 4]), low, quad([0.0, 0.5, 0.5, 1.0]), quad([3.0; 4])], ..Default::default() };
    let planes = planes(&pack);
    assert_eq!(planes.len(), 2, "{planes:?}");
    assert_eq!(planes[0].height, 1.0);
    assert_eq!((planes[0].bounds.min[0], planes[0].bounds.max[0]), (0.0, 6.0), "the two at 1 are one plane");
    assert_eq!(planes[1].height, 3.0);
}

/// A cube-reflecting look is no mirror plane: its flat water gets no lake
/// mirror, where another look's does.
#[test]
fn a_cube_reflecting_look_makes_no_mirror_plane() {
    let mut cube = look();
    cube.options.cube_reflection = true;
    let mut other = quad([2.0; 4]);
    other.look = 1;
    let pack = Pack { looks: vec![look(), cube], surfaces: vec![quad([1.0; 4]), other], ..Default::default() };
    let planes = planes(&pack);
    assert_eq!(planes.len(), 1, "{planes:?}");
    assert_eq!(planes[0].height, 1.0);
}

#[test]
fn generated_sheets_reflect_the_scene_without_scheduling_mirrors() {
    let mut sheet = look();
    sheet.options.cube_reflection = true;
    let flag = |l: &Look, mode| look_block(l, 0.0, 1.0, mode, [0.0; 3], [0.0; 2])[4 * 24 + 3];
    assert_eq!(flag(&sheet, Mode::Full), 0.0, "ordinary cube look");
    sheet.name = SCENE_REFLECTION_LOOK.into();
    for mode in [Mode::Retail, Mode::Planar, Mode::Full] {
        assert_eq!(flag(&sheet, mode), 1.0);
    }
    sheet.name = COAST_LOOK.into();
    for mode in [Mode::Retail, Mode::Planar, Mode::Full] {
        assert_eq!(flag(&sheet, mode), 2.0);
    }
    sheet.name = COAST_BACKDROP_LOOK.into();
    for mode in [Mode::Retail, Mode::Planar, Mode::Full] {
        assert_eq!(flag(&sheet, mode), 3.0);
    }
    // The projected continuation is at clear depth in the forward
    // W-buffer. A real foreground surface must always win the depth test.
    assert!(WGSL.contains("let backdrop = look.reflect.w > 2.5;"));
    assert!(WGSL.contains("let depth = select(h1_w_depth(v.position), 1.0, backdrop);"));
    assert!(WGSL.contains("if (height <= 0.0 || frame.clip.x < 0.0)"));
    let pack = Pack { looks: vec![sheet.clone()], surfaces: vec![quad([0.0; 4]), quad([-5.5; 4])], ..Default::default() };
    assert!(planes(&pack).is_empty());
    assert!(mirror::bounds(&pack).is_empty());
    sheet.options.refraction = 2;
    assert_eq!(flag(&sheet, Mode::Full), 0.0, "a fixed-offset pool");
    sheet.options.refraction = 1;
    sheet.options.cube_reflection = false;
    assert_eq!(flag(&sheet, Mode::Full), 0.0, "a scheduled mirror");
}

#[test]
fn generated_sheets_keep_the_sky_across_the_room_probe_radius() {
    // Eye one unit above a flat crossing. Close to the probe sphere,
    // the projected point is still below the eye even though the ray
    // reflects upwards. The sky direction must not switch hemispheres.
    let radius = crate::frame_graph::probe::RADIUS;
    let edge = (radius * radius - 1.0).sqrt();
    for x in [edge - 0.01, edge + 0.01] {
        let length = x.hypot(1.0);
        let dir = shaders::psh::ssr::probe_direction([x / length, 0., 1. / length]);
        assert!(dir[2] < 0.);
    }
    let code = WGSL.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(code.contains("var probe_dir = vec3f(r.xy, -r.z); if (!local_scene) { probe_dir = xps_ssr_probe_dir(r); }"));
    assert!(code.contains("probe_dir.z = -max(horizon, r.z); sky_visibility = smoothstep(-0.075, 0.115, r.z); }"));
    assert!(code.contains("reflection = mix(water_body, reflection, sky_visibility); if (ratio0"));
    assert!(code.contains("textureSampleLevel(xps_ssr_probe, xps_ssr_probe_samp, probe_dir, probe_lod)"));
}

fn shader_without_comments() -> String {
    WGSL.lines()
        .map(|line| line.split_once("//").map_or(line, |(before, _)| before))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn only_the_distant_coast_filters_the_live_probe() {
    assert!(shader_without_comments().contains(concat!(
        "var probe_lod = 0.0; if (coast && view.z > 0.0) { ",
        "probe_lod = 1.65 * smoothstep(40.0, 160.0, distance); ",
        "let horizon = mix(0.015, 0.032, min(1.0, probe_lod)); ",
        "probe_dir.z = -max(horizon, r.z);"
    )));
    let filter = |distance: f32| {
        let t = ((distance - 40.) / 120.).clamp(0., 1.);
        let lod = 1.65 * t * t * (3. - 2. * t);
        (lod, 0.015 + 0.017 * lod.min(1.))
    };
    assert_eq!(filter(39.), (0., 0.015)); // End of the local depth march.
    let (lod, rise) = filter(300.); // Lookout to mainland.
    assert!((1.0..2.0).contains(&lod));
    assert!(rise >= 1. / (crate::frame_graph::probe::SIZE >> 2) as f32);
    assert!(rise < 12. / 300.); // Leave the flat-water ray from the lookout alone.

    // A black/white edge aligned to a cube texel boundary, sampled a
    // level-zero texel apart. Linear filtering spans 2 and 4 texels.
    let edge = |x: f32, width: f32| (0.5 + x / width).clamp(0., 1.);
    let far = |x| (2. - lod) * edge(x, 2.) + (lod - 1.) * edge(x, 4.);
    assert_eq!(edge(0.5, 1.) - edge(-0.5, 1.), 1.);
    assert!(far(0.5) - far(-0.5) < 0.35);
}

#[test]
fn only_the_coast_softens_wind_before_contacts() {
    let code = shader_without_comments();
    assert!(code.contains("let coast = look.reflect.w > 1.5;"));
    // The wind's grazing-angle rolloff must not damp local contact
    // slopes or change the near-field refraction offset.
    assert!(code.contains(concat!(
        "var waves = (rest + main * hk) / lod; ",
        "if (coast) { waves *= mix(0.55, 1.0, smoothstep(0.04, 0.38, abs(view.z))); } ",
        "slope = waves + rip_slope; bent = (rest + main * max(hk, look.waves.w)) / lod + rip_slope;"
    )));
}

#[test]
fn scene_reflections_fade_at_edges_and_reject_foreground_occluders() {
    assert_eq!(scene_hit_weight(0.01, 4.0, 0.4, 0.2), 1.0);
    assert_eq!(scene_hit_weight(1.0, 4.0, 0.4, 0.2), 0.0);
    assert_eq!(scene_hit_weight(0.01, 4.0, 0.02, 0.2), 0.5);
    assert_eq!(scene_hit_weight(0.01, 4.0, 0.0, 0.2), 0.0);
    assert_eq!(scene_hit_weight(0.01, 39.0, 0.4, 0.2), 0.0);
    assert_eq!(scene_hit_weight(0.01, 4.0, 0.4, -0.1), 0.0);
    assert!(WGSL.contains("water_scene_hit(r, size, frag_w)"));
    assert!(WGSL.contains("textureLoad(scene_colour, vec2i(hit), 0)"));
}

#[test]
fn mirror_bounds_include_chop_ripples_and_sloped_triangles() {
    let mut l = look();
    l.maps[level_packs::water_pack::map::DISPLACEMENT].layout = level_packs::water_pack::Layout::Array;
    l.params[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 2].fill(1.0);
    l.params[param::DISPLACEMENT_RANGE..param::DISPLACEMENT_RANGE + 3].copy_from_slice(&[0.2, 0.1, 0.3]);
    l.params[param::WAVE_HEIGHT] = 1.0;
    l.params[param::CHOPPINESS..param::CHOPPINESS + 3].copy_from_slice(&[1.0, 2.0, 1.0]);
    let mut pack = Pack { looks: vec![l], surfaces: vec![quad([1.0, 1.2, 1.3, 1.5])], ..Default::default() };
    assert!(planes(&pack).is_empty());
    let b = mirror::bounds(&pack)[0];
    let reach = (0.2 + 0.1 * 2.0 + 0.3) * 0.5 * 3.0 + ripple::DISPLACEMENT;
    assert!((b.min[0] + reach).abs() < 1e-5 && (b.max[2] - 1.5 - reach).abs() < 1e-5);
    pack.looks[0].options.cube_reflection = true;
    assert!(mirror::bounds(&pack).is_empty());
}

/// The block carries the slope layers: weights in row 19, each layer's
/// transform in rows 20 to 23 with its offset scrolled and wrapped (a
/// layer of weight 0 neutral), the cube-reflection flag in row 24; Full
/// is Planar for a cube-reflecting look and nothing else's.
#[test]
fn the_look_block_carries_the_slope_layers_and_the_cube_flag() {
    let mut l = look();
    let at = |k: usize| param::LAYER + k * param::LAYER_FLOATS;
    l.params[at(0)..at(0) + 7].copy_from_slice(&[4.0, 5.0, 0.25, 0.5, 0.1, -0.2, 0.5]);
    l.params[at(2)..at(2) + 7].copy_from_slice(&[8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.25]);
    let b = look_block(&l, 10.0, 1.0, Mode::Full, [0.0; 3], [0.0; 2]);
    let row = |r: usize| &b[4 * r..4 * r + 4];
    assert_eq!(row(19), [0.5, 0.0, 0.25, 0.0]);
    assert_eq!(row(20)[..2], [4.0, 5.0]);
    assert!((row(20)[2] - 0.25).abs() < 1e-5 && (row(20)[3] - (0.5 - 2.0f32).rem_euclid(1.0)).abs() < 1e-5, "{:?}", row(20));
    assert_eq!(row(21), [1.0, 1.0, 0.0, 0.0], "no weight, neutral");
    assert_eq!(row(22), [8.0, 8.0, 0.0, 0.0]);
    assert_eq!((row(24)[0], row(14)[1]), (0.0, 2.0), "an ordinary look keeps Full");
    l.options.cube_reflection = true;
    l.params[param::FACING..param::GRAZING].copy_from_slice(&[0.3, 0.5, 0.48, 0.1]);
    l.params[param::GRAZING..param::SLOPE_LOD_BIAS].fill(1.0);
    l.params[param::SLOPE_LOD_BIAS] = 0.6;
    let b = look_block(&l, 10.0, 1.0, Mode::Full, [0.0; 3], [0.0; 2]);
    assert_eq!(b[4 * 24 + 1], 0.6);
    assert_eq!(&b[4 * 25..4 * 26], &[0.3, 0.5, 0.48, 0.1]);
    assert_eq!(&b[4 * 26..4 * 27], &[1.0; 4]);
    assert_eq!((b[4 * 24], b[4 * 14 + 1]), (1.0, 1.0), "a cube look takes Planar's row");
    let b = look_block(&l, 10.0, 1.0, Mode::Retail, [0.0; 3], [0.0; 2]);
    assert_eq!(b[4 * 14 + 1], 0.0);
}

/// The Fresnel term: f0 seen straight on, 1 at grazing; Reflections
/// Full's is the art-directed one.
#[test]
fn fresnel_runs_from_f0_to_one() {
    assert_eq!(fresnel(0.1, RETAIL_FRESNEL_POWER, 1.0), 0.1);
    assert_eq!(fresnel(0.1, RETAIL_FRESNEL_POWER, 0.0), 1.0);
    let full = fresnel(shaders::psh::water_fresnel::WATER_F0, shaders::psh::water_fresnel::WATER_K, 0.5);
    assert!((full - shaders::psh::water_fresnel::schlick(shaders::psh::water_fresnel::WATER_F0, 0.5)).abs() < 1e-6);
}

/// Halo 2's pass (refraction option 2) keeps retail's ramp under every
/// Reflections value: Full's art-directed curve (1 at grazing) is Halo 3's
/// alone, so a Halo 2 pool never mirrors more than the ramp's 0.72.
#[test]
fn halo_2_water_keeps_its_ramp_under_full() {
    let code = WGSL.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(code.contains("if (refr_fixed) { fresnel = WATER_H2_FRESNEL_MAX * (1.0 - nv_fresnel); } else if (look.modes.y > 1.5 && !river) { fresnel = WATER_FULL_F0"));
}

#[test]
fn river_mirrors_fade_inside_the_scissor_and_before_switching_targets() {
    let r = MIRROR_REACH;
    assert_eq!(river_mirror_weight(0.0, &[]), 0.0);
    for sign in [-1.0, 1.0] {
        let weight = |t: f32| river_mirror_weight(sign * t * r, &[0.0]);
        assert_eq!([weight(0.0), weight(0.5), weight(1.0), weight(2.0)], [1.0, 0.5, 0.0, 0.0]);
        assert!(weight(0.999) < 1e-5);
        assert!(weight(0.001) > 1.0 - 1e-5);
    }
    for pair in [[0.0, r], [r, 0.0]] {
        assert_eq!(river_mirror_weight(0.0, &pair), 1.0);
        assert_eq!(river_mirror_weight(r, &pair), 1.0);
        assert_eq!(river_mirror_weight(r * 0.5, &pair), 0.0);
        for side in [0.4999, 0.5001] {
            assert!(river_mirror_weight(r * side, &pair) < 1e-5);
        }
    }
    assert!(WGSL.contains("let weight = river_mirror_weight(z, xps_ssr.lake);"));
    assert!(WGSL.contains("mix(colour, water_from_screen(mirror) * look.colour.y, weight)"));
    assert!(WGSL.contains("select(n, normalize(v.normal), refr_fixed || river)"));
}

/// A wave leaning ahead is chopped by the forward choppiness, one leaning
/// back by the backward; the shape scales the rise and the chop.
#[test]
fn the_displacement_chops_by_its_lean() {
    let w = Wave { main: [0.1, 0.2, 0.3], aux: [0.0; 3], heights: [0.5, 0.6], scale: [1.0, 4.0], amplitude: 2.0, shape: [0.5, 1.0], chop: [1.0, 0.5, 0.4] };
    let d = displace(&w);
    // k = 2 / sqrt(4) = 1; d = main * 0.5.
    assert!((d[0] - 0.05 * 0.5).abs() < 1e-6, "back: the backward choppiness");
    assert!((d[1] - 0.1 * 0.4).abs() < 1e-6);
    assert!((d[2] - 0.15 * 0.5).abs() < 1e-6, "up times the shape");
    // Both axes contribute to the area, irrespective of handedness.
    for scale in [[4.0, 9.0], [9.0, -4.0]] {
        let scaled = displace(&Wave { scale, ..w });
        assert!((scaled[2] - d[2] / 3.0).abs() < 1e-6);
    }
    assert_eq!(displace(&Wave { scale: [0.0, 4.0], ..w }), [0.0; 3]);
    let ahead = displace(&Wave { main: [-0.1, 0.0, 0.0], ..w });
    assert!((ahead[0] + 0.05).abs() < 1e-6, "ahead: the forward choppiness");
    assert_eq!(displacement_texel([0.0, 1.0, 0.5], [0.5, 0.4, 0.3]), [0.2, -0.25, 0.0]);
}

#[test]
fn height_foam_saturates_the_range_before_dividing() {
    for top in [0.0, 0.296, 0.4, 0.401] {
        assert_eq!(auto_foam(0.0, top, 0.4, 2.0), 0.0, "still water, top {top}");
        assert_eq!(auto_foam(-0.1, top, 0.4, 2.0), 0.0, "trough, top {top}");
    }
    assert_eq!(auto_foam(0.4, 0.4, 0.4, 2.0), 0.0, "zero range");
    assert!((auto_foam(0.9, 1.8, 0.4, 2.0) - 0.25).abs() < 1e-6, "range saturates at one");
    assert!((auto_foam(0.6, 0.8, 0.4, 2.0) - 0.25).abs() < 1e-6, "short range");
}

/// The light through the water dies with the ray's length, the drop's as
/// the ratio leans; the bank and the foam blend as their weights say.
#[test]
fn the_water_composes_scene_refraction_reflection_and_foam() {
    assert_eq!(transmittance(3.0, 0.0, 0.0, 0.95), 1.0);
    assert!((transmittance(3.0, 2.0, 1.0, 1.0) - (-3.0f32).exp()).abs() < 1e-6);
    assert!((transmittance(3.0, 2.0, 1.0, 0.0) - (-6.0f32).exp()).abs() < 1e-6);
    assert_eq!(bank(0.11, 0.22), 0.5);
    assert_eq!(extinction_fade(2000.0, 1000.0), 0.0);
    let (scene, refr, refl, diff, foam) = ([0.1; 3], [0.2; 3], [0.6; 3], [0.0; 3], [0.9; 3]);
    assert_eq!(compose(scene, refr, refl, diff, foam, 0.5, 0.0, 0.0), scene, "no bank: the scene");
    assert_eq!(compose(scene, refr, refl, diff, foam, 0.5, 1.0, 1.0), foam, "all foam");
    let c = compose(scene, refr, refl, diff, foam, 0.5, 1.0, 0.0);
    assert!((c[0] - 0.4).abs() < 1e-6);
    assert_eq!(auto_foam(0.4, 1.0, 0.5, 2.0), 0.0);
    assert!((auto_foam(0.75, 1.0, 0.5, 2.0) - 0.25).abs() < 1e-6);
    assert_eq!(sunspot(0.005, 0.01, 1.0, 0.5), 0.005);
    assert!((sunspot(0.51, 0.01, 1.0, 0.5) - (0.01 + 0.5 * 0.25)).abs() < 1e-6);
    let n = slope_normal([0.0, 0.0], 4.0);
    assert_eq!(n, [0.0, 0.0, 1.0]);
    assert_eq!(lod(4.0, 8.0), 1.0);
}

/// Halo 1's masked `swat` adds its reflection to the scene behind,
/// weighed by the ramp's opacity and the mask's alpha; it never draws over
/// it. Battle Creek's `beaver water` (read off the disc: flags 3, both
/// brightnesses 1, deep blue tints, its mask's alpha 1 over the creek)
/// keeps the creek bed: where the cube is dark the bed shows, tinted by
/// the mask's colour, and a bright texel brightens it towards blue. Drawn
/// over the bed at its opacity, the tinted cube hid the bed: black where
/// the cube was dark, saturated blue where it was bright.
#[test]
fn a_painted_reflection_adds_to_the_scene_behind() {
    let bed = [0.45, 0.38, 0.30];
    let facing = [0.1686, 0.2235, 0.957, 1.0];
    let mask = [74.0 / 255.0, 109.0 / 255.0, 222.0 / 255.0, 1.0];
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
    // A dark texel: the bed as it is, or times the mask's colour.
    assert_eq!(painted(bed, [0.0; 3], facing, mask, false), bed);
    assert!(near(painted(bed, [0.0; 3], facing, mask, true), [bed[0] * mask[0], bed[1] * mask[1], bed[2] * mask[2]]));
    // A bright texel: the tint keeps blue and takes red and green towards
    // the eighth power; the sum saturates at 1.
    let c8 = 0.8f32.powi(8);
    let lit = painted(bed, [0.8; 3], facing, mask, false);
    assert!(near(lit, [bed[0] + c8 + (0.8 - c8) * facing[0], bed[1] + c8 + (0.8 - c8) * facing[1], 1.0]));
    // No coverage, no reflection; a brighter scene keeps its own value.
    assert_eq!(painted(bed, [1.0; 3], facing, [1.0, 1.0, 1.0, 0.0], false), bed);
    assert_eq!(painted([1.5; 3], [1.0; 3], facing, mask, false), [1.5; 3]);
    // b30's `water` (facing opacity 0.1, white grazing): a tenth of the
    // cube looking straight down.
    let b30 = painted(bed, [0.5; 3], [0.3, 0.51, 0.49, 0.1], [1.0; 4], false);
    assert!(b30.iter().zip(bed).all(|(x, y)| *x > y && *x - y < 0.05));

    let flat = shader_without_comments();
    assert!(flat.contains("let reflected = mix(seen4 * seen4, seen, ramp.rgb);"));
    assert!(flat.contains("let coverage = clamp(bank * ramp.a * look.modes.w, 0.0, 1.0);"));
    assert!(flat.contains("if (look.pure.w > 0.5) { beneath = scene_here * mask.rgb; }"));
    assert!(flat.contains("let over = min(beneath + reflected * coverage, max(beneath, vec3<f32>(1.0)));"));
    assert!(!flat.contains("mix(scene_here, reflected, coverage)"), "the reflection is added to the scene, not drawn over it");
}

fn a_lamp() -> Lamp {
    Lamp {
        position: [0.0, 0.0, 4.0],
        axis: [0.0, 0.0, -1.0],
        colour: [1.0, 0.5, 0.25],
        scale: 8.0,
        offset: 4.0,
        bias: -1.0,
        cone_scale: 1.0,
        cone_bias: 0.0,
        cone_add: 0.0,
        exponent: 2.0,
    }
}

/// One lamp's light: the falloff `scale / (d^2 + offset) + bias`, the cone
/// term squared and the cosine; none past the falloff's reach, none on a
/// surface facing away, none at the lamp.
#[test]
fn a_lamp_lights_by_its_reach_cone_and_cosine() {
    let l = a_lamp();
    // d = 4: reach 8 / 20 - 1 < 0, out of reach.
    assert_eq!(lamp(&l, [0.0; 3], [0.0, 0.0, 1.0]), [0.0; 3]);
    // d = 1: reach 8 / 5 - 1 = 0.6, cone 1, cosine 1.
    let e = lamp(&l, [0.0, 0.0, 3.0], [0.0, 0.0, 1.0]);
    assert!((e[0] - 0.6).abs() < 1e-6 && (e[1] - 0.3).abs() < 1e-6 && (e[2] - 0.15).abs() < 1e-6, "{e:?}");
    // Same reach and cosine behind the lamp, outside its cone.
    assert_eq!(lamp(&l, [0.0, 0.0, 5.0], [0.0, 0.0, -1.0]), [0.0; 3]);
    // 45 degrees off the axis: the cone term is (1 / sqrt 2)^2 = 0.5 and
    // the cosine to the normal 1 / sqrt 2; d^2 = 2.
    let off = lamp(&l, [1.0, 0.0, 3.0], [0.0, 0.0, 1.0]);
    let want = (8.0 / (2.0 + 4.0) - 1.0) * 0.5 * (1.0 / 2.0f32.sqrt());
    assert!((off[0] - want).abs() < 1e-6, "{off:?} {want}");
    assert_eq!(lamp(&l, [0.0, 0.0, 3.0], [0.0, 0.0, -1.0]), [0.0; 3], "facing away");
    assert_eq!(lamp(&l, l.position, [0.0, 0.0, 1.0]), [0.0; 3], "at the lamp");
}

/// The atmosphere takes the colour by the extinction and adds the exposed
/// inscatter; the lamps add on the water's colour, weighted by the bank
/// less the foam; with no atmosphere (1, 0) and no lamps the colour is
/// unchanged.
#[test]
fn the_atmosphere_and_the_lamps_compose_over_the_surface() {
    let lit = [0.4, 0.5, 0.6];
    assert_eq!(fogged(lit, [1.0; 3], [0.0; 3], 0.7), lit);
    let f = fogged(lit, [0.5, 0.25, 0.0], [0.2, 0.2, 0.2], 2.0);
    assert!((f[0] - 0.6).abs() < 1e-6 && (f[1] - 0.525).abs() < 1e-6 && (f[2] - 0.4).abs() < 1e-6, "{f:?}");
    assert_eq!(lit_by([0.5, 1.0, 0.0], [2.0, 0.25, 9.0]), [1.0, 0.25, 0.0]);
    assert_eq!(with_lamps(f, [0.0; 3], 1.0, 0.0), f);
    assert_eq!(with_lamps(f, [1.0; 3], 0.0, 0.0), f, "no bank: the scene shows, unlit");
    assert_eq!(with_lamps(f, [1.0; 3], 1.0, 1.0), f, "all foam: the foam hides the lamps");
    let w = with_lamps(f, [1.0, 2.0, 3.0], 0.5, 0.5);
    assert!((w[1] - (f[1] + 0.5)).abs() < 1e-6);
}

/// A stand-in adapter: the adapter functions and the binding the water
/// declares for them, over nothing of any game.
fn stub() -> Light {
    Light {
        wgsl: format!(
            "@group(0) @binding({}) var<storage, read> stub_view: array<vec4<f32>>;
fn water_vertex_shadow(w: f32, world: vec3f, geo: vec3f) -> f32 {{ return 1.0; }}
fn water_light(v: V, n: vec3f, r: vec3f) -> WaterLight {{ return water_baked(vec3f(v.lightmap, n.z), r); }}
fn water_dynamic(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {{ return stub_view[0].xyz * dot(world, n); }}
fn water_fog(world: vec3<f32>, eye: vec3<f32>) -> WaterFog {{ return WaterFog(vec3<f32>(0.5), vec3<f32>(length(eye - world))); }}",
            gpu::VIEW_BINDING
        ),
        entries: Vec::new(),
        view_bytes: 16,
        sun: None,
    }
}

/// The water's module with an adapter that only holds the contract is
/// valid WGSL (no reserved word an identifier, every binding declared
/// once), defines the contract's adapter functions, and the pixel's
/// composition is written in the form the CPU reference states:
/// `fogged`, then `with_lamps` over `lit_by`.
#[test]
fn the_water_module_is_valid_and_composes_as_the_reference_does() {
    let source = source(&stub());
    let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    let flat: String = WGSL.split_whitespace().collect::<Vec<_>>().join(" ");
    // fogged: lit * extinction + inscatter * exposure; with_lamps: + lamps * bank * (1 - foam).
    assert!(flat.contains("lit * v.fog_extinction + v.fog_inscatter * exposure + lamps * (bank * (1.0 - amount))"), "the fragment stage's composition");
    assert!(flat.contains("let area = abs(look.displ_xform.x * look.displ_xform.y);"));
    assert!(flat.contains("let k = i.water.x / sqrt(area);"));
    // The undamped crest and painted foam are independent of the bank.
    assert!(flat.contains("top = 0.5 * k * look.displ_range.z * (look.waves.x + look.waves.y);"));
    assert!(flat.contains("let span = clamp(v.foam.w - look.foam.x, 0.0, 1.0);"));
    assert!(flat.contains("let painted = textureSample(shape_map, clamped_map, v.foam.xy).b;"));
    // lit_by: the water's colour times its coefficient times the irradiance.
    assert!(flat.contains("lamps = colour * look.colour.x * water_dynamic(v.world, n);"));
    for (name, argc) in [("water_vertex_shadow", 3), ("water_light", 3), ("water_dynamic", 2), ("water_fog", 2)] {
        let f = module.functions.iter().find(|(_, f)| f.name.as_deref() == Some(name)).unwrap_or_else(|| panic!("{name} is not defined")).1;
        assert_eq!(f.arguments.len(), argc, "{name}");
        assert!(f.result.is_some(), "{name} returns");
    }
}

/// The look block carries `no_dynamic_lights` where the shader reads it
/// (`curves.w`, row 17), and the underwater flag beside it is not moved.
#[test]
fn the_look_block_carries_no_dynamic_lights() {
    let mut l = look();
    let on = look_block(&l, 0.0, 1.0, Mode::Retail, [0.0; 3], [0.0; 2]);
    assert_eq!(on[4 * 17 + 3], 0.0);
    l.options.no_dynamic_lights = true;
    let off = look_block(&l, 0.0, 1.0, Mode::Retail, [0.0; 3], [0.0; 2]);
    assert_eq!(off[4 * 17 + 3], 1.0);
    assert_eq!(off[4 * 17 + 2], 0.0);
}

#[test]
fn water_daylight_changes_only_baked_terms() {
    use crate::atmosphere::{Look as AirLook, model, sky_tint};
    use crate::day_cycle::Light;

    let air = AirLook::default();
    let tables = model::Tables::new(model::Air::of(&air));
    let tag = [0.8, 0.0, 0.6];
    let sky = |sun| sky_tint(&tables, sun, tag, air.repaint, [0.01, 0.02, 0.03]);
    let original = look_block(&look(), 3.5, 1.0, Mode::Full, [2.0; 3], [1.0, 2.0]);
    assert_eq!(&original[4 * 27..], &[1.0; 12]);
    assert!(Daylight::of(&sky(tag), &Light::sun(tag), 1.0, false).is_none());

    let night = sky([0.0, 0.0, -1.0]);
    let mut light = Light::sun(night.to_sun);
    light.weight = 0.0;
    let day = Daylight::of(&night, &light, 1.0, false).unwrap();
    let mut block = original;
    day.set_look(&mut block);
    assert_eq!(&block[..4 * 27], &original[..4 * 27]);
    assert_eq!(block[108..111], night.mean());
    assert!(block[108..111].iter().all(|&c| c < 1.0));
    assert_eq!(block[112..115], night.haze);
    assert_eq!(block[116..119], [0.0; 3]);

    light.moon = Some([0.4, 0.52, 1.0]);
    light.weight = 0.04;
    let moon = Daylight::of(&night, &light, 1.0, true).unwrap();
    assert_eq!(moon.direct, [0.4 * 0.04, 0.52 * 0.04, 0.04]);
    assert_eq!(moon.horizon, night.fog([1.0; 3]));

    let pitch = 1.096_594_7f32.to_radians();
    let dusk = sky([pitch.cos(), 0.0, pitch.sin()]);
    let low = Daylight::of(&dusk, &Light::sun(dusk.to_sun), 1.0, false).unwrap();
    assert_eq!(low.direct, dusk.light);
    assert!(1.0 > low.direct[0] && low.direct[0] > low.direct[1] && low.direct[1] > low.direct[2]);
    assert_ne!(low.direct, low.ambient);
}

#[test]
fn water_daylight_leaves_live_scene_samples_alone() {
    let flat: String = WGSL.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("WaterLight(baked * look.ambient.rgb, water_glint(baked, look.direct.rgb), r)"));
    assert!(flat.contains("let light_level = dot(light,"));
    assert!(flat.contains("let sky = cube_rgb * min(cube.a, look.colour.z) * look.horizon.rgb;"));
    assert!(flat.contains("pow(clamp(light_level - look.colour.w, 0.0, 1.0), 2.0) * scale;"));
    assert!(flat.contains("let light = lighting.diffuse;"));
    assert!(flat.contains("let sun = spot_rgb * clamp(spot.a - look.colour.z, 0.0, 1.0) * lighting.glint;"));
    assert!(flat.contains("let refraction = mix(water_body, scene,"));
    assert!(flat.contains("if (xps_ssr.eye.w > 0.5) { base = probe.rgb; }"));
    assert!(flat.contains("got = mix(base, h.rgb, h.a);"));
    assert!(flat.contains("select(cube.rgb * look.horizon.rgb, probe.rgb, live)"));
    assert!(flat.contains("let banked = mix(behind, water, bank);"));
    assert_eq!(flat.matches("look.ambient").count(), 1);
    // Two sky samples and the distant ocean's haze. Scene hits retain
    // their own lighting, even when the horizon colour is non-neutral.
    assert!(flat.contains("fogged = mix(fogged, look.horizon.rgb * exposure, haze);"));
    assert_eq!(flat.matches("look.horizon").count(), 3);
    assert_eq!(flat.matches("look.direct").count(), 1);
}

/// Under Full a fragment at a lake mirror's height reads the mirror
/// alone, filtered (`psh::ssr::WGSL_WATER_MIRROR`): no march hit over it
/// (a binary outline), no glass boost on it, and no cube sun spot added
/// to a fetch that already holds the lit scene. The sun spot stays where
/// the cube answers, and a march's hit takes its weight off it.
#[test]
fn a_lake_mirror_is_read_filtered_without_march_boost_or_double_sun() {
    let flat = WGSL.lines().map(|line| line.split("//").next().unwrap_or_default())
        .flat_map(str::split_whitespace).collect::<Vec<_>>().join(" ");
    assert!(flat.contains("if (near) { got = xps_ssr_water_mirror(r, size, distance); sun_gain = 0.0; } else if (cube_only) {"),
        "the filtered mirror branch comes before the cube and disables the extra sun");
    assert!(!flat.contains("xps_ssr_fetch_lake"), "the glass-boosted, march-first fetch is not the water's");
    assert!(flat.contains("sun_gain = 1.0 - h.a;"));
    assert!(flat.contains("reflection = water_from_screen(got) + sun * sun_gain;"));
    // The fetch is bounded by what it reads: screen colour back to the
    // exposed value, which the tone curve's inverse keeps within 0..1.
    assert!(flat.contains("let c = clamp(s * s, vec3<f32>(0.0), vec3<f32>(1.0));"));
}
