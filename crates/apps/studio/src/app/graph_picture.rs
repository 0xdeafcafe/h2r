//! The picture of a shader graph on a shape: a ball, a flat sheet or a
//! model of the game, drawn on Studio's own device with the program the
//! graph compiles to (docs/tools/shader-edit/shader-documents.md). The
//! Material screen shows it as the graph changes, small ones on the nodes
//! among them, and `shader.graph.render` writes it to a file.
//!
//! The host is `shader_edit::graph::HOST_PREVIEW`: a camera and no fog.
//! The light is [`ObjectBlock`]'s and the reflection a plain sky of our
//! own ([`sky`]), so a picture is how the material behaves and not how a
//! level lights it.

use std::collections::HashMap;

use map::TagId;
use native_render::gpu::Image;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{self, Piece};
use shader_edit::graph::{
    Cover, End, Graph, HOST_PREVIEW, Kind, Look, MAX_TEXTURES, ObjectBlock, Op, Program,
    material_bytes, sampler_binding, texture_binding,
};
use wgpu::util::DeviceExt;

use super::edited_map::AnyMap;
use super::{App, tag_api};

/// The game's textures are drawn as they are held, with no sRGB step.
pub const FORMAT: wgpu::TextureFormat = scenario_edit::render::UI_FORMAT;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// What a pixel's edges are smoothed from.
const SAMPLES: u32 = 4;
/// Pipelines kept. A graph of every node drawn small has 256.
const PIPELINES: usize = 384;
/// The colour behind the shape.
pub const BACKGROUND: [f64; 3] = [0.082, 0.086, 0.098];
/// The picture a part of a model not under the graph draws from.
const SKIN: &str = "skin";

// ---------------------------------------------------------------- shapes

/// A corner, as `GraphVertex` declares it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub binormal: [f32; 3],
    pub tangent: [f32; 3],
    pub uv: [f32; 2],
}

const STRIDE: u64 = 104;

impl Vertex {
    fn write(&self, out: &mut Vec<u8>) {
        let mut put = |v: &[f32]| out.extend(v.iter().flat_map(|x| x.to_le_bytes()));
        put(&self.position);
        put(&self.normal);
        put(&self.binormal);
        put(&self.tangent);
        put(&self.uv);
        // All of it is on node 0 of a palette of one.
        out.extend([0u8; 16]);
        for lane in [1.0f32, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0] {
            out.extend(lane.to_le_bytes());
        }
    }
}

/// Triangles of one material.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub material: u16,
    pub first: u32,
    pub count: u32,
    /// Whether the model marks it see-through. It is drawn under the graph
    /// alone.
    pub clear: bool,
}

/// A shape to draw on.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
    /// The materials' own pictures, for the parts not under the graph.
    pub skins: HashMap<u16, Image>,
    /// The shaders the model has now, by material.
    pub shaders: Vec<(u16, Option<String>)>,
    pub bounds: ([f32; 3], [f32; 3]),
}

impl Mesh {
    /// A ball one unit in radius, its picture once around it.
    pub fn ball() -> Self {
        Self::section(&preview::sphere())
    }

    /// A flat square, its picture once across it.
    pub fn sheet() -> Self {
        Self::section(&preview::quad())
    }

    fn section(s: &native_render::world::SectionInput) -> Self {
        let vertices: Vec<Vertex> = (0..s.positions.len())
            .map(|i| Vertex {
                position: s.positions[i],
                normal: s.normals[i],
                binormal: s.binormals[i],
                tangent: s.tangents[i],
                uv: s.uvs[i],
            })
            .collect();
        let indices: Vec<u32> = s
            .parts
            .iter()
            .flat_map(|p| &p.triangles)
            .flatten()
            .copied()
            .collect();
        let count = indices.len() as u32;
        let parts = vec![Part {
            material: 0,
            first: 0,
            count,
            clear: false,
        }];
        Self {
            bounds: bounds(&vertices),
            vertices,
            indices,
            parts,
            ..Self::default()
        }
    }

    /// A model of the game at rest.
    pub fn of(piece: &Piece) -> Self {
        let model = &piece.model.model;
        let mut vertices: Vec<Vertex> = model
            .vertices
            .iter()
            .map(|v| Vertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
                ..Vertex::default()
            })
            .collect();
        let mut indices = model.indices.clone();
        face_out(&vertices, &mut indices);
        lay_frames(&mut vertices, &indices);
        let part = |clear: bool| {
            move |d: &native_render::model::ModelDraw| Part {
                material: d.material,
                first: d.first_index,
                count: d.index_count,
                clear,
            }
        };
        let mut parts: Vec<Part> = model.draws.iter().map(part(false)).collect();
        parts.extend(model.transparents.iter().map(part(true)));
        let skins = piece
            .model
            .base_materials()
            .filter_map(|m| Some((m, piece.model.base_map(m)?.clone())))
            .collect();
        Self {
            bounds: bounds(&vertices),
            vertices,
            indices,
            parts,
            skins,
            shaders: Vec::new(),
        }
    }
}

fn bounds(vertices: &[Vertex]) -> ([f32; 3], [f32; 3]) {
    let mut found = vertices
        .iter()
        .map(|v| v.position)
        .filter(|p| p.iter().all(|x| x.is_finite()));
    let Some(first) = found.next() else {
        return ([-1.0; 3], [1.0; 3]);
    };
    found.fold((first, first), |(lo, hi), p| {
        (
            std::array::from_fn(|k| lo[k].min(p[k])),
            std::array::from_fn(|k| hi[k].max(p[k])),
        )
    })
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `v` one unit long, or `or` where it has no length.
fn unit(v: [f32; 3], or: [f32; 3]) -> [f32; 3] {
    let long = dot(v, v).sqrt();
    if long > 1e-12 && long.is_finite() {
        v.map(|x| x / long)
    } else {
        or
    }
}

fn corners<'a>(vertices: &'a [Vertex], t: &[u32]) -> Option<[&'a Vertex; 3]> {
    let at = |k: usize| vertices.get(*t.get(k)? as usize);
    Some([at(0)?, at(1)?, at(2)?])
}

/// Turns every triangle over when most of them are wound against their
/// corners' normals, so the front of a model is the side that is lit.
fn face_out(vertices: &[Vertex], indices: &mut [u32]) {
    let mut with = 0i64;
    for t in indices.chunks_exact(3) {
        let Some([a, b, c]) = corners(vertices, t) else {
            continue;
        };
        let face = cross(sub(b.position, a.position), sub(c.position, a.position));
        let out: [f32; 3] = std::array::from_fn(|k| a.normal[k] + b.normal[k] + c.normal[k]);
        let d = dot(face, out);
        with += i64::from(d > 0.0) - i64::from(d < 0.0);
    }
    if with < 0 {
        for t in indices.chunks_exact_mut(3) {
            t.swap(1, 2);
        }
    }
}

/// The way across and up the picture at each corner, from its triangles:
/// the tangent along +u and the binormal along -v, square to the normal.
fn lay_frames(vertices: &mut [Vertex], indices: &[u32]) {
    let mut across = vec![[0.0f32; 3]; vertices.len()];
    let mut up = vec![[0.0f32; 3]; vertices.len()];
    for t in indices.chunks_exact(3) {
        let Some([a, b, c]) = corners(vertices, t) else {
            continue;
        };
        let (e, f) = (sub(b.position, a.position), sub(c.position, a.position));
        let (du1, dv1) = (b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]);
        let (du2, dv2) = (c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]);
        let turn = (du1 * dv2 - du2 * dv1).signum();
        // Longer where the triangle is bigger, so big ones count for more.
        let tangent: [f32; 3] = std::array::from_fn(|k| (e[k] * dv2 - f[k] * dv1) * turn);
        let binormal: [f32; 3] = std::array::from_fn(|k| (e[k] * du2 - f[k] * du1) * turn);
        for &i in t {
            for k in 0..3 {
                across[i as usize][k] += tangent[k];
                up[i as usize][k] += binormal[k];
            }
        }
    }
    for (i, v) in vertices.iter_mut().enumerate() {
        let n = unit(v.normal, [0.0, 0.0, 1.0]);
        let flat = |d: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| d[k] - n[k] * dot(d, n)) };
        let spare = if n[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        v.tangent = unit(flat(across[i]), unit(cross(spare, n), [1.0, 0.0, 0.0]));
        let square = cross(n, v.tangent);
        // A picture mirrored on the model keeps its own way up.
        v.binormal = if dot(square, up[i]) < 0.0 {
            square.map(|x| -x)
        } else {
            square
        };
    }
}

// ------------------------------------------------------------ on the GPU

struct OnGpuPart {
    part: Part,
    skin: Option<wgpu::BindGroup>,
}

/// A shape as the device holds it.
pub struct Shape {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    parts: Vec<OnGpuPart>,
    pub bounds: ([f32; 3], [f32; 3]),
    /// [`Mesh::shaders`].
    pub shaders: Vec<(u16, Option<String>)>,
}

/// A picture drawn into, kept while it is shown.
pub struct Target {
    pub size: [u32; 2],
    colour: wgpu::Texture,
    pub view: wgpu::TextureView,
    many: wgpu::TextureView,
    depth: wgpu::TextureView,
}

impl Target {
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let size = size.map(|s| s.clamp(8, 4096));
        let make = |label, format, sample_count, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        use wgpu::TextureUsages as U;
        let colour = make(
            "shader graph picture",
            FORMAT,
            1,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC,
        );
        let many = make(
            "shader graph samples",
            FORMAT,
            SAMPLES,
            U::RENDER_ATTACHMENT,
        );
        let depth = make("shader graph depth", DEPTH, SAMPLES, U::RENDER_ATTACHMENT);
        Self {
            size,
            view: colour.create_view(&Default::default()),
            many: many.create_view(&Default::default()),
            depth: depth.create_view(&Default::default()),
            colour,
        }
    }

    /// The picture, for a read back.
    pub fn colour(&self) -> &wgpu::Texture {
        &self.colour
    }
}

/// What the graph is drawn with, and where on the model.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub program: &'a Program,
    pub values: &'a [[f32; 4]],
    /// The one material it goes on; every part without.
    pub on: Option<u16>,
}

struct Made {
    pipeline: wgpu::RenderPipeline,
    used: u64,
}

/// The device's side of every picture: the pipelines and pictures already
/// made, which the big picture and the nodes' small ones share.
pub struct Painter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    groups: [wgpu::BindGroupLayout; 3],
    layout: wgpu::PipelineLayout,
    pipelines: HashMap<(String, Look), Made>,
    pictures: HashMap<String, Option<wgpu::TextureView>>,
    blank: wgpu::TextureView,
    sky: wgpu::TextureView,
    samplers: [wgpu::Sampler; 2],
    palette: wgpu::Buffer,
    skin: Option<Program>,
    draws: u64,
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    contents: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage,
    })
}

/// The program for a part that keeps its own look: its picture, lit.
fn skin_program() -> Option<Program> {
    let mut doc = shader_edit::graph::Document::open(Graph::new(SKIN)).ok()?;
    let surface = doc.graph().surface()?.id;
    let kind = Kind::Texture {
        picture: SKIN.to_owned(),
        repeat: true,
    };
    let node = *doc
        .apply(&Op::Add {
            kind,
            at: [-300.0, 0.0],
        })
        .ok()?
        .nodes
        .first()?;
    let (from, to) = (End::new(node, "colour"), End::new(surface, "colour"));
    doc.apply(&Op::Connect { from, to }).ok()?;
    doc.graph().compile().ok()
}

impl Painter {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        use wgpu::ShaderStages as S;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let texture = |view_dimension| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        };
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let group = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let mut material = vec![entry(0, S::VERTEX_FRAGMENT, uniform)];
        for i in 0..MAX_TEXTURES {
            material.push(entry(
                texture_binding(i),
                S::FRAGMENT,
                texture(wgpu::TextureViewDimension::D2),
            ));
            material.push(entry(sampler_binding(i), S::FRAGMENT, sampler));
        }
        let rows = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let groups = [
            group(
                "shader graph host",
                &[entry(0, S::VERTEX_FRAGMENT, uniform)],
            ),
            group("shader graph material", &material),
            group(
                "shader graph object",
                &[
                    entry(0, S::VERTEX, rows),
                    entry(1, S::VERTEX_FRAGMENT, uniform),
                    entry(2, S::FRAGMENT, texture(wgpu::TextureViewDimension::Cube)),
                    entry(3, S::FRAGMENT, sampler),
                ],
            ),
        ];
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shader graph"),
            bind_group_layouts: &[Some(&groups[0]), Some(&groups[1]), Some(&groups[2])],
            immediate_size: 0,
        });
        let sampler = |label, edge| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: edge,
                address_mode_v: edge,
                address_mode_w: edge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        let rest: Vec<u8> = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
        ]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
        Self {
            groups,
            layout,
            pipelines: HashMap::new(),
            pictures: HashMap::new(),
            // Mid grey: a colour that says nothing and a bump that is flat.
            blank: native_render::gpu::texture(
                device,
                queue,
                &Image::solid([128, 128, 128, 255]),
                "shader graph blank",
            ),
            sky: sky(device, queue),
            samplers: [
                sampler("shader graph once", wgpu::AddressMode::ClampToEdge),
                sampler("shader graph repeats", wgpu::AddressMode::Repeat),
            ],
            palette: buffer(
                device,
                "shader graph rest",
                &rest,
                wgpu::BufferUsages::STORAGE,
            ),
            skin: skin_program(),
            draws: 0,
            device: device.clone(),
            queue: queue.clone(),
        }
    }

    /// The pictures `program` draws from that have not been asked for yet.
    pub fn wants(&self, program: &Program) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in &program.pictures {
            if !self.pictures.contains_key(&p.path) && !out.contains(&p.path) {
                out.push(p.path.clone());
            }
        }
        out
    }

    /// Takes a picture, or that there is none, which draws grey.
    pub fn take(&mut self, path: &str, image: Option<&Image>) {
        let view = image.map(|i| {
            native_render::gpu::texture(&self.device, &self.queue, i, "shader graph picture")
        });
        self.pictures.insert(path.to_owned(), view);
    }

    /// Whether `program` draws from a picture that is not there.
    pub fn lacks<'p>(&self, program: &'p Program) -> Vec<&'p str> {
        let gone = |p: &&shader_edit::graph::Picture| {
            matches!(self.pictures.get(&p.path), None | Some(None))
        };
        program
            .pictures
            .iter()
            .filter(gone)
            .map(|p| p.path.as_str())
            .collect()
    }

    /// Lets the pictures go, for a map that changed.
    pub fn forget_pictures(&mut self) {
        self.pictures.clear();
    }

    /// `mesh` on the device.
    pub fn shape(&self, mesh: &Mesh) -> Shape {
        let mut bytes = Vec::with_capacity(mesh.vertices.len() * STRIDE as usize);
        for v in &mesh.vertices {
            v.write(&mut bytes);
        }
        let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let skin = |part: &Part| {
            let image = mesh.skins.get(&part.material)?;
            let view =
                native_render::gpu::texture(&self.device, &self.queue, image, "shader graph skin");
            Some(self.material(&[[0.0; 4]], &[(&view, true)]))
        };
        Shape {
            vertices: buffer(
                &self.device,
                "shader graph shape",
                &bytes,
                wgpu::BufferUsages::VERTEX,
            ),
            indices: buffer(
                &self.device,
                "shader graph triangles",
                &indices,
                wgpu::BufferUsages::INDEX,
            ),
            parts: mesh
                .parts
                .iter()
                .map(|part| OnGpuPart {
                    skin: skin(part),
                    part: part.clone(),
                })
                .collect(),
            bounds: mesh.bounds,
            shaders: mesh.shaders.clone(),
        }
    }

    /// Bind group 1: the values and up to eight pictures, each with whether
    /// it repeats.
    fn material(
        &self,
        values: &[[f32; 4]],
        pictures: &[(&wgpu::TextureView, bool)],
    ) -> wgpu::BindGroup {
        let values = buffer(
            &self.device,
            "shader graph values",
            &material_bytes(values),
            wgpu::BufferUsages::UNIFORM,
        );
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: values.as_entire_binding(),
        }];
        for i in 0..MAX_TEXTURES {
            let (view, repeat) = pictures.get(i).copied().unwrap_or((&self.blank, true));
            entries.push(wgpu::BindGroupEntry {
                binding: texture_binding(i),
                resource: wgpu::BindingResource::TextureView(view),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: sampler_binding(i),
                resource: wgpu::BindingResource::Sampler(&self.samplers[usize::from(repeat)]),
            });
        }
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shader graph material"),
            layout: &self.groups[1],
            entries: &entries,
        })
    }

    /// Whether `program` can be drawn without compiling it first, which
    /// takes a few milliseconds.
    pub fn is_ready(&self, program: &Program) -> bool {
        self.pipelines
            .contains_key(&(program.wgsl.clone(), program.look))
    }

    fn pipeline(&mut self, program: &Program) -> wgpu::RenderPipeline {
        let used = self.draws;
        let key = (program.wgsl.clone(), program.look);
        if let Some(made) = self.pipelines.get_mut(&key) {
            made.used = used;
            return made.pipeline.clone();
        }
        if self.pipelines.len() >= PIPELINES {
            let mut ages: Vec<u64> = self.pipelines.values().map(|m| m.used).collect();
            ages.sort_unstable();
            let old = ages[ages.len() / 2];
            self.pipelines.retain(|_, m| m.used > old);
        }
        let pipeline = make_pipeline(&self.device, &self.layout, program);
        self.pipelines.insert(
            key,
            Made {
                pipeline: pipeline.clone(),
                used,
            },
        );
        pipeline
    }

    /// Draws `shape` into `target`: the parts the graph is on with it, the
    /// others as they are. With nothing shown, every part is as it is. The
    /// eye of `object` is the camera's.
    pub fn draw(
        &mut self,
        target: &Target,
        shape: &Shape,
        shown: Option<Shown<'_>>,
        camera: &Camera,
        object: &ObjectBlock,
        back: [f64; 3],
    ) {
        self.draw_on(target, shape, shown, camera, object, back, false);
    }

    pub(crate) fn draw_on(
        &mut self, target: &Target, shape: &Shape, shown: Option<Shown<'_>>, camera: &Camera,
        object: &ObjectBlock, back: [f64; 3], grid: bool,
    ) {
        self.draws += 1;
        let aspect = target.size[0] as f32 / target.size[1] as f32;
        let clip: Vec<u8> = camera
            .view_proj(aspect)
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let uniform = wgpu::BufferUsages::UNIFORM;
        let clip = buffer(&self.device, "shader graph camera", &clip, uniform);
        let block = ObjectBlock {
            eye: camera.eye(),
            ..*object
        }
        .to_bytes();
        let block = buffer(&self.device, "shader graph object", &block, uniform);
        let host = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shader graph host"),
            layout: &self.groups[0],
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: clip.as_entire_binding(),
            }],
        });
        let object = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shader graph object"),
            layout: &self.groups[2],
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.palette.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: block.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.sky),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.samplers[0]),
                },
            ],
        });
        let graph = shown.map(|s| {
            let pictures: Vec<(&wgpu::TextureView, bool)> = s
                .program
                .pictures
                .iter()
                .map(|p| {
                    (
                        self.pictures
                            .get(&p.path)
                            .and_then(Option::as_ref)
                            .unwrap_or(&self.blank),
                        p.repeat,
                    )
                })
                .collect();
            (s, self.material(s.values, &pictures))
        });
        let graph = graph.map(|(s, material)| (s, self.pipeline(s.program), material));
        let plain = self.skin.take();
        let skin = plain
            .as_ref()
            .map(|p| (self.pipeline(p), self.material(&[[0.0; 4]], &[])));
        self.skin = plain;

        let under = |p: &Part| {
            graph
                .as_ref()
                .is_some_and(|(s, ..)| s.on.is_none_or(|m| m == p.material))
        };
        let [r, g, b] = back;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("shader graph picture"),
            });
        if grid {
            let view = scenario_edit::native_view::render_camera(camera, target.size);
            super::pose_backdrop_gpu::paint_grid(&self.device, &mut encoder, &target.many, FORMAT, target.size, view, Some(shape.bounds), SAMPLES);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shader graph picture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.many,
                    depth_slice: None,
                    resolve_target: Some(&target.view),
                    ops: wgpu::Operations {
                        load: if grid { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }) },
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &host, &[]);
            pass.set_bind_group(2, &object, &[]);
            pass.set_vertex_buffer(0, shape.vertices.slice(..));
            pass.set_index_buffer(shape.indices.slice(..), wgpu::IndexFormat::Uint32);
            let range = |p: &Part| p.first..p.first + p.count;
            if let Some((pipeline, bare)) = &skin {
                pass.set_pipeline(pipeline);
                for p in shape
                    .parts
                    .iter()
                    .filter(|p| !under(&p.part) && !p.part.clear)
                {
                    pass.set_bind_group(1, p.skin.as_ref().unwrap_or(bare), &[]);
                    pass.draw_indexed(range(&p.part), 0, 0..1);
                }
            }
            if let Some((_, pipeline, material)) = &graph {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(1, material, &[]);
                // A see-through surface is drawn after everything, as the
                // game does, the parts the model marks last of all.
                for clear in [false, true] {
                    for p in shape
                        .parts
                        .iter()
                        .filter(|p| under(&p.part) && p.part.clear == clear)
                    {
                        pass.draw_indexed(range(&p.part), 0, 0..1);
                    }
                }
            }
        }
        self.queue.submit([encoder.finish()]);
    }
}

fn make_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    program: &Program,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("shader graph"),
        source: wgpu::ShaderSource::Wgsl(program.module(HOST_PREVIEW).into()),
    });
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Float32x2,
        5 => Uint32x4, 6 => Float32x4, 7 => Float32x4
    ];
    let keep = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    let over = |src_factor, dst_factor| {
        let color = wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        Some(wgpu::BlendState { color, alpha: keep })
    };
    let blend = match program.look.cover {
        Cover::Solid | Cover::CutOut => None,
        Cover::Blend => over(
            wgpu::BlendFactor::SrcAlpha,
            wgpu::BlendFactor::OneMinusSrcAlpha,
        ),
        Cover::Add => over(wgpu::BlendFactor::One, wgpu::BlendFactor::One),
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("shader graph"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_object"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: STRIDE,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: (!program.look.two_sided).then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(program.look.cover.is_solid()),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: FORMAT,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

// --------------------------------------------------------------- the sky

const SKY: u32 = 64;

/// The sky's colour along `way`: ground below, a bright band at the
/// horizon, and one soft window on the light's side.
fn sky_colour(way: [f32; 3]) -> [u8; 4] {
    let way = unit(way, [0.0, 0.0, 1.0]);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    };
    let up = way[2];
    let base = if up > 0.0 {
        mix([0.62, 0.66, 0.70], [0.20, 0.27, 0.38], up.sqrt())
    } else {
        mix([0.34, 0.32, 0.29], [0.10, 0.09, 0.08], (-up).sqrt())
    };
    let window = ((dot(way, ObjectBlock::default().key_direction) - 0.93) / 0.03).clamp(0.0, 1.0);
    let [r, g, b] =
        mix(base, [1.0, 0.98, 0.94], window).map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    [r, g, b, 255]
}

/// The way the middle of a face's texel looks, `u` and `v` from -1 to 1.
fn sky_way(face: u32, u: f32, v: f32) -> [f32; 3] {
    match face {
        0 => [1.0, -v, -u],
        1 => [-1.0, -v, u],
        2 => [u, 1.0, v],
        3 => [u, -1.0, -v],
        4 => [u, -v, 1.0],
        _ => [-u, -v, -1.0],
    }
}

fn sky(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let mut texels = Vec::with_capacity((SKY * SKY * 24) as usize);
    let middle = |i: u32| (i as f32 + 0.5) / SKY as f32 * 2.0 - 1.0;
    for face in 0..6 {
        for y in 0..SKY {
            for x in 0..SKY {
                texels.extend(sky_colour(sky_way(face, middle(x), middle(y))));
            }
        }
    }
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("shader graph sky"),
            size: wgpu::Extent3d {
                width: SKY,
                height: SKY,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &texels,
    );
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::Cube),
        ..Default::default()
    })
}

// ----------------------------------------------------------- from the map

#[cfg(feature = "native")]
impl App {
    /// The bitmaps `paths` name, from the shown map, each with why it is
    /// not there when it is not.
    pub(crate) fn graph_images(&self, paths: &[String]) -> Vec<(String, Result<Image, String>)> {
        if paths.is_empty() {
            return Vec::new();
        }
        let open = self
            .open_shown_map()
            .and_then(|map| Ok((map, self.shown_raw_files()?)));
        let mut open = open.map_err(|e| format!("{e}: a picture is a bitmap of the open map"));
        let mut read = |path: &str| {
            let (map, files) = open.as_mut().map_err(|e| e.clone())?;
            let id = tag_api::find_tag(self.shown_tags(), &format!("bitm:{path}"))
                .ok_or_else(|| format!("this map has no picture {path}"))?;
            read_image(map, files, id).ok_or_else(|| format!("{path} did not decode"))
        };
        paths.iter().map(|p| (p.clone(), read(p))).collect()
    }

    /// The model of `object` as a shape, with the shaders it has now.
    pub(crate) fn graph_mesh(&self, object: TagId) -> Result<Mesh, String> {
        let mut map = self.open_shown_map_edited()?;
        let mut files = self.shown_raw_files()?;
        read_mesh(&mut map, &mut files, object)
    }
}

/// The first image of bitmap `id`, as the game decodes it.
pub(crate) fn read_image(
    map: &mut AnyMap,
    files: &mut assets::ResourceFiles,
    id: TagId,
) -> Option<Image> {
    native_render::load::decode_first(map, files, id)
}

/// One mark of bitmap `id`, as a decal lays it: its first sequence's first
/// sprite, cut out of the image it is in. A bitmap with no sprites is a mark
/// as it is.
pub(crate) fn read_mark(
    map: &mut AnyMap,
    files: &mut assets::ResourceFiles,
    id: TagId,
) -> Option<Image> {
    let sprite = match tags::DecodedTag::read(map, id).ok()?.data {
        tags::TagData::Bitmap(b) => b.sequences.first().and_then(|s| s.sprites.first()).map(|p| (p.image_index, p.bounds)),
        _ => None,
    };
    let Some((index, bounds)) = sprite else {
        return read_image(map, files, id);
    };
    let image = native_render::load::decode_image(map, files, id, usize::try_from(index).unwrap_or(0))?;
    Some(cut_out(&image, bounds))
}

/// The part of `image` in `[left, right, top, bottom]`, each from 0 to 1. The
/// whole image when that is no part of it.
fn cut_out(image: &Image, bounds: [f32; 4]) -> Image {
    let at = |v: f32, size: u32| (v.clamp(0.0, 1.0) * size as f32).round() as u32;
    let [left, right] = [bounds[0], bounds[1]].map(|v| at(v, image.width));
    let [top, bottom] = [bounds[2], bounds[3]].map(|v| at(v, image.height));
    if left >= right || top >= bottom {
        return image.clone();
    }
    let row = image.width as usize * 4;
    let across = left as usize * 4..right as usize * 4;
    let rgba = image.rgba.chunks_exact(row).take(bottom as usize).skip(top as usize).flat_map(|r| &r[across.clone()]).copied().collect();
    Image::from_rgba(right - left, bottom - top, rgba, Vec::new())
}

/// The model of `object` as a shape, with the shaders it has now.
pub(crate) fn read_mesh(
    map: &mut AnyMap,
    files: &mut assets::ResourceFiles,
    object: TagId,
) -> Result<Mesh, String> {
    let ctx = tags::object::Context::read(map).map_err(|e| e.to_string())?;
    let piece = preview::object(map, &ctx, files, object, None)?;
    let mut mesh = Mesh::of(&piece);
    if mesh.indices.is_empty() {
        return Err("its model has no triangles".into());
    }
    let rows = preview::parts(map, files, piece.mode).unwrap_or_default();
    for m in mesh.parts.iter().map(|p| p.material) {
        if mesh.shaders.iter().all(|(known, _)| *known != m) {
            let shader = rows
                .iter()
                .find(|r| r.material == m)
                .and_then(|r| r.shader_name.clone());
            mesh.shaders.push((m, shader));
        }
    }
    mesh.shaders.sort_by_key(|(m, _)| *m);
    Ok(mesh)
}

#[cfg(test)]
#[path = "graph_picture_tests.rs"]
mod tests;
