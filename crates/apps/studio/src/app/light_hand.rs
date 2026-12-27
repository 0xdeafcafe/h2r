//! The Light tool's hand (docs/apps/studio/lighting-editor.md, "In the
//! picture"): what it picks, what a press puts down, and the lights of the
//! level as the last frame read them. The edits are [`super::lighting`]'s
//! and a new light is [`super::new_light`]'s.
//!
//! ```text
//!  press on a light ─► picks it      drag it ─► moves it, level with where it was
//!  press on nothing ─► the next light: a point just off what was pressed,
//!                      a spot above it that shines down on it
//! ```

use scenario_edit::BlockKind;

use super::lighting::{self, Edit, Row, Switch};
use super::new_light::{self, FRUSTUM, New, SPHERE, Spec};
use super::{Action, App};

const LIGHTS: BlockKind = BlockKind::LightFixtures;
/// How far off what was pressed a point light is put.
const OFF: f32 = 1.0;
/// How high over what it shines on a spot is put.
const ABOVE: f32 = 3.0;
pub(super) const NO_PACKAGE: &str = if cfg!(feature = "native") {
    "This level is not saved in a package, so a light of its own has nowhere to be kept. Pick one of the level's under Same as"
} else {
    "Not in the browser: a light of its own is a new tag, which a package's build adds to a map. Pick one of the level's under Same as"
};

/// What a press on the picture puts down.
#[derive(Clone, Debug, PartialEq)]
pub struct Next {
    pub spot: bool,
    ball: Spec,
    cone: Spec,
    /// The light tag it uses (`ligh:<path>`); with none it gets its own, made
    /// as [`Self::spec`] says.
    pub like: Option<String>,
}

impl Default for Next {
    fn default() -> Self {
        Self { spot: false, ball: Spec::plain(SPHERE), cone: Spec::plain(FRUSTUM), like: None }
    }
}

impl Next {
    pub fn spec(&self) -> &Spec {
        if self.spot { &self.cone } else { &self.ball }
    }

    /// Takes `spec`, which says whether it is a spot.
    pub fn set(&mut self, spec: Spec) {
        self.spot = spec.shape != SPHERE;
        self.like = None;
        *(if self.spot { &mut self.cone } else { &mut self.ball }) = spec;
    }
}

/// A press on the picture that has not ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grab {
    /// On placement `light`, which stood at `was`. `from` is where the pointer
    /// met the plane it moves in.
    Light { light: usize, from: [f32; 3], was: [f32; 3], pixel: [f32; 2], moved: bool },
    /// On nothing: the next light goes to `at`, seen along `ray`.
    Next { at: [f32; 3], ray: [f32; 3], pixel: [f32; 2], moved: bool },
}

/// The placement `id` is, for a placed light.
pub fn placement(id: &str) -> Option<usize> {
    id.strip_prefix("placed:")?.parse().ok()
}

fn id_of(placement: usize) -> String {
    format!("placed:{placement}")
}

impl App {
    /// Picks light `id` of the list, and with a placed one its placement, so
    /// that Move, Delete and Properties are of it too.
    pub fn light_pick(&mut self, id: Option<String>) {
        let entry = id.as_deref().and_then(placement).map(|i| (LIGHTS, i));
        if self.session.selected() != entry {
            self.dispatch(Action::Select(entry));
        }
        self.lighting_tool.selected = id;
    }

    /// The picked light, as the last frame read it.
    pub fn light_picked(&self) -> Option<&Row> {
        let id = self.lighting_tool.selected.as_deref()?;
        self.lighting_tool.rows.iter().find(|r| r.id == id)
    }

    /// Once a frame while the Light tool is in hand: the level's lights are
    /// read, and what was picked elsewhere is picked here. `held` is the
    /// mouse's button: a drag of a number ends with it, as one step of Undo.
    pub fn light_frame(&mut self, held: bool) {
        if self.lighting_tool.dragging.is_some() && !held {
            lighting::seal(self);
        }
        // The game's own lights are read while the tool is looked at.
        self.pairing.light_tools.inspect.wanted = true;
        self.lighting_tool.rows = lighting::rows(self);
        match self.session.selected() {
            Some((LIGHTS, i)) => self.lighting_tool.selected = Some(id_of(i)),
            _ if self.lighting_tool.selected.as_deref().and_then(placement).is_some() => self.lighting_tool.selected = None,
            _ => {}
        }
        self.light_follow();
        if self.light_picked().is_none() {
            self.lighting_tool.selected = None;
        }
    }

    /// The light the game was asked for (`render.pick`) is picked once.
    fn light_follow(&mut self) {
        let inspect = &self.pairing.light_tools.inspect;
        if !inspect.pending.is_empty() || self.lighting_tool.waiting.is_some() || inspect.chosen.is_none() {
            return;
        }
        let Some(found) = inspect.shown().map(|l| l.index) else { return };
        if self.lighting_tool.followed.replace(found) == Some(found) {
            return;
        }
        let id = self.lighting_tool.rows.iter().find(|r| r.live.first() == Some(&found)).map(|r| r.id.clone());
        if id.is_some() {
            self.light_pick(id);
        }
    }

    /// Why a press puts no light down.
    pub fn light_next_off(&self) -> Option<&'static str> {
        // A look of its own is a new tag, which the page makes in no package.
        let makes = cfg!(feature = "native") && self.level_goes_to_package();
        (self.lighting_tool.next.like.is_none() && !makes).then_some(NO_PACKAGE)
    }

    /// Puts the next light where `ray` met the level, `at`, and picks it.
    pub fn light_lay(&mut self, at: [f32; 3], ray: [f32; 3]) -> Result<(), String> {
        if let Some(why) = self.light_next_off() {
            return Err(why.into());
        }
        let next = self.lighting_tool.next.clone();
        let spec = match &next.like {
            // Its shape says only whether it is aimed: the light is its tag's.
            Some(tag) => new_light::spec_of(self, tag).unwrap_or(Spec::plain(SPHERE)),
            None => *next.spec(),
        };
        let aimed = spec.shape != SPHERE;
        let place = if aimed { [at[0], at[1], at[2] + ABOVE] } else { std::array::from_fn(|i| at[i] - ray[i] * OFF) };
        let new =
            New { at: place, toward: aimed.then_some(at), spec, tag: next.like, own_shape: false, bake: None, name: None, gel: None, beam_colour: None, beam_like: None };
        let made = new_light::make(self, &new)?;
        self.light_pick(made["id"].as_str().map(str::to_owned));
        Ok(())
    }

    /// Changes light `id`. `held` while a button is: the changes of one drag
    /// are one step of Undo.
    pub fn light_edit(&mut self, id: &str, edit: &Edit, held: bool) {
        if let Err(why) = lighting::edit(self, id, edit, held) {
            self.error(why);
        }
    }

    /// The picked light alone in the game, or the game without it.
    #[cfg(feature = "native")]
    pub fn light_switch(&mut self, ask: Switch) {
        let Some(row) = self.light_picked().cloned() else { return };
        if let Err(why) = lighting::switch(self, &row, ask, std::time::Instant::now()) {
            self.error(why);
        }
    }

    /// No game runs beside the page.
    #[cfg(not(feature = "native"))]
    pub fn light_switch(&mut self, _ask: Switch) {}

    /// Another light like the picked one, beside it.
    pub fn light_copy(&mut self, placement: usize) {
        match lighting::duplicate(self, placement) {
            Ok(id) => self.light_pick(Some(id)),
            Err(why) => self.error(why),
        }
    }

    pub fn light_remove(&mut self, placement: usize) {
        if let Err(why) = lighting::delete(self, placement) {
            self.error(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::fixture;

    use super::super::level_file::tests::Temp;
    use super::super::world_tool::WorldTool;
    use super::*;

    const LAMP: &str = r"ligh:objects\test\kit";

    fn open(name: &str) -> (Temp, App) {
        let t = Temp::with(name, &fixture::fixture_with_spare(*b"ligh"));
        let mut app = t.open();
        app.take_world_tool(WorldTool::Light).unwrap();
        (t, app)
    }

    #[test]
    fn a_press_puts_a_point_off_the_wall_and_a_spot_over_the_floor() {
        let (_t, mut app) = open("light-lay");
        assert!(app.lighting_tool.moving, "the picked light has its arrows with the tool");
        app.light_lay([1.0, 2.0, 0.0], [0.0, 1.0, 0.0]).unwrap();
        assert_eq!(app.lighting_tool.selected.as_deref(), Some("placed:0"));
        assert_eq!(app.session.selected(), Some((LIGHTS, 0)));
        app.light_frame(false);
        assert_eq!(app.light_picked().and_then(|r| r.position), Some([1.0, 1.0, 0.0]));
        assert_eq!(app.light_picked().and_then(|r| r.aim), None, "a point shines every way");

        app.lighting_tool.next.spot = true;
        app.light_lay([4.0, 0.0, 0.0], [0.0, 0.0, -1.0]).unwrap();
        app.light_frame(false);
        let spot = app.light_picked().cloned().unwrap();
        assert_eq!((spot.id.as_str(), spot.position), ("placed:1", Some([4.0, 0.0, 3.0])));
        let aim = spot.aim.unwrap();
        assert!(aim[2] < -0.999, "it shines down: {aim:?}");

        // It is moved, and still shines the same way.
        app.light_edit("placed:1", &Edit { position: Some([9.0, 5.0, 3.0]), ..Edit::default() }, false);
        app.light_frame(false);
        assert!(app.light_picked().unwrap().aim.unwrap()[2] < -0.999);
    }

    #[test]
    fn the_next_light_can_be_one_the_level_has() {
        let (_t, mut app) = open("light-like");
        app.lighting_tool.next.like = Some(LAMP.into());
        app.light_lay([0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        app.light_frame(false);
        assert_eq!(app.light_picked().and_then(|r| r.tag.as_deref()), Some(LAMP));
        app.lighting_tool.next.set(new_light::preset("street_lamp").unwrap().spec);
        assert_eq!(app.lighting_tool.next.like, None, "a kind of light has its own look");
    }

    #[test]
    fn a_light_picked_elsewhere_is_picked_and_one_let_go_of_is_not() {
        let (_t, mut app) = open("light-follow");
        lighting::add(&mut app, LAMP, [1.0, 2.0, 3.0]).unwrap();
        app.dispatch(Action::Select(Some((LIGHTS, 0))));
        app.light_frame(false);
        assert_eq!(app.lighting_tool.selected.as_deref(), Some("placed:0"));
        app.dispatch(Action::Select(None));
        app.light_frame(false);
        assert_eq!(app.lighting_tool.selected, None);
        // A light tag is no placement: nothing else is picked with it.
        app.light_pick(Some(format!("tag:{}", LAMP.split_once(':').unwrap().1)));
        app.light_frame(false);
        assert!(app.light_picked().is_some());
        app.take_world_tool(WorldTool::Select).unwrap();
        assert!(!app.lighting_tool.moving);
    }

    #[test]
    fn another_light_given_to_a_placement_is_one_step_of_undo() {
        let (_t, mut app) = open("light-give");
        app.light_lay([0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        app.light_frame(false);
        let own = app.light_picked().unwrap().tag.clone();
        lighting::give_tag(&mut app, 0, LAMP).unwrap();
        app.light_frame(false);
        assert_eq!(app.light_picked().unwrap().tag.as_deref(), Some(LAMP));
        app.dispatch(Action::Undo);
        app.light_frame(false);
        assert_eq!(app.light_picked().unwrap().tag, own);
    }
}
