//! Decal projection on invented surfaces, and Riverworld's decal systems
//! from the owner's disc (`$H3_ISO`).

use super::*;
use crate::structure::pack_normal;

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn close3(a: V3, b: V3) -> bool {
    (0..3).all(|k| close(a[k], b[k]))
}

fn vertex_at(x: f32, y: f32, z: f32, normal: V3) -> h1s::Vertex {
    let n = pack_normal(normal);
    h1s::Vertex {
        position: [x, y, z],
        frame: [n, pack_normal([0.0, 1.0, 0.0]), pack_normal([1.0, 0.0, 0.0])],
        texcoord: [0.0, 0.0],
        lightmap: [(x + 5.0) / 10.0, (y + 5.0) / 10.0],
        incident: n,
    }
}

/// A flat quad at `z = 0` over `x0..x1, -5..5`, facing `normal`'s side.
fn quad(x0: f32, x1: f32, normal: V3) -> h1s::Mesh {
    let v = |x, y| vertex_at(x, y, 0.0, normal);
    h1s::Mesh {
        shader: String::new(),
        page: None,
        cluster: 0,
        vertices: vec![v(x0, -5.0), v(x1, -5.0), v(x1, 5.0), v(x0, 5.0)],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    }
}

/// A decal 2 high and 4 wide, its ray 2 long.
fn shape() -> Shape {
    Shape { radius: 1.0, aspect: 2.0, clamp: 20.0, cull: 90.0, reach: 2.0, single_material: false }
}

/// Looking straight down: the identity rotation's up is `+z`.
fn above(x: f32, y: f32) -> Placed {
    Placed { palette: 0, rotation: [0.0, 0.0, 0.0, 1.0], position: [x, y, 0.1] }
}

fn area(p: &Piece) -> f32 {
    p.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| p.vertices[i as usize].position);
            0.5 * dot(cross(sub(b, a), sub(c, a)), cross(sub(b, a), sub(c, a))).sqrt()
        })
        .sum()
}

const UP: V3 = [0.0, 0.0, 1.0];

/// default.xex 0x8222f218's axes for the identity rotation: projected
/// down (minus up), `u` (minus forward) cross down, `v` down cross `u`.
#[test]
fn the_identity_rotation_projects_down() {
    let b = Basis::of([0.0, 0.0, 0.0, 1.0]).unwrap();
    assert!(close3(b.along, [0.0, 0.0, -1.0]));
    assert!(close3(b.u, [0.0, -1.0, 0.0]));
    assert!(close3(b.v, [-1.0, 0.0, 0.0]));
    // A half turn about x projects up.
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let up = Basis::of([1.0, 0.0, 0.0, 0.0]).unwrap();
    assert!(close3(up.along, [0.0, 0.0, 1.0]));
    // A quarter turn about x turns up to minus y: projected along y.
    let side = Basis::of([h, 0.0, 0.0, h]).unwrap();
    assert!(close3(side.along, [0.0, 1.0, 0.0]), "{side:?}");
    assert!(Basis::of([0.0; 4]).is_none());
}

#[test]
fn the_ray_start_is_default_xex_s_constant() {
    assert!(close(RAY_BACK, 0.684548));
}

#[test]
fn normals_unpack_as_they_pack() {
    for n in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.6, -0.8, 0.0]] {
        let back = unpack_normal(pack_normal(n));
        assert!((0..3).all(|k| (back[k] - n[k]).abs() < 4e-3), "{n:?} -> {back:?}");
    }
}

#[test]
fn a_ray_meets_a_triangle_inside_its_length() {
    let tri = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let down = [0.0, 0.0, -1.0];
    assert!(close(ray_hit([0.25, 0.25, 1.0], down, 2.0, tri).unwrap(), 1.0));
    // Either side.
    assert!(close(ray_hit([0.25, 0.25, -1.0], [0.0, 0.0, 1.0], 2.0, tri).unwrap(), 1.0));
    assert_eq!(ray_hit([0.25, 0.25, 1.0], down, 0.5, tri), None);
    assert_eq!(ray_hit([0.75, 0.75, 1.0], down, 2.0, tri), None);
    assert_eq!(ray_hit([0.25, 0.25, 1.0], [1.0, 0.0, 0.0], 2.0, tri), None);
}

#[test]
fn a_polygon_clips_to_the_unit_rectangle() {
    let c = |u, v| Corner { b: [0.0; 3], uv: [u, v] };
    // Inside: kept as it is.
    assert_eq!(clip(vec![c(0.1, 0.1), c(0.9, 0.1), c(0.5, 0.9)]).len(), 3);
    // Wholly outside: nothing.
    assert!(clip(vec![c(1.1, 0.1), c(1.9, 0.1), c(1.5, 0.9)]).is_empty());
    // A triangle over the whole rectangle clips to it.
    let r = clip(vec![c(-1.0, -1.0), c(4.0, -1.0), c(-1.0, 4.0)]);
    assert_eq!(r.len(), 4);
    for k in r {
        assert!(k.uv.iter().all(|&x| (-1e-6..=1.0 + 1e-6).contains(&x)), "{:?}", k.uv);
    }
}

/// A decal over a flat floor is its rectangle, `2 radius aspect` by
/// `2 radius`, with `u, v` over `0..1` and the floor's lighting
/// coordinates where it lies.
#[test]
fn a_decal_on_a_floor_is_its_rectangle() {
    let floor = quad(-5.0, 5.0, UP);
    let targets = [Target { mesh: &floor, material: 0, per_vertex: false }];
    let pieces = project(&shape(), &above(0.0, 0.0), &targets, &|_| true).unwrap();
    assert_eq!(pieces.len(), 1);
    let p = &pieces[0];
    assert!(close(area(p), 8.0), "{}", area(p));
    for v in &p.vertices {
        let [x, y, z] = v.position;
        assert!(close(z, 0.0));
        assert!(x.abs() <= 1.0 + 1e-4 && y.abs() <= 2.0 + 1e-4, "{:?}", v.position);
        // u = left / (2 width) + 0.5 with left = minus y; v along minus x.
        assert!(close(v.texcoord[0], -y / 4.0 + 0.5) && close(v.texcoord[1], -x / 2.0 + 0.5), "{v:?}");
        assert!(close(v.lightmap[0], (x + 5.0) / 10.0) && close(v.lightmap[1], (y + 5.0) / 10.0));
        assert!(close3(unpack_normal(v.frame[0]), UP));
    }
}

/// Per-vertex lighting coordinates name texels: a new vertex takes its
/// nearest corner's.
#[test]
fn per_vertex_lighting_takes_the_nearest_corner() {
    let floor = quad(-5.0, 5.0, UP);
    let corners: Vec<[f32; 2]> = floor.vertices.iter().map(|v| v.lightmap).collect();
    let targets = [Target { mesh: &floor, material: 0, per_vertex: true }];
    let pieces = project(&shape(), &above(0.0, 0.0), &targets, &|_| true).unwrap();
    for v in &pieces[0].vertices {
        assert!(corners.contains(&v.lightmap), "{:?}", v.lightmap);
    }
}

/// The ray finds no surface: off the floor, a floor the decal may not
/// land on, a floor facing away past the cull angle, a degenerate
/// rotation.
#[test]
fn a_decal_with_no_surface_is_not_drawn() {
    let floor = quad(-5.0, 5.0, UP);
    let targets = [Target { mesh: &floor, material: 0, per_vertex: false }];
    assert_eq!(project(&shape(), &above(20.0, 0.0), &targets, &|_| true), Err(Miss::NoSurface));
    assert_eq!(project(&shape(), &above(0.0, 0.0), &targets, &|_| false), Err(Miss::NoSurface));
    // Too high for the ray: it starts RAY_BACK above and is `reach` long.
    let high = Placed { position: [0.0, 0.0, 1.5], ..above(0.0, 0.0) };
    assert_eq!(project(&shape(), &high, &targets, &|_| true), Err(Miss::NoSurface));
    let ceiling = quad(-5.0, 5.0, [0.0, 0.0, -1.0]);
    let away = [Target { mesh: &ceiling, material: 0, per_vertex: false }];
    let cull = Shape { cull: 60.0, ..shape() };
    assert_eq!(project(&cull, &above(0.0, 0.0), &away, &|_| true), Err(Miss::NoSurface));
    let bad = Placed { rotation: [0.0; 4], ..above(0.0, 0.0) };
    assert_eq!(project(&shape(), &bad, &targets, &|_| true), Err(Miss::NoFrame));
}

/// Across two materials: both take their part of the rectangle, or only
/// the hit one's with `single_material` (`decs` flag 5).
#[test]
fn a_single_material_decal_stays_on_the_hit_material() {
    let (left, right) = (quad(-5.0, 0.0, UP), quad(0.0, 5.0, UP));
    let targets = [
        Target { mesh: &left, material: 0, per_vertex: false },
        Target { mesh: &right, material: 1, per_vertex: false },
    ];
    let at = above(-0.5, 0.0);
    let both = project(&shape(), &at, &targets, &|_| true).unwrap();
    assert_eq!(both.iter().map(|p| p.target).collect::<Vec<_>>(), [0, 1]);
    assert!(close(both.iter().map(area).sum(), 8.0));
    let single = Shape { single_material: true, ..shape() };
    let one = project(&single, &at, &targets, &|_| true).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].target, 0);
    assert!(close(area(&one[0]), 6.0), "{}", area(&one[0]));
}

fn picks(albedo: &str, blend: &str) -> Vec<(String, String)> {
    [
        ("albedo", albedo),
        ("blend_mode", blend),
        ("render_pass", "pre_lighting"),
        ("specular", "leave"),
        ("bump_mapping", "standard_mask"),
        ("tinting", "none"),
    ]
    .into_iter()
    .map(|(c, o)| (c.to_owned(), o.to_owned()))
    .collect()
}

#[test]
fn the_decal_family_covers_diffuse_decals() {
    for blend in ["opaque", "additive", "multiply", "alpha_blend", "double_multiply", "pre_multiplied_alpha"] {
        assert_eq!(family(&picks("diffuse_only", blend)), Ok(Family::Decal));
    }
    assert_eq!(family(&picks("palettized", "alpha_blend")), Err("albedo=palettized".to_owned()));
    assert_eq!(family(&picks("diffuse_only", "maximum")), Err("blend_mode=maximum".to_owned()));
    assert_eq!(approximations(&picks("diffuse_only", "alpha_blend")).len(), 1);
}

#[test]
fn a_pre_lighting_decal_names_a_loss_only_where_the_order_changes_the_pixel() {
    for blend in ["multiply", "double_multiply", "opaque"] {
        assert_eq!(render_pass_loss(&picks("diffuse_only", blend)), None, "{blend}");
    }
    for blend in ["alpha_blend", "additive", "pre_multiplied_alpha"] {
        assert!(render_pass_loss(&picks("diffuse_only", blend)).is_some(), "{blend}");
    }
    let mut post = picks("diffuse_only", "alpha_blend");
    post.iter_mut().find(|(c, _)| c == "render_pass").unwrap().1 = "post_lighting".into();
    assert_eq!(render_pass_loss(&post), None);
}

/// Riverworld's decal palette: every system reads, the rock and grass
/// decals draw, and the animated date decal is named, not drawn.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_riverworld_s_decal_systems_read() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    let m = &mut set.main;
    let scnr = m.read_typed(m.singleton(FourCc::new("scnr").unwrap()).unwrap()).unwrap();
    let ids: Vec<TagId> = palette(m, &scnr.root).into_iter().flatten().collect();
    assert!(ids.len() >= 10, "{} systems", ids.len());
    let systems: Vec<System> = ids.iter().map(|&id| system(m, id).unwrap()).collect();
    for s in &systems {
        eprintln!("{} {:?} {:?} fade {:?} lost {:?}", s.path, s.family, s.shape, s.fade, s.lost);
    }
    let granite = systems.iter().find(|s| s.path.ends_with("granite_decal")).expect("granite");
    assert_eq!(granite.family, Ok(Family::Decal));
    assert!(close(granite.shape.aspect, 0.375) && close(granite.shape.clamp, 20.0) && close(granite.shape.cull, 90.0));
    let grass = systems.iter().find(|s| s.path.ends_with("grass_decal")).expect("grass");
    assert!(grass.shape.single_material);
    assert!(systems.iter().filter(|s| s.path.contains("datedecal")).all(|s| s.family.is_err()));
    let sbsp = m.read_typed(m.singleton(FourCc::new("sbsp").unwrap()).unwrap()).unwrap();
    assert!(placed(&sbsp.root).len() > 200);
    // The texture pack carries the maps of every drawn system.
    assert!(methods(m).unwrap().len() >= 8);
}
