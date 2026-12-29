//! The level's own water: its pools and lakes, read from the disc's tags and
//! drawn as the game draws them, by the same lift (`level_water`), with the
//! styles of the package's water document
//! (docs/apps/studio/level-view.md, "The level's own water"). It is a layer
//! of the frame's scene, over the sky and under the screen fog.
//!
//! ```text
//!  a BSP's see-through parts ─> the water shaders among them ─> Built ─┐
//!  its water definition, the open sea ──────────────────────────────────┤
//!  level.water's styles and shores ────────────────────────────────────┼─> Water ─> SceneLayer
//!  the BSP's faces, or level.ground's in their place ──────────────────┤
//!  the BSP's faces and their lightmap pages, for a style's light ──────┘
//! ```
//!
//! A shore is measured from the ground on a thread, and the water is drawn as
//! it was until it comes: once for the level, and again when somebody chooses
//! or digs. While one is measured the asks that come after it wait, and the
//! last of them is the next.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

use frame_types::{RenderCamera, Slot};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use level_frame::SceneLayer;
use level_objects::ground::{CELLS, Rock, Sheet, draws_built};
use level_packs::water_authored::{Doc, sea_id};
use level_picture::dress::{Dressing, Pool};
use level_water::Pictures;
use level_water::h2;
use level_water::light::{self, Baked, LightMap};
use level_water::sea;
use level_water::shore::{self, Ground};
use level_water::surfaces;
use map::TagId;
use native_render::Stage;
use native_render::gpu::Image;
use native_render::program::ViewInputs;
use native_render::stage::StageWork;
use native_render::water::Mode;
use native_render::world::{LightmapKey, Owner};
use scenario_edit::MapSource;
use scenario_edit::native_view::sketch::SeeThrough;
use scenario_edit::native_view::{NativeWorld, ScenePalette};
use scenario_edit::render::lock;
use timeline::host_clock::Instant;

use crate::scene::files;

/// How the tags of a Halo 3 level's converted materials begin.
const HALO3: &str = "halo3\\";
/// What of a Halo 3 level's water is not drawn, and why.
const HALO3_GAP: &str =
    "water: a Halo 3 level's own is in its imported pack, which the game's data folder has";

/// How far from a water the ground still counts for its shore, world units.
const NEAR: f32 = 8.0;

/// A BSP's water as the tags have it, and the ground it lies on.
struct Source {
    built: h2::Built,
    ground: Ground,
    /// `ground` without what a build made for the map's own, for when the sheet
    /// it was built from lies there; none when it has no such part.
    bare: Option<Ground>,
    /// The light on what it draws whole.
    baked: Arc<Baked>,
    /// The parts along its open sea, which are drawn with it and not with
    /// another game's.
    along: HashSet<(Owner, u32)>,
}

/// A BSP's water, and as it is drawn.
struct Bsp {
    tag: TagId,
    index: usize,
    source: Arc<Source>,
    /// The lightmap pages it is lit by.
    pages: HashMap<LightmapKey, Image>,
    /// None until its styles are laid, or when none of it draws.
    drawn: Option<native_render::water::gpu::Water>,
    /// Its open sea is among what is drawn: in no style it is the level's.
    has_sea: bool,
}

/// What the water is laid by.
#[derive(Clone)]
struct Asked {
    doc: Arc<Doc>,
    sheet: Option<Arc<Sheet>>,
    rock: Option<Arc<Rock>>,
}

impl PartialEq for Asked {
    fn eq(&self, other: &Self) -> bool {
        fn same<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        self.doc == other.doc && same(&self.sheet, &other.sheet) && same(&self.rock, &other.rock)
    }
}

/// A BSP's water in its styles and with its shores, and what was left out or
/// stood in for.
type Styled = (h2::Built, Vec<String>);

/// The corners of a poured pool and the light at each.
type LitPool = (Vec<[f32; 5]>, Vec<[f32; 3]>);

/// The water of the open level.
pub struct Water {
    device: wgpu::Device,
    queue: wgpu::Queue,
    bsps: Arc<Mutex<Vec<Bsp>>>,
    data: Option<PathBuf>,
    /// What the water was last laid by, once it was, or is being measured for.
    laid: Option<Asked>,
    /// Each BSP's, from the thread that measures them.
    coming: Option<mpsc::Receiver<Vec<Styled>>>,
    /// The scenario BSPs the next draws show; all of them when empty.
    shown: Vec<usize>,
    gaps: Vec<String>,
    /// Why the last styles were not all laid.
    skipped: Vec<String>,
    started: Instant,
    /// The clock of its waves, in place of the time since then.
    clock: Option<f64>,
    /// The light on every BSP, with water or without.
    baked: Vec<Arc<Baked>>,
    /// The poured water that was lit last, and what the map wears with it.
    poured: Vec<LitPool>,
    worn: Option<(Arc<Dressing>, Arc<Dressing>)>,
}

impl Water {
    /// The water among `parts`, by the shaders of the level at `source`.
    /// `data` is the game's data folder, where the player's Halo 3 is.
    pub fn load(
        ctx: &gfx::GfxContext,
        source: &MapSource,
        palette: Option<&ScenePalette>,
        parts: Vec<SeeThrough>,
        data: Option<&Path>,
    ) -> Result<Self, String> {
        let (mut map, mut raw) = files(source)?;
        let mut decoder = ScenePalette::decoder(palette);
        let mut imported = false;
        let mut bsps = Vec::new();
        let mut lights = Vec::new();
        for part in parts {
            let lit = part.solid.iter().map(|s| (s.lightmap, s.first_index, s.index_count));
            let baked = Arc::new(Baked::of(&part.world.vertices, &part.world.indices, lit, &|key| part.pages.get(&key).cloned()));
            lights.push(Arc::clone(&baked));
            let halo3 = |shader: &TagId| {
                let tag = map.tag(*shader).ok();
                let name = tag.and_then(|t| t.name.as_deref()).unwrap_or_default();
                name.get(..HALO3.len()).is_some_and(|start| start.eq_ignore_ascii_case(HALO3))
            };
            let foreign: HashSet<u16> = (0u16..)
                .zip(&part.shaders)
                .filter(|(_, shader)| halo3(shader))
                .map(|(material, _)| material)
                .collect();
            imported |= !foreign.is_empty();
            let shaders = h2::discover(&mut map, &mut raw, &mut decoder, &part.shaders, &part.world, &foreign);
            let mut built = h2::build(&part.world, &shaders, part.checksum);
            built.sea = open_sea(&mut map, part.bsp, part.checksum)?;
            if !built.pack.surfaces.is_empty() || built.sea.is_some() {
                let ours: Vec<bool> = part
                    .shaders
                    .iter()
                    .map(|shader| map.tag(*shader).ok().and_then(|t| t.name.as_deref()).is_some_and(draws_built))
                    .collect();
                let ground = |without: bool| {
                    let kept = part.solid.iter().filter(|s| !without || !ours.get(usize::from(s.material)).is_some_and(|b| *b));
                    shore::faces_of(&part.world.vertices, &part.world.indices, kept.map(|s| (s.first_index, s.index_count)))
                };
                let bare = ours.contains(&true).then(|| ground(true));
                let along = built.sea.as_ref().map(|sea| sea::parts_of(&part.world, &built.parts, sea.height)).unwrap_or_default();
                let source = Arc::new(Source { built, ground: ground(false), bare, baked, along });
                bsps.push(Bsp {
                    tag: part.bsp,
                    index: part.index,
                    source,
                    pages: part.pages,
                    drawn: None,
                    has_sea: false,
                });
            }
        }
        let mut water = Self {
            device: ctx.device.clone(),
            queue: ctx.queue.clone(),
            bsps: Arc::new(Mutex::new(bsps)),
            data: data.map(Path::to_owned),
            laid: None,
            coming: None,
            shown: Vec::new(),
            gaps: imported.then(|| HALO3_GAP.to_owned()).into_iter().collect(),
            skipped: Vec::new(),
            started: Instant::now(),
            clock: None,
            baked: lights,
            poured: Vec::new(),
            worn: None,
        };
        water.lay(&Arc::default(), None, None);
        Ok(water)
    }

    /// Draws each water in the style `doc` has for its ID, and as it was made
    /// where it has none, with its shore measured from the BSP's ground, or
    /// from `sheet` and `rock` where the map has a ground of its own.
    /// All but the first time that is measured on a thread
    /// ([`Self::is_measuring`]).
    pub fn lay(&mut self, doc: &Arc<Doc>, sheet: Option<&Arc<Sheet>>, rock: Option<&Arc<Rock>>) {
        match self.coming.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Err(mpsc::TryRecvError::Empty)) => return,
            Some(Ok(styled)) => self.wear(styled),
            // The thread ended with nothing to give.
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.skipped.push("its shore could not be measured".into()),
            None => {}
        }
        self.coming = None;
        let asked = Asked { doc: Arc::clone(doc), sheet: sheet.cloned(), rock: rock.cloned() };
        if self.laid.as_ref() == Some(&asked) {
            return;
        }
        let sources: Vec<_> = lock(&self.bsps).iter().map(|b| Arc::clone(&b.source)).collect();
        let first = self.laid.replace(asked.clone()).is_none();
        let data = self.data.clone();
        let styled = move || sources.iter().map(|source| styled(source, &asked, data.as_deref())).collect::<Vec<_>>();
        if first {
            self.wear(styled());
            return;
        }
        let (send, coming) = mpsc::channel();
        let thread = std::thread::Builder::new().name("level-view shore".into());
        let started = thread.spawn(move || {
            background::load_current();
            let _ = send.send(styled());
        });
        match started {
            Ok(_) => self.coming = Some(coming),
            Err(e) => self.skipped.push(format!("its shore could not be measured: {e}")),
        }
    }

    /// `worn` with the water poured on the level in the light round it. A
    /// level with a sky of its own has that sky's light on it as it is.
    pub fn lit(&mut self, worn: &Arc<Dressing>) -> Arc<Dressing> {
        if worn.sky.is_some() || worn.water.is_empty() {
            return Arc::clone(worn);
        }
        if let Some((of, lit)) = &self.worn
            && Arc::ptr_eq(of, worn)
        {
            return Arc::clone(lit);
        }
        let baked: Vec<&Baked> = self.baked.iter().map(Arc::as_ref).collect();
        if self.worn.is_none() && baked.iter().all(|b| b.is_empty()) {
            eprintln!("level-view: the level has no baked light: the water poured on it is lit in white");
        }
        self.poured = worn.water.iter().map(|pool| light_of(pool, &baked, &self.poured)).collect();
        let mut lit = Dressing::clone(worn);
        for (pool, (_, light)) in lit.water.iter_mut().zip(&self.poured) {
            pool.light.clone_from(light);
        }
        let lit = Arc::new(lit);
        self.worn = Some((Arc::clone(worn), Arc::clone(&lit)));
        lit
    }

    /// Whether the last [`Self::lay`] is still being measured.
    pub fn is_measuring(&self) -> bool {
        self.coming.is_some()
    }

    fn wear(&mut self, styled: Vec<Styled>) {
        self.skipped.clear();
        for (bsp, (built, skipped)) in lock(&self.bsps).iter_mut().zip(styled) {
            for why in skipped {
                if !self.skipped.contains(&why) {
                    self.skipped.push(why);
                }
            }
            let pages = &bsp.pages;
            bsp.drawn = h2::new(&self.device, &self.queue, &built, &|key| pages.get(&key).cloned());
            bsp.has_sea = built.sea.is_some() && bsp.drawn.is_some();
        }
    }


    /// Limit the next draws to these scenario BSPs, or show all for an empty slice.
    pub fn show_bsps(&mut self, bsps: &[usize]) {
        self.shown = bsps.to_vec();
    }

    /// Has the worlds leave to this layer what it draws.
    pub fn take_from(&self, worlds: &mut [NativeWorld]) {
        let bsps = lock(&self.bsps);
        for world in worlds {
            let own = bsps.iter().filter(|b| b.tag == world.bsp() && b.drawn.is_some());
            let parts: HashSet<(Owner, u32)> = own.flat_map(|b| b.source.built.parts.iter().copied()).collect();
            if !parts.is_empty() {
                world.leave_see_through(&parts);
            }
        }
    }

    /// Has the worlds draw what lies along an open sea where it is the level's,
    /// and not where it is another game's.
    pub fn part_sea(&self, worlds: &mut [NativeWorld]) {
        let bsps = lock(&self.bsps);
        let none = HashSet::new();
        for world in worlds {
            let own = bsps.iter().find(|b| b.tag == world.bsp() && b.has_sea);
            world.leave_sea(own.map_or(&none, |b| &b.source.along));
        }
    }

    /// Draws the waves as they are at `seconds`, for a picture of a moment
    /// and not of now. None goes by the time since it was loaded.
    pub fn at(&mut self, seconds: Option<f64>) {
        self.clock = seconds;
    }

    /// What of it is not drawn, each named.
    pub fn gaps(&self) -> Vec<String> {
        let skipped = self.skipped.iter().map(|why| format!("water: {why}"));
        self.gaps.iter().cloned().chain(skipped).collect()
    }
}

/// The light at each corner of `pool` by `baked`: what it says itself where it
/// says any, and none on a level with no baked light, which is white. One of
/// `known` with the same corners is not measured again.
fn light_of(pool: &Pool, baked: &[&Baked], known: &[LitPool]) -> LitPool {
    if !pool.light.is_empty() {
        return (Vec::new(), pool.light.clone());
    }
    if let Some(same) = known.iter().find(|(corners, _)| *corners == pool.corners) {
        return same.clone();
    }
    let places: Vec<[f32; 3]> = pool.corners.iter().map(|&[x, y, z, ..]| [x, y, z]).collect();
    let map = LightMap::over(baked, &places);
    let light = map.map(|map| places.iter().map(|&[x, y, _]| map.at([x, y])).collect());
    (pool.corners.clone(), light.unwrap_or_default())
}

/// The open sea of the BSP `bsp` as its tags have it.
fn open_sea<R: Read + Seek>(map: &mut map::Map<R>, bsp: TagId, checksum: u32) -> Result<Option<sea::Open>, String> {
    let read = scenario_edit::water::sea_of(map, bsp, checksum).map_err(|e| format!("its open sea: {e}"))?;
    Ok(read.map(|sea| sea::Open {
        look: sea.look,
        height: sea.height,
        far: sea.far,
        fog: sea.fog.map(|f| sea::Fog { near: f.near, far: f.far, colour: f.colour }),
    }))
}

/// The water of `source` as `asked`, Halo 3's with its maps from `data`.
fn styled(source: &Source, asked: &Asked, data: Option<&Path>) -> Styled {
    let sheet = asked.sheet.as_deref().filter(|sheet| !sheet.is_empty());
    let ground = match (sheet, &source.bare) {
        (Some(_), Some(bare)) => bare,
        _ => &source.ground,
    };
    let mut pack = source.built.pack.clone();
    // In no style there is nothing of it to draw, nor to look for.
    let is_styled = asked.doc.styles.contains_key(&sea_id(pack.structure_checksum));
    let open = source.built.sea.as_ref().filter(|_| is_styled);
    let dug = (sheet.is_some() || asked.rock.is_some()).then(|| {
        let mut ground = ground.clone();
        let near = near(&pack, open.map(|sea| sea.height));
        for block in sheet.into_iter().flat_map(Sheet::values) {
            let (lo, hi) = block.grid.bounds();
            if near.iter().any(|(a, b)| (0..3).all(|k| lo[k] <= b[k] && hi[k] >= a[k])) {
                lies(&mut ground, &block.grid);
            }
        }
        for t in asked.rock.iter().flat_map(|rock| rock.corners.chunks_exact(3)) {
            let at = |n: usize| [t[n][0], t[n][1], t[n][2]];
            ground.face([at(0), at(1), at(2)], std::array::from_fn(|k| t[0][3 + k] + t[1][3 + k] + t[2][3 + k]));
        }
        ground
    });
    let mut pictures = data.map_or_else(Pictures::none, Pictures::imported);
    let ground = Some(dug.as_ref().unwrap_or(ground));
    let (mut done, rows, extra) = surfaces::apply_from(&mut pack, &asked.doc, &h2::plain_look, ground, open, &mut pictures);
    let sea = open.filter(|_| rows.iter().any(surfaces::BuiltIn::is_sea_replaced)).cloned();
    level_water::split(&mut pack);
    done.skipped.extend(pictures.why());
    let mut textures = source.built.textures.clone();
    textures.textures.extend(extra);
    let mut built = h2::Built { pack, textures, parts: HashSet::new(), dropped: 0, lights: Vec::new(), sea };
    light::lay(&mut built, &source.baked, asked.doc.sky.is_some());
    (built, done.skipped)
}

/// The boxes the ground matters in: about each water, and any way down. An open
/// sea at the height `sea` is wherever the ground lets it be.
fn near(pack: &level_packs::water_pack::Pack, sea: Option<f32>) -> Vec<([f32; 3], [f32; 3])> {
    let boxes = pack.surfaces.iter().filter_map(|s| s.bounds());
    let boxes = boxes.map(|(lo, hi)| ([lo[0] - NEAR, lo[1] - NEAR, f32::MIN], hi.map(|v| v + NEAR)));
    boxes.chain(sea.map(|z| ([f32::MIN; 3], [f32::MAX, f32::MAX, z + NEAR]))).collect()
}

/// Adds a block of the sheet to `ground`.
fn lies(ground: &mut Ground, grid: &level_objects::ground::Grid) {
    for (c, r) in (0..CELLS * CELLS).map(|i| (i % CELLS, i / CELLS)).filter(|&(c, r)| !grid.hole(c, r)) {
        for face in grid.triangles(c, r) {
            ground.face(face, [0.0, 0.0, 1.0]);
        }
    }
}

impl SceneLayer for Water {
    fn name(&self) -> &'static str {
        "water"
    }

    fn build(
        &mut self,
        _: &mut frame_scene::SceneBuilder,
        _: &RenderCamera,
    ) -> Vec<(Slot, Box<dyn Stage>)> {
        let is_shown = |b: &Bsp| shows(&self.shown, b.index);
        let bsps: Vec<usize> = lock(&self.bsps)
            .iter()
            .enumerate()
            .filter(|(_, b)| b.drawn.is_some() && is_shown(b))
            .map(|(at, _)| at)
            .collect();
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64()) as f32;
        // One stage a BSP: each copies what is behind it, the water of the
        // one before it too.
        bsps.into_iter()
            .map(|at| {
                let pass = Pass { bsps: Arc::clone(&self.bsps), at, time };
                (Slot::AfterLights, Box::new(pass) as Box<dyn Stage>)
            })
            .collect()
    }
}

/// Whether scenario BSP `index` is among `shown`, all of them when empty.
fn shows(shown: &[usize], index: usize) -> bool {
    shown.is_empty() || shown.contains(&index)
}

/// One frame's water of one BSP.
struct Pass {
    bsps: Arc<Mutex<Vec<Bsp>>>,
    at: usize,
    time: f32,
}

impl Stage for Pass {
    fn name(&self) -> &'static str {
        "water"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Water)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let bsps = lock(&self.bsps);
        // No stage of this frame draws a lake's mirror, so a style that
        // reflects one takes its own cube. Nor is the view fogged under the
        // water: what lies on a sea's bed is worked on from there.
        let drawn = bsps
            .get(self.at)
            .and_then(|b| b.drawn.as_ref())
            .and_then(|water| h2::encode(water, t, view, self.time, Mode::Retail, false, &|_| true));
        StageWork::Encoded(match drawn {
            Some((draws, commands)) => ExternalEncoded { ranges: 0, draws, passes: 1, commands },
            None => native_render::frame_graph::nothing(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_some_structures_has_their_water_alone() {
        assert!(shows(&[], 3), "every structure is shown");
        assert!(shows(&[1, 3], 3));
        assert!(!shows(&[1], 3));
    }

    /// Poured water on ground whose page is an eighth is as dark as the ground.
    #[test]
    fn poured_water_has_the_light_of_the_ground_round_it() {
        let corner = |[x, y]: [f32; 2]| native_render::world::WorldVertex { position: [x, y, 0.0], normal: [0.0, 0.0, 1.0], ..Default::default() };
        let floor = [[-9.0, -9.0], [9.0, -9.0], [9.0, 9.0]].map(corner);
        let key = LightmapKey { page: 0, palette: None };
        let baked = Baked::of(&floor, &[0, 1, 2], [(Some(key), 0, 3)], &|_| Some(Image::solid([32, 32, 32, 255])));
        let mut pool = Pool {
            colour: [0.1; 3],
            light: vec![],
            clarity: 4.0,
            ripples: 0.5,
            shine: 0.02,
            waves: [0.0; 2],
            shore: [0.5, 0.25],
            corners: vec![[0.0, 0.0, 1.0, 1.0, 0.0], [4.0, 0.0, 1.0, 1.0, 0.0], [4.0, 4.0, 1.0, 1.0, 0.0]],
            triangles: vec![[0, 1, 2]],
        };
        let lit = light_of(&pool, &[&baked], &[]);
        assert_eq!(lit.1.len(), 3);
        assert!(lit.1.iter().flatten().all(|v| (v - 0.063).abs() < 1e-3), "{lit:?}");
        assert_eq!(light_of(&pool, &[], std::slice::from_ref(&lit)), lit, "measured once for the same corners");
        assert!(light_of(&pool, &[], &[]).1.is_empty(), "white with no baked light");
        pool.light = vec![[0.5; 3]];
        assert_eq!(light_of(&pool, &[&baked], &[]).1, [[0.5; 3]]);
    }

    /// A pond at height 2 in a hollow: what somebody digs under it is what its
    /// shore is measured from, and the ground the map was built with is not.
    #[test]
    fn ground_dug_under_water_moves_its_shore() {
        use level_objects::ground::{Block, Grid};
        use level_packs::water_authored::surface_of;
        use level_packs::water_pack::{Pack, map};

        let (rect, _) = Doc::default().add(None, [4.0, 4.0, 28.0, 28.0], 2.0, "plain").unwrap();
        let pack = Pack {
            structure_checksum: 0xaf,
            looks: vec![h2::plain_look()],
            surfaces: vec![surface_of(&rect.surfaces[0], 0)],
            ..Pack::default()
        };
        let mut floor = Ground::default();
        floor.face([[0.0, 0.0, 1.9], [32.0, 0.0, 1.9], [32.0, 32.0, 1.9]], [0.0, 0.0, 1.0]);
        floor.face([[0.0, 0.0, 1.9], [32.0, 32.0, 1.9], [0.0, 32.0, 1.9]], [0.0, 0.0, 1.0]);
        let source = Source {
            built: h2::Built { pack, textures: Default::default(), parts: HashSet::new(), dropped: 0, lights: Vec::new(), sea: None },
            ground: floor,
            bare: Some(Ground::default()),
            baked: Arc::default(),
            along: HashSet::new(),
        };
        // Half a unit down for each unit along x, from 6 at 0, in 1/512ths.
        let slope = |up: i32| {
            let heights = (0..65 * 65).map(|i| (64 - i % 65) as u16 * 128).collect();
            let grid = Arc::new(Grid::new([0, 0], up - 5_120, heights, [0; 64]).unwrap());
            Arc::new(Sheet::from([([0, 0], Arc::new(Block { grid, materials: vec!["dev".into()], weights: None }))]))
        };
        let doc = Arc::new(Doc { styles: [("bsp:000000af:0".to_owned(), "halo3".to_owned())].into(), ..Doc::default() });
        let shape = |sheet: Option<Arc<Sheet>>| {
            let asked = Asked { doc: Arc::clone(&doc), sheet, rock: None };
            let (built, skipped) = styled(&source, &asked, None);
            assert!(skipped.len() == 1 && skipped[0].contains("stand-ins"), "no Halo 3 is here: {skipped:?}");
            let look = &built.pack.looks[usize::from(built.pack.surfaces[0].look)];
            assert_eq!(look.options.bank_alpha, 2);
            let painted = built.textures.textures.iter().find(|t| t.key == look.maps[map::SHAPE].key).unwrap().levels[0].clone();
            // A shore further out has the same picture, laid further out.
            let laid: Vec<_> = built.pack.surfaces[0].vertices.iter().map(|v| [v.water[6], v.water[7]]).collect();
            (painted, laid)
        };
        let whole = |map: &[u8]| map.chunks_exact(4).filter(|t| t[3] == 255).count();
        let (built, dug, deeper) = (shape(None), shape(Some(slope(0))), shape(Some(slope(1_024))));
        assert_eq!(whole(&built.0), 0, "a tenth of a unit deep all over");
        assert!(whole(&dug.0) > 0, "deep where it was dug");
        assert_ne!(dug, deeper);
        assert_eq!(dug, shape(Some(slope(0))));
        let asked = |sheet: &Arc<Sheet>| Asked { doc: Arc::clone(&doc), sheet: Some(Arc::clone(sheet)), rock: None };
        let sheet = slope(0);
        assert!(asked(&sheet) == asked(&sheet) && asked(&sheet) != asked(&slope(0)), "measured once for a sheet");

        let untouched = Asked { doc: Arc::default(), sheet: Some(sheet), rock: None };
        let (built, skipped) = styled(&source, &untouched, None);
        assert!(skipped.is_empty(), "{skipped:?}");
        assert!(built.pack == source.built.pack, "with no style it is as it was made");
    }
}
