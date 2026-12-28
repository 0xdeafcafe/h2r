//! The 3D scene switch of a retail screen's picture
//! (docs/apps/studio/main-menu.md, "The 3D scene"): the menu scenario
//! drawn behind the shell at a tick of its flythrough, and the screen's
//! model scenes in their viewports. [`super::scene_stage`] draws them;
//! this keeps what is wanted and what came of it.
//!
//! Pictures arrive one at a time ([`App::menu_scene_step`]), so the window
//! keeps answering; the last backdrop stays until the next one is drawn.

use std::collections::HashMap;
#[cfg(feature = "native")]
use std::time::{Duration, Instant};

use crate::app::screen_kit::ui_kit::preview::Image;
use crate::app::screen_kit::ui_kit::preview::scene::{ModelPicture, ScenePictures};
use serde_json::{Value, json};

use super::menu::Scene;
use super::scene_stage::{Stage, Subject};
use super::UiScreens;
use crate::App;

/// How long a call that waits sleeps between two looks at the load.
#[cfg(feature = "native")]
const LOAD_STEP: Duration = Duration::from_millis(20);

/// How long a call waits for the 3D parts before it answers without them:
/// nothing else in ick moves meanwhile.
#[cfg(feature = "native")]
const ANSWER: Duration = Duration::from_secs(6);

/// What a step left to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing: every picture wanted is drawn or said why not.
    Done,
    /// The menu scenario is loading.
    Loading,
    /// More frames.
    Drawing,
}

/// The switch and the pictures.
#[derive(Default)]
pub struct SceneView {
    /// Draw the 3D parts. Off, they are not loaded.
    pub on: bool,
    /// The flythrough's tick.
    tick: u32,
    /// Its length, once loaded.
    ticks: Option<u32>,
    stage: Option<Result<Box<Stage>, String>>,
    backdrop: Option<Image>,
    /// The tick the backdrop was last drawn at, and why it was not.
    backdrop_at: Option<(u32, Option<String>)>,
    /// Each model scene drawn, or why not.
    models: Vec<(Scene, Result<Image, String>)>,
    /// Model scenes the user showed or hid, by screen tag and index.
    picked: HashMap<(String, usize), bool>,
}

/// An object name without the letter that tells the alternatives of one
/// place apart: `ui_player1c` and `ui_player1d` are `ui_player1`.
fn place(name: &str) -> &str {
    match name.strip_suffix(|c: char| c.is_ascii_lowercase()) {
        Some(stem) if stem.ends_with(|c: char| c.is_ascii_digit()) => stem,
        _ => name,
    }
}

/// Whether `a` and `b` are alternatives of one place: the same viewport
/// and objects that differ in their letter only. The menu keeps a
/// Spartan and an Elite for each player and its code shows one.
fn alternatives(a: &Scene, b: &Scene) -> bool {
    a.pane == b.pane
        && a.viewport == b.viewport
        && !a.objects.is_empty()
        && a.objects.iter().map(|n| place(n)).eq(b.objects.iter().map(|n| place(n)))
}

/// Whether scene `i` of `scenes` shows when nobody chose: the first of
/// each set of alternatives.
fn shown_first(scenes: &[Scene], i: usize) -> bool {
    !scenes[..i].iter().any(|s| alternatives(s, &scenes[i]))
}

/// Tick `tick` as minutes and seconds, 30 ticks a second.
pub fn clock(tick: u32) -> String {
    format!("{}:{:02}", tick / 1800, tick / 30 % 60)
}

impl SceneView {
    /// Turns the 3D scene on or off. Off lets the scenario, its device
    /// and the pictures go.
    pub fn set_on(&mut self, on: bool) {
        if on != self.on {
            self.on = on;
            self.new_disc();
        }
    }

    /// Lets go of what was drawn from the last disc.
    pub(super) fn new_disc(&mut self) {
        self.stage = None;
        self.ticks = None;
        self.backdrop = None;
        self.backdrop_at = None;
        self.models.clear();
    }

    pub fn tick(&self) -> u32 {
        self.tick
    }

    /// The flythrough's length in ticks, once it is read.
    pub fn ticks(&self) -> Option<u32> {
        self.ticks
    }

    pub fn set_tick(&mut self, tick: u32) {
        self.tick = self.ticks.map_or(tick, |end| tick.min(end));
    }

    /// Why nothing 3D draws: the scenario did not load.
    pub fn error(&self) -> Option<&str> {
        match &self.stage {
            Some(Err(why)) => Some(why),
            _ => None,
        }
    }

    pub fn backdrop(&self) -> Option<&Image> {
        self.backdrop.as_ref()
    }

    /// Why the backdrop did not draw.
    pub fn backdrop_error(&self) -> Option<&str> {
        self.backdrop_at.as_ref()?.1.as_deref()
    }

    fn model(&self, scene: &Scene) -> Option<&Result<Image, String>> {
        self.models.iter().find(|(s, _)| s == scene).map(|(_, r)| r)
    }

    /// Whether `scene` has a picture.
    pub fn drawn(&self, scene: &Scene) -> bool {
        self.model(scene).is_some_and(Result::is_ok)
    }

    /// Why `scene` did not draw.
    pub fn model_error(&self, scene: &Scene) -> Option<&str> {
        self.model(scene)?.as_ref().err().map(String::as_str)
    }

    /// Whether scene `i` of `scenes`, screen `tag`'s, is shown.
    pub fn shown(&self, tag: &str, scenes: &[Scene], i: usize) -> bool {
        let key = (tag.to_ascii_lowercase(), scenes[i].index);
        self.picked.get(&key).copied().unwrap_or_else(|| shown_first(scenes, i))
    }

    /// The next picture wanted of `scenes`, the ones shown.
    fn next(&self, scenes: &[Scene]) -> Option<Subject> {
        if self.backdrop_at.as_ref().is_none_or(|(t, _)| *t != self.tick) {
            return Some(Subject::Backdrop(self.tick));
        }
        scenes.iter().find(|s| self.model(s).is_none()).map(|s| Subject::Model(s.clone()))
    }

    /// One frame towards the pictures of `scenes`; true when the screen's
    /// picture changed.
    fn step(&mut self, scenes: &[Scene]) -> (Step, bool) {
        let Some(Ok(stage)) = &mut self.stage else { return (Step::Done, false) };
        match stage.poll() {
            Ok(true) => {}
            Ok(false) => return (Step::Loading, false),
            Err(why) => {
                self.stage = Some(Err(why));
                return (Step::Done, false);
            }
        }
        if self.ticks.is_none() {
            self.ticks = stage.length();
            self.set_tick(self.tick);
        }
        let Some(subject) = self.next(scenes) else { return (Step::Done, false) };
        let Some(Ok(stage)) = &mut self.stage else { return (Step::Done, false) };
        let drawn = match stage.step(&subject) {
            Ok(None) => return (Step::Drawing, false),
            Ok(Some(image)) => Ok(image),
            Err(why) => Err(why),
        };
        match subject {
            Subject::Backdrop(tick) => {
                self.backdrop_at = Some((tick, drawn.as_ref().err().cloned()));
                self.backdrop = drawn.ok();
            }
            Subject::Model(scene) => self.models.push((scene, drawn)),
        }
        (Step::Drawing, true)
    }
}

impl UiScreens {
    /// The model scenes of the pane the picture draws that are shown.
    pub fn scenes_shown(&mut self) -> Vec<Scene> {
        let Some(extras) = self.menu_extras().cloned() else { return Vec::new() };
        let scenes: Vec<Scene> = extras.shown_scenes().cloned().collect();
        (0..scenes.len()).filter(|i| self.scene.shown(&extras.tag, &scenes, *i)).map(|i| scenes[i].clone()).collect()
    }

    /// Shows or hides model scene `index` of the screen shown.
    pub fn show_scene(&mut self, index: usize, shown: bool) {
        let Some(tag) = self.menu_extras().map(|e| e.tag.to_ascii_lowercase()) else { return };
        self.scene.picked.insert((tag, index), shown);
        self.redraw();
    }

    /// Whether the 3D scene is on and the screen shown is one it is under:
    /// a retail screen of the menu's.
    pub fn has_scene(&mut self) -> bool {
        self.scene.on && self.menu_extras().is_some_and(|e| !e.in_game)
    }

    /// The 3D pictures the retail screen's picture is drawn with; `None`
    /// while the 3D scene is off.
    pub(super) fn scene_pictures(&mut self) -> Option<ScenePictures> {
        if !self.has_scene() {
            return None;
        }
        let shown = self.scenes_shown();
        let models = shown
            .iter()
            .filter_map(|s| {
                let image = self.scene.model(s)?.as_ref().ok()?.clone();
                Some(ModelPicture { at: [s.viewport[1], s.viewport[0]], bias: s.bias, image })
            })
            .collect();
        Some(ScenePictures { ground: self.scene.backdrop.clone(), models })
    }

    /// Turns the 3D scene on or off and draws the picture again.
    pub fn set_scene_on(&mut self, on: bool) {
        self.scene.set_on(on);
        self.redraw();
    }

    /// What `menu.scene` answers about the 3D scene of the screen shown.
    pub fn scene_json(&mut self) -> Value {
        let extras = self.menu_extras().cloned().unwrap_or_default();
        let scenes: Vec<Scene> = extras.shown_scenes().cloned().collect();
        let view = &mut self.scene;
        let tick = view.tick;
        let (camera, gaps, missing): (Option<[[f32; 3]; 2]>, Vec<String>, Vec<Vec<String>>) = match &mut view.stage {
            Some(Ok(stage)) => (stage.camera(tick), stage.gaps(), scenes.iter().map(|s| stage.missing(s)).collect()),
            _ => (None, Vec::new(), vec![Vec::new(); scenes.len()]),
        };
        let models: Vec<Value> = scenes
            .iter()
            .enumerate()
            .map(|(i, s)| {
                json!({
                    "index": s.index,
                    "objects": s.objects,
                    "missing": missing[i],
                    "shown": view.shown(&extras.tag, &scenes, i),
                    "drawn": view.drawn(s),
                    "why": view.model_error(s),
                })
            })
            .collect();
        json!({
            "on": view.on,
            "error": view.error(),
            "tick": tick,
            "ticks": view.ticks,
            "camera": camera.map(|[position, orientation]: [[f32; 3]; 2]| json!({
                "position": position,
                "orientation": orientation,
            })),
            "backdrop": {"drawn": view.backdrop.is_some(), "why": view.backdrop_error()},
            "models": models,
            "gaps": gaps,
        })
    }
}

impl App {
    /// One frame towards the 3D scene of the retail screen shown, its load
    /// started when it is new. Draws the screen's picture again when a
    /// part arrived.
    pub(crate) fn menu_scene_step(&mut self) -> Step {
        if !self.ui_screens.has_scene() {
            return Step::Done;
        }
        if self.ui_screens.scene.stage.is_none() {
            self.ui_screens.scene.stage = Some(Stage::start(self).map(Box::new));
        }
        let shown = self.ui_screens.scenes_shown();
        let (step, changed) = self.ui_screens.scene.step(&shown);
        if changed {
            self.ui_screens.redraw();
        }
        step
    }

    /// Whether every part of the 3D scene is drawn, or said why not. It waits
    /// for them up to [`ANSWER`]; the next call goes on from there, and so
    /// does the page while it is in front.
    #[cfg(feature = "native")]
    pub(crate) fn menu_scene_settle(&mut self) -> bool {
        let end = Instant::now() + ANSWER;
        loop {
            match self.menu_scene_step() {
                Step::Done => return true,
                _ if Instant::now() >= end => return false,
                Step::Loading => std::thread::sleep(LOAD_STEP),
                Step::Drawing => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Pick;
    use super::*;

    fn scene(index: usize, object: &str, viewport: [i16; 4]) -> Scene {
        Scene {
            pane: 0,
            index,
            objects: vec![object.to_owned()],
            secondary: Vec::new(),
            camera: [0.0; 3],
            camera_scale: [0.0; 3],
            fov: 70.0,
            viewport,
            flags: 0,
            bias: 0,
        }
    }

    const FULL: [i16; 4] = [240, -320, -240, 320];
    const HALF: [i16; 4] = [240, -320, 0, 0];

    #[test]
    fn a_places_letter_is_dropped_after_a_digit_only() {
        assert_eq!(place("ui_player1c"), "ui_player1");
        assert_eq!(place("ui_player1"), "ui_player1");
        assert_eq!(place("halo_ring"), "halo_ring");
        assert_eq!(place(""), "");
    }

    /// Of a Spartan and an Elite in one place the first shows, until the
    /// user picks the other; another viewport is another place.
    #[test]
    fn the_first_of_a_places_alternatives_shows_until_picked() {
        let scenes = [scene(0, "ui_player1", HALF), scene(1, "ui_player2", FULL), scene(2, "ui_player1b", HALF), scene(3, "ui_player1c", FULL)];
        let mut v = SceneView::default();
        let shown = |v: &SceneView| (0..4).map(|i| v.shown("Menu", &scenes, i)).collect::<Vec<_>>();
        assert_eq!(shown(&v), [true, true, false, true]);
        v.picked.insert(("menu".into(), 0), false);
        v.picked.insert(("menu".into(), 2), true);
        assert_eq!(shown(&v), [false, true, true, true]);
        assert!(v.shown("other", &scenes, 0), "a pick is the screen's own");
    }

    /// The backdrop comes first and again at a new tick; each model once,
    /// drawn or not.
    #[test]
    fn the_next_picture_is_the_backdrop_then_each_model_once() {
        let scenes = [scene(0, "a", FULL), scene(1, "b", HALF)];
        let mut v = SceneView::default();
        assert_eq!(v.next(&scenes), Some(Subject::Backdrop(0)));
        v.backdrop_at = Some((0, Some("why".into())));
        assert_eq!(v.next(&scenes), Some(Subject::Model(scenes[0].clone())));
        v.models.push((scenes[0].clone(), Err("no object".into())));
        assert_eq!(v.next(&scenes), Some(Subject::Model(scenes[1].clone())));
        assert_eq!(v.next(&scenes[..1]), None);
        assert_eq!((v.drawn(&scenes[0]), v.model_error(&scenes[0])), (false, Some("no object")));
        v.set_tick(90);
        assert_eq!(v.next(&scenes[..1]), Some(Subject::Backdrop(90)));
    }

    #[test]
    fn a_tick_stays_inside_the_flythrough_once_its_length_is_read() {
        let mut v = SceneView::default();
        v.set_tick(5000);
        assert_eq!(v.tick(), 5000);
        v.ticks = Some(3000);
        v.set_tick(5000);
        assert_eq!(v.tick(), 3000);
        assert_eq!(clock(3000), "1:40");
    }

    /// On the owner's disc: the backdrop at two ticks and a screen's
    /// characters, drawn. The pictures go to `H2_SHOTS` when it is set.
    #[test]
    #[ignore = "needs the owner's disc image (H2_DISC) and a graphics adapter"]
    fn disc_the_main_menu_draws_its_scene_and_characters() {
        let iso = std::env::var_os("H2_DISC")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
        let t = crate::app::shell_tests::Temp::new("menu-scene");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(crate::app::Action::OpenSource(iso));
        assert!(app.source().is_some(), "the disc opened");
        app.sync_ui_disc();
        let settings = app
            .ui_screens
            .retail()
            .into_iter()
            .find(|t| t.ends_with("multiplayer_appearance_settings"))
            .expect("the appearance screen");
        app.ui_screens.set_scene_on(true);
        for (tag, tick) in [(super::super::menu::MAIN_MENU_TAG.to_owned(), 0), (super::super::menu::MAIN_MENU_TAG.to_owned(), 900), (settings, 900)] {
            app.ui_screens.select(Pick::retail(&tag)).unwrap();
            app.ui_screens.scene.set_tick(tick);
            while !app.menu_scene_settle() {}
            let said = app.ui_screens.scene_json();
            assert_eq!(said["error"], Value::Null, "{said}");
            assert_eq!(said["backdrop"]["drawn"], true, "{said}");
            for m in said["models"].as_array().unwrap().iter().filter(|m| m["shown"] == true) {
                assert_eq!(m["drawn"], true, "{said}");
            }
            if let Some(dir) = std::env::var_os("H2_SHOTS") {
                let stem = tag.rsplit('\\').next().unwrap();
                app.ui_screens.shot().unwrap().canvas.write_png(&std::path::Path::new(&dir).join(format!("menu-{stem}-{tick}.png"))).unwrap();
            }
        }
    }
}
