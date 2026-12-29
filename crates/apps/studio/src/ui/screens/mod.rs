//! The window's screens (docs/apps/studio/screens.md), one a file. Add a
//! new one to [`all`] before the general document screen.

/// The browser build has no files of films and screenshots.
#[cfg(feature = "native")]
pub(in crate::ui) mod captures;
pub(in crate::ui) mod changes;
/// The browser build starts no program that could answer.
#[cfg(feature = "native")]
mod assistant;
#[cfg(feature = "native")]
mod asset;
/// The browser build has no agent whose plan it could show.
#[cfg(feature = "native")]
mod usage;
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
pub(in crate::ui) mod fonts;
pub(in crate::ui) mod controls;
/// What it draws is drawn by the game's own code, as the menus are.
#[cfg(any(feature = "native", feature = "web-screens"))]
mod hud;
mod game_content;
pub(in crate::ui) mod game_type;
#[cfg(feature = "native")]
pub(in crate::ui) mod games;
/// The browser reads one disc and converts none.
#[cfg(not(feature = "native"))]
#[path = "games/browser.rs"]
mod games;
/// The browser reads the tags of its levels when it is asked to.
#[cfg(feature = "native")]
mod getting_ready;
/// Words with the game's own button pictures.
mod glyphs;
mod guide;
pub(in crate::ui) mod history;
pub(in crate::ui) mod home;
mod colour;
mod lit_by;
mod library;
/// The browser has no Limits pane.
#[cfg(feature = "native")]
mod limit_uses;
#[cfg(feature = "native")]
mod live_picture;
pub(in crate::ui) mod lips;
/// The browser has no camera ick reads a face from.
#[cfg(feature = "native")]
pub(in crate::ui) mod face;
pub(in crate::ui) mod film;
/// The browser build runs no script and asks for no picture.
#[cfg(feature = "native")]
pub(in crate::ui) mod maker;
pub(in crate::ui) mod mocap;
pub(in crate::ui) mod material;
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
mod rig;
/// The browser build has no game of its own to look into.
#[cfg(feature = "native")]
pub(in crate::ui) mod running;
mod script;
mod settings;
pub(in crate::ui) mod setup;
mod shortcuts;
#[cfg(all(test, feature = "native"))]
mod steady;
pub(in crate::ui) mod skybox;
pub(in crate::ui) mod sound;
mod strings;
pub(in crate::ui) mod tag;
#[cfg(feature = "native")]
mod training;
#[cfg(feature = "native")]
mod level_checks;
#[cfg(any(feature = "native", feature = "web-screens"))]
mod ui_flow;
#[cfg(feature = "native")]
pub(in crate::ui) mod voice;
#[cfg(feature = "native")]
mod vr;
pub(super) mod world;

use super::shell::{Screen, SharedPane};

#[cfg(feature = "native")]
pub(super) fn all() -> Vec<Box<dyn Screen>> {
    use crate::app::shell::LinkPage;
    use super::frame::docking::Document;
    use super::tool_pages::Tools;
    vec![
        Box::new(crate::ui::reference::Reader),
        Box::new(home::Home::default()),
        Box::new(getting_ready::GettingReady::default()),
        Box::new(guide::Guide::default()),
        Box::new(games::Games::default()),
        Box::new(world::World::default()),
        Box::new(super::frame::level_panel::Reference::default()),
        Box::new(cinematic::Cinematic::default()),
        Box::new(settings::Settings::default()),
        Box::new(shortcuts::Shortcuts::default()),
        Box::new(material::Material::default()),
        Box::new(model::Model::default()),
        Box::new(model::source::SourceModel::default()),
        Box::new(rig::Rig::default()),
        Box::new(profiler::Profiler::default()),
        Box::new(running::Running::default()),
        Box::new(vr::Vr::default()),
        Box::new(super::vr_grip::Grip),
        Box::new(devices::Devices::default()),
        Box::new(effect::EffectScreen::default()),
        Box::new(picture::Picture::default()),
        Box::new(picture::NewPicture::default()),
        Box::new(crate::ui::sandbox::Sandbox),
        Box::new(menus::Menus::default()),
        Box::new(fonts::Fonts::default()),
        Box::new(controls::Controls::default()),
        Box::new(skybox::Skybox::default()),
        Box::new(sound::Sound::default()),
        Box::new(package::Package::default()),
        Box::new(history::History::default()),
        Box::new(maker::Maker::default()),
        Box::new(captures::Captures::default()),
        Box::new(playlists::Playlists::default()),
        Box::new(voice::Voice::default()),
        Box::new(clip::Clip::default()),
        Box::new(lips::Lips::default()),
        Box::new(face::Face::default()),
        Box::new(mocap::Mocap::default()),
        Box::new(film::ShortFilm::default()),
        Box::new(camera_track::CameraTrack::default()),
        Box::new(strings::Strings::default()),
        Box::new(tag::Tag::default()),
        Box::new(extract::Extract::default()),
        Box::new(game_content::GameContent::default()),
        Box::new(asset::AssetScreen::default()),
        Box::new(game_type::GameType::default()),
        Box::new(script::Scripts::default()),
        Box::new(setup::Skulls::default()),
        Box::new(setup::Campaigns::default()),
        Box::new(training::Training::default()),
        Box::new(level_checks::LevelChecks::default()),
        Box::new(Tools(LinkPage::Kit)),
        Box::new(Tools(LinkPage::GenerateLightmaps)),
        Box::new(Document::new("structure")),
        Box::new(Document::new("source")),
        Box::new(Document::new("document")),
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
        Box::new(rig::Rig::default()),
        Box::new(effect::EffectScreen::default()),
        Box::new(picture::Picture::default()),
        Box::new(picture::NewPicture::default()),
        Box::new(sound::Sound::default()),
        Box::new(clip::Clip::default()),
        Box::new(lips::Lips::default()),
        Box::new(mocap::Mocap::default()),
        Box::new(film::ShortFilm::default()),
        Box::new(cinematic::Cinematic::default()),
        Box::new(camera_track::CameraTrack::default()),
        Box::new(package::Package::default()),
        Box::new(history::History::default()),
        #[cfg(feature = "web-screens")]
        Box::new(menus::Menus::default()),
        Box::new(fonts::Fonts::default()),
        Box::new(controls::Controls::default()),
        Box::new(strings::Strings::default()),
        Box::new(tag::Tag::default()),
        Box::new(game_content::GameContent::default()),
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
        Box::new(limit_uses::LimitUses::default()),
        #[cfg(feature = "native")]
        Box::new(assistant::Assistant::default()),
        #[cfg(feature = "native")]
        Box::new(super::frame::docking::Inspect),
    ]
}

/// The reference viewer keeps navigation and layer visibility. Editing
/// controls need a writable scenario.
pub(super) fn reference_tools(cx: &mut super::shell::Cx<'_, '_>, requested: Option<&str>) {
    use crate::app::Action;
    use crate::app::shortcuts::Command;
    use super::kit::{bar, button::Tool, icon::Icon, tips::Bound};
    let ui = cx.ui;
    bar::tools(ui, "reference-more", cx.room[0], world::view::NAV_W, |end, _| match end {
        bar::End::Left => {
            if Tool::new("reference-all", Icon::Fit, "Show the whole level", "Moves back until the level fits")
                .key(Bound::Shell(Command::FrameAll)).show(ui)
            {
                cx.actions.push(Action::FrameAll);
            }
            bar::next(ui);
            let off = cx.app.session.selected().is_none().then_some("Select a placement first");
            if Tool::new("reference-focus", Icon::Target, "Go to selection", "Centres the view on this placement")
                .off(off).key(Bound::Shell(Command::Frame)).show(ui)
            {
                cx.actions.push(Action::FocusSelected);
            }
        }
        bar::End::Right => world::view::navigation(cx, requested),
    });
}
