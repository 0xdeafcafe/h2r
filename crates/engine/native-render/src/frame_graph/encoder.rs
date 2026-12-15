//! The walk's command encoder (docs/engine/native-render/native-renderer.md,
//! "The walk's passes"): a clear waits for the next pass on its
//! attachments and becomes that pass's loads, and the stages that draw
//! packets on the same attachments one after another share one pass.
//!
//! Every command but a stage's packets goes through [`Encoder::get`],
//! which first ends the open pass and encodes a waiting clear, so the
//! command comes after both, as it did when each had a pass of its own.

use std::num::NonZeroU32;

/// The attachments a stage's packets draw on: what a pass is begun on.
#[derive(Clone, PartialEq)]
pub(super) struct Attachments {
    pub colour: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    /// The depth has a stencil aspect.
    pub stencil: bool,
    pub multiview: Option<NonZeroU32>,
}

/// What a clear sets: `None` loads the attachment's contents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Loads {
    pub colour: Option<wgpu::Color>,
    pub depth: Option<f32>,
    pub stencil: Option<u32>,
}

impl Loads {
    pub const NONE: Self = Self { colour: None, depth: None, stencil: None };

    /// `self`, then `later` on the same attachments: what `later` clears
    /// takes its value, the rest keeps `self`'s.
    pub fn then(self, later: Self) -> Self {
        Self {
            colour: later.colour.or(self.colour),
            depth: later.depth.or(self.depth),
            stencil: later.stencil.or(self.stencil),
        }
    }

    fn colour_op(self) -> wgpu::Operations<wgpu::Color> {
        wgpu::Operations { load: self.colour.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear), store: wgpu::StoreOp::Store }
    }

    fn depth_op(self) -> wgpu::Operations<f32> {
        wgpu::Operations { load: self.depth.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear), store: wgpu::StoreOp::Store }
    }

    fn stencil_op(self) -> wgpu::Operations<u32> {
        wgpu::Operations { load: self.stencil.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear), store: wgpu::StoreOp::Store }
    }
}

/// A clear not yet encoded.
pub(super) struct PendingClear {
    colour: Option<wgpu::TextureView>,
    /// The depth, and whether it has a stencil aspect.
    depth: Option<(wgpu::TextureView, bool)>,
    loads: Loads,
}

impl PendingClear {
    /// A clear of `loads` on `colour` and `depth`; an absent attachment
    /// clears nothing.
    pub fn new(colour: Option<wgpu::TextureView>, depth: Option<(wgpu::TextureView, bool)>, loads: Loads) -> Self {
        let loads = Loads {
            colour: loads.colour.filter(|_| colour.is_some()),
            depth: loads.depth.filter(|_| depth.is_some()),
            stencil: loads.stencil.filter(|_| depth.as_ref().is_some_and(|(_, s)| *s)),
        };
        Self { colour, depth, loads }
    }

    /// A pass begun on `on` can take this clear as its loads: every
    /// attachment the clear has is one of the pass's.
    pub fn fits(&self, on: &Attachments) -> bool {
        on.multiview.is_none()
            && self.colour.as_ref().is_none_or(|c| *c == on.colour)
            && self.depth.as_ref().is_none_or(|(d, _)| *d == on.depth)
    }

    /// `later` clears exactly this clear's attachments.
    fn same_attachments(&self, later: &Self) -> bool {
        self.colour == later.colour && self.depth.as_ref().map(|d| &d.0) == later.depth.as_ref().map(|d| &d.0)
    }
}

/// How a stage's packets got their pass ([`Encoder::pass_on`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Began {
    /// The pass already open on the same attachments.
    Joined,
    /// A new pass.
    New,
}

/// The pass the stages' packets draw in, while it is open.
pub(super) struct OpenPass {
    on: Attachments,
    pub pass: wgpu::RenderPass<'static>,
    pub state: gfx::renderer::PassState,
}

/// The walk's encoder, its waiting clear and its open pass. At most one
/// of the two is held: a clear ends the open pass, and a pass takes or
/// encodes the waiting clear.
pub(super) struct Encoder {
    // The open pass drops before the encoder it was begun on.
    open: Option<OpenPass>,
    pending: Option<PendingClear>,
    raw: wgpu::CommandEncoder,
    /// Render passes this encoder began itself: the clears it encoded
    /// and the stages' packet passes.
    pub passes: u64,
}

impl Encoder {
    pub fn new(device: &wgpu::Device) -> Self {
        Self { open: None, pending: None, raw: device.create_command_encoder(&Default::default()), passes: 0 }
    }

    /// The encoder for any command: the open pass ended and the waiting
    /// clear encoded first.
    pub fn get(&mut self) -> &mut wgpu::CommandEncoder {
        self.settle();
        &mut self.raw
    }

    /// The encoder for buffer copies alone: the open pass ended, the
    /// waiting clear left waiting (a buffer copy touches no attachment).
    pub fn for_buffer_copies(&mut self) -> &mut wgpu::CommandEncoder {
        self.open = None;
        &mut self.raw
    }

    /// Ends the open pass, if any.
    pub fn end_pass(&mut self) {
        self.open = None;
    }

    /// Ends the open pass and encodes the waiting clear.
    pub fn settle(&mut self) {
        self.open = None;
        if let Some(clear) = self.pending.take() {
            self.encode_clear(&clear);
        }
    }

    /// The commands so far, settled, with a fresh encoder in their place.
    pub fn take(&mut self, device: &wgpu::Device) -> wgpu::CommandEncoder {
        self.settle();
        std::mem::replace(&mut self.raw, device.create_command_encoder(&Default::default()))
    }

    /// Holds `clear` for the next pass on its attachments. A clear already
    /// waiting on the same attachments takes `clear`'s values over its
    /// own; one on others is encoded first.
    pub fn defer_clear(&mut self, clear: PendingClear) {
        self.open = None;
        let next = match self.pending.take() {
            Some(held) if held.same_attachments(&clear) => PendingClear { loads: held.loads.then(clear.loads), ..clear },
            Some(held) => {
                self.encode_clear(&held);
                clear
            }
            None => clear,
        };
        self.pending = Some(next);
    }

    /// The pass a stage's packets on `on` draw in: the open one when it is
    /// on `on` and `join` allows, else a new one, whose loads are the
    /// waiting clear's when the clear fits it (the clear is encoded first
    /// when it does not). `label` names a new pass.
    pub fn pass_on(&mut self, on: &Attachments, join: bool, label: &'static str) -> (&mut OpenPass, Began) {
        let began = if join && self.open.as_ref().is_some_and(|o| o.on == *on) {
            Began::Joined
        } else {
            self.begin(on, label);
            Began::New
        };
        (self.open.as_mut().expect("a pass was begun"), began)
    }

    fn begin(&mut self, on: &Attachments, label: &'static str) {
        self.open = None;
        let loads = match self.pending.take() {
            Some(clear) if clear.fits(on) => clear.loads,
            Some(clear) => {
                self.encode_clear(&clear);
                Loads::NONE
            }
            None => Loads::NONE,
        };
        let pass = self
            .raw
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &on.colour,
                    depth_slice: None,
                    resolve_target: None,
                    ops: loads.colour_op(),
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &on.depth,
                    depth_ops: Some(loads.depth_op()),
                    stencil_ops: on.stencil.then_some(loads.stencil_op()),
                }),
                timestamp_writes: gfx::timing::pass_stamps(label).render(),
                occlusion_query_set: None,
                multiview_mask: on.multiview,
            })
            .forget_lifetime();
        self.passes += 1;
        self.open = Some(OpenPass { on: on.clone(), pass, state: Default::default() });
    }

    /// `clear` as a pass of its own; a clear that sets nothing (every
    /// attachment loaded) is no pass.
    fn encode_clear(&mut self, clear: &PendingClear) {
        if clear.loads == Loads::NONE {
            return;
        }
        let _ = self.raw.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frame clear"),
            color_attachments: &[clear.colour.as_ref().map(|view| wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: clear.loads.colour_op(),
            })],
            depth_stencil_attachment: clear.depth.as_ref().map(|(view, stencil)| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(clear.loads.depth_op()),
                stencil_ops: stencil.then_some(clear.loads.stencil_op()),
            }),
            timestamp_writes: gfx::timing::pass_stamps("frame clear").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.passes += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: wgpu::Color = wgpu::Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };
    const BLUE: wgpu::Color = wgpu::Color { r: 0.0, g: 0.0, b: 1.0, a: 1.0 };

    struct Pair {
        colour: wgpu::Texture,
        on: Attachments,
    }

    fn pair(ctx: &gfx::GfxContext) -> Pair {
        let texture = |format, usage| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("encoder test"),
                size: wgpu::Extent3d { width: 4, height: 4, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let colour = texture(wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let depth = texture(wgpu::TextureFormat::Depth24PlusStencil8, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let on = Attachments { colour: colour.create_view(&Default::default()), depth: depth.create_view(&Default::default()), stencil: true, multiview: None };
        Pair { colour, on }
    }

    fn colour_clear(p: &Pair, colour: wgpu::Color) -> PendingClear {
        PendingClear::new(Some(p.on.colour.clone()), None, Loads { colour: Some(colour), ..Loads::NONE })
    }

    fn texel(ctx: &gfx::GfxContext, p: &Pair) -> Vec<u8> {
        let rgba = gfx::readback::try_read_texture(ctx, &p.colour, wgpu::TextureAspect::All, 4, (4, 4)).expect("read back");
        rgba[..4].to_vec()
    }

    fn submit(ctx: &gfx::GfxContext, e: &mut Encoder) {
        ctx.queue.submit([e.take(&ctx.device).finish()]);
    }

    #[test]
    fn a_clear_becomes_the_loads_of_the_next_pass_on_its_attachments() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let p = pair(&ctx);
        let mut e = Encoder::new(&ctx.device);
        e.defer_clear(colour_clear(&p, RED));
        assert_eq!(e.passes, 0, "the clear waits");
        let (_, began) = e.pass_on(&p.on, true, "draws");
        assert_eq!(began, Began::New);
        submit(&ctx, &mut e);
        assert_eq!(e.passes, 1, "the clear and the draws are one pass");
        assert_eq!(texel(&ctx, &p), [255, 0, 0, 255]);
    }

    #[test]
    fn a_clear_on_other_attachments_is_a_pass_of_its_own_ahead_of_the_next() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let (a, b) = (pair(&ctx), pair(&ctx));
        let mut e = Encoder::new(&ctx.device);
        e.defer_clear(colour_clear(&a, RED));
        e.pass_on(&b.on, true, "draws");
        submit(&ctx, &mut e);
        assert_eq!(e.passes, 2);
        assert_eq!(texel(&ctx, &a), [255, 0, 0, 255]);
    }

    #[test]
    fn two_clears_of_the_same_attachments_are_one_pass_the_later_one_winning() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let p = pair(&ctx);
        let mut e = Encoder::new(&ctx.device);
        e.defer_clear(colour_clear(&p, RED));
        e.defer_clear(colour_clear(&p, BLUE));
        submit(&ctx, &mut e);
        assert_eq!(e.passes, 1);
        assert_eq!(texel(&ctx, &p), [0, 0, 255, 255]);
    }

    #[test]
    fn any_other_command_encodes_the_waiting_clear_first() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let p = pair(&ctx);
        let mut e = Encoder::new(&ctx.device);
        e.defer_clear(colour_clear(&p, RED));
        let _ = e.get();
        assert_eq!(e.passes, 1, "get() settles the clear");
        let _ = e.for_buffer_copies();
        submit(&ctx, &mut e);
        assert_eq!(e.passes, 1);
    }

    #[test]
    fn a_clear_that_sets_nothing_is_no_pass() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let p = pair(&ctx);
        let mut e = Encoder::new(&ctx.device);
        e.defer_clear(PendingClear::new(Some(p.on.colour.clone()), None, Loads::NONE));
        submit(&ctx, &mut e);
        assert_eq!(e.passes, 0);
    }

    #[test]
    fn stages_on_the_same_attachments_share_the_open_pass() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let (a, b) = (pair(&ctx), pair(&ctx));
        let mut e = Encoder::new(&ctx.device);
        assert_eq!(e.pass_on(&a.on, true, "first").1, Began::New);
        assert_eq!(e.pass_on(&a.on, true, "second").1, Began::Joined);
        assert_eq!(e.pass_on(&a.on, false, "writes first").1, Began::New, "a stage that may not join begins its own");
        assert_eq!(e.pass_on(&b.on, true, "elsewhere").1, Began::New);
        e.end_pass();
        assert_eq!(e.pass_on(&b.on, true, "after an end").1, Began::New);
        submit(&ctx, &mut e);
        assert_eq!(e.passes, 4);
    }

    #[test]
    fn a_clear_fits_a_pass_only_on_its_own_attachments() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let (a, b) = (pair(&ctx), pair(&ctx));
        let depth_only = PendingClear::new(None, Some((a.on.depth.clone(), true)), Loads { depth: Some(1.0), ..Loads::NONE });
        assert!(depth_only.fits(&a.on), "a depth clear fits a pass with its depth, whatever the colour");
        assert!(!depth_only.fits(&b.on));
        assert!(colour_clear(&a, RED).fits(&a.on));
        assert!(!colour_clear(&a, RED).fits(&Attachments { multiview: NonZeroU32::new(3), ..a.on.clone() }), "never a multiview pass");
        let without = PendingClear::new(None, None, Loads { colour: Some(RED), depth: Some(1.0), stencil: Some(0) });
        assert_eq!(without.loads, Loads::NONE, "an absent attachment clears nothing");
    }

    #[test]
    fn a_later_clear_keeps_what_it_does_not_set() {
        let first = Loads { colour: Some(RED), depth: Some(1.0), stencil: Some(0) };
        let later = Loads { colour: Some(BLUE), ..Loads::NONE };
        assert_eq!(first.then(later), Loads { colour: Some(BLUE), depth: Some(1.0), stencil: Some(0) });
    }
}
