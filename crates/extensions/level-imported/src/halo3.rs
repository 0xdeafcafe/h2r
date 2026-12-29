//! A BSP of a Halo 3 level: its looks with the light and the pictures its
//! import wrote, bound to the world's programs by `h3_render`.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use h3_render::camera_atmosphere::{self, LevelCamera};
use h3_render::objects::{self, Level, SharedMaps};
use h3_render::world::{H3Look, LevelFog, Reflections};
use h3_render::{probe::Probes, water, world as family};
use h3_tags::shader::Atmosphere;
use level_packs::lightmap_bundle::Bundle;
use level_packs::texture_pack::Pack;
use map::Map;
use native_render::program::ProgramSet;
use native_render::sun_casters::Cutout;
use native_render::world::{Owner, World};

use crate::packs::Structure;

/// The fog a Halo 3 level draws under: Halo 2's where its content authored one
/// (the scenario's atmosphere block), else Halo 3's own
/// (docs/games/h3/scenario.md, "Fog and the structure").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceFog {
    pub fog: LevelFog,
    /// The block holds camera atmosphere slots, not fog: the clusters' `+0x6f`
    /// are the slots a camera-following material's setting is picked by
    /// (`h3_render::camera_atmosphere`).
    pub has_slots: bool,
}

impl SourceFog {
    /// The fog of the scenario of `map`, which the log knows as `name`.
    pub fn read<R: Read + Seek>(map: &mut Map<R>, name: &str) -> Self {
        match native_render::load::scenario_atmosphere_fades(map) {
            Ok(fades) => Self::of(&fades),
            Err(e) => {
                logging::warn!(target: "native_world", "{name}: the scenario's atmosphere block does not read ({e}): halo 3 materials take halo 2's fog");
                Self { fog: LevelFog::Halo2, has_slots: false }
            }
        }
    }

    fn of(fades: &[f32]) -> Self {
        Self { fog: LevelFog::of_scenario(fades), has_slots: !fades.is_empty() && LevelFog::camera_slots(fades) }
    }
}

/// The pictures of all the structures of a level that are up together. They
/// name mostly the same ones (docs/apps/studio/level-view.md, "An imported
/// level"), so each is read and uploaded once.
#[derive(Clone, Default)]
pub struct Pictures {
    pack: Option<Arc<Pack>>,
    maps: SharedMaps,
    bases: Bases,
}

/// The base pictures the plain looks draw with that are on the device, by
/// their key in the pack.
type Bases = Arc<Mutex<HashMap<u64, wgpu::TextureView>>>;

impl Pictures {
    /// What the import wrote under `data` for these structures of `map`, each
    /// its scenario index and checksum.
    pub fn read(map: &str, structures: &[(u16, u32)], data: &Path) -> Self {
        let pack = level_packs::imported_structure::textures_of_all(data, structures, |path, error| {
            logging::info!(target: "native_world", "{}: {error}", path.display());
        });
        logging::info!(target: "native_world", "{map}: {} pictures for its {} structures", pack.as_ref().map_or(0, |p| p.textures.len()), structures.len());
        Self { pack: pack.map(Arc::new), ..Self::default() }
    }
}

/// The Halo 3 materials of a BSP and what they draw with. With no material it
/// is empty and holds nothing.
pub struct Halo3 {
    pub looks: HashMap<u16, H3Look>,
    /// The level's own lightmaps; with none its materials draw in white light.
    pub light: Option<Arc<Bundle>>,
    /// Their pictures; with none they draw their family's default maps.
    pub textures: Option<Arc<Pack>>,
    pub fog: SourceFog,
    /// The pictures on the device.
    maps: SharedMaps,
    bases: Bases,
}

impl Halo3 {
    /// `looks` with what the import of `structure` wrote under `data`.
    pub fn read(looks: HashMap<u16, H3Look>, fog: SourceFog, structure: &Structure<'_>, data: Option<&Path>) -> Self {
        Self::read_with(looks, fog, structure, data, None)
    }

    /// [`Halo3::read`], with the pictures its level's structures share.
    pub fn read_with(looks: HashMap<u16, H3Look>, fog: SourceFog, structure: &Structure<'_>, data: Option<&Path>, pictures: Option<&Pictures>) -> Self {
        let (maps, bases) = pictures.map(|p| (p.maps.clone(), p.bases.clone())).unwrap_or_default();
        let mut own = Self { looks, light: None, textures: None, fog, maps, bases };
        if own.is_empty() {
            return own;
        }
        let count = |is: &dyn Fn(&H3Look) -> bool| own.looks.values().filter(|l| is(l)).count();
        let (map, bsp) = (structure.map, structure.bsp);
        let pages = count(&|l| l.shader.page.is_some());
        let vertex = count(&|l| l.shader.per_vertex);
        let phong = count(&|l| l.shader.phong.is_some());
        logging::info!(target: "native_world", "{map} BSP {bsp}: {} Halo 3 materials ({pages} page, {vertex} vertex, {phong} two-lobe Phong)", own.looks.len());
        own.light = data.and_then(|data| structure.light(data)).map(Arc::new);
        if own.light.is_none() {
            logging::info!(target: "native_world", "{map} BSP {bsp}: no halo 3 lightmap bundle for structure {:#010x}; halo 3 materials draw in white light", structure.checksum);
        }
        own.textures = match pictures {
            Some(pictures) => pictures.pack.clone(),
            None => data.and_then(|data| structure.textures(data)).map(Arc::new),
        };
        own
    }

    pub fn is_empty(&self) -> bool {
        self.looks.is_empty()
    }

    /// The picture `keys` names for each material, on the device: uploaded
    /// once for all the structures that share theirs.
    pub fn base_maps(&self, (device, queue): (&wgpu::Device, &wgpu::Queue), keys: &HashMap<u16, u64>) -> HashMap<u16, wgpu::TextureView> {
        let Some(pack) = self.textures.as_deref() else { return HashMap::new() };
        let bc = family::takes_bc(device);
        let mut shared = self.bases.lock().unwrap_or_else(PoisonError::into_inner);
        let mut of = |key: u64| {
            if let Some(view) = shared.get(&key) {
                return Some(view.clone());
            }
            let (image, _) = family::pack_image(pack, key, bc)?;
            let view = native_render::gpu::texture(device, queue, &image, "native world base");
            shared.insert(key, view.clone());
            Some(view)
        };
        keys.iter().filter_map(|(&material, &key)| Some((material, of(key)?))).collect()
    }

    /// The alpha tests its parts cast the sun's shadows through, by material.
    pub fn sun_cutouts(&self) -> HashMap<u16, Arc<Cutout>> {
        self.textures.as_deref().map(|pack| family::sun_cutouts(&self.looks, pack)).unwrap_or_default()
    }

    /// Cuts the batches of `world` where two of its cubes meet.
    pub fn split_reflections(&self, world: &mut World) -> Reflections {
        family::split_reflections(world, &self.looks, self.light.as_deref(), self.textures.as_deref())
    }

    /// The see-through parts, which draw in the sorted pass
    /// (`h3_render::world::transparents`).
    pub fn transparents(&self, world: &World) -> Vec<(Owner, u32)> {
        let own = world.transparents.iter().filter(|t| matches!(t.owner, Owner::Cluster(_)) && self.looks.contains_key(&t.material));
        own.map(|t| (t.owner, t.part)).collect()
    }

    /// The level its object parts draw in: the pack's maps, the probes made
    /// from the light on `world`, and the atmosphere of each of its `clusters`
    /// (docs/games/h3/materials.md, "Object materials").
    pub fn level(&self, world: &World, clusters: &[u8], structure: &Structure<'_>) -> InLevel {
        let (map, bsp, fog) = (structure.map, structure.bsp, self.fog.fog);
        let slots = if self.fog.has_slots { clusters.to_vec() } else { Vec::new() };
        let camera = LevelCamera::of(slots, fog, &self.looks);
        // Objects and surfaces use the same imported pages.
        let probes = Probes::new(world, &self.looks, self.light.as_ref());
        logging::info!(target: "native_world", "{map} BSP {bsp}: halo 3 object probes over {} triangles", probes.triangles());
        logging::info!(target: "native_world", "{map} BSP {bsp}: halo 3 surfaces under {}", match fog {
            LevelFog::Halo2 => "halo 2's authored fog",
            LevelFog::Halo3 => "their materials' halo 3 atmosphere",
        });
        InLevel { level: objects::make_level(self.textures.clone(), self.light.clone(), probes, None, fog, &self.maps), camera }
    }

    /// Binds its materials to the batches of `world` in `set`, with the maps of
    /// `level`. The looks go into the set. Answers the atmosphere the level's
    /// water draws under.
    pub fn install(
        &mut self,
        set: &mut ProgramSet,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        world: &World,
        reflections: &Reflections,
        level: Option<&InLevel>,
    ) -> Atmosphere {
        let air = water::level_atmosphere(&self.looks, self.fog.fog);
        let bc = family::takes_bc(device);
        let looks = std::mem::take(&mut self.looks);
        let pack = self.textures.as_deref();
        family::install_in(
            set, device, queue, world, looks, &mut |key| family::pack_image(pack?, key, bc),
            self.light.as_deref(), None, self.fog.fog, reflections, level.map(|l| &*l.level),
        );
        air
    }
}

/// A BSP's level for the object parts and the views in it.
#[derive(Clone)]
pub struct InLevel {
    pub level: Arc<Level>,
    camera: LevelCamera,
}

impl InLevel {
    /// Has what is drawn from here on drawn in this level.
    pub fn show(&self) {
        if objects::level().is_some_and(|shown| Arc::ptr_eq(&shown, &self.level)) {
            return;
        }
        self.camera.show();
        objects::show_level(&self.level);
    }
}

/// Has what is drawn from here on drawn in no imported level.
pub fn hide() {
    if objects::level().is_none() {
        return;
    }
    objects::remove_level();
    camera_atmosphere::remove();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty block and one of camera slots alone draw Halo 3's own fog; only
    /// the second has slots to pick by.
    #[test]
    fn a_levels_fog_is_halo_3s_unless_its_content_has_one() {
        let slot = h3_tags::shader::CAMERA_ELEMENT_FADE;
        assert_eq!(SourceFog::of(&[]), SourceFog { fog: LevelFog::Halo3, has_slots: false });
        assert_eq!(SourceFog::of(&[slot, slot]), SourceFog { fog: LevelFog::Halo3, has_slots: true });
        assert_eq!(SourceFog::of(&[slot, 1.0]), SourceFog { fog: LevelFog::Halo2, has_slots: false });
    }

    #[test]
    fn a_bsp_with_no_halo_3_material_looks_for_none_of_its_files() {
        let fog = SourceFog::of(&[]);
        let none = Halo3::read(HashMap::new(), fog, &Structure { map: "a", bsp: 0, checksum: 1 }, Some(Path::new("/nowhere")));
        assert!(none.is_empty() && none.light.is_none() && none.textures.is_none());
        assert!(none.sun_cutouts().is_empty() && none.transparents(&World::default()).is_empty());
    }
}
