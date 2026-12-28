//! The levels a campaign's missions are played in, from every source
//! Studio has, and Play. The browser's are `app/browser/campaign_levels.rs`:
//! it has one disc and no game.

use std::path::PathBuf;

use super::campaign::{IMPORTING, LevelState, Pickable, Played};
use crate::app::{Action, App};

/// What the levels are read from: the sources opened by hand, the content
/// scan (a new scan is a new `Found`, so its address keys it), and whether
/// an import is running.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelsFrom(Option<PathBuf>, Option<PathBuf>, usize, bool);

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What [`Self::campaign_levels`] reads now: they are read again when it
    /// is another.
    pub(crate) fn campaign_levels_from(&mut self) -> LevelsFrom {
        LevelsFrom(
            self.source().map(|s| s.path().to_path_buf()),
            self.halo1_source().map(|s| s.path().to_path_buf()),
            self.content().map_or(0, |f| std::ptr::from_ref(f) as usize),
            self.content_progress().is_some(),
        )
    }

    /// Why a mission whose level is open cannot start.
    pub(crate) fn campaign_start_off(&self) -> Option<&'static str> {
        None
    }

    /// Mission level `map` is the open document, so its play button asks
    /// the game to start it rather than opening it.
    pub fn campaign_mission_open(&self, map: &str) -> bool {
        self.session.map_name().is_some_and(|m| m.eq_ignore_ascii_case(map))
            || self.loaded_halo1().is_some_and(|m| m.eq_ignore_ascii_case(map))
    }

    /// The picture of level `map` of `game`, once it is read: from its
    /// source's own files, else the open Halo 2 source's card.
    pub fn campaign_level_picture(&self, game: &str, map: &str) -> Option<std::sync::Arc<crate::app::map_pack::Picture>> {
        let found: &[level_sources::Found] = self.content().map_or(&[], |f| &f.levels);
        found
            .iter()
            .filter(|f| f.game == game)
            .find_map(|f| self.level_picture(&f.path, map))
            .or_else(|| self.halo2_card(map).filter(|_| game == "halo2")?.picture.as_ref())
            .cloned()
    }

    /// The levels a mission may be: every campaign level of Halo 1, 2 or
    /// 3 in the catalogue a level opens from (`level_catalog`, what Open
    /// level and [`Self::campaign_play`] use: the scanned folder and the
    /// disc or map opened by hand), each once, with whether it opens now
    /// or needs importing first.
    pub fn campaign_levels(&self) -> Vec<Pickable> {
        use crate::app::level_catalog::What;
        use level_sources::Mode;
        let catalog = self.level_catalog("");
        let mut out: Vec<Pickable> = Vec::new();
        for tab in catalog.tabs.iter().filter(|t| content::campaign_list::GAMES.contains(&t.key.as_str())) {
            for e in tab.groups.iter().flat_map(|g| &g.entries) {
                if e.mode != Mode::Campaign || e.stem.is_empty() {
                    continue;
                }
                // The catalogue's own reason: a source being imported, one
                // Studio cannot open, or one to import.
                let state = match &e.what {
                    What::Open(_) => LevelState::Ready,
                    What::Import { .. } | What::ImportOpen { .. } => LevelState::NeedsImport,
                    What::Locked(why) if why == IMPORTING => LevelState::Importing,
                    What::Locked(why) => LevelState::Unsupported(why.clone()),
                    What::Unsupported(_) | What::Package(_) => continue,
                };
                match out.iter_mut().find(|p| p.game == tab.key && p.map.eq_ignore_ascii_case(&e.stem)) {
                    // Its best source decides: the one nearest to opening.
                    Some(p) => {
                        if state.rank() < p.state.rank() {
                            p.state = state;
                        }
                    }
                    None => out.push(Pickable { game: tab.key.clone(), map: e.stem.clone(), name: e.title.clone(), state }),
                }
            }
        }
        out
    }

    /// Sends the open level as `mission` to the device Play goes to, which is
    /// told by name. `None` when that is this computer.
    fn mission_there(&mut self, mission: &content::campaign_list::LevelInfo) -> Option<Result<String, String>> {
        let device = self.devices.goes().device.clone()?;
        if !self.session.map_name().is_some_and(|m| m.eq_ignore_ascii_case(&mission.map)) {
            return Some(Err(format!("{} is not a Halo 2 level, and a device is sent only those", mission.name)));
        }
        let before = self.devices.mission.replace((device, Box::new(mission.clone())));
        let went = self.play_there(crate::devices::Play::Front);
        if !matches!(went, Some(Ok(_))) {
            self.devices.mission = before;
        }
        went
    }

    /// Play the open campaign from mission `n`: when its level is the open
    /// document, ask for the editor's own game on it with the mission's
    /// settings as the page has them, saved or not (`started` true), or for
    /// the game on the device Play goes to (`on`); else
    /// open the level as the Open level picker does, to be played once it
    /// is open. The page's button says which: Open level or Start mission.
    pub fn campaign_play(&mut self, n: usize) -> Result<Played, String> {
        use crate::app::level_catalog::{OpenWith, What};
        let mission = self.game_setup.campaign.missions.get(n).cloned().ok_or_else(|| format!("no mission {n}"))?;
        if self.campaign_mission_open(&mission.map) {
            if let Some(went) = self.mission_there(&mission) {
                return Ok(Played { mission, started: true, on: Some(went?) });
            }
            let req = crate::play::pair::Request::StartMission(Box::new(mission.clone()));
            let (Some(_), Some(link)) = (self.pairing.published.as_ref(), self.pairing.link.as_deref()) else {
                return Err("the game starts from the editor window or h2studio --serve: this editor has neither".into());
            };
            if let Some(why) = req.refusal(link) {
                return Err(why.to_string());
            }
            self.pairing.requests.push(req);
            return Ok(Played { mission, started: true, on: None });
        }
        let game = mission.game.clone().unwrap_or_else(|| "halo2".into());
        let action = {
            let catalog = self.level_catalog("");
            catalog
                .tabs
                .iter()
                .filter(|t| t.key == game)
                .flat_map(|t| &t.groups)
                .flat_map(|g| &g.entries)
                .find(|e| e.stem.eq_ignore_ascii_case(&mission.map))
                .and_then(|e| match &e.what {
                    What::Open(OpenWith::Content { kind, path, map }) => {
                        Some(Action::OpenContent { kind: *kind, path: path.clone(), map: map.clone() })
                    }
                    What::Open(OpenWith::Select(stem)) => Some(Action::SelectMap(stem.clone())),
                    What::Open(OpenWith::SelectHalo1(stem)) => Some(Action::SelectHalo1Map(stem.clone())),
                    _ => None,
                })
        };
        let action =
            action.ok_or_else(|| format!("{game} {}: no source ick can open holds it (levels.list)", mission.map))?;
        self.dispatch(action);
        Ok(Played { mission, started: false, on: None })
    }
}

/// An openable multiplayer level. Keep the catalogue's chosen source with
/// the row so the picture and the action always refer to the same disc.
pub(crate) struct TestLevel {
    pub map: String,
    pub name: String,
    pub current: bool,
    pub picture: Option<std::sync::Arc<crate::app::map_pack::Picture>>,
    open: crate::app::level_catalog::OpenWith,
}

impl TestLevel {
    pub(crate) fn open(self, _app: &mut App, actions: &mut Vec<Action>) {
        // The frame dispatches this through the usual unsaved edits check.
        actions.push(self.open.action());
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Match setup offers only Halo 2 levels that can open without an import.
    pub(crate) fn test_levels(&mut self) -> Vec<TestLevel> {
        use crate::app::level_catalog::What;
        self.level_catalog("").tabs.into_iter()
            .filter(|t| t.key == "halo2")
            .flat_map(|t| t.groups)
            .flat_map(|g| g.entries)
            .filter(|e| e.mode == level_sources::Mode::Multiplayer)
            .filter_map(|e| {
                let What::Open(open) = e.what else { return None };
                Some(TestLevel { map: e.stem, name: e.title, current: e.current, picture: e.picture.cloned(), open })
            })
            .collect()
    }

    pub(crate) fn test_level_picture(&self, map: &str) -> Option<std::sync::Arc<crate::app::map_pack::Picture>> {
        self.halo2_card(map).and_then(|c| c.picture.clone())
            .or_else(|| self.campaign_level_picture("halo2", map))
            .or_else(|| self.pack_map_named(map)?.picture.clone())
    }

    pub(crate) fn match_play_off(&self) -> Option<String> {
        (!self.session.is_open()).then(|| "Open a level first".to_owned())
    }

    pub(crate) fn match_forge_action() -> Option<Action> {
        Some(Action::OpenForge)
    }

    pub(crate) fn match_forge_off(&self) -> Option<&'static str> {
        self.test_level_off()
    }

    pub(crate) fn test_level_off(&self) -> Option<&'static str> {
        if self.forge_mode_on() {
            return Some("Leave Forge mode before opening another level");
        }
        self.loads.busy().then_some("A level is opening")
    }
}

/// A test match uses the same renderer as the World, but has its own eye
/// and clock. Neither writes to the level or to the paired game.
#[derive(Default)]
pub(crate) struct MatchView {
    open: Option<MatchLevel>,
    texture: Option<dear_imgui_wgpu::ExternalTextureId>,
    stills: [Option<MatchStill>; 4],
    still_subject: Option<(scenario_edit::geometry::Camera, u64, crate::viewport::level::Inputs)>,
    still_next: usize,
}

struct MatchStill {
    texture: wgpu::Texture,
    id: dear_imgui_wgpu::ExternalTextureId,
}

struct MatchLevel {
    key: [u64; 3],
    viewport: scenario_edit::render::Viewport,
    view: crate::viewport::level::LevelView,
    drawn: Option<(scenario_edit::geometry::Camera, [u32; 2], u64, crate::viewport::level::Inputs)>,
}

impl MatchView {
    pub(crate) fn close(&mut self, gpu: &mut crate::viewport::Gpu<'_>) {
        self.open = None;
        if let Some(texture) = self.texture.take() {
            let _ = gpu.renderer.unregister_external_texture(texture);
        }
        for still in &mut self.stills {
            if let Some(still) = still.take() {
                let _ = gpu.renderer.unregister_external_texture(still.id);
            }
        }
        self.still_subject = None;
        self.still_next = 0;
    }

    pub(crate) fn draw(
        &mut self,
        app: &mut App,
        _studio: &mut crate::ui::Studio,
        gpu: &mut crate::viewport::Gpu<'_>,
        camera: scenario_edit::geometry::Camera,
        size: [u32; 2],
        hour: Option<i32>,
    ) -> Option<dear_imgui_rs::TextureId> {
        use scenario_edit::render::{HostedBase, Viewport};
        use crate::app::environment;
        let ctx = gpu.ctx?;
        let key = [app.session.world_rev(), app.session.art_rev(), app.session.bake_rev()];
        if self.open.as_ref().is_none_or(|o| o.key != key) {
            self.close(gpu);
            if !app.session.build_scenes {
                return None;
            }
            let loads = app.session.native_world().filter(|l| !l.is_empty())?;
            let mut viewport = Viewport::new(gpu.device);
            viewport.set_overlays(false);
            viewport.set_native(gpu.device, gpu.queue, loads);
            if let Some(scene) = app.session.scene() {
                viewport.set_scene(gpu.device, gpu.queue, scene);
            }
            self.open = Some(MatchLevel { key, viewport, view: Default::default(), drawn: None });
        }
        let open = self.open.as_mut()?;
        let mut inputs = environment::level_inputs(app, timeline::host_clock::Instant::now());
        inputs.look = scenario_edit::native_view::Lighting::Game;
        if let Some(h) = hour {
            inputs.sun = level_frame::Sun::Hour((h % 24) as f32);
            inputs.lighting = native_render::Lighting::Dynamic;
        }
        let frame = (camera, size, app.session.placement_rev(), inputs);
        if open.drawn.as_ref() == Some(&frame) {
            return self.texture.map(|id| id.texture_id());
        }
        let base = open.view.draw(ctx, &app.session, &open.viewport, &Default::default(), &frame.3, &camera, size, app.session.collision())?;
        let (w, h) = base.size;
        let hosted = HostedBase { colour: &base.colour, depth: &base.depth, size: [w, h] };
        let resized = open.viewport.render_over(gpu.device, gpu.queue, &camera, size, Some(&hosted));
        let view = open.viewport.ui_view()?;
        let texture = match self.texture {
            Some(id) if resized => gpu.renderer.update_external_texture(id, view).ok().map(|()| id)?,
            Some(id) => id,
            None => gpu.renderer.register_external_texture(view).ok()?,
        };
        self.texture = Some(texture);
        if open.view.warming {
            open.drawn = None;
            crate::perf::keep_drawing("the match preview's sky and objects");
        } else {
            open.drawn = Some(frame);
        }
        Some(texture.texture_id())
    }

    /// Keep a still for midnight, dawn, noon and dusk. Both ends of the clock
    /// use midnight. Draw one per frame using the match's warmed level renderer.
    pub(crate) fn stills(
        &mut self,
        app: &App,
        gpu: &mut crate::viewport::Gpu<'_>,
        camera: scenario_edit::geometry::Camera,
        size: [u32; 2],
    ) -> [Option<dear_imgui_rs::TextureId>; 4] {
        self.draw_still(app, gpu, camera, size);
        std::array::from_fn(|i| self.stills[i].as_ref().map(|still| still.id.texture_id()))
    }

    fn draw_still(
        &mut self,
        app: &App,
        gpu: &mut crate::viewport::Gpu<'_>,
        camera: scenario_edit::geometry::Camera,
        size: [u32; 2],
    ) -> Option<()> {
        let ctx = gpu.ctx?;
        let open = self.open.as_mut()?;
        let mut inputs = open.drawn.as_ref()?.3.clone();
        inputs.sun = level_frame::Sun::Hour(0.0);
        inputs.lighting = native_render::Lighting::Dynamic;
        let subject = (camera, app.session.placement_rev(), inputs.clone());
        if self.still_subject.as_ref() != Some(&subject) {
            self.still_subject = Some(subject);
            self.still_next = 0;
        }
        let i = self.still_next;
        let hour = [0.0, 6.0, 12.0, 18.0].get(i)?;
        inputs.sun = level_frame::Sun::Hour(*hour);
        let frame = open.view.draw(ctx, &app.session, &open.viewport, &Default::default(), &inputs, &camera, size, app.session.collision())?;
        let colour = &frame.colour;
        let extent = colour.size();
        if self.stills[i].is_none() {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("match hour still"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: colour.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let id = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())).ok()?;
            self.stills[i] = Some(MatchStill { texture, id });
        }
        let still = self.stills[i].as_ref()?;
        let mut enc = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("match hour still copy"),
        });
        enc.copy_texture_to_texture(colour.as_image_copy(), still.texture.as_image_copy(), extent);
        gpu.queue.submit([enc.finish()]);
        if !open.view.warming {
            self.still_next += 1;
        }
        if self.still_next < self.stills.len() {
            crate::perf::keep_drawing("the match clock's pictures");
        }
        Some(())
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn show_mission_level(&mut self, map: &str, actions: &mut Vec<Action>) {
        use crate::app::level_catalog::What;
        let action = self.level_catalog("").tabs.into_iter().filter(|t| t.key == "halo2")
            .flat_map(|t| t.groups).flat_map(|g| g.entries)
            .find_map(|e| match e.what {
                What::Open(open) if e.stem.eq_ignore_ascii_case(map) => Some(open.action()),
                _ => None,
            });
        if let Some(action) = action {
            actions.push(action);
        } else {
            self.info("The level is no longer available. Open its disc to try again.");
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn skull_tint(tier: content::skull_about::SkullTier) -> [f32; 3] {
        match tier {
            content::skull_about::SkullTier::Gold => boot::skulls_model::GOLD_BONE,
            content::skull_about::SkullTier::Silver => boot::skulls_model::SILVER_BONE,
        }
    }

    /// Ask the game's skull loader for its campaign model from the editor's
    /// disc. Opening the files belongs to the art worker, never the frame.
    pub(crate) fn read_skull(&self) -> Result<impl FnOnce() -> Result<crate::ui::kit::skull_art::Model, String> + Send + 'static, String> {
        let sources = self.halo2_sources();
        let fallback = if sources.is_empty() { self.whole_disc() } else { None };
        Ok(move || {
            use crate::ui::kit::skull_art::Model;
            let source = sources.iter().filter_map(|path| {
                let root = crate::app::halo2_disc::shared(path).unwrap_or_else(|| path.clone());
                editor_core::MapSource::open(&root).ok()
            }).find(|s| s.map_names().iter().any(|name| boot::skulls_model::gpu::MAPS.iter().any(|m| name.eq_ignore_ascii_case(m))))
                .or(fallback).ok_or("No campaign disc")?;
            let model = boot::skulls_model::gpu::load_with(&|name| {
                let (path, region) = source.location(name).map_err(|why| why.to_string())?;
                let reader: Box<dyn map::MapReader> = Box::new(std::io::BufReader::new(hostfs::File::open(path)?));
                let map = match region {
                    Some((offset, len)) => map::Map::from_region(reader, offset, len)?,
                    None => map::Map::from_reader(reader)?,
                };
                let files = level_read::looks::files(&source, name).map_err(|why| why.to_string())?;
                Ok((map, files))
            })?;
            Ok(Model { mesh: model.mesh, bases: model.bases })
        })
    }
}
