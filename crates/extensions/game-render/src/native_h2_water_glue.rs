//! Halo 3's water on a Halo 2 BSP's ocean and pools (docs/engine/native-render/water.md,
//! "Halo 2"): the world's load reads the water shaders and parts through
//! [`crate::native_h2_water`], binds the neutral water module with them
//! ([`install`]), registers the bodies with the simulation's wave query, and
//! the sorted list's water stage draws them ([`draw`]) in place of retail's
//! ocean grid and pool parts.
//!
//! A surface the reader cannot make (a shader with no ripple bitmap, a ripple
//! that is not square, a part that is not whole triangles) is a gap, logged
//! once (`water h2: <cause>`), and that surface draws as retail does: the
//! ocean's grid through `native_ocean_glue`, a pool's parts through the
//! sorted list. Nothing panics.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek};

use gfx::external::ExternalAttachments;
use level_packs::texture_pack::Texture;
use map::{Map, TagId};
use native_render::gpu::GpuWorld;
use native_render::program::{ProgramSet, ViewInputs};
use native_render::stage_images::{LayeredImages, StageDecoder, StageImages};
use native_render::water::Light;
use native_render::water::gpu::{LIGHT_BINDING, LightResource, Water};
use native_render::world::World;
use wgpu::util::DeviceExt;

pub use crate::native_h2_water::pack::Covers;
use crate::native_h2_water::look::{Kind, Source, key, look_of, source_of};
use crate::native_h2_water::pack::{Assembly, cube_texture, ripple_texture};
use crate::native_h2_water::surface::{PartVertex, ocean_surface, pool_surface};
use crate::native_h2_water::Gap;

/// A cube's key apart from the same bitmap's ripple key.
const CUBE_BIT: u64 = 1 << 48;

/// What the world's load hands the water.
pub struct Load<'a, R: Read + Seek> {
    pub map: &'a mut Map<R>,
    pub files: &'a mut assets::ResourceFiles,
    pub bsp: TagId,
    pub checksum: u32,
    /// Each BSP material's shader.
    pub shaders: &'a [TagId],
    pub world: &'a World,
    pub decoder: &'a mut StageDecoder,
    pub images: &'a mut StageImages,
    pub layered: &'a mut LayeredImages,
}

fn gap(cause: &Gap) {
    render_bridge::gap::once(format_args!("water h2: {cause}; it draws as retail does"));
}

/// The Halo 2 level's light: a constant irradiance (the frame's own fog
/// pass draws Halo 2's atmosphere, and its dynamic lights are not read), so
/// `water_light` is one uniform, `water_dynamic` nothing and `water_fog`
/// none.
fn light_wgsl() -> String {
    format!(
        "@group(1) @binding({LIGHT_BINDING}) var<uniform> water_ambient: vec4<f32>;\n\
         fn water_light(lightmap: vec2<f32>, n: vec3<f32>) -> vec3<f32> {{ return water_ambient.xyz; }}\n\
         fn water_dynamic(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {{ return vec3<f32>(0.0); }}\n\
         fn water_fog(world: vec3<f32>, eye: vec3<f32>) -> WaterFog {{ return WaterFog(vec3<f32>(1.0), vec3<f32>(0.0)); }}\n"
    )
}

/// The light Halo 2's water reads: the one uniform.
pub fn light() -> Light {
    Light {
        wgsl: light_wgsl(),
        entries: vec![wgpu::BindGroupLayoutEntry {
            binding: LIGHT_BINDING,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        }],
        view_bytes: 0,
    }
}

/// The ripple bitmap of `source` as the slope array's slice.
fn ripple<R: Read + Seek>(load: &mut Load<R>, source: &Source) -> Result<Texture, Gap> {
    let (bitmap, image) = source.ripple;
    load.decoder
        .decode(&mut *load.map, &mut *load.files, &mut *load.images, bitmap, image, 0, false)
        .map_err(|e| format!("{} water: ripple bitmap: {e}", source.kind.name()))?;
    let (_, k) = load.decoder.stage_key((bitmap, image), 0);
    let decoded = load.images.get(&(bitmap, k)).cloned().ok_or_else(|| format!("{} water: ripple bitmap did not decode", source.kind.name()))?;
    ripple_texture(key(bitmap, image), decoded.width, decoded.height, decoded.rgba.clone(), decoded.mips.clone()).map_err(|e| format!("{} water: {e}", source.kind.name()))
}

/// The reflection bitmap of `source` as a cube, when it is one that reads;
/// a 2D bitmap or a cube that does not read is no static reflection (the
/// Reflections modes' mirrors stand in).
fn cube<R: Read + Seek>(load: &mut Load<R>, source: &Source) -> Option<Texture> {
    let (bitmap, image) = source.reflection?;
    let dim = native_render::stage_images::layered_dimension(&mut *load.map, &mut *load.files, bitmap, image, &mut *load.layered).ok()?;
    if !matches!(dim, native_render::light_gpu::TextureDim::Cube) {
        return None;
    }
    let l = load.layered.get(&(bitmap, image))?;
    cube_texture(key(bitmap, image) ^ CUBE_BIT, l.width, l.height, l.rgba.clone(), l.mips.clone()).ok()
}

/// The look index of `source` in `asm`: its textures read and added.
fn add_look<R: Read + Seek>(load: &mut Load<R>, asm: &mut Assembly, name: &str, source: &Source) -> Result<u16, Gap> {
    let slope = ripple(load, source)?;
    let cube = cube(load, source);
    let cube_key = cube.as_ref().map(|t| t.key);
    asm.add_texture(slope);
    if let Some(c) = cube {
        asm.add_texture(c);
    }
    Ok(asm.add_look(look_of(name, source, cube_key)))
}

fn is_pool<R: Read + Seek>(map: &mut Map<R>, lib: &mut tags_material::ShaderLibrary, shader: TagId) -> Result<bool, String> {
    let instance = lib.shader(shader).map_err(|e| e.to_string())?;
    let id = instance.compiled().map_err(|e| e.to_string())?.template;
    let name = map.tag(id).ok().and_then(|t| t.name.clone());
    let template = lib.template(id).map_err(|e| e.to_string())?.compiled().map_err(|e| e.to_string())?;
    Ok(native_render::water_gpu::sorted_pool(name.as_deref(), template))
}

/// The ocean: a plane at its definition's height with its shader's look.
fn ocean<R: Read + Seek>(load: &mut Load<R>, lib: &mut tags_material::ShaderLibrary, asm: &mut Assembly) -> Result<bool, Gap> {
    let shader = match native_render::load::ocean_shader(&mut *load.map, load.bsp) {
        Ok(native_render::load::OceanShader::Shader(shader)) => shader,
        Ok(_) => return Ok(false),
        Err(e) => return Err(format!("ocean water: definitions: {e}")),
    };
    let level = native_render::load::ocean_level(&mut *load.map, load.bsp)
        .map_err(|e| format!("ocean water: definition: {e}"))?
        .ok_or("ocean water: no definition")?;
    let bounds = load.world.bounds.ok_or("ocean water: the BSP has no bounds")?;
    let material = lib.material(shader, None).map_err(|e| format!("ocean water: material: {e}"))?;
    let source = {
        let (_, imp) = native_render::ocean_gpu::implementation(&material).map_err(|e| format!("ocean water: {e}"))?;
        source_of(Kind::Ocean, &imp.textures, &imp.vertex_constants, Some(level.colour))?
    };
    let surface_look = add_look(load, asm, &format!("halo 2 ocean {:#x}", shader.0), &source)?;
    let surface = ocean_surface(surface_look, level.height, (bounds.min, bounds.max))?;
    asm.add_surface(surface);
    Ok(true)
}

/// The pools: each material that is a `water_pool` with transparent parts
/// is one look and one surface of those parts' triangles. A material that
/// does not read leaves its parts out of the covers.
fn pools<R: Read + Seek>(load: &mut Load<R>, lib: &mut tags_material::ShaderLibrary, asm: &mut Assembly, covers: &mut Covers) {
    let mut by_material: BTreeMap<u16, Vec<usize>> = BTreeMap::new();
    for (n, t) in load.world.transparents.iter().enumerate() {
        by_material.entry(t.material).or_default().push(n);
    }
    for (material, parts) in by_material {
        let Some(&shader) = load.shaders.get(usize::from(material)) else { continue };
        match is_pool(&mut *load.map, lib, shader) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                gap(&format!("pool water: template of material {material}: {e}"));
                continue;
            }
        }
        match pool(load, lib, asm, shader, &parts) {
            Ok(done) => covers.parts.extend(done),
            Err(e) => gap(&e),
        }
    }
}

/// One pool material's surface from the world's transparent parts `parts`
/// (indices into `world.transparents`); the (owner, part) pairs it covers.
fn pool<R: Read + Seek>(
    load: &mut Load<R>,
    lib: &mut tags_material::ShaderLibrary,
    asm: &mut Assembly,
    shader: TagId,
    parts: &[usize],
) -> Result<Vec<(native_render::world::Owner, u8)>, Gap> {
    let material = lib.material(shader, None).map_err(|e| format!("pool water: material: {e}"))?;
    let layer = usize::from(native_render::layers_load::TRANSPARENT_LAYER);
    let source = {
        let imp = material
            .layers
            .iter()
            .find(|l| l.lod == 0 && l.layer == layer)
            .and_then(|l| l.passes.first())
            .and_then(|p| p.implementations.first())
            .ok_or("pool water: no layer 15 pass")?;
        source_of(Kind::Pool, &imp.textures, &imp.vertex_constants, None)?
    };
    // The parts' triangles over the vertices they name, copied once.
    let world = load.world;
    let mut local: HashMap<u32, u32> = HashMap::new();
    let mut vertices: Vec<PartVertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut covered = Vec::new();
    for &n in parts {
        let t = &world.transparents[n];
        let range = t.first_index as usize..(t.first_index + t.index_count) as usize;
        let Some(absolute) = world.indices.get(range) else {
            return Err(format!("pool water: part {} of {:?} indexes past the world's indices", t.part, t.owner));
        };
        for &k in absolute {
            let Some(v) = world.vertices.get(k as usize) else {
                return Err(format!("pool water: part {} of {:?} names vertex {k} past the world's", t.part, t.owner));
            };
            let at = *local.entry(k).or_insert_with(|| {
                vertices.push(PartVertex { position: v.position, uv: v.uv, normal: v.normal, tangent: v.tangent });
                (vertices.len() - 1) as u32
            });
            indices.push(at);
        }
        covered.push((t.owner, t.part));
    }
    let look = add_look(load, asm, &format!("halo 2 pool {:#x}", shader.0), &source)?;
    asm.add_surface(pool_surface(look, 0, &vertices, &indices)?);
    Ok(covered)
}

/// Reads the BSP's ocean and pools, binds them into `set`'s level water
/// and registers their bodies with the simulation. `None` when the BSP has
/// no Halo 2 water or none of it read (each gap logged once); else what the
/// retail draws leave out.
pub fn install<R: Read + Seek>(load: &mut Load<R>, set: &mut ProgramSet, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Covers> {
    let mut lib = match tags_material::ShaderLibrary::read(&mut *load.map) {
        Ok(lib) => lib,
        Err(e) => {
            gap(&format!("shader library: {e}"));
            return None;
        }
    };
    let mut asm = Assembly::new(load.checksum);
    let mut covers = Covers::default();
    match ocean(load, &mut lib, &mut asm) {
        Ok(drawn) => covers.ocean = drawn,
        Err(e) => gap(&e),
    }
    pools(load, &mut lib, &mut asm, &mut covers);
    if asm.is_empty() || covers.is_empty() {
        return None;
    }
    let ambient: Vec<u8> = [1.0f32, 1.0, 1.0, 0.0].iter().flat_map(|f| f.to_le_bytes()).collect();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("halo 2 water light"), contents: &ambient, usage: wgpu::BufferUsages::UNIFORM });
    let water = Water::new(device, queue, &asm.water, Some(&asm.textures), &light(), &mut |_| vec![LightResource::Buffer(buffer.clone())]);
    let Some(water) = water else {
        gap(&"the water module bound no surface".to_owned());
        return None;
    };
    logging::info!(target: "native_world", "halo 2 water: {} surfaces ({} ocean, {} pool parts), {} looks", asm.water.surfaces.len(), u8::from(covers.ocean), covers.parts.len(), asm.water.looks.len());
    set.install_level_water(Some(water));
    // The waves are simulation state: the flat bodies answer the sim's depth test.
    native_render::water::sim::register(&asm.water, &asm.textures);
    Some(covers)
}

/// The commands that draw the level's water for `view` on `t` at game
/// time `time` seconds, under the Reflections row's `mode`. `None` when the
/// level has none or the view sees none of it.
pub fn draw(gpu: &GpuWorld, t: &ExternalAttachments, view: &ViewInputs, time: f32, mode: native_render::water::Mode) -> Option<(usize, Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>)> {
    let water = gpu.level_water()?;
    let c = view.constants[7];
    let blocks = water.looks().map(|(l, curves)| native_render::water::look_block(l, time, 1.0, mode, [c[0], c[1], c[2]], curves)).collect();
    let frame: Vec<u8> = native_render::family::frame_bytes(view).iter().flat_map(|f| f.to_le_bytes()).collect();
    water.encode(t, frame, Vec::new(), blocks, [c[0], c[1]], &|_| true)
}

#[cfg(test)]
mod tests {
    /// Halo 2's water module (its constant light, no dynamic lights, no fog)
    /// parses and validates as the water's whole source.
    #[test]
    fn the_halo_2_water_source_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(&native_render::water::source(&super::light())).unwrap();
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap();
    }
}
