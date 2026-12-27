//! Ready-made looks (docs/apps/studio/design/skybox.md, "Ready-made looks"):
//! a sky, clouds with depth and mist given to a level as one step of Undo.
//! One that is pointed at is in Studio's picture for as long as it is
//! ([`super::environment::level_look`]), and the level keeps its own.

use std::time::Duration;

use sky_edit::Sky;
use sky_edit::looks::{self, LOOKS, Look};
use timeline::host_clock::Instant;

use super::{App, clouds};

/// How long one stays in the picture after it was last asked for: a few
/// frames, so a pane that closes leaves none behind.
const STAYS: Duration = Duration::from_millis(250);

/// The look that is pointed at.
#[derive(Debug, Default)]
pub struct Looks {
    asked: Option<(&'static Look, Instant)>,
}

impl App {
    /// Shows `look` in the level's picture. Asked for each frame, and gone
    /// soon after the last.
    pub fn look_show(&mut self, look: &'static Look) {
        self.looks.asked = Some((look, Instant::now()));
    }

    /// The look the picture is to have now.
    pub(super) fn look_asked(&self) -> Option<&'static Look> {
        let (look, at) = self.looks.asked?;
        (Instant::now().duration_since(at) <= STAYS).then_some(look)
    }

    /// Why no look can be given to the open level.
    pub fn look_off(&self) -> Option<String> {
        self.fog_refusal()
    }

    /// A look sets clouds with depth in the level: it has some, or is a map
    /// made here, which a build gives them.
    pub fn look_has_clouds(&mut self) -> bool {
        LOOKS.first().is_some_and(|look| clouds::of_look(self, look.clouds).is_some())
    }

    /// What of the level a look leaves alone, in words: the mist that was
    /// placed in it.
    pub fn look_keeps(&self) -> Option<String> {
        match self.placed_mists().len() {
            0 => None,
            1 => Some("The mist you placed stays where it is".into()),
            n => Some(format!("The {n} mists you placed stay where they are")),
        }
    }

    /// The look the level's sky and mist still are, whatever its clouds with
    /// depth.
    pub fn look_now(&self) -> Option<&'static Look> {
        let sky = Sky { depth: String::new(), ..self.level_sky()?.clone() };
        LOOKS.iter().find(|look| [true, false].iter().any(|&depth| look.sky(depth) == sky) && self.fog_is_of(look))
    }

    /// Gives the level the look `name`: its sky, its clouds with depth where
    /// the level has some or is a map made here, and its mist over the ground,
    /// all in one step of Undo or none of it.
    pub fn look_give(&mut self, name: &str) -> Result<(), String> {
        let look = looks::named(name).ok_or_else(|| {
            let names: Vec<&str> = LOOKS.iter().map(|look| look.name).collect();
            format!("There is no look {name:?}: pick one of {}", names.join(", "))
        })?;
        self.give_look(look)
    }

    fn give_look(&mut self, look: &Look) -> Result<(), String> {
        if let Some(why) = self.look_off() {
            return Err(why);
        }
        let (layer, clouds) = (clouds::in_style(self, look.clouds), clouds::of_look(self, look.clouds));
        let mut sky = look.sky(clouds.is_some());
        if self.pairing.environment.own.made_here() {
            sky.depth = clouds.as_ref().map(clouds::fields_text).unwrap_or_default();
        }
        let fog = self.fog_of_look(look, &sky)?;
        self.fog_let_go();
        self.level_look_change(sky, fog, layer)?;
        self.looks.asked = None;
        self.fog.picked = None;
        self.sky_pick(Vec::new());
        if let Some(kept) = self.look_keeps() {
            self.info(kept);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "looks_tests.rs"]
mod tests;
