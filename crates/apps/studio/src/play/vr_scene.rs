//! VR testing on a scene chosen independently of the editor document.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use serde_json::{Value, json};

use super::{Conn, Play, Waiting, launch, stage, vr::VrOp};
use crate::App;
use crate::app::subject::STAGE_MAP;

const PREF: &str = "studio/vr-scene.json";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scene {
    #[default]
    ContentStage,
    Map(String),
}

enum ResultScene {
    Stage,
    Map(launch::PackageMap),
}

struct Preparing {
    root: PathBuf,
    source: Option<PathBuf>,
    generation: u32,
    result: Receiver<Result<ResultScene, String>>,
}

#[derive(Default)]
pub(crate) struct State {
    root: Option<PathBuf>,
    chosen: Scene,
    preparing: Option<Preparing>,
    enable_at: Option<u32>,
    pub(crate) failure: Option<String>,
}

impl State {
    pub(crate) fn chosen(&mut self, root: &Path) -> &Scene {
        if self.root.as_deref() != Some(root) {
            self.root = Some(root.to_owned());
            self.chosen = read(root).unwrap_or_default();
        }
        &self.chosen
    }

    pub(crate) fn choose(&mut self, root: &Path, scene: Scene) -> Result<(), String> {
        self.chosen(root);
        self.chosen = scene;
        let value = match &self.chosen {
            Scene::ContentStage => json!({"scene": "stage"}),
            Scene::Map(map) => json!({"scene": "map", "name": map}),
        };
        let bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        content::store::write_atomic(&root.join(PREF), &bytes)
            .map_err(|e| format!("Could not remember the VR test scene: {e}"))
    }

    pub(crate) fn preparing(&self) -> bool {
        self.preparing.is_some()
    }

    pub(crate) fn starting(&self) -> bool {
        self.enable_at.is_some()
    }
}

fn read(root: &Path) -> Option<Scene> {
    let value: Value = serde_json::from_slice(&std::fs::read(root.join(PREF)).ok()?).ok()?;
    match value["scene"].as_str()? {
        "stage" => Some(Scene::ContentStage),
        "map" => Some(Scene::Map(value["name"].as_str()?.to_owned())),
        _ => None,
    }
}

fn source_identity(app: &App) -> Option<PathBuf> {
    app.source().map(|source| source.path().to_owned())
}

fn build_stage(roots: &::workspace::project::Roots) -> Result<ResultScene, String> {
    use ::workspace::{project, project_build, stage::project_kit};

    let installed = content::store::maps_dir(&roots.data).join(STAGE_MAP);
    if installed.join(content::manifest::MANIFEST_FILE).is_file() {
        return Ok(ResultScene::Stage);
    }
    let file = project::load(roots, STAGE_MAP).map_err(|e| e.to_string())?;
    let tools = project_build::Tools {
        kits: project_kit::KITS,
        keep: project_kit::KEEP,
    };
    let built = project_build::build(roots, &file, &tools).map_err(|e| e.to_string())?;
    project_build::write(roots, &built).map_err(|e| e.to_string())?;
    Ok(ResultScene::Stage)
}

fn write_scene(
    source: scenario_edit::MapSource,
    scene: &str,
    disc: &Path,
    root: &Path,
) -> Result<ResultScene, String> {
    let mut copy = launch::PackageMap::new(scene).map_err(|e| e.to_string())?;
    let mut session = scenario_edit::Session::new();
    session.set_data_root(root);
    session.build_scenes = false;
    session
        .open_named(source, scene)
        .map_err(|e| format!("Open {scene}: {e}"))?;
    copy.level = launch::write_launch_copy(&session, disc, root, copy.dir(), None)?;
    ::workspace::serve::mark_preview_map(copy.dir(), &copy.level)
        .map_err(|e| format!("Marking the VR map copy: {e}"))?;
    Ok(ResultScene::Map(copy))
}

impl Play {
    pub(super) fn start_vr_scene(&mut self, app: &mut App, scene: Scene) {
        self.vr_scene.failure = None;
        if let Err(why) = self.prepare_vr_scene(app, scene) {
            self.fail_vr_scene(app, why);
        }
    }

    fn prepare_vr_scene(&mut self, app: &mut App, scene: Scene) -> Result<(), String> {
        if self.vr_scene.preparing() || self.vr_scene.starting() {
            return Err("A VR test is already starting".into());
        }
        app.pairing
            .resolver
            .may_launch()
            .map_err(|e| e.to_string())?;
        if let Scene::Map(map) = &scene
            && app
                .session
                .map_name()
                .is_some_and(|open| open.eq_ignore_ascii_case(map))
        {
            // Same map: keep the normal document launch so its edited
            // geometry, tags, and placements remain attached to the test.
            let held = std::mem::take(&mut app.pairing.hold_next);
            let result = self.start_own(app);
            app.pairing.hold_next = held;
            result?;
            self.vr_scene.enable_at = Some(self.launches);
            return Ok(());
        }
        let before = stage::Preflight::here(app, &self.h2_path);
        if scene == Scene::ContentStage {
            before.check().map_err(|r| r.why())?;
        }
        let disc = before.disc.ok_or_else(|| stage::Refusal::NoDisc.why())?;
        if before.image.is_none() {
            return Err(stage::Refusal::NoImage.why());
        }
        let root = before.data;
        let build: Box<dyn FnOnce() -> Result<ResultScene, String> + Send> = match scene {
            Scene::ContentStage => {
                let roots = app.project_roots();
                Box::new(move || build_stage(&roots))
            }
            Scene::Map(map) => {
                let present = app.halo2_map_entries().iter().any(|entry| {
                    use editor_core::map_groups::MapGroup;
                    entry.group != MapGroup::SharedAndMenu && entry.stem.eq_ignore_ascii_case(&map)
                });
                if !present {
                    return Err(format!("Open a Halo 2 source that contains {map}"));
                }
                let source = app
                    .source()
                    .ok_or("Open a Halo 2 source to use this scene")?;
                let (path, region) = source
                    .location(&map)
                    .map_err(|e| format!("Open {map}: {e}"))?;
                let source = scenario_edit::MapSource::region(path, region);
                let data = root.clone();
                Box::new(move || write_scene(source, &map, &disc, &data))
            }
        };
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("studio-vr-scene".into())
            .spawn(move || {
                let _ = tx.send(build());
            })
            .map_err(|e| format!("Could not prepare the VR test: {e}"))?;
        self.vr_scene.preparing = Some(Preparing {
            root,
            source: source_identity(app),
            generation: self.launches,
            result: rx,
        });
        Ok(())
    }

    fn fail_vr_scene(&mut self, app: &mut App, why: String) {
        app.error(format!("VR test: {why}"));
        self.vr_scene.failure = Some(why);
    }

    pub(super) fn poll_vr_scene(&mut self, app: &mut App) {
        if let Some(pending) = &self.vr_scene.preparing {
            if pending.root != app.data_root()
                || pending.source != source_identity(app)
                || pending.generation != self.launches
            {
                self.vr_scene.preparing = None;
            } else {
                let result = match pending.result.try_recv() {
                    Ok(result) => Some(result),
                    Err(TryRecvError::Disconnected) => {
                        Some(Err("Scene preparation stopped".into()))
                    }
                    Err(TryRecvError::Empty) => None,
                };
                if let Some(result) = result {
                    self.vr_scene.preparing = None;
                    match result.and_then(|scene| self.launch_vr_scene(app, scene)) {
                        Ok(()) => self.vr_scene.enable_at = Some(self.launches),
                        Err(why) => self.fail_vr_scene(app, why),
                    }
                }
            }
        }
        let Some(generation) = self.vr_scene.enable_at else {
            return;
        };
        if self.launches != generation || self.child.is_none() {
            self.vr_scene.enable_at = None;
        } else if let Conn::Lost(why) = &self.conn {
            let why = why.clone();
            self.vr_scene.enable_at = None;
            self.fail_vr_scene(app, why);
        } else if self.is_paired() && self.methods.is_some() && self.waiting == Waiting::Idle {
            self.vr_scene.enable_at = None;
            self.vr_request(app, VrOp::Enable { lan: false });
        }
    }

    fn launch_vr_scene(&mut self, app: &mut App, scene: ResultScene) -> Result<(), String> {
        let (mut launch, preview) = match scene {
            ResultScene::Stage => (self.stage_launch(app)?, None),
            ResultScene::Map(copy) => {
                let before = stage::Preflight::here(app, &self.h2_path);
                let mut launch = self.unbound_launch(before, copy.level.clone())?;
                launch.map_dir = Some(copy.dir().to_owned());
                (launch, Some(copy))
            }
        };
        launch.size = self.world_size;
        self.run_preview(app, launch, preview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn increments_do_not_leak_the_selected_scene_between_data_roots() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut state = State::default();
        let lockout = Scene::Map("lockout".into());
        assert_eq!(state.chosen(a.path()), &Scene::ContentStage);
        state.choose(a.path(), lockout.clone()).unwrap();
        assert_eq!(state.chosen(b.path()), &Scene::ContentStage);
        assert_eq!(state.chosen(a.path()), &lockout);
        assert_eq!(State::default().chosen(a.path()), &lockout);
    }
}
