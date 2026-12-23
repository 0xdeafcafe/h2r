//! One BSP of the disc as the GPU lightmap bake's inputs
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "The layout"
//! and "Where the sun is"): the `light_bake::receivers` mesh of every
//! lightmapped triangle, the pages' sizes, and the sky lights that light
//! the BSP as `light_bake::sun` inputs.
//!
//! The pages, their triangles, `1f` lightmap coordinates and charts are
//! the ones `gi_receivers` reads (so a page index means the same in both);
//! a page's retail identity is its render info's image and palette, which
//! is `native_render::world::LightmapKey`. Geometry lit per vertex has no
//! page: it is counted apart and stays per vertex.
//!
//! Each vertex carries the structure's vertex normal (the renderer's
//! tangent-frame decode, read by `solver::input`); a triangle with none, or
//! whose normals face away from its winding, carries the winding normal.
//! The tangent follows the lightmap's `u` axis, made perpendicular to the
//! vertex's normal.
use super::receivers::{Mesh, MeshTri, Vertex};
use super::{V3, cross, dot, scale, sub, unit};
use crate::lighting::Cache;
use crate::lighting::solver::{self, gi_inputs};
use anyhow::{Context, Result};
use assets::ResourceFiles;
use map::TagId;
use scenario_edit::scene::sun_direction;
use std::collections::BTreeSet;
use tags::structure::StructureRender;

/// A page of the receivers' mesh.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::lighting) struct PageInfo {
    /// The page's number in the mesh ([`MeshTri::page`]).
    pub index: u32,
    /// The retail render info's image and palette (`None`: a colour page).
    pub image: u32,
    pub palette: Option<u32>,
    pub size: [u32; 2],
    pub triangles: usize,
    pub charts: usize,
    /// Texels the triangles' UV area covers.
    pub texels: f64,
    /// The smallest texel rectangle `[x0, y0, x1, y1]` (half open, whole
    /// texels) that holds every triangle; `None` when none is left.
    pub rect: Option<[u32; 4]>,
    /// The triangles' area in world units squared. With `texels` it gives
    /// the page's texel size ([`PageInfo::texel_world`]).
    pub world_area: f64,
}

impl PageInfo {
    /// The side of a texel in world units, from the triangles' world area
    /// over their texel area; `None` for a page with no area.
    pub fn texel_world(&self) -> Option<f64> {
        (self.texels > 0.0 && self.world_area > 0.0).then(|| (self.world_area / self.texels).sqrt())
    }

    /// Texels in [`PageInfo::rect`].
    pub fn rect_texels(&self) -> u64 {
        self.rect
            .map_or(0, |r| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1]))
    }
}

/// One sky light that lights the BSP, as `light_bake::sun` takes it.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::lighting) struct SunInput {
    pub sky_index: usize,
    /// The light's index within its sky.
    pub within: usize,
    pub sky: String,
    /// Radians, as authored.
    pub yaw: f32,
    pub pitch: f32,
    /// Unit, towards the sun, above the horizon.
    pub direction: V3,
    /// The light's colour times its power.
    pub colour: V3,
    /// Radians; the disc size is a recipe field, not this.
    pub cutoff_angle: f32,
    /// Clusters whose lighting sky is this one.
    pub clusters: usize,
}

pub(in crate::lighting) struct ReceiversInput {
    pub mesh: Mesh,
    pub pages: Vec<PageInfo>,
    pub suns: Vec<SunInput>,
    /// Runs lit per vertex, with the vertices that are receivers.
    pub per_vertex: Vec<(String, usize)>,
    /// Triangles left out for having no area in the world or on the page.
    pub degenerate: usize,
    pub warnings: Vec<String>,
}

/// The texel `uv` falls in on a page of `size`, `None` outside the page.
/// The page's far edge belongs to its last texel. The bake's later stages
/// read it; only the tests do yet.
#[allow(dead_code)]
pub(in crate::lighting) fn uv_to_texel(uv: [f32; 2], size: [u32; 2]) -> Option<[u32; 2]> {
    let at = |t: f32, n: u32| {
        (t.is_finite() && (0.0..=1.0).contains(&t) && n > 0)
            .then(|| ((t * n as f32).floor() as u32).min(n - 1))
    };
    Some([at(uv[0], size[0])?, at(uv[1], size[1])?])
}

/// The tangent and the bitangent's sign for a triangle: `tangent` is the
/// world direction of increasing `u`, made perpendicular to `normal`;
/// `bitangent = cross(normal, tangent) * w` points along increasing `v`.
/// `None` when the UVs have no area.
pub(in crate::lighting) fn tangent_frame(
    p: [V3; 3],
    uv: [[f32; 2]; 3],
    normal: V3,
) -> Option<[f32; 4]> {
    let (e1, e2) = (sub(p[1], p[0]), sub(p[2], p[0]));
    let (a, b) = (
        [uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]],
        [uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]],
    );
    let det = a[0] * b[1] - a[1] * b[0];
    if !(det.abs() > 1e-20 && det.is_finite()) {
        return None;
    }
    let along = |c: [f32; 2]| {
        // The world vector whose UV change is `c`.
        let w1 = (c[0] * b[1] - c[1] * b[0]) / det;
        let w2 = (a[0] * c[1] - a[1] * c[0]) / det;
        [
            e1[0] * w1 + e2[0] * w2,
            e1[1] * w1 + e2[1] * w2,
            e1[2] * w1 + e2[2] * w2,
        ]
    };
    let (du, dv) = (along([1.0, 0.0]), along([0.0, 1.0]));
    let t = unit(sub(du, scale(normal, dot(du, normal))))?;
    let w = if dot(cross(normal, t), dv) < 0.0 {
        -1.0
    } else {
        1.0
    };
    Some([t[0], t[1], t[2], w])
}

/// A page's mesh triangle from its disc triangle; `None` for a triangle
/// with no world area or no UV area. Each vertex takes the structure's
/// normal and the tangent frame built on it; the whole triangle takes its
/// winding normal when it has none or one faces away from the winding
/// (`flat` is then set, so the caller can count it).
fn mesh_tri(t: &gi_inputs::GiMeshTri, page: u32) -> Option<(MeshTri, bool)> {
    let n = unit(cross(
        sub(t.position[1], t.position[0]),
        sub(t.position[2], t.position[0]),
    ))?;
    let face = tangent_frame(t.position, t.uv, n)?;
    let smooth = t
        .normal
        .filter(|vn| vn.iter().all(|&v| dot(v, n) > 0.0));
    let v = |i: usize| {
        let normal = smooth.map_or(n, |vn| vn[i]);
        Vertex {
            position: t.position[i],
            normal,
            tangent: tangent_frame(t.position, t.uv, normal).unwrap_or(face),
            uv: t.uv[i],
        }
    };
    let tri = MeshTri {
        v: [v(0), v(1), v(2)],
        page,
        chart: t.chart,
    };
    Some((tri, smooth.is_none()))
}

/// A triangle's area in world units squared.
fn world_area(p: [[f32; 3]; 3]) -> f64 {
    let c = cross(sub(p[1], p[0]), sub(p[2], p[0])).map(f64::from);
    0.5 * (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
}

/// The texel rectangle of a page of `size` that holds the UVs of `uvs`
/// (half open, clamped to the page), or `None` for no UVs.
fn uv_rect(uvs: &[[f32; 2]], size: [u32; 2]) -> Option<[u32; 4]> {
    let mut r: Option<[f32; 4]> = None;
    for uv in uvs {
        let (x, y) = (uv[0] * size[0] as f32, uv[1] * size[1] as f32);
        if !(x.is_finite() && y.is_finite()) {
            continue;
        }
        r = Some(match r {
            None => [x, y, x, y],
            Some(r) => [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)],
        });
    }
    r.map(|r| {
        let lo = |v: f32, n: u32| (v.floor().max(0.0) as u32).min(n.saturating_sub(1));
        let hi = |v: f32, n: u32| (v.ceil().max(0.0) as u32).min(n);
        let x0 = lo(r[0], size[0]);
        let y0 = lo(r[1], size[1]);
        [x0, y0, hi(r[2], size[0]).max(x0 + 1), hi(r[3], size[1]).max(y0 + 1)]
    })
}

/// A triangle's UV area in texels of a page of `size`.
fn texel_area(uv: [[f32; 2]; 3], size: [u32; 2]) -> f64 {
    let [p, q, r] = uv.map(|p| p.map(f64::from));
    0.5 * ((q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])).abs()
        * f64::from(size[0])
        * f64::from(size[1])
}

pub(in crate::lighting) fn load(
    map: &mut Cache,
    files: &mut ResourceFiles,
    bsp_index: usize,
    bsp: &StructureRender,
    ltmp: TagId,
) -> Result<ReceiversInput> {
    let charts = gi_inputs::load(map, files, bsp, ltmp)
        .with_context(|| format!("BSP {bsp_index} lightmap pages"))?;
    from_charts(map, bsp_index, bsp, &charts)
}

pub(super) fn from_charts(
    map: &mut Cache,
    bsp_index: usize,
    bsp: &StructureRender,
    charts: &gi_inputs::Charts,
) -> Result<ReceiversInput> {
    let input = gi_inputs::gi_mesh_input(charts);
    let mut warnings = input.warnings;
    let mut tris = Vec::new();
    let mut pages = Vec::new();
    let mut degenerate = 0;
    let mut winding = 0usize;
    for (index, page) in input.pages.iter().enumerate() {
        let size = [page.width, page.height];
        let mut charts = BTreeSet::new();
        let mut texels = 0.0;
        let mut taken = 0;
        let mut area = 0.0;
        let mut uvs: Vec<[f32; 2]> = Vec::new();
        for t in page.triangles {
            match mesh_tri(t, index as u32) {
                Some((m, flat)) => {
                    winding += usize::from(flat);
                    charts.insert(t.chart);
                    texels += texel_area(t.uv, size);
                    area += world_area(t.position);
                    uvs.extend(t.uv);
                    taken += 1;
                    tris.push(m);
                }
                None => degenerate += 1,
            }
        }
        pages.push(PageInfo {
            index: index as u32,
            image: page.image,
            palette: page.palette,
            size,
            triangles: taken,
            charts: charts.len(),
            texels,
            rect: uv_rect(&uvs, size),
            world_area: area,
        });
    }

    if winding > 0 {
        warnings.push(format!(
            "{winding} lightmapped triangles have no usable vertex normals; they take their winding normal"
        ));
    }
    let skies = solver::bsp_sky_lights(map, bsp, bsp_index)
        .with_context(|| format!("BSP {bsp_index} sky lights"))?;
    let mut suns = Vec::new();
    for light in &skies.lights {
        let name = format!(
            "{} sky {} light {}",
            light.name, light.sky_index, light.within
        );
        let Some(p) = &light.params else {
            warnings.push(format!("{name}: no parameters; not a sun"));
            continue;
        };
        if ![light.yaw, light.pitch, p.cutoff_angle, p.power]
            .iter()
            .chain(&p.color)
            .all(|x| x.is_finite())
        {
            warnings.push(format!("{name}: nonfinite values; not a sun"));
            continue;
        }
        suns.push(SunInput {
            sky_index: light.sky_index,
            within: light.within,
            sky: light.name.clone(),
            yaw: light.yaw,
            pitch: light.pitch,
            direction: sun_direction(light.yaw, light.pitch),
            colour: p.color.map(|c| c * p.power),
            cutoff_angle: p.cutoff_angle,
            clusters: skies
                .cluster_skies
                .iter()
                .filter(|&&s| s == Some(light.sky_index))
                .count(),
        });
    }
    Ok(ReceiversInput {
        mesh: Mesh { tris },
        pages,
        suns,
        per_vertex: input.per_vertex,
        degenerate,
        warnings,
    })
}

/// The text `h2 lighting lightmaps` prints.
pub(in crate::lighting) fn census(name: &str, bsp_index: usize, r: &ReceiversInput) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let texels: f64 = r.pages.iter().map(|p| p.texels).sum();
    let charts: usize = r.pages.iter().map(|p| p.charts).sum();
    let lit: usize = r.per_vertex.iter().map(|(_, n)| n).sum();
    let _ = writeln!(
        s,
        "{name} BSP {bsp_index}: {} triangles on {} pages, {charts} charts, {texels:.0} texels; {} left out for no area",
        r.mesh.tris.len(),
        r.pages.len(),
        r.degenerate
    );
    for p in &r.pages {
        let _ = write!(
            s,
            "  page {} (image {}, palette {}): {}x{}, {} triangles, {} charts, {:.0} texels ({:.1}% of the page)",
            p.index,
            p.image,
            p.palette.map_or_else(|| "-1 (colour)".to_owned(), |p| p.to_string()),
            p.size[0],
            p.size[1],
            p.triangles,
            p.charts,
            p.texels,
            100.0 * p.texels / (f64::from(p.size[0]) * f64::from(p.size[1])).max(1.0)
        );
        if let Some(r) = p.rect {
            let _ = write!(
                s,
                "; rect [{}, {}]-[{}, {}) {} texels ({:.1}% of the page)",
                r[0],
                r[1],
                r[2],
                r[3],
                p.rect_texels(),
                100.0 * p.rect_texels() as f64 / (f64::from(p.size[0]) * f64::from(p.size[1])).max(1.0)
            );
        }
        if let Some(w) = p.texel_world() {
            let _ = write!(s, "; texel {w:.4} world units");
        }
        s.push('\n');
    }
    let page_texels: f64 = r.pages.iter().map(|p| f64::from(p.size[0]) * f64::from(p.size[1])).sum();
    let rect_texels: u64 = r.pages.iter().map(PageInfo::rect_texels).sum();
    let world: f64 = r.pages.iter().map(|p| p.world_area).sum();
    let _ = writeln!(
        s,
        "totals: {page_texels:.0} page texels, {texels:.0} covered ({:.1}%), {rect_texels} in the covered rectangles ({:.1}%); mean texel {:.4} world units",
        100.0 * texels / page_texels.max(1.0),
        100.0 * rect_texels as f64 / page_texels.max(1.0),
        (world / texels.max(1.0)).sqrt()
    );
    let _ = writeln!(
        s,
        "per vertex (kept per vertex, not baked): {} runs, {lit} vertices",
        r.per_vertex.len()
    );
    let _ = writeln!(s, "sky lights: {}", r.suns.len());
    for (i, u) in r.suns.iter().enumerate() {
        let _ = writeln!(
            s,
            "  sun {i}: {} sky {} light {}, yaw {:.1} pitch {:.1} deg, direction [{:.3}, {:.3}, {:.3}], colour*power [{:.3}, {:.3}, {:.3}], cutoff {:.1} deg, {} clusters",
            u.sky,
            u.sky_index,
            u.within,
            u.yaw.to_degrees(),
            u.pitch.to_degrees(),
            u.direction[0],
            u.direction[1],
            u.direction[2],
            u.colour[0],
            u.colour[1],
            u.colour[2],
            u.cutoff_angle.to_degrees(),
            u.clusters
        );
    }
    for w in &r.warnings {
        let _ = writeln!(s, "warning: {w}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighting::gi::length;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

    #[test]
    fn a_sun_direction_is_the_viewports_with_yaw_about_z() {
        let d = sun_direction(0.0, FRAC_PI_4);
        assert!((d[0] - FRAC_PI_4.cos()).abs() < 1e-6 && d[1].abs() < 1e-6);
        assert!((d[2] - FRAC_PI_4.sin()).abs() < 1e-6);
        let d = sun_direction(FRAC_PI_2, FRAC_PI_4);
        assert!(d[0].abs() < 1e-6 && d[1] > 0.7 && d[2] > 0.7);
        // Below the horizon it is turned above, and stays a unit vector.
        let d = sun_direction(FRAC_PI_2, -FRAC_PI_4);
        assert!(d[2] > 0.7 && d[1] < -0.7);
        assert!((length(d) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_uv_is_the_texel_it_falls_in() {
        let size = [64, 32];
        assert_eq!(uv_to_texel([0.0, 0.0], size), Some([0, 0]));
        assert_eq!(uv_to_texel([0.5, 0.5], size), Some([32, 16]));
        assert_eq!(uv_to_texel([1.0, 1.0], size), Some([63, 31]));
        assert_eq!(uv_to_texel([0.999, 0.01], size), Some([63, 0]));
        assert_eq!(uv_to_texel([1.01, 0.5], size), None);
        assert_eq!(uv_to_texel([-0.01, 0.5], size), None);
        assert_eq!(uv_to_texel([f32::NAN, 0.5], size), None);
        assert_eq!(uv_to_texel([0.5, 0.5], [0, 8]), None);
    }

    #[test]
    fn a_tilted_triangles_tangent_frame_is_orthonormal_and_follows_u() {
        // A wall on x = 2, UV scaled and with v down the page.
        let p = [[2.0, 0.0, 0.0], [2.0, 4.0, 1.0], [2.0, 0.0, 3.0]];
        let uv = [[0.25, 0.75], [0.75, 0.75], [0.25, 0.25]];
        let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0]))).unwrap();
        let t = tangent_frame(p, uv, n).unwrap();
        let tv = [t[0], t[1], t[2]];
        assert!((length(tv) - 1.0).abs() < 1e-5);
        assert!(dot(tv, n).abs() < 1e-5);
        let bitangent = cross(n, tv);
        assert!((length(bitangent) - 1.0).abs() < 1e-5);
        assert!(dot(bitangent, tv).abs() < 1e-5);
        assert!(t[3] == 1.0 || t[3] == -1.0);
        // u grows along +y (and a little +z).
        assert!(tv[1] > 0.9);
        // v grows towards -z (v = 0.25 at z = 3): the signed bitangent
        // points that way.
        let b = scale(bitangent, t[3]);
        assert!(b[2] < -0.9, "{b:?}");
    }

    #[test]
    fn triangles_with_no_area_have_no_mesh_triangle() {
        let tri = |position, uv| gi_inputs::GiMeshTri {
            position,
            uv,
            chart: 3,
            normal: None,
        };
        let flat = tri(
            [[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
        );
        assert!(mesh_tri(&flat, 0).is_none());
        let no_uv = tri(
            [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[0.5, 0.5]; 3],
        );
        assert!(mesh_tri(&no_uv, 0).is_none());
        let good = tri(
            [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        );
        let (m, winding) = mesh_tri(&good, 7).unwrap();
        assert!(winding, "no vertex normals: the winding normal");
        assert_eq!((m.page, m.chart), (7, 3));
        assert_eq!(m.v[0].normal, [0.0, 0.0, 1.0]);
        assert_eq!(m.flat_normal(), Some([0.0, 0.0, 1.0]));
        assert_eq!(m.v[0].tangent, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(m.v[2].uv, [0.0, 1.0]);
    }

    #[test]
    fn vertex_normals_become_the_mesh_normals_unless_they_face_away() {
        let mut t = gi_inputs::GiMeshTri {
            position: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            uv: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            chart: 0,
            normal: Some([[0.0, 0.0, 1.0], [0.6, 0.0, 0.8], [0.0, 0.6, 0.8]]),
        };
        let (m, winding) = mesh_tri(&t, 0).unwrap();
        assert!(!winding);
        assert_eq!(m.v[1].normal, [0.6, 0.0, 0.8]);
        // The tangent stays perpendicular to the vertex's own normal.
        for v in &m.v {
            let tv = [v.tangent[0], v.tangent[1], v.tangent[2]];
            assert!(dot(tv, v.normal).abs() < 1e-5 && (length(tv) - 1.0).abs() < 1e-5);
        }
        assert_eq!(m.flat_normal(), Some([0.0, 0.0, 1.0]));
        // One normal on the far side of the winding: all three fall back.
        t.normal = Some([[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [0.0, 0.0, 1.0]]);
        let (m, winding) = mesh_tri(&t, 0).unwrap();
        assert!(winding);
        assert!(m.v.iter().all(|v| v.normal == [0.0, 0.0, 1.0]));
    }

    #[test]
    fn the_uv_area_is_in_texels() {
        let uv = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        assert_eq!(texel_area(uv, [8, 4]), 16.0);
    }

    #[test]
    fn the_census_names_pages_suns_and_the_vertex_runs() {
        let r = ReceiversInput {
            mesh: Mesh::default(),
            pages: vec![PageInfo {
                index: 0,
                image: 2,
                palette: Some(1),
                size: [64, 64],
                triangles: 10,
                charts: 3,
                texels: 1024.0,
                rect: Some([8, 0, 40, 64]),
                world_area: 4096.0,
            }],
            suns: vec![SunInput {
                sky_index: 1,
                within: 0,
                sky: "sky".into(),
                yaw: 0.0,
                pitch: FRAC_PI_2,
                direction: [0.0, 0.0, 1.0],
                colour: [1.0, 0.5, 0.25],
                cutoff_angle: 0.1,
                clusters: 4,
            }],
            per_vertex: vec![("run".into(), 12)],
            degenerate: 1,
            warnings: vec!["w".into()],
        };
        let text = census("m", 0, &r);
        for want in [
            "0 triangles on 1 pages, 3 charts, 1024 texels; 1 left out",
            "page 0 (image 2, palette 1): 64x64, 10 triangles, 3 charts, 1024 texels (25.0% of the page)",
            "1 runs, 12 vertices",
            "direction [0.000, 0.000, 1.000]",
            "4 clusters",
            "rect [8, 0]-[40, 64) 2048 texels (50.0% of the page); texel 2.0000 world units",
            "totals: 4096 page texels, 1024 covered (25.0%), 2048 in the covered rectangles (50.0%); mean texel 2.0000 world units",
            "warning: w",
        ] {
            assert!(text.contains(want), "{want:?} not in\n{text}");
        }
    }

    #[test]
    fn a_pages_rectangle_holds_its_uvs_in_whole_texels() {
        let uvs = [[0.125, 0.25], [0.375, 0.5], [0.25, 0.875]];
        assert_eq!(uv_rect(&uvs, [80, 40]), Some([10, 10, 30, 35]));
        // clamped to the page, never empty
        assert_eq!(uv_rect(&[[1.0, 1.0]], [8, 8]), Some([7, 7, 8, 8]));
        assert_eq!(uv_rect(&[[0.0, 0.0]], [8, 8]), Some([0, 0, 1, 1]));
        assert_eq!(uv_rect(&[], [8, 8]), None);
    }

    #[test]
    fn a_texel_is_the_side_of_the_world_area_it_covers() {
        // a 4 x 4 world square's half, on the 8 x 8 texels of a 16-texel page
        let a = world_area([[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]]);
        assert_eq!(a, 8.0);
        let uv = [[0.0, 0.0], [0.5, 0.0], [0.0, 0.5]];
        let page = PageInfo {
            index: 0,
            image: 0,
            palette: None,
            size: [16, 16],
            triangles: 1,
            charts: 1,
            texels: texel_area(uv, [16, 16]),
            rect: uv_rect(&uv, [16, 16]),
            world_area: a,
        };
        assert_eq!(page.texels, 32.0);
        assert_eq!(page.texel_world(), Some(0.5));
        assert_eq!(page.rect, Some([0, 0, 8, 8]));
        assert_eq!(page.rect_texels(), 64);
    }
}
