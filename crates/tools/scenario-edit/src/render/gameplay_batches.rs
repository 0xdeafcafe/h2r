//! The gameplay annotations' three batch classes on the GPU
//! (docs/apps/studio/view-gameplay-objects.md, "Staying light over the
//! render"): fills and glyphs through the overlay face pipelines, wires
//! as screen-width quads (six vertices per instance), one draw per
//! nonempty class and one more per class with x-ray. Each class keeps a
//! growing buffer that an upload rewrites in place.
use std::cell::Cell;

use super::{COLOR_FORMAT, DEPTH_FORMAT, OverlayPipelines, Viewport};
use crate::gameplay_view::{Batches, GameplayStats, Wire};
use crate::marker_view::game_markers::look;

/// The wire quads: the segment's ends projected, clipped to the near
/// plane, and pushed out half the width plus `FEATHER` (one) pixel either
/// side. The fragment's coverage is the overlap of its one-pixel footprint
/// with the line's width, measured from the centre line, so each edge
/// fades over a pixel instead of stepping, and a line under a pixel wide
/// draws as a fainter hairline rather than a broken one. The depth is the
/// native depth rule of the overlay shader (`render::SHADER`).
///
/// Behind the scene (the occluded pipeline), a zone's edge
/// ([`Wire::seen_through`], its mark in `b`'s w) draws dashed at
/// `ZONE_HIDDEN` of its alpha whatever x-ray says; any other wire draws
/// there only with x-ray (the screen uniform's z), solid at a quarter.
/// `ZONE_HIDDEN`, `DASH_PERIOD` and `DASH_ON` are filled from
/// `game_markers::look` ([`wire_shader`]).
const WIRE_SHADER: &str = r#"
struct U {
    view_proj: mat4x4<f32>, eye: vec4<f32>,
    right: vec4<f32>, up: vec4<f32>, forward: vec4<f32>, lens: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
// The target's size in pixels (xy), and 1 in z with x-ray on.
struct S { size: vec4<f32> };
@group(1) @binding(0) var<uniform> s: S;
const D24: f32 = 16777215.0;
struct O { @location(0) c: vec4<f32>, @builtin(frag_depth) d: f32 };
fn depth_out(clip: vec4<f32>) -> f32 {
    if (u.lens.w < 0.5) { return clip.z; }
    return clamp(floor((1.0 / clip.w) * (D24 * u.lens.z)) / D24, 0.0, 1.0);
}
fn decoded(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((x + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}
// `e`: the fragment's signed distance across the line from its centre,
// in pixels, interpolated in screen space (the quad is a parallelogram in
// pixels, so it is exact); `h`: the line's half width in pixels.
// `t`: the fragment's distance along the line from `a`, in pixels;
// `k`: x, 1 for a zone's edge; y, 1 with x-ray on.
struct V {
    @builtin(position) clip: vec4<f32>,
    @location(0) c: vec4<f32>,
    @location(1) @interpolate(linear) e: f32,
    @location(2) @interpolate(linear) h: f32,
    @location(3) @interpolate(linear) t: f32,
    @location(4) @interpolate(flat) k: vec2<f32>,
};
const FEATHER: f32 = 1.0;
// How much of a one-pixel footprint centred `e` pixels off the centre
// line the line `h` pixels either side of it covers: 1 inside, 0 a pixel
// out, a linear fade between, and at most `2h` for a hairline.
fn coverage(e: f32, h: f32) -> f32 {
    let d = abs(e);
    return clamp(min(d + 0.5, h) - max(d - 0.5, -h), 0.0, 1.0);
}
const NEAR_W: f32 = 0.00001;
// `p` moved along the segment to where it crosses the near plane, when
// it is behind it.
fn near_clip(p: vec4<f32>, q: vec4<f32>) -> vec4<f32> {
    if (p.w >= NEAR_W) { return p; }
    return mix(p, q, (NEAR_W - p.w) / (q.w - p.w));
}
@vertex fn vs(
    @builtin(vertex_index) i: u32,
    @location(0) a: vec4<f32>,
    @location(1) b: vec4<f32>,
    @location(2) c: vec4<f32>,
) -> V {
    var o: V;
    o.c = c;
    o.k = vec2<f32>(select(0.0, 1.0, b.w > 0.5), s.size.z);
    let pa = u.view_proj * vec4<f32>(a.xyz, 1.0);
    let pb = u.view_proj * vec4<f32>(b.xyz, 1.0);
    if (pa.w < NEAR_W && pb.w < NEAR_W) {
        // Wholly behind the eye: outside the clip volume.
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    let qa = near_clip(pa, pb);
    let qb = near_clip(pb, pa);
    let half = s.size.xy * 0.5;
    var d = qb.xy / qb.w * half - qa.xy / qa.w * half;
    let along = length(d);
    if (dot(d, d) < 1e-8) { d = vec2<f32>(1.0, 0.0); }
    // Half the width, and the feather past it for the fade.
    let h = a.w * 0.5;
    let reach = h + FEATHER;
    let n = normalize(vec2<f32>(-d.y, d.x)) * reach / half;
    // Two triangles: (a-, b-, b+) and (a-, b+, a+).
    let at_b = i == 1u || i == 2u || i == 4u;
    let side = select(-1.0, 1.0, i == 2u || i == 4u || i == 5u);
    let p = select(qa, qb, at_b);
    o.clip = vec4<f32>(p.xy + n * side * p.w, p.z, p.w);
    o.e = side * reach;
    o.h = h;
    o.t = select(0.0, along, at_b);
    return o;
}
@fragment fn fs(v: V) -> O {
    return O(vec4<f32>(decoded(v.c.rgb), v.c.a * coverage(v.e, v.h)), depth_out(v.clip));
}
@fragment fn fs_hidden(v: V) -> O {
    let zone = v.k.x > 0.5;
    if (!zone && v.k.y < 0.5) { discard; }
    var share = 0.25;
    if (zone) {
        if (fract(v.t / DASH_PERIOD) * DASH_PERIOD > DASH_ON) { discard; }
        share = ZONE_HIDDEN;
    }
    return O(vec4<f32>(decoded(v.c.rgb), v.c.a * share * coverage(v.e, v.h)), depth_out(v.clip));
}
"#;

/// [`WIRE_SHADER`] with the hidden zone edge's numbers from
/// `game_markers::look` ([`look::ZONE_HIDDEN`], [`look::ZONE_DASH`]).
pub(super) fn wire_shader() -> String {
    let [period, on] = look::ZONE_DASH;
    WIRE_SHADER
        .replace("ZONE_HIDDEN", &format!("{:.4}", look::ZONE_HIDDEN))
        .replace("DASH_PERIOD", &format!("{period:.4}"))
        .replace("DASH_ON", &format!("{on:.4}"))
}

/// One class's buffer: grown to the next power of two when an upload
/// outgrows it, else written in place.
#[derive(Default)]
struct ClassBuffer {
    buffer: Option<wgpu::Buffer>,
    capacity: u64,
    count: u32,
    /// Bytes actually resident in this buffer, including the tail of a
    /// previous, larger draw. Reducing the draw count needs no transfer.
    resident: Vec<u8>,
}

impl ClassBuffer {
    fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &'static str,
        bytes: &[u8],
        count: u32,
        stats: &mut GameplayStats,
    ) {
        self.count = count;
        if bytes.is_empty() {
            return;
        }
        let len = bytes.len() as u64;
        if self.buffer.is_none() || self.capacity < len {
            let capacity = len.next_power_of_two().max(1024);
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: capacity,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.capacity = capacity;
            self.resident.clear();
            stats.allocations += 1;
        }
        let changed = changed_words(&self.resident, bytes);
        if changed.is_empty() {
            return;
        }
        let offset = changed.start as u64;
        let data = &bytes[changed.clone()];
        queue.write_buffer(self.buffer.as_ref().unwrap(), offset, data);
        if self.resident.len() < bytes.len() {
            self.resident.resize(bytes.len(), 0);
        }
        self.resident[changed].copy_from_slice(data);
        stats.uploads += 1;
        stats.uploaded_bytes += data.len() as u64;
    }

    fn drawn(&self) -> Option<(&wgpu::Buffer, u32)> {
        self.buffer.as_ref().filter(|_| self.count > 0).map(|b| (b, self.count))
    }
}

/// WGPU buffer writes start and end on four-byte boundaries. Keep one
/// contiguous write per class, trimming identical vertices at either end.
fn changed_words(old: &[u8], new: &[u8]) -> std::ops::Range<usize> {
    let common = old.len().min(new.len());
    let matching = || old[..common].chunks_exact(4).zip(new[..common].chunks_exact(4));
    let first = matching().position(|(a, b)| a != b);
    match first {
        None => common..new.len(),
        Some(first) if common < new.len() => first * 4..new.len(),
        Some(first) => {
            let last = matching().rposition(|(a, b)| a != b).unwrap();
            first * 4..(last + 1) * 4
        }
    }
}

/// The gameplay batches of a [`Viewport`].
pub(super) struct GameplayBatches {
    wire: OverlayPipelines,
    screen: wgpu::Buffer,
    screen_bind: wgpu::BindGroup,
    fills: ClassBuffer,
    wires: ClassBuffer,
    glyphs: ClassBuffer,
    stats: GameplayStats,
    /// Draw calls the last render issued.
    draws: Cell<u32>,
    /// Whether the last upload has zone edges ([`Wire::seen_through`]):
    /// the wires' occluded pass then runs without x-ray too.
    seen_through: bool,
    /// The hills' retail strips ([`Batches::hill`]) as the hill pass
    /// uploads them, drawn by the viewport with the open map's hill look
    /// (`Viewport::set_hill_look`).
    hill: Vec<native_render::markers::HillVertex>,
}

impl GameplayBatches {
    /// `camera` is the viewport's uniform layout (group 0).
    pub(super) fn new(device: &wgpu::Device, camera: &wgpu::BindGroupLayout) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gameplay wires"),
            source: wgpu::ShaderSource::Wgsl(wire_shader().into()),
        });
        let screen_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gameplay wires screen"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gameplay wires"),
            bind_group_layouts: &[Some(camera), Some(&screen_layout)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let pipeline = |compare, fragment| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("gameplay wires"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Wire>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let wire = OverlayPipelines {
            visible: pipeline(wgpu::CompareFunction::LessEqual, "fs"),
            occluded: pipeline(wgpu::CompareFunction::Greater, "fs_hidden"),
        };
        let screen = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gameplay wires screen"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let screen_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gameplay wires screen"),
            layout: &screen_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: screen.as_entire_binding(),
            }],
        });
        Self {
            wire,
            screen,
            screen_bind,
            fills: ClassBuffer::default(),
            wires: ClassBuffer::default(),
            glyphs: ClassBuffer::default(),
            stats: GameplayStats::default(),
            draws: Cell::new(0),
            seen_through: false,
            hill: Vec::new(),
        }
    }

    fn set(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, batches: &Batches) {
        let stats = &mut self.stats;
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        self.fills.write(
            device,
            queue,
            "gameplay fills",
            bytemuck::cast_slice(&batches.fills),
            count(batches.fills.len()),
            stats,
        );
        self.wires.write(
            device,
            queue,
            "gameplay wires",
            bytemuck::cast_slice(&batches.wires),
            count(batches.wires.len()),
            stats,
        );
        self.glyphs.write(
            device,
            queue,
            "gameplay glyphs",
            bytemuck::cast_slice(&batches.glyphs),
            count(batches.glyphs.len()),
            stats,
        );
        self.hill.clear();
        self.hill.extend(batches.hill.iter().map(|v| native_render::markers::HillVertex {
            position: v.position,
            uv: v.uv,
            colour: v.colour,
        }));
        stats.fill_vertices = self.fills.count;
        stats.wires = self.wires.count;
        stats.glyph_vertices = self.glyphs.count;
        stats.classes = batches.classes();
        self.seen_through = batches.wires.iter().any(Wire::is_seen_through);
    }

    /// The hills' strips of the last upload, a triangle list.
    pub(super) fn hill(&self) -> &[native_render::markers::HillVertex] {
        &self.hill
    }

    /// Whether any class has something to draw.
    pub(super) fn drawable(&self) -> bool {
        self.fills.count > 0 || self.wires.count > 0 || self.glyphs.count > 0
    }

    /// Before a render: the target's size for the wires, whether x-ray is
    /// on, and no draws yet.
    pub(super) fn prepare(&self, queue: &wgpu::Queue, size: [u32; 2], xray: bool) {
        let s = [size[0] as f32, size[1] as f32, f32::from(u8::from(xray)), 0.0];
        queue.write_buffer(&self.screen, 0, bytemuck::bytes_of(&s));
        self.draws.set(0);
    }

    /// Draw the classes in order (fills, wires, glyphs), the occluded
    /// variant of each first when `xray`, into the overlay pass. The
    /// wires' occluded variant also runs without x-ray when zone edges
    /// are uploaded, drawing only their dashes ([`WIRE_SHADER`]).
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, faces: &OverlayPipelines, xray: bool) {
        let mut draws = 0;
        for (class, pipelines, wires) in [
            (&self.fills, faces, false),
            (&self.wires, &self.wire, true),
            (&self.glyphs, faces, false),
        ] {
            let Some((buffer, count)) = class.drawn() else {
                continue;
            };
            if wires {
                pass.set_bind_group(1, &self.screen_bind, &[]);
            }
            for (hidden, pipeline) in [(true, &pipelines.occluded), (false, &pipelines.visible)] {
                if hidden && !xray && !(wires && self.seen_through) {
                    continue;
                }
                pass.set_pipeline(pipeline);
                pass.set_vertex_buffer(0, buffer.slice(..));
                if wires {
                    pass.draw(0..6, 0..count);
                } else {
                    pass.draw(0..count, 0..1);
                }
                draws += 1;
            }
        }
        self.draws.set(draws);
    }
}

impl Viewport {
    /// Replace the gameplay annotations' three classes
    /// ([`crate::gameplay_view::pack`]). Empty batches draw nothing and
    /// add no draw call.
    pub fn set_gameplay(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, batches: &Batches) {
        self.gameplay.set(device, queue, batches);
    }

    /// Draw the hills' retail strips with `look`, the open map's hill
    /// shader and bitmap (`native_render::markers_hill`); none (no map, or
    /// one with no hill shader) draws none, and the hills keep their plain
    /// look.
    pub fn set_hill_look(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        look: Option<std::sync::Arc<native_render::markers_hill::HillLook>>,
    ) {
        if let (Some(pass), Some(look)) = (&self.hill, &look)
            && std::sync::Arc::ptr_eq(pass.look(), look)
        {
            return;
        }
        self.hill = look.map(|look| {
            native_render::markers_hill::HillPass::new(
                device,
                queue,
                look,
                COLOR_FORMAT,
                DEPTH_FORMAT,
                wgpu::CompareFunction::LessEqual,
            )
        });
    }

    /// Whether the viewport draws the hills' retail strips.
    pub fn has_hill_look(&self) -> bool {
        self.hill.is_some()
    }

    /// The hills' strip vertices the last gameplay upload holds, drawn
    /// only with a hill look ([`Viewport::has_hill_look`]).
    pub fn hill_vertices(&self) -> usize {
        self.gameplay.hill().len()
    }

    /// The gameplay batches' counters: what the last upload holds, the
    /// draws of the last render, and the uploads so far.
    pub fn gameplay_stats(&self) -> GameplayStats {
        GameplayStats {
            draws: self.gameplay.draws.get(),
            ..self.gameplay.stats
        }
    }
}

#[cfg(test)]
mod tests;
