//! A ready-made look that is pointed at (`app::looks`), in Studio's picture in
//! place of the level's own sky, light, clouds and mist. Nothing of the level
//! changes. The sky is drawn first, as a level's own is, and all of the look
//! comes with it.

use std::sync::Arc;

use sky_edit::Sky;
use sky_edit::looks::Look;
use sky_light::own_light::OwnLight;

use super::SunAt;
use super::level_docs::{Bake, Of, Own};
use super::level_sky::{self, Drawn};
use crate::app::App;
use crate::app::looks::Asked;
use crate::app::sky_scene::Skies;

/// A look, or a weather, as this level would have it.
#[derive(Clone, Debug)]
pub(in crate::app) struct Worn {
    /// None for a weather, which has no mist of its own.
    pub look: Option<&'static Look>,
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
    /// One more for each other sky that was pointed at.
    number: u64,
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
pub(super) fn follow(app: &mut App, eye: Option<[f32; 3]>, skies: Option<Arc<Skies>>) -> bool {
    let Some(Asked { look, sky }) = app.look_asked() else {
        let Some(tried) = app.pairing.environment.own.tried.take() else { return false };
        crate::perf::keep_drawing("a ready-made look goes");
        return tried.on.is_some();
    };
    crate::perf::keep_drawing("a ready-made look");
    if app.pairing.environment.own.tried.as_ref().is_none_or(|t| t.want.look != look || t.want.sky != sky) {
        let own = &mut app.pairing.environment.own;
        let (light, own_light) = level_sky::light_under(own, &sky);
        let want = Worn { look, light, own_light, sky };
        match &mut own.tried {
            Some(tried) => {
                tried.want = want;
                tried.number += 1;
            }
            None => own.tried = Some(Tried { want, making: None, on: None, drawn: Bake::default(), number: 0 }),
        }
    }
    let landed = skies.as_ref().map_or(0, |skies| skies.landed());
    let own = &mut app.pairing.environment.own;
    let eye = own.made.as_ref().map(|m| m.eye).or(eye);
    let Some(tried) = &mut own.tried else { return false };
    let new = tried.drawn.poll();
    if new {
        tried.on = tried.making.take().filter(|_| tried.drawn.failed.is_none());
    }
    let of = Of { rev: [tried.number, landed], fine: false };
    if tried.drawn.wants(of) {
        let sky = Arc::clone(&tried.want.sky);
        tried.making = Some(tried.want.clone());
        // A look has no picture and no piece of its own. A weather keeps the
        // level's.
        let (loaded, skies) = if look.is_some() { Default::default() } else { (Arc::clone(&own.loaded), skies) };
        tried.drawn.start(of, move || level_sky::draw(&sky, &loaded, eye, skies.as_deref(), false));
    }
    new
}
