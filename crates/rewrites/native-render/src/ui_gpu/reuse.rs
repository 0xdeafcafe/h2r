//! The overlay's immutable GPU objects, kept between draws.
//!
//! The overlay records its commands when it prepares a frame and the walk
//! submits them later, so a buffer a draw reads must not be written again
//! before that submission: a rewritten persistent buffer would show the
//! next prepare's bytes in an earlier draw. Instead each distinct byte
//! string gets one buffer that is never written after creation, and each
//! distinct set of bindings one bind group. A frame that repeats the last
//! frame's quads, constants and textures (a HUD that has not changed)
//! creates nothing; one that changes creates only what changed.
//! Entries not used for [`KEEP`] frames are dropped, so a texture a group
//! binds is released after its last use. Dropping a handle never frees
//! what a pending submission still reads: wgpu holds that itself.

use std::collections::HashMap;

use wgpu::util::DeviceExt;

/// Frames an entry stays after its last use: a HUD drawn once per eye and
/// per layer reuses the last frame's objects several prepares on.
const KEEP: u64 = 8;

/// The most buffer bytes kept; past it every entry goes and the next
/// frames refill what they use.
const BUDGET: u64 = 64 << 20;

/// One resource a group binds.
#[derive(Clone, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub(super) enum Bound {
    View(wgpu::TextureView),
    Sampler(wgpu::Sampler),
    Buffer(wgpu::Buffer),
}

#[derive(PartialEq, Eq, Hash)]
struct GroupKey {
    layout: wgpu::BindGroupLayout,
    binds: Vec<(u32, Bound)>,
}

#[derive(PartialEq, Eq, Hash)]
struct BufferKey {
    usage: wgpu::BufferUsages,
    bytes: Box<[u8]>,
}

#[derive(Default)]
pub(super) struct Reuse {
    frame: u64,
    held: u64,
    buffers: HashMap<BufferKey, (wgpu::Buffer, u64)>,
    groups: HashMap<GroupKey, (wgpu::BindGroup, u64)>,
    /// Buffers and groups made since the first prepare.
    created: (u64, u64),
}

impl Reuse {
    /// A new frame prepares: entries unused for [`KEEP`] frames go.
    pub(super) fn next_frame(&mut self) {
        self.frame += 1;
        let oldest = self.frame.saturating_sub(KEEP);
        self.groups.retain(|_, (_, used)| *used > oldest);
        self.buffers.retain(|_, (_, used)| *used > oldest);
        self.held = self.buffers.values().map(|(b, _)| b.size()).sum();
        if self.held > BUDGET {
            self.buffers.clear();
            self.groups.clear();
            self.held = 0;
        }
    }

    /// A buffer holding `contents` (one word when empty), made the first
    /// time those bytes are asked for.
    pub(super) fn buffer(&mut self, device: &wgpu::Device, label: &str, contents: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let contents = if contents.is_empty() { &[0u8; 4][..] } else { contents };
        let key = BufferKey { usage, bytes: contents.into() };
        let frame = self.frame;
        let (created, held) = (&mut self.created.0, &mut self.held);
        let (buffer, used) = self.buffers.entry(key).or_insert_with_key(|key| {
            *created += 1;
            *held += key.bytes.len() as u64;
            (device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: &key.bytes, usage }), frame)
        });
        *used = frame;
        buffer.clone()
    }

    /// The group of `layout` over `binds` (binding, resource), made the
    /// first time.
    #[allow(dead_code)]
    pub(super) fn group(&mut self, device: &wgpu::Device, label: &str, layout: &wgpu::BindGroupLayout, binds: Vec<(u32, Bound)>) -> wgpu::BindGroup {
        let frame = self.frame;
        let created = &mut self.created.1;
        let (group, used) = self.groups.entry(GroupKey { layout: layout.clone(), binds }).or_insert_with_key(|key| {
            *created += 1;
            let entries: Vec<_> = key
                .binds
                .iter()
                .map(|(binding, bound)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: match bound {
                        Bound::View(v) => wgpu::BindingResource::TextureView(v),
                        Bound::Sampler(s) => wgpu::BindingResource::Sampler(s),
                        Bound::Buffer(b) => b.as_entire_binding(),
                    },
                })
                .collect();
            (device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout: &key.layout, entries: &entries }), frame)
        });
        *used = frame;
        group.clone()
    }

    /// `(buffers, groups)` made so far.
    #[cfg(test)]
    pub(super) fn created(&self) -> (u64, u64) {
        self.created
    }

    /// `(buffers, groups)` kept now.
    #[cfg(test)]
    pub(super) fn kept(&self) -> (usize, usize) {
        (self.buffers.len(), self.groups.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reuse test"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        })
    }

    #[test]
    fn the_same_bytes_and_bindings_make_nothing_the_second_time() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let layout = layout(&ctx.device);
        let mut reuse = Reuse::default();
        let usage = wgpu::BufferUsages::UNIFORM;
        reuse.next_frame();
        let a = reuse.buffer(&ctx.device, "a", &[1; 16], usage);
        let ga = reuse.group(&ctx.device, "a", &layout, vec![(1, Bound::Buffer(a.clone()))]);
        reuse.next_frame();
        let b = reuse.buffer(&ctx.device, "a", &[1; 16], usage);
        let gb = reuse.group(&ctx.device, "a", &layout, vec![(1, Bound::Buffer(b.clone()))]);
        assert_eq!(a, b);
        assert_eq!(ga, gb);
        assert_eq!(reuse.created(), (1, 1));
        let c = reuse.buffer(&ctx.device, "a", &[2; 16], usage);
        assert_ne!(a, c, "other bytes are another buffer: a buffer is never rewritten");
        assert_eq!(reuse.created().0, 2);
    }

    #[test]
    fn an_entry_unused_for_keep_frames_is_dropped() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut reuse = Reuse::default();
        reuse.next_frame();
        reuse.buffer(&ctx.device, "old", &[7; 16], wgpu::BufferUsages::VERTEX);
        for _ in 0..KEEP - 1 {
            reuse.next_frame();
        }
        assert_eq!(reuse.kept().0, 1, "still within the keep window");
        reuse.next_frame();
        assert_eq!(reuse.kept().0, 0);
    }

    #[test]
    fn an_empty_list_still_binds_one_word() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut reuse = Reuse::default();
        let buffer = reuse.buffer(&ctx.device, "empty", &[], wgpu::BufferUsages::INDEX);
        assert_eq!(buffer.size(), 4);
    }
}
