//! The clouds with depth of a level in the browser: what `app::clouds` is to
//! `h2studio`, over the document the page keeps
//! ([`super::environment::level_clouds`]) in place of a tag of the open map.
//! The edits themselves are the same file.

#[path = "../clouds/edits.rs"]
mod edits;
#[path = "../clouds/shipped.rs"]
pub(in crate::app) mod shipped;
#[path = "../clouds/source.rs"]
mod source;
#[path = "../clouds/weather.rs"]
mod weather;

pub use edits::*;
pub(in crate::app) use source::source_text;
pub use weather::Weather;

use sky_clouds::SkyClouds;

use super::App;
use super::environment::{level_clouds, level_docs};
use super::environment_undo;

pub type Layer = SkyClouds;

/// What Put back goes to, in words, and one of its numbers. They are written
/// as they change, so there is no other save to go back to.
pub const WAS: &str = "As it was";
pub const WAS_ONE: &str = "what it was";

/// A level's clouds as they are asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudTag {
    pub map: String,
    /// The clouds it opened with, or was given here.
    pub saved: Option<SkyClouds>,
    /// The clouds of a build: the page has none.
    pub built: Option<SkyClouds>,
    /// Why the ones that are kept could not be read.
    pub problem: Option<String>,
    here: bool,
    given: bool,
    /// The level's sky has painted clouds, which these stand in for.
    over: bool,
}

impl CloudTag {
    /// The page keeps them as a document, not as a tag of the map.
    pub fn tag(&self) -> Option<map::TagId> {
        None
    }

    pub fn found(&self) -> bool {
        self.here
    }

    /// A document of the page's is one level's.
    pub fn shared_with(&self) -> Option<String> {
        None
    }

    pub fn waits_for_a_build(&self) -> bool {
        false
    }

    /// Whether they stand in for painted clouds in the game: the page paints
    /// those whole and leaves these out of the level's picture ([`listed`]).
    pub fn over_painted(&self) -> bool {
        self.over
    }

    /// Whether those say where `layer`'s are: it does not place its own
    /// (`SkyClouds::own_place`).
    pub fn painting_places(&self, layer: &SkyClouds) -> bool {
        !layer.own_place && self.over
    }

    /// Why they are shown and cannot be changed.
    pub fn stays(&self) -> Option<&'static str> {
        self.given.then_some(level_clouds::GIVEN)
    }
}

pub fn find(app: &mut App) -> Result<CloudTag, String> {
    level_docs::follow(app)?;
    Ok(CloudTag {
        map: app.pairing.environment.map.clone().unwrap_or_default(),
        saved: level_clouds::were(app),
        built: None,
        problem: level_clouds::unread(app).map(str::to_owned),
        here: known(app),
        given: level_clouds::given(app),
        over: level_clouds::in_the_painting(app),
    })
}

pub fn now(app: &App, _tag: &CloudTag) -> Option<SkyClouds> {
    level_clouds::now(app)
}

/// Whether the level has clouds, for what asks in each frame.
pub fn known(app: &App) -> bool {
    level_clouds::now(app).is_some()
}

fn none(tag: &CloudTag) -> String {
    match &tag.problem {
        Some(why) => format!("{}'s clouds cannot be read: {why}", tag.map),
        None => format!("{} has no clouds with depth: Add clouds gives it some", tag.map),
    }
}

/// An edit went to the page's document, which is written as it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrote;

fn put(app: &mut App, _tag: &CloudTag, layer: SkyClouds, _how: How<'_>) -> Result<Wrote, String> {
    level_clouds::swap(app, Some(layer));
    publish(Some(layer));
    Ok(Wrote)
}

fn note(app: &mut App, _tag: &CloudTag, before: SkyClouds) {
    environment_undo::note_level_clouds(app, Some(before));
}

fn before_drag(app: &App) -> Option<SkyClouds> {
    environment_undo::last_level_clouds(app).flatten()
}

/// The page draws no painted clouds of a map's part by part: where the
/// clouds stand in for some it draws those whole and these not at all
/// ([`level_clouds::in_the_painting`]).
fn listed(_app: &mut App) -> Vec<u32> {
    Vec::new()
}

/// The page's document is the only place they are.
fn follow(_app: &mut App) {}

/// Takes the last edit (a whole drag) back and forgets it, so that no Undo or
/// Redo has it.
pub(in crate::app) fn take_back(app: &mut App) -> Result<(), String> {
    if let Some(before) = environment_undo::take_clouds(app) {
        level_clouds::swap(app, before);
        publish(before);
    }
    Ok(())
}

pub fn add(app: &mut App) -> Result<String, String> {
    level_docs::follow(app)?;
    let layer = level_clouds::add(app)?;
    publish(Some(layer));
    let home = app.package_name(&app.patch_package(None));
    Ok(format!("The level has clouds. This browser keeps them, in {home}"))
}

pub fn remove(app: &mut App) -> Result<String, String> {
    level_docs::follow(app)?;
    level_clouds::remove(app)?;
    publish(None);
    Ok("The clouds are out of the level. Undo puts them back, and so does adding clouds".to_owned())
}

/// The numbers a game set over the level's: no game runs beside the page.
pub fn overrides(_app: &App) -> Vec<String> {
    Vec::new()
}

pub fn clear_overrides(_app: &mut App) {}
