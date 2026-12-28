//! The **Rendered** preview of an effect or a particle
//! (docs/apps/studio/rich-editors.md, "Effects, particles, decals and
//! sky"): the game's own GPU particle draw, offscreen, with no level.
//!
//! A `prt3` is built as the frame graph's particle stage builds a system
//! (`game_render::native_particle_systems::admit`), read from the shown
//! map with the document's edits laid over it: the tag decoded
//! (`tags::effects::particle`), its definition baked
//! (`native_render::particle_definition::definition`, with the engine's
//! function tables and constants), the blend and constants from its
//! shader template (`particle_templates::template` and `look`), the
//! sprite sheet and the page the draw binds (`sprite_page`, stacked when
//! the sprites sit on several images, `native_render::sprite_stack`), and
//! the bitmap decoded as the game decodes it
//! (`native_render::load::decode_image`). A system the game would refuse is
//! refused here with the same name ([`refusal`]).
//!
//! The particles are Studio's: the schematic's emitter model
//! (`super::preview`) places them, and each becomes a mirror birth
//! ([`birth`]) at its own age, as the game hands the GPU its own particles
//! (`native_render::particle_mirror`). The GPU evaluates every curve,
//! picks the sprite frame, lays the quad and blends it with the
//! template's pass (`ParticleCompute`, `ParticleDraw`). What is Studio's
//! and not the game's is said under the picture ([`APPROXIMATIONS`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::io::{Read, Seek};

use frame_scene::RenderCamera;
use guest_layout::memory::{GuestMemory, MemFault};
use level_objects::particle_templates as systems;
use map::{FourCC, Map, TagId};
use native_render::gpu::Image;
use native_render::particle_compute::{Blend, DrawBinding, GpuParticles, ParticleCompute, ParticleDraw};
use native_render::particle_definition::{self as pd, Sheet};
use native_render::particle_mirror::{self, Key};
use native_render::particle_system::{Definition, GUEST, HELD_INPUTS, MAX_CAPACITY, Spawn, Sprite, flag};
use tags::effects::function::Tables;
use tags::effects::particle::Particle as ParticleTag;

use super::preview::{self, Dot};
use super::{Effect, System as FxSystem};

/// `[0x0043f17c]`, the rotation's scale: a turn in radians
/// (`sim_effects::particle::shape`).
pub const ANGLE_SCALE: f32 = TAU;
/// `[0x004123ec]`, flag `0x2000`'s rotation offset: a quarter turn
/// (`sim_ai::firing_positions::eval`).
pub const SPIN: f32 = FRAC_PI_2;
/// What flag `0x180` scales the particle's tint by:
/// `[0x0045dbb4] * 255 * [0x0045dc0c]`, `1/255 * 255 * 2`
/// (`particle_definition::Image::tint_scale`).
pub const TINT_SCALE: f32 = 2.0;
/// The picture's format: the one Studio's offscreen previews draw in
/// (`scenario_edit::render::UI_FORMAT`).
pub const FORMAT: wgpu::TextureFormat = scenario_edit::render::UI_FORMAT;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Particles one system holds in the picture.
pub const CAPACITY: u32 = if (preview::MAX_PARTICLES as u32) < MAX_CAPACITY {
    preview::MAX_PARTICLES as u32
} else {
    MAX_CAPACITY
};
/// A birth's packed tint that leaves the particle's own colour as it is.
pub const WHITE: u32 = 0x00ff_ffff;
/// The looks one particle is drawn with in a picture at most: each is a
/// draw of its own.
pub const LOOKS: usize = 24;

/// What the picture does not take from the game, said under it.
pub const APPROXIMATIONS: &str = "Placed by ick's emitter model: no movement tag (gravity, drag, \
collision), ick's random draws, every location at the origin. \
Particles are unlit.";

/// A `prt3` ready to draw: all the frame graph's system holds but its
/// births.
pub struct System {
    pub particle: TagId,
    /// `particle_definition::definition`, its look from the template, then
    /// `particle_mirror::owned` with the emitter's alpha and size at 1
    /// ([`Look`] gives a draw its own). It takes each birth's tint, which
    /// carries the emitter's: the game tints a particle that asks for it
    /// (flag `0x180`) by the light where it is, times [`TINT_SCALE`], and in
    /// a plain light the two make 1.
    pub definition: Definition,
    pub sprites: Vec<Sprite>,
    pub blend: Blend,
    /// The template's path (`particle_templates::TEMPLATES`).
    pub template: &'static str,
    pub bitmap: TagId,
    pub image: Image,
}

/// A refusal's name (the game's: `native_particle_systems`, `particle_definition::Refused`)
/// in words, keeping the name for a search.
pub fn refusal(name: &str) -> String {
    let words = if let Some(part) = name.strip_prefix("template_") {
        if part == "unnamed" {
            "it names no shader template".to_owned()
        } else {
            format!("its template {part} is not a particle template the game's draw matches")
        }
    } else {
        match name {
            "no_bitmap" => "it names no bitmap".to_owned(),
            "bitmap_decode" => "its bitmap does not decode from this map".to_owned(),
            "bitmap_stack" => "its sprites' images do not stack into one".to_owned(),
            "no_postprocess" => "its template binds constants the tag has no compiled shader for".to_owned(),
            "animated_constants" => "its shader's constants are animated, which the draw does not apply".to_owned(),
            "uv_transform" => "its shader moves the sprite window, which the draw does not apply".to_owned(),
            "vector_missing" | "colour_missing" => "its shader lacks a constant the template binds".to_owned(),
            "edge_fade_unbound" => "it faces an axis under a template with no edge fade".to_owned(),
            "orientation_3" | "orientation_4" | "orientation_other" => {
                "its orientation class has no draw".to_owned()
            }
            "tag_unread" | "bitmap_unread" | "bitmap_sequences" | "bitmap_sprites" => {
                "its tag or bitmap does not read".to_owned()
            }
            _ => "the game's particle path refuses it".to_owned(),
        }
    };
    format!("{words} ({name})")
}

/// The shown map, with the document's edits, as the guest memory the
/// game's particle readers take: read by virtual address, never written.
struct MapMem<'a, R: Read + Seek>(RefCell<&'a mut Map<R>>);

impl<R: Read + Seek> GuestMemory for MapMem<'_, R> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let fault = MemFault { addr, len: buf.len() as u32, write: false };
        let mut map = self.0.try_borrow_mut().map_err(|_| fault)?;
        let bytes = tags::effects::Memory::read(&mut **map, addr, buf.len()).map_err(|_| fault)?;
        if bytes.len() != buf.len() {
            return Err(fault);
        }
        buf.copy_from_slice(&bytes);
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        Err(MemFault { addr, len: data.len() as u32, write: true })
    }
}

/// Sequences and sprites read at most (`mirror_host`'s bounds).
const SEQUENCES: u32 = 256;
const SPRITES: u32 = 1024;

/// The bitmap at `bitmap`'s sprite sequences as the callback reads them
/// (`engine::particle_emission` step 3, `mirror_host::sheet`): type 3 at
/// `+0`, the sequences at `+0x3c` (0x3c bytes each), each one's sprites
/// at `+0x34` (0x20 bytes each: the image at `+0`, the window at `+8`, the
/// registration at `+0x18`). With each sprite's image, in the same shape.
fn sheet(m: &dyn GuestMemory, bitmap: u32) -> Result<Option<(Sheet, Vec<Vec<u16>>)>, &'static str> {
    let unread = |_| "bitmap_unread";
    if m.u16(bitmap).map_err(unread)? != pd::SPRITES {
        return Ok(None);
    }
    let (count, at) = (m.u32(bitmap + 0x3c).map_err(unread)?, m.u32(bitmap + 0x40).map_err(unread)?);
    if count > SEQUENCES {
        return Err("bitmap_sequences");
    }
    let mut sequences = Vec::with_capacity(count as usize);
    let mut pages = Vec::with_capacity(count as usize);
    for s in 0..count {
        let sequence = at.wrapping_add(s * 0x3c);
        let (n, sprites) = (
            m.u32(sequence.wrapping_add(0x34)).map_err(unread)?,
            m.u32(sequence.wrapping_add(0x38)).map_err(unread)?,
        );
        if n > SPRITES {
            return Err("bitmap_sprites");
        }
        let mut row = Vec::with_capacity(n as usize);
        let mut on = Vec::with_capacity(n as usize);
        for k in 0..n {
            let sprite = sprites.wrapping_add(k * 0x20);
            let f = |o: u32| m.f32(sprite.wrapping_add(o)).map_err(unread);
            on.push(m.u16(sprite).map_err(unread)?);
            row.push(Sprite {
                window: [f(8)?, f(0xc)?, f(0x10)?, f(0x14)?],
                registration: [f(0x18)?, f(0x1c)?],
                _pad: [0.0; 2],
            });
        }
        sequences.push(row);
        pages.push(on);
    }
    Ok(Some((Sheet { sequences }, pages)))
}

/// `particle` built from `map` (the shown map with the document's
/// edits) as the game builds the system that draws it, or why the game
/// would not draw it ([`refusal`]'s words).
pub fn build<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    particle: TagId,
) -> Result<System, String> {
    let entry = map.tag(particle).map_err(|e| format!("{e}"))?.clone();
    if entry.group != FourCC(*b"prt3") {
        return Err("not a particle (prt3)".to_owned());
    }
    let root = entry.location.ok_or("the particle has no data in this map")?.address;
    let tag: ParticleTag =
        tags::effects::read(map, particle).map_err(|e| format!("the particle does not read: {e}"))?;
    // The draw's bitmap: the compiled shader's first bitmap parameter,
    // which is the tag's first `bitm` parameter.
    let bitmap = tag
        .parameters
        .iter()
        .find(|p| p.bitmap.group == FourCC(*b"bitm") && p.bitmap.id != TagId::NULL)
        .map(|p| p.bitmap.id)
        .ok_or_else(|| refusal("no_bitmap"))?;
    let bitmap_at = map
        .tag(bitmap)
        .ok()
        .and_then(|t| t.location)
        .map(|l| l.address)
        .ok_or_else(|| refusal("bitmap_unread"))?;
    let name = map.tag(tag.shader_template.id).ok().and_then(|t| t.name.clone());
    let template = systems::template(name.as_deref()).map_err(refusal)?;
    let (mut definition, sheet, pages, page) = {
        let mem = MapMem(RefCell::new(&mut *map));
        let sheet = sheet(&mem, bitmap_at).map_err(refusal)?;
        let image = pd::Image {
            angle_scale: ANGLE_SCALE,
            spin: SPIN,
            tint_scale: TINT_SCALE,
            tables: Tables::engine(),
        };
        let mut definition =
            pd::definition(&tag, sheet.as_ref().map(|(s, _)| s), &image).map_err(|r| refusal(r.name()))?;
        definition.look = systems::look(&mem, root, template, definition.look.orientation).map_err(refusal)?;
        particle_mirror::check(definition.look.orientation as u16).map_err(|r| refusal(r.name()))?;
        let page = systems::sprite_page(&mem, root, bitmap_at).map_err(refusal)?;
        let (sheet, pages) = sheet.map_or((None, Vec::new()), |(s, p)| (Some(s), p));
        (definition, sheet, pages, page)
    };
    if template.bump {
        let mut library =
            tags_material::ShaderLibrary::read(map).map_err(|e| format!("the shader library does not read: {e}"))?;
        definition.look.bump = native_render::particle_material::bump_matrix(&mut library, particle).map_err(refusal)?;
    }
    let mut definition = particle_mirror::owned(
        &definition,
        &Key { definition: root, bitmap: bitmap_at, tint: [1f32.to_bits(); 4], size: 1f32.to_bits() },
    );
    (definition.flags, definition.tint) = (definition.flags | flag::PARTICLE_TINT, [1.0; 4]);
    let mut sprites = sheet.as_ref().map(Sheet::sprites).unwrap_or_default();
    let mut used: Vec<u16> = pages.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    let image = match sheet {
        // Sprites on several images: stacked into one, as the game does.
        Some(mut sheet) if used.len() >= 2 => {
            let mut images = Vec::with_capacity(used.len());
            for &p in &used {
                let i = native_render::load::decode_image(map, files, bitmap, usize::from(p))
                    .ok_or_else(|| refusal("bitmap_decode"))?;
                images.push((p, i));
            }
            let sizes: Vec<(u16, [u32; 2])> = images.iter().map(|(p, i)| (*p, [i.width, i.height])).collect();
            let stack = native_render::sprite_stack::stack(&sizes).ok_or_else(|| refusal("bitmap_stack"))?;
            let refs: Vec<(u16, &Image)> = images.iter().map(|(p, i)| (*p, i)).collect();
            let image = stack.compose(&refs).ok_or_else(|| refusal("bitmap_stack"))?;
            sheet.restack(&pages, &stack);
            sprites = sheet.sprites();
            image
        }
        _ => native_render::load::decode_image(map, files, bitmap, page.max(0) as usize)
            .ok_or_else(|| refusal("bitmap_decode"))?,
    };
    Ok(System {
        particle,
        definition,
        sprites,
        blend: template.blend,
        template: template.name,
        bitmap,
        image,
    })
}

// ---- births ----------------------------------------------------------

/// The particle word (`+0x14`): bit 0 flips u, bit 16 flips v and the
/// high half picks the sequence, each read only where the definition's
/// flags ask (`particle_compute.wgsl`). From the particle's own draws.
pub fn words(random: [f32; 4]) -> u32 {
    let high = (random[2].clamp(0.0, 1.0) * 65535.0) as u32;
    high << 16 | u32::from(random[3] >= 0.5)
}

/// `dot` as the mirror's birth at the preview's `clock`: at its own age
/// and lifespan, with its draws, its spin phase and the held inputs at
/// their schematic values (`preview::inputs`), its velocity as the axis
/// the axis classes face along, and no tint of its own.
pub fn birth(dot: &Dot, clock: f32, id: u32) -> Spawn {
    let v = preview::inputs(dot.age, dot.lived, dot.random, dot.system_age, clock);
    let axis = if dot.velocity.iter().any(|x| *x != 0.0) { dot.velocity } else { [0.0, 0.0, 1.0] };
    Spawn {
        position: dot.position,
        lifetime: dot.life.max(0.01),
        velocity: [0.0; 3],
        id,
        random: [v[2], v[3], v[14], v[15]],
        words: words(dot.random),
        tint: WHITE,
        age: dot.lived.max(0.0),
        spin: v[11],
        spin_rate: 0.0,
        axis,
        guest: std::array::from_fn::<f32, GUEST, _>(|k| HELD_INPUTS.get(k).map_or(0.0, |&i| v[i as usize])),
    }
}

/// What a draw takes from the emitter for all its births: the callback's
/// alpha and size (`particle_mirror::Key`). Its colour is each birth's tint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub alpha: f32,
    pub size: f32,
}

impl Look {
    pub const ONE: Self = Self { alpha: 1.0, size: 1.0 };

    /// How far apart two looks are; up to 1 they are drawn as one.
    fn apart(self, other: Self) -> f32 {
        let size = (self.size - other.size).abs() / (0.04 * self.size.max(other.size)).max(1e-4);
        ((self.alpha - other.alpha).abs() * 32.0).max(size)
    }
}

/// The births one draw makes: of one particle, with one look.
#[derive(Clone, Debug)]
pub struct Batch {
    pub particle: TagId,
    pub look: Look,
    pub births: Vec<Spawn>,
}

impl Batch {
    /// What it shows, in words that are others when it shows another thing.
    pub fn key(&self, out: &mut Vec<u32>) {
        out.extend([self.particle.0, self.look.alpha.to_bits(), self.look.size.to_bits(), self.births.len() as u32]);
        out.extend(self.births.iter().flat_map(|b| {
            let [x, y, z] = b.position.map(f32::to_bits);
            [b.age.to_bits(), x, y, z, b.tint]
        }));
    }
}

/// The particles `draws` need, each once.
pub fn particles(draws: &[Batch]) -> Vec<TagId> {
    let mut out = Vec::new();
    for b in draws {
        if !out.contains(&b.particle) {
            out.push(b.particle);
        }
    }
    out
}

/// The births of `dots` by the particle their system draws and what their
/// emitter gives them ([`preview::given`]), a particle's together, in the
/// order the effect first names each. A draw holds at most [`CAPACITY`], a
/// particle has at most [`LOOKS`] of them.
pub fn births_by_particle(effect: &Effect, dots: &[Dot], clock: f32) -> Vec<Batch> {
    let mut out: Vec<(TagId, Vec<Batch>)> = Vec::new();
    for (n, d) in dots.iter().enumerate() {
        let Some(s) = effect.events.get(d.event).and_then(|e| e.systems.iter().find(|s| s.index as usize == d.system)) else {
            continue;
        };
        if s.particle == TagId::NULL {
            continue;
        }
        let k = match out.iter().position(|(t, _)| *t == s.particle) {
            Some(k) => k,
            None => {
                out.push((s.particle, Vec::new()));
                out.len() - 1
            }
        };
        let mut spawn = birth(d, clock, n as u32 + 1);
        let look = s.emitters.get(d.emitter).map_or(Look::ONE, |e| {
            let g = preview::given(e, d, clock);
            // The packed tint has red in the low byte.
            spawn.tint = (g.tint >> 16) & 0xff | g.tint & 0xff00 | (g.tint & 0xff) << 16;
            Look { alpha: g.alpha, size: g.size }
        });
        let batches = &mut out[k].1;
        let near = batches
            .iter()
            .enumerate()
            .map(|(i, b)| (i, b.look.apart(look)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, apart)| *apart <= 1.0 || batches.len() >= LOOKS);
        match near {
            Some((i, _)) if batches[i].births.len() < CAPACITY as usize => batches[i].births.push(spawn),
            Some(_) => {}
            None => batches.push(Batch { particle: s.particle, look, births: vec![spawn] }),
        }
    }
    out.into_iter().flat_map(|(_, batches)| batches).collect()
}

/// A particle alone across one `life` of seconds: `n` births, birth
/// first, `spacing` world units apart along `-y` (the screen's right from
/// [`strip_camera`]), the last just before its death.
pub fn strip(n: usize, life: f32, spacing: f32) -> Vec<Spawn> {
    let n = n.max(2);
    let half = spacing * (n - 1) as f32 / 2.0;
    (0..n)
        .map(|i| {
            let age = i as f32 / (n - 1) as f32 * 0.999;
            let dot = Dot {
                position: [0.0, half - i as f32 * spacing, 0.0],
                age,
                random: [0.5; 4],
                life,
                lived: age * life,
                ..Default::default()
            };
            birth(&dot, age * life, i as u32 + 1)
        })
        .collect()
}

/// Where a [`strip`] particle of `i` of `n` sits along `y`.
pub fn strip_y(i: f32, n: usize, spacing: f32) -> f32 {
    spacing * (n.max(2) - 1) as f32 / 2.0 - i * spacing
}

// ---- cameras ---------------------------------------------------------

/// The vertical field of view: the schematic's 60 degrees across the
/// picture's height (`preview::project`).
pub const FOV: f32 = std::f32::consts::FRAC_PI_3;

/// The schematic's orbit camera (`preview::project`) as the renderer's
/// camera for a `size` picture: looking at the origin from `distance`
/// along `-forward`, +z up.
pub fn orbit_camera(yaw: f32, pitch: f32, distance: f32, size: [u32; 2]) -> RenderCamera {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let forward = [cp * cy, cp * sy, sp];
    RenderCamera {
        position: forward.map(|x| -x * distance),
        forward,
        up: [-sp * cy, -sp * sy, cp],
        fov: FOV,
        projection_xy: None,
        viewport: [0, 0, size[1].clamp(1, i16::MAX as u32) as i16, size[0].clamp(1, i16::MAX as u32) as i16],
        near: (distance * 1e-3).max(1e-3),
        far: distance * 50.0 + 100.0,
    }
}

/// Frame the positions the current picture emits at, with space for the sprites.
pub(crate) fn fit_camera(draws: &[Batch], [yaw, pitch]: [f32; 2], size: [u32; 2], rim: f32) -> RenderCamera {
    use crate::app::model_view::framing;
    let points: Vec<_> = draws.iter().flat_map(|b| b.births.iter().map(|birth| birth.position)).collect();
    let (lo, hi) = framing::bounds(&points).unwrap_or(([0.0; 3], [0.0; 3]));
    let bounds = (lo.map(|v| v - rim), hi.map(|v| v + rim));
    let camera = framing::fit(bounds, &[], [yaw + std::f32::consts::PI, -pitch], size, 0.0);
    scenario_edit::native_view::render_camera(&camera, size)
}

/// The camera a [`strip`] of `n` births `spacing` apart is seen with,
/// side on, filling 90% of a `size` picture's width.
pub fn strip_camera(n: usize, spacing: f32, size: [u32; 2]) -> RenderCamera {
    let half = (spacing * (n.max(2) - 1) as f32 / 2.0 + spacing).max(0.05);
    let aspect = size[0] as f32 / size[1].max(1) as f32;
    let tan = (FOV / 2.0).tan() * aspect;
    orbit_camera(0.0, 0.0, half / tan / 0.9, size)
}

// ---- the GPU stage ---------------------------------------------------

/// One system on the GPU: its particles, its binding and its sprite.
struct Drawn {
    key: (TagId, u64),
    blend: Blend,
    /// The particle's, without a look.
    definition: Definition,
    particles: GpuParticles,
    binding: DrawBinding,
    _sprite: wgpu::TextureView,
}

/// The offscreen picture and every system drawn into it, kept while the
/// clock runs: a frame is a mirror of each system's births and one draw
/// each.
pub struct Stage {
    size: [u32; 2],
    colour: wgpu::Texture,
    colour_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    frame: wgpu::Texture,
    frame_view: wgpu::TextureView,
    view: wgpu::Buffer,
    sampler: wgpu::Sampler,
    compute: ParticleCompute,
    draws: HashMap<Blend, ParticleDraw>,
    systems: Vec<Drawn>,
}

impl Stage {
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let size = [size[0].clamp(16, 4096), size[1].clamp(16, 4096)];
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let texture = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        use wgpu::TextureUsages as U;
        let colour = texture(
            "studio particle preview",
            FORMAT,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC,
        );
        let depth = texture("studio particle preview depth", DEPTH, U::RENDER_ATTACHMENT);
        let frame = texture("studio particle preview frame copy", FORMAT, U::TEXTURE_BINDING | U::COPY_DST);
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("studio particle view"),
            size: std::mem::size_of::<native_render::particle_system::View>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The frame graph's sprite sampler (`frame_graph::particles`).
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("studio particle sprites"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            size,
            colour_view: colour.create_view(&Default::default()),
            depth_view: depth.create_view(&Default::default()),
            frame_view: frame.create_view(&Default::default()),
            colour,
            frame,
            view,
            sampler,
            compute: ParticleCompute::new(device),
            draws: HashMap::new(),
            systems: Vec::new(),
        }
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The picture's texture, for a read back (`fx.render`).
    pub fn colour(&self) -> &wgpu::Texture {
        &self.colour
    }

    /// The picture, for the window to show.
    pub fn colour_view(&self) -> &wgpu::TextureView {
        &self.colour_view
    }

    /// `system` on the GPU, made once per tag and document revision `rev`.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, rev: u64, system: &System) -> Result<(), String> {
        let key = (system.particle, rev);
        if self.systems.iter().any(|d| d.key == key) {
            return Ok(());
        }
        self.systems.retain(|d| d.key.0 != system.particle);
        let particles = GpuParticles::new(device, &self.compute, &system.definition, &system.sprites, CAPACITY)
            .map_err(|r| format!("the GPU system was refused: {r:?}"))?;
        let draw = self
            .draws
            .entry(system.blend)
            .or_insert_with(|| ParticleDraw::new(device, FORMAT, Some(DEPTH), system.blend));
        let sprite = native_render::gpu::texture(device, queue, &system.image, "studio particle sprite");
        let binding = draw.bind_frame(device, &particles, &self.view, &sprite, &self.sampler, Some(&self.frame_view), None);
        self.systems.push(Drawn { key, blend: system.blend, definition: system.definition, particles, binding, _sprite: sprite });
        Ok(())
    }

    /// One picture: each of `draws` mirrored from its births and drawn in
    /// order with `camera`, over `background` (sRGB-encoded, as the
    /// picture). One whose system is not prepared is skipped.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &RenderCamera,
        background: [f64; 3],
        draws: &[Batch],
    ) {
        self.draw_on(device, queue, camera, background, draws, false);
    }

    pub(crate) fn draw_on(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, camera: &RenderCamera,
        background: [f64; 3], draws: &[Batch], grid: bool,
    ) {
        let view = native_render::particle_set::view(camera);
        queue.write_buffer(&self.view, 0, view.as_bytes());
        let commands = || {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("studio particle preview") })
        };
        let [r, g, b] = background;
        let extent = wgpu::Extent3d { width: self.size[0], height: self.size[1], depth_or_array_layers: 1 };
        let mut encoder = commands();
        drop(begin(&mut encoder, &self.colour_view, &self.depth_view, Some(wgpu::Color { r, g, b, a: 1.0 })));
        if grid {
            crate::app::pose_backdrop_gpu::paint_grid(device, &mut encoder, &self.colour_view, FORMAT, self.size, *camera, None, 1);
        }
        for batch in draws {
            let Some(d) = self.systems.iter_mut().find(|d| d.key.0 == batch.particle) else {
                continue;
            };
            let definition = Definition {
                tint: [batch.look.alpha, d.definition.tint[1], d.definition.tint[2], d.definition.tint[3]],
                size_scale: batch.look.size,
                ..d.definition
            };
            d.particles.set_definition(queue, &definition);
            d.particles.emit(&batch.births[..batch.births.len().min(CAPACITY as usize)]);
            d.particles.mirror(&self.compute, queue, &mut encoder);
            // A distortion draw reads the picture as it is before it
            // (`frame_graph::particles`).
            if d.blend.plan().frame() {
                encoder.copy_texture_to_texture(self.colour.as_image_copy(), self.frame.as_image_copy(), extent);
            }
            if let Some(draw) = self.draws.get(&d.blend) {
                draw.draw(&mut begin(&mut encoder, &self.colour_view, &self.depth_view, None), &d.particles, &d.binding);
            }
            // The next batch of the same particle writes the same buffers,
            // which hold for a whole submission.
            queue.submit([std::mem::replace(&mut encoder, commands()).finish()]);
        }
        queue.submit([encoder.finish()]);
    }
}

/// A pass on the picture and its depth, cleared to `clear` (and depth 1)
/// or kept.
fn begin<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    colour: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    clear: Option<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    let (colour_load, depth_load) = match clear {
        Some(c) => (wgpu::LoadOp::Clear(c), wgpu::LoadOp::Clear(1.0)),
        None => (wgpu::LoadOp::Load, wgpu::LoadOp::Load),
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("studio particles"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: colour,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: colour_load, store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations { load: depth_load, store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

// ---- in use ----------------------------------------------------------

/// A system of an effect that emits a particle: the particle's **In
/// use**.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub effect: TagId,
    /// The event and the system's index in it.
    pub event: usize,
    pub system: u32,
}

/// The systems of `effects` whose particle is `particle`, in the given
/// order, an effect's events and systems in theirs.
pub fn uses(particle: TagId, effects: &[(TagId, Effect)]) -> Vec<Use> {
    let mut out = Vec::new();
    for (id, e) in effects {
        for (i, ev) in e.events.iter().enumerate() {
            for s in ev.systems.iter().filter(|s: &&FxSystem| s.particle == particle) {
                out.push(Use { effect: *id, event: i, system: s.index });
            }
        }
    }
    out
}

#[path = "render_picture.rs"]
pub mod picture;

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
