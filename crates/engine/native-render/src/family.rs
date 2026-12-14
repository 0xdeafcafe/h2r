//! What a game's shader family plugs into the world pass through
//! (docs/dev/multi-game.md, "Seams"; docs/engine/native-render/h1-shaders.md,
//! "Where the family plugs in").
//!
//! A game crate (`crates/games/<game>-render`) builds a [`ShaderFamily`]
//! over a level's world and installs it
//! ([`crate::program::ProgramSet::install_family`]); the world pass asks
//! each installed family, by material and by batch, whether a batch is its
//! own and takes the batch's pipeline and groups from it. A batch is
//! claimed by the content of its material (the looks the family was built
//! over), never by which game a map came from.
//!
//! Also here, what every family program shares: the view block's WGSL
//! ([`VIEW`]) and its bytes ([`frame_bytes`]).

use std::any::Any;

use crate::program::ViewInputs;

/// The view block and the game's view epilogue every family program draws
/// through: a family puts it ahead of its body, which owns bind groups 1
/// and up.
pub const VIEW: &str = include_str!("family/view.wgsl");

/// The view block's size in `f32`s (12 vectors), `view.wgsl`'s `Frame`.
pub const FRAME_FLOATS: usize = 48;

/// The view block for `view`: the clip rows `c[0..3]`, `c[10]`, `c[11]`,
/// the viewport, the W-buffer clip, the depth range and the fog ramps
/// `c[12]`, `c[16]`. **S** the fog colour: the view's fog block carries it
/// where the guest's fog pass reads it, which the family does not yet
/// read, so it is black.
pub fn frame_bytes(view: &ViewInputs) -> [f32; FRAME_FLOATS] {
    let c = &view.constants;
    let (range, clamp) = view.w_clip.unwrap_or(([0.0, view.z_scale], false));
    let shift = crate::program::target_shift(view.guest_size, view.size);
    let vectors: [[f32; 4]; 12] = [
        c[0],
        c[1],
        c[2],
        c[3],
        c[10],
        c[11],
        [view.guest_size.0 as f32, view.guest_size.1 as f32, view.z_scale, shift[0]],
        [range[0], range[1], if clamp { 2.0 } else { 1.0 }, shift[1]],
        [view.z_scale, range[0], range[1], 0.0],
        c[12],
        c[16],
        [0.0; 4],
    ];
    let mut out = [0.0; FRAME_FLOATS];
    for (k, v) in vectors.iter().enumerate() {
        out[k * 4..k * 4 + 4].copy_from_slice(v);
    }
    out
}

/// A write the world pass makes ahead of its packets: a buffer, an offset
/// into it and the bytes.
pub type Write = (wgpu::Buffer, u64, Vec<u8>);

/// One game's materials of a level, bound to the world's batches: what the
/// world pass asks of them. The family answers for the materials it was
/// built over and for no other.
pub trait ShaderFamily: Send + Sync + 'static {
    /// Who the family is, for the log. One installed family of a name
    /// replaces another of it ([`crate::program::ProgramSet::install_family`]).
    fn name(&self) -> &'static str;

    /// Whether `material` draws as one of the family's looks, which keeps
    /// no program state.
    fn has(&self, material: u16) -> bool;

    /// Whether a selected opaque material reads the live environment cube
    /// ([`crate::frame_graph::probe::current`]) at Planar and Full.
    fn live_probe(&self, _material: u16) -> bool {
        false
    }

    /// Whether batch `index` of the world is bound as the family's.
    fn has_batch(&self, index: usize) -> bool;

    /// Makes the pipelines of every look for these formats and stencil
    /// state; true when there is nothing to make or every one is made.
    fn pipelines(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> bool;

    /// Batch `index`'s pipeline, view group and own group, when the
    /// pipelines for these formats are made.
    fn batch(
        &self,
        index: usize,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, &wgpu::BindGroup)>;

    /// What a world packet drawing `material`'s batches reports to the
    /// pass it joins: the state [`ShaderFamily::batch`]'s pipeline was
    /// made with.
    fn described(
        &self,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<gfx::pipeline::PipelineKey>;

    /// The writes that bring the family's view groups up to date for
    /// `view`, made each frame ahead of the world's packets.
    fn frame_write(&self, view: &ViewInputs) -> Vec<Write>;

    /// A mirror or probe replays the view after its opaque pass. Families
    /// that keep lighting or exposure in separate buffers can leave those
    /// untouched and write just the replay's projection and eye.
    fn replay_write(&self, view: &ViewInputs) -> Vec<Write> {
        self.frame_write(view)
    }

    /// The unit vector towards the sun the family's level names, when it
    /// names one: the sun the Dynamic lighting row casts on the level.
    fn to_sun(&self) -> Option<[f32; 3]> {
        None
    }

    /// The family's light list as the view's world stage leaves it under
    /// Dynamic lighting: the view's lights nearest `eye`, live, each with
    /// its record in `published` (the frame's local shadows). Written after
    /// [`ShaderFamily::frame_write`]'s. `None` for a family with no light
    /// list.
    fn lights_write(&self, eye: [f32; 3], published: Option<&crate::local_shadows::Published>) -> Option<Write> {
        let _ = (eye, published);
        None
    }

    /// `self` as [`Any`], for the family's own game crate to reach it
    /// ([`crate::program::ProgramSet::family`]).
    fn as_any(&self) -> &dyn Any;

    /// [`ShaderFamily::as_any`], mutable.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}
