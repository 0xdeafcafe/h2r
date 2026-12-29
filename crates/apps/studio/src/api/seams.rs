//! Where the studio's other tools plug into the agent API.
//!
//! A tool registers a [`Provider`] in [`register`]. A provider answers
//! methods ahead of the built-in ones and the planned stubs: it returns
//! `Some(reply)` for a call it answers and `None` to let the built-in
//! method (or the NOT_YET stub) answer. Its [`Provider::methods`] replace
//! the [`super::METHODS`] entries of the same name in `session.methods`
//! (so a planned method turns "ready" when its definition has
//! `planned: None`), and add new ones. A method still planned answers
//! NOT_YET before its params are checked or any provider is asked.
//!
//! Edits go through the tool's [`Action`]s and [`App::perform`], as the
//! built-in namespaces do, so the window and the API stay one path:
//!
//! - **studio-tags** (the every-field tag editor and `tags::registry`):
//!   answer `tag.read` with the registry's labelled fields, and `tag.set`,
//!   `tag.block.add`, `tag.block.remove`, `tag.block.duplicate` with the
//!   tag document's actions. Return `None` for the scenario tag's
//!   placement blocks (paths `<block>[<i>].<field>`): the built-in methods
//!   route those to the scenario's own commands.
//! - **curve functions** (the curve editor of a `view=function` data
//!   field, rich editors F1): `function.read`, `function.set` (same
//!   length, one undo step) and `function.sample` over
//!   `tags::effects::function` ([`super::curves`]).
//! - **colours** (the colour picker of a colour field, rich editors C1):
//!   `tag.colours`, every colour row of a tag ([`super::colours`]);
//!   `tag.set` takes a colour as hex or `{rgba, intensity?}`. `colour.*`,
//!   the picker's sets and many colours changed together
//!   ([`super::colour_sets`]).
//! - **shaders** (the Shader tab, rich editors S1): `shader.read`,
//!   `shader.set` (`tag.set` at the slot's path), `shader.preview` and
//!   `shader.code` (a pass's programs as text, slice S4), `shader.override`, `shader.push` and `shader.revert` (slice S5)
//!   ([`super::shader`]).
//! - **effects and shaders as documents**: `effect.*` ([`super::effect`],
//!   over `app::effect_edit`), `shader.view`, `shader.edit` and
//!   `shader.graph.*` ([`super::shader_graph`], over `app::shader_edit`).
//! - **tag browsing and bundles**: `tag.list` over the document the Tags
//!   tool shows, `tag.browse`, `tag.resources`, `tag.export` and
//!   `tag.import` through `Action::BrowseTags`, `Action::TagExport` and
//!   `Action::TagImport` ([`super::tag_io`]).
//! - **studio-hud** (the HUD editor): `hud.list`, `hud.read`, `hud.set`,
//!   `hud.move`, `hud.render`, `hud.check` and `hud.state` through the
//!   HUD tool's `Action::Hud*` ([`super::hud`]).
//! - **studio-modeling** (the Modeling tool): `geometry.list`, `open`,
//!   `close`, `read`, `check` and `mesh.mode`, `select`, `transform`,
//!   `ops`, `apply` through `Action::Model` ([`super::geometry`]).
//! - **Textures** (the open map's bitmaps): `bitmap.list`, `read`,
//!   `export`, `import`, `paint` (a clone stamp with `source`), `fill`,
//!   `adjust`, `channel_copy`, `turn`, `pixels` through
//!   `Action::Bitmap` ([`super::bitmaps`]).
//! - **Image generation**: `image.generate`, `image.result`,
//!   `image.apply`, `image.accept` and `image.discard` over the app's jobs
//!   (`crate::imagegen`), written through `Action::Bitmap`'s commands
//!   ([`super::image_gen`]).
//! - **Reviews**: `review.add`, `review.list`, `review.get`,
//!   `review.resolve` and `review.wait` over the app's review list
//!   (`app::review`), History's own ([`super::review`]).
//! - **Scripts** (the open level's scripts): `script.list`,
//!   `script.source`, `script.follow`, `script.uses`, `script.builtins` and
//!   `script.doc` through `Action::Script`; `script.text`, `script.replace`
//!   and `script.at` use the page's drafts and language service
//!   ([`super::scripts`]).
//! - **Recordings** (the open map's recorded animations, read):
//!   `recording.list` and `recording.read` ([`super::recordings`]).
//! - **Encounters** (a campaign level's squads and zones):
//!   `encounters.list`, `select` and `edit`, through `Action::Encounter`'s
//!   commands ([`super::encounters`]).
//! - **Events** (what happens in a match, in the open game type script):
//!   `events.list`, `select`, `edit` and `try`, through `Action::Event`'s
//!   commands ([`super::events`]).
//! - **Cinematics** (the open map's cutscenes): `cinematic.list`, `read`,
//!   `play`, `stop`, `scrub`, `point.set` and `undo` through
//!   `Action::Cinematic`'s commands ([`super::cinematics`]).
//! - **game type scripts** (`app::rules_edit`): `rules.open`, `rules.get`,
//!   `rules.set`, `rules.save`, `rules.format` and `rules.reload`
//!   ([`super::game_script`]); its options, scenarios and language are
//!   `rules.options`, `rules.scenarios` and `rules.at`
//!   ([`super::game_type_script`]), and its handlers as steps
//!   `rules.steps` and `rules.step` ([`super::game_type_steps`]).
//! - **content checks**: `sound.measure` ([`super::sound_measure`]),
//!   `ui.check` ([`super::ui_check`]) and `check.run`, whose checks are
//!   the rows of [`super::checks::CHECKS`].
//! - **import**: `import.sound` writes a WAV into a package as a `sound`
//!   item ([`super::import`], `app::sound_import`).
//! - **models**: `model.list`, `read`, `render` and `check` over the map
//!   the scenario tool has open, or a named one, with the Pogo Stick's kit
//!   when asked ([`super::models`]); read-only, so no actions.
//!   `model.colors`, `model.emblem` and `custom.*` are planned
//!   (docs/apps/studio/agent-api/agent-api.md).
//! - **model poses**: `anim.list` and `anim.pose` over the Tags tool's
//!   own pose reading (`app::anim`), one path with the Clip screen
//!   ([`super::anim`]); read-only.
//! - **the Announcer** and **Voices**: `voice.say`, `voice.list`,
//!   `voice.commit`, `voice.characters`, `voice.dataset.build`,
//!   `voice.dataset.status`, `voice.clone.train` and `voice.clone.say`
//!   ([`super::voice`], [`super::voice_clone`]) over `app::announcer`
//!   and `app::voices`; the Voice screen's `voice.state`, `voice.lines` and
//!   the rest ([`super::voice_screen`]) over `app::voice_setup`,
//!   `voice_lines`, `voice_made` and `voice_cast`.
//! - **New map**: `map.new` builds a starter map and opens it
//!   ([`super::new_map`], `app::new_map`, the `starter_map` crate).
//! - **Devices**: `device.target`, `device.play` and the rest of `device.*`
//!   ([`super::devices`], `app::device_hub`).
//! - **Export**: `map.check` and `map.export`, for this game or the original
//!   Xbox ([`super::xbox`], `app::xbox`, the `workspace` crate's `xbox`).
//!
//! [`Action`]: crate::app::Action
//! [`App::perform`]: crate::App::perform

use serde_json::Value;

use super::{Api, MethodDef, Reply};
use crate::App;

/// Answers some of the API's methods.
pub trait Provider {
    /// The methods it answers, with their shapes (`planned: None`).
    fn methods(&self) -> Vec<MethodDef>;
    /// Answers `method`, or `None` to leave it to the built-in method.
    /// `params` is an object already checked against the method's shape.
    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply>;
}

/// Registers every tool's provider. These providers' method definitions
/// are shared across API instances. Keep their shapes independent of
/// per-session state. Handlers still belong to one instance.
pub fn register(api: &mut Api) {
    api.register(Box::new(super::campaign_evolved_scan::EvolvedScanApi));
    // studio-tags: every field of any tag through the Tags tool's commands.
    api.register(Box::new(super::tag_fields::TagFields));
    // The tags' draft, Save and checkpoints.
    api.register(Box::new(super::tag_draft::TagDraft));
    api.register(Box::new(super::disc::Disc));
    // Forge map variants as documents and the Forge palette.
    api.register(Box::new(super::forge_variants::ForgeVariants));
    // Studio's Live sign-in and the Forge variant's upload to it.
    api.register(Box::new(super::live_account::LiveAccount));
    api.register(Box::new(super::game_setup::GameSetup));
    // Curve functions of a `view=function` field, read, edited and
    // sampled (rich editors F1).
    api.register(Box::new(super::curves::Curves));
    // Every colour field of a tag, with its form and hex (rich editors
    // C1).
    api.register(Box::new(super::colours::Colours));
    // The colour picker's sets, and many colours changed together.
    api.register(Box::new(super::colour_sets::ColourSets));
    // The effects family's tabs (rich editors, "Effects, particles,
    // decals and sky"): what each shows, and a level's placed decals.
    api.register(Box::new(super::fx::Fx::default()));
    // An effect as a timeline, and shaders as nodes and wires, read and
    // edited as documents (agent-api-methods-assets.md, "Effects and
    // shaders as documents").
    api.register(Box::new(super::effect::Effect));
    api.register(Box::new(super::shader_graph::ShaderGraph::default()));
    // The Shader tab (rich editors S1): a shad's slots read and written
    // through tag.set, and the material drawn alone (app::shader).
    api.register(Box::new(super::shader::Shader::default()));
    // The visual bible reference cards: list, read, check and capture
    // (docs/apps/studio/visual-bible.md).
    api.register(Box::new(super::reference::Reference::default()));
    api.register(Box::new(super::nav::Navigation));
    // The Navigation layers' data: the game's pathfinding, the bots' mesh
    // and spots, and a pick.
    api.register(Box::new(super::nav_mesh::NavMesh));
    api.register(Box::new(super::jobs::JobApi));
    // What is made of the disc in the background (Getting ready).
    api.register(Box::new(super::ready_work::ReadyApi));
    // What was changed during play: listed, kept and put back.
    api.register(Box::new(super::play_changes::PlayChangesApi));
    // Home's content: the disc folder's sources and their installs.
    api.register(Box::new(super::content::ContentApi));
    // The Games page's list, and its conversions: what was made, gaps and logs.
    api.register(Box::new(super::games::GamesApi));
    api.register(Box::new(super::imports::ImportsApi));
    // The Extract tool: tags out as standard files.
    api.register(Box::new(super::extract::ExtractApi));
    api.register(Box::new(super::campaign_evolved_import::EvolvedImportApi));
    api.register(Box::new(super::sandbox_preview::SandboxPreview));
    api.register(Box::new(crate::sandbox_library::Library));
    api.register(Box::new(super::sandbox_design::Design));
    // The Links column, the Library, the Live lens and the Timeline (read-only).
    api.register(Box::new(super::bench::Bench));
    // What fills the Tags home beside the tree: Continue, a folder's gallery.
    api.register(Box::new(super::tags_side::TagsSideApi));
    // The World's source, a placement moved, and the Engine bench.
    api.register(Box::new(super::world::WorldApi));
    // The Light tool's dial sets and A|B, term views and light inspector.
    api.register(Box::new(super::light_tools::LightToolsApi));
    // The Lighting tool: every light of the level, one edited, placements.
    api.register(Box::new(super::lighting::LightingApi));
    // The Pose page: a character posed, its face, presets and the stage.
    api.register(Box::new(super::pose::PoseApi::default()));
    // The Sky tool's time of day: time of day and cycle type.
    api.register(Box::new(super::environment::EnvApi));
    // The 3D sky's preset library: sky.list, .get, .set, .revert, .save, .new.
    api.register(Box::new(super::sky::SkyApi));
    // Scatter and launchers: the Scenario lens's placement power tools.
    api.register(Box::new(super::path::PathApi));
    api.register(Box::new(super::place::PlaceApi));
    // palettes.*: the disc's things by palette, favourites and last placed.
    api.register(Box::new(super::palettes::PalettesApi));
    // other_games.*: what Halo 1 and Halo 3 have to place.
    api.register(Box::new(super::other_games::OtherGamesApi));
    // level.picture.*: the picture and the words the game lists a level by.
    api.register(Box::new(super::level_picture::LevelPictureApi));
    // The Water tool: surfaces placed on any open level (app::water).
    api.register(Box::new(super::water::WaterApi));
    // The level's own sky and water (app::environment::level_sky, level_water).
    api.register(Box::new(super::level_sky::LevelSkyApi));
    // One pick for the whole look of the level (app::mood).
    api.register(Box::new(super::level_mood::LevelMoodApi));
    api.register(Box::new(super::skybox::SkyboxApi));
    api.register(Box::new(super::skybox_list::SkyboxListApi));
    api.register(Box::new(super::skybox_place::SkyboxPlaceApi));
    api.register(Box::new(super::skybox_view::SkyboxViewApi));
    api.register(Box::new(super::level_water::LevelWaterApi));
    // Its air and its mist (app::level_fog).
    api.register(Box::new(super::fog::FogApi));
    // Ground and Paint: the level's own height sheet (app::terrain).
    api.register(Box::new(super::terrain::TerrainApi));
    // view.aim: where the owner looks, the assistant's context every turn.
    api.register(Box::new(super::aim::AimApi));
    // tag.search: tags by plain words, name, type and game, across every
    // game's tags.
    api.register(Box::new(super::tag_search::TagSearch));
    // The Inspect tool's pick, the Face lens's Draft and the strip's time.
    api.register(Box::new(super::inspect::InspectApi));
    // world.pick: the World's hover and click of anything the game drew.
    api.register(Box::new(super::world_pick::WorldPickApi));
    // studio.perf: the window's frame timing (crate::perf).
    api.register(Box::new(super::perf::Perf));
    // studio.threads: CPU per thread name since the last call.
    api.register(Box::new(super::perf::Threads::default()));
    // studio.update and studio.restart: a newer Studio or game on disk.
    api.register(Box::new(super::update::Update));
    // game.rebuild: the engine edit loop (app::rebuild, play::rebuild).
    api.register(Box::new(super::rebuild::Rebuild));
    // view.compare_renderers: the level drawn alone against the game's
    // picture (play::level_view::compare).
    api.register(Box::new(super::compare_renderers::CompareRenderers));
    // ground.status and ground.build: the open map's AI ground
    // (app::ground).
    api.register(Box::new(super::ground::Ground));
    // siege.layout: the Siege layout recipe over the open map.
    api.register(Box::new(super::siege::Siege));
    // Playtest's static checks over the open map (app::playtest_static).
    api.register(Box::new(super::playtest::Playtest::new()));
    api.register(Box::new(super::play_check::PlayCheckApi));
    // Training clankers (app::training).
    api.register(Box::new(super::training::TrainingApi));
    // The Tags tool's browsing (shared caches), resources and tag bundles.
    api.register(Box::new(super::tag_io::TagIo));
    // Sound audition: decode, play and the waveform of a snd! tag.
    api.register(Box::new(super::sound::Sound));
    // The Sound screen: sounds of many tracks (docs/tools/sound-edit/
    // sound-editor.md).
    api.register(Box::new(super::mix::Mix));
    // The music editor (looping sounds) and the lipsync keys over a
    // permutation's mouth curve (docs/apps/studio/rich-editors.md).
    api.register(Box::new(super::lsnd::Lsnd));
    api.register(Box::new(super::lipsync::Lipsync::default()));
    // The Lips screen: a line's words and the mouth that says them
    // (docs/apps/studio/lips.md).
    api.register(Box::new(super::lips::Lips));
    // Motion capture: the takes, and the clip one becomes
    // (docs/apps/studio/mocap.md).
    #[cfg(feature = "native")]
    api.register(Box::new(super::mocap::Mocap));
    // A person's own lips on a line (docs/apps/studio/face-page.md).
    #[cfg(feature = "native")]
    api.register(Box::new(super::faces::Faces));
    // Short films: what is in one, every change to it, and its video
    // (docs/apps/studio/short-film.md).
    #[cfg(feature = "native")]
    api.register(Box::new(super::film::ShortFilm));
    api.register(Box::new(super::tags::TagGraph));
    // The Recordings tool (read): recording.list and recording.read.
    api.register(Box::new(super::recordings::Recordings));
    // The Cinematics panel: the open map's cutscenes, camera points and
    // their play in the paired game (docs/apps/studio/cinematics.md).
    api.register(Box::new(super::cinematics::Cinematics));
    // Camera tracks: the trak editor, JMA import, checks, assignment and
    // the paired game's preview (docs/apps/studio/camera-tracks.md).
    api.register(Box::new(super::camera_track::CameraTracks));
    // The Encounters editor: a campaign level's squads, spawns, zones,
    // areas, firing positions and orders (docs/apps/studio/encounters.md).
    api.register(Box::new(super::encounters::Encounters));
    // The Creature tool: the level's flocks and herds
    // (docs/apps/studio/creatures.md).
    api.register(Box::new(super::creatures::Creatures));
    // The Event tool: the level's events, in the open game type script
    // (docs/apps/studio/events.md).
    api.register(Box::new(super::events::Events));
    // The Font editor: Halo 2's packed fonts (docs/apps/studio/fonts.md).
    api.register(Box::new(super::fonts::Fonts));
    api.register(Box::new(super::controls::Controls));
    // Films & Screenshots: the owner's films and screenshots, and the film
    // player (docs/apps/studio/films.md).
    api.register(Box::new(super::films::Films));
    // menu.read, menu.set and menu.scene: the main menu's screens as
    // elements, edited through the UI Screens tool, and their 3D scene
    // (docs/apps/studio/main-menu.md).
    api.register(Box::new(super::menu::Menu));
    // strings.list: every unic string by name and language, searched.
    api.register(Box::new(super::strings::Strings));
    // string_id.*: the map's names, what uses them, rename and merge.
    api.register(Box::new(super::string_ids::StringIds));
    // tag.level.*: values for the open level alone (app/level_values.rs).
    api.register(Box::new(super::level_values::LevelValues));
    // globals.*: the globals by what each value does; limits.*: how near the
    // level is to what a game holds (app/globals.rs, app/limits.rs).
    api.register(Box::new(super::globals::Globals));
    api.register(Box::new(super::globals::Limits));
    // tag.own.*: a tag of its own for one use (app/own_tags.rs).
    api.register(Box::new(super::own_tags::OwnTags));
    // model.damage.read: what damage does to a model (app/model_damage.rs).
    api.register(Box::new(super::model_damage::ModelDamage));
    // model.look.*: a look with its own health (app/model_view/own_health.rs).
    api.register(Box::new(super::model_looks::ModelLooks));
    api.register(Box::new(super::model_bumps::ModelBumps));
    api.register(Box::new(super::model_start::ModelStart));
    api.register(Box::new(super::model_file::ModelFile));
    api.register(Box::new(super::model_build::ModelBuild));
    api.register(Box::new(super::model_wrap::ModelWrap));
    api.register(Box::new(super::model_bench::ModelBench));
    // preview.try: a tag tried in the game (play/try_it.rs).
    api.register(Box::new(super::try_it::TryIt));
    // studio-hud: the HUD tool's HUDs, widgets, picture, checks and state strip.
    api.register(Box::new(super::hud::Hud));
    // Menus and HUD: the page's view, what it is drawn at, its screens and their strings.
    api.register(Box::new(super::menus::Menus));
    // The HUD bench's kit elements, files of the checkout (api/hud_kit.rs).
    api.register(Box::new(super::hud_kit::HudKit));
    // studio-modeling: the Modeling tool's targets, meshes, edits and check.
    api.register(Box::new(super::geometry::Geometry));
    // The BSP area picker: area.list, area.select, area.mode, area.hover.
    api.register(Box::new(super::areas::Areas));
    api.register(Box::new(super::bsp_mesh::BspMesh));
    // The whole BSP as one mesh: bsp.whole.*.
    api.register(Box::new(super::bsp_whole::BspWhole));
    // The clipboard, the drops and the shortcut table (app::interact,
    // app::shortcuts).
    api.register(Box::new(super::interact::Interact));
    // The Textures tool: the open map's bitmaps, paint, import and export.
    api.register(Box::new(super::bitmaps::Bitmaps));
    // ai.*: the shared AI layer's providers, jobs, budget and provenance.
    api.register(Box::new(super::ai::AiApi));
    // Image generation: a picture made for a bitmap slot, applied,
    // accepted or discarded through the Textures tool (app::image_gen).
    api.register(Box::new(super::image_gen::ImageGenApi));
    // Asset makers: make one like this, make with code.
    api.register(Box::new(super::asset_maker::AssetMaker));
    // The assistant's conversations, and its questions for the owner.
    api.register(Box::new(super::assistant::AssistantApi));
    // Guilty Spark, who points at what is on screen (app::spark).
    api.register(Box::new(super::spark::SparkApi));
    // The link to the user's Codex account, and New asset made with it.
    api.register(Box::new(super::codex::CodexApi));
    api.register(Box::new(super::new_asset::NewAssetApi));
    // asset.*: a new vehicle, weapon or skybox, one step at a time (app/asset_docs.rs).
    api.register(Box::new(super::asset_flow::AssetFlowApi));
    // review.*: work left for the owner's verdict in History
    // (app::review).
    api.register(Box::new(super::review::ReviewApi));
    // The Scripts tool: the open map's scripts read, links and builtins.
    api.register(Box::new(super::scripts::Scripts));
    // game.*, the link half: the one session's find, connect, play, edit and control (play::session).
    api.register(Box::new(super::game_link::GameLink));
    // vr.bench.*: the Game panel's VR bench (play::vr_bench).
    api.register(Box::new(super::vr_bench::VrBench));
    // vr.editor.*: the VR editor page's graphics, headset stream, body
    // orbit, weapon, keys and record (play::vr_editor).
    api.register(Box::new(super::vr_editor::VrEditor));
    api.register(Box::new(super::mirror::Mirror));
    // game.*: the Game panel's picture of the paired game (play::picture).
    api.register(Box::new(super::game::Game));
    // game.preview, game.audio, game.result: content shown in the paired
    // game and read back (api::preview).
    api.register(Box::new(super::preview::Preview::default()));
    // tune.*: typed tag edits sent to the paired game with the refresh
    // each needs, waited on (api::tune).
    api.register(Box::new(super::tune::Tune::default()));
    // director.*: watch the paired Firefight game, then nudge it
    // (api::director).
    api.register(Box::new(super::director::DirectorApi));
    // The game type script editor: open, check, save and reload a .rules
    // script (app::rules_edit).
    api.register(Box::new(super::game_script::GameScript));
    // What the Game types screen does with that script: its options, its
    // light, its scenarios and its language (app::rules_edit's form, cases).
    api.register(Box::new(super::game_type_script::GameTypeScript));
    api.register(Box::new(super::game_type_steps::GameTypeSteps));
    // The tag workspace's projects and edit files over the tree
    // (workspace::project, workspace::edits).
    api.register(Box::new(super::projects::Projects));
    // The content stage on the own game (play::stage).
    api.register(Box::new(super::stage::Stage));
    // The open map's retail screen edits written as retail edit files
    // (boot::ui_kit::retail_edits).
    api.register(Box::new(super::ui_export::UiExport));
    // A setting row on a page of the UI package (content/ui/settings).
    api.register(Box::new(super::ui_setting::UiSetting));
    // The Screen bench's screens, flow and the owner's three rules (api/ui_rules.rs).
    api.register(Box::new(super::ui_rules::UiRules));
    // How every screen links to the others, the ways between two and what is
    // wrong with them (app::ui_flow).
    api.register(Box::new(super::ui_flow::UiFlow));
    // uik-edit: the UI Screens tool's canvas edits, undo, save and filmstrip
    // (app::ui_screens::edit).
    api.register(Box::new(super::ui_edit::UiEdit));
    // A retail screen's tag edits past a rect: a block hidden or copied,
    // a string ID set (app::ui_screens::edit::retail_tag).
    api.register(Box::new(super::ui_retail::UiRetail));
    // Content checks: a sound's levels against the map's, our screens and
    // HUDs checked, and every check in one list (check.run).
    api.register(Box::new(super::sound_measure::SoundMeasure));
    // import.sound: a WAV added to a package as a `sound` item.
    api.register(Box::new(super::import::Import));
    // import.slot and slot.preview: one PNG into one material slot.
    api.register(Box::new(super::slot_art::SlotArt));
    // sound.edit, sound.render and sound.permutation: a package sound's
    // waveform edits and permutation files.
    api.register(Box::new(super::sound_edit::SoundEdit));
    api.register(Box::new(super::pixels::Pixels));
    api.register(Box::new(super::ui_check::UiCheck));
    api.register(Box::new(super::checks::Checks));
    // model.*: objects' models read, rendered (ground, third and first
    // person) and checked as content, Pogo kit maps included.
    api.register(Box::new(super::models::Models::default()));
    // markers.*: the open map's game type markers listed, and the marker
    // shapes rendered on a grid with no map.
    api.register(Box::new(super::markers::Markers::default()));
    // tool.*: the viewport's tool options (nudge, gravity, snaps, random
    // turns), a nudge, a drop and a placement with them, and the readout.
    api.register(Box::new(super::tool_options::Tools));
    // blockout.*: a block-out definition drawn with its dev plates, the
    // contact sheet of every shape, and a definition described.
    api.register(Box::new(super::blockout::Blockout::default()));
    // blockout.gauges, .measure, .get and .build: a level's brushes judged
    // against the base's gauges and built into its map.
    api.register(Box::new(super::blockout_doc::BlockoutDoc));
    // structure.import, .get and .export: a mesh file as a map's structure,
    // what was imported, and a structure BSP written as a GLB.
    api.register(Box::new(super::structure::Structure));
    // join.*: what goes between two things of the open map, straight across,
    // made by the caller or asked of a model.
    api.register(Box::new(super::join::Joins));
    api.register(Box::new(super::upscale::Upscale));
    // building.*: buildings made of the disc's whole structures, offered,
    // changed in hand and stood in the open map.
    api.register(Box::new(super::building::Building));
    // blockout.mode, .add, .set and .remove: the brushes edited as block-out
    // mode edits them, one undo step an edit, the Draft preview rebuilt.
    api.register(Box::new(super::blockout_edit::BlockoutEdit));
    // plan.*: the block-out's plan, proposals generated from it, and Accept
    // as one undo step of the block-out.
    api.register(Box::new(super::plan::Plans));
    // concept.*: one pinned view's passes, a painting of its clay, read
    // back; Choose and Accept are the owner's, in the window
    // (docs/apps/studio/concepts.md).
    api.register(Box::new(super::concepts::ConceptApi));
    // Chosen concept to look (docs/apps/studio/concepts.md, "Flow 3").
    api.register(Box::new(super::look::LookApi));
    #[cfg(all(feature = "native", debug_assertions))]
    api.register(Box::new(super::look_values::LookValues));
    // The Light tool's bake, the paired game's lightmap reload and the
    // map's lightmap recipe (docs/apps/studio/light-lens.md, "Bake").
    api.register(Box::new(super::light_bake::LightBakeApi));
    // anim.*: a jmad's animations listed and one posed on the model that
    // uses it (app::anim), the Clip screen's own path.
    api.register(Box::new(super::anim::Anim::default()));
    // The Announcer: a line said by a voice, made a clip and kept
    // (app::announcer).
    api.register(Box::new(super::voice::Voice));
    // Voices: game characters cloned from the disc: datasets, the local
    // model's jobs and lines (app::voices).
    api.register(Box::new(super::voice_clone::VoiceClone));
    // New lines: a character's clone says a line the disc lacks, the assistant
    // writes it, Keep adds it to the package (app::new_line).
    api.register(Box::new(super::voice_newline::VoiceNewLine));
    api.register(Box::new(super::voice_screen::VoiceScreen));
    api.register(Box::new(super::voice_teach::VoiceTeach));
    // voice.inventory: what the sources hold for voice datasets, read only
    // (app::voice_inventory).
    api.register(Box::new(super::voice_inventory::VoiceInventory));
    // map.new: File > New scenario, a starter map built and opened
    // (app::new_map, starter_map).
    api.register(Box::new(super::new_map::NewMap));
    // map.check, map.export: what the open level is on the original Xbox, and
    // its file for that game or this one (app::xbox).
    api.register(Box::new(super::xbox::XboxMap));
    // device.*: playing on the person's own devices (app::device_hub).
    api.register(Box::new(super::devices::Devices));
    api.register(Box::new(super::scenery::Scenery));
    // history.*: the authoring folder's Git history, status, diff, stage,
    // commit, restore and per-asset log (workspace::history).
    api.register(Box::new(super::history::History));
}
