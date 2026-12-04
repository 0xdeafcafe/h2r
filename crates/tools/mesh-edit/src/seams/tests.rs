//! Seam analysis over invented soups: a mesh with one of each defect gives
//! exactly those findings.
use super::*;

#[derive(Default)]
struct Build {
    positions: Vec<Vec3>,
    corners: Vec<Corner>,
    triangles: Vec<[u32; 3]>,
    /// The next lightmap patch: each patch is a point `0.01` from the last.
    patch: u32,
}

impl Build {
    fn lm(&mut self) -> Vec2 {
        self.patch += 1;
        [self.patch as f32 * 0.01, 0.0]
    }

    fn v(&mut self, p: Vec3, normal: Vec3, lightmap: Vec2) -> u32 {
        self.positions.push(p);
        self.corners.push(Corner { normal, lightmap, ..Corner::default() });
        self.positions.len() as u32 - 1
    }

    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.triangles.push([a, b, c]);
    }

    /// Three vertices of one flat patch: a triangle alone in its chart.
    fn alone(&mut self, p: [Vec3; 3]) -> u32 {
        let lm = self.lm();
        let v = p.map(|p| self.v(p, [0.0; 3], lm));
        self.tri(v[0], v[1], v[2]);
        self.triangles.len() as u32 - 1
    }

    /// A closed, welded cube of side 1 at `at`, in one chart; `skip` leaves
    /// that one of its twelve triangles out.
    fn cube(&mut self, at: Vec3, skip: Option<usize>) {
        let lm = self.lm();
        let v: Vec<u32> = (0..8)
            .map(|i| {
                let p = [at[0] + (i & 1) as f32, at[1] + ((i >> 1) & 1) as f32, at[2] + ((i >> 2) & 1) as f32];
                self.v(p, [0.0; 3], lm)
            })
            .collect();
        let quads = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        let mut n = 0;
        for q in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                if skip != Some(n) {
                    self.tri(v[t[0]], v[t[1]], v[t[2]]);
                }
                n += 1;
            }
        }
    }

    fn soup(&self) -> Soup<'_> {
        Soup { positions: &self.positions, corners: &self.corners, triangles: &self.triangles, groups: &[] }
    }
}

fn kinds(found: &[Finding], of: Kind) -> usize {
    found.iter().filter(|f| f.kind == of).count()
}

/// Findings whose point is within 1 of `at`.
fn near(found: &[Finding], at: Vec3) -> Vec<&Finding> {
    found.iter().filter(|f| math::length(math::sub(f.at, at)) < 2.5).collect()
}

fn at(x: f32) -> Vec3 {
    [x, 0.0, 0.0]
}

/// The whole mesh: two cubes far out so no island is on the bounding box,
/// then one island of each defect.
fn mesh() -> Build {
    let mut b = Build::default();
    b.cube([-1000.0, -1000.0, -1000.0], None);
    b.cube([1000.0, 1000.0, 1000.0], None);
    // open_edge: a cube without one triangle
    b.cube([10.0, 0.0, 0.0], Some(4));
    // t_junction: a vertex of two triangles on the long edge of a third
    let lm = b.lm();
    let a = [b.v([20.0, 0.0, 0.0], [0.0; 3], lm), b.v([22.0, 0.0, 0.0], [0.0; 3], lm), b.v([21.0, 1.0, 0.0], [0.0; 3], lm)];
    b.tri(a[0], a[1], a[2]);
    b.alone([[20.0, 0.0, 0.0], [21.0, 0.0, 0.0], [20.0, -1.0, 0.0]]);
    b.alone([[21.0, 0.0, 0.0], [22.0, 0.0, 0.0], [21.0, -1.0, 0.0]]);
    // crack: two edges 0.01 apart
    b.alone([[30.0, 0.0, 0.0], [31.0, 0.0, 0.0], [30.0, 1.0, 0.0]]);
    b.alone([[30.0, 0.0, 0.01], [31.0, 0.0, 0.01], [30.0, -1.0, 0.01]]);
    // normal_split: coplanar triangles whose coincident corners lean apart
    let lm = b.lm();
    let flat = [0.0, 0.0, 1.0];
    let lean = [0.64, 0.0, 0.77];
    let (p, q, r, s) = ([40.0, 0.0, 0.0], [41.0, 0.0, 0.0], [40.0, 1.0, 0.0], [41.0, 1.0, 0.0]);
    let t1 = [b.v(p, flat, lm), b.v(q, flat, lm), b.v(r, flat, lm)];
    let t2 = [b.v(q, lean, lm), b.v(s, lean, lm), b.v(r, lean, lm)];
    b.tri(t1[0], t1[1], t1[2]);
    b.tri(t2[0], t2[1], t2[2]);
    // lightmap_seam: the same, normals alike and the second chart apart
    let (lm1, lm2) = (b.lm(), [b.patch as f32 * 0.01 + 0.2, 0.0]);
    let (p, q, r, s) = ([50.0, 0.0, 0.0], [51.0, 0.0, 0.0], [50.0, 1.0, 0.0], [51.0, 1.0, 0.0]);
    let t1 = [b.v(p, flat, lm1), b.v(q, flat, lm1), b.v(r, flat, lm1)];
    let t2 = [b.v(q, flat, lm2), b.v(s, flat, lm2), b.v(r, flat, lm2)];
    b.tri(t1[0], t1[1], t1[2]);
    b.tri(t2[0], t2[1], t2[2]);
    // lightmap_bleed: two far apart faces whose charts are 0.002 apart
    let lm1 = b.lm();
    let lm2 = [lm1[0] + 0.002, 0.0];
    let t1 = [[60.0, 0.0, 0.0], [61.0, 0.0, 0.0], [60.0, 1.0, 0.0]].map(|p| b.v(p, [0.0; 3], lm1));
    let t2 = [[70.0, 0.0, 0.0], [71.0, 0.0, 0.0], [70.0, 1.0, 0.0]].map(|p| b.v(p, [0.0; 3], lm2));
    b.tri(t1[0], t1[1], t1[2]);
    b.tri(t2[0], t2[1], t2[2]);
    b.patch += 1;
    // degenerate: three points on a line
    let lm = b.lm();
    let t = [[80.0, 0.0, 0.0], [81.0, 0.0, 0.0], [82.0, 0.0, 0.0]].map(|p| b.v(p, [0.0; 3], lm));
    b.tri(t[0], t[1], t[2]);
    b
}

#[test]
fn a_mesh_with_one_of_each_defect_yields_exactly_those_findings() {
    let b = mesh();
    let found = analyse(&b.soup(), &Tolerances::default());
    let tol = |k: Kind| kinds(&found, k);
    assert_eq!(tol(Kind::TJunction), 1, "{found:#?}");
    assert_eq!(tol(Kind::Crack), 1);
    assert_eq!(tol(Kind::NormalSplit), 1);
    assert_eq!(tol(Kind::LightmapSeam), 1);
    assert_eq!(tol(Kind::LightmapBleed), 1);
    assert_eq!(tol(Kind::Degenerate), 1);
    assert_eq!(tol(Kind::InstanceGap), 0, "that one needs a host");
    // Each defect is where it was made.
    let only = |x: f32, k: Kind| {
        let here = near(&found, at(x + 0.5));
        here.iter().filter(|f| f.kind == k).count()
    };
    assert_eq!(only(20.0, Kind::TJunction), 1);
    assert_eq!(only(30.0, Kind::Crack), 1);
    assert_eq!(only(40.0, Kind::NormalSplit), 1);
    assert_eq!(only(50.0, Kind::LightmapSeam), 1);
    assert_eq!(only(80.0, Kind::Degenerate), 1);
    // The open edges are the open island's three, and the sheets' own free
    // edges; the closed cubes, the defect-free joints and the degenerate
    // line have none.
    let open: Vec<&Finding> = found.iter().filter(|f| f.kind == Kind::OpenEdge).collect();
    assert_eq!(near(&found, at(10.5)).iter().filter(|f| f.kind == Kind::OpenEdge).count(), 3);
    assert!(open.iter().all(|f| f.at[0].abs() < 500.0), "a closed anchor cube has an open edge");
    assert!(open.iter().all(|f| !(79.0..83.0).contains(&f.at[0])));
}

#[test]
fn a_closed_cube_has_no_findings() {
    let mut b = Build::default();
    b.cube([0.0, 0.0, 0.0], None);
    b.cube([5.0, 5.0, 5.0], None);
    assert_eq!(analyse(&b.soup(), &Tolerances::default()), []);
}

#[test]
fn the_edge_of_the_whole_level_is_not_an_open_edge() {
    let mut b = Build::default();
    // One floor triangle: every edge is on the bounding box's floor.
    b.alone([[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]]);
    assert_eq!(analyse(&b.soup(), &Tolerances::default()), []);
    // Raise one corner and its two free edges leave the box's faces.
    let mut b = Build::default();
    b.alone([[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 4.0]]);
    let found = analyse(&b.soup(), &Tolerances::default());
    assert_eq!(kinds(&found, Kind::OpenEdge), 1, "{found:#?}");
    assert_eq!(found[0].edge, Some([[4.0, 0.0, 0.0], [0.0, 4.0, 4.0]]));
}

#[test]
fn a_face_reports_what_lies_across_each_edge() {
    let b = mesh();
    let soup = b.soup();
    // The split island: triangles 18 and 19 are the coincident pair.
    let t1 = soup.triangles.iter().position(|t| soup.pos(t[0]) == [40.0, 0.0, 0.0]).unwrap() as u32;
    let n = neighbours(&soup, t1, &Tolerances::default());
    // Edge 1 runs q to r, which the second triangle holds in other vertices.
    assert_eq!(n[1].shared, Shared::Coincident);
    assert_eq!(n[1].triangle, Some(t1 + 1));
    assert!(n[1].normal_angle < 1e-3);
    assert_eq!((n[0].shared, n[0].triangle), (Shared::None, None));
    // A cube's faces are welded.
    let cube = soup.triangles.iter().position(|t| soup.pos(t[0]) == [-1000.0; 3]).unwrap() as u32;
    let n = neighbours(&soup, cube, &Tolerances::default());
    assert!(n.iter().all(|n| n.shared == Shared::Welded && n.triangle.is_some()));
    let f = face(&soup, t1);
    assert!((f.area - 0.5).abs() < 1e-6 && f.face_normal == [0.0, 0.0, 1.0]);
}

#[test]
fn a_triangle_is_found_by_its_vertices_in_any_order_and_by_its_place_in_a_part() {
    let mut b = Build::default();
    b.alone([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    b.alone([[5.0; 3], [6.0, 5.0, 5.0], [5.0, 6.0, 5.0]]);
    let groups = [0u16, 1];
    let soup = Soup { groups: &groups, ..b.soup() };
    assert_eq!(soup.find_by_vertices([5, 3, 4]), Some(1));
    assert_eq!(soup.find_by_vertices([0, 1, 3]), None);
    assert_eq!((soup.nth_in_part(1, 0), soup.index_in_part(1)), (Some(1), 0));
    assert_eq!(soup.nth_in_part(1, 1), None);
}

#[test]
fn a_placed_edge_on_the_host_that_meets_no_vertex_is_a_gap() {
    let mut host = Build::default();
    host.alone([[0.0; 3], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]]);
    let mut placed = Build::default();
    placed.alone([[2.0, 2.0, 0.0], [4.0, 2.0, 0.0], [3.0, 2.0, 1.0]]);
    let found = instance_gaps(&host.soup(), &placed.soup(), &Tolerances::default());
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].kind, Kind::InstanceGap);
    assert_eq!(found[0].edge, Some([[2.0, 2.0, 0.0], [4.0, 2.0, 0.0]]));
    // Meeting a host vertex is a joint.
    let mut touching = Build::default();
    touching.alone([[0.0; 3], [2.0, 0.0, 0.0], [1.0, 0.0, 1.0]]);
    assert_eq!(instance_gaps(&host.soup(), &touching.soup(), &Tolerances::default()), []);
}
