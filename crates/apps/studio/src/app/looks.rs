//! Ready-made looks (docs/apps/studio/design/skybox.md, "Ready-made looks"):
//! a sky with its clouds, and mist, given to a level as one step of Undo.
//! One that is pointed at is in Studio's picture for as long as it is
//! ([`super::environment::level_look`]), and the level keeps its own.

use std::sync::Arc;
use std::time::Duration;

use sky_edit::Sky;
use sky_edit::looks::{self, LOOKS, Look};
use timeline::host_clock::Instant;

use super::{App, clouds};

/// How long one stays in the picture after it was last asked for, so a pane
/// that closes leaves none behind. Where a frame takes longer than this it
/// still has the next one ([`Looks::unread`]).
const STAYS: Duration = Duration::from_millis(250);

/// The sky that is to be in the picture: a look's, or a weather's
/// (`app::weather`).
#[derive(Clone, Debug)]
pub(super) struct Asked {
    pub look: Option<&'static Look>,
    pub sky: Arc<Sky>,
}

/// What is pointed at.
#[derive(Debug, Default)]
pub struct Looks {
    asked: Option<(Asked, Instant)>,
    /// The picture has not read it since it was last asked for.
    unread: bool,
}

impl App {
    /// Shows `look` in the level's picture. Asked for each frame, and gone
    /// soon after the last.
    pub fn look_show(&mut self, look: &'static Look) {
        self.looks.unread = true;
        if let Some((asked, at)) = &mut self.looks.asked
            && asked.look == Some(look)
        {
            *at = Instant::now();
            return;
        }
        self.looks.asked = Some((Asked { look: Some(look), sky: Arc::new(look.sky()) }, Instant::now()));
    }

    /// Shows the level under `sky` instead, as [`Self::look_show`] does.
    pub(super) fn sky_show(&mut self, sky: Sky) {
        self.looks.unread = true;
        let sky = match self.looks.asked.take() {
            Some((had, _)) if had.look.is_none() && *had.sky == sky => had.sky,
            _ => Arc::new(sky),
        };
        self.looks.asked = Some((Asked { look: None, sky }, Instant::now()));
    }

    /// Nothing is pointed at any more.
    pub(super) fn show_nothing(&mut self) {
        self.looks.asked = None;
    }

    /// The sky the picture is to have now.
    pub(super) fn look_asked(&self) -> Option<Asked> {
        let (asked, at) = self.looks.asked.as_ref()?;
        (self.looks.unread || Instant::now().duration_since(*at) <= STAYS).then(|| asked.clone())
    }

    /// [`Self::look_asked`] for the picture, once a frame.
    pub(super) fn look_read(&mut self) -> Option<Asked> {
        let asked = self.look_asked();
        self.looks.unread = false;
        asked
    }

    /// The sky the picture is to have now, for a test of what asks for it.
    #[cfg(test)]
    pub(crate) fn sky_asked(&self) -> Option<Arc<Sky>> {
        self.look_asked().map(|asked| asked.sky)
    }

    /// Why no look can be given to the open level.
    pub fn look_off(&self) -> Option<String> {
        self.fog_refusal()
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

    /// The look the level's sky and mist still are.
    pub fn look_now(&self) -> Option<&'static Look> {
        let sky = self.level_sky()?;
        LOOKS.iter().find(|look| look.sky() == *sky && self.fog_is_of(look))
    }

    /// Gives the level the look `name`: its sky, and its mist over the ground,
    /// all in one step of Undo or none of it. The layer of a level that has
    /// clouds with depth is made that of the sky's clouds.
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
        let sky = look.sky();
        let layer = clouds::of_look(self, &sky);
        let fog = self.fog_of_look(look, &sky)?;
        self.fog_let_go();
        self.level_look_change(self.environment_run(), "the ready-made look", sky, fog, layer)?;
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
