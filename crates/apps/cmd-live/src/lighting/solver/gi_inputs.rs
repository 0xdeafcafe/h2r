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
    /// The shading normal: the vertex normals interpolated at the texel.
    pub normal: [f32; 3],
    /// The triangle's winding normal (the vertex's own for a vertex lit
    /// per vertex).
    pub geometric: [f32; 3],
    pub chart: u32,
    pub place: Place,
    /// The retail value in stored units.
    #[allow(dead_code)] // Kept with the receivers for the GI fit; nothing reads it yet.
    pub retail: [f32; 3],
    /// A halved texel whose 2 by 2 taps spread by more than half their mean
    /// luminance (`halve`): its retail value is not one light, so the fit
    /// and the error leave it out.
    #[allow(dead_code)] // Kept with the receivers for the GI fit; nothing reads it yet.
    pub noisy: bool,
}

pub(in crate::lighting) struct GiReceivers {
    pub receivers: Vec<GiReceiver>,
    /// How many pages the receivers sit on.
    pub pages: usize,
    /// The page level the texel receivers were taken at: 0, or 1 for a BSP
    /// over the receiver cap (each level the one above halved, rounded up).
    /// A receiver's texel is in that level's grid.
    #[allow(dead_code)] // Kept with the receivers for the GI fit; nothing reads it yet.
    pub level: u32,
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
    // A BSP over the receiver cap takes its pages' level 1, a quarter of
    // the texels (docs/engine/native-render/lighting/live-gi.md, "The bake's choices").
    for level in [0u32, 1] {
        let mut out = GiReceivers {
            receivers: Vec::new(),
            pages: 0,
            level,
            runs: Vec::new(),
            warnings: inputs.warnings.clone(),
        };
        // Texels whose interpolated normal faces away from the winding normal.
        let mut flipped = 0usize;
        for page in inputs.pages.iter().filter(|p| p.group == 0) {
            // A page with no mip at `level` takes its base halved
            // `level` times, each texel the mean of the 2 by 2 under it.
            let halved;
            let (mip, noisy) = match page.mips.iter().find(|m| m.level == level) {
                Some(m) => (m, None),
                None => {
                    let Some(base) = page.mips.iter().find(|m| m.level == 0) else {
                        continue;
                    };
                    halved = (0..level).fold(None::<(input::Mip, Vec<bool>)>, |m, _| {
                        Some(halve(m.as_ref().map_or(base, |(m, _)| m)))
                    });
                    match &halved {
                        Some((m, noisy)) => (m, Some(noisy)),
                        None => (base, None),
                    }
                }
            };
            let index = out.pages as u32;
            out.pages += 1;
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
                                    place: Place::Texel {
                                        page: index,
                                        x: x as u16,
                                        y: y as u16,
                                    },
                                    retail: rgb.map(f32::from),
                                    noisy: noisy.is_some_and(|n| n[y * w + x]),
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
                    geometric: v.normal,
                    // Vertices take charts of their own, in runs of 16, so the
                    // hold-out spreads over them.
                    chart: next_chart + index as u32 / 16,
                    place: Place::Vertex {
                        run: run as u32,
                        index: index as u32,
                    },
                    retail: v.retail.map(f32::from),
                    noisy: false,
                });
            }
            next_chart += vertices.vertices.len() as u32 / 16 + 1;
        }
        if flipped > 0 {
            out.warnings.push(format!(
                "{flipped} receivers' interpolated vertex normal faces away from the winding normal; they take the winding normal"
            ));
        }
        if out.receivers.len() <= light_bake::transport::MAX_RECEIVERS || level == 1 {
            if level == 1 {
                out.warnings.push(format!(
                    "over the {} receiver cap at page level 0: receivers from level 1",
                    light_bake::transport::MAX_RECEIVERS
                ));
            }
            return Ok(out);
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

/// A texel whose 2 by 2 taps spread (brightest less dimmest luminance) by
/// more than this share of their mean is flagged.
const NOISY_SPREAD: f32 = 0.5;

/// `mip` at half its size, each texel the mean of the 2 by 2 under it
/// (an odd last row or column is its own pair), and per texel whether its
/// taps spread by more than [`NOISY_SPREAD`] of their mean luminance.
fn halve(mip: &input::Mip) -> (input::Mip, Vec<bool>) {
    let (w, h) = (mip.width as usize, mip.height as usize);
    let (hw, hh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
    let mut retail = Vec::with_capacity(hw * hh);
    let mut alpha = Vec::with_capacity(hw * hh);
    let mut noisy = Vec::with_capacity(hw * hh);
    for y in 0..hh {
        for x in 0..hw {
            let taps = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .map(|(dx, dy)| ((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1)))
                .map(|(tx, ty)| ty * w + tx);
            retail.push(std::array::from_fn(|c| {
                (taps.iter().map(|&i| u32::from(mip.retail[i][c])).sum::<u32>() / 4) as u8
            }));
            alpha.push((taps.iter().map(|&i| u32::from(mip.alpha[i])).sum::<u32>() / 4) as u8);
            let lum = taps.map(|i| {
                let [r, g, b] = mip.retail[i].map(f32::from);
                0.2126 * r + 0.7152 * g + 0.0722 * b
            });
            let mean = lum.iter().sum::<f32>() / 4.0;
            let spread = lum.iter().copied().fold(f32::MIN, f32::max)
                - lum.iter().copied().fold(f32::MAX, f32::min);
            noisy.push(mean > 0.0 && spread > NOISY_SPREAD * mean);
        }
    }
    let half = input::Mip { level: mip.level + 1, width: hw as u32, height: hh as u32, retail, alpha };
    (half, noisy)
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
    /// The structure's unit vertex normals; `None` where the part has none.
    pub normal: Option<[[f32; 3]; 3]>,
}

/// A lightmap page the structure draw binds, with the triangles on it.
/// `image` and `palette` are the retail render info's indices (the
/// page's `LightmapKey`); `palette` is `None` for a colour page (palette
/// `-1`, the converted Halo 1 pages).
pub(in crate::lighting) struct GiMeshPage {
    pub image: u32,
    pub palette: Option<u32>,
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
                palette: page.palette.map(|p| p as u32),
                width: mip.width,
                height: mip.height,
                triangles: page
                    .triangles
                    .iter()
                    .map(|t| GiMeshTri {
                        position: t.position,
                        uv: t.uv,
                        chart: t.chart,
                        normal: t.normal,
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

    #[test]
    fn a_halved_page_is_the_mean_of_each_two_by_two() {
        // 3 by 2: the odd last column pairs with itself.
        let mip = input::Mip {
            level: 0,
            width: 3,
            height: 2,
            retail: vec![[0, 0, 0], [4, 8, 12], [100, 0, 0], [8, 0, 4], [0, 4, 0], [200, 0, 0]],
            alpha: vec![0, 4, 255, 8, 0, 255],
        };
        let (half, _) = halve(&mip);
        assert_eq!((half.level, half.width, half.height), (1, 2, 1));
        assert_eq!(half.retail, vec![[3, 3, 4], [150, 0, 0]]);
        assert_eq!(half.alpha, vec![3, 255]);
    }

    #[test]
    fn a_halved_texel_whose_taps_disagree_is_flagged() {
        // 4 by 2: the left 2 by 2 holds one bright tap among dim ones (the
        // spread 80 against a mean of 30), the right is even.
        let grey = |v: u8| [v, v, v];
        let mip = input::Mip {
            level: 0,
            width: 4,
            height: 2,
            retail: vec![
                grey(10),
                grey(10),
                grey(50),
                grey(52),
                grey(90),
                grey(10),
                grey(48),
                grey(50),
            ],
            alpha: vec![255; 8],
        };
        let (half, noisy) = halve(&mip);
        assert_eq!((half.width, half.height), (2, 1));
        assert_eq!(noisy, vec![true, false]);
        // A black block has no mean to spread over: not flagged.
        let black = input::Mip {
            retail: vec![[0; 3]; 4],
            alpha: vec![255; 4],
            width: 2,
            height: 2,
            ..mip
        };
        assert_eq!(halve(&black).1, vec![false]);
    }
}
