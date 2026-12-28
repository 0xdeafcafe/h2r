//! Opening a map in two halves, so the slow half runs off the UI thread
//! (docs/apps/studio/loading.md): [`read_map`] reads the scenario, the
//! structure, the collision, the pathfinding and the art into a
//! [`ReadMap`] and touches no [`Session`]; [`Session::install`] makes it
//! the open map. [`Session::open_named`] is the two back to back.
use std::sync::Arc;
use std::time::Duration;

use timeline::host_clock::Instant;

use super::{
    Doc, FRAME_ASPECT, SCENE_CACHE, Session, opening_camera, placed_objects, scene_key,
};
use crate::edit::History;
use crate::geometry::{self, Camera};
use crate::save::{MapSource, PreviewSnapshot};
use crate::scenario::{Changes, Scenario};
use crate::scene::{Scene, SceneBuilder};
use crate::{Error, Result};

/// What [`read_map`] needs from the session, copied out of it so the read
/// can run on another thread ([`Session::read_options`]).
#[derive(Clone)]
pub struct ReadOptions {
    /// Read an authored opening pose from the map already in hand. When
    /// present it takes precedence over searching the BSP for a clear view.
    pub opening_camera: Option<fn(&mut map::Map<crate::save::MapReader>) -> Option<Camera>>,
    /// Picture aspect to use when fitting an automatic opening view.
    pub opening_aspect: f32,
    /// Whether the read builds the map's [`Scene`] (sky, atmosphere, object
    /// models) and lets the native world load when something draws it.
    pub build_scenes: bool,
    keep_picker_geometry: bool,
    #[cfg(feature = "native-preview")]
    pub palette: Option<crate::native_view::ScenePalette>,
    /// Where the native worlds take their bakes from ([`Session::bake_roots`]).
    #[cfg(feature = "native-preview")]
    pub bakes: Option<super::BakeRoots>,
    /// The scenes kept for maps opened before (shared, not copied), so a
    /// map opened again reuses its art.
    scenes: Vec<(String, Arc<Scene>)>,
}

/// One stage of [`read_map`], in order, for a progress line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadStage {
    Scenario,
    Structure,
    Collision,
    Pathfinding,
    Objects,
    Art,
}

impl ReadStage {
    /// How many stages a read has.
    pub const COUNT: usize = 6;

    /// Its place in the read, from 0.
    pub fn index(self) -> usize {
        self as usize
    }

    /// What the stage reads, as a progress line says it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Scenario => "the scenario",
            Self::Structure => "the structure",
            Self::Collision => "the collision",
            Self::Pathfinding => "the pathfinding",
            Self::Objects => "the objects' collision",
            Self::Art => "the sky and models",
        }
    }
}

/// Why a read stopped before it finished: a newer one took its place.
pub const SUPERSEDED: &str = "a newer open took this one's place";

/// A map read by [`read_map`], waiting for [`Session::install`].
pub struct ReadMap {
    doc: Doc,
    camera: Camera,
    fitted_aspect: Option<f32>,
    status: String,
    /// The scene built for the cache, under its key (none when the scene
    /// came from the cache, or no scene was built).
    new_scene: Option<(String, Arc<Scene>)>,
    /// What each part of the read took, in order.
    times: Vec<(&'static str, Duration)>,
}

// A read crosses to the UI thread, with the options it was given.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<ReadMap>();
    send::<ReadOptions>();
};

impl ReadMap {
    /// The aspect the worker framed the level for. An authored pose
    /// stays fixed at every aspect and has no automatic fit.
    pub fn fitted_aspect(&self) -> Option<f32> {
        self.fitted_aspect
    }

    /// The map's name, as a package's base names it.
    pub fn name(&self) -> &str {
        &self.doc.name
    }

    /// What each part of the read took, for the log: `the scenario 31 ms, …`.
    pub fn times(&self) -> String {
        let each = self.times.iter().map(|(what, took)| format!("{what} {} ms", took.as_millis()));
        each.collect::<Vec<_>>().join(", ")
    }
}

/// Read the map `name` from `source` (its scenario, its structure BSP with
/// the shared caches next to it, and its art when `options` builds scenes)
/// without touching a session. `progress` is told each stage as it starts;
/// it answers false to stop the read, which then fails with
/// [`SUPERSEDED`].
pub fn read_map(
    source: MapSource,
    name: &str,
    cache_key: &str,
    options: &ReadOptions,
    progress: &mut dyn FnMut(ReadStage) -> bool,
) -> Result<ReadMap> {
    read_map_offering(source, name, cache_key, options, progress, None)
}

/// [`read_map`], offering `snapshot` the level's [`PreviewSnapshot`]
/// (with the saved areas loaded) and its source as soon as the scenario
/// reads, before the structure: what a preview copy of the unedited level
/// writes, so the copy can run beside the rest of the read
/// (docs/apps/studio/loading.md, "The play copy").
pub fn read_map_offering(
    source: MapSource,
    name: &str,
    cache_key: &str,
    options: &ReadOptions,
    progress: &mut dyn FnMut(ReadStage) -> bool,
    snapshot: Option<&mut dyn FnMut(&MapSource, PreviewSnapshot)>,
) -> Result<ReadMap> {
    let mut began: Vec<(&'static str, Instant)> = Vec::new();
    let mut stage = |s: ReadStage| {
        began.push((s.label(), Instant::now()));
        if progress(s) {
            Ok(())
        } else {
            Err(Error::Refused(SUPERSEDED))
        }
    };
    stage(ReadStage::Scenario)?;
    let mut map = source.open()?;
    let mut scenario = Scenario::read(&mut map)?;
    // The areas the map was saved with (`game_markers::record`): not
    // edits. A record that does not read leaves the map without them,
    // and the status says so.
    let area_note = match source.areas() {
        Ok(rows) => match scenario.load_areas(&rows) {
            0 => String::new(),
            lost => format!(", {lost} saved areas found no flag"),
        },
        Err(e) => format!(", the saved areas were not read: {e}"),
    };
    if let Some(offer) = snapshot {
        offer(&source, PreviewSnapshot::new(&scenario));
    }
    stage(ReadStage::Structure)?;
    let mut raw = geometry::RawFiles::open(&source)?;
    let started = Instant::now();
    let lit = geometry::world_parts_lit(&mut map, &mut raw).unwrap_or_default();
    let world_failed = lit.failed;
    let world = geometry::opaque_triangles(&lit.parts);
    let water = crate::water::read(&mut map, &lit).map_err(|e| e.to_string());
    stage(ReadStage::Collision)?;
    let collision = crate::collision_view::LevelCollision::read(
        &mut map,
        &crate::collision_view::render_triangles(&lit.parts),
    )
    .unwrap_or_default();
    stage(ReadStage::Pathfinding)?;
    let pathfinding = crate::nav_view::LevelPathfinding::read(&mut map).unwrap_or_default();
    let markers = geometry::markers(&scenario);
    stage(ReadStage::Objects)?;
    let objects = crate::object_collision::ObjectCollisions::read(
        &mut map,
        markers.iter().filter_map(|m| m.object),
    );
    let mut new_scene = None;
    let scene = if options.build_scenes {
        stage(ReadStage::Art)?;
        let key = scene_key(&source, name, cache_key);
        Some(match options.scenes.iter().find(|(k, _)| *k == key) {
            Some((_, hit)) => hit.clone(),
            None => {
                let mut b =
                    SceneBuilder::new(&mut map, &mut raw, crate::scene::resource_files(&source));
                b.lighting(&lit.bsps);
                b.sky();
                b.atmosphere();
                b.objects(placed_objects(&scenario, &markers));
                let scene = Arc::new(b.finish());
                new_scene = Some((key, scene.clone()));
                scene
            }
        })
    } else {
        None
    };
    began.push(("the opening camera", Instant::now()));
    let (camera, fitted_aspect) = match options.opening_camera.and_then(|read| read(&mut map)) {
        Some(camera) => (camera, None),
        None => {
            let camera = opening_camera(&world, &markers, options.opening_aspect);
            (camera, Some(options.opening_aspect))
        }
    };
    let ends = began.iter().skip(1).map(|(_, at)| *at).chain([Instant::now()]);
    let times = began.iter().zip(ends).map(|((what, at), end)| (*what, end.duration_since(*at))).collect();
    let art = match &scene {
        Some(s) => format!(
            "{}{}, {} of {} objects modelled ({} ms)",
            s.unlit_note(),
            s.sky_note(),
            s.stats.modelled,
            s.stats.objects,
            started.elapsed().as_millis()
        ),
        None => String::new(),
    };
    let status = format!(
        "{} triangles{}, {} placements{art}{area_note}",
        world.len(),
        if world_failed > 0 {
            format!(" ({world_failed} sections not loaded)")
        } else {
            String::new()
        },
        markers.len()
    );
    let tag_memory = map::writer::max_metadata_size(map.header().cache_type)
        .ok()
        .map(|limit| (limit, map.header().meta_size));
    let doc = Doc {
        tag_memory,
        cache_type: map.header().cache_type,
        added: 0,
        saved_added: 0,
        source_checksum: map.header().checksum,
        cache_name: map.header().name.clone(),
        scenario_path: map.header().scenario_path.clone(),
        source,
        name: name.to_owned(),
        package: None,
        saved_flocks: scenario.flocks().to_vec(),
        scenario,
        history: History::default(),
        saved: Changes::default(),
        saved_level: Default::default(),
        saved_step: None,
        saved_plants: Default::default(),
        saved_fog: Default::default(),
        opened_plants: Default::default(),
        world,
        world_failed,
        picker_geometry: (options.keep_picker_geometry && lit.bsps.len() > 1).then_some(lit),
        water,
        collision,
        objects,
        pathfinding,
        ground_pathfinding: None,
        bot_nav: None,
        scene,
        // The native world, its objects' models and its bake are read when
        // something draws them (`Doc::native_art`), not when the map opens.
        #[cfg(feature = "native-preview")]
        native: Default::default(),
        #[cfg(feature = "native-preview")]
        native_plan: super::NativePlan {
            build: options.build_scenes,
            palette: options.palette.clone(),
            bakes: options.bakes.clone(),
        },
        derived: false,
        imported: false,
    };
    Ok(ReadMap {
        doc,
        camera,
        fitted_aspect,
        status,
        new_scene,
        times,
    })
}

impl Session {
    /// Meshes for fitting a structure that has no recorded floor.
    pub fn picker_geometry(&self) -> Option<&geometry::LitWorld> {
        self.doc.as_ref()?.picker_geometry.as_ref()
    }

    /// Transfer the meshes already read for picking, without rereading the level.
    pub fn take_picker_geometry(&mut self) -> Option<geometry::LitWorld> {
        self.doc.as_mut()?.picker_geometry.take()
    }

    /// What [`read_map`] needs from this session, to read a map on
    /// another thread.
    pub fn read_options(&self) -> ReadOptions {
        ReadOptions {
            opening_camera: None,
            opening_aspect: FRAME_ASPECT,
            build_scenes: self.build_scenes,
            keep_picker_geometry: self.keep_picker_geometry,
            #[cfg(feature = "native-preview")]
            palette: self.scene_palette.clone(),
            #[cfg(feature = "native-preview")]
            bakes: self.bake_roots.clone(),
            scenes: self.scenes.clone(),
        }
    }

    /// Make a map [`read_map`] read the open map, closing the one open.
    /// Its scene joins the cache of scenes for maps opened again.
    pub fn install(&mut self, read: ReadMap) {
        let ReadMap {
            doc,
            camera,
            fitted_aspect: _,
            status,
            new_scene,
            times: _,
        } = read;
        if let Some(hit) = doc.scene.as_ref() {
            // Newest last: a hit moves to the end, a new scene joins it.
            if let Some(i) = self.scenes.iter().position(|(_, s)| Arc::ptr_eq(s, hit)) {
                let kept = self.scenes.remove(i);
                self.scenes.push(kept);
            }
        }
        if let Some(entry) = new_scene {
            self.scenes.retain(|(k, _)| *k != entry.0);
            self.scenes.push(entry);
            if self.scenes.len() > SCENE_CACHE {
                self.scenes.remove(0);
            }
        }
        self.camera = camera;
        self.status = status;
        self.doc = Some(doc);
        self.reference = None;
        self.selected = None;
        self.volume = None;
        self.surface = None;
        self.nav = None;
        self.stood.clear();
        self.stood_selected = None;
        self.drag = None;
        self.gesture = None;
        self.current_bsp = None;
        self.world_rev += 1;
        self.refresh_markers();
    }

    /// [`Session::install`] for a map another session calls custom
    /// ([`Session::is_custom`]), read from that session's file: it is lit
    /// by our bakes. It is only drawn: a save would not know its base.
    pub fn install_custom(&mut self, read: ReadMap) {
        self.install(read);
        if let Some(doc) = self.doc.as_mut() {
            doc.derived = true;
        }
    }

    /// Make a map read for a package (`package` its directory, `id` its
    /// `MapId`, `label` its name) the open map, as
    /// [`Session::open_package`] leaves it.
    pub fn install_package(
        &mut self,
        read: ReadMap,
        package: &str,
        id: content::MapId,
        label: &str,
    ) {
        self.install(read);
        if let Some(doc) = self.doc.as_mut() {
            doc.package = Some(package.to_owned());
        }
        self.last_package = Some((package.to_owned(), id));
        self.status = format!("opened package {package} ({label}), MapId {id}");
    }

    /// A store level or a converted package variant keeps game lighting
    /// and saves as a new package.
    pub fn install_import(&mut self, mut read: ReadMap) -> Result<()> {
        read.doc.imported = true;
        self.install_derived(read, None)
    }

    /// Make a level with no disc base the open map, as
    /// [`Session::open_derived`] leaves it.
    pub fn install_derived(&mut self, read: ReadMap, package: Option<String>) -> Result<()> {
        if read.doc.source.bytes.is_none() && !read.doc.source.is_store() {
            return Err(Error::Save("a new map needs its bytes or a store image"));
        }
        self.install(read);
        if let Some(doc) = self.doc.as_mut() {
            doc.derived = true;
            doc.package = package;
        }
        Ok(())
    }
}

/// The source package `dir` under `maps` reads as, resolved over `base`
/// (the disc's copy of the map `name`), as [`Session::open_package`]
/// resolves it: refused for a package of another map. Returns the
/// resolved source, the package's `MapId` and its name. Blocking: it reads
/// and applies the package's patch.
pub fn package_source(
    maps: &std::path::Path,
    dir: &str,
    name: &str,
    base: &MapSource,
) -> Result<(MapSource, content::MapId, String)> {
    let (source, p) = crate::package::open_package(maps, dir, base)?;
    if !p.manifest.base.map.eq_ignore_ascii_case(name) {
        return Err(Error::Package(format!(
            "{dir} is a package for {}, not {name}",
            p.manifest.base.map
        )));
    }
    Ok((source, p.id, p.manifest.package.name))
}
