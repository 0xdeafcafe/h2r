//! Live GI's receivers and their retail targets, read with the split's own
//! page and vertex readers (`input::load`): a receiver for each covered
//! texel of each bound page's level 0 and for each vertex lit per vertex.
use super::input;
use anyhow::Result;
use assets::ResourceFiles;
use map::{Map, TagId};
use std::io::{Read, Seek};
use tags::structure::StructureRender;

pub(in crate::lighting) enum Place {
    Texel { page: u32, x: u16, y: u16 },
    Vertex { run: u32, index: u32 },
}

pub(in crate::lighting) struct GiReceiver {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub chart: u32,
    pub place: Place,
    /// The retail value in stored units.
    pub retail: [f32; 3],
}

pub(in crate::lighting) struct GiPage {
    pub image: u32,
    pub palette: u32,
    pub width: u32,
    pub height: u32,
}

pub(in crate::lighting) struct GiReceivers {
    pub receivers: Vec<GiReceiver>,
    pub pages: Vec<GiPage>,
    pub runs: Vec<String>,
    pub warnings: Vec<String>,
}

/// Texel centres a triangle covers decide a texel's receiver; a texel
/// only an edge touches takes the first of 4 by 4 sub-samples inside.
const SIDE: usize = 4;

pub(in crate::lighting) fn gi_receivers<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp: &StructureRender,
    ltmp: TagId,
) -> Result<GiReceivers> {
    let inputs = input::load(map, files, bsp, ltmp, &vec![true; bsp.clusters.len()], &[])?;
    let mut out = GiReceivers {
        receivers: Vec::new(),
        pages: Vec::new(),
        runs: Vec::new(),
        warnings: inputs.warnings,
    };
    for page in inputs.pages.iter().filter(|p| p.group == 0) {
        let Some(mip) = page.mips.iter().find(|m| m.level == 0) else {
            continue;
        };
        let index = out.pages.len() as u32;
        out.pages.push(GiPage {
            image: page.image as u32,
            palette: page.palette as u32,
            width: mip.width,
            height: mip.height,
        });
        let (w, h) = (mip.width as usize, mip.height as usize);
        let mut taken = vec![false; w * h];
        for pass in 0..2 {
            for tri in &page.triangles {
                let [p, q, r] = tri.position;
                let (pq, pr) = (sub(q, p), sub(r, p));
                let n = cross(pq, pr);
                let len = dot(n, n).sqrt();
                if !(len > 0.0 && len.is_finite()) {
                    continue;
                }
                let normal = n.map(|x| x / len);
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
                        // Pass 0: the texel centre; pass 1: any sub-sample.
                        let samples: Vec<[f32; 2]> = if pass == 0 {
                            vec![[0.5, 0.5]]
                        } else {
                            (0..SIDE * SIDE)
                                .map(|i| {
                                    [
                                        ((i % SIDE) as f32 + 0.5) / SIDE as f32,
                                        ((i / SIDE) as f32 + 0.5) / SIDE as f32,
                                    ]
                                })
                                .collect()
                        };
                        for s in samples {
                            let d = [x as f32 + s[0] - uv[0][0], y as f32 + s[1] - uv[0][1]];
                            let b = (d[0] * ac[1] - d[1] * ac[0]) / det;
                            let c = (ab[0] * d[1] - ab[1] * d[0]) / det;
                            if b < 0.0 || c < 0.0 || b + c > 1.0 {
                                continue;
                            }
                            taken[y * w + x] = true;
                            let rgb = mip.retail[y * w + x];
                            out.receivers.push(GiReceiver {
                                position: std::array::from_fn(|k| p[k] + b * pq[k] + c * pr[k]),
                                normal,
                                chart: tri.chart,
                                place: Place::Texel {
                                    page: index,
                                    x: x as u16,
                                    y: y as u16,
                                },
                                retail: rgb.map(f32::from),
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
        out.runs.push(vertices.label.clone());
        for (index, v) in vertices.vertices.iter().enumerate() {
            // A zero normal marks a vertex outside the receiver set.
            if v.normal == [0.0; 3] {
                continue;
            }
            out.receivers.push(GiReceiver {
                position: v.position,
                normal: v.normal,
                // Vertices take charts of their own, in runs of 16, so the
                // hold-out spreads over them.
                chart: next_chart + index as u32 / 16,
                place: Place::Vertex {
                    run: run as u32,
                    index: index as u32,
                },
                retail: v.retail.map(f32::from),
            });
        }
        next_chart += vertices.vertices.len() as u32 / 16 + 1;
    }
    Ok(out)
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

/// One triangle of a page, as the receivers' mesh reads it: world
/// positions, `1f` lightmap coordinates in `[0, 1]` and the chart.
pub(in crate::lighting) struct GiMeshTri {
    pub position: [[f32; 3]; 3],
    pub uv: [[f32; 2]; 3],
    pub chart: u32,
}

/// A lightmap page the structure draw binds, with the triangles on it.
/// `image` and `palette` are the retail render info's indices (the
/// page's `LightmapKey`).
pub(in crate::lighting) struct GiMeshPage {
    pub image: u32,
    pub palette: u32,
    pub width: u32,
    pub height: u32,
    pub triangles: Vec<GiMeshTri>,
}

pub(in crate::lighting) struct GiMeshInput {
    pub pages: Vec<GiMeshPage>,
    /// Each run of vertices lit per vertex: its label and the vertices
    /// that are receivers. They stay per vertex.
    pub per_vertex: Vec<(String, usize)>,
    pub warnings: Vec<String>,
}

/// The BSP's lightmapped triangles by page (the pages `gi_receivers`
/// numbers, so a page index means the same in both) and the runs of
/// geometry lit per vertex.
pub(in crate::lighting) fn gi_mesh_input<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp: &StructureRender,
    ltmp: TagId,
) -> Result<GiMeshInput> {
    let inputs = input::load(map, files, bsp, ltmp, &vec![true; bsp.clusters.len()], &[])?;
    let pages = inputs
        .pages
        .iter()
        .filter(|p| p.group == 0)
        .filter_map(|page| {
            let mip = page.mips.iter().find(|m| m.level == 0)?;
            Some(GiMeshPage {
                image: page.image as u32,
                palette: page.palette as u32,
                width: mip.width,
                height: mip.height,
                triangles: page
                    .triangles
                    .iter()
                    .map(|t| GiMeshTri {
                        position: t.position,
                        uv: t.uv,
                        chart: t.chart,
                    })
                    .collect(),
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
    Ok(GiMeshInput {
        pages,
        per_vertex,
        warnings: inputs.warnings,
    })
}
