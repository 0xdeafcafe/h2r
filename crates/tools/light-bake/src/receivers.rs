//! The receivers (gpu-lightmaps.md, "The bake", step 2): a mesh's
//! triangles drawn at their lightmap UVs into one page-sized target a
//! page, so each covered texel knows its world position, flat normal,
//! tangent frame, triangle and chart.
//!
//! A texel is covered when its centre is inside a triangle in UV space
//! (the GPU's top-left rule decides a centre exactly on an edge; the
//! [`reference`] takes it for every triangle that has it, the last one
//! winning, as draws overwrite). Two passes over the same triangles write
//! the targets, to stay within 32 bytes of colour attachment a pixel:
//! pass A the position (`Rgba32Float`) and the triangle and chart
//! (`Rg32Uint`), pass B the normal and the tangent (`Rgba32Float`).
//!
//! The 16 footprint positions of a texel ([`footprint`]) are not stored:
//! they are the triangle's plane at the 4 by 4 sub-texel centres, found
//! from the stored triangle. A texel on a chart's edge extrapolates the
//! plane past the triangle, so its footprint stays a full texel, but no
//! further than [`FOOTPRINT_REACH`] of the triangle: a triangle with
//! almost no UV area draws its texels' footprints in.
//!
//! The mesh is plain (positions, normals, tangents, lightmap UVs, page,
//! chart) so a disc BSP adapter can fill it later.
use crate::{V3, add, cross, dot, scale, sub, unit};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("receivers.wgsl");
/// Footprint positions a texel has: a 4 by 4 grid.
pub const FOOTPRINT: usize = 16;
/// [`Texel::tri`] of an uncovered texel.
pub const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: V3,
    /// The smooth normal; it only orients the flat normal.
    pub normal: V3,
    /// Tangent and the sign of the bitangent.
    pub tangent: [f32; 4],
    /// Lightmap UV in `[0, 1]`, `v` down the page.
    pub uv: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeshTri {
    pub v: [Vertex; 3],
    pub page: u32,
    pub chart: u32,
}

impl MeshTri {
    /// The geometric normal, turned to the side the vertex normals face;
    /// `None` for a degenerate triangle.
    pub fn flat_normal(&self) -> Option<V3> {
        let p = self.v.map(|v| v.position);
        let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])))?;
        let s = self.v.iter().fold([0.0; 3], |a, v| add(a, v.normal));
        Some(if dot(n, s) < 0.0 { scale(n, -1.0) } else { n })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub tris: Vec<MeshTri>,
}

impl Mesh {
    /// Pages the mesh draws on.
    pub fn pages(&self) -> u32 {
        self.tris.iter().map(|t| t.page + 1).max().unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texel {
    /// Index into [`Mesh::tris`], or [`NONE`].
    pub tri: u32,
    pub chart: u32,
    pub position: V3,
    pub normal: V3,
    /// Unit tangent and the bitangent's sign: `bitangent = cross(normal,
    /// tangent) * w`.
    pub tangent: [f32; 4],
}

impl Texel {
    pub const EMPTY: Self = Self {
        tri: NONE,
        chart: 0,
        position: [0.0; 3],
        normal: [0.0; 3],
        tangent: [0.0; 4],
    };
    pub fn covered(&self) -> bool {
        self.tri != NONE
    }
}

/// One page's texels, row-major from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub index: u32,
    pub size: [u32; 2],
    pub texels: Vec<Texel>,
}

impl Page {
    pub fn at(&self, x: u32, y: u32) -> &Texel {
        &self.texels[(y * self.size[0] + x) as usize]
    }
    pub fn covered(&self) -> usize {
        self.texels.iter().filter(|t| t.covered()).count()
    }
}

/// Barycentrics of `q` in the triangle's UVs, `None` for a triangle of no
/// UV area.
fn bary(t: &MeshTri, q: [f32; 2]) -> Option<[f32; 3]> {
    let [a, b, c] = t.v.map(|v| v.uv);
    let det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if !(det.abs() > 0.0) {
        return None;
    }
    let w1 = ((q[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (q[1] - a[1])) / det;
    let w2 = ((b[0] - a[0]) * (q[1] - a[1]) - (q[0] - a[0]) * (b[1] - a[1])) / det;
    Some([1.0 - w1 - w2, w1, w2])
}

fn blend<const N: usize>(w: [f32; 3], a: [f32; N], b: [f32; N], c: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| w[0] * a[i] + w[1] * b[i] + w[2] * c[i])
}

fn unit_tangent(t: [f32; 4]) -> [f32; 4] {
    let u = unit([t[0], t[1], t[2]]).unwrap_or([0.0; 3]);
    [u[0], u[1], u[2], t[3]]
}

/// The CPU rasteriser the GPU's is tested against: barycentrics at each
/// texel centre.
pub fn reference(mesh: &Mesh, page: u32, size: [u32; 2]) -> Page {
    let mut texels = vec![Texel::EMPTY; (size[0] * size[1]) as usize];
    for (i, t) in mesh.tris.iter().enumerate() {
        let Some(normal) = t.flat_normal() else {
            continue;
        };
        if t.page != page || bary(t, [0.0; 2]).is_none() {
            continue;
        }
        for y in 0..size[1] {
            for x in 0..size[0] {
                let q = [
                    (x as f32 + 0.5) / size[0] as f32,
                    (y as f32 + 0.5) / size[1] as f32,
                ];
                let w = bary(t, q).expect("a triangle with UV area");
                if w.iter().any(|&w| w < 0.0) {
                    continue;
                }
                let [a, b, c] = t.v;
                texels[(y * size[0] + x) as usize] = Texel {
                    tri: i as u32,
                    chart: t.chart,
                    position: blend(w, a.position, b.position, c.position),
                    normal,
                    tangent: unit_tangent(blend(w, a.tangent, b.tangent, c.tangent)),
                };
            }
        }
    }
    Page {
        index: page,
        size,
        texels,
    }
}

/// How far past its triangle a footprint may reach, in barycentric units
/// of that triangle: every footprint point keeps each barycentric
/// coordinate at or above `-FOOTPRINT_REACH`, so it stays within about a
/// quarter of the triangle's own size of it.
///
/// Without the bound a triangle that is thin in UV and not in the world
/// (a sliver, or a thin one whose lightmap coordinates the disc's
/// quantisation made nearly collinear) maps one texel's cell onto metres
/// of its plane: the footprint lands inside or behind the rock around
/// it, its rays start in solid (buried) or shadowed, and the whole
/// triangle bakes near black.
pub const FOOTPRINT_REACH: f32 = 0.25;

/// The share of texel `(x, y)`'s full footprint its points keep, about
/// the texel's centre, so none leaves triangle `t` by more than
/// [`FOOTPRINT_REACH`]: 1 for a texel whose footprint stays near its
/// triangle (a chart's edge extrapolates by under a texel), less for a
/// texel of a triangle with almost no UV area, 0 where even the centre's
/// barycentrics are not finite.
pub fn footprint_scale(t: &MeshTri, size: [u32; 2], x: u32, y: u32) -> f32 {
    let at = |fx: f32, fy: f32| {
        [
            (x as f32 + fx) / size[0] as f32,
            (y as f32 + fy) / size[1] as f32,
        ]
    };
    let Some(c) = bary(t, at(0.5, 0.5)).filter(|c| c.iter().all(|v| v.is_finite())) else {
        return 0.0;
    };
    // Barycentrics are affine in UV: over the 4 by 4 cell centres the
    // least of each is at a corner cell.
    let mut s = 1.0f32;
    for (fx, fy) in [(0.125, 0.125), (0.875, 0.125), (0.125, 0.875), (0.875, 0.875)] {
        let Some(w) = bary(t, at(fx, fy)) else {
            return 0.0;
        };
        for j in 0..3 {
            if !w[j].is_finite() {
                return 0.0;
            }
            if w[j] < -FOOTPRINT_REACH {
                // c + s (w - c) >= -REACH, with w - c < 0.
                let room = (c[j] + FOOTPRINT_REACH).max(0.0);
                let fall = c[j] - w[j];
                s = s.min(if fall > 0.0 { room / fall } else { 0.0 });
            }
        }
    }
    s.clamp(0.0, 1.0)
}

/// Footprint position `k` (`0..16`, row order) of texel `(x, y)`: the
/// triangle's plane at the centre of the texel's `k`-th cell of a 4 by 4
/// grid, the grid drawn in towards the texel's centre by
/// [`footprint_scale`] where it would leave the triangle by over
/// [`FOOTPRINT_REACH`]. The points stay affine in the cell (the GPU's
/// paths step from the first along x and y). A triangle with no UV area,
/// or a footprint drawn in to nothing, gives the texel's position.
pub fn footprint_at(mesh: &Mesh, page: &Page, x: u32, y: u32, k: usize) -> V3 {
    let texel = page.at(x, y);
    if !texel.covered() {
        return texel.position;
    }
    let t = &mesh.tris[texel.tri as usize];
    let s = footprint_scale(t, page.size, x, y);
    if s <= 0.0 {
        return texel.position;
    }
    let (kx, ky) = ((k % 4) as f32, (k / 4) as f32);
    // A full footprint takes the cell centres as they are, so a texel the
    // bound leaves alone keeps its points bit for bit.
    let cell = |kk: f32| if s >= 1.0 { (kk + 0.5) / 4.0 } else { 0.5 + s * ((kk + 0.5) / 4.0 - 0.5) };
    let q = [
        (x as f32 + cell(kx)) / page.size[0] as f32,
        (y as f32 + cell(ky)) / page.size[1] as f32,
    ];
    match bary(t, q) {
        Some(w) => blend(w, t.v[0].position, t.v[1].position, t.v[2].position),
        None => texel.position,
    }
}

/// Covered texels of `page` whose footprint [`footprint_scale`] draws in:
/// texels of triangles with almost no UV area for their size in the world.
pub fn held_footprints(mesh: &Mesh, page: &Page) -> usize {
    let w = page.size[0] as usize;
    page.texels
        .iter()
        .enumerate()
        .filter(|(i, t)| {
            t.covered()
                && footprint_scale(&mesh.tris[t.tri as usize], page.size, (i % w) as u32, (i / w) as u32) < 1.0
        })
        .count()
}

/// The 16 footprint positions of texel `(x, y)`, in row order.
pub fn footprint(mesh: &Mesh, page: &Page, x: u32, y: u32) -> [V3; FOOTPRINT] {
    std::array::from_fn(|k| footprint_at(mesh, page, x, y, k))
}

/// The bitangent of a texel's frame.
pub fn bitangent(t: &Texel) -> V3 {
    scale(
        cross(t.normal, [t.tangent[0], t.tangent[1], t.tangent[2]]),
        t.tangent[3],
    )
}

/// The vertex the shader reads: 64 bytes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 3],
    tri: u32,
    normal: [f32; 3],
    chart: u32,
    tangent: [f32; 4],
    uv: [f32; 2],
    pad: [u32; 2],
}

const ATTRIBUTES: [wgpu::VertexAttribute; 6] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint32,
        offset: 12,
        shader_location: 1,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 16,
        shader_location: 2,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint32,
        offset: 28,
        shader_location: 3,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x4,
        offset: 32,
        shader_location: 4,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: 48,
        shader_location: 5,
    },
];

const POSITION_IDS: [wgpu::TextureFormat; 2] = [
    wgpu::TextureFormat::Rgba32Float,
    wgpu::TextureFormat::Rg32Uint,
];
const FRAME: [wgpu::TextureFormat; 2] = [
    wgpu::TextureFormat::Rgba32Float,
    wgpu::TextureFormat::Rgba32Float,
];

/// The two raster pipelines on one device.
pub struct Rasteriser {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pass_a: wgpu::RenderPipeline,
    pass_b: wgpu::RenderPipeline,
}

impl Rasteriser {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("light bake receivers"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |entry: &str, formats: [wgpu::TextureFormat; 2]| {
            let targets = formats.map(|f| Some(wgpu::ColorTargetState::from(f)));
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("light bake receivers"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<GpuVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &ATTRIBUTES,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            pass_a: pipeline("fs_a", POSITION_IDS),
            pass_b: pipeline("fs_b", FRAME),
            device: device.clone(),
            queue: queue.clone(),
        }
    }

    /// Every page of the mesh at `size`, pages `0..mesh.pages()`.
    pub fn rasterise(&self, mesh: &Mesh, size: [u32; 2]) -> Vec<Page> {
        (0..mesh.pages())
            .map(|p| self.page(mesh, p, size))
            .collect()
    }

    /// One page of the mesh at `size`.
    pub fn page(&self, mesh: &Mesh, page: u32, size: [u32; 2]) -> Page {
        let mut verts = Vec::new();
        for (i, t) in mesh.tris.iter().enumerate() {
            if t.page != page || bary(t, [0.0; 2]).is_none() {
                continue;
            }
            let Some(n) = t.flat_normal() else {
                continue;
            };
            for v in t.v {
                verts.push(GpuVertex {
                    position: v.position,
                    tri: i as u32,
                    normal: n,
                    chart: t.chart,
                    tangent: v.tangent,
                    uv: v.uv,
                    pad: [0; 2],
                });
            }
        }
        let mut texels = vec![Texel::EMPTY; (size[0] * size[1]) as usize];
        if !verts.is_empty() {
            let buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("light bake receivers vertices"),
                    contents: bytemuck::cast_slice(&verts),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let count = verts.len() as u32;
            let [pos, ids] = self.draw(&self.pass_a, &buffer, count, size, POSITION_IDS);
            let [normal, tangent] = self.draw(&self.pass_b, &buffer, count, size, FRAME);
            let pos = bytemuck::pod_collect_to_vec::<u8, [f32; 4]>(&pos);
            let ids = bytemuck::pod_collect_to_vec::<u8, [u32; 2]>(&ids);
            let normal = bytemuck::pod_collect_to_vec::<u8, [f32; 4]>(&normal);
            let tangent = bytemuck::pod_collect_to_vec::<u8, [f32; 4]>(&tangent);
            for (i, t) in texels.iter_mut().enumerate() {
                if ids[i][0] == 0 {
                    continue;
                }
                *t = Texel {
                    tri: ids[i][0] - 1,
                    chart: ids[i][1],
                    position: [pos[i][0], pos[i][1], pos[i][2]],
                    normal: [normal[i][0], normal[i][1], normal[i][2]],
                    tangent: unit_tangent(tangent[i]),
                };
            }
        }
        Page {
            index: page,
            size,
            texels,
        }
    }

    /// One pass over the page's vertices into two targets, read back as
    /// tightly packed bytes.
    fn draw(
        &self,
        pipeline: &wgpu::RenderPipeline,
        vertices: &wgpu::Buffer,
        count: u32,
        size: [u32; 2],
        formats: [wgpu::TextureFormat; 2],
    ) -> [Vec<u8>; 2] {
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let targets = formats.map(|format| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("light bake receivers target"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        });
        let views = targets
            .each_ref()
            .map(|t| t.create_view(&Default::default()));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let attachment = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("light bake receivers"),
                color_attachments: &[attachment(&views[0]), attachment(&views[1])],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..count, 0..1);
        }
        // Both formats are 16 or 8 bytes a texel.
        let reads = formats.map(|f| {
            let row = size[0] * f.block_copy_size(None).expect("a colour format");
            let pitch = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("light bake receivers read back"),
                size: pitch as u64 * size[1] as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            (buffer, row, pitch)
        });
        for (target, (buffer, _, pitch)) in targets.iter().zip(&reads) {
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(*pitch),
                        rows_per_image: Some(size[1]),
                    },
                },
                extent,
            );
        }
        self.queue.submit([encoder.finish()]);
        for (buffer, _, _) in &reads {
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.expect("map the receivers"));
        }
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("wait for the receivers");
        reads.map(|(buffer, row, pitch)| {
            let mut out = Vec::with_capacity((row * size[1]) as usize);
            {
                let data = buffer.slice(..).get_mapped_range().expect("mapped");
                for r in data.chunks_exact(pitch as usize) {
                    out.extend_from_slice(&r[..row as usize]);
                }
            }
            buffer.unmap();
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::length;

    /// Barycentrics of `p` in triangle `t`'s world positions, in the
    /// plane `z = 0` the tests' triangles lie in.
    fn world_bary(t: &MeshTri, p: V3) -> [f32; 3] {
        let [a, b, c] = t.v.map(|v| v.position);
        let det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        let w1 = ((p[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (p[1] - a[1])) / det;
        let w2 = ((b[0] - a[0]) * (p[1] - a[1]) - (p[0] - a[0]) * (b[1] - a[1])) / det;
        [1.0 - w1 - w2, w1, w2]
    }

    /// The defect class read as Uprising's black wedges: a triangle 20 units
    /// across in the world but under a texel across in UV (its lightmap
    /// coordinates nearly collinear) mapped a texel's cell onto tens of
    /// units of its plane, so the footprint left the triangle by many
    /// times its size, into the rock around it. The footprint is drawn in
    /// to stay within [`FOOTPRINT_REACH`] of the triangle, and stays affine
    /// in the cell (the GPU's paths step from the first point).
    #[test]
    fn a_sliver_in_uv_keeps_its_footprint_near_its_triangle() {
        let v = |position: V3, uv: [f32; 2]| Vertex {
            position,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv,
        };
        // Row 8's centres are at v = 0.53125; the sliver spans v = 0.525
        // to 0.5375 (a fifth of a texel), over 20 units in the world.
        let tri = MeshTri {
            v: [
                v([0.0, 0.0, 0.0], [0.1, 0.525]),
                v([10.0, 0.0, 0.0], [0.9, 0.525]),
                v([5.0, 20.0, 0.0], [0.5, 0.5375]),
            ],
            page: 0,
            chart: 0,
        };
        let mesh = Mesh { tris: vec![tri] };
        let page = reference(&mesh, 0, [16, 16]);
        let (x, y) = (8, 8);
        assert!(page.at(x, y).covered());
        // The full footprint's first corner is 1.4 triangles below the
        // sliver's long edge: 27 units off the surface the texel shows.
        let full = bary(&mesh.tris[0], [(8.0 + 0.125) / 16.0, (8.0 + 0.125) / 16.0]).unwrap();
        assert!(full.iter().any(|&w| w < -1.0), "the unbounded corner {full:?}");
        let s = footprint_scale(&mesh.tris[0], page.size, x, y);
        assert!(s > 0.0 && s < 1.0, "scale {s}");
        assert!(held_footprints(&mesh, &page) > 0);
        let f = footprint(&mesh, &page, x, y);
        for (k, p) in f.iter().enumerate() {
            let w = world_bary(&mesh.tris[0], *p);
            assert!(
                w.iter().all(|&w| w >= -FOOTPRINT_REACH - 1e-3),
                "point {k} at {p:?}: barycentrics {w:?}"
            );
        }
        // Affine in the cell: corner plus steps along x and y.
        let (du, dv) = (sub(f[1], f[0]), sub(f[4], f[0]));
        for (k, p) in f.iter().enumerate() {
            let want = add(f[0], add(scale(du, (k % 4) as f32), scale(dv, (k / 4) as f32)));
            assert!(length(sub(*p, want)) < 1e-3, "point {k}: {p:?} against {want:?}");
        }
    }

    /// Triangles many texels across keep every footprint whole, a chart's
    /// edge texels included: the bound changes nothing there.
    #[test]
    fn a_wide_triangle_keeps_its_full_footprint() {
        let mesh = Mesh {
            tris: quad_pair(0, 5, 0.0),
        };
        let page = reference(&mesh, 0, [16, 16]);
        assert!(page.covered() > 50);
        assert_eq!(held_footprints(&mesh, &page), 0);
        // Texels on the diagonal still reach past their triangle into the
        // other, as a full footprint does.
        let reaching = (0..16u32)
            .flat_map(|y| (0..16u32).map(move |x| (x, y)))
            .filter(|&(x, y)| page.at(x, y).covered())
            .filter(|&(x, y)| {
                let t = &mesh.tris[page.at(x, y).tri as usize];
                footprint(&mesh, &page, x, y)
                    .iter()
                    .any(|p| world_bary(t, *p).iter().any(|&w| w < 0.0))
            })
            .count();
        assert!(reaching > 0);
    }

    /// A floor quad pair (two triangles) at `z = height`, its UVs a
    /// rectangle off the texel grid so no texel centre sits on an edge or
    /// the diagonal.
    fn quad_pair(page: u32, chart: u32, height: f32) -> Vec<MeshTri> {
        let uv = [
            [0.1234, 0.1567],
            [0.8123, 0.1567],
            [0.8123, 0.7891],
            [0.1234, 0.7891],
        ];
        let p = uv.map(|q| [q[0] * 10.0, q[1] * 10.0, height]);
        let v = |i: usize| Vertex {
            position: p[i],
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: uv[i],
        };
        vec![
            MeshTri {
                v: [v(0), v(1), v(2)],
                page,
                chart,
            },
            MeshTri {
                v: [v(0), v(2), v(3)],
                page,
                chart,
            },
        ]
    }

    #[test]
    fn the_reference_covers_the_quad_and_finds_its_texels() {
        let mesh = Mesh {
            tris: quad_pair(0, 5, 1.0),
        };
        let page = reference(&mesh, 0, [16, 16]);
        let t = page.at(8, 8);
        assert!(t.covered() && t.chart == 5);
        assert!((t.position[2] - 1.0).abs() < 1e-6);
        assert!((t.position[0] - 8.5 / 16.0 * 10.0).abs() < 1e-4);
        assert_eq!(t.normal, [0.0, 0.0, 1.0]);
        assert!(!page.at(0, 0).covered() && !page.at(15, 15).covered());
        let f = footprint(&mesh, &page, 8, 8);
        assert!(f.iter().all(|p| (p[2] - 1.0).abs() < 1e-6));
        let mean = f.iter().map(|p| p[0]).sum::<f32>() / 16.0;
        assert!((mean - t.position[0]).abs() < 1e-4);
    }

    /// The slice's raster proof: the GPU's coverage and everything it
    /// stores equal the reference's on an invented quad pair, over two
    /// pages. Skips with no GPU device.
    #[test]
    fn the_gpu_raster_equals_the_reference() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let mut tris = quad_pair(0, 5, 1.0);
        tris.extend(quad_pair(1, 9, 2.0));
        let mesh = Mesh { tris };
        let size = [48, 40];
        let gpu = Rasteriser::new(&ctx.device, &ctx.queue).rasterise(&mesh, size);
        assert_eq!(gpu.len(), 2);
        for (p, got) in gpu.iter().enumerate() {
            let want = reference(&mesh, p as u32, size);
            assert!(want.covered() > 500, "{} covered", want.covered());
            assert_eq!(got.covered(), want.covered(), "page {p} coverage");
            for (i, (g, w)) in got.texels.iter().zip(&want.texels).enumerate() {
                assert_eq!(g.covered(), w.covered(), "page {p} texel {i}");
                if !w.covered() {
                    continue;
                }
                assert_eq!((g.tri, g.chart), (w.tri, w.chart), "page {p} texel {i}");
                for k in 0..3 {
                    // The GPU snaps vertices to its sub-pixel grid: a
                    // position may part by about 1/80 of a texel (here
                    // 3e-4), so the bar is a tenth of a texel.
                    assert!(
                        (g.position[k] - w.position[k]).abs() < 2e-3,
                        "page {p} texel {i} position {:?} vs {:?}",
                        g.position,
                        w.position
                    );
                    assert!((g.normal[k] - w.normal[k]).abs() < 1e-4);
                    assert!((g.tangent[k] - w.tangent[k]).abs() < 1e-4);
                }
                assert!((g.tangent[3] - w.tangent[3]).abs() < 1e-4);
            }
        }
    }
}
