//! The family's binding to the world pass: the Halo 1 materials of a level
//! as [`H1World`], a `native_render::family::ShaderFamily` held by
//! `program::ProgramSet` beside the translated programs
//! (docs/engine/native-render/h1-shaders.md, "Where the family plugs in").
//! A batch of an H1 material takes the look's pipeline
//! ([`super::pipeline`]), the view block at group 0 and its own group
//! (uniform, base map, lightmap page, sampler) at group 1; the draws are
//! the world's, in its slot ranges.
//!
//! A part an H1 material places (a rigid instance) stays on the guest: the
//! loader refuses it by name. A multiview pass makes no H1 pipeline, so its
//! H1 batches are not drawn there (logged once).

use std::collections::HashMap;

use native_render::family::{FRAME_FLOATS, ShaderFamily, Write, frame_bytes};

use super::look::{Family, H1Look, Role};
use super::pipeline::{self, Layouts, PipelineKey};
use native_render::gpu::{Image, texture};
use native_render::look::Stage;
use native_render::program::ViewInputs;
use native_render::world::{LightmapKey, World};

type Built = (PipelineKey, wgpu::TextureFormat, wgpu::TextureFormat, wgpu::StencilState);

/// A level's Halo 1 materials, bound.
pub struct H1World {
    looks: HashMap<u16, H1Look>,
    layouts: Layouts,
    frame: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    /// Per batch of the world: its group, for a batch of an H1 material.
    groups: Vec<Option<wgpu::BindGroup>>,
    pipelines: HashMap<Built, wgpu::RenderPipeline>,
}

impl H1World {
    /// Binds `looks` (by material) over `world`'s batches. `stage_image`
    /// decodes a look's base bitmap; `lightmap` gives a batch's page.
    /// `None` when no batch of the world names one of the looks.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        looks: HashMap<u16, H1Look>,
        stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
        lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
    ) -> Option<Self> {
        if !world.batches.iter().any(|b| looks.contains_key(&b.material)) {
            return None;
        }
        let layouts = Layouts::new(device);
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("h1 frame"),
            size: (FRAME_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("h1 frame"),
            layout: &layouts.frame,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("h1 sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white = texture(device, queue, &Image::solid([255; 4]), "h1 white");
        let mut bases: HashMap<u16, wgpu::TextureView> = HashMap::new();
        let mut pages: HashMap<LightmapKey, wgpu::TextureView> = HashMap::new();
        let mut groups = Vec::with_capacity(world.batches.len());
        for b in &world.batches {
            let Some(look) = looks.get(&b.material) else {
                groups.push(None);
                continue;
            };
            let base = bases.entry(b.material).or_insert_with(|| {
                look.bitmaps
                    .iter()
                    .find(|(role, _)| *role == Role::Base)
                    .and_then(|&(_, bitmap)| stage_image(Stage::Bitmap { bitmap, image: 0 }))
                    .map_or_else(|| white.clone(), |i| texture(device, queue, &i, "h1 base"))
            });
            let page = b.lightmap.and_then(|k| {
                if let std::collections::hash_map::Entry::Vacant(e) = pages.entry(k) {
                    e.insert(texture(device, queue, &lightmap(k)?, "h1 lightmap"));
                }
                pages.get(&k).cloned()
            });
            let mut flags = look.uniforms.flags;
            flags[0] = f32::from(u8::from(page.is_some()));
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("h1 batch"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&uniform, 0, bytemuck::cast_slice(&flags));
            let page = page.unwrap_or_else(|| white.clone());
            groups.push(Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("h1 batch"),
                layout: &layouts.batch,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(base) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&page) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            })));
        }
        Some(Self { looks, layouts, frame, frame_group, groups, pipelines: HashMap::new() })
    }

    /// The look of `material`.
    pub fn look(&self, material: u16) -> Option<&H1Look> {
        self.looks.get(&material)
    }
}

/// Binds the level's Halo 1 materials (`looks`, by material) to `set`'s
/// world batches, so their parts draw with the family's look
/// ([`H1World`]). `stage_image` decodes a look's base bitmap; `lightmap`
/// gives a batch's page. Without a batch of theirs it holds nothing.
#[allow(clippy::too_many_arguments)]
pub fn install(
    set: &mut native_render::program::ProgramSet,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    looks: HashMap<u16, H1Look>,
    stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
    lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
) {
    let family = H1World::new(device, queue, world, looks, stage_image, lightmap);
    set.install_family(NAME, family.map(|f| Box::new(f) as Box<dyn ShaderFamily>));
}

/// The family's name in the program set.
pub const NAME: &str = "halo 1";

impl ShaderFamily for H1World {
    fn name(&self) -> &'static str {
        NAME
    }

    /// Whether `material` draws as a Halo 1 look.
    fn has(&self, material: u16) -> bool {
        self.looks.contains_key(&material)
    }

    /// Whether batch `index` has its group.
    fn has_batch(&self, index: usize) -> bool {
        self.groups.get(index).is_some_and(Option::is_some)
    }

    /// Makes the pipelines of every look for these formats and stencil
    /// state, once per key. A multiview pass makes none.
    fn pipelines(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> bool {
        if native_render::program::drawing_multiview() {
            logging::warn_once!(target: "native_render", "halo 1 parts are not drawn in a multiview pass yet");
            return false;
        }
        for look in self.looks.values() {
            debug_assert_eq!(look.family, Family::Placeholder);
            let built = (look.key, color, depth, stencil.clone());
            self.pipelines.entry(built).or_insert_with(|| {
                pipeline::build_with(device, &self.layouts, &look.key, color, Some(depth), stencil)
            });
        }
        true
    }

    /// Batch `index`'s pipeline, view group and own group, when the
    /// pipelines for these formats are made.
    fn batch(
        &self,
        index: usize,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, &wgpu::BindGroup)> {
        let key = self.looks.get(&material)?.key;
        let pipeline = self.pipelines.get(&(key, color, depth, stencil.clone()))?;
        Some((pipeline, &self.frame_group, self.groups.get(index)?.as_ref()?))
    }

    /// What a world packet drawing `material`'s batches reports to the
    /// pass it joins ([`pipeline::described`]).
    fn described(
        &self,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<gfx::pipeline::PipelineKey> {
        Some(pipeline::described(&self.looks.get(&material)?.key, color, depth, stencil))
    }

    /// The view block's buffer, offset and bytes for `view`.
    fn frame_write(&self, view: &ViewInputs) -> Vec<Write> {
        vec![(self.frame.clone(), 0, bytemuck::cast_slice(&frame_bytes(view)).to_vec())]
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
