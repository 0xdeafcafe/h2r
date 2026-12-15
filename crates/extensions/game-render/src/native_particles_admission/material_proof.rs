//! The Rust particle and contrail materials a cut setup's draws take
//! (docs/graphics/retire-d3d-r2.md, "R2's materials"): made from the
//! setup's inputs (`render_bridge::effect_materials`) and the tags, and
//! checked: a setup whose material cannot be made panics by name. Nothing
//! holds the material until a native stage draws from it. The particle
//! material needs the map's shader library, read once a map.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use guest_layout::memory::GuestMemory;
use native_render::effect_material::{self, Material, Resolved};
use native_render::object_streams::StreamFormats;
use native_render::particle_material::Particle;
use native_render::{contrail_material, particle_material};
use render_bridge::effect_materials::{self as proof, Kind};
use tags_material::ShaderLibrary;

struct Ro<'a>(&'a dyn GuestMemory);
impl scene_extract::GuestRead for Ro<'_> {
    fn read_u32(&self, address: u32) -> Option<u32> {
        self.0.u32(address).ok()
    }
}

fn resolved(mem: &dyn GuestMemory, material: Material) -> Result<(Material, Resolved), &'static str> {
    let r = effect_material::resolve(&material, &|a| mem.u32(a).ok(), &|a, n| mem.bytes(a, n).ok())?;
    Ok((material, r))
}

/// The vertex array formats the cut particle setup's declaration gives
/// its draws: the stream type it declares
/// ([`particle_material::stream_type`]) over the program's inputs, the
/// stream format read from the table the guest reads (`0x0043f408`).
fn particle_formats(mem: &dyn GuestMemory, inputs: &particle_material::Inputs, m: &Material) -> Result<[u32; 16], &'static str> {
    let formats = stream_formats(mem)?;
    let elements = formats.elements(particle_material::stream_type(inputs)).map_err(|_| "stream_format")?;
    let semantics =
        effect_material::program_semantics(&|a| mem.u32(a).ok(), &|a, n| mem.bytes(a, n).ok(), m.program.0, m.program.1)?;
    Ok(particle_material::vertex_formats(&semantics, &elements))
}

/// The material of the setup of `kind` running now, for
/// [`Host::material_cut`]: its material, textures, program and vertex
/// formats made and checked, or the cause it cannot be (which panics).
///
/// [`Host::material_cut`]: render_bridge::native_particles::Host::material_cut
pub(super) fn cut(mem: &dyn GuestMemory, kind: Kind) -> Result<(), &'static str> {
    let material = match kind {
        Kind::Particle => {
            let inputs = proof::particle_inputs().ok_or("no_setup")?;
            particle_material::check(&inputs).map_err(particle_material::Refused::name)?;
            let m = library_material(mem, &inputs)?;
            particle_formats(mem, &inputs, &m)?;
            m
        }
        Kind::Contrail => {
            let inputs = proof::contrail_inputs().ok_or("no_setup")?;
            let word = |a: u32| mem.u32(a).ok();
            let shader = effect_material::engine_vertex_shader(&word, contrail_material::VERTEX_SLOT)
                .ok_or("vertex_program_unread")?;
            contrail_material::material(&inputs, shader).map_err(contrail_material::Refused::name)?
        }
    };
    let (material, resolved) = resolved(mem, material)?;
    check(&material, &resolved)
}

/// Not drawn: a combiner word the draw drives (`combiner_driven`), which
/// the material does not hold, and a program whose length is not its
/// header's (`vertex_program_size`).
fn check(m: &Material, r: &Resolved) -> Result<(), &'static str> {
    if m.combiner_driven != 0 {
        return Err("combiner_driven");
    }
    let code = r.program.get(4..).ok_or("vertex_program_size")?;
    let count = r.program.get(2..4).map_or(0, |c| usize::from(u16::from_le_bytes([c[0], c[1]])));
    if count == 0 || code.len() != 16 * count {
        return Err("vertex_program_size");
    }
    Ok(())
}

/// The map's shader library and the particle shaders resolved from it.
#[derive(Default)]
struct Library {
    generation: Option<u64>,
    library: Option<Arc<Mutex<ShaderLibrary>>>,
    /// By (shader, layer, pass).
    particles: HashMap<(u32, u32, u32), Result<Arc<Particle>, particle_material::Refused>>,
    /// The stream format table ([`StreamFormats::read`]), read at the
    /// map's first particle setup: it is the image's (`0x0043f408`), which
    /// the guest never writes, so a later read gives the same table.
    formats: Option<Arc<StreamFormats>>,
}

static LIBRARY: LazyLock<Mutex<Library>> = LazyLock::new(Mutex::default);

/// The map's [`Library`], emptied when the map changes.
fn library() -> MutexGuard<'static, Library> {
    let generation = render_bridge::native_map_work::generation();
    let mut s = LIBRARY.lock().unwrap_or_else(|e| e.into_inner());
    if s.generation != Some(generation) {
        *s = Library { generation: Some(generation), ..Library::default() };
    }
    s
}

/// The stream format table, read once a map ([`Library::formats`]); a
/// read that fails is tried again at the next setup.
fn stream_formats(mem: &dyn GuestMemory) -> Result<Arc<StreamFormats>, &'static str> {
    let mut s = library();
    if let Some(formats) = &s.formats {
        return Ok(Arc::clone(formats));
    }
    let formats = Arc::new(StreamFormats::read(&Ro(mem)).ok_or("stream_formats_unread")?);
    s.formats = Some(Arc::clone(&formats));
    Ok(formats)
}

/// The particle material for `inputs`: the shader resolved once per
/// (shader, layer, pass) ([`particle_material::resolve`]), the draw's
/// view matrix, program index and animation at the render clock its own
/// ([`Particle::material`]). The map's shader library is read at the
/// map's first particle setup, on the game thread: the setup waits for it.
fn library_material(mem: &dyn GuestMemory, inputs: &particle_material::Inputs) -> Result<Material, &'static str> {
    let mut s = library();
    let library = match s.library.clone() {
        Some(library) => library,
        None => {
            let name = crate::health::loaded_map_name(mem).ok().filter(|n| !n.is_empty()).ok_or("map_name")?;
            let read = crate::native_map::open(&name)
                .map_err(|e| e.to_string())
                .and_then(|(mut map, _)| ShaderLibrary::read(&mut map).map_err(|e| e.to_string()));
            let library = match read {
                Ok(library) => Arc::new(Mutex::new(library)),
                Err(e) => unimplemented!("particle_material: {name}: the shader library did not read ({e})"),
            };
            s.library = Some(Arc::clone(&library));
            library
        }
    };
    let key = (inputs.shader, inputs.layer, inputs.pass);
    let particle = s
        .particles
        .entry(key)
        .or_insert_with(|| {
            let mut lib = library.lock().unwrap_or_else(|e| e.into_inner());
            particle_material::resolve(&mut lib, inputs).map(Arc::new)
        })
        .clone()
        .map_err(particle_material::Refused::name)?;
    drop(s);
    let time = native_render::layer_pass::render_time(&Ro(mem));
    particle.material(inputs, time).map_err(particle_material::Refused::name)
}
