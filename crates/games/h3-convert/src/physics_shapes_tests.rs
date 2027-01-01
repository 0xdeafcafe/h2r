//! Unit tests on invented shapes and invented `phmo` tag memory: hulls,
//! the shape walk, and the collision model they make.

use std::collections::BTreeMap;

use h3_map::FourCc;
use h3_map::def::{Kind as H3Kind, StructDef as H3Def};
use h3_map::tag::{TagMemory, read_root};

use super::*;

// ---- hulls --------------------------------------------------------------------

const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Newell's normal of a ring (its length twice the area).
fn normal(ring: &[[f32; 3]]) -> [f32; 3] {
    let mut n = [0.0f32; 3];
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

fn centroid(points: &[[f32; 3]]) -> [f32; 3] {
    let n = points.len() as f32;
    std::array::from_fn(|a| points.iter().map(|p| p[a]).sum::<f32>() / n)
}

/// Every face winds counter-clockwise seen from outside: its normal points
/// away from the hull's centre.
fn assert_outward(faces: &[Vec<[f32; 3]>], points: &[[f32; 3]]) {
    let c = centroid(points);
    for f in faces {
        let n = normal(f);
        let d = sub3(centroid(f), c);
        assert!(n[0] * d[0] + n[1] * d[1] + n[2] * d[2] > 0.0, "a face winds inward: {f:?}");
    }
}

#[test]
fn a_box_s_hull_is_six_quads_wound_outward() {
    let p = box_points([1.0, 2.0, 3.0], &IDENTITY, [10.0, 0.0, 0.0]);
    let faces = convex_faces(&p).unwrap();
    assert_eq!(faces.len(), 6);
    assert!(faces.iter().all(|f| f.len() == 4), "{faces:?}");
    assert_outward(&faces, &p);
}

#[test]
fn a_box_s_rotation_columns_are_its_axes() {
    // Ninety degrees about z: the box's x axis is the world's y.
    let rot = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let p = box_points([1.0, 2.0, 3.0], &rot, [0.0; 3]);
    let max = |a: usize| p.iter().map(|q| q[a]).fold(f32::MIN, f32::max);
    assert!((max(0) - 2.0).abs() < 1e-6 && (max(1) - 1.0).abs() < 1e-6 && (max(2) - 3.0).abs() < 1e-6, "{p:?}");
}

#[test]
fn a_sphere_s_polyhedron_closes_with_every_point_on_the_sphere() {
    let c = [1.0, -2.0, 0.5];
    let p = sphere_points(c, 0.25);
    assert_eq!(p.len(), SPHERE_POINTS);
    for q in &p {
        let d = sub3(*q, c);
        assert!(((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() - 0.25).abs() < 1e-5);
    }
    let faces = convex_faces(&p).unwrap();
    // Two fans of triangles at the poles and two bands of quads.
    assert_eq!(faces.len(), 2 * SPHERE_SEGMENTS + (SPHERE_RINGS - 1) * SPHERE_SEGMENTS);
    assert_outward(&faces, &p);
}

#[test]
fn a_pill_s_hull_closes() {
    let mut p = sphere_points([0.0, 0.0, 0.0], 0.1);
    p.extend(sphere_points([0.3, 0.2, 0.5], 0.1));
    let faces = convex_faces(&p).unwrap();
    assert_outward(&faces, &p);
}

#[test]
fn an_inside_point_is_no_corner() {
    let mut p = box_points([1.0, 1.0, 1.0], &IDENTITY, [0.0; 3]);
    p.push([0.0, 0.0, 0.0]);
    p.push([0.0, 0.0, 1.0]); // the middle of the top face
    let faces = convex_faces(&p).unwrap();
    assert_eq!(faces.len(), 6);
    assert!(faces.iter().all(|f| f.len() == 4), "{faces:?}");
}

#[test]
fn a_flat_or_tiny_set_is_refused() {
    let flat = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
    assert!(convex_faces(&flat).unwrap_err().to_string().contains("flat"));
    assert!(convex_faces(&flat[..3]).is_err());
    assert!(convex_faces(&[[0.0; 3]; 5]).is_err());
    assert!(convex_faces(&[[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]).is_err());
}

// ---- BSPs ----------------------------------------------------------------------

#[test]
fn a_box_piece_compiles_to_one_solid_cell() {
    let piece = Piece { points: box_points([1.0, 2.0, 3.0], &IDENTITY, [10.0, 0.0, 0.0]), material: 0, flat: false };
    let bsp = piece_bsp(&piece, 0).unwrap();
    assert_eq!(bsp.surfaces.len(), 6);
    assert_eq!(collision_build::verify::check(&bsp, 1), Vec::<String>::new());
    let cells = h1_objects::physics::solid_cells(&bsp);
    let volume: f32 = cells.iter().map(|c| c.volume).sum();
    assert!((volume - 48.0).abs() < 1e-2, "{volume}");
}

#[test]
fn a_lone_triangle_is_two_sided() {
    let piece = Piece { points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], material: 1, flat: true };
    let bsp = piece_bsp(&piece, 1).unwrap();
    assert_eq!(bsp.surfaces.len(), 1);
    assert_eq!(bsp.surfaces[0].flags & collision_build::TWO_SIDED, collision_build::TWO_SIDED);
    assert_eq!(bsp.surfaces[0].material, 1);
}

fn cube_piece(at: f32, material: i16) -> Piece {
    Piece { points: box_points([0.5, 0.5, 0.5], &IDENTITY, [at, 0.0, 0.0]), material, flat: false }
}

#[test]
fn the_collision_takes_the_physics_model_s_regions_nodes_and_materials() {
    let sh = Shapes {
        materials: vec![("metal".into(), "hard_metal_thin".into()), ("glow".into(), String::new())],
        nodes: vec![("frame".into(), -1, -1, 1), ("arm".into(), 0, -1, -1)],
        bodies: vec![(0, vec![cube_piece(0.0, 0), cube_piece(3.0, -1)]), (1, vec![cube_piece(6.0, 1)])],
        regions: vec![("base".into(), vec![("default".into(), vec![0]), ("broken".into(), vec![1])])],
        losses: vec!["a note".into()],
        ..Default::default()
    };
    let (c, table, losses) = to_collision(&sh).unwrap();
    assert_eq!(c.materials, ["metal", "glow", crate::materials::DEFAULT]);
    // A material with no global material name takes its own name.
    assert_eq!(table, [("metal".to_owned(), "hard_metal_thin".to_owned())]);
    assert_eq!(losses, ["a note"]);
    assert_eq!(c.regions.len(), 1);
    assert_eq!(c.regions[0].name, "base");
    let perms = &c.regions[0].permutations;
    assert_eq!((perms[0].0.as_str(), perms[0].1.len()), ("default", 2));
    assert_eq!((perms[1].0.as_str(), perms[1].1.len()), ("broken", 1));
    assert_eq!(perms[1].1[0].0, 1, "the BSP is in its body's node");
    // The second cube names no material: the default, last.
    assert!(perms[0].1[1].1.surfaces.iter().all(|s| s.material == 2));
    assert_eq!(c.nodes, [("frame".to_owned(), -1, -1, -1, 1), ("arm".to_owned(), -1, 0, -1, -1)]);
}

#[test]
fn a_physics_model_with_no_regions_is_one_default_region() {
    let sh = Shapes { bodies: vec![(0, vec![cube_piece(0.0, -1)])], ..Default::default() };
    let (c, _, _) = to_collision(&sh).unwrap();
    assert_eq!(c.regions[0].name, "default");
    assert_eq!(c.regions[0].permutations[0].0, "default");
    assert_eq!(c.regions[0].permutations[0].1.len(), 1);
}

#[test]
fn a_shape_that_does_not_build_is_named_and_the_rest_kept() {
    let flat = Piece { points: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]], material: 0, flat: false };
    let sh = Shapes {
        materials: vec![("m".into(), "g".into())],
        bodies: vec![(0, vec![flat, cube_piece(0.0, 0)])],
        ..Default::default()
    };
    let (c, _, losses) = to_collision(&sh).unwrap();
    assert_eq!(c.regions[0].permutations[0].1.len(), 1);
    assert!(losses.iter().any(|l| l.contains("shape 0: left out") && l.contains("flat")), "{losses:?}");
}

#[test]
fn nothing_solid_is_refused() {
    let sh = Shapes { bodies: vec![(0, Vec::new())], ..Default::default() };
    assert!(to_collision(&sh).unwrap_err().to_string().contains("no solid shape"));
    let bad = Shapes { bodies: vec![(0, vec![cube_piece(0.0, 4)])], ..Default::default() };
    assert!(to_collision(&bad).unwrap_err().to_string().contains("material 4"));
}

// ---- reading a phmo ----------------------------------------------------------------

/// Tag memory: regions at addresses, zero everywhere else.
#[derive(Default)]
struct Mem(BTreeMap<u32, Vec<u8>>);

impl TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
        let mut out = vec![0u8; len];
        for (&at, bytes) in &self.0 {
            for (i, b) in bytes.iter().enumerate() {
                let a = at as usize + i;
                if a >= addr as usize && a < addr as usize + len {
                    out[a - addr as usize] = *b;
                }
            }
        }
        Ok(out)
    }
}

fn h3_child<'a>(d: &'a H3Def, name: &str) -> &'a H3Def {
    let i = d.index(name).unwrap_or_else(|| panic!("Halo 3 {} has no {name}", d.name));
    match &d.fields[i].kind {
        H3Kind::Block(e) => e,
        _ => panic!("Halo 3 {}.{name} is not a block", d.name),
    }
}

/// One struct's bytes, big-endian, written by field name.
struct Bytes<'a> {
    def: &'a H3Def,
    b: Vec<u8>,
}

impl<'a> Bytes<'a> {
    fn new(def: &'a H3Def) -> Self {
        Self { def, b: vec![0; def.size as usize] }
    }

    fn field(&self, name: &str) -> (usize, usize) {
        let i = self.def.index(name).unwrap_or_else(|| panic!("Halo 3 {} has no {name}", self.def.name));
        (self.def.fields[i].offset as usize, self.def.fields[i].size as usize)
    }

    fn int(&mut self, name: &str, v: i64) -> &mut Self {
        let (o, w) = self.field(name);
        let be = (v as u32).to_be_bytes();
        self.b[o..o + w].copy_from_slice(&be[4 - w..]);
        self
    }

    fn f32s(&mut self, name: &str, v: &[f32]) -> &mut Self {
        let (o, _) = self.field(name);
        for (k, x) in v.iter().enumerate() {
            self.b[o + 4 * k..o + 4 * k + 4].copy_from_slice(&x.to_be_bytes());
        }
        self
    }

    /// A block of `count` elements at `addr`.
    fn block(&mut self, name: &str, count: u32, addr: u32) -> &mut Self {
        let (o, _) = self.field(name);
        self.b[o..o + 4].copy_from_slice(&count.to_be_bytes());
        self.b[o + 4..o + 8].copy_from_slice(&addr.to_be_bytes());
        self
    }
}

const ROOT: u32 = 0x4000_0000;

/// A `phmo` of one rigid body on node 2 whose shape is a list of a square
/// pyramid (five vertices in two four-vectors), a box and a phantom whose
/// child is a second box; one material, one node, one region of one
/// permutation, one phantom type.
fn invented_phmo() -> Struct {
    let g = h3_map::def::group(FourCc::new("phmo").unwrap()).expect("a Halo 3 phmo definition");
    let d = &g.root;
    let mut mem = Mem::default();
    let at = |k: u32| ROOT + 0x1000 * k;
    let mut root = Bytes::new(d);
    root.block("materials", 1, at(1))
        .block("nodes", 1, at(2))
        .block("rigid_bodies", 1, at(3))
        .block("polyhedra", 1, at(4))
        .block("polyhedron_four_vectors", 2, at(5))
        .block("boxes", 2, at(6))
        .block("phantoms", 1, at(12))
        .block("phantom_types", 1, at(13))
        .block("lists", 1, at(7))
        .block("list_shapes", 3, at(8))
        .block("regions", 1, at(9));
    let mut m = Bytes::new(h3_child(d, "materials"));
    m.int("name", 3).int("global_material_name", 4);
    mem.0.insert(at(1), m.b);
    let mut n = Bytes::new(h3_child(d, "nodes"));
    n.int("name", 5).int("parent_index", -1).int("sibling_index", -1).int("child_index", -1);
    mem.0.insert(at(2), n.b);
    let mut b = Bytes::new(h3_child(d, "rigid_bodies"));
    b.int("node_index", 2).int("shape_type", shape_type::LIST).int("shape_index", 0);
    mem.0.insert(at(3), b.b);
    let mut p = Bytes::new(h3_child(d, "polyhedra"));
    p.int("material_index", 0).f32s("radius", &[0.02]).int("four_vectors_size", 2).int("number_of_vertices", 5);
    mem.0.insert(at(4), p.b);
    let fd = h3_child(d, "polyhedron_four_vectors");
    let mut fours = Vec::new();
    for (x, y, z) in [
        ([0.0, 1.0, 1.0, 0.0], [0.0, 0.0, 1.0, 1.0], [0.0; 4]),
        ([0.5; 4], [0.5; 4], [1.0; 4]),
    ] {
        let mut f = Bytes::new(fd);
        f.f32s("four_vectors_x", &x[..3]).f32s("w_four_vectors_x", &x[3..]);
        f.f32s("four_vectors_y", &y[..3]).f32s("w_four_vectors_y", &y[3..]);
        f.f32s("four_vectors_z", &z[..3]).f32s("w_four_vectors_z", &z[3..]);
        fours.extend(f.b);
    }
    mem.0.insert(at(5), fours);
    let mut x = Bytes::new(h3_child(d, "boxes"));
    x.int("material_index", -1)
        .f32s("radius", &[0.05])
        .f32s("half_extents", &[1.0, 2.0, 3.0])
        .f32s("rotation_i", &IDENTITY[0])
        .f32s("rotation_j", &IDENTITY[1])
        .f32s("rotation_k", &IDENTITY[2])
        .f32s("translation", &[10.0, 0.0, 0.0]);
    let mut y = Bytes::new(h3_child(d, "boxes"));
    y.int("material_index", 0)
        .int("phantom_type_index", 0)
        .f32s("half_extents", &[2.0, 2.0, 2.0])
        .f32s("rotation_i", &IDENTITY[0])
        .f32s("rotation_j", &IDENTITY[1])
        .f32s("rotation_k", &IDENTITY[2])
        .f32s("translation", &[0.0, 0.0, 5.0]);
    x.int("phantom_type_index", -1);
    x.b.extend(y.b);
    mem.0.insert(at(6), x.b);
    let mut ph = Bytes::new(h3_child(d, "phantoms"));
    ph.int("shape_type", shape_type::BOX).int("shape_index", 1);
    mem.0.insert(at(12), ph.b);
    let mut pt = Bytes::new(h3_child(d, "phantom_types"));
    pt.int("flags", 0b10 | 1 << 14 | 1 << 9 | 1 << 28)
        .int("minimum_size", 1)
        .int("maximum_size", 4)
        .int("marker_name", 6)
        .f32s("linear_dead_radius", &[0.5])
        .f32s("direction_acceleration", &[8.0])
        .f32s("direction_maximum_velocity", &[12.5])
        .f32s("orbit_acceleration", &[2.0])
        .f32s("alignment_acceleration", &[3.0]);
    mem.0.insert(at(13), pt.b);
    let mut l = Bytes::new(h3_child(d, "lists"));
    l.int("child_shapes_size", 3);
    mem.0.insert(at(7), l.b);
    let cd = h3_child(d, "list_shapes");
    let mut children = Vec::new();
    for (ty, i) in [(shape_type::POLYHEDRON, 0), (shape_type::BOX, 0), (shape_type::PHANTOM, 0)] {
        let mut c = Bytes::new(cd);
        c.int("shape_type", ty).int("shape_index", i);
        children.extend(c.b);
    }
    mem.0.insert(at(8), children);
    let rd = h3_child(d, "regions");
    let mut r = Bytes::new(rd);
    r.int("name", 7).block("permutations", 1, at(10));
    mem.0.insert(at(9), r.b);
    let pd = h3_child(rd, "permutations");
    let mut q = Bytes::new(pd);
    q.int("name", 8).block("rigid_bodies", 1, at(11));
    mem.0.insert(at(10), q.b);
    let mut i = Bytes::new(h3_child(pd, "rigid_bodies"));
    i.int("rigid_body_index", 0);
    mem.0.insert(at(11), i.b);
    mem.0.insert(ROOT, root.b);
    read_root(&mut mem, h3_map::TagId::new(0, 0), ROOT, g).unwrap().root
}

#[test]
fn a_phmo_s_list_reads_as_its_solid_children() {
    let s = invented_phmo();
    let sh = read_shapes(&s, &|v| format!("s{v}")).unwrap();
    assert_eq!(sh.materials, [("s3".to_owned(), "s4".to_owned())]);
    assert_eq!(sh.nodes, [("s5".to_owned(), -1, -1, -1)]);
    assert_eq!(sh.regions, [("s7".to_owned(), vec![("s8".to_owned(), vec![0])])]);
    assert_eq!(sh.bodies.len(), 1);
    let (node, pieces) = &sh.bodies[0];
    assert_eq!(*node, 2);
    assert_eq!(pieces.len(), 2, "the phantom is not a piece");
    // The four-vectors hold x, y, z of four vertices each; the padding past
    // the fifth vertex is dropped.
    // Its convex radius (0.02) is laid on the hull: the base face's corners
    // are 0.02 below the vertices' plane, the hull reaches 0.02 past each side.
    let low = pieces[0].points.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
    assert!((low + 0.02).abs() < 1e-5, "{low}");
    let left = pieces[0].points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    assert!(left < -0.01, "{left}");
    assert_eq!(super::inflate(&[[0.0; 3]; 3], 0.5), None, "no hull, no inflation");
    assert_eq!(super::inflate(&[[1.0, 2.0, 3.0]], 0.0), Some(vec![[1.0, 2.0, 3.0]]));
    assert_eq!(pieces[0].material, 0);
    assert_eq!(pieces[1].points, box_points([1.0, 2.0, 3.0], &IDENTITY, [10.0, 0.0, 0.0]));
    assert_eq!(pieces[1].material, -1);
    assert!(!sh.losses.iter().any(|l| l.contains("convex radius")), "a box's radius is inside its extents: {:?}", sh.losses);
    assert!(!sh.losses.iter().any(|l| l.contains("phantom")), "a phantom is a volume, not a loss: {:?}", sh.losses);
    // The phantom's box stays separate and keeps its material for the force lookup.
    assert_eq!(sh.phantoms.len(), 1);
    assert_eq!(sh.phantoms[0].node, 2);
    assert_eq!(sh.phantoms[0].pieces[0].material, 0);
    assert_eq!(sh.phantoms[0].pieces.len(), 1);
    assert_eq!(sh.phantoms[0].pieces[0].points, box_points([2.0, 2.0, 2.0], &IDENTITY, [0.0, 0.0, 5.0]));
    assert_eq!(sh.material_phantoms, [0]);
    let t = &sh.phantom_types[0];
    assert_eq!(t.flags, 0b10 | 1 << 14 | 1 << 9 | 1 << 28);
    assert_eq!((t.sizes, t.marker.as_str()), ([1, 4], "s6"));
    assert_eq!((t.direction, t.orbit, t.linear_dead_radius), ((8.0, 12.5), (2.0, 0.0), 0.5));
    assert_eq!(t.alignment, [0.0, 3.0, 0.0]);
    let (c, _, _) = to_collision(&sh).unwrap();
    let bsps = &c.regions[0].permutations[0].1;
    assert_eq!(bsps.len(), 2);
    assert!(bsps.iter().all(|(n, _)| *n == 2));
    // The pyramid: a square base and four sides, with bevels where its
    // convex radius rounds the edges (`physics_shapes::inflate`).
    assert!(bsps[0].1.surfaces.len() >= 5, "{}", bsps[0].1.surfaces.len());
}

#[test]
fn shape_runs_that_do_not_add_up_are_refused() {
    let tables = Tables { lists: vec![vec![(shape_type::LIST, 0)]], ..Default::default() };
    let mut out = Vec::new();
    let e = tables.shape(shape_type::LIST, 0, 0, &mut out, &mut Notes::default()).unwrap_err();
    assert!(e.to_string().contains("nest"), "{e}");
    let e = tables.shape(shape_type::BOX, 3, 0, &mut out, &mut Notes::default()).unwrap_err();
    assert!(e.to_string().contains("box 3 of 0"), "{e}");
    let e = tables.shape(9, 0, 0, &mut out, &mut Notes::default()).unwrap_err();
    assert!(e.to_string().contains("shape type 9"), "{e}");
}

// ---- the disc ------------------------------------------------------------------

/// Guardian's objects whose `hlmt` names a physics model and no collision
/// model (the man cannons, the lift, the holograms): each `phmo` reads,
/// every piece lies within three times the object's bounding reach of its
/// node (the `phmo`'s units are the `coll`'s, world units), and every BSP
/// built passes the compiler's acceptance.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_physics_only_objects_build_collision_inside_their_bounds() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let mut seen = 0;
    for group in ["bloc", "mach", "scen"] {
        for id in set.main.tags_of_group(FourCc::new(group).unwrap()) {
            let what = set.main.tag_name(id).unwrap_or("").to_owned();
            // An invisible area marker (`multi\box_*`) is a rule volume far
            // larger than its bounding sphere, and is never placed.
            if crate::scenario::area_marker(what.rsplit('\\').next().unwrap_or("")).is_some() {
                continue;
            }
            let bytes = set.main.read_tag(id).unwrap();
            let Ok(h) = crate::objects::Header::read(&bytes, &what) else { continue };
            let Some(hlmt) = h.model else { continue };
            let refs = crate::objects::ModelRefs::read(&set.main.read_tag(hlmt).unwrap(), &what).unwrap();
            let (None, Some(p)) = (refs.collision, refs.physics) else { continue };
            let tag = set.main.read_typed(p).unwrap();
            let main = &set.main;
            let sh = read_shapes(&tag.root, &|v| main.string_id(v).unwrap_or("").to_owned())
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            let o = h.bounding_offset;
            let reach = h.bounding_radius + (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt();
            for (_, pieces) in &sh.bodies {
                for piece in pieces {
                    for q in &piece.points {
                        let d = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
                        assert!(d <= 3.0 * reach + 0.1, "{what}: a piece point {q:?} is {d} out, the object reaches {reach}");
                    }
                }
            }
            match to_collision(&sh) {
                Ok((c, _, losses)) => {
                    let mut bsps = 0;
                    for g in &c.regions {
                        for (_, list) in &g.permutations {
                            for (_, b) in list {
                                assert_eq!(collision_build::verify::check(b, c.materials.len()), Vec::<String>::new(), "{what}");
                                bsps += 1;
                            }
                        }
                    }
                    eprintln!("{what}.{group}: {bsps} BSPs; {losses:?}");
                }
                Err(e) => eprintln!("{what}.{group}: no collision: {e}"),
            }
            seen += 1;
        }
    }
    assert!(seen > 0, "Guardian has objects whose shape is only in their physics model");
}

#[test]
fn a_plant_without_a_trunk_is_a_bush() {
    let (leaf, stem, root, block) = ((0, 0), (2, 1), (5, 4), (2, 2));
    let fern = [leaf, leaf, leaf, leaf, stem, root];
    assert!(is_bush(PLANT, 9, &fern));
    assert!(!is_bush(0, 9, &fern), "only what the model calls a plant");
    assert!(is_bush(PLANT, 6, &[block, block, block, stem, root]));
    let pine = [leaf, leaf, leaf, leaf, stem, stem, (0, 1), (0, 1), root];
    assert!(!is_bush(PLANT, 9, &pine));
    assert!(is_bush(PLANT, 0, &[stem, stem, stem, stem, (5, 1)]), "a vine hangs on no spring");
}
