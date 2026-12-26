//! Lit or not lit: one setting every 3D view of Studio reads
//! (docs/apps/studio/level-lights.md, "Lit and not lit"). It is the World's
//! Lighting look ([`App::lighting`]): not lit is its Flat, and every other
//! look counts as lit for a view that has no such look of its own.
//!
//! A view that draws light asks [`App::lit`] and keeps the answer in the key
//! of the picture it holds.

use scenario_edit::native_view::Lighting;

use super::pose_background::Background;
use super::stage_light::Rig;
use super::{Action, App};

impl App {
    /// Whether the 3D views show light.
    pub fn lit(&self) -> bool {
        self.lighting != Lighting::Flat
    }

    /// What makes the 3D views lit, or not: the light button's, Z's and
    /// `view.lighting {lit}`'s. Lit is the game's picture.
    pub fn light_action(lit: bool) -> Action {
        Action::SetLighting(if lit { Lighting::Game } else { Lighting::Flat })
    }

    /// `rig` and `background` as a posed character's picture takes them: not
    /// lit, the flat rig, with the level's light under the spot left off.
    pub fn stage_lit(&self, rig: Rig, background: Background) -> (Rig, Background) {
        if self.lit() { (rig, background) } else { (Rig::flat(), Background { level_light: false, ..background }) }
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::geometry::Camera;

    use super::*;

    /// The light button goes between the two, and leaves a debug look of the
    /// World for the game's picture. A debug look is lit to every other view.
    #[test]
    fn the_light_button_turns_every_view_between_lit_and_not() {
        let mut app = App::new();
        assert!(app.lit());
        for want in [false, true, false] {
            app.dispatch(app.other_light());
            assert_eq!(app.lit(), want);
        }
        app.dispatch(Action::SetLighting(Lighting::Collision));
        assert!(app.lit());
        app.dispatch(app.other_light());
        assert_eq!(app.lighting, Lighting::Game);
    }

    /// Not lit, a posed character has no lamp and none of its level's light,
    /// and the stage's own rig and background are as they were.
    #[test]
    fn a_stage_that_is_not_lit_has_no_lamp() {
        let mut app = App::new();
        let (rig, background) = (Rig::default(), Background::default());
        assert_eq!(app.stage_lit(rig, background), (rig, background));
        app.dispatch(App::light_action(false));
        let (plain, behind) = app.stage_lit(rig, background);
        let light = plain.object_light(&Camera::default());
        assert_eq!((light.primary, light.secondary), ([0.0; 3], [0.0; 3]));
        assert_eq!(behind, Background { level_light: false, ..background });
    }
}
