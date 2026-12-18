//! The particle walk's host (docs/engine/native-render/objects/native-particles.md, "The
//! frame graph's particle stage"): each batch the walk answered in Rust
//! (`render_bridge::native_particle_walk`) as one GPU particle system,
//! published for the frame graph's slot 9 stage
//! (`native_render::particle_set`).
//!
//! A system is built once a map by its definition and bitmap
//! (`mirror_host::Definitions`): the `Definition` and sprites from the
//! `prt3` tag and its bitmap in guest memory (`mirror_host::build`), the
//! blend from the tag's shader template, and the sprites' image decoded
//! from the map (`SpriteBitmap`), and the template's constants the draw
//! reads (`look`). A walk with a system that does not
//! build is refused by name, a gap the walk logs with the system's `prt3`
//! path (`Host::tag_name`), and draws nothing. The refusal is kept (`Refused`), so the next
//! walk of that system is refused at the walk's entry by one lookup
//! (`Host::refused`), before the walk is modelled.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use guest_layout::memory::GuestMemory;
use native_render::particle_compute::Blend;
use native_render::particle_definition::Sheet;
use native_render::particle_mirror::{self as nm, Key};
use native_render::particle_set::{self, Origin, Set, SpriteBitmap, System};
use native_render::particle_system::{Definition, Look, Sprite, orientation};
use render_bridge::particle_births::{Batch, ModelParticle};
use tags::effects::{Ctx, EffectTag};
use tags::effects::particle::Particle;

use crate::native_particles_admission::mirror_host::{self, Definitions};

/// A particle template the draw matches exactly
/// (docs/engine/native-render/objects/native-particles.md, "Templates"):
/// the blend it draws with, and what its implementation 0's bindings
/// (the `stem`'s compiled postprocess) take from the `prt3`'s own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: &'static str,
    pub blend: Blend,
    /// Vector 0 to `c[18]` whole (binding `0x01b0`, the sprite window's
    /// scale and offset).
    pub window: bool,
    /// Vector 1's `w` to the vertex default `v15.w` (`0x1c6f`, the axis
    /// classes' edge fade).
    pub edge: bool,
    /// Colour 0's alpha to the final combiner's `c0.a` (`0x0200`, lane
    /// mask 3: `0x467068`'s alpha).
    pub tint: bool,
    /// The pass bump-maps the frame (engine texture 23) by a matrix the
    /// `prt3`'s stage-state animations drive: [`Look::bump`] from
    /// `particle_material::bump_matrix`, not `look`'s constants.
    pub bump: bool,
}

/// The bindings of a template: `c[18]` and `v15.w` both, `c[18]` alone,
/// or none.
#[derive(Clone, Copy)]
enum Vectors {
    Both,
    Window,
    None,
}

const fn row(name: &'static str, blend: Blend, vectors: Vectors, tint: bool) -> Template {
    let (window, edge) = match vectors {
        Vectors::Both => (true, true),
        Vectors::Window => (true, false),
        Vectors::None => (false, false),
    };
    Template { name, blend, window, edge, tint, bump: false }
}

/// The templates the draw matches, one a [`Blend`], from the disc's
/// `stem` bindings (docs/engine/native-render/notes/2026-11-28-particle-routines.md).
pub const TEMPLATES: [Template; 8] = [
    row("shaders\\shader_templates\\transparent\\particle_alpha_blend", Blend::Alpha, Vectors::Both, false),
    row("shaders\\shader_templates\\transparent\\particle_additive", Blend::Additive, Vectors::Both, false),
    row("shaders\\shader_templates\\transparent\\particle_alpha_multiply_add", Blend::MultiplyAdd, Vectors::Both, false),
    row(
        "shaders\\shader_templates\\transparent\\particle_alpha_test_no_lighting_fixed_for_glass",
        Blend::Glass,
        Vectors::None,
        false,
    ),
    row("shaders\\shader_templates\\transparent\\particle_additive_tint", Blend::AdditiveTint, Vectors::Both, true),
    row("shaders\\shader_templates\\transparent\\particle_alpha_test_no_lighting", Blend::AlphaTest, Vectors::Window, false),
    row("shaders\\shader_templates\\transparent\\particle_alpha_blend_tint", Blend::AlphaTint, Vectors::Both, false),
    Template {
        bump: true,
        ..row("shaders\\shader_templates\\particle\\particle_alpha_blend_distortion", Blend::Distortion, Vectors::None, false)
    },
];

/// The `prt3`'s compiled shader (`+0x8c`, element 0 of 0x7c bytes) and,
/// in it, the blocks the template's bindings read (defs/prt3.txt).
mod postprocess {
    pub const BLOCK: u32 = 0x8c;
    pub const COLOURS: u32 = 0xc;
    pub const VECTORS: u32 = 0x14;
    pub const ANIMATIONS: u32 = 0x54;
    pub const BITMAPS: u32 = 0x4;
    pub const PARAMETER_BITMAPS: u32 = 0x5c;
}

/// `c[18]` as the draw takes it: the window as the sprite gives it
/// (every disc `prt3` of a matched template holds it).
const UV_IDENTITY: [f32; 4] = [1.0, 1.0, 0.0, 0.0];

/// The draw's [`Look`] for the `prt3` at `definition` of class
/// `orientation`, drawn with `template`: the values its bindings take
/// from the tag's compiled shader. A value the draw needs and cannot
/// read is refused by name: `no_postprocess`, `animated_constants` (an
/// animation block, which would drive them), `uv_transform` (vector 0 not
/// the identity, which the draw does not apply), `vector_missing`,
/// `colour_missing`, `edge_fade_unbound` (an axis class under a template
/// that binds no `v15`), or `tag_unread`.
pub fn look(m: &dyn GuestMemory, definition: u32, template: &Template, class: u32) -> Result<Look, &'static str> {
    let unread = |_| "tag_unread";
    let block = |at: u32| -> Result<(u32, u32), &'static str> {
        Ok((m.u32(at).map_err(unread)?, m.u32(at.wrapping_add(4)).map_err(unread)?))
    };
    let mut look = Look { orientation: class, ..Look::default() };
    let axis = class != orientation::VIEW;
    if axis && !template.edge {
        return Err("edge_fade_unbound");
    }
    let (count, pp) = block(definition.wrapping_add(postprocess::BLOCK))?;
    if count == 0 {
        // Nothing to bind: only a draw that reads none of it goes on.
        return if axis || template.tint { Err("no_postprocess") } else { Ok(look) };
    }
    // A bump-mapped pass's animations are its stage states, which
    // `bump_matrix` samples; any other template's would drive its constants.
    if !template.bump && block(pp.wrapping_add(postprocess::ANIMATIONS))?.0 != 0 {
        return Err("animated_constants");
    }
    if template.window {
        let (count, at) = block(pp.wrapping_add(postprocess::VECTORS))?;
        let vector = |i: u32| -> Result<[f32; 4], &'static str> {
            if i >= count {
                return Err("vector_missing");
            }
            let v = at.wrapping_add(16 * i);
            let mut out = [0.0; 4];
            for (k, o) in out.iter_mut().enumerate() {
                *o = f32::from_bits(m.u32(v.wrapping_add(4 * k as u32)).map_err(unread)?);
            }
            Ok(out)
        };
        if vector(0)? != UV_IDENTITY {
            return Err("uv_transform");
        }
        if axis {
            look.edge_fade = vector(1)?[3];
        }
    }
    if template.tint {
        let (count, at) = block(pp.wrapping_add(postprocess::COLOURS))?;
        if count == 0 {
            return Err("colour_missing");
        }
        look.tint_mix = (m.u32(at).map_err(unread)? >> 24) as f32 / 255.0;
    }
    Ok(look)
}

/// A built system: all of it but the frame's tint, size and births.
pub(crate) struct Part {
    definition: Definition,
    sprites: Vec<Sprite>,
    blend: Blend,
    bitmap: Arc<SpriteBitmap>,
    origin: Origin,
}

/// The running map, opened for its bitmaps and tag names.
pub(crate) struct Opened<R = Box<dyn crate::native_map::MapReader>> {
    pub(crate) generation: u64,
    pub(crate) map: map::Map<R>,
    pub(crate) files: assets::ResourceFiles,
    /// By bitmap tag and image: one `SpriteBitmap` a texture.
    pub(crate) bitmaps: HashMap<(u32, i16), Arc<SpriteBitmap>>,
    /// The map's shader library, read the first time a bump-mapped system
    /// needs its matrix.
    pub(crate) shaders: Option<tags_material::ShaderLibrary>,
}

/// The systems refused this map, by definition and bitmap, with the
/// name. A new map (`native_map_work::generation`) lets them go.
#[derive(Default)]
struct Refused {
    generation: Option<u64>,
    names: HashMap<(u32, u32), &'static str>,
}

impl Refused {
    fn keep(&mut self, generation: u64, key: (u32, u32), name: &'static str) {
        if self.generation != Some(generation) {
            self.generation = Some(generation);
            self.names.clear();
        }
        self.names.insert(key, name);
    }

    fn get(&self, generation: u64, key: (u32, u32)) -> Option<&'static str> {
        if self.generation != Some(generation) {
            return None;
        }
        self.names.get(&key).copied()
    }
}

#[derive(Default)]
pub struct Systems {
    parts: Mutex<Definitions<Part>>,
    refused: Mutex<Refused>,
    map: Mutex<Option<Opened>>,
}

/// The guest's memory as the effects decoders read a tag.
struct Guest<'a>(&'a dyn GuestMemory);

impl tags::effects::Memory for Guest<'_> {
    fn read(&mut self, address: u32, len: usize) -> tags::Result<Vec<u8>> {
        self.0.bytes(address, len).map_err(|_| tags::Error::Bounds { address, size: len as u64 })
    }
}

/// The template named `name`. Another template is refused by its name's
/// last part (`template_<part>`), one with no name as `template_unnamed`.
pub fn template(name: Option<&str>) -> Result<&'static Template, &'static str> {
    let name = name.ok_or("template_unnamed")?;
    TEMPLATES.iter().find(|t| name.eq_ignore_ascii_case(t.name)).ok_or_else(|| refused_template(name))
}

/// The blend of a particle drawn with the template named `name`, or
/// [`template`]'s refusal.
pub fn blend(name: Option<&str>) -> Result<Blend, &'static str> {
    template(name).map(|t| t.blend)
}

/// `template_<the name's last path part>`, lowercase, made once a name
/// for the process: a refusal is a `&'static str` and the disc has a few
/// dozen templates.
fn refused_template(name: &str) -> &'static str {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let part = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let wanted = format!("template_{}", part.to_ascii_lowercase());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&n) = names.iter().find(|n| **n == wanted) {
        return n;
    }
    let n: &'static str = Box::leak(wanted.into_boxed_str());
    names.push(n);
    n
}

/// The image of the bitmap at `bitmap` that the `prt3` at `definition`
/// draws with. Retail binds one: `0x002243c0` takes the system's bitmap from
/// the compiled shader's first parameter bitmap (postprocess `+0x5c`, the
/// `i16` index `0x00224459` reads into the bitmaps block at `+4`, 12-byte
/// entries), and the shader begin binds that entry's image (`+4`, as
/// `0x00016f60` sets the slot frame, `0x0001b0a0` wrapping it by the
/// bitmap's image count at `+0x44`). Nothing in the draw or its callback
/// reads a sprite's own image (`+0`), so sprites of one sheet on several
/// images all sample this one, with the windows they hold.
pub fn sprite_page(m: &dyn GuestMemory, definition: u32, bitmap: u32) -> Result<i16, &'static str> {
    let unread = |_| "tag_unread";
    let block = |at: u32| -> Result<(u32, u32), &'static str> {
        Ok((m.u32(at).map_err(unread)?, m.u32(at.wrapping_add(4)).map_err(unread)?))
    };
    let (count, pp) = block(definition.wrapping_add(postprocess::BLOCK))?;
    if count == 0 {
        return Ok(0);
    }
    let (slots, at) = block(pp.wrapping_add(postprocess::PARAMETER_BITMAPS))?;
    let index = if slots == 0 { -1 } else { m.u16(at).map_err(unread)? as i16 };
    let (entries, table) = block(pp.wrapping_add(postprocess::BITMAPS))?;
    if index < 0 || index as u32 >= entries {
        return Ok(0);
    }
    let image = m.u32(table.wrapping_add(12 * index as u32 + 4)).map_err(unread)? as i32;
    let images = m.u32(bitmap.wrapping_add(0x44)).map_err(|_| "bitmap_unread")?;
    native_render::layer_pass::frame_image(image as f32, images).map(|i| i as i16).ok_or("bitmap_image")
}

/// The running map's name (the cache header's, `CACHE_MAP_NAME`).
pub(crate) fn map_name(m: &dyn GuestMemory) -> Result<String, &'static str> {
    let bytes = m.bytes(guest_layout::global::CACHE_MAP_NAME.base, 32).map_err(|_| "map_name")?;
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let name = String::from_utf8_lossy(&bytes[..end]).into_owned();
    if name.is_empty() { Err("map_name") } else { Ok(name) }
}

/// A sprites bitmap whose sprites sit on more than one image, as one image
/// and its sprites moved onto it (`native_render::sprite_stack`): the draw
/// binds a single image and the callback never reads a sprite's own, so
/// each sprite on another image drew a patch of the bound one. `None` when
/// the sprites share one image (or there is no sheet): the bound image is
/// theirs.
fn stacked<R: std::io::Read + std::io::Seek>(
    o: &mut Opened<R>,
    id: map::TagId,
    sheet: Option<Sheet>,
    pages: &[Vec<u16>],
) -> Result<Option<(Arc<SpriteBitmap>, Vec<Sprite>)>, &'static str> {
    let Some(mut sheet) = sheet else { return Ok(None) };
    let mut used: Vec<u16> = pages.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    if used.len() < 2 {
        return Ok(None);
    }
    let mut images = Vec::with_capacity(used.len());
    for &page in &used {
        let image = crate::native_world_glue::decode_image(&mut o.map, &mut o.files, id, usize::from(page))
            .ok_or("bitmap_decode")?;
        images.push((page, image));
    }
    let sizes: Vec<(u16, [u32; 2])> = images.iter().map(|(p, i)| (*p, [i.width, i.height])).collect();
    let stack = native_render::sprite_stack::stack(&sizes).ok_or("bitmap_stack")?;
    let refs: Vec<(u16, &native_render::gpu::Image)> = images.iter().map(|(p, i)| (*p, i)).collect();
    let image = stack.compose(&refs).ok_or("bitmap_stack")?;
    sheet.restack(pages, &stack);
    Ok(Some((Arc::new(SpriteBitmap { tag: id.0, image }), sheet.sprites())))
}

/// `key`'s system from guest memory and the opened map: the one
/// acceptance of a particle system, the walk's host's and the render
/// census's (`render_census`).
pub(crate) fn admit<R: std::io::Read + std::io::Seek>(
    m: &dyn GuestMemory,
    o: &mut Opened<R>,
    key: &Key,
) -> Result<Part, &'static str> {
    if key.bitmap == 0 {
        return Err("no_bitmap");
    }
    let built = mirror_host::build(m, key)?;
    let tag = Particle::decode_at(&mut Ctx::new(&mut Guest(m)), key.definition).map_err(|_| "tag_unread")?;
    let page = sprite_page(m, key.definition, key.bitmap)?;
    let name = o.map.tag(tag.shader_template.id).ok().and_then(|t| t.name.clone());
    let template = template(name.as_deref())?;
    let prt3 = o
        .map
        .tags()
        .iter()
        .find(|t| t.group == map::FourCC(*b"prt3") && t.location.is_some_and(|l| l.address == key.definition))
        .map(|t| (t.id, t.name.clone()));
    let origin = Origin { tag: prt3.as_ref().map_or(0, |(id, _)| id.0), path: prt3.as_ref().and_then(|(_, n)| n.clone()), template: template.name };
    let mut definition = built.definition;
    definition.look = look(m, key.definition, template, definition.look.orientation)?;
    if template.bump {
        let tag = prt3.as_ref().map(|(id, _)| *id).ok_or("tag_unread")?;
        if o.shaders.is_none() {
            o.shaders = Some(tags_material::ShaderLibrary::read(&mut o.map).map_err(|_| "shader_library")?);
        }
        let library = o.shaders.as_mut().ok_or("shader_library")?;
        definition.look.bump = native_render::particle_material::bump_matrix(library, tag)?;
    }
    let id = o
        .map
        .tags()
        .iter()
        .find(|t| t.group == map::FourCC(*b"bitm") && t.location.is_some_and(|l| l.address == key.bitmap))
        .map(|t| t.id)
        .ok_or("bitmap_tag")?;
    let pages = mirror_host::sprite_pages(m, key.bitmap)?;
    let mut sprites = built.sprites;
    let bitmap = match stacked(o, id, built.sheet, &pages)? {
        Some((bitmap, stacked)) => {
            sprites = stacked;
            bitmap
        }
        None => match o.bitmaps.get(&(id.0, page)) {
            Some(b) => Arc::clone(b),
            None => {
                let image = crate::native_world_glue::decode_image(&mut o.map, &mut o.files, id, page.max(0) as usize)
                    .ok_or("bitmap_decode")?;
                let b = Arc::new(SpriteBitmap { tag: id.0, image });
                o.bitmaps.insert((id.0, page), Arc::clone(&b));
                b
            }
        },
    };
    Ok(Part { definition, sprites, blend: template.blend, bitmap, origin })
}

impl Systems {
    /// `key`'s system from guest memory and the running map.
    fn build(&self, m: &dyn GuestMemory, generation: u64, key: &Key) -> Result<Part, &'static str> {
        let mut opened = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if opened.as_ref().is_none_or(|o| o.generation != generation) {
            let (map, files) = crate::native_map::open(&map_name(m)?).map_err(|_| "map_unopened")?;
            *opened = Some(Opened { generation, map, files, bitmaps: HashMap::new(), shaders: None });
        }
        admit(m, opened.as_mut().ok_or("map_unopened")?, key)
    }
}

/// Why the births of `key` draw as nothing whatever the definition does:
/// the walk's size or alpha for them (`key.size`, `key.tint[0]`) is not a
/// finite number, which no tag function the walk evaluates makes from the
/// inputs it caches. A zero or negative one is the emitter's own value and
/// not named: Halo 2's callback draws those births as nothing too. The
/// sparks of `cov_flak_death_explosion` (`shrapnel_sparks`,
/// `electric_discharge`) take alpha from a periodic function of the
/// particle's life (wave 9, mapped to -5..3 and clamped to 0..1), so most
/// of their frames are 0 by design. Their colour is not checked: a black
/// additive birth is the tag's.
fn vanishing(key: &Key) -> Option<String> {
    let size = f32::from_bits(key.size);
    let alpha = f32::from_bits(key.tint[0]);
    if !size.is_finite() {
        return Some(format!("the walk's size is {size}"));
    }
    if !alpha.is_finite() {
        return Some(format!("the walk's alpha is {alpha}"));
    }
    None
}

impl render_bridge::native_particle_walk::Host for Systems {
    fn accept(&self, m: &dyn GuestMemory, batches: &[Batch]) -> Result<(), &'static str> {
        let generation = render_bridge::native_map_work::generation();
        let mut parts = self.parts.lock().unwrap_or_else(|e| e.into_inner());
        for b in batches {
            let part = match parts.get(generation, &b.key, || self.build(m, generation, &b.key)) {
                Ok(part) => part,
                Err(name) => {
                    let mut refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
                    refused.keep(generation, (b.key.definition, b.key.bitmap), name);
                    return Err(name);
                }
            };
            // A held value past the baked curve: this frame's, not kept.
            if b.spawns.iter().any(|s| nm::beyond_the_curve(&part.definition, s)) {
                return Err("held_beyond_the_curve");
            }
            // The walk's own size and alpha for these births (the emitter's
            // `+0x48` and `+0x68` properties, `engine::particle_walk`): one
            // that is not a number draws as nothing, and says so.
            if let Some(why) = vanishing(&b.key) {
                let name = self.tag_name(m, b.key.definition).unwrap_or_default();
                // The block's inputs 4 to 10 as the first birth holds them
                // (system age, its two phases, the location's emission, the
                // game clock, the effect's scales A and B). Only those the
                // emitter's `+0xb4` mask names are this system's; the rest
                // are whatever the block last held.
                if render_bridge::gap::once(format_args!("particle system {name}: {why} for {} births", b.spawns.len())) {
                    let held = b.spawns.first().map(|s| s.guest[..7].to_vec()).unwrap_or_default();
                    let life = b.spawns.first().map(|s| (s.age, s.lifetime));
                    logging::warn!(target: "gap", "particle system {name}: emitter inputs 4..10 {held:?}, first birth (age, lifetime) {life:?}");
                }
            }
        }
        Ok(())
    }

    fn refused(&self, definition: u32, bitmap: u32) -> Option<&'static str> {
        let generation = render_bridge::native_map_work::generation();
        self.refused.lock().unwrap_or_else(|e| e.into_inner()).get(generation, (definition, bitmap))
    }

    /// The running map's `prt3` whose data is at `definition`, by its
    /// path: the map is opened here when no system has been built yet
    /// (a refusal at the walk's entry comes before any build).
    fn tag_name(&self, m: &dyn GuestMemory, definition: u32) -> Option<String> {
        let generation = render_bridge::native_map_work::generation();
        let mut opened = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if opened.as_ref().is_none_or(|o| o.generation != generation) {
            let (map, files) = crate::native_map::open(&map_name(m).ok()?).ok()?;
            *opened = Some(Opened { generation, map, files, bitmaps: HashMap::new(), shaders: None });
        }
        opened
            .as_ref()?
            .map
            .tags()
            .iter()
            .find(|t| t.group == map::FourCC(*b"prt3") && t.location.is_some_and(|l| l.address == definition))
            .and_then(|t| t.name.clone())
    }

    /// The frame's `PRTM` particles, placed by the walk (the transform and
    /// tint the callback `0x00224fd0` pushes, `engine::particle_model`),
    /// as the model stage's instances: one a particle, in the guest's order,
    /// each of the model's part its lane took.
    fn publish_models(&self, particles: Vec<ModelParticle>) {
        let instances = particles
            .into_iter()
            .map(|p| render_bridge::native_particle_models::Instance {
                model: p.model,
                shader: p.shader,
                first_index: p.part[0],
                index_count: p.part[1],
                rows: p.placement.rows,
                tint: p.placement.tint,
            })
            .collect::<Vec<_>>();
        render_bridge::native_layers::count(15, "particle_model_instances", instances.len() as u64);
        if !instances.is_empty() {
            // The placement is done and the instances are the stage's to take;
            // no stage loads a `PRTM`'s mesh yet, so they draw as nothing.
            render_bridge::gap::once(
                "particle model: placed PRTM instances (render_bridge::native_particle_models) have no mesh stage to draw them",
            );
        }
        render_bridge::native_particle_models::publish(instances);
    }
}

mod pogo;

static SYSTEMS: OnceLock<Arc<Systems>> = OnceLock::new();

/// Resolves the sprite batches from one seal into that frame's particle set.
pub(crate) fn seal(batches: Vec<Batch>, scene: &frame_scene::FrameScene) -> Option<Arc<Set>> {
    let mut systems = retail(batches, scene.id.map_epoch);
    if let Some(hit) = game_core::mode_hooks::pogo_impact() {
        pogo::append(&mut systems, hit);
    }
    let spray = crate::native_water_authored::interaction::generated::seal(scene);
    if !spray.is_empty() {
        systems.push(pogo::soft_layer(r"fx\incursion\spray".into(), Blend::Alpha, true, spray));
    }
    particle_set::publish(Some(Set { systems }))
}

fn retail(batches: Vec<Batch>, generation: u64) -> Vec<System> {
    let Some(host) = SYSTEMS.get().filter(|_| !batches.is_empty()) else {
        return Vec::new();
    };
    let parts = host.parts.lock().unwrap_or_else(|e| e.into_inner());
    let mut unbuilt = 0;
    let mut systems = Vec::with_capacity(batches.len());
    for batch in batches {
        let Some(part) = parts.cached(generation, &batch.key) else {
            unbuilt += 1;
            continue;
        };
        systems.push(System {
            origin: part.origin.clone(),
            bitmap: Arc::clone(&part.bitmap),
            definition: nm::owned(&part.definition, &batch.key),
            sprites: part.sprites.clone(),
            blend: part.blend,
            births: batch.spawns,
            first_person: batch.first_person,
            born: batch.origin,
        });
    }
    drop(parts);
    render_bridge::native_layers::count(15, "particle_walk_unbuilt", unbuilt);
    systems
}

/// Installs the walk's host (with the native particle path's,
/// `native_particles_glue::install`).
pub fn install() {
    let systems = Arc::clone(SYSTEMS.get_or_init(|| Arc::new(Systems::default())));
    render_bridge::native_particle_walk::set_host(systems);
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    fn key(size: f32, alpha: f32) -> Key {
        Key {
            definition: 1,
            bitmap: 2,
            tint: [alpha.to_bits(), 1.0f32.to_bits(), 1.0f32.to_bits(), 1.0f32.to_bits()],
            size: size.to_bits(),
        }
    }

    #[test]
    fn births_the_walk_gives_a_size_or_alpha_that_is_not_a_number_are_named_vanishing() {
        assert_eq!(vanishing(&key(1.0, 1.0)), None);
        assert!(vanishing(&key(f32::NAN, 1.0)).unwrap().contains("size"));
        assert!(vanishing(&key(f32::INFINITY, 1.0)).unwrap().contains("size"));
        assert!(vanishing(&key(2.0, f32::NAN)).unwrap().contains("alpha"));
        assert!(vanishing(&key(2.0, f32::NEG_INFINITY)).unwrap().contains("alpha"));
    }

    /// `shrapnel_sparks` in `cov_flak_death_explosion`: alpha (`+0x68`) is
    /// periodic (type 3) wave 9 of life, `-5 + 8 * wave`, clamped to 0..1.
    /// At life 0.046 the wave is about 0.62 and Halo 2's alpha is 0: the
    /// emitter's own, not a gap. A zero or negative size is the same.
    #[test]
    fn a_zero_or_negative_size_or_alpha_is_the_emitters_own_and_not_named() {
        assert_eq!(vanishing(&key(2.0, 0.0)), None);
        assert_eq!(vanishing(&key(2.0, -0.5)), None);
        assert_eq!(vanishing(&key(0.0, 1.0)), None);
        assert_eq!(vanishing(&key(-1.0, 1.0)), None);
    }

    #[test]
    fn each_matched_template_has_its_blend_and_others_are_refused_by_name() {
        let t = |part: &str| format!("shaders\\shader_templates\\transparent\\{part}");
        assert_eq!(blend(Some(&t("particle_alpha_blend"))), Ok(Blend::Alpha));
        assert_eq!(blend(Some(&t("particle_additive").to_uppercase())), Ok(Blend::Additive));
        assert_eq!(blend(Some(&t("particle_alpha_multiply_add"))), Ok(Blend::MultiplyAdd));
        assert_eq!(blend(Some(&t("particle_alpha_test_no_lighting_fixed_for_glass"))), Ok(Blend::Glass));
        assert_eq!(blend(Some(&t("particle_additive_tint"))), Ok(Blend::AdditiveTint));
        assert_eq!(blend(Some(&t("particle_alpha_test_no_lighting"))), Ok(Blend::AlphaTest));
        assert_eq!(blend(Some(&t("particle_alpha_blend_tint"))), Ok(Blend::AlphaTint));
        assert_eq!(
            blend(Some(&t("particle_plasma"))),
            Err("template_particle_plasma"),
            "particle_plasma has its own vertex shader and a second bitmap"
        );
        assert_eq!(
            blend(Some("shaders\\shader_templates\\particle\\Particle_Alpha_Blend_Distortion")),
            Ok(Blend::Distortion),
            "the pass reads the frame (engine texture 23) bump-mapped"
        );
        assert_eq!(
            blend(Some(&t("particle_alpha_blend_distortion"))),
            Err("template_particle_alpha_blend_distortion"),
            "the particle folder's template, not a transparent one of that name"
        );
        // The Halo 1 converter's maximum and premultiplied stems
        // (`h1_convert::shad::program::glass::ParticleBlend::stem`) have no
        // draw here: each such `prt3` is refused by name, never drawn as
        // another blend.
        for stem in ["particle_maximum", "particle_premultiplied", "particle_maximum_sprite_mask", "particle_premultiplied_screen_mask"] {
            let name = format!("h1\\transparent\\{stem}");
            assert_eq!(blend(Some(&name)).unwrap_err(), format!("template_{stem}"), "{stem}");
        }
        assert_eq!(TEMPLATES.iter().filter(|t| t.bump).count(), 1, "only the distortion pass bump-maps");
        let a = blend(Some(&t("particle_plasma"))).unwrap_err();
        assert!(std::ptr::eq(a, blend(Some(&t("particle_plasma"))).unwrap_err()), "one name a template");
        assert_eq!(blend(None), Err("template_unnamed"));
        assert_eq!(TEMPLATES.map(|t| t.blend), Blend::ALL, "every blend has its template");
    }

    #[test]
    fn a_refusal_is_kept_for_its_system_until_the_map_changes() {
        let mut r = Refused::default();
        assert_eq!(r.get(1, (2, 3)), None);
        r.keep(1, (2, 3), "input_the_gpu_lacks_16");
        assert_eq!(r.get(1, (2, 3)), Some("input_the_gpu_lacks_16"));
        assert_eq!(r.get(1, (2, 4)), None, "another bitmap is another system");
        assert_eq!(r.get(2, (2, 3)), None, "a new map's addresses are its own");
        r.keep(2, (5, 6), "template_particle_plasma");
        assert_eq!(r.get(2, (2, 3)), None, "the last map's let go");
    }

    const PRT3: u32 = 0x1400;
    const PP: u32 = 0x1500;
    const COLOURS: u32 = 0x1600;
    const VECTORS: u32 = 0x1610;

    /// A `prt3` at [`PRT3`] whose compiled shader holds `colour` 0 and
    /// vectors 0 and 1, as slipspace_core's does on the disc.
    fn compiled(colour: u32, vectors: [[f32; 4]; 2]) -> FlatMemory {
        let mut m = FlatMemory::new(0x1000, 0x1000);
        m.set_u32(PRT3 + 0x8c, 1).unwrap();
        m.set_u32(PRT3 + 0x90, PP).unwrap();
        m.set_u32(PP + 0xc, 1).unwrap();
        m.set_u32(PP + 0x10, COLOURS).unwrap();
        m.set_u32(COLOURS, colour).unwrap();
        m.set_u32(PP + 0x14, 2).unwrap();
        m.set_u32(PP + 0x18, VECTORS).unwrap();
        for (i, v) in vectors.iter().enumerate() {
            for (k, c) in v.iter().enumerate() {
                m.set_f32(VECTORS + 16 * i as u32 + 4 * k as u32, *c).unwrap();
            }
        }
        m
    }

    fn named(part: &str) -> &'static Template {
        template(Some(&format!("shaders\\shader_templates\\transparent\\{part}"))).unwrap()
    }

    #[test]
    fn the_tint_mix_is_colour_0s_alpha_and_the_edge_fade_vector_1s_w() {
        let m = compiled(0x8000_0000, [[1.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
        let tint = named("particle_additive_tint");
        let plane = look(&m, PRT3, tint, orientation::PLANE).unwrap();
        assert_eq!(plane, Look { orientation: 2, edge_fade: 1.0, tint_mix: 128.0 / 255.0, ..Look::default() });
        let plain = look(&m, PRT3, named("particle_additive"), orientation::AXIS).unwrap();
        assert_eq!((plain.orientation, plain.edge_fade, plain.tint_mix), (1, 1.0, 0.0), "no c0 binding");
        let view = look(&m, PRT3, named("particle_alpha_blend"), orientation::VIEW).unwrap();
        assert_eq!(view.edge_fade, 0.0, "class 0's program reads v15.w to no effect");
    }

    #[test]
    fn a_constant_the_draw_cannot_take_is_refused_by_name() {
        let tint = named("particle_additive_tint");
        let moved = compiled(0, [[2.0, 1.0, 0.0, 0.0], [0.0; 4]]);
        assert_eq!(look(&moved, PRT3, tint, 0), Err("uv_transform"));
        let mut animated = compiled(0, [[1.0, 1.0, 0.0, 0.0], [0.0; 4]]);
        animated.set_u32(PP + 0x54, 8).unwrap();
        assert_eq!(look(&animated, PRT3, tint, 0), Err("animated_constants"));
        let distortion = template(Some("shaders\\shader_templates\\particle\\particle_alpha_blend_distortion")).unwrap();
        assert_eq!(
            look(&animated, PRT3, distortion, 0),
            Ok(Look::default()),
            "its animations are stage states, sampled into Look::bump by the system's build"
        );
        assert_eq!(look(&animated, PRT3, distortion, 1), Err("edge_fade_unbound"), "program 7 only");
        let mut one = compiled(0, [[1.0, 1.0, 0.0, 0.0], [0.0; 4]]);
        one.set_u32(PP + 0x14, 1).unwrap();
        assert_eq!(look(&one, PRT3, tint, 2), Err("vector_missing"));
        assert!(look(&one, PRT3, tint, 0).is_ok(), "class 0 reads no vector 1");
        let glass = named("particle_alpha_test_no_lighting_fixed_for_glass");
        assert_eq!(look(&one, PRT3, glass, 1), Err("edge_fade_unbound"));
        // particle_alphatest binds c[18] and no v15: its window is read,
        // an axis class has no fade to take.
        let tested = named("particle_alpha_test_no_lighting");
        assert_eq!(look(&moved, PRT3, tested, 0), Err("uv_transform"));
        assert_eq!(look(&one, PRT3, tested, 0), Ok(Look::default()));
        assert_eq!(look(&one, PRT3, tested, 1), Err("edge_fade_unbound"));
        let mut bare = compiled(0, [[1.0, 1.0, 0.0, 0.0], [0.0; 4]]);
        bare.set_u32(PRT3 + 0x8c, 0).unwrap();
        assert_eq!(look(&bare, PRT3, named("particle_additive"), 0), Ok(Look::default()), "nothing to read");
        assert_eq!(look(&bare, PRT3, tint, 0), Err("no_postprocess"));
        assert_eq!(look(&bare, PRT3, named("particle_additive"), 2), Err("no_postprocess"));
    }

    const BITMAP: u32 = 0x1000;
    const SLOTS: u32 = 0x1100;
    const ENTRIES: u32 = 0x1200;

    /// A `prt3` whose compiled shader's parameter bitmap 0 is entry `index`
    /// of two (images 1 and 3), over a bitmap of `images` images.
    fn shaded(index: i16, images: u32) -> FlatMemory {
        let mut m = FlatMemory::new(0x1000, 0x1000);
        m.set_u32(PRT3 + 0x8c, 1).unwrap();
        m.set_u32(PRT3 + 0x90, PP).unwrap();
        m.set_u32(PP + 0x4, 2).unwrap();
        m.set_u32(PP + 0x8, ENTRIES).unwrap();
        m.set_u32(ENTRIES + 4, 1).unwrap();
        m.set_u32(ENTRIES + 12 + 4, 3).unwrap();
        m.set_u32(PP + 0x5c, 1).unwrap();
        m.set_u32(PP + 0x60, SLOTS).unwrap();
        m.set_u16(SLOTS, index as u16).unwrap();
        m.set_u32(BITMAP + 0x44, images).unwrap();
        m
    }

    #[test]
    fn a_system_binds_the_one_image_its_shader_names_whatever_its_sprites_say() {
        // Retail reads the shader's slot (0x00016f60), wrapped by the
        // bitmap's image count (0x0001b0a0); a sprite's own image is never read.
        assert_eq!(sprite_page(&shaded(0, 4), PRT3, BITMAP), Ok(1));
        assert_eq!(sprite_page(&shaded(1, 4), PRT3, BITMAP), Ok(3));
        assert_eq!(sprite_page(&shaded(1, 2), PRT3, BITMAP), Ok(1), "3 wraps over 2 images");
        assert_eq!(sprite_page(&shaded(1, 0), PRT3, BITMAP), Err("bitmap_image"), "no images");
        assert_eq!(sprite_page(&shaded(-1, 4), PRT3, BITMAP), Ok(0), "no parameter bitmap");
        let mut bare = shaded(0, 4);
        bare.set_u32(PRT3 + 0x8c, 0).unwrap();
        assert_eq!(sprite_page(&bare, PRT3, BITMAP), Ok(0), "no compiled shader");
    }
    #[test]
    fn placed_model_particles_reach_the_model_stage_in_order_with_their_part_and_shader() {
        use render_bridge::native_particle_walk::Host;
        let emitted = engine::particle_walk::Emitted {
            particle: 0,
            position: [0; 3],
            axis: [0; 3],
            size: 0,
            tint: [0; 4],
            inputs: [0; 16],
            cached: 0,
            words: 0,
            packed: 0,
            lane: 0,
        };
        let particle = |model: u32, part: [u16; 2], x: f32| ModelParticle {
            model,
            shader: 9,
            slot: 0,
            part,
            emitted,
            placement: engine::particle_model::Placement {
                rows: [[x, 0.0, 0.0, 1.0], [0.0, x, 0.0, 2.0], [0.0, 0.0, x, 3.0]],
                tint: [0.1, 0.2, 0.3, 0.4],
            },
        };
        render_bridge::native_particle_models::take();
        Systems::default().publish_models(vec![particle(0x100, [6, 12], 2.0), particle(0x200, [0, 3], 4.0)]);
        let got = render_bridge::native_particle_models::take();
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].model, got[0].shader, got[0].first_index, got[0].index_count), (0x100, 9, 6, 12));
        assert_eq!((got[1].model, got[1].first_index, got[1].index_count), (0x200, 0, 3));
        assert_eq!(got[1].rows[2], [0.0, 0.0, 4.0, 3.0]);
        assert_eq!(got[1].tint, [0.1, 0.2, 0.3, 0.4]);
    }
}
