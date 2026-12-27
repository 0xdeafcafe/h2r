//! The window's screens (docs/apps/studio/screens.md), one a file. Add a
//! new one to [`all`] and take its page out of the old panels.

#[cfg(not(feature = "native"))]
mod browser_world;
/// The browser build has no cinematics of a package.
#[cfg(feature = "native")]
pub(in crate::ui) mod cinematic;
#[cfg(feature = "native")]
pub(in crate::ui) mod clip;
#[cfg(feature = "native")]
mod effect;
/// The HUD tool and the screens of ours are not in the browser's build.
#[cfg(feature = "native")]
mod hud;
#[cfg(feature = "native")]
pub(in crate::ui) mod game_type;
#[cfg(feature = "native")]
mod library;
#[cfg(feature = "native")]
mod material;
#[cfg(feature = "native")]
mod model;
#[cfg(feature = "native")]
mod parts;
#[cfg(feature = "native")]
mod pick;
#[cfg(feature = "native")]
pub(in crate::ui) mod picture;
#[cfg(feature = "native")]
mod profiler;
#[cfg(feature = "native")]
mod rig;
mod shortcuts;
#[cfg(feature = "native")]
pub(in crate::ui) mod sound;
#[cfg(feature = "native")]
mod start;
#[cfg(feature = "native")]
pub(in crate::ui) mod tag;
#[cfg(feature = "native")]
pub(in crate::ui) mod voice;
/// Not the browser's yet: it draws `browser_world` until this names nothing
/// the browser lacks.
#[cfg(feature = "native")]
pub(super) mod world;

use super::shell::{Screen, SharedPane};

#[cfg(feature = "native")]
pub(super) fn all() -> Vec<Box<dyn Screen>> {
    vec![
        Box::new(start::Start::default()),
        Box::new(world::World::default()),
        Box::new(cinematic::Cinematic::default()),
        Box::new(shortcuts::Shortcuts::default()),
        Box::new(material::Material::default()),
        Box::new(model::Model::default()),
        Box::new(rig::Rig::default()),
        Box::new(profiler::Profiler::default()),
        Box::new(effect::EffectScreen::default()),
        Box::new(picture::Picture::default()),
        Box::new(picture::NewPicture::default()),
        Box::new(hud::Hud::default()),
        Box::new(sound::Sound::default()),
        Box::new(voice::Voice::default()),
        Box::new(clip::Clip::default()),
        Box::new(tag::Tag::default()),
        Box::new(game_type::GameType::default()),
    ]
}

/// The browser's, which has a level screen of its own.
#[cfg(not(feature = "native"))]
pub(super) fn all() -> Vec<Box<dyn Screen>> {
    vec![Box::new(browser_world::BrowserWorld::default()), Box::new(shortcuts::Shortcuts::default())]
}

/// The tools the World's strip has, in its order. `world.tool` offers the
/// same ones.
#[cfg(feature = "native")]
pub(crate) fn world_tools() -> Vec<crate::app::world_tool::WorldTool> {
    world::tools()
}

/// The panes several screens have, in the order of their tabs.
#[cfg(feature = "native")]
pub(super) fn shared() -> Vec<Box<dyn SharedPane>> {
    vec![Box::new(world::Level::default()), Box::new(library::Library::default())]
}

/// The Library reads files and packages the browser has none of.
#[cfg(not(feature = "native"))]
pub(super) fn shared() -> Vec<Box<dyn SharedPane>> {
    Vec::new()
}
