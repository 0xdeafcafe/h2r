//! A ready-made look that is pointed at (`app::looks`), in Studio's picture in
//! place of the level's own sky, light, clouds and mist. Nothing of the level
//! changes. The sky is drawn first, as a level's own is, and all of the look
//! comes with it.

use std::sync::Arc;

use sky_edit::Sky;
use sky_edit::looks::{LOOKS, Look};
use sky_light::own_light::OwnLight;

use super::SunAt;
use super::level_docs::{Bake, Of, Own};
use super::level_sky::{self, Drawn};
use crate::app::{App, clouds};

/// A look as this level would have it.
#[derive(Clone, Debug)]
pub(in crate::app) struct Worn {
    pub look: &'static Look,
    pub sky: Arc<Sky>,
    /// Where its light stands, and how strong it is.
    pub light: (SunAt, f32),
    /// What it gives the clouds and the mist.
    pub own_light: Option<OwnLight>,
}

/// The look that is pointed at, and the one whose sky is drawn.
#[derive(Debug)]
pub(super) struct Tried {
    want: Worn,
    /// What `drawn` is being made of.
    making: Option<Worn>,
    /// What `drawn` is of.
    on: Option<Worn>,
    drawn: Bake<Drawn>,
}

impl Own {
    /// The look in the picture.
    pub(in crate::app) fn look(&self) -> Option<&Worn> {
        self.tried.as_ref()?.on.as_ref()
    }

    /// Its sky as Studio draws it.
    pub(super) fn look_drawn(&self) -> Option<&Drawn> {
        let tried = self.tried.as_ref().filter(|t| t.on.is_some())?;
        tried.drawn.made.as_ref()
    }
}

/// Follows what is pointed at. `eye` is where the fog is looked at from, as
/// the level's own sky has it. Answers whether the map wears another sky.
pub(super) fn follow(app: &mut App, eye: Option<[f32; 3]>) -> bool {
    let Some(look) = app.look_asked() else {
        let Some(tried) = app.pairing.environment.own.tried.take() else { return false };
        clouds::try_on(app, None);
        crate::perf::keep_drawing("a ready-made look goes");
        return tried.on.is_some();
    };
    crate::perf::keep_drawing("a ready-made look");
    if app.pairing.environment.own.tried.as_ref().is_none_or(|t| t.want.look != look) {
        let sky = look.sky(clouds::of_look(app, look.clouds).is_some());
        let own = &mut app.pairing.environment.own;
        let (light, own_light) = level_sky::light_under(own, &sky);
        let want = Worn { look, light, own_light, sky: Arc::new(sky) };
        match &mut own.tried {
            Some(tried) => tried.want = want,
            None => own.tried = Some(Tried { want, making: None, on: None, drawn: Bake::default() }),
        }
    }
    let own = &mut app.pairing.environment.own;
    let eye = own.made.as_ref().map(|m| m.eye).or(eye);
    let Some(tried) = &mut own.tried else { return false };
    let new = tried.drawn.poll();
    if new {
        tried.on = tried.making.take().filter(|_| tried.drawn.failed.is_none());
    }
    let number = LOOKS.iter().position(|l| l == look).unwrap_or(LOOKS.len());
    let of = Of { rev: [number as u64, 0], fine: false };
    if tried.drawn.wants(of) {
        let sky = Arc::clone(&tried.want.sky);
        tried.making = Some(tried.want.clone());
        // No look has a picture or a piece of its own to load.
        tried.drawn.start(of, move || level_sky::draw(&sky, &Default::default(), eye, None, false));
    }
    let on = tried.on.as_ref().map(|worn| worn.look.clouds);
    if on.is_some() {
        clouds::try_on(app, on);
    }
    new
}
