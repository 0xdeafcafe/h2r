//! The object draws' per-draw constants, packed into the submission's
//! upload ring and bound at dynamic offsets (docs/games/h3/materials.md,
//! "Object materials").
//!
//! A draw's palette (storage), light probe and atmosphere (uniforms) used to
//! be a buffer each and a bind group over them, made every frame: thousands
//! of Metal allocations on a level. Now each draw is one blob in
//! `ExternalAttachments::uploads` (the ring `gfx` pools across submissions)
//! and the draw group of the ring's buffer is made once for a buffer and a
//! palette class, then selected with three dynamic offsets.
//!
//! A palette's window in a bind group has one size, so a palette is padded
//! to a class of [`CLASS_ROWS`] rows (at most twice its size) and a group is
//! made per class.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use super::probe::Probe;

/// The palette row counts a draw's palette is padded to (a row is a `vec4`).
pub const CLASS_ROWS: [usize; 7] = [64, 128, 256, 512, 1024, 2048, 4096];

const PROBE_BYTES: usize = std::mem::size_of::<Probe>();
const ATMOSPHERE_BYTES: usize = std::mem::size_of::<h3_tags::shader::Atmosphere>();

/// The most groups kept: a ring that grows leaves its older buffers' groups
/// behind.
const MAX_GROUPS: usize = 64;

/// The class of a palette of `rows` rows, and whether it was cut to fit the
/// last: `(class, truncated)`.
pub fn class_of(rows: usize) -> (usize, bool) {
    match CLASS_ROWS.iter().position(|&r| r >= rows) {
        Some(c) => (c, false),
        None => (CLASS_ROWS.len() - 1, true),
    }
}

/// Bytes of class `class`'s palette window.
pub fn window_bytes(class: usize) -> u64 {
    (CLASS_ROWS[class] * 16) as u64
}

/// A draw's blob: where each part is in it and its palette's class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub class: usize,
    /// The palette's, probe's and atmosphere's offsets from the blob's
    /// start, each a multiple of the alignment.
    pub offsets: [u32; 3],
    pub len: usize,
    pub truncated: bool,
}

/// Writes a draw's blob into `out` (cleared first): `palette` (padded with
/// zeros to its class), then `probe`, then `atmosphere`, each at an offset
/// multiple of `align`. The palette's rows beyond the last class are cut.
pub fn pack(palette: &[[f32; 4]], probe: &Probe, atmosphere: &h3_tags::shader::Atmosphere, align: usize, out: &mut Vec<u8>) -> Layout {
    out.clear();
    let (class, truncated) = class_of(palette.len());
    let rows = palette.len().min(CLASS_ROWS[class]);
    let probe_at = (window_bytes(class) as usize).next_multiple_of(align);
    let atmosphere_at = probe_at + PROBE_BYTES.next_multiple_of(align);
    let len = atmosphere_at + ATMOSPHERE_BYTES;
    out.resize(len, 0);
    out[..rows * 16].copy_from_slice(bytemuck::cast_slice(&palette[..rows]));
    out[probe_at..probe_at + PROBE_BYTES].copy_from_slice(bytemuck::cast_slice(probe));
    out[atmosphere_at..].copy_from_slice(bytemuck::cast_slice(atmosphere));
    Layout { class, offsets: [0, probe_at as u32, atmosphere_at as u32], len, truncated }
}

/// The three dynamic offsets of a blob staged at `base`; `None` when one
/// does not fit a `u32`.
pub fn offsets(base: u64, layout: &Layout) -> Option<[u32; 3]> {
    let at = |o: u32| u32::try_from(base + u64::from(o)).ok();
    Some([at(layout.offsets[0])?, at(layout.offsets[1])?, at(layout.offsets[2])?])
}

/// The offset alignment a blob's parts take on a device: the larger of its
/// uniform and storage offset alignments.
pub fn alignment(limits: &wgpu::Limits) -> usize {
    limits.min_uniform_buffer_offset_alignment.max(limits.min_storage_buffer_offset_alignment).max(4) as usize
}

static BUFFERS: AtomicU64 = AtomicU64::new(0);
static GROUPS: AtomicU64 = AtomicU64::new(0);
static DRAWS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

/// The buffers and bind groups the Halo 3 object path made ever, the draws
/// it encoded and the bytes it staged: `host.memory`'s `h3.object_*`
/// probes. Two readings apart show a frame's share; a settled scene makes
/// no per-draw buffer and no group, whatever its draws.
fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        mem_watch::register_probe("h3.object_buffers_created", || BUFFERS.load(Ordering::Relaxed));
        mem_watch::register_probe("h3.object_bind_groups_created", || GROUPS.load(Ordering::Relaxed));
        mem_watch::register_probe("h3.object_draws", || DRAWS.load(Ordering::Relaxed));
        mem_watch::register_probe("h3.object_staged_bytes", || BYTES.load(Ordering::Relaxed));
    });
}

/// Counts a buffer made by the object path.
pub fn buffer_made() {
    register();
    BUFFERS.fetch_add(1, Ordering::Relaxed);
}

/// Counts a bind group made by the object path.
pub fn group_made() {
    register();
    GROUPS.fetch_add(1, Ordering::Relaxed);
}

/// Counts `draws` encoded draws and `bytes` staged for them.
pub fn drawn(draws: usize, bytes: usize) {
    register();
    DRAWS.fetch_add(draws as u64, Ordering::Relaxed);
    BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
}

/// The draw group's layout (group 2): palette, probe and atmosphere, each
/// at a dynamic offset.
pub fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: true, min_binding_size: None },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("h3 object draw"),
        entries: &[
            entry(0, wgpu::BufferBindingType::Storage { read_only: true }),
            entry(1, wgpu::BufferBindingType::Uniform),
            entry(2, wgpu::BufferBindingType::Uniform),
        ],
    })
}

/// The draw groups made, by the ring buffer they bind and the palette
/// class.
#[derive(Default)]
pub struct Groups {
    groups: HashMap<(wgpu::Buffer, usize), wgpu::BindGroup>,
}

impl Groups {
    /// The group over `buffer` for palette class `class`; made once.
    pub fn get(&mut self, device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buffer: &wgpu::Buffer, class: usize) -> wgpu::BindGroup {
        if let Some(g) = self.groups.get(&(buffer.clone(), class)) {
            return g.clone();
        }
        if self.groups.len() >= MAX_GROUPS {
            self.groups.clear();
        }
        let window = |size: u64| wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer, offset: 0, size: wgpu::BufferSize::new(size) });
        group_made();
        let group = gfx::churn::create_bind_group(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("h3 object draw"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: window(window_bytes(class)) },
                    wgpu::BindGroupEntry { binding: 1, resource: window(PROBE_BYTES as u64) },
                    wgpu::BindGroupEntry { binding: 2, resource: window(ATMOSPHERE_BYTES as u64) },
                ],
            },
        );
        self.groups.insert((buffer.clone(), class), group.clone());
        group
    }

    pub fn len(&self) -> usize {
        self.groups.len()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_palette_takes_the_smallest_class_that_holds_it() {
        assert_eq!(class_of(0), (0, false));
        assert_eq!(class_of(64), (0, false));
        assert_eq!(class_of(65), (1, false));
        assert_eq!(class_of(300), (3, false));
        assert_eq!(class_of(4096), (6, false));
        assert_eq!(class_of(4097), (6, true));
    }

    #[test]
    fn a_blob_puts_each_part_on_the_alignment_and_pads_the_palette() {
        let palette = vec![[1.0f32, 2.0, 3.0, 4.0]; 70];
        let probe: Probe = [[5.0; 4]; 4];
        let atmosphere: h3_tags::shader::Atmosphere = [[6.0; 4]; 7];
        let mut out = Vec::new();
        let l = pack(&palette, &probe, &atmosphere, 256, &mut out);
        assert_eq!(l.class, 1, "70 rows take the 128-row class");
        assert_eq!(l.offsets, [0, 2048, 2304]);
        assert_eq!(l.len, out.len());
        assert!(l.offsets.iter().all(|o| o % 256 == 0));
        assert_eq!(&out[..16], bytemuck::cast_slice::<f32, u8>(&[1.0, 2.0, 3.0, 4.0]));
        assert!(out[70 * 16..2048].iter().all(|&b| b == 0), "the rows past the palette are zero");
        assert_eq!(&out[2048..2052], &5.0f32.to_le_bytes());
        assert!(out[2048 + 64..2304].iter().all(|&b| b == 0));
        assert_eq!(&out[2304..2308], &6.0f32.to_le_bytes());
        assert_eq!(out.len(), 2304 + 112);
    }

    #[test]
    fn a_palette_past_the_last_class_is_cut() {
        let palette = vec![[1.0f32; 4]; 5000];
        let mut out = Vec::new();
        let l = pack(&palette, &[[0.0; 4]; 4], &[[0.0; 4]; 7], 16, &mut out);
        assert!(l.truncated);
        assert_eq!(l.class, 6);
        assert_eq!(l.offsets[1] as usize, 4096 * 16);
    }

    #[test]
    fn the_offsets_add_to_the_stage_base() {
        let l = Layout { class: 0, offsets: [0, 1024, 1280], len: 1392, truncated: false };
        assert_eq!(offsets(512, &l), Some([512, 1536, 1792]));
        assert_eq!(offsets(u64::from(u32::MAX), &l), None);
    }

    #[test]
    fn the_alignment_is_the_larger_of_the_devices() {
        let mut limits = wgpu::Limits::default();
        limits.min_uniform_buffer_offset_alignment = 256;
        limits.min_storage_buffer_offset_alignment = 32;
        assert_eq!(alignment(&limits), 256);
        limits.min_uniform_buffer_offset_alignment = 16;
        assert_eq!(alignment(&limits), 32);
    }
}
