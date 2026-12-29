//! The levels a campaign's missions and a playlist's matches are played in,
//! in the browser: those of the disc that is open, by the names and pictures
//! its main menu gives them (docs/apps/studio-web/web-editor.md, "Skulls and
//! campaigns", "Playlists"). The menu's map is read as soon as the disc is
//! open: the names, then a picture at a time.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Arc;

use h2_web::on_demand::DiscBytes;
use h2_web::scenario::maps_path;
use map::Map;
use tags::ui_levels::{self, CampaignLevel, MpLevel};

use super::App;
use super::art_reads::{Got, is_reading};
use super::disc_reads::{Disc, Waits};
use super::flat_picture::picture;
use super::game_setup::campaign::{LevelState, Pickable, Played};
use super::map_pack::Picture;
use super::script_page::NO_GAME;
use crate::web::files::Files;
use crate::web::shell::DiscMap;
use crate::web::start::Ask;

const HALO2: &str = "halo2";
const MENU: &str = "mainmenu.map";

/// What the main menu of a disc calls its levels.
#[derive(Default)]
pub(super) struct LevelCards {
    /// Which of the discs that were opened.
    of: u32,
    levels: Option<Vec<CampaignLevel>>,
    /// Those a match is played on.
    matches: Option<Vec<MpLevel>>,
    /// Their pictures, by the bitmap, once each was read.
    pictures: HashMap<u32, Option<Arc<Picture>>>,
    /// The reads of the menu that wait for its bytes.
    waits: Waits,
}

impl LevelCards {
    fn named(&self, stem: &str) -> Option<&CampaignLevel> {
        self.levels.iter().flatten().find(|l| l.stem().is_some_and(|s| s.eq_ignore_ascii_case(stem)))
    }

    fn match_named(&self, stem: &str) -> Option<&MpLevel> {
        self.matches.iter().flatten().find(|l| l.stem().is_some_and(|s| s.eq_ignore_ascii_case(stem)))
    }

    /// What the lists call the level of the map file `stem`, and what they say
    /// of it: the campaign's first, as `map_cards::cards_from` has them.
    pub(super) fn listed(&self, stem: &str) -> Option<(&str, &str)> {
        let campaign = self.named(stem).map(|l| (&l.name[..], &l.description[..]));
        let found = campaign.or_else(|| self.match_named(stem).map(|l| (&l.name[..], &l.description[..])));
        found.filter(|(name, _)| !name.is_empty())
    }
}

/// What the levels are read from: the disc, and whether its names are in.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelsFrom(u32, bool);

/// The main menu of the files `bytes` are of, whether a map of them is open
/// or not.
pub(super) fn menu(bytes: &DiscBytes) -> Got<Map<hostfs::portable::File>> {
    let name = bytes.named(MENU).ok_or("the disc has no mainmenu.map")?;
    let files = Files::new().with_disc(bytes).map_err(|e| e.to_string())?;
    let file = files.scoped(|| hostfs::portable::File::open(maps_path(name))).map_err(|e| e.to_string())?;
    Map::from_reader(file).map_err(|e| e.to_string())
}

/// A level's picture, which the menu's map holds as it is shown.
pub(super) fn level_picture<R: Read + Seek>(map: &mut Map<R>, bitmap: u32) -> Got<Option<Arc<Picture>>> {
    let bitmap = tags::rgba_bitmap::Template::read(map, map::TagId(bitmap)).map_err(|e| e.to_string())?;
    let (w, h) = bitmap.size();
    let rgba = bitmap.rgba(map).map_err(|e| e.to_string())?;
    Ok(picture(w.into(), h.into(), rgba))
}

/// The name of a map's file without its ending, as a mission has it.
fn stem(map: &DiscMap) -> String {
    map.stem().to_ascii_lowercase()
}

impl App {
    /// The campaign levels of the disc.
    fn campaign_maps(&self) -> impl Iterator<Item = &DiscMap> {
        self.start.disc.iter().flat_map(|disc| &disc.maps).filter(|m| m.kind == "campaign")
    }

    /// The disc's main menu, and what is read of its levels is this disc's.
    fn cards_of_disc(&mut self) -> Option<DiscBytes> {
        if self.level_cards.of != self.start.discs {
            self.level_cards = LevelCards { of: self.start.discs, ..LevelCards::default() };
        }
        self.start.menu.clone()
    }

    fn read_menu<T>(&self, bytes: &DiscBytes, what: super::art_reads::Place, job: impl FnOnce() -> Got<T>) -> Got<T> {
        Disc::of(bytes.clone(), self.level_cards.waits.clone()).read(what, job)
    }

    /// Read what the disc calls its levels, which every list of them and the
    /// open one's tab go by. Once a frame.
    pub(crate) fn read_level_names(&mut self) {
        let Some(bytes) = self.cards_of_disc().filter(|bytes| bytes.has(MENU)) else { return };
        self.read_campaign_names(&bytes);
        self.read_match_names(&bytes);
    }

    /// Read the first of the pictures `wanted` that is still missing.
    fn read_level_picture(&mut self, bytes: &DiscBytes, wanted: &[u32]) {
        let Some(id) = wanted.iter().copied().find(|id| !self.level_cards.pictures.contains_key(id)) else { return };
        let got = self.read_menu(bytes, ("level picture", u64::from(id)), || level_picture(&mut menu(bytes)?, id));
        if !got.as_ref().is_err_and(|why| is_reading(why)) {
            self.level_cards.pictures.insert(id, got.ok().flatten());
            crate::perf::keep_drawing("level pictures");
        }
    }

    fn read_campaign_names(&mut self, bytes: &DiscBytes) {
        if self.level_cards.levels.is_some() {
            return;
        }
        let read = || ui_levels::read_campaign(&mut menu(bytes)?).map_err(|e| e.to_string());
        match self.read_menu(bytes, ("campaign levels", 0), read) {
            Err(why) if is_reading(&why) => {}
            Ok(levels) => {
                self.level_cards.levels = Some(levels);
                crate::perf::keep_drawing("level names");
            }
            // The levels go by the names of their files.
            Err(why) => {
                self.level_cards.levels = Some(Vec::new());
                self.info(format!("the names of the campaign's levels: {why}"));
            }
        }
    }

    fn read_match_names(&mut self, bytes: &DiscBytes) {
        if self.level_cards.matches.is_some() {
            return;
        }
        let read = || ui_levels::read_mp(&mut menu(bytes)?).map_err(|e| e.to_string());
        match self.read_menu(bytes, ("match levels", 0), read) {
            Err(why) if is_reading(&why) => {}
            Ok(levels) => {
                self.playlist_levels(&levels);
                self.level_cards.matches = Some(levels);
                crate::perf::keep_drawing("level names");
            }
            Err(why) => {
                self.level_cards.matches = Some(Vec::new());
                self.info(format!("the names of the multiplayer levels: {why}"));
            }
        }
    }

    /// Read what is still missing of the levels' names and pictures.
    fn read_level_cards(&mut self) {
        let Some(bytes) = self.cards_of_disc() else { return };
        self.read_campaign_names(&bytes);
        let Some(levels) = &self.level_cards.levels else { return };
        let wanted: Vec<u32> = levels.iter().filter_map(|l| l.picture).collect();
        self.read_level_picture(&bytes, &wanted);
    }

    /// Read what is still missing of the levels a match is played on: their
    /// names, which an old playlist goes by, then their pictures.
    pub(crate) fn read_match_levels(&mut self) {
        let Some(bytes) = self.cards_of_disc() else { return };
        self.read_match_names(&bytes);
        let Some(levels) = &self.level_cards.matches else { return };
        let wanted: Vec<u32> = levels.iter().filter_map(|l| l.picture).collect();
        self.read_level_picture(&bytes, &wanted);
    }

    /// The picture of the level with map id `map`, once it is read.
    pub(crate) fn match_level_picture(&self, map: u32) -> Option<Arc<Picture>> {
        let level = self.level_cards.matches.iter().flatten().find(|l| l.id == map)?;
        self.level_cards.pictures.get(&level.picture?)?.clone()
    }

    /// What [`Self::campaign_levels`] reads now: they are read again when it
    /// is another.
    pub(crate) fn campaign_levels_from(&mut self) -> LevelsFrom {
        self.read_level_cards();
        LevelsFrom(self.start.discs, self.level_cards.levels.is_some())
    }

    /// The levels a mission may be: the campaign's own on the disc.
    pub fn campaign_levels(&self) -> Vec<Pickable> {
        let of = |m: &DiscMap| {
            let map = stem(m);
            Pickable { game: HALO2.to_owned(), name: self.name_of_map(&map), map, state: LevelState::Ready }
        };
        let mut levels: Vec<Pickable> = self.campaign_maps().map(of).collect();
        // The files are numbered in the order the game plays them.
        levels.sort_by(|a, b| a.map.cmp(&b.map));
        levels.dedup_by(|a, b| a.map == b.map);
        levels
    }

    /// The picture of level `map` of `game`, once it is read.
    pub fn campaign_level_picture(&self, game: &str, map: &str) -> Option<Arc<Picture>> {
        let level = self.level_cards.named(map).filter(|_| game == HALO2)?;
        self.level_cards.pictures.get(&level.picture?)?.clone()
    }

    /// Mission level `map` is the open map.
    pub fn campaign_mission_open(&self, map: &str) -> bool {
        self.loaded_map().is_some_and(|m| m.eq_ignore_ascii_case(map))
    }

    /// Why a mission whose level is open cannot start.
    pub(crate) fn campaign_start_off(&self) -> Option<&'static str> {
        Some(NO_GAME)
    }

    /// Open the level of mission `n` of the open campaign.
    pub fn campaign_play(&mut self, n: usize) -> Result<Played, String> {
        let mission = self.game_setup.campaign.missions.get(n).cloned().ok_or_else(|| format!("no mission {n}"))?;
        if self.campaign_mission_open(&mission.map) {
            return Err(NO_GAME.to_owned());
        }
        if self.start.reading.is_some() {
            return Err("Something is being read".to_owned());
        }
        let game = mission.game.as_deref().unwrap_or(HALO2);
        let found = self.campaign_maps().find(|m| game == HALO2 && stem(m).eq_ignore_ascii_case(&mission.map)).map(|m| m.path.clone());
        let path = found.ok_or_else(|| format!("{} is not on the disc that is open", mission.map))?;
        self.start.ask(Ask::Map(path));
        Ok(Played { mission, started: false, on: None })
    }
}

/// A level on this disc that a match can be set up on.
pub(crate) struct TestLevel {
    pub map: String,
    pub name: String,
    pub current: bool,
    pub picture: Option<Arc<Picture>>,
    path: String,
}

impl TestLevel {
    pub(crate) fn open(self, app: &mut App, _actions: &mut Vec<super::Action>) {
        // The shell checks for unsaved edits before changing levels.
        app.start.ask(Ask::Map(self.path));
    }
}

impl App {
    pub(crate) fn test_levels(&mut self) -> Vec<TestLevel> {
        self.read_match_levels();
        let maps = self.start.disc.iter().flat_map(|disc| &disc.maps).filter(|m| m.kind == "multiplayer");
        maps.map(|m| {
            let map = stem(m);
            let name = self.name_of_map(&map);
            let picture = self.test_level_picture(&map);
            let current = self.start.file.as_deref().is_some_and(|file| file.eq_ignore_ascii_case(m.file()));
            TestLevel { map, name, current, picture, path: m.path.clone() }
        }).collect()
    }

    pub(crate) fn test_level_picture(&self, map: &str) -> Option<Arc<Picture>> {
        self.level_cards.pictures.get(&self.level_cards.match_named(map)?.picture?)?.clone()
    }

    pub(crate) fn match_play_off(&self) -> Option<String> {
        self.in_game_off(super::Doc::Rules).as_deref().map(str::to_owned)
    }

    pub(crate) fn match_forge_action() -> Option<super::Action> {
        Some(super::Action::OpenForge)
    }

    pub(crate) fn match_forge_off(&self) -> Option<&'static str> {
        self.forge_off()
    }

    pub(crate) fn test_level_off(&self) -> Option<&'static str> {
        self.start.reading.is_some().then_some("The disc is being read")
    }
}

/// The browser has room for one level. Reuse its World picture and its
/// ongoing reads, with a match camera and light for this frame alone.
#[derive(Default)]
pub(crate) struct MatchView;

impl MatchView {
    pub(crate) fn close(&mut self, _gpu: &mut crate::viewport::Gpu<'_>) {
        // The World owns the texture and closes it with the level.
    }

    pub(crate) fn draw(
        &mut self,
        app: &mut App,
        studio: &mut crate::ui::Studio,
        gpu: &mut crate::viewport::Gpu<'_>,
        camera: scenario_edit::geometry::Camera,
        size: [u32; 2],
        hour: Option<i32>,
    ) -> Option<dear_imgui_rs::TextureId> {
        use crate::app::environment;
        use crate::viewport::edit_picture::Land;
        use scenario_edit::render::DayLight;

        let now = timeline::host_clock::Instant::now();
        let day = match hour {
            None => environment::picture_light(app, now),
            Some(h) => environment::tag_sun(app).and_then(|(tag, _)| {
                let at = environment::SunAt::Hour((h % 24) as f32);
                let world = environment::world(app);
                let night = native_render::day_cycle::night();
                environment::preview(&world, &night, tag, at, 1.0, None)
                    .map(|p| DayLight { to_light: p.to_light, light: p.light, tag_to_sun: p.tag, ambient: p.ambient, sky: p.sky })
            }),
        };
        let dug = std::mem::take(&mut app.terrain.undrawn);
        let land = Land {
            framed: true,
            art: app.read_level_art(gpu.ctx),
            objects: app.read_level_objects(gpu.ctx),
            scenery: app.read_level_scenery(gpu.ctx),
            lit: true,
            evolve: false,
            dug: &dug,
            worn: app.pairing.environment.own.dressing(),
            air: app.level_haze(),
            clouds: None,
            sky_lights_mist: false,
            day,
        };
        studio.picture.draw(gpu, &app.desk(), app.level, &land, &camera, size)
    }

    /// The browser's shared World target only holds the current frame.
    pub(crate) fn stills(
        &mut self,
        _app: &App,
        _gpu: &mut crate::viewport::Gpu<'_>,
        _camera: scenario_edit::geometry::Camera,
        _size: [u32; 2],
    ) -> [Option<dear_imgui_rs::TextureId>; 4] {
        [None; 4]
    }
}

impl App {
    pub(crate) fn show_mission_level(&mut self, map: &str, _actions: &mut Vec<super::Action>) {
        let path = self.campaign_maps().find(|m| stem(m).eq_ignore_ascii_case(map)).map(|m| m.path.clone());
        if let Some(path) = path {
            self.start.ask(Ask::Map(path));
        } else {
            self.info("The level is no longer available. Open its disc to try again.");
        }
    }
}

impl App {
    /// The same linear tints as game-core::skulls_model in the desktop loader.
    pub(crate) fn skull_tint(tier: content::skull_about::SkullTier) -> [f32; 3] {
        match tier {
            content::skull_about::SkullTier::Gold => [1.0, 0.85, 0.42],
            content::skull_about::SkullTier::Silver => [0.82, 0.86, 0.93],
        }
    }

    /// The browser reads the campaign weapon through the same demand-paged
    /// disc as its object viewer. Again retries the read as pages arrive.
    pub(crate) fn read_skull(&self) -> Got<impl FnOnce() -> Got<crate::ui::kit::skull_art::Model> + 'static> {
        use crate::ui::kit::skull_art::Model;
        use native_render::showcase::{Axis, Orientation};
        use native_render::showcase_gpu::ShowcaseMesh;
        use scenario_edit::geometry::SHARED_CACHES;
        use scenario_edit::native_view::preview;
        let bytes = self.start.bytes.clone().ok_or("No campaign disc")?;
        let mut campaign: Vec<String> = self.campaign_maps().map(|m| m.file().to_owned()).collect();
        campaign.sort_by_key(|name| !name.eq_ignore_ascii_case("01b_spacestation.map"));
        Ok(move || {
            for file in campaign {
                let Some(name) = bytes.named(&file) else { continue };
                let reader = hostfs::portable::File::open(maps_path(name)).map_err(|e| e.to_string())?;
                let mut map = Map::from_reader(reader).map_err(|e| e.to_string())?;
                let tags = [r"objects\weapons\multiplayer\ball\head_sp", r"objects\weapons\multiplayer\ball\head"];
                let Some(id) = tags.iter().find_map(|tag| map.tags().iter()
                    .find(|t| t.group == map::FourCC(*b"weap") && t.name.as_deref() == Some(*tag)).map(|t| t.id)) else { continue };
                let mut files = assets::ResourceFiles::new();
                let shared = SHARED_CACHES.iter().map(|(which, stem)| (*which, format!("{stem}.map")));
                for (which, path) in std::iter::once((map::ResourceFile::Local, name.to_owned())).chain(shared) {
                    let Some(path) = bytes.named(&path) else { continue };
                    let file = hostfs::portable::File::open(maps_path(path)).map_err(|e| e.to_string())?;
                    let len = file.metadata().map_err(|e| e.to_string())?.len();
                    files.set_reader(which, file, 0, len);
                }
                let ctx = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
                let object = preview::object(&mut map, &ctx, &mut files, id, None)?.model;
                let mesh = ShowcaseMesh::from_model(&object.model).ok_or("No visible skull model")?;
                let bases = object.base_materials().filter_map(|id| Some((id, object.base_map(id)?.clone()))).collect();
                // game-core::skulls_model::gpu::MODEL_ORIENTATION. The browser
                // has the renderer but does not link the game's native loader.
                let front = Orientation { forward: Axis::PosY, up: Axis::NegZ, yaw: 37.0, pitch: 41.2, roll: 8.6 };
                return Ok(Model { mesh: mesh.oriented(&front), bases });
            }
            Err("No campaign skull on this disc".to_owned())
        })
    }
}
