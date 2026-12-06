//! Offline view of a converted Halo 3 level's render geometry
//! (docs/games/h3/geometry.md, "Checking the render geometry").
//!
//! ```sh
//! cargo run --release -p h3_convert --example h3_geometry_view -- <out dir> [cluster] [placement]
//! ```
//!
//! Reads Guardian from `$H3_ISO` (default `disc/halo3.iso`) and Halo 2's
//! global materials from `$H2_DISC` (default `disc/halo2.iso`), converts
//! BSP 0 and draws, top-down and from the side, with a CPU rasteriser into
//! PNGs under `<out dir>`:
//!
//! - `cluster<c>-a-collision`, `-b-h3-render`, `-c-written`: the cluster's
//!   structure collision, its Halo 3 mesh decoded with the placements baked
//!   into it, and the written `sbsp` section read back through the game's
//!   section reader ([`h3_convert::readback::cluster_section`]);
//! - `placement<p>-a-collision`, `-b-h3-render`: one placement's definition
//!   collision and its decoded render mesh, both moved by the placement.
//!
//! The two of each pair should show the same shapes.

use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};

use h3_convert::geometry::{self, Compression, MeshDef};
use h3_convert::readback::{Triangle, cluster_section, collision_triangles};
use h3_convert::structure::{self, Placement};

fn disc(var: &str, name: &str) -> PathBuf {
    if let Some(p) = std::env::var_os(var) {
        return p.into();
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    [here.join("../../../disc").join(name), here.join("../../../../../../disc").join(name)]
        .into_iter()
        .find(|p| p.exists())
        .unwrap_or_else(|| panic!("no {name}: set {var}"))
}

fn halo2_globals() -> Vec<String> {
    let path = disc("H2_DISC", "halo2.iso");
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(path).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.rsplit(['/', '\\']).next().is_some_and(|f| f.eq_ignore_ascii_case("beavercreek.map")))
        .expect("beavercreek.map");
    let bytes = iso.read(&e).unwrap();
    let mut map = map::Map::from_reader(Cursor::new(bytes)).unwrap();
    let meta = tags::object::Metadata::read(&mut map).unwrap();
    h1_convert::materials::global_materials(&mut map, &meta).unwrap()
}

/// An orthographic view: image x and y are world axes `axes[0]` and
/// `axes[1]`; depth is `axes[2]`, nearer larger.
struct View {
    axes: [usize; 3],
    lo: [f32; 2],
    scale: f32,
    size: usize,
}

impl View {
    fn fit(b: [f32; 6], axes: [usize; 3], size: usize) -> View {
        let (x0, x1) = (b[2 * axes[0]], b[2 * axes[0] + 1]);
        let (y0, y1) = (b[2 * axes[1]], b[2 * axes[1] + 1]);
        let span = (x1 - x0).max(y1 - y0).max(1e-3) * 1.04;
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        View { axes, lo: [cx - span / 2.0, cy - span / 2.0], scale: size as f32 / span, size }
    }

    fn project(&self, p: [f32; 3]) -> [f32; 3] {
        [
            (p[self.axes[0]] - self.lo[0]) * self.scale,
            self.size as f32 - (p[self.axes[1]] - self.lo[1]) * self.scale,
            p[self.axes[2]],
        ]
    }
}

fn edge(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Flat-shaded, depth-tested triangles of each layer in its tint.
fn draw(path: &Path, v: &View, layers: &[(&[Triangle], [f32; 3])]) {
    let n = v.size;
    let mut rgb = vec![[24u8, 24, 32]; n * n];
    let mut depth = vec![f32::NEG_INFINITY; n * n];
    for (tris, tint) in layers {
        for t in *tris {
            let (u, w) = (sub(t[1], t[0]), sub(t[2], t[0]));
            let nrm = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
            let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2]).sqrt().max(1e-12);
            let lit = 0.25 + 0.75 * ((0.4 * nrm[0] + 0.3 * nrm[1] + 0.866 * nrm[2]) / len).abs();
            let colour = tint.map(|c| (c * lit * 255.0).clamp(0.0, 255.0) as u8);
            let p = t.map(|q| v.project(q));
            let area = edge(p[0], p[1], p[2]);
            if area.abs() < 1e-12 {
                continue;
            }
            let lo = |a: usize| p.iter().map(|q| q[a]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
            let hi = |a: usize| (p.iter().map(|q| q[a]).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(n - 1);
            for y in lo(1)..=hi(1) {
                for x in lo(0)..=hi(0) {
                    let q = [x as f32 + 0.5, y as f32 + 0.5, 0.0];
                    let b = [edge(p[1], p[2], q) / area, edge(p[2], p[0], q) / area, edge(p[0], p[1], q) / area];
                    if b.iter().any(|&c| c < 0.0) {
                        continue;
                    }
                    let z = b[0] * p[0][2] + b[1] * p[1][2] + b[2] * p[2][2];
                    let i = y * n + x;
                    if z > depth[i] {
                        depth[i] = z;
                        rgb[i] = colour;
                    }
                }
            }
        }
    }
    let f = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), n as u32, n as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&rgb.concat()).unwrap();
    println!("wrote {}", path.display());
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Draws `layers` top-down and from the side (looking along +y) into
/// `<out>/<name>-top.png` and `-side.png`, framed on `frame`.
fn render(out: &Path, name: &str, frame: [f32; 6], layers: &[(&[Triangle], [f32; 3])]) {
    draw(&out.join(format!("{name}-top.png")), &View::fit(frame, [0, 1, 2], 1024), layers);
    // The side view's depth is -y: flip y so nearer is larger.
    let flipped: Vec<(Vec<Triangle>, [f32; 3])> =
        layers.iter().map(|(ts, c)| (ts.iter().map(|t| t.map(|p| [p[0], -p[1], p[2]])).collect(), *c)).collect();
    let side: Vec<(&[Triangle], [f32; 3])> = flipped.iter().map(|(t, c)| (t.as_slice(), *c)).collect();
    let frame = [frame[0], frame[1], -frame[3], -frame[2], frame[4], frame[5]];
    draw(&out.join(format!("{name}-side.png")), &View::fit(frame, [0, 2, 1], 1024), &side);
}

fn mesh_triangles(m: &geometry::Mesh, place: Option<&Placement>) -> Vec<Triangle> {
    let pos: Vec<[f32; 3]> = m.vertices.iter().map(|v| place.map_or(v.position, |pl| pl.point(v.position))).collect();
    m.parts.iter().flat_map(|p| p.triangles.iter().map(|t| t.map(|i| pos[i as usize]))).collect()
}

fn bounds(ts: &[Triangle]) -> [f32; 6] {
    h1_convert::structure::bounds(ts.iter().flat_map(|t| t.iter().copied()))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(args.get(1).expect("usage: h3_geometry_view <out dir> [cluster] [placement]"));
    std::fs::create_dir_all(&out).unwrap();
    let cluster: usize = args.get(2).map_or(1, |s| s.parse().unwrap());
    let want_place: Option<usize> = args.get(3).map(|s| s.parse().unwrap());

    let iso = disc("H3_ISO", "halo3.iso");
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&iso).map(BufReader::new), "guardian").unwrap();
    let c = structure::convert(&mut set, 0, "halo3\\").unwrap();
    let fourcc = |s| h3_map::FourCc::new(s).unwrap();
    let sbsp_id = set.main.singleton(fourcc("sbsp")).unwrap();
    let sbsp = set.main.read_typed(sbsp_id).unwrap();
    let light_id = set.main.singleton(fourcc("sLdT")).unwrap();
    let light = set.main.read_typed(light_id).unwrap();
    let lit = &light.root.block("lightmap_bsp_s").unwrap()[0];
    let zone = set.main.zone().unwrap();
    let play = set.main.play().unwrap();
    let geo = set.read_resource(&zone, &play, (lit.int("zone_asset_datum").unwrap() as u32 & 0xffff) as usize).unwrap();
    let buffers = geometry::read_buffers(&geo).unwrap();
    let meshes: Vec<MeshDef> = lit.block("meshes").unwrap().iter().map(|m| MeshDef::from_tag(m).unwrap()).collect();
    let compression: Vec<Compression> =
        lit.block("compression_info").unwrap().iter().map(|k| Compression::from_tag(k).unwrap()).collect();
    let source_scale = |i: usize| sbsp.root.block("instanced_geometry_instances").unwrap()[i].float("scale").unwrap();
    // A placement's render mesh in the world, at its source scale (a
    // collidable scaled placement is written with scale 1 and a scaled
    // definition copy).
    let placed = |i: usize| -> Vec<Triangle> {
        let p = &c.placements[i];
        let mesh = c.definitions[p.definition as usize].mesh;
        let Some(d) = c.definitions.iter().find(|d| d.mesh == mesh && mesh >= 0) else { return Vec::new() };
        let m = geometry::decode_mesh(&buffers, &meshes[mesh as usize], Some(&compression[d.compression as usize]), None)
            .unwrap();
        mesh_triangles(&m, Some(&Placement { scale: source_scale(i), ..*p }))
    };

    // The cluster.
    let cl = &sbsp.root.block("clusters").unwrap()[cluster];
    let f = |n: &str| cl.floats(n).unwrap().to_vec();
    let (x, y, z) = (f("bounds_x"), f("bounds_y"), f("bounds_z"));
    let cbox = [x[0], x[1], y[0], y[1], z[0], z[1]];
    let inside = |t: &Triangle| t.iter().all(|p| (0..3).all(|a| p[a] >= cbox[2 * a] - 0.5 && p[a] <= cbox[2 * a + 1] + 0.5));
    let coll: Vec<Triangle> = collision_triangles(&c.collision).into_iter().filter(inside).collect();
    let mi = cl.int("mesh_index").unwrap();
    let mut h3 = mesh_triangles(&geometry::decode_mesh(&buffers, &meshes[mi as usize], None, None).unwrap(), None);
    for piece in &c.pieces {
        if let structure::Source::Instance(p) = piece.source
            && usize::from(piece.cluster) == cluster
        {
            h3.extend(placed(p));
        }
    }
    let w = c.written(&halo2_globals()).unwrap();
    let mut written: Vec<Triangle> =
        cluster_section(&w, cluster).unwrap().into_iter().flat_map(|p| p.triangles).collect();
    // The cluster's spill clusters hold the rest of its triangles.
    for (k, &parent) in c.spill_parents.iter().enumerate() {
        if usize::from(parent) == cluster {
            written.extend(cluster_section(&w, c.source_clusters + k).unwrap().into_iter().flat_map(|p| p.triangles));
        }
    }
    println!("cluster {cluster}: {} Halo 3 triangles, {} written", h3.len(), written.len());
    let frame = bounds(&h3);
    render(&out, &format!("cluster{cluster}-a-collision"), frame, &[(coll.as_slice(), [0.6, 0.8, 1.0])]);
    render(&out, &format!("cluster{cluster}-b-h3-render"), frame, &[(h3.as_slice(), [1.0, 0.85, 0.6])]);
    render(&out, &format!("cluster{cluster}-c-written"), frame, &[(written.as_slice(), [1.0, 0.6, 0.9])]);

    // One placement.
    let pi = want_place.unwrap_or_else(|| {
        (0..c.placements.len())
            .filter(|&i| c.definitions[c.placements[i].definition as usize].mesh >= 0)
            .max_by_key(|&i| c.definitions[c.placements[i].definition as usize].collision.surfaces.len().min(1500))
            .unwrap()
    });
    let p = c.placements[pi];
    let d = &c.definitions[p.definition as usize];
    let render_tris = placed(pi);
    let coll: Vec<Triangle> =
        collision_triangles(&d.collision).into_iter().map(|t| t.map(|q| p.point(q))).collect();
    println!("placement {pi}: {} render, {} collision triangles", render_tris.len(), coll.len());
    let frame = bounds(&coll);
    render(&out, &format!("placement{pi}-a-collision"), frame, &[(coll.as_slice(), [0.6, 0.8, 1.0])]);
    render(&out, &format!("placement{pi}-b-h3-render"), frame, &[(render_tris.as_slice(), [0.6, 1.0, 0.6])]);
}
