//! The window's screens (docs/apps/studio/screens.md), one a file. Add a
//! new one to [`all`] and take its page out of the old panels.

/// The browser build has no files of films and screenshots.
#[cfg(feature = "native")]
pub(in crate::ui) mod captures;
pub(in crate::ui) mod changes;
/// The browser build starts no program that could answer.
#[cfg(feature = "native")]
mod assistant;
/// The browser build has no camera tracks of a package.
#[cfg(feature = "native")]
pub(crate) mod camera_track;
pub(in crate::ui) mod cinematic;
pub(in crate::ui) mod clip;
/// The browser build has no builds for other devices.
#[cfg(feature = "native")]
pub(in crate::ui) mod devices;
mod effect;
/// The browser build writes no files of a map's tags.
#[cfg(feature = "native")]
mod extract;
/// The browser build has no files of fonts.
#[cfg(feature = "native")]
pub(in crate::ui) mod fonts;
/// What it draws is drawn by the game's own code, as the menus are.
#[cfg(any(feature = "native", feature = "web-screens"))]
mod hud;
#[cfg(feature = "native")]
mod game_content;
pub(in crate::ui) mod game_type;
#[cfg(feature = "native")]
pub(in crate::ui) mod games;
/// The browser reads one disc and converts none.
#[cfg(not(feature = "native"))]
#[path = "games/browser.rs"]
mod games;
/// Words with the game's own button pictures.
#[cfg(any(feature = "native", feature = "web-screens"))]
mod glyphs;
mod guide;
pub(in crate::ui) mod history;
pub(in crate::ui) mod home;
mod colour;
mod lit_by;
mod library;
pub(in crate::ui) mod lips;
/// The browser build runs no script and asks for no picture.
#[cfg(feature = "native")]
pub(in crate::ui) mod maker;
mod material;
/// The menus are drawn by the game's own code, which the browser's build has
/// with this feature.
#[cfg(any(feature = "native", feature = "web-screens"))]
mod menus;
mod model;
pub(in crate::ui) mod package;
pub(in crate::ui) mod playlists;
mod parts;
mod pick;
pub(in crate::ui) mod picture;
#[cfg(feature = "native")]
mod profiler;
#[cfg(feature = "native")]
mod rig;
/// The browser build has no game of its own to look into.
#[cfg(feature = "native")]
mod running;
mod script;
mod settings;
pub(in crate::ui) mod setup;
mod shortcuts;
pub(in crate::ui) mod skybox;
pub(in crate::ui) mod sound;
/// The browser build has no packages to write a string to.
#[cfg(feature = "native")]
mod strings;
pub(in crate::ui) mod tag;
#[cfg(feature = "native")]
mod training;
#[cfg(any(feature = "native", feature = "web-screens"))]
mod ui_flow;
/// The browser build has no folder to keep in Git.
#[cfg(feature = "native")]
pub(in crate::ui) mod versions;
#[cfg(feature = "native")]
pub(in crate::ui) mod voice;
#[cfg(feature = "native")]
mod vr;
pub(super) mod world;

use super::shell::{Screen, SharedPane};

#[cfg(feature = "native")]
pub(super) fn all() -> Vec<Box<dyn Screen>> {
    vec![
        Box::new(home::Home::default()),
        Box::new(guide::Guide::default()),
        Box::new(games::Games::default()),
        Box::new(world::World::default()),
        Box::new(cinematic::Cinematic::default()),
        Box::new(settings::Settings::default()),
        Box::new(shortcuts::Shortcuts::default()),
        Box::new(material::Material::default()),
        Box::new(model::Model::default()),
        Box::new(rig::Rig::default()),
        Box::new(profiler::Profiler::default()),
        Box::new(running::Running::default()),
        Box::new(vr::Vr::default()),
        Box::new(devices::Devices::default()),
        Box::new(effect::EffectScreen::default()),
        Box::new(picture::Picture::default()),
        Box::new(picture::NewPicture::default()),
        Box::new(menus::Menus::default()),
        Box::new(fonts::Fonts::default()),
        Box::new(skybox::Skybox::default()),
        Box::new(sound::Sound::default()),
        Box::new(package::Package::default()),
        Box::new(changes::Changes::default()),
        Box::new(history::History::default()),
        Box::new(versions::Versions::default()),
        Box::new(maker::Maker::default()),
        Box::new(captures::Captures::default()),
        Box::new(playlists::Playlists::default()),
        Box::new(voice::Voice::default()),
        Box::new(clip::Clip::default()),
        Box::new(lips::Lips::default()),
        Box::new(camera_track::CameraTrack::default()),
        Box::new(strings::Strings::default()),
        Box::new(tag::Tag::default()),
        Box::new(extract::Extract::default()),
        Box::new(game_content::GameContent::default()),
        Box::new(game_type::GameType::default()),
        Box::new(script::Scripts::default()),
        Box::new(setup::Skulls::default()),
        Box::new(setup::Campaigns::default()),
        Box::new(training::Training::default()),
    ]
}

/// The browser's, which has a Home of its own.
#[cfg(not(feature = "native"))]
pub(super) fn all() -> Vec<Box<dyn Screen>> {
    vec![
        Box::new(world::World::default()),
        Box::new(skybox::Skybox::default()),
        Box::new(home::Home::default()),
        Box::new(guide::Guide::default()),
        Box::new(games::Games::default()),
        Box::new(settings::Settings::default()),
        Box::new(shortcuts::Shortcuts::default()),
        Box::new(material::Material::default()),
        Box::new(model::Model::default()),
        Box::new(effect::EffectScreen::default()),
        Box::new(picture::Picture::default()),
        Box::new(picture::NewPicture::default()),
        Box::new(sound::Sound::default()),
        Box::new(clip::Clip::default()),
        Box::new(lips::Lips::default()),
        Box::new(cinematic::Cinematic::default()),
        Box::new(package::Package::default()),
        Box::new(changes::Changes::default()),
        Box::new(history::History::default()),
        #[cfg(feature = "web-screens")]
        Box::new(menus::Menus::default()),
        Box::new(tag::Tag::default()),
        Box::new(game_type::GameType::default()),
        Box::new(script::Scripts::default()),
        Box::new(setup::Skulls::default()),
        Box::new(setup::Campaigns::default()),
        Box::new(playlists::Playlists::default()),
    ]
}

/// The tools the World's strip has, in its order. `world.tool` offers the
/// same ones.
#[cfg(feature = "native")]
pub(crate) fn world_tools() -> Vec<crate::app::world_tool::WorldTool> {
    world::tools()
}

/// The panes several screens have, in the order of their tabs.
pub(super) fn shared() -> Vec<Box<dyn SharedPane>> {
    vec![
        Box::new(world::Level::default()),
        Box::new(library::Library::default()),
        Box::new(package::Beside::default()),
        Box::new(colour::Colour),
        #[cfg(feature = "native")]
        Box::new(assistant::Assistant::default()),
    ]
}
