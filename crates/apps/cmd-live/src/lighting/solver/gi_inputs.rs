//! The offline baker reads the chart geometry once for the transport
//! receivers and the GPU mesh. Only the split uses the stored pixel values.
use super::input;
use anyhow::Result;
use assets::ResourceFiles;
use gfx::texture::LevelLayout;
use light_bake::transport::At;
use map::{Map, TagId};
use std::io::{Read, Seek};
use tags::structure::StructureRender;

pub(in crate::lighting) struct GiReceiver {
    pub position: [f32; 3],
    /// The shading normal: the vertex normals interpolated at the texel.
    pub normal: [f32; 3],
    /// The triangle's winding normal (the vertex's own for a vertex lit
    /// per vertex).
    pub geometric: [f32; 3],
    pub chart: u32,
    pub at: At,
}

pub(in crate::lighting) struct GiReceivers {
    pub receivers: Vec<GiReceiver>,
    /// How many pages the receivers sit on.
    pub pages: usize,
    pub warnings: Vec<String>,
}

/// Texel centres a triangle covers decide a texel's receiver; a texel
/// only an edge touches takes the first of 4 by 4 sub-samples inside.
const SIDE: usize = 4;

pub(in crate::lighting) struct Charts(input::Inputs<LevelLayout>);

pub(in crate::lighting) fn load<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp: &StructureRender,
    ltmp: TagId,
) -> Result<Charts> {
    let selected = vec![true; bsp.clusters.len()];
    input::load(map, files, bsp, ltmp, &selected, &[], input::grids).map(Charts)
}

/// Use the stored level's exact grid. If the base is the only mip, cover
/// an odd last row or column when retrying at half resolution.
fn grid(mips: &[LevelLayout], level: u32) -> Option<(usize, usize)> {
    if let Some(m) = mips.iter().find(|m| m.level == level) {
        return Some((m.width as usize, m.height as usize));
    }
    let base = mips.iter().find(|m| m.level == 0)?;
    Some((
        base.width.div_ceil(2) as usize,
        base.height.div_ceil(2) as usize,
    ))
}

pub(in crate::lighting) fn gi_receivers(charts: Charts) -> GiReceivers {
    rasterize(&charts.0, light_bake::transport::MAX_RECEIVERS)
}

fn rasterize(inputs: &input::Inputs<LevelLayout>, cap: usize) -> GiReceivers {
    let edge_samples: [[f32; 2]; SIDE * SIDE] = std::array::from_fn(|i| {
        [
            ((i % SIDE) as f32 + 0.5) / SIDE as f32,
            ((i / SIDE) as f32 + 0.5) / SIDE as f32,
        ]
    });
    'resolution: for level in [0, 1] {
        let mut out = GiReceivers {
            receivers: Vec::new(),
            pages: 0,
            warnings: inputs.warnings.clone(),
        };
        // Texels whose interpolated normal faces away from the winding normal.
        let mut flipped = 0usize;
        for page in inputs.pages.iter().filter(|p| p.group == 0) {
            let Some((w, h)) = grid(&page.mips, level) else {
                continue;
            };
            let index = out.pages as u32;
            out.pages += 1;
            let mut taken = vec![false; w * h];
            // Centre coverage wins over edge coverage across all triangles.
            for samples in [&[[0.5, 0.5]][..], &edge_samples[..]] {
                for tri in &page.triangles {
                    let [p, q, r] = tri.position;
                    let (pq, pr) = (sub(q, p), sub(r, p));
                    let n = cross(pq, pr);
                    let len = dot(n, n).sqrt();
                    if !(len > 0.0 && len.is_finite()) {
                        continue;
                    }
                    let geometric = n.map(|x| x / len);
                    let uv = tri.uv.map(|[u, v]| [u * w as f32, v * h as f32]);
                    let ab = [uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]];
                    let ac = [uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]];
                    let det = ab[0] * ac[1] - ab[1] * ac[0];
                    if det.abs() < 1e-10 {
                        continue;
                    }
                    let span = |k: usize, limit: usize| {
                        let v = uv.map(|p| p[k]);
                        let lo = v
                            .iter()
                            .copied()
                            .fold(f32::INFINITY, f32::min)
                            .floor()
                            .max(0.0) as usize;
                        let hi = v
                            .iter()
                            .copied()
                            .fold(f32::NEG_INFINITY, f32::max)
                            .ceil()
                            .max(0.0) as usize;
                        lo.min(limit)..hi.min(limit)
                    };
                    for y in span(1, h) {
                        for x in span(0, w) {
                            if taken[y * w + x] {
                                continue;
                            }
                            for s in samples {
                                let d = [x as f32 + s[0] - uv[0][0], y as f32 + s[1] - uv[0][1]];
                                let b = (d[0] * ac[1] - d[1] * ac[0]) / det;
                                let c = (ab[0] * d[1] - ab[1] * d[0]) / det;
                                if b < 0.0 || c < 0.0 || b + c > 1.0 {
                                    continue;
                                }
                                // The retry discards the entire base grid.
                                if level == 0 && out.receivers.len() == cap {
                                    continue 'resolution;
                                }
                                taken[y * w + x] = true;
                                let normal = match tri.normal {
                                    Some(vn) => match interpolate(vn, geometric, b, c) {
                                        Some(n) => n,
                                        None => {
                                            flipped += 1;
                                            geometric
                                        }
                                    },
                                    None => geometric,
                                };
                                out.receivers.push(GiReceiver {
                                    position: std::array::from_fn(|k| p[k] + b * pq[k] + c * pr[k]),
                                    normal,
                                    geometric,
                                    chart: tri.chart,
                                    at: At::Texel {
                                        page: index,
                                        x: x as u16,
                                        y: y as u16,
                                    },
                                });
                                break;
                            }
                        }
                    }
                }
            }
        }
        let mut next_chart = out.receivers.iter().map(|r| r.chart + 1).max().unwrap_or(0);
        for (run, vertices) in inputs.vertices.iter().enumerate() {
            for (index, v) in vertices.vertices.iter().enumerate() {
                // A zero normal marks a vertex outside the receiver set.
                if v.normal == [0.0; 3] {
                    continue;
                }
                out.receivers.push(GiReceiver {
                    position: v.position,
                    normal: v.normal,
                    geometric: v.normal,
                    // Preserve chart numbering in groups of 16 vertices.
                    chart: next_chart + index as u32 / 16,
                    at: At::Vertex {
                        run: run as u32,
                        index: index as u32,
                    },
                });
            }
            next_chart += vertices.vertices.len() as u32 / 16 + 1;
        }
        if flipped > 0 {
            out.warnings.push(format!(
                "{flipped} receivers' interpolated vertex normal faces away from the winding normal; they take the winding normal"
            ));
        }
        if out.receivers.len() <= cap || level == 1 {
            if level == 1 {
                out.warnings.push(format!(
                    "over the {cap} receiver cap at page level 0: receivers from level 1"
                ));
            }
            return out;
        }
    }
    unreachable!("level 1 always returns")
}

/// The vertex normals `vn` interpolated at barycentric weights
/// `(1 - b - c, b, c)`, normalised. `None` when the result is degenerate or
/// on the far side of the winding normal `geometric` (a disagreeing frame).
fn interpolate(vn: [[f32; 3]; 3], geometric: [f32; 3], b: f32, c: f32) -> Option<[f32; 3]> {
    let w = [1.0 - b - c, b, c];
    let n: [f32; 3] = std::array::from_fn(|k| (0..3).map(|i| w[i] * vn[i][k]).sum());
    let len = dot(n, n).sqrt();
    if !(len.is_finite() && len > 1e-6) {
        return None;
    }
    let n = n.map(|x| x / len);
    (dot(n, geometric) > 0.0).then_some(n)
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(in crate::lighting) use super::solve::Triangle as GiMeshTri;

/// A lightmap page the structure draw binds, with the triangles on it.
/// `image` and `palette` are the retail render info's indices (the
/// page's `LightmapKey`); `palette` is `None` for a colour page (palette
/// `-1`, the converted Halo 1 pages).
pub(in crate::lighting) struct GiMeshPage<'a> {
    pub image: u32,
    pub palette: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub triangles: &'a [GiMeshTri],
}

pub(in crate::lighting) struct GiMeshInput<'a> {
    pub pages: Vec<GiMeshPage<'a>>,
    /// Each run of vertices lit per vertex: its label and the vertices
    /// that are receivers. They stay per vertex.
    pub per_vertex: Vec<(String, usize)>,
    pub warnings: Vec<String>,
}

/// The BSP's lightmapped triangles by page (the pages `gi_receivers`
/// numbers, so a page index means the same in both) and the runs of
/// geometry lit per vertex.
pub(in crate::lighting) fn gi_mesh_input(charts: &Charts) -> GiMeshInput<'_> {
    let inputs = &charts.0;
    let pages = inputs
        .pages
        .iter()
        .filter(|p| p.group == 0)
        .filter_map(|page| {
            let mip = page.mips.iter().find(|m| m.level == 0)?;
            Some(GiMeshPage {
                image: page.image as u32,
                palette: page.palette.map(|p| p as u32),
                width: mip.width,
                height: mip.height,
                triangles: &page.triangles,
            })
        })
        .collect();
    let per_vertex = inputs
        .vertices
        .iter()
        .map(|run| {
            let n = run.vertices.iter().filter(|v| v.normal != [0.0; 3]).count();
            (run.label.clone(), n)
        })
        .collect();
    GiMeshInput {
        pages,
        per_vertex,
        warnings: inputs.warnings.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interpolated_normal_blends_the_corners_and_stays_on_the_front() {
        // A triangle in z = 0 whose corner normals lean away from each other.
        let up = [0.0, 0.0, 1.0];
        let (l, r) = ([-0.6, 0.0, 0.8], [0.6, 0.0, 0.8]);
        let at = |b, c| interpolate([up, l, r], up, b, c).unwrap();
        assert_eq!(at(0.0, 0.0), up);
        assert!((0..3).all(|k| (at(1.0, 0.0)[k] - l[k]).abs() < 1e-6));
        // Halfway between the leaning corners: x cancels, z is 0.8 unit.
        let mid = at(0.5, 0.5);
        assert!(mid[0].abs() < 1e-6 && (mid[2] - 1.0).abs() < 1e-6);
        // Off-centre it leans, and is unit.
        let n = at(0.5, 0.0);
        assert!(n[0] < 0.0 && (dot(n, n) - 1.0).abs() < 1e-5);
        // A frame facing away from the winding normal, or cancelling out,
        // is refused.
        assert_eq!(interpolate([[0.0, 0.0, -1.0]; 3], up, 0.3, 0.3), None);
        assert_eq!(interpolate([up, [0.0, 0.0, -1.0], up], up, 0.5, 0.0), None);
    }

    fn mip(level: u32, width: u32, height: u32) -> LevelLayout {
        LevelLayout {
            level,
            width,
            height,
            depth: 1,
            offset: 0,
            size: 0,
        }
    }

    #[test]
    fn stored_grids_win_and_a_missing_half_grid_rounds_up() {
        let levels = [mip(0, 5, 3), mip(1, 2, 1)];
        assert_eq!(grid(&levels, 0), Some((5, 3)));
        assert_eq!(grid(&levels, 1), Some((2, 1)));
        assert_eq!(grid(&levels[..1], 1), Some((3, 2)));
        assert_eq!(grid(&[mip(0, 1, 1)], 1), Some((1, 1)));
        assert_eq!(grid(&[], 0), None);
    }

    #[test]
    fn retry_keeps_the_vertex_run_and_rasterizes_the_half_grid() {
        use super::super::solve::{Triangle, Vertex};
        let up = [0., 0., 1.];
        let tri = Triangle {
            position: [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            uv: [[0., 0.], [1., 0.], [0., 1.]],
            chart: 7,
            normal: None,
        };
        let mut inputs = input::Inputs {
            pages: vec![input::Page {
                group: 0,
                image: 0,
                palette: None,
                triangles: vec![tri],
                mips: vec![mip(0, 3, 1)],
            }],
            vertices: vec![input::VertexRun {
                label: "fixture".into(),
                vertices: vec![
                    Vertex {
                        position: [0.; 3],
                        normal: [0.; 3],
                        retail: [0; 3],
                    },
                    Vertex {
                        position: [1.; 3],
                        normal: up,
                        retail: [255; 3],
                    },
                ],
                edges: vec![],
            }],
            warnings: vec!["input".into()],
        };
        let check = |result: &GiReceivers, positions: &[[f32; 3]]| {
            assert_eq!(result.pages, 1);
            let (vertex, texels) = result.receivers.split_last().unwrap();
            assert_eq!(texels.len(), positions.len());
            for (x, (r, &p)) in texels.iter().zip(positions).enumerate() {
                assert_eq!(
                    r.at,
                    At::Texel {
                        page: 0,
                        x: x as u16,
                        y: 0
                    }
                );
                assert_eq!((r.position, r.normal, r.geometric, r.chart), (p, up, up, 7));
            }
            assert_eq!(vertex.at, At::Vertex { run: 0, index: 1 });
            assert_eq!(
                (
                    vertex.position,
                    vertex.normal,
                    vertex.geometric,
                    vertex.chart
                ),
                ([1.; 3], up, up, 8)
            );
        };
        let full = rasterize(&inputs, 4);
        check(
            &full,
            &[[0.5 / 3., 0.5, 0.], [0.5, 0.5, 0.], [2.125 / 3., 0.125, 0.]],
        );
        assert_eq!(full.warnings, ["input"]);
        let half = rasterize(&inputs, 3);
        check(&half, &[[0.25, 0.5, 0.], [0.5625, 0.125, 0.]]);
        assert_eq!(
            half.warnings,
            [
                "input",
                "over the 3 receiver cap at page level 0: receivers from level 1"
            ]
        );
        // A stored mip uses floor division. Force the retry during the texel pass.
        inputs.pages[0].mips.push(mip(1, 1, 1));
        let stored = rasterize(&inputs, 2);
        check(&stored, &[[0.5, 0.5, 0.]]);
    }
}
