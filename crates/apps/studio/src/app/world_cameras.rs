//! The cameras a level has of its own (docs/apps/studio/design/world.md,
//! "Camera"): the scenario's camera points that none of its cinematics goes
//! to. The World's Camera tool looks through them and moves them. The map
//! marks none of them as the one for its intro or its picture: all it holds
//! of a point is a name, a place and a turn. Studio opens a multiplayer
//! level on the first clear point (scenario_edit::session::OpeningPoses).
//!
//! The edits are the cinematics' ([`super::CinematicAction::Gesture`]), and
//! so is their history: a camera moved here is undone in either place.

use hs::cinematic::level::CameraPoint;

use super::App;
use super::cinematics::history::Kind;
use super::world_tool::WorldTool;

/// A camera point that is the level's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LevelCamera {
    /// Its place in the level's camera points.
    pub index: usize,
    /// Its name, or its number for one without.
    pub name: String,
    /// Studio shows the level from it when it is opened.
    pub opens: bool,
}

/// What is known of the level's cameras.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LevelCameras {
    pub own: Vec<LevelCamera>,
    /// How many its cinematics go to, which are theirs.
    pub cinematic: usize,
    /// Why some of a cinematic's may be among the level's own.
    pub unsure: Option<&'static str>,
    /// Why none can be shown.
    pub unread: Option<String>,
}

impl LevelCameras {
    pub(crate) fn has(&self, index: usize) -> bool {
        self.own.iter().any(|c| c.index == index)
    }
}

const READING: &str = "The level's scripts are still being read: a cinematic's cameras may be among these";
const NOT_READ: &str = "The level's scripts could not be read: a cinematic's cameras may be among these";
const SOME_NOT_READ: &str = "Some of the level's scripts could not be read: a cinematic's cameras may be among these";

/// The cameras of `points` that nothing in `used` names. The first point is
/// where a level that `opens` on it is seen from.
fn own(points: &[CameraPoint], used: &[&str], opens: bool) -> Vec<LevelCamera> {
    let free = |p: &CameraPoint| !used.iter().any(|name| name.eq_ignore_ascii_case(&p.name));
    let name = |i: usize, p: &CameraPoint| if p.name.trim().is_empty() { format!("Camera {}", i + 1) } else { p.name.clone() };
    points.iter().enumerate().filter(|(_, p)| free(p)).map(|(index, p)| LevelCamera { index, name: name(index, p), opens: opens && index == 0 }).collect()
}

impl App {
    /// The open level's cameras, once a frame while the Camera tool is in
    /// hand. A pick that is a cinematic's is let go of, and nothing is looked
    /// through with none picked.
    pub(crate) fn follow_level_cameras(&mut self) -> LevelCameras {
        let found = self.level_cameras();
        if self.cinematics.point.is_some_and(|i| !found.has(i)) {
            self.cinematics.point = None;
        }
        self.world.through &= self.cinematics.point.is_some();
        found
    }

    /// Reading Level must leave the Cinematics page's own selection alone.
    pub(crate) fn level_cameras(&mut self) -> LevelCameras {
        self.sync_cinematics();
        let opens = self.opens_on_a_camera();
        let tool = &self.cinematics;
        let mut found = LevelCameras::default();
        match &tool.level {
            None => found.unread = Some("Open a level first".to_owned()),
            Some(Err(why)) => found.unread = Some(why.clone()),
            Some(Ok(level)) => {
                // A cinematic of the package has points of its own.
                let scripts = tool.rows.iter().flatten().flatten().filter(|r| tool.authored.doc(&r.name).is_none());
                let used: Vec<&str> = scripts.flat_map(|r| r.timeline.camera_points()).collect();
                found.own = own(&level.points, &used, opens);
                found.cinematic = level.points.len() - found.own.len();
                found.unsure = if tool.reading {
                    Some(READING)
                } else if matches!(tool.rows, Some(Err(_))) {
                    Some(NOT_READ)
                } else {
                    (!tool.unread.is_empty()).then_some(SOME_NOT_READ)
                };
            }
        }
        found
    }

    /// Take the same point from the tree or the socket as from Cameras.
    pub(crate) fn pick_level_camera(&mut self, index: usize, through: bool) -> Result<(), String> {
        if !self.level_cameras().has(index) {
            return Err("Choose a camera of this level. Shot cameras belong to Cinematics.".into());
        }
        self.take_world_tool(WorldTool::Camera)?;
        self.run_cinematic(super::CinematicAction::SelectPoint(Some(index)));
        self.look_through_camera(through);
        Ok(())
    }

    /// Whether Studio opens the level on its first camera.
    #[cfg(feature = "native")]
    fn opens_on_a_camera(&mut self) -> bool {
        self.map_mode_level() == super::game_setup::OpenLevel::Multiplayer
    }

    /// The browser frames the whole level.
    #[cfg(not(feature = "native"))]
    fn opens_on_a_camera(&mut self) -> bool {
        false
    }

    /// The camera point that is picked, and its place in the level's.
    pub(crate) fn level_camera(&self) -> Option<(usize, &CameraPoint)> {
        let index = self.cinematics.point?;
        Some((index, self.cinematics.level()?.points.get(index)?))
    }

    /// Look through the camera that is picked, or at the level again.
    pub(crate) fn look_through_camera(&mut self, on: bool) {
        self.world.through = on && self.level_camera().is_some();
    }

    /// Escape with the Camera tool in hand: out of the camera, then the pick.
    /// False when the tool itself goes.
    pub(crate) fn camera_step_out(&mut self) -> bool {
        if self.world_tool() != WorldTool::Camera {
            return false;
        }
        if std::mem::take(&mut self.world.through) {
            return true;
        }
        let picked = self.cinematics.point.is_some();
        if picked {
            self.run_cinematic(super::CinematicAction::SelectPoint(None));
        }
        picked
    }

    /// Undo and Redo are the cameras' while the tool is in hand and the
    /// cinematics' newest step each way is a camera that was moved: what
    /// else was done to a cinematic is undone on its page.
    pub(super) fn cameras_take_undo(&self) -> bool {
        let moved = |redo| self.cinematics.history.next(redo).is_none_or(|kind| kind == Kind::Point);
        self.world_tool() == WorldTool::Camera && moved(false) && moved(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::cinematics::tests::{cutscene_source, own_camera_source};
    use crate::app::map_cards_tests::Temp;
    use crate::app::{Action, CinematicAction};

    fn open(map: std::path::PathBuf, t: &Temp) -> App {
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        app.take_world_tool(WorldTool::Camera).unwrap();
        app
    }

    fn point(name: &str) -> CameraPoint {
        CameraPoint { name: name.to_owned(), position: [0.0; 3], orientation: [0.0; 3] }
    }

    #[test]
    fn a_cinematics_cameras_are_left_out_and_the_first_is_where_a_level_opens() {
        let points = [point("start"), point("CAM_A"), point("")];
        let found = own(&points, &["cam_a"], true);
        let seen: Vec<_> = found.iter().map(|c| (c.index, c.name.as_str(), c.opens)).collect();
        assert_eq!(seen, [(0, "start", true), (2, "Camera 3", false)]);
        // The first is a cinematic's: the level still opens on it, so no
        // other is said to be the one.
        assert!(own(&points, &["start"], true).iter().all(|c| !c.opens));
        assert!(own(&points, &[], false).iter().all(|c| !c.opens));
    }

    #[test]
    fn a_level_has_the_cameras_its_scripts_do_not_go_to() {
        let t = Temp::new("level-cameras");
        let mut app = open(own_camera_source(&t.0), &t);
        app.cinematics.point = Some(1);
        app.world.through = true;
        let found = app.follow_level_cameras();
        assert_eq!(found.own, [LevelCamera { index: 0, name: "opens".into(), opens: true }]);
        assert_eq!((found.cinematic, found.unsure, found.unread), (1, None, None));
        assert_eq!((app.cinematics.point, app.world.through), (None, false), "a cinematic's stays with it");
    }

    #[test]
    fn with_no_script_read_every_camera_is_listed_and_it_says_so() {
        let t = Temp::new("level-cameras-unread");
        let mut app = open(cutscene_source(&t.0, false), &t);
        let found = app.follow_level_cameras();
        assert_eq!((found.own.len(), found.cinematic, found.unsure), (2, 0, Some(NOT_READ)));
    }

    #[test]
    fn escape_leaves_the_camera_then_the_pick_then_the_tool() {
        let t = Temp::new("level-cameras-escape");
        let mut app = open(own_camera_source(&t.0), &t);
        app.look_through_camera(true);
        assert!(!app.world.through, "none is picked");
        app.dispatch(Action::Cinematic(CinematicAction::SelectPoint(Some(0))));
        app.look_through_camera(true);
        assert!(app.world.through);
        app.dispatch(Action::StepOut);
        assert_eq!((app.world.through, app.cinematics.point), (false, Some(0)));
        app.dispatch(Action::StepOut);
        assert_eq!((app.cinematics.point, app.world_tool()), (None, WorldTool::Camera));
        app.dispatch(Action::StepOut);
        assert_eq!(app.world_tool(), WorldTool::Select);
    }

    #[test]
    fn undo_puts_a_camera_back_with_the_tool_in_hand() {
        let t = Temp::new("level-cameras-undo");
        let mut app = open(own_camera_source(&t.0), &t);
        app.follow_level_cameras();
        app.dispatch(Action::Cinematic(CinematicAction::SelectPoint(Some(0))));
        for x in [1.0, 2.0] {
            app.dispatch(Action::Cinematic(CinematicAction::Gesture { index: 0, position: [x, 0.0, 0.0], orientation: [0.0; 3] }));
        }
        app.dispatch(Action::Cinematic(CinematicAction::EndGesture));
        let at = |app: &App| app.level_camera().unwrap().1.position;
        assert_eq!(at(&app), [2.0, 0.0, 0.0]);
        app.dispatch(Action::Undo);
        assert_eq!(at(&app), [0.0; 3], "the whole drag is one step");
        app.dispatch(Action::Redo);
        assert_eq!(at(&app), [2.0, 0.0, 0.0]);
    }
}
