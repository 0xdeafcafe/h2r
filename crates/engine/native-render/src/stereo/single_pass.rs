//! Single-pass stereo (docs/engine/native-render/stereo-single-pass.md):
//! both eyes drawn by one multiview pass on a two-layer target, the
//! program picking its eye's camera by `@builtin(view_index)`.
//!
//! - [`multiview`]: whether the device draws two views in a pass (wgpu's
//!   `MULTIVIEW`, which Metal gives through vertex amplification; `gfx`
//!   asks for it and the view count at device creation).
//! - [`EyeViews`]: both eyes' view registers (`c[0..18]`,
//!   [`ViewInputs::constants`]), the block a stereo program reads.
//! - [`eye_views_wgsl`]: the block's declaration and `eye_row(eye, i)`;
//!   `mono_eye()` is the eye a pipeline made for one eye draws (the
//!   `STEREO_EYE` override), so one module serves both.
//! - [`Layered`]: a two-layer target, the whole array for the multiview
//!   pass and each eye's layer for the passes that stay per eye.

use std::num::NonZeroU32;

use crate::program::{VIEW_CONSTANTS, ViewInputs};

/// The eyes a stereo pass draws.
pub const EYES: u32 = 2;

/// A multiview pass's and pipeline's views: layer 0 the left eye, layer 1
/// the right (`gfx::pipeline::MULTIVIEW_MASK`, which a
/// `PipelineKey::multiview` pipeline is made with).
pub const MULTIVIEW_MASK: NonZeroU32 = gfx::pipeline::MULTIVIEW_MASK;

/// Where a translated program reads the eye block: group 0 (its uniforms'
/// group), beside the vertex and pixel uniforms.
pub const EYE_VIEWS_BINDING: u32 = shaders::vsh::EYE_VIEWS_BINDING;

/// Whether `device` draws both eyes in one pass: the `MULTIVIEW` feature
/// and a view count of at least [`EYES`].
pub fn multiview(device: &wgpu::Device) -> bool {
    device.features().contains(wgpu::Features::MULTIVIEW) && device.limits().max_multiview_view_count >= EYES
}

/// Both eyes' view registers, left then right: what `eye_row` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeViews(pub [[[f32; 4]; VIEW_CONSTANTS]; 2]);

impl EyeViews {
    /// The block's size in bytes.
    pub const SIZE: u64 = (2 * VIEW_CONSTANTS * 16) as u64;

    /// The eyes' view registers as each eye's walk would have given them
    /// (`program::frame_vertex`: the screen-texel mapping moved by the
    /// eye's half-pixel shift, `program::shift_screen_texels`).
    pub fn of(eyes: [&ViewInputs; 2]) -> Self {
        Self(eyes.map(|v| {
            let mut c = v.constants;
            crate::program::shift_screen_texels(&mut c, crate::program::target_shift(v.guest_size, v.size));
            c
        }))
    }

    /// The uniform's bytes: the WGSL layout (`array<array<vec4f, 18>, 2>`)
    /// is the array's own.
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(&self.0)
    }
}

/// The WGSL a stereo program includes: the [`EyeViews`] block at
/// `group`/`binding`, `eye_row(eye, i)` (register `i` of `eye`'s view)
/// and `mono_eye()`. A multiview entry point passes its
/// `@builtin(view_index)`; an entry point for one eye passes
/// `mono_eye()`, the pipeline's `STEREO_EYE` (0 unless set). The
/// translated programs declare the same block
/// (`shaders::vsh::VertexOptions::stereo_rows`).
pub fn eye_views_wgsl(group: u32, binding: u32) -> String {
    shaders::vsh::eye_views_wgsl(group, binding, VIEW_CONSTANTS)
}

/// The eye block's entry in a stereo program's uniforms layout (group 0,
/// [`EYE_VIEWS_BINDING`]).
pub fn eye_layout_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: EYE_VIEWS_BINDING,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(EyeViews::SIZE),
        },
        count: None,
    }
}

/// The device's one eye block, bound by every stereo program's uniforms
/// group ([`eye_layout_entry`]) and written by the stereo pass before it
/// draws ([`write_eyes`]). A mono draw never reads it.
pub fn eye_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    static BUFFERS: std::sync::Mutex<Vec<(wgpu::Device, wgpu::Buffer)>> = std::sync::Mutex::new(Vec::new());
    let mut all = BUFFERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, buffer)) = all.iter().find(|(d, _)| d == device) {
        return buffer.clone();
    }
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("stereo eye views"),
        size: EyeViews::SIZE,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    all.push((device.clone(), buffer.clone()));
    buffer
}

/// Writes both eyes' registers for the stereo pass about to be submitted.
pub fn write_eyes(device: &wgpu::Device, queue: &wgpu::Queue, eyes: &EyeViews) {
    queue.write_buffer(&eye_buffer(device), 0, eyes.as_bytes());
}

/// A stereo program's module on `device`: its mono text, and where the
/// device draws multiview its `vs_stereo` entry after it (naga refuses
/// `@builtin(view_index)` without the feature).
pub fn program_source<'a>(device: &wgpu::Device, wgsl: &'a str, stereo_entry: Option<&str>) -> std::borrow::Cow<'a, str> {
    match stereo_entry {
        Some(entry) if multiview(device) => std::borrow::Cow::Owned(format!("{wgsl}{entry}")),
        _ => std::borrow::Cow::Borrowed(wgsl),
    }
}

thread_local! {
    /// The right eye's view while the stereo run records
    /// ([`set_second_eye`]).
    static SECOND_EYE: std::cell::RefCell<Option<ViewInputs>> = const { std::cell::RefCell::new(None) };
    /// Whether the run's world stage will write the sun's block for both
    /// eyes ([`set_sun_block_stereo`]).
    static SUN_BLOCK_STEREO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The sun's block in both orders, for the stages between and after
    /// the runs ([`stash_sun`]).
    static SUN: std::cell::RefCell<Option<SunStash>> = const { std::cell::RefCell::new(None) };
}

/// The right eye's view while a stage records both eyes
/// (`Stage::record_stereo` gets the left's): the sun's block reads each
/// eye's rows from it.
pub fn set_second_eye(view: Option<ViewInputs>) {
    SECOND_EYE.with_borrow_mut(|v| *v = view);
}

/// The view [`set_second_eye`] set.
pub fn second_eye() -> Option<ViewInputs> {
    SECOND_EYE.with_borrow(|v| *v)
}

/// Says the stage that writes the Dynamic sun's block for both eyes (the
/// world's) is in the run being chosen: a stage that reads the block
/// ([`sun_block_stereo`]) can then draw both eyes. Cleared as a run is
/// chosen.
pub fn set_sun_block_stereo(ready: bool) {
    SUN_BLOCK_STEREO.set(ready);
}

/// Whether the world stage of the run being chosen writes the sun's block
/// for both eyes.
pub fn sun_block_stereo() -> bool {
    SUN_BLOCK_STEREO.get()
}

/// The sun's block ([`crate::sun_world::SunBlock`]) as the run's draws and
/// the walks between them read it.
struct SunStash {
    buffer: wgpu::Buffer,
    /// Both eyes' rows, the left's first: what a multiview pass reads.
    both: Vec<u8>,
    /// The same with the right eye's rows first: what a walk of the right
    /// eye alone reads.
    right_first: Vec<u8>,
}

/// The sun block's bytes in `buffer` for the stages that walk between and
/// after the runs: `both` (each eye's rows, the left's first, as the run
/// draws with them) and `right_first` (the right eye's rows first, for the
/// stages that walk the right eye). `None` when the draw has no sun block.
pub fn stash_sun(block: Option<(wgpu::Buffer, Vec<u8>, Vec<u8>)>) {
    SUN.with_borrow_mut(|v| *v = block.map(|(buffer, both, right_first)| SunStash { buffer, both, right_first }));
}

/// Writes the stashed block with the right eye's rows first
/// ([`stash_sun`]): the queue orders it after the submits already made and
/// before the next.
pub fn write_right_sun(queue: &wgpu::Queue) {
    SUN.with_borrow(|v| {
        if let Some(sun) = v {
            queue.write_buffer(&sun.buffer, 0, &sun.right_first);
        }
    });
}

/// Writes the stashed block with both eyes' rows, the left's first, as a
/// multiview pass reads it ([`stash_sun`]).
pub fn write_both_sun(queue: &wgpu::Queue) {
    SUN.with_borrow(|v| {
        if let Some(sun) = v {
            queue.write_buffer(&sun.buffer, 0, &sun.both);
        }
    });
}

/// One two-layer target of a stereo draw.
#[derive(Clone, Debug)]
pub struct Layered {
    pub texture: wgpu::Texture,
    /// Both layers, for the multiview pass ([`MULTIVIEW_MASK`]).
    pub array: wgpu::TextureView,
    /// Each eye's layer alone, for a pass drawn per eye.
    pub layers: [wgpu::TextureView; 2],
    pub format: wgpu::TextureFormat,
    pub size: (u32, u32),
}

impl Layered {
    /// A two-layer `format` target of `size` per eye.
    pub fn new(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: EYES },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let array = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_array_layer: 0,
            array_layer_count: Some(EYES),
            ..Default::default()
        });
        let layer = |n: u32| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: n,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let layers = [layer(0), layer(1)];
        Self { texture, array, layers, format, size }
    }

    /// Layer `eye` as a copy's source or destination.
    pub fn layer_copy(&self, eye: u32) -> wgpu::TexelCopyTextureInfo<'_> {
        wgpu::TexelCopyTextureInfo {
            texture: &self.texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x: 0, y: 0, z: eye },
            aspect: wgpu::TextureAspect::All,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(first: f32) -> ViewInputs {
        ViewInputs {
            eye_view: true,
            constants: std::array::from_fn(|i| [first + i as f32, 0.0, 0.0, 1.0]),
            guest_size: (640, 480),
            size: (1280, 960),
            z_scale: 1.0,
            w_clip: None,
        }
    }

    /// The block holds the left eye's registers, then the right's, each
    /// register a vec4 at 16 bytes: `eye_row(eye, i)` is register `i` of
    /// `eye`'s own walk.
    #[test]
    fn eye_row_reads_each_eyes_own_registers_in_order() {
        let (left, right) = (view(100.0), view(200.0));
        let block = EyeViews::of([&left, &right]);
        let bytes = block.as_bytes();
        assert_eq!(bytes.len() as u64, EyeViews::SIZE);
        let register = |eye: usize, i: usize| -> f32 {
            let at = (eye * VIEW_CONSTANTS + i) * 16;
            f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
        };
        for i in 0..VIEW_CONSTANTS {
            assert_eq!(register(0, i), 100.0 + i as f32, "left eye, c[{i}]");
            assert_eq!(register(1, i), 200.0 + i as f32, "right eye, c[{i}]");
        }
    }

    #[test]
    fn the_wgsl_declares_the_block_where_asked() {
        let wgsl = eye_views_wgsl(2, 5);
        assert!(wgsl.contains("@group(2) @binding(5) var<uniform> eye_views: EyeViews;"));
        assert!(wgsl.contains(&format!("array<array<vec4f, {VIEW_CONSTANTS}>, 2>")));
        assert!(wgsl.contains("fn eye_row(eye: u32, i: u32) -> vec4f"));
    }
}
