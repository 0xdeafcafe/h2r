//! The native passes' draw packets: [`RecordedDraw`] and the encoder that
//! replays them.
//!
//! A native pass builds each draw as a [`RecordedDraw`] (a validated
//! pipeline, bound buffers and bind groups, a scissor, a stencil reference)
//! and [`encode_pass`] or [`encode_in_pass`] writes the packets into a render
//! pass, setting only the state that differs from the draw before.

use std::sync::Arc;

use smallvec::SmallVec;

use crate::compile::PendingPipeline;
use crate::pipeline::{PipelineKey, ShaderId};
use crate::presenter::RenderTarget;
use crate::state::Clear;
use crate::translate;

pub use crate::raster::{RenderScale, window_shift};

/// A wgpu viewport for one draw: clip space maps to this rectangle (target
/// pixels, origin top left) and depth to `[min_depth, max_depth]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawViewport {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
    /// Depth at clip z = 0.
    pub min_depth: f32,
    /// Depth at clip z = 1.
    pub max_depth: f32,
}

impl DrawViewport {
    /// The whole of a `width` x `height` target, depth 0..1.
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        }
    }
}

/// A rectangle in target pixels (origin top left).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ScissorRect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl ScissorRect {
    /// The whole of a `width` x `height` target.
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    /// From edges `x1 <= x < x2`, `y1 <= y < y2` (signed, as D3D rects);
    /// negative edges clamp to 0.
    pub fn from_edges(x1: i64, y1: i64, x2: i64, y2: i64) -> Self {
        let c = |v: i64| v.clamp(0, u32::MAX as i64) as u32;
        let (x1, y1, x2, y2) = (c(x1), c(y1), c(x2), c(y2));
        Self {
            x: x1,
            y: y1,
            width: x2.saturating_sub(x1),
            height: y2.saturating_sub(y1),
        }
    }

    /// The part of this rectangle inside `other`.
    pub fn intersect(self, other: Self) -> Self {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = (self.x as u64 + self.width as u64).min(other.x as u64 + other.width as u64);
        let y2 = (self.y as u64 + self.height as u64).min(other.y as u64 + other.height as u64);
        Self {
            x: x1,
            y: y1,
            width: x2.saturating_sub(x1 as u64) as u32,
            height: y2.saturating_sub(y1 as u64) as u32,
        }
    }

    /// Whether it covers no pixel.
    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Whether it covers the whole `width` x `height` target.
    pub fn covers(self, width: u32, height: u32) -> bool {
        self.intersect(Self::full(width, height)) == Self::full(width, height)
    }
}

/// A bind group for one draw: the group index, the group, and its dynamic
/// offsets (empty for a layout without dynamic bindings).
#[derive(Clone, Debug)]
pub struct BoundGroup {
    /// Group index (`@group(n)`).
    pub index: u32,
    /// The group.
    pub group: wgpu::BindGroup,
    /// Dynamic offsets, in binding order.
    pub offsets: Vec<u32>,
}

impl BoundGroup {
    /// A group without dynamic offsets.
    pub fn new(index: u32, group: wgpu::BindGroup) -> Self {
        Self {
            index,
            group,
            offsets: Vec::new(),
        }
    }
}

/// One draw, validated, with its pipeline built and its buffers bound: ready
/// for [`encode_pass`] on a target with the size and formats it was recorded
/// for.
#[derive(Clone)]
pub struct RecordedDraw {
    /// Built on a compile worker if it was not cached; waited for (or built)
    /// when the draw is encoded.
    pipeline: Arc<PendingPipeline>,
    vertex_buffers: VertexBuffers,
    indices: Option<(wgpu::Buffer, u64, u64)>,
    vertices: u32,
    bind_groups: SmallVec<[BoundGroup; 2]>,
    viewport: DrawViewport,
    scissor: ScissorRect,
    blend_constant: wgpu::Color,
    stencil_ref: u32,
    /// [`encode_pass`] opens a new render pass for
    /// this draw.
    new_pass: bool,
    /// Indexed indirect arguments instead of the index range: a buffer, an
    /// offset and how many consecutive 20-byte slots
    /// ([`RecordedDraw::with_indirect`]).
    indirect: Option<(wgpu::Buffer, u64, u32)>,
    /// The instances drawn ([`RecordedDraw::with_instances`]); `0..1` but
    /// for an instanced draw.
    instances: std::ops::Range<u32>,
    /// The pipeline's shader and fixed-function state, for
    /// [`describe`](Self::describe).
    state: Box<(
        ShaderId,
        wgpu::PrimitiveState,
        Option<wgpu::DepthStencilState>,
        wgpu::ColorTargetState,
    )>,
}

/// What a frame recorder lists of a [`RecordedDraw`]
/// ([`RecordedDraw::summary`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawSummary {
    /// The shader, as its id prints.
    pub shader: String,
    /// `TriangleList`, `TriangleStrip`, ...
    pub topology: String,
    /// The draw's vertices, or its indices when `indexed`.
    pub vertices: u32,
    pub indexed: bool,
    pub instances: u32,
    pub blend: bool,
    pub depth_write: bool,
    /// The depth comparison (`Less`, `LessEqual`, ...); `None` with no depth.
    pub depth_func: Option<String>,
}

/// Vertex buffers and ranges with inline room for the common indexed layouts.
pub type VertexBuffers = SmallVec<[(wgpu::Buffer, u64, u64); 2]>;

impl RecordedDraw {
    /// The draw as a frame recorder lists it.
    pub fn summary(&self) -> DrawSummary {
        let (shader, primitive, depth_stencil, color) = &*self.state;
        DrawSummary {
            shader: format!("{shader:?}"),
            topology: format!("{:?}", primitive.topology),
            vertices: self.vertices,
            indexed: self.indices.is_some(),
            instances: self.instances.len() as u32,
            blend: color.blend.is_some(),
            depth_write: depth_stencil.as_ref().is_some_and(|d| d.depth_write_enabled == Some(true)),
            depth_func: depth_stencil.as_ref().and_then(|d| d.depth_compare).map(|f| format!("{f:?}")),
        }
    }

    /// Build an ordered packet from an already validated indexed pipeline and
    /// its pinned bindings. The caller checks the target, buffer ranges and
    /// pipeline compatibility before handing this packet to the backend.
    pub fn prepared_indexed(
        key: &PipelineKey,
        pipeline: Arc<PendingPipeline>,
        vertex_buffers: impl IntoIterator<Item = (wgpu::Buffer, u64, u64)>,
        indices: (wgpu::Buffer, u64, u64),
        vertices: u32,
        bind_groups: impl IntoIterator<Item = BoundGroup>,
        render: &crate::state::RenderState,
        size: (u32, u32),
        scissor: ScissorRect,
    ) -> Self {
        Self {
            pipeline,
            vertex_buffers: vertex_buffers.into_iter().collect(),
            indices: Some(indices),
            vertices,
            bind_groups: bind_groups.into_iter().collect(),
            viewport: DrawViewport::full(size.0, size.1),
            scissor: scissor.intersect(ScissorRect::full(size.0, size.1)),
            blend_constant: translate::blend_constant(render),
            stencil_ref: u32::from(render.stencil.reference),
            new_pass: false,
            indirect: None,
            instances: 0..1,
            state: Box::new((
                key.shader,
                key.primitive,
                key.depth_stencil.clone(),
                key.color_target.clone(),
            )),
        }
    }

    /// The blend constant a native pass sets itself (a translated pass's
    /// own `BLENDCOLOR`), in place of the render state's.
    pub fn with_blend_constant(mut self, color: wgpu::Color) -> Self {
        self.blend_constant = color;
        self
    }

    /// Draws `instances` of the indexed range: an instanced native pass
    /// (each instance its own uniforms).
    pub fn with_instances(mut self, instances: std::ops::Range<u32>) -> Self {
        self.instances = instances;
        self
    }

    /// Reuse the pipeline and immutable buffer allocations for another
    /// rectangle of the same validated draw.
    pub fn with_scissor(mut self, scissor: ScissorRect, size: (u32, u32)) -> Self {
        self.scissor = scissor.intersect(ScissorRect::full(size.0, size.1));
        self
    }

    /// Restrict a replay without widening the draw's own clip rectangle.
    pub fn intersect_scissor(&mut self, scissor: ScissorRect) {
        self.scissor = self.scissor.intersect(scissor);
    }

    /// The draw's scissor is empty: an encode skips it.
    pub fn scissored_out(&self) -> bool {
        self.scissor.is_empty()
    }

    /// Resolve the cached pipeline before an ordered replacement commits.
    pub fn pipeline_valid(&self) -> bool {
        self.pipeline.get().is_some()
    }

    /// Draws `count` indexed indirect slots of `buffer` from `offset`
    /// (`multi_draw_indexed_indirect`) in place of the index range: a
    /// compute pass writes their instance counts (the native world's GPU
    /// cull, docs/engine/native-render/world/native-world.md, "Cull"). The slots' first index
    /// is into the bound index range, so a caller binds the whole index
    /// buffer. Only for an indexed draw.
    pub fn with_indirect(mut self, buffer: wgpu::Buffer, offset: u64, count: u32) -> Self {
        debug_assert!(self.indices.is_some());
        self.indirect = Some((buffer, offset, count));
        self
    }

    /// Makes [`encode_pass`] start a new render pass (on the same
    /// encoder) at this draw instead of continuing the previous draw's.
    pub fn start_pass(&mut self) {
        self.new_pass = true;
    }

    /// A summary of what the draw binds (vertex and index ranges, group
    /// offsets, viewport, scissor, stencil reference, blend constant) and of
    /// its pipeline (shader, primitive, depth and stencil, blend and write
    /// mask), for diagnostics.
    pub fn describe(&self) -> String {
        let (shader, primitive, depth_stencil, color) = &*self.state;
        format!(
            "vb={:?} idx={:?} n={} inst={:?} indirect={:?} groups={:?} vp={:?} sc={:?} sref={} bc={:?}\n      shader={shader:?} primitive={primitive:?}\n      depth_stencil={depth_stencil:?}\n      color={color:?}",
            self.vertex_buffers
                .iter()
                .map(|(b, o, l)| (b.size(), *o, *l))
                .collect::<Vec<_>>(),
            self.indices.as_ref().map(|(b, o, l)| (b.size(), *o, *l)),
            self.vertices,
            self.instances,
            self.indirect.as_ref().map(|(b, o, n)| (b.size(), *o, *n)),
            self.bind_groups
                .iter()
                .map(|g| (g.index, g.offsets.clone()))
                .collect::<Vec<_>>(),
            self.viewport,
            self.scissor,
            self.stencil_ref,
            self.blend_constant,
        )
    }

    /// The colour channels the draw writes.
    pub fn color_writes(&self) -> wgpu::ColorWrites {
        self.state.3.write_mask
    }

    /// Whether [`encode_pass`] opens a new render
    /// pass for this draw.
    pub fn starts_pass(&self) -> bool {
        self.new_pass
    }

    /// Sets or clears [`start_pass`](Self::start_pass).
    pub fn set_start_pass(&mut self, on: bool) {
        self.new_pass = on;
    }
}

/// Encodes `draws` (recorded for a target of this size and these formats) on
/// `encoder`, applying `clear` first, and returns how many render passes that
/// took: one render pass, or a run of passes split before each draw marked
/// with [`RecordedDraw::start_pass`].
pub fn encode_pass(
    encoder: &mut wgpu::CommandEncoder,
    target: &RenderTarget<'_>,
    clear: Clear,
    draws: &[RecordedDraw],
) -> usize {
    ensure_pipelines(draws);
    let has_stencil = target.depth_format.is_some_and(|f| f.has_stencil_aspect());
    let color_view = target.color;
    // The clear goes with the first pass that has the attachment.
    let mut color_clear = clear.color;
    let mut depth_clear = clear.depth;
    let mut stencil_clear = clear.stencil;
    let depth_ops = |depth: Option<f32>, stencil: Option<u8>| {
        target
            .depth
            .map(|view| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: depth.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: has_stencil.then_some(wgpu::Operations {
                    load: stencil.map_or(wgpu::LoadOp::Load, |s| wgpu::LoadOp::Clear(s as u32)),
                    store: wgpu::StoreOp::Store,
                }),
            })
    };
    // Runs of draws, each starting at the start or at a draw that asks for
    // a pass of its own.
    let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, p) in draws.iter().enumerate() {
        match runs.last_mut() {
            Some(r) if !p.new_pass => r.end = i + 1,
            _ => runs.push(i..i + 1),
        }
    }
    if runs.is_empty() {
        runs.push(0..0);
    }
    let passes = runs.len();
    for run in runs {
        let color_load = match color_clear.take() {
            Some([r, g, b, a]) => wgpu::LoadOp::Clear(wgpu::Color {
                r: r as f64,
                g: g as f64,
                b: b as f64,
                a: a as f64,
            }),
            None => wgpu::LoadOp::Load,
        };
        crate::churn::pass();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("gfx pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: color_load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: depth_ops(depth_clear.take(), stencil_clear.take()),
            timestamp_writes: crate::timing::pass_stamps("gfx pass").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut state = PassState::default();
        for p in &draws[run] {
            if let Some(pipeline) = p.pipeline.get() {
                state.draw(&mut pass, p, pipeline);
            }
        }
    }
    passes
}

/// Encodes `draws` in order into `pass`, a render pass the caller opened
/// on the attachments they were recorded for: for a stage whose commands
/// must come between the frame's passes (a copy of the bound colour before
/// draws that sample it). Draws that ask for a pass of their own are refused, as is a draw whose pipeline did not build;
/// nothing is encoded then.
pub fn encode_in_pass(pass: &mut wgpu::RenderPass<'_>, draws: &[RecordedDraw]) -> Result<(), &'static str> {
    encode_in_pass_with(pass, draws, &mut PassState::default())
}

/// [`encode_in_pass`] into a pass that `state` has followed since it was
/// begun: a draw sets only what differs from what the pass already has,
/// across the calls that encode into it (the frame graph's stages that
/// share one pass, `native_render::frame_graph`'s `Walk::draws`).
pub fn encode_in_pass_with(pass: &mut wgpu::RenderPass<'_>, draws: &[RecordedDraw], state: &mut PassState) -> Result<(), &'static str> {
    if draws.iter().any(|d| d.new_pass) {
        return Err("a draw asks for a pass of its own");
    }
    ensure_pipelines(draws);
    if draws.iter().any(|d| d.pipeline.get().is_none()) {
        return Err("a draw's pipeline did not build");
    }
    for p in draws {
        if let Some(pipeline) = p.pipeline.get() {
            state.draw(pass, p, pipeline);
        }
    }
    Ok(())
}

/// The state an open render pass has had set, so a draw only sets what
/// differs from what the pass holds. Make one with the pass and keep it for
/// the pass alone. A pipeline switch keeps bind groups wgpu has already
/// validated against a compatible layout, so groups are compared by value.
#[derive(Default)]
pub struct PassState {
    pipeline: Option<wgpu::RenderPipeline>,
    groups: [Option<(wgpu::BindGroup, Vec<u32>)>; 4],
    viewport: Option<DrawViewport>,
    scissor: Option<ScissorRect>,
    blend_constant: Option<wgpu::Color>,
    stencil_ref: Option<u32>,
    vertex: VertexBuffers,
    index: Option<(wgpu::Buffer, u64, u64)>,
}

impl PassState {
    /// Encodes `p` with `pipeline`.
    fn draw(&mut self, pass: &mut wgpu::RenderPass<'_>, p: &RecordedDraw, pipeline: &wgpu::RenderPipeline) {
        // The attachments may be larger than the logical target (a depth
        // surface bigger than the colour surface): the viewport and scissor
        // were checked against, and clamped to, the logical size.
        if p.scissor.is_empty() {
            return;
        }
        let v = p.viewport;
        if self.viewport != Some(v) {
            pass.set_viewport(v.x, v.y, v.width, v.height, v.min_depth, v.max_depth);
            self.viewport = Some(v);
        }
        let s = p.scissor;
        if self.scissor != Some(s) {
            pass.set_scissor_rect(s.x, s.y, s.width, s.height);
            self.scissor = Some(s);
        }
        if self.pipeline.as_ref() != Some(pipeline) {
            pass.set_pipeline(pipeline);
            self.pipeline = Some(pipeline.clone());
        }
        for g in &p.bind_groups {
            let held = self.groups.get(g.index as usize).and_then(Option::as_ref);
            if held.is_some_and(|(group, offsets)| *group == g.group && *offsets == g.offsets) {
                continue;
            }
            pass.set_bind_group(g.index, &g.group, &g.offsets);
            if let Some(slot) = self.groups.get_mut(g.index as usize) {
                *slot = Some((g.group.clone(), g.offsets.clone()));
            }
        }
        if self.blend_constant != Some(p.blend_constant) {
            pass.set_blend_constant(p.blend_constant);
            self.blend_constant = Some(p.blend_constant);
        }
        if self.stencil_ref != Some(p.stencil_ref) {
            pass.set_stencil_reference(p.stencil_ref);
            self.stencil_ref = Some(p.stencil_ref);
        }
        // A slot keeps its buffer range until a draw sets another.
        for (i, range) in p.vertex_buffers.iter().enumerate() {
            if self.vertex.get(i) != Some(range) {
                let (buf, off, len) = range;
                pass.set_vertex_buffer(i as u32, buf.slice(*off..*off + *len));
                match self.vertex.get_mut(i) {
                    Some(held) => *held = range.clone(),
                    None => self.vertex.push(range.clone()),
                }
            }
        }
        match &p.indices {
            None => pass.draw(0..p.vertices, p.instances.clone()),
            Some(range) => {
                if self.index.as_ref() != Some(range) {
                    let (buf, off, len) = range;
                    pass.set_index_buffer(buf.slice(*off..*off + *len), wgpu::IndexFormat::Uint32);
                    self.index = Some(range.clone());
                }
                match &p.indirect {
                    Some((args, at, 1)) => pass.draw_indexed_indirect(args, *at),
                    Some((args, at, n)) => pass.multi_draw_indexed_indirect(args, *at, *n),
                    None => pass.draw_indexed(0..p.vertices, 0, p.instances.clone()),
                }
            }
        }
    }
}

/// Makes sure every pipeline `draws` use is built, before a pass borrows
/// them. A pipeline that is not is a compile on the game thread's critical
/// path: it is counted ([`timeline::phase::Counter::Pipelines`]) and timed
/// (`pipeline wait`), and built here if no worker has started it.
fn ensure_pipelines(draws: &[RecordedDraw]) {
    let pending = || {
        draws
            .iter()
            .map(|d| &d.pipeline)
            .filter(|p| !p.is_ready())
    };
    if pending().next().is_none() {
        return;
    }
    let _t = timeline::span(timeline::Cat::Gfx, timeline::Track::Host, "pipeline wait");
    let mut n = 0;
    for p in pending() {
        if !p.is_ready() {
            n += 1;
            p.get();
        }
    }
    timeline::phase::count(timeline::phase::Counter::Pipelines, n);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scissor_maths() {
        let full = ScissorRect::full(64, 48);
        assert!(full.covers(64, 48));
        assert!(!ScissorRect::from_edges(0, 0, 63, 48).covers(64, 48));
        assert!(ScissorRect::from_edges(-5, -5, 100, 100).covers(64, 48));
        let r = ScissorRect::from_edges(10, 20, 30, 25).intersect(full);
        assert_eq!(
            r,
            ScissorRect {
                x: 10,
                y: 20,
                width: 20,
                height: 5
            }
        );
        assert!(
            ScissorRect::from_edges(70, 0, 80, 10)
                .intersect(full)
                .is_empty()
        );
        assert!(ScissorRect::from_edges(30, 0, 10, 10).is_empty());
    }
}
