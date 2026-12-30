//! The pages, each with the state it is pressed in: the invented level, tags
//! and package the other tests have, and nothing of the disc's.

use std::path::Path;

use scenario_edit::{BlockKind, fixture};
use tags::registry::Registry;
use tags::repo::TagKey;

use crate::app::dialogs::DialogError;
use crate::app::graph::Address;
use crate::app::shell::Dest;
use crate::app::shell_tests::level_app;
use crate::app::tag_api::{read_tag, set_field};
use crate::app::tag_tests::{app_with_registry, weap_id};
use crate::app::terrain::sheet::Recipe;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, Doc};

/// How a page comes to the front once its window is drawn.
#[derive(Clone, Copy)]
pub(super) enum Go {
    /// It is there already.
    Here,
    /// By its key (`App::open_page`).
    To(&'static str),
    /// The level, with this tool in hand.
    With(WorldTool),
    /// By its id in `app::dialogs`, over the page in front.
    Dialog(&'static str),
    Do(fn(&mut App) -> Result<(), String>),
}

impl Go {
    pub(super) fn run(self, app: &mut App) -> Result<(), String> {
        match self {
            Go::Here => Ok(()),
            Go::To(key) => app.open_page(key),
            Go::With(tool) => app.take_world_tool(tool),
            Go::Dialog(id) => dialog(app, id, &serde_json::Value::Null),
            Go::Do(does) => does(app),
        }
    }
}

/// Opens the dialog `id` with `fields` filled in.
fn dialog(app: &mut App, id: &str, fields: &serde_json::Value) -> Result<(), String> {
    app.dialog_set(id, true, fields, true).map(|_| ()).map_err(|why| match why {
        DialogError::Unknown(why) | DialogError::Refused(why) | DialogError::Invalid(why) => why,
    })
}

#[derive(Clone, Copy)]
pub(super) struct Page {
    /// Its table's file, and what [`super::EXCEPT`] calls it.
    pub name: &'static str,
    pub title: &'static str,
    /// The program with what the page needs open in it.
    pub app: fn(&Path) -> App,
    pub go: Go,
    /// A page that has the same parts round it (the bars, the level's own
    /// panes). They are pressed once, on a page that keeps them
    /// ([`Page::shared`]), and left out here.
    pub beside: Option<Go>,
    /// This page is those parts.
    pub shared: bool,
    /// A page that takes long is pressed by several tests at once: which this
    /// is, from 0, and how many there are ([`super::part`]).
    pub part: (usize, usize),
}

impl Page {
    /// Its table's file, by its name alone.
    pub(super) fn table(&self) -> String {
        match self.part {
            (_, 1) => self.name.to_owned(),
            (which, _) => format!("{}-{}", self.name, which + 1),
        }
    }
}

const PAGE: Page = Page { name: "", title: "", app: empty, go: Go::Here, beside: None, shared: false, part: (0, 1) };

/// The level, for the tests of the menus.
pub(super) const LEVEL: Page = Page { app: level, ..PAGE };

/// Nothing open.
fn empty(room: &Path) -> App {
    let mut app = App::new();
    app.set_data_root(room.join("data"));
    app
}

fn opened(room: &Path, bytes: Vec<u8>) -> App {
    let map = room.join("example.map");
    std::fs::write(&map, bytes).unwrap();
    let mut app = empty(room);
    app.edits_to_target();
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetAllowGrowth(true));
    app
}

/// The invented level, its first weapon picked.
fn level(room: &Path) -> App {
    let mut app = opened(room, fixture::fixture());
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    app
}

/// The invented level on ground of its own, flat at 1, from -32 to 32 each way.
fn ground(room: &Path) -> App {
    let mut app = level_app(room);
    app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 1.0, steps: Vec::new(), pools: Vec::new() }).unwrap();
    for _ in 0..200 {
        app.desk_mut().terrain_tick();
        if app.terrain.opening().is_none() {
            return app;
        }
    }
    panic!("the ground is still opening");
}

/// A level whose shape can be worked on: one room, a floor of two faces.
fn room_of_faces(room: &Path) -> App {
    opened(room, fixture::fixture_with_textured_level())
}

fn squads(room: &Path) -> App {
    opened(room, fixture::fixture_with_encounters_at_end())
}

/// The invented level's weapon in the tag editor, over the tests' own list of
/// what a weapon has.
fn weapon(app: &mut App) -> Result<(), String> {
    app.dispatch(Action::OpenDoc(Doc::Tag(weap_id())));
    Ok(())
}

/// An invented level opened over every layout the build knows, for the pages
/// of its tags.
fn tags_of(room: &Path, bytes: Vec<u8>) -> App {
    let mut app = app_with_registry(room, bytes, Registry::builtin()).0;
    app.dispatch(Action::SetAllowGrowth(true));
    app.audition.headless = true;
    app
}

/// A floor, its shader and the picture on it.
fn textures(room: &Path) -> App {
    tags_of(room, fixture::fixture_with_textured_bsp())
}

/// A line of dialogue with a mouth.
fn spoken(room: &Path) -> App {
    tags_of(room, crate::api::sound::tests::spoken_map())
}

/// Two effects.
fn effects(room: &Path) -> App {
    tags_of(room, crate::api::effect::tests::burst_map())
}

/// A stickman with a model, its looks and an animation graph, and a gun.
fn stickman(room: &Path) -> App {
    tags_of(room, crate::api::anim::tests::anim_map_parts(true, true, &["gun"], &|_, _| ()))
}

/// The first tag of `group` in front, on `lens`.
fn first(app: &mut App, group: &[u8; 4], lens: &str) -> Result<(), String> {
    let found = app.shown_tags().tags().iter().find(|t| t.group.0 == *group).map(|t| TagKey::new(t.group, t.name.as_str()));
    let key = found.ok_or_else(|| format!("the invented level has no {}", String::from_utf8_lossy(group)))?;
    app.go(Dest::Hop { address: Address::tag(&key), lens: lens.to_owned() })
}

/// The shader's changes, with one number of it changed.
fn changes_of_a_shader(app: &mut App) -> Result<(), String> {
    first(app, b"shad", "data")?;
    let doc = app.shown_tags();
    let id = doc.tags().iter().find(|t| t.group.0 == *b"shad").map(|t| t.id).ok_or("the invented level has no shader")?;
    let read = read_tag(doc, id)?;
    let numbers = read["fields"].as_object().into_iter().flatten().filter_map(|(name, value)| Some((name, value.as_i64()?)));
    let edit = numbers.into_iter().find_map(|(name, n)| set_field(doc, id, name, &serde_json::json!(n + 1)).ok());
    app.dispatch(Action::Tag(edit.ok_or("no number of the shader can be changed")?));
    first(app, b"shad", "changes")
}

/// One test a page, so that nextest runs them side by side.
macro_rules! pages {
    ($($test:ident: $name:literal, $title:literal, $app:expr, $go:expr, $beside:expr;)*) => {
        $(#[test]
        fn $test() {
            super::every_control_of(&Page { name: $name, title: $title, app: $app, go: $go, beside: $beside, ..PAGE });
        })*

        const WHOLE: &[&str] = &[$($name),*];
    };
}

/// The pages that take more than a minute or two: a rebuild for each press is
/// half a second to two. One test for each word in the brackets.
macro_rules! split_pages {
    ($($test:ident [$($part:ident)+]: $name:literal, $title:literal, $app:expr, $go:expr, $beside:expr;)*) => {
        $(mod $test {
            use super::*;

            const PARTS: &[&str] = &[$(stringify!($part)),+];

            $(#[test]
            fn $part() {
                let which = PARTS.iter().position(|part| *part == stringify!($part)).unwrap();
                let page = Page { name: $name, title: $title, app: $app, go: $go, beside: $beside, part: (which, PARTS.len()), ..PAGE };
                crate::headless::hits::every_control_of(&page);
            })+
        })*

        const SPLIT: &[&str] = &[$($name),*];
    };
}

#[test]
fn each_page_has_a_table_of_its_own() {
    let mut names = [WHOLE, SPLIT, &["frame"]].concat();
    names.sort_unstable();
    names.windows(2).for_each(|two| assert_ne!(two[0], two[1], "one table for two pages"));
}

/// Would fail if the parts of a page were left with nothing to press, or a
/// control moved to another test when a page got one more.
#[test]
fn a_page_is_split_by_the_names_of_its_controls() {
    let ids: Vec<_> = (0..200).map(|n| format!("pane-outliner/row-{n}")).collect();
    for of in 1..=6 {
        for which in 0..of {
            let here = ids.iter().filter(|id| super::part(id, of) == which).count();
            assert!(here > 100 / of && here < 400 / of + 1, "part {which} of {of} has {here}");
        }
    }
    assert_eq!(super::part("world/select", 1), 0);
}

const SELECT: Option<Go> = Some(Go::With(WorldTool::Select));
const SHORTCUTS: Option<Go> = Some(Go::To("shortcuts"));
/// The bar round a tag is pressed once, on the form of it.
const SHADER_FORM: Option<Go> = Some(Go::Do(|app| first(app, b"shad", "data")));
const SOUND_FORM: Option<Go> = Some(Go::Do(|app| first(app, b"snd!", "data")));
const GRAPH_FORM: Option<Go> = Some(Go::Do(|app| first(app, b"jmad", "data")));

/// The bars round every page: the menus, the toolbar, the tabs and the foot.
fn the_frame(which: usize) {
    super::every_control_of(&Page {
        name: "frame", title: "Round every page", app: level, go: Go::To("shortcuts"), beside: Some(Go::To("history")), shared: true, part: (which, 4),
    });
}

#[test]
fn the_frame_one() {
    the_frame(0);
}

#[test]
fn the_frame_two() {
    the_frame(1);
}

#[test]
fn the_frame_three() {
    the_frame(2);
}

#[test]
fn the_frame_four() {
    the_frame(3);
}

pages! {
    world_ground: "world-ground", "Ground", ground, Go::With(WorldTool::Ground), SELECT;
    world_paint: "world-paint", "Paint", ground, Go::With(WorldTool::Paint), SELECT;
    world_place: "world-place", "Place", level, Go::With(WorldTool::Place), SELECT;
    world_path: "world-path", "Paths", ground, Go::With(WorldTool::Path), SELECT;
    world_volume: "world-volume", "Volumes", level, Go::With(WorldTool::Volume), SELECT;
    world_sky: "world-sky", "Sky", ground, Go::With(WorldTool::Sky), SELECT;
    world_fog: "world-fog", "Fog and mist", ground, Go::With(WorldTool::Fog), SELECT;
    world_light: "world-light", "Lights", ground, Go::With(WorldTool::Light), SELECT;
    world_geometry: "world-geometry", "Geometry", room_of_faces, Go::With(WorldTool::Geometry), SELECT;
    world_building: "world-building", "Buildings", ground, Go::With(WorldTool::Building), SELECT;
    world_creature: "world-creature", "Creatures", level, Go::With(WorldTool::Creature), SELECT;
    world_event: "world-event", "Events", level, Go::With(WorldTool::Event), SELECT;
    world_sound: "world-sound", "Sounds of the level", level, Go::With(WorldTool::Sound), SELECT;
    world_decal: "world-decal", "Decals", level, Go::With(WorldTool::Decal), SELECT;
    world_camera: "world-camera", "Cameras", level, Go::With(WorldTool::Camera), SELECT;
    world_slice: "world-slice", "Slice", level, Go::With(WorldTool::Slice), SELECT;
    world_join: "world-join", "Join", level, Go::With(WorldTool::Join), SELECT;
    world_measure: "world-measure", "Measure", level, Go::With(WorldTool::Measure), SELECT;
    world_inspect: "world-inspect", "Inspect", level, Go::With(WorldTool::Inspect), SELECT;
    scripts: "scripts", "Level scripts", level, Go::To("scripts"), SHORTCUTS;
    cinematics: "cinematics", "Cinematics", level, Go::To("cinematics"), SHORTCUTS;
    skybox: "skybox", "Skybox", level, Go::To("sky"), SHORTCUTS;
    tag_bytes: "tag-bytes", "A tag in its bytes", textures, Go::Do(|app| first(app, b"shad", "bytes")), SHADER_FORM;
    tag_changes: "tag-changes", "What is changed in a tag", textures, Go::Do(changes_of_a_shader), SHADER_FORM;
    tag_material: "tag-material", "Material", textures, Go::Do(|app| first(app, b"shad", "primary")), SHADER_FORM;
    tag_face: "tag-face", "My face", spoken, Go::Do(|app| first(app, b"snd!", "face")), SOUND_FORM;
    tag_model: "tag-model", "Model", stickman, Go::Do(|app| first(app, b"mode", "primary")), GRAPH_FORM;
    home: "home", "Home", empty, Go::To("home"), SHORTCUTS;
    getting_ready: "getting-ready", "Getting ready", empty, Go::To("getting-ready"), SHORTCUTS;
    vr: "vr", "VR", level, Go::To("vr"), SHORTCUTS;
    session: "session", "The running game", level, Go::To("session"), SHORTCUTS;
    rendering: "rendering", "The running game's picture", level, Go::To("rendering"), SHORTCUTS;
    objects: "objects", "The running game's objects", level, Go::To("objects"), SHORTCUTS;
    profiler: "profiler", "Profiler", level, Go::To("profiler"), SHORTCUTS;
    devices: "devices", "Devices", empty, Go::To("devices"), SHORTCUTS;
    games: "games", "Games", empty, Go::To("games"), SHORTCUTS;
    pose: "pose", "Rig", level, Go::To("pose"), SHORTCUTS;
    mocap: "mocap", "Motion capture", level, Go::To("mocap"), SHORTCUTS;
    short_film: "short-film", "Short films", level, Go::To("short-film"), SHORTCUTS;
    extract: "extract", "Extract", level, Go::To("extract"), SHORTCUTS;
    films: "films", "Captures", empty, Go::To("films"), SHORTCUTS;
    fonts: "fonts", "Fonts", level, Go::To("fonts"), SHORTCUTS;
    controls: "controls", "Cursors and buttons", level, Go::To("controls"), SHORTCUTS;
    make: "make", "Make", level, Go::To("make"), SHORTCUTS;
    history: "history", "History", level, Go::To("history"), SHORTCUTS;
    new_asset: "new-asset", "New picture", level, Go::To("new-asset"), SHORTCUTS;
    generate_lightmaps: "generate-lightmaps", "Generate lightmaps", level, Go::To("generate-lightmaps"), SHORTCUTS;
    level_checks: "level-checks", "Level checks", level, Go::To("level-checks"), SHORTCUTS;
    settings: "settings", "Settings", empty, Go::To("settings"), SHORTCUTS;
    campaigns: "campaigns", "Campaigns", empty, Go::To("campaigns"), SHORTCUTS;
    playlists: "playlists", "Playlists", empty, Go::To("playlists"), SHORTCUTS;
    game_content: "game-content", "Game types", empty, Go::To("game-content"), SHORTCUTS;
    package: "package", "Package", level, Go::Do(|app| { app.open_working_package(); Ok(()) }), SHORTCUTS;
    dialog_new_level: "dialog-new-level", "New level", level, Go::Dialog("new-map"), SELECT;
    dialog_new_asset: "dialog-new-asset", "New vehicle, weapon or skybox", level, Go::Dialog("asset-new"), SELECT;
    dialog_new_tag: "dialog-new-tag", "New tag", level, Go::Dialog("new-tag"), SELECT;
    dialog_export: "dialog-export", "Export level", level, Go::Dialog("export-level"), SELECT;
    dialog_play_setup: "dialog-play-setup", "Play setup", level, Go::Dialog("play-setup"), SELECT;
    dialog_open: "dialog-open", "Open", level, Go::Dialog("scenarios"), SELECT;
    dialog_open_package: "dialog-open-package", "Open package", level, Go::Dialog("open-package"), SELECT;
    dialog_bring: "dialog-bring", "Bring into", level, Go::Do(|app| dialog(app, "bring", &serde_json::json!({ "tag": r"weap:objects\test\blaster" }))), SELECT;
    dialog_about: "dialog-about", "About", empty, Go::Dialog("about"), Some(Go::Here);
}

split_pages! {
    world [one two three]: "world", "The level, with nothing but the pointer", level, Go::With(WorldTool::Select), SHORTCUTS;
    world_water [one two three]: "world-water", "Water", ground, Go::With(WorldTool::Water), SELECT;
    world_squad [one two]: "world-squad", "Squads", squads, Go::With(WorldTool::Squad), SELECT;
    tag [one two]: "tag", "A tag's values", level_app, Go::Do(weapon), SHORTCUTS;
    tag_form [one two]: "tag-form", "Every field of a tag", textures, Go::Do(|app| first(app, b"shad", "data")), SHORTCUTS;
    tag_picture [one two]: "tag-picture", "Picture", textures, Go::Do(|app| first(app, b"bitm", "primary")), SHADER_FORM;
    tag_sound [one two]: "tag-sound", "Sound", spoken, Go::Do(|app| first(app, b"snd!", "primary")), SOUND_FORM;
    tag_lips [one two]: "tag-lips", "Lips", spoken, Go::Do(|app| first(app, b"snd!", "mouth")), SOUND_FORM;
    tag_effect [one two three]: "tag-effect", "Effect", effects, Go::Do(|app| first(app, b"effe", "primary")), Some(Go::Do(|app| first(app, b"effe", "data")));
    tag_setup [one two]: "tag-setup", "A model and its looks", stickman, Go::Do(|app| first(app, b"hlmt", "primary")), GRAPH_FORM;
    tag_animation [one two three]: "tag-animation", "Animation", stickman, Go::Do(|app| first(app, b"jmad", "primary")), GRAPH_FORM;
    guide [one two]: "guide", "Guide", empty, Go::To("guide"), SHORTCUTS;
    strings [one two three four]: "strings", "Words", level, Go::To("strings"), SHORTCUTS;
    shortcuts [one two three four five six seven eight nine ten eleven twelve]: "shortcuts", "Keys", empty, Go::To("shortcuts"), Some(Go::To("history"));
    training [one two]: "training", "Bots and training", level, Go::To("training"), SHORTCUTS;
    rules [one two]: "rules", "Game type rules", level, Go::Do(|app| { app.rules.open_starter("slayer")?; app.open_page("rules") }), SHORTCUTS;
    skulls [one two three]: "skulls", "Skulls", empty, Go::To("skulls"), SHORTCUTS;
    menus [one two three four five six]: "menus", "Menus", empty, Go::To("ui"), SHORTCUTS;
    hud [one two three four]: "hud", "HUD", level, Go::To("hud"), SHORTCUTS;
    library [one two three]: "library", "Library", level, Go::To("tags"), SHORTCUTS;
}
