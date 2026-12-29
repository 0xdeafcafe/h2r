//! The document tabs without a window (docs/apps/studio/studio-redesign.md,
//! "The shell"), on the scenario crate's invented cache with invented
//! weapon and item layouts (no game data).
use std::path::{Path, PathBuf};

use map::{FourCC, TagId};
use scenario_edit::{BlockKind, fixture};
use serde_json::{Value, json};
use tags::registry::Registry;

use super::kinds;
use super::shell::{Body, Dest, LinkPage, Page, Scope, ScopeState, tool_for};
use super::tag_api::set_field;
use super::tag_tests::{self, weap_id};
use super::*;

/// [`tag_tests::registry`]'s weapon, and an item collection with one
/// named field, so two tags of the map take edits.
pub(crate) fn registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\ngroup itmc 0x10 align 4\n",
        )
        .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 u32 value
",
        )
        .unwrap();
        defs.parse_into("test-items", "group itmc 0x10\n  0x0 pad 0x8\n  0x8 u32 count\n  0xc pad 0x4\n")
            .unwrap();
        Registry::build(&schema, &defs)
    })
}

pub(crate) struct Temp(pub PathBuf);
impl Temp {
    pub(crate) fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("h2studio-shell-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app with the invented map open in the Tags tool, over [`registry`].
pub(crate) fn app(t: &Path) -> App {
    tag_tests::app_with_registry(t, tag_tests::map(), registry()).0
}

/// An app with the invented map just opened, over [`registry`]: the level
/// in front in the Scenario tool. [`app`] goes on to ask for the Tags
/// tool, which is Disc's.
pub(crate) fn level_app(t: &Path) -> App {
    tag_tests::opened_with_registry(t, tag_tests::map(), registry()).0
}

pub(crate) fn kit_id() -> TagId {
    fixture::id(3)
}

fn scnr_id() -> TagId {
    fixture::id(1)
}

pub(crate) fn set(app: &mut App, tag: TagId, path: &str, v: Value) {
    let a = set_field(&app.tags, tag, path, &v).unwrap();
    app.dispatch(Action::Tag(a));
    app.dispatch(Action::Tag(TagAction::Seal));
}

fn speed(app: &App) -> f32 {
    let b = app.tags.read(weap_id(), tag_tests::WEAP, 4).unwrap();
    f32::from_le_bytes(b.try_into().unwrap())
}

fn count(app: &App) -> u32 {
    let at = app.tags.tag(kit_id()).unwrap().address + 8;
    let b = app.tags.read(kit_id(), at, 4).unwrap();
    u32::from_le_bytes(b.try_into().unwrap())
}

fn docs(app: &App) -> Vec<Doc> {
    app.tabs().iter().map(|t| t.doc).collect()
}

/// Two tag tabs over one map: each undoes and redoes its own edits, in
/// any order, and a new edit of one keeps the other's redo.
#[test]
fn two_tag_tabs_have_two_undo_stacks() {
    let t = Temp::new("two-stacks");
    let mut app = app(&t.0);
    let (weap, kit) = (Doc::Tag(weap_id()), Doc::Tag(kit_id()));
    let first = count(&app);
    app.dispatch(Action::OpenDoc(weap));
    app.dispatch(Action::OpenDoc(kit));
    assert_eq!(docs(&app), [Doc::Map, weap, kit]);
    assert_eq!(app.front_doc(), Some(kit));
    assert_eq!(
        (app.tool, app.tags.selected),
        (ToolKind::Tags, Some(kit_id()))
    );

    set(&mut app, weap_id(), "speed", json!(4.0));
    set(&mut app, kit_id(), "count", json!(first + 5));
    assert_eq!(app.doc_can(weap), (true, false));
    assert_eq!(app.doc_can(kit), (true, false));

    // The weapon's step is under the kit's newer one: its tab undoes it.
    app.dispatch(Action::FocusDoc(weap));
    assert_eq!(app.tags.selected, Some(weap_id()));
    app.dispatch(Action::Undo);
    assert_eq!(speed(&app), 2.5);
    assert_eq!(count(&app), first + 5, "the kit's edit stays");
    assert_eq!(app.doc_can(weap), (false, true));
    assert_eq!(app.doc_can(kit), (true, false));
    // An undo with nothing in the tab's own stack leaves the other's.
    app.dispatch(Action::UndoDoc(weap));
    assert_eq!(count(&app), first + 5);

    // A new kit edit keeps the weapon's redo.
    set(&mut app, kit_id(), "count", json!(first + 6));
    assert_eq!(app.doc_can(weap), (false, true));
    app.dispatch(Action::Redo);
    assert_eq!(speed(&app), 4.0);

    // The kit's stack, from its tab while the weapon's is in front.
    app.dispatch(Action::UndoDoc(kit));
    assert_eq!(count(&app), first + 5);
    app.dispatch(Action::UndoDoc(kit));
    assert_eq!(count(&app), first);
    assert_eq!(speed(&app), 4.0);
    assert_eq!(app.doc_can(kit), (false, true));
    // A new weapon edit drops the weapon's redo only.
    app.dispatch(Action::UndoDoc(weap));
    set(&mut app, weap_id(), "speed", json!(3.0));
    assert_eq!(app.doc_can(weap), (true, false));
    assert_eq!(app.doc_can(kit), (false, true));
    app.dispatch(Action::RedoDoc(kit));
    assert_eq!(count(&app), first + 5);
}

#[test]
fn switching_documents_restores_the_selected_tags_lens_and_the_level_bench() {
    let dir = Temp::new("tab-bench");
    let mut app = app(&dir.0);
    let doc = Doc::Tag(weap_id());
    app.dispatch(Action::OpenDoc(doc));
    app.dispatch(Action::FocusDoc(doc));
    app.sync_bench();
    let i = app.frame.chain.cursor.unwrap();
    app.frame.chain.links[i].lens = "bytes".into();
    let weapon = app.frame.chain.links[i].clone();

    app.dispatch(Action::FocusDoc(Doc::Map));
    app.sync_bench();
    assert_eq!(app.front_doc(), Some(Doc::Map));
    assert_eq!(app.frame.chain.cursor, app.scenario_link());
    app.dispatch(Action::FocusDoc(doc));
    app.sync_bench();
    assert_eq!(app.front_doc(), Some(doc));
    assert_eq!(app.frame.chain.current(), Some(&weapon));
}

/// Back past the first link is Here: the level is in front, not a tag's page
/// with nothing on it, and forward shows the tag again.
#[test]
fn back_past_the_first_link_shows_the_level() {
    let dir = Temp::new("back-to-here");
    let mut app = app(&dir.0);
    let doc = Doc::Tag(weap_id());
    app.dispatch(Action::OpenDoc(doc));
    app.sync_bench();
    assert_eq!(app.front_doc(), Some(doc));
    let tag = app.frame.chain.current().unwrap().address.clone();
    app.frame.chain.back(Some(None)).unwrap();
    app.sync_bench();
    assert_eq!((app.front_doc(), app.frame.chain.cursor), (Some(Doc::Map), None));
    while app.frame.chain.current().is_none_or(|l| l.address != tag) {
        app.frame.chain.forward().unwrap();
    }
    app.sync_bench();
    assert_eq!(app.front_doc(), Some(doc));
}

/// The scenario tag is the map's own document: opening it brings the
/// map's tab forward in the Scenario tool.
#[test]
fn the_scenario_tag_opens_as_the_maps_tab() {
    let t = Temp::new("scenario");
    let mut app = app(&t.0);
    app.dispatch(Action::OpenDoc(Doc::Tag(scnr_id())));
    assert_eq!(docs(&app), [Doc::Map]);
    assert_eq!(
        (app.front_doc(), app.tool),
        (Some(Doc::Map), ToolKind::Scenario)
    );
}

/// A tag list's single click previews: the next preview takes the same
/// tab, an edit or opening it kept keeps it, and a Cmd-click opens a kept
/// tab beside the front one without moving the front
/// (docs/apps/studio/frame.md, "Opening tags").
#[test]
fn a_preview_tab_is_replaced_until_it_is_kept() {
    let t = Temp::new("preview");
    let mut app = app(&t.0);
    let (weap, kit) = (Doc::Tag(weap_id()), Doc::Tag(kit_id()));
    let preview = |app: &mut App, doc: Doc| {
        app.frame.tab_open = crate::app::frame::TabOpen::Preview;
        app.dispatch(Action::OpenDoc(doc));
    };
    let previews = |app: &App| -> Vec<bool> { app.tabs().iter().map(|t| t.preview).collect() };
    preview(&mut app, weap);
    assert_eq!(docs(&app), [Doc::Map, weap]);
    assert_eq!(previews(&app), [false, true]);
    assert_eq!(app.frame.tab_open, crate::app::frame::TabOpen::Keep, "the ask is used once");
    preview(&mut app, kit);
    assert_eq!(docs(&app), [Doc::Map, kit], "the kit takes the weapon's preview tab");
    assert_eq!(app.front_doc(), Some(kit));
    // Opened again without the ask, the tag is kept.
    app.dispatch(Action::OpenDoc(kit));
    assert_eq!(previews(&app), [false, false]);
    preview(&mut app, weap);
    assert_eq!(docs(&app), [Doc::Map, kit, weap]);
    // An edit keeps it.
    set(&mut app, weap_id(), "speed", json!(4.0));
    app.sync_tabs();
    assert_eq!(previews(&app), [false, false, false]);
    let here = app.loaded_map().expect("a map is open").to_owned();
    assert_eq!(app.tab_scope(weap), Some(crate::app::frame::Scope::Level(here)));
    assert_eq!(app.tab_scope(Doc::Map), None);

    // Beside: after the front tab, the front stays.
    app.dispatch(Action::CloseDoc(kit));
    app.dispatch(Action::FocusDoc(Doc::Map));
    assert!(app.open_tag_beside(kit_id()));
    assert_eq!(docs(&app), [Doc::Map, kit, weap]);
    assert_eq!(app.front_doc(), Some(Doc::Map));
    assert_eq!(previews(&app), [false, false, false]);
    let json = app.tab_json(&app.tabs()[1].clone());
    assert_eq!((json["preview"].clone(), json["scope"].clone()), (json!(false), json!("map")));
}

/// A tag tab closes and its edits stay the map's (reopened, its stack is
/// there); the map's tab asks about unsaved edits first, and closing it
/// closes its tags' tabs.
#[test]
fn a_tag_tab_closes_keeping_its_edits_and_the_map_asks_first() {
    let t = Temp::new("close");
    let mut app = app(&t.0);
    let (weap, kit) = (Doc::Tag(weap_id()), Doc::Tag(kit_id()));
    app.dispatch(Action::OpenDoc(weap));
    app.dispatch(Action::OpenDoc(kit));
    set(&mut app, kit_id(), "count", json!(9));
    assert!(app.doc_dirty(kit) && !app.doc_dirty(weap));
    app.dispatch(Action::CloseDoc(kit));
    assert_eq!(docs(&app), [Doc::Map, weap]);
    assert_eq!(app.front_doc(), Some(weap), "the tab to its left");
    assert_eq!(app.tags.selected, Some(weap_id()));
    assert_eq!(count(&app), 9);
    assert!(app.is_dirty());
    app.dispatch(Action::OpenDoc(kit));
    assert_eq!(app.doc_can(kit), (true, false));

    app.dispatch(Action::CloseDoc(Doc::Map));
    assert!(
        app.pending().is_some(),
        "held behind the unsaved-changes prompt"
    );
    assert_eq!(docs(&app), [Doc::Map, weap, kit]);
    app.resolve(Answer::Discard);
    assert!(!app.session.is_open());
    assert!(docs(&app).is_empty());
    app.sync_bench();
    assert!(app.frame.chain.current().is_none());
    assert!(app.home_front());
    assert_eq!(app.front_doc(), None);
    assert!(
        !app.log().iter().any(|l| l.status.is_error()),
        "{:?}",
        app.log()
            .iter()
            .map(|l| l.status.text())
            .collect::<Vec<_>>()
    );
}

/// A tool's document gets a tab when its tool opens it, the old tool tabs
/// bring that tab forward, and closing it shows the tab to its left.
#[test]
fn tool_documents_get_tabs_and_the_tool_tabs_follow_them() {
    let t = Temp::new("tools");
    let mut app = app(&t.0);
    app.dispatch(Action::NewHopper);
    assert!(app.hoppers.is_open());
    assert_eq!(docs(&app), [Doc::Map, Doc::Playlists]);
    assert_eq!(app.front_doc(), Some(Doc::Playlists));
    app.dispatch(Action::SetTool(ToolKind::Scenario));
    assert_eq!(app.front_doc(), Some(Doc::Map));
    app.dispatch(Action::SetTool(ToolKind::Playlists));
    assert_eq!(app.front_doc(), Some(Doc::Playlists));
    app.perform(Action::CloseDoc(Doc::Playlists), true).unwrap();
    assert!(!app.hoppers.is_open());
    assert_eq!(docs(&app), [Doc::Map]);
    assert_eq!(
        (app.front_doc(), app.tool),
        (Some(Doc::Map), ToolKind::Scenario)
    );
}

/// A tag's tab opens in the editor its group's row names: bitmaps in the
/// Textures tool, the scenario in the Scenario tool, the rest in the Tags
/// tool's panel until their own documents dock.
#[test]
fn a_tags_editor_comes_from_its_group() {
    let tool = |g: &[u8; 4]| tool_for(kinds::kind(FourCC(*g)).editor);
    assert_eq!(tool(b"bitm"), ToolKind::Textures);
    assert_eq!(tool(b"scnr"), ToolKind::Scenario);
    for g in [b"weap", b"snd!", b"nhdt", b"wgit", b"mode", b"matg"] {
        assert_eq!(tool(g), ToolKind::Tags, "{}", String::from_utf8_lossy(g));
    }
}

/// The browser's open (`Action::OpenAsset`): a tag of the open map opens
/// as a tab in its editor, and a tag the map lacks is an error in the
/// log, not a tab.
#[test]
fn opening_an_asset_opens_its_tag_of_the_open_map() {
    let t = Temp::new("open-asset");
    let mut app = app(&t.0);
    let (group, name) = {
        let tag = app.tags.tag(kit_id()).unwrap();
        (tags::defs::fourcc_text(tag.group), tag.name.clone())
    };
    app.dispatch(Action::OpenAsset {
        asset: format!("tag:{group}:{name}"),
        map: None,
    });
    assert_eq!(app.front_doc(), Some(Doc::Tag(kit_id())));
    let tabs = app.tabs().len();
    let before = app.log().len();
    app.dispatch(Action::OpenAsset {
        asset: "tag:weap:objects\\nothing".into(),
        map: None,
    });
    assert_eq!(app.tabs().len(), tabs);
    assert!(app.log().len() > before);
    assert!(app.status().is_some_and(|s| s.text().contains("not in the open scenario")));
}

/// **Open as Tag data** (`Action::OpenFields`): the tag's tab is marked to
/// show the field panel, in the Tags tool, until the tag is opened plainly
/// or its tab closes. A scenario and an asset that is no tag are refused.
#[test]
fn open_as_fields_marks_the_tab_until_it_is_opened_plainly_or_closed() {
    let t = Temp::new("open-fields");
    let mut app = app(&t.0);
    let asset = {
        let tag = app.tags.tag(kit_id()).unwrap();
        format!("tag:{}:{}", tags::defs::fourcc_text(tag.group), tag.name)
    };
    let fields = |asset: &str| Action::OpenFields {
        asset: asset.to_owned(),
        map: None,
    };
    app.dispatch(fields(&asset));
    assert_eq!(app.front_doc(), Some(Doc::Tag(kit_id())));
    assert!(app.as_fields(kit_id()));
    assert_eq!(app.doc_tool(Doc::Tag(kit_id())), ToolKind::Tags);
    let tab = app.tabs().iter().find(|t| t.doc == Doc::Tag(kit_id())).unwrap().clone();
    let json = app.tab_json(&tab);
    assert_eq!(json["editor"], "tag_data_panel");
    assert_eq!(json["tab"], "data");
    // Open puts the tag back in its group's editor.
    app.dispatch(Action::OpenAsset { asset: asset.clone(), map: None });
    assert!(!app.as_fields(kit_id()));
    assert_eq!(app.tab_json(&tab)["tab"], "data", "a kit has no kind tab: Tag data is its first");
    // The mark goes with the tab.
    app.dispatch(fields(&asset));
    app.dispatch(Action::CloseDoc(Doc::Tag(kit_id())));
    assert!(!app.as_fields(kit_id()));
    // No tab for what is not a tag of the open map, or is the map itself.
    let tabs = app.tabs().len();
    for (asset, why) in [
        ("package:nope", "is for a tag"),
        ("tag:scnr:scenarios\\anything", "the map's own tab"),
        ("tag:weap:objects\\nothing", "not in the open scenario"),
    ] {
        app.dispatch(fields(asset));
        assert_eq!(app.tabs().len(), tabs, "{asset}");
        assert!(app.status().is_some_and(|s| s.text().contains(why)), "{asset}");
    }
}

/// The script editor is a document: opening a script gives it a tab in
/// front, drawn over the Engine scope; closing the tab keeps the text.
#[test]
fn the_script_is_a_document_tab() {
    let t = Temp::new("rules-doc");
    let mut app = app(&t.0);
    assert!(!docs(&app).contains(&Doc::Rules));
    app.rules.open_starter("slayer").unwrap();
    app.sync_tabs();
    assert_eq!(app.front_doc(), Some(Doc::Rules));
    assert_eq!(app.surface(), Surface::Playlists);
    assert_eq!(app.doc_id(Doc::Rules), "rules");
    assert_eq!(app.doc_title(Doc::Rules), app.rules.title);
    assert!(!app.doc_dirty(Doc::Rules), "an untouched starter is clean");

    let text = app.rules.text.clone();
    app.dispatch(Action::CloseDoc(Doc::Rules));
    assert!(!docs(&app).contains(&Doc::Rules));
    assert_eq!(app.rules.text, text);

    app.rules.open_starter("slayer").unwrap();
    app.dispatch(Action::FocusDoc(Doc::Rules));
    assert_eq!(app.front_doc(), Some(Doc::Rules));
    assert!(app.rules.show, "the script's tab is picked among the panels");
}

/// Playlists is asked for while the script's tab is in front: the script
/// shares the Playlists surface, so the request must not stay on the script.
#[test]
fn playlists_leaves_the_script_in_front() {
    let t = Temp::new("playlists-over-script");
    let mut app = app(&t.0);
    app.rules.open_starter("slayer").unwrap();
    app.sync_tabs();
    assert_eq!(app.front_doc(), Some(Doc::Rules));
    app.dispatch(Action::SetTool(ToolKind::Playlists));
    assert_eq!(app.surface(), Surface::Playlists);
    assert_ne!(app.front_doc(), Some(Doc::Rules));
    assert!(docs(&app).contains(&Doc::Rules), "the script's tab stays open");
}

/// The window has no tool tabs: a surface is asked for by an action and
/// read back from the app.
#[test]
fn show_changes_the_surface() {
    let t = Temp::new("surface");
    let mut app = app(&t.0);
    app.live_account = crate::app::live_account::tests::admin();
    for (surface, _) in Surface::EDITORS {
        app.dispatch(Action::Show(surface));
        assert_eq!(app.surface(), surface);
        assert_eq!(Surface::from(surface.tool()), surface);
    }
    assert!(Surface::Tags.is_map() && Surface::Scripts.is_map() && !Surface::Hud.is_map());
}

/// [`crate::api::sound::tests::mouth_map`]'s sound with one field nothing
/// reads while it is auditioned (the playback index, 0 in the fixture), so
/// its document takes a field edit beside the redraws of its mouth curve.
fn sound_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema =
            tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup snd! 0x14 align 4\n")
                .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group snd! 0x14
  0x0 pad 0x6
  0x6 u16 playback_index
  0x8 pad 0xc
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

const SND: &str = r"snd!:objects\test\blaster";

/// The invented sound (a 52-tick mouth curve on permutation 0) open as the
/// tab in front, in the Tags tool.
fn sound_app(t: &Path) -> App {
    let (mut app, ..) =
        tag_tests::app_with_registry(t, crate::api::sound::tests::mouth_map(), sound_registry());
    app.audition.headless = true;
    app.dispatch(Action::OpenAsset {
        asset: format!("tag:{SND}"),
        map: None,
    });
    app
}

/// The sound's playback index, the field the tests write.
fn playback(app: &App) -> u16 {
    let b = app.tags.read(weap_id(), tag_tests::WEAP + 6, 2).unwrap();
    u16::from_le_bytes(b.try_into().unwrap())
}

/// Whether the sound's permutation 0 has a redrawn mouth curve not saved.
fn redrawn(app: &App) -> bool {
    app.sound_mouth_is_edited(weap_id(), 0, 0)
}

/// A sound's document is one stack (docs/apps/studio/studio-flow.md, "Shared
/// patterns"): a field edit and a mouth redraw undo in the order they were
/// made, with Cmd+Z and with the editor's own Undo, and redo in reverse.
#[test]
fn a_mouth_redraw_and_a_field_edit_undo_in_the_order_made() {
    let t = Temp::new("one-undo");
    let mut app = sound_app(&t.0);
    let (weap, snd) = (weap_id(), Doc::Tag(weap_id()));
    assert_eq!(app.front_doc(), Some(snd));
    let ticks = app.sound_mouth(weap, 0, 0).unwrap().unwrap().len();
    // All open: unlike every tick of the file's rising curve.
    let open = vec![255; ticks];
    assert_eq!(app.doc_can(snd), (false, false));

    // A field edit, then a redraw: the redraw, made last, goes first.
    set(&mut app, weap, "playback_index", json!(7));
    assert_eq!((playback(&app), redrawn(&app)), (7, false));
    app.sound_mouth_write(weap, 0, 0, &open).unwrap();
    assert_eq!((playback(&app), redrawn(&app)), (7, true));
    assert_eq!(app.doc_can(snd), (true, false));
    assert_eq!((app.can_undo(), app.can_redo()), (true, false));
    app.dispatch(Action::Undo);
    assert_eq!(
        (playback(&app), redrawn(&app)),
        (7, false),
        "Cmd+Z takes the redraw, the last step made"
    );
    assert_eq!(app.doc_can(snd), (true, true));
    app.dispatch(Action::Undo);
    assert_eq!(
        (playback(&app), redrawn(&app)),
        (0, false),
        "then the field edit"
    );
    assert_eq!(app.doc_can(snd), (false, true));
    app.dispatch(Action::Redo);
    assert_eq!((playback(&app), redrawn(&app)), (7, false));
    app.dispatch(Action::Redo);
    assert_eq!((playback(&app), redrawn(&app)), (7, true));
    assert_eq!(app.doc_can(snd), (true, false));

    // The sound editor's Undo runs the same action: a redraw first, then a
    // field edit, undo the other way round, and redo back in order.
    app.dispatch(Action::UndoDoc(snd));
    app.dispatch(Action::UndoDoc(snd));
    assert_eq!((playback(&app), redrawn(&app)), (0, false));
    app.sound_mouth_write(weap, 0, 0, &open).unwrap();
    set(&mut app, weap, "playback_index", json!(9));
    assert_eq!((playback(&app), redrawn(&app)), (9, true));
    app.dispatch(Action::UndoDoc(snd));
    assert_eq!(
        (playback(&app), redrawn(&app)),
        (0, true),
        "the field edit, made last, goes first"
    );
    app.dispatch(Action::UndoDoc(snd));
    assert_eq!((playback(&app), redrawn(&app)), (0, false));
    app.dispatch(Action::RedoDoc(snd));
    assert_eq!(
        (playback(&app), redrawn(&app)),
        (0, true),
        "the redraw, made first, is redone first"
    );
    app.dispatch(Action::RedoDoc(snd));
    assert_eq!((playback(&app), redrawn(&app)), (9, true));

    // A new step leaves nothing undone before it to redo.
    app.dispatch(Action::UndoDoc(snd));
    set(&mut app, weap, "playback_index", json!(11));
    assert_eq!(
        (playback(&app), redrawn(&app), app.doc_can(snd)),
        (11, true, (true, false))
    );
    // `sound.mouth`'s undo keeps its way: the last redraw of the map, under
    // a field edit made after it, which it leaves.
    assert_eq!(app.sound_mouth_undo(), Some((weap, 0, 0)));
    assert_eq!((playback(&app), redrawn(&app)), (11, false));
    assert_eq!(
        app.doc_can(snd),
        (true, false),
        "the field edit made after the redraw leaves its redo wrong"
    );
    app.dispatch(Action::UndoDoc(snd));
    assert_eq!(
        (playback(&app), redrawn(&app), app.doc_can(snd)),
        (0, false, (false, true))
    );
}

/// Two documents keep two stacks (docs/apps/studio/studio-flow.md, "Shared
/// patterns"): a sound's redraw and the map's placement are each undone in
/// their own document, and each keeps its redo when the other steps.
#[test]
fn a_sound_and_the_map_keep_two_stacks() {
    let t = Temp::new("one-undo-two");
    let mut app = sound_app(&t.0);
    let (weap, snd) = (weap_id(), Doc::Tag(weap_id()));
    let ticks = app.sound_mouth(weap, 0, 0).unwrap().unwrap().len();
    let open = vec![255; ticks];
    app.sound_mouth_write(weap, 0, 0, &open).unwrap();
    app.dispatch(Action::MovePlacement {
        block: BlockKind::NetgameFlags,
        index: 0,
        position: [1.0, 2.0, 3.0],
        ypr: None,
    });
    assert_eq!(
        (app.doc_can(snd), app.doc_can(Doc::Map)),
        ((true, false), (true, false))
    );
    app.dispatch(Action::UndoDoc(snd));
    assert!(!redrawn(&app));
    assert!(app.session.can_undo(), "the map's step stays");
    assert_eq!(app.doc_can(snd), (false, true));
    app.dispatch(Action::UndoDoc(Doc::Map));
    assert!(!app.session.can_undo() && app.session.can_redo());
    assert_eq!(
        app.doc_can(snd),
        (false, true),
        "the sound's redo is its own"
    );
    app.dispatch(Action::RedoDoc(snd));
    assert!(redrawn(&app) && app.session.can_redo());
}

/// Each document's Undo and Redo run `Action::UndoDoc` or
/// `Action::RedoDoc`, and the header steps the front document.
/// A control with its own local history must step the history it names.
#[test]
fn every_undo_button_runs_undo_doc() {
    /// What draws a button with a word on it, here and in the kit. The body
    /// of the `if` round the first ones is what a press does; the others are
    /// answered further on in their file.
    const HERE: [&str; 4] = ["button(", "ghost(", "action_off(", ".draw("];
    const LATER: [&str; 4] = ["Tool::new(", "Button::new(", "ToolItem::new(", "HeadAction {"];
    /// Histories of their own, no document's: a hand's grip and its
    /// contacts, and the converted levels deleted last.
    const OWN: [&str; 3] = ["\"Undo##grip\"", "\"vr-grip-undo\"", "\"games-undo-delete\""];
    /// The Undo or Redo a line has for a button's words: `Undo`, `Redo##ct`,
    /// `Undo compile`. A sentence about Undo is none.
    fn word(line: &str) -> Option<&str> {
        let words = line.split('"').skip(1).step_by(2).map(|s| s.split("##").next().unwrap_or(s));
        words
            .filter(|s| s.split(' ').count() <= 4)
            .find_map(|s| s.split(' ').next().filter(|first| matches!(*first, "Undo" | "Redo")))
    }
    fn check(path: &Path, buttons: &mut usize) {
        if path.is_dir() {
            for entry in path.read_dir().unwrap() {
                check(&entry.unwrap().path(), buttons);
            }
            return;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            return;
        }
        let source = std::fs::read_to_string(path).unwrap();
        let mut start = 0;
        for line in source.split_inclusive('\n') {
            let rest = &source[start..];
            start += line.len();
            // The header's pair run the front document's.
            if line.contains(".step(ui, app, true,") || line.contains(".step(ui, app, false,") {
                *buttons += 1;
                continue;
            }
            let here = HERE.iter().any(|call| line.contains(call));
            if !here && !LATER.iter().any(|call| line.contains(call)) {
                continue;
            }
            let Some(word) = word(line) else { continue };
            *buttons += 1;
            if OWN.iter().any(|own| line.contains(own)) {
                continue;
            }
            if line.contains("\"training-undo\"") {
                assert!(rest.contains("asked = Some(Does::Undo)") && source.contains("act(TrainingAction::Undo)"),
                    "Training's Undo must step its setup history");
                continue;
            }
            // History's newest step: the page asks, and History takes the
            // level's last step back (only the newest is on).
            if line.contains("\"Undo it\"") {
                assert!(rest.contains("back = restore") && include_str!("past/act.rs").contains("Some(_) if self.map_step(true)"),
                    "History's Undo it must step the level's history");
                continue;
            }
            // The browser has no command catalogue: its App steps the front
            // document on Undo and Redo themselves (app/browser.rs).
            if path.ends_with("shell/browser_panes.rs") && (line.contains("\"changes-undo\"") || line.contains("\"changes-redo\"")) {
                assert!(rest.contains(&format!("cx.actions.push(Action::{word});")), "the browser's {word}");
                continue;
            }
            let local = [
                ("\"recordings-undo\"", "if undo && let Err(why) = cx.app.profiler.undo_recording()"),
                ("\"device-undo-team\"", "&& let Some(before) = previous.pop()"),
                ("\"package-note-undo\"", "cx.app.assistants.undo_notes(package, before, after)"),
                ("\"vr-undo-measurement\"", "asked = Some(Does::UndoMeasurement)"),
                ("\"running-undo\"", "asked = Some(Does::Undo)"),
                ("\"upscale-undo\"", "cx.app.upscale.undo_exclusion()"),
                // The header's own Undo: with the Sky or the Water tool in
                // hand it takes that tool's step (`App::edit_run`).
                ("\"sky-undo\"", "cx.actions.push(crate::app::Action::Undo);"),
                ("\"water-undo\"", "cx.actions.push(Action::Undo);"),
                // A message of the assistant takes back what that message
                // changed, whichever document is in front.
                ("\"Put every value back as it was\"", "Do::Undo(id.to_owned())"),
            ];
            if let Some((id, step)) = local.into_iter().find(|(id, _)| line.contains(*id)) {
                assert!(rest.contains(step), "{} must step its local history", id);
                continue;
            }
            // What the `if` that draws it does, to the line that closes it.
            let end = rest
                .match_indices('\n')
                .map(|(n, _)| n + 1)
                .find(|&next| rest[next..].trim_start().starts_with('}'))
                .unwrap_or(rest.len());
            let does = if here { &rest[..end] } else { source.as_str() };
            assert!(
                does.contains(&format!("Action::{word}Doc")),
                "{}: this button does not run {word}Doc:\n{}",
                path.display(),
                &rest[..end]
            );
        }
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let window = std::fs::read_to_string(src.join("ui.rs")).unwrap();
    // The header's keys run the command of the Edit menu, which steps the
    // document in front.
    assert!(window.contains("| C::Undo | C::Redo |") && window.contains("catalogue::keyed(command)"), "the header's keys");
    use super::commands::{MenuCommand, catalogue};
    let commands = include_str!("commands.rs");
    for (word, key, menu) in [("Undo", shortcuts::Command::Undo, MenuCommand::Undo), ("Redo", shortcuts::Command::Redo, MenuCommand::Redo)] {
        let run = catalogue::keyed(key).map(|d| d.run);
        assert!(matches!(run, Some(catalogue::Run::Command(m)) if m == menu), "the header's {word}");
        assert!(commands.contains(&format!("Self::{word} => (Action::{word}, ")), "the menu's {word}");
    }
    let mut buttons = 0;
    check(&src.join("ui.rs"), &mut buttons);
    check(&src.join("ui"), &mut buttons);
    assert!(buttons >= 6, "{buttons} Undo and Redo buttons found");
}

/// The header's Back and Forward walk the documents brought to the front,
/// of every kind, as the trail kept them.
#[test]
fn back_and_forward_walk_the_documents_across_kinds() {
    let dir = Temp::new("doc-trail");
    let mut app = app(&dir.0);
    let (weap, kit) = (Doc::Tag(tag_tests::weap_id()), Doc::Tag(kit_id()));
    for doc in [weap, kit, Doc::Tag(scnr_id())] {
        app.dispatch(Action::OpenDoc(doc));
    }
    assert_eq!(app.front_doc(), Some(Doc::Map));
    assert!(app.can_navigate(false));
    let mut seen = Vec::new();
    for _ in 0..8 {
        app.dispatch(Action::Navigate(NavAction::Back));
        seen.push(app.front_doc());
        if app.front_doc() == Some(weap) {
            break;
        }
    }
    assert_eq!(app.front_doc(), Some(weap), "{seen:?}");
    for _ in 0..8 {
        if app.front_doc() == Some(Doc::Map) {
            break;
        }
        app.dispatch(Action::Navigate(NavAction::Forward));
    }
    assert_eq!(app.front_doc(), Some(Doc::Map));
    assert!(app.doc_trail().0.contains(&kit));
}

/// What the app shows as (scope, front document, tool).
fn shown(app: &mut App) -> (Scope, Option<Doc>, ToolKind) {
    app.sync_tabs();
    (app.scope(), app.front_doc(), app.tool)
}

/// The tabs of a scope, in order.
fn tabs_of(app: &App, scope: Scope) -> Vec<Doc> {
    app.scope_tabs(scope).map(|t| t.doc).collect()
}

/// Every tool has a scope, each scope's home tool is its own, and the ids
/// name the five layouts.
#[test]
fn every_tool_has_a_scope_and_every_scope_an_id() {
    for tool in ToolKind::ALL.into_iter().chain([ToolKind::Package]) {
        let scope = Scope::of_tool(tool);
        assert_ne!(scope, Scope::Project, "{tool:?}");
    }
    assert_eq!(Scope::of_tool(ToolKind::Scenario), Scope::Level);
    assert_eq!(Scope::of_tool(ToolKind::Scripts), Scope::Level);
    assert_eq!(Scope::of_tool(ToolKind::Textures), Scope::Level);
    assert_eq!(Scope::of_tool(ToolKind::Tags), Scope::Disc);
    assert_eq!(Scope::of_tool(ToolKind::Playlists), Scope::Engine);
    assert_eq!(Scope::of_tool(ToolKind::Hud), Scope::Engine);
    assert_eq!(Scope::of_tool(ToolKind::Package), Scope::Package);
    for (i, scope) in Scope::ALL.into_iter().enumerate() {
        assert_eq!(scope.index(), i);
        match scope.home_tool() {
            Some(tool) => assert_eq!(Scope::of_tool(tool), scope),
            None => assert_eq!(scope, Scope::Project),
        }
    }
    let ids: Vec<&str> = Scope::ALL.into_iter().map(Scope::id).collect();
    assert_eq!(ids, ["project", "level", "engine", "disc", "package"]);
}

/// The window starts in Project with nothing open, and a level that opens
/// shows Level.
#[test]
fn the_window_starts_in_project_and_an_opened_level_shows_level() {
    let dir = Temp::new("scope-start");
    let mut empty = App::new();
    empty.set_data_root(dir.0.join("empty"));
    assert_eq!(shown(&mut empty), (Scope::Project, None, ToolKind::Scenario));
    assert_eq!(empty.scope_state(Scope::Level), ScopeState::default());

    let mut app = level_app(&dir.0);
    assert_eq!(shown(&mut app), (Scope::Level, Some(Doc::Map), ToolKind::Scenario));
}

/// Each scope keeps the document it had in front and its tool while
/// another is shown, and brings them back; the tabs are grouped by scope
/// and none closes on the way.
#[test]
fn a_scope_keeps_its_front_document_and_tool_and_brings_them_back() {
    let dir = Temp::new("scope-kept");
    let mut app = level_app(&dir.0);
    let (weap, kit) = (Doc::Tag(weap_id()), Doc::Tag(kit_id()));
    assert_eq!(shown(&mut app).0, Scope::Level);

    // A tag's tab is the disc's: opening one moves the window there.
    app.dispatch(Action::OpenDoc(kit));
    assert_eq!(shown(&mut app), (Scope::Disc, Some(kit), ToolKind::Tags));
    assert_eq!(
        app.scope_state(Scope::Level),
        ScopeState { front: Some(Doc::Map), tool: Some(ToolKind::Scenario) }
    );
    assert_eq!(
        app.scope_state(Scope::Disc),
        ScopeState { front: Some(kit), tool: Some(ToolKind::Tags) }
    );
    assert_eq!(tabs_of(&app, Scope::Level), [Doc::Map]);
    assert_eq!(tabs_of(&app, Scope::Disc), [kit]);

    // Level brings the map back; Disc brings the tag back.
    app.set_scope(Scope::Level);
    assert_eq!(shown(&mut app), (Scope::Level, Some(Doc::Map), ToolKind::Scenario));
    app.set_scope(Scope::Disc);
    assert_eq!(shown(&mut app), (Scope::Disc, Some(kit), ToolKind::Tags));

    // The disc's front moves to a second tag, and is the one brought back.
    app.dispatch(Action::OpenDoc(weap));
    assert_eq!(shown(&mut app), (Scope::Disc, Some(weap), ToolKind::Tags));
    app.set_scope(Scope::Level);
    app.set_scope(Scope::Disc);
    assert_eq!(shown(&mut app), (Scope::Disc, Some(weap), ToolKind::Tags));
    assert_eq!(tabs_of(&app, Scope::Disc), [kit, weap]);

    // The kept tab closed: the scope's newest tab comes back in its place.
    app.set_scope(Scope::Level);
    app.dispatch(Action::CloseDoc(weap));
    assert_eq!(shown(&mut app).0, Scope::Level);
    app.set_scope(Scope::Disc);
    assert_eq!(shown(&mut app), (Scope::Disc, Some(kit), ToolKind::Tags));
    assert_eq!(app.tabs().len(), 2);
}

/// Project shows its home and leaves the documents as they are; a focus
/// from there shows the document's scope, also when it was in front.
#[test]
fn project_keeps_every_document_and_a_focus_leaves_it() {
    let dir = Temp::new("scope-project");
    let mut app = app(&dir.0);
    let kit = Doc::Tag(kit_id());
    app.dispatch(Action::OpenDoc(kit));
    app.dispatch(Action::FocusDoc(Doc::Map));
    assert_eq!(shown(&mut app).0, Scope::Level);

    app.set_scope(Scope::Project);
    assert_eq!(shown(&mut app), (Scope::Project, Some(Doc::Map), ToolKind::Scenario));
    assert_eq!(app.tabs().len(), 2);
    // Showing it again is no change, and it holds over a sync.
    app.set_scope(Scope::Project);
    assert_eq!(shown(&mut app).0, Scope::Project);

    app.dispatch(Action::FocusDoc(Doc::Map));
    assert_eq!(shown(&mut app), (Scope::Level, Some(Doc::Map), ToolKind::Scenario));
    app.set_scope(Scope::Project);
    app.dispatch(Action::FocusDoc(kit));
    assert_eq!(shown(&mut app), (Scope::Disc, Some(kit), ToolKind::Tags));
}

/// A scope with no document shows its home tool the first time and the
/// tool it last showed after that; an editor asked for by a command moves
/// the scope with it.
#[test]
fn a_scope_without_a_document_keeps_the_tool_it_showed() {
    let dir = Temp::new("scope-tool");
    let mut app = level_app(&dir.0);
    assert_eq!(shown(&mut app).0, Scope::Level);

    // Select the tool without opening its document tab.
    app.dispatch(Action::SetTool(ToolKind::Playlists));
    assert_eq!(app.front_doc(), None);
    let (scope, _, tool) = shown(&mut app);
    assert_eq!((scope, tool), (Scope::Engine, ToolKind::Playlists));
    assert_eq!(app.scope_state(Scope::Engine).tool, Some(ToolKind::Playlists));

    app.set_scope(Scope::Level);
    assert_eq!(shown(&mut app), (Scope::Level, Some(Doc::Map), ToolKind::Scenario));
    app.set_scope(Scope::Engine);
    let (scope, _, tool) = shown(&mut app);
    assert_eq!((scope, tool), (Scope::Engine, ToolKind::Playlists));

    // The map's scripts are a view of the map's own tab, kept as Level's.
    app.set_scope(Scope::Level);
    app.dispatch(Action::Show(Surface::Scripts));
    assert_eq!(shown(&mut app), (Scope::Level, Some(Doc::Map), ToolKind::Scripts));
    app.set_scope(Scope::Engine);
    app.set_scope(Scope::Level);
    assert_eq!(shown(&mut app), (Scope::Level, Some(Doc::Map), ToolKind::Scripts));

    // Disc's home tool, the first time it shows.
    app.set_scope(Scope::Disc);
    let (scope, _, tool) = shown(&mut app);
    assert_eq!((scope, tool), (Scope::Disc, ToolKind::Tags));
}

/// Home is a tab of its own: in front it shows Project's layout and
/// leaves every document open, and a focus on a document leaves it, also
/// for the one that was in front before.
#[test]
fn the_home_tab_shows_the_levels_and_leaves_the_documents_open() {
    let dir = Temp::new("home-tab");
    let mut app = level_app(&dir.0);
    let kit = Doc::Tag(kit_id());
    assert!(!app.home_front());
    app.dispatch(Action::OpenDoc(kit));
    assert_eq!(shown(&mut app).0, Scope::Disc);

    app.dispatch(Action::ShowHome);
    assert!(app.home_front());
    assert_eq!(shown(&mut app).0, Scope::Project);
    assert_eq!(app.tabs().len(), 2);
    let tab = app.tabs().iter().find(|t| t.doc == kit).unwrap();
    assert_eq!(app.tab_json(tab)["front"], false);

    // Home again changes nothing.
    app.dispatch(Action::ShowHome);
    assert!(app.home_front());
    assert_eq!(app.tabs().len(), 2);

    // The document that was in front before comes back with its layout.
    app.dispatch(Action::FocusDoc(kit));
    assert!(!app.home_front());
    assert_eq!(shown(&mut app), (Scope::Disc, Some(kit), ToolKind::Tags));
}

/// Closing the front tab brings back the tab used last, not its
/// neighbour; a tab opened twice is one tab, used once; closing a tab
/// behind the front leaves the front alone (docs/apps/studio/frame.md,
/// "Pages and focus").
#[test]
fn closing_the_front_tab_returns_to_the_last_used_tab_not_its_neighbour() {
    let t = Temp::new("focus-history");
    let mut app = app(&t.0);
    let (weap, kit) = (Doc::Tag(weap_id()), Doc::Tag(kit_id()));
    app.dispatch(Action::OpenDoc(weap));
    app.dispatch(Action::OpenDoc(kit));
    app.dispatch(Action::OpenDoc(kit));
    assert_eq!(docs(&app), [Doc::Map, weap, kit]);
    assert_eq!(app.tabs.history().iter().filter(|&&d| d == kit).count(), 1);
    app.dispatch(Action::FocusDoc(Doc::Map));
    app.dispatch(Action::FocusDoc(kit));
    assert_eq!(app.tabs.history(), [weap, Doc::Map, kit]);

    // The weapon is the kit's neighbour, but the map was used last.
    app.dispatch(Action::CloseDoc(kit));
    assert_eq!((app.front_doc(), app.tool), (Some(Doc::Map), ToolKind::Scenario));
    assert_eq!(app.tabs.history(), [weap, Doc::Map]);

    // A tab behind the front closes without moving it.
    app.dispatch(Action::FocusDoc(weap));
    app.dispatch(Action::OpenDoc(kit));
    app.dispatch(Action::CloseDoc(weap));
    assert_eq!(app.front_doc(), Some(kit));
    assert_eq!(app.tags.selected, Some(kit_id()));
    assert_eq!(app.tabs.history(), [Doc::Map, kit]);

    // Behind Home, a close leaves Home in front.
    app.dispatch(Action::ShowHome);
    app.dispatch(Action::CloseDoc(kit));
    assert!(app.home_front());
    assert_eq!(app.front_page(), Page::Link(crate::app::shell::LinkPage::Home));
}

/// A close the unsaved-changes prompt cancels keeps the front and the
/// history; closed after all with no tab and no level left, Home shows.
#[test]
fn a_cancelled_close_keeps_the_front_and_the_history() {
    let t = Temp::new("close-cancel");
    let mut app = app(&t.0);
    let kit = Doc::Tag(kit_id());
    app.dispatch(Action::OpenDoc(kit));
    set(&mut app, kit_id(), "count", json!(9));
    app.dispatch(Action::FocusDoc(Doc::Map));
    let history = app.tabs.history().to_vec();

    app.dispatch(Action::CloseDoc(Doc::Map));
    assert!(app.pending().is_some());
    app.resolve(Answer::Cancel);
    assert!(app.session.is_open());
    assert_eq!(docs(&app), [Doc::Map, kit]);
    assert_eq!(app.front_doc(), Some(Doc::Map));
    assert_eq!(app.tabs.history(), history.as_slice());

    app.dispatch(Action::CloseDoc(Doc::Map));
    app.resolve(Answer::Discard);
    assert!(docs(&app).is_empty());
    assert!(app.tabs.history().is_empty());
    assert!(app.home_front());
    assert_eq!(app.front_page(), Page::Link(crate::app::shell::LinkPage::Home));
}

/// The same level closed and opened with no frame drawn between is a new
/// level: its page is the level's, not the tag that was in front before.
#[test]
fn a_closed_level_is_forgotten_before_the_next_frame() {
    let t = Temp::new("close-forgets");
    let mut app = app(&t.0);
    app.dispatch(Action::OpenDoc(Doc::Tag(kit_id())));
    app.sync_bench();
    assert!(app.frame.level_seen.is_some());
    app.dispatch(Action::CloseDoc(Doc::Map));
    assert!(!app.session.is_open());
    assert_eq!((app.frame.level_seen.as_ref(), app.frame.level_started.as_ref()), (None, None));
}

/// Two packages' items of one name are two tabs with two keys, and the
/// map's tab is the pinned World page.
#[test]
fn two_sources_of_one_name_are_two_pages() {
    let t = Temp::new("two-sources");
    let mut app = app(&t.0);
    let key = {
        let tag = app.tags.tag(kit_id()).unwrap();
        tags::repo::TagKey::new(tag.group, &tag.name)
    };
    let first = app.source_assets.len();
    for package in ["alpha", "beta"] {
        app.source_assets.push(Some(super::assets::SourceAsset {
            id: format!("item:{package}:0"),
            package: package.to_owned(),
            key: Some(key.clone()),
            view: super::assets::SourceView::Tag(String::new()),
        }));
    }
    let (a, b) = (Doc::SourceAsset(first), Doc::SourceAsset(first + 1));
    app.dispatch(Action::OpenDoc(a));
    app.dispatch(Action::OpenDoc(b));
    assert_eq!(app.doc_title(a), app.doc_title(b), "one name");
    assert_eq!(app.doc_key(a), "source:item:alpha:0");
    assert_eq!(app.doc_key(b), "source:item:beta:0");
    assert_eq!(app.doc_key(Doc::Map), "world");
    assert_eq!(app.front_doc(), Some(b));
    app.dispatch(Action::CloseDoc(b));
    assert_eq!(app.front_doc(), Some(a));
    assert_eq!(app.doc_key(a), "source:item:alpha:0", "the key outlives its neighbour");
}

/// The frame's description: the front page, the body it draws and the
/// strip, Home and World pinned in that order.
#[test]
fn the_frame_description_names_the_front_page_its_body_and_the_strip() {
    use super::level_tab::LevelTab;
    let t = Temp::new("frame-view");
    let mut app = level_app(&t.0);
    let kit = Doc::Tag(kit_id());
    assert_eq!(app.front_page(), Page::World);
    assert_eq!(app.page_body(Page::World), Body::Dock);

    app.dispatch(Action::OpenDoc(kit));
    assert_eq!(app.front_page(), Page::Doc(kit));
    assert_eq!(app.page_body(Page::Doc(kit)), Body::Dock);
    assert_eq!(
        app.strip_pages(),
        [Page::Link(LinkPage::Home), Page::World, Page::Doc(kit)]
    );

    app.dispatch(Action::NewHopper);
    assert_eq!(app.front_page(), Page::Doc(Doc::Playlists));
    assert_eq!(app.page_body(Page::Doc(Doc::Playlists)), Body::Bench);

    app.dispatch(Action::FocusDoc(Doc::Map));
    assert!(app.choose_level_tab(LevelTab::Scripts));
    assert_eq!(app.front_page(), Page::Scripts);
    assert_eq!(app.page_body(Page::Scripts), Body::Scripts);
    // Opened, the level's scripts stand beside it until they are closed.
    app.sync_pages();
    assert_eq!(app.strip_pages()[1..3], [Page::World, Page::Scripts]);
    app.open_page("world").unwrap();
    assert!(app.strip_pages().contains(&Page::Scripts), "it stays open behind the level");
    app.close_level_page(Page::Scripts);
    assert!(!app.strip_pages().contains(&Page::Scripts));
    app.open_page("cinematics").unwrap();
    app.close_front_page().unwrap();
    assert_eq!(app.front_page(), Page::World, "closed in front, it gives way to the level");
    assert!(!app.strip_pages().contains(&Page::Cinematics));

    app.dispatch(Action::ShowHome);
    assert_eq!(app.front_page(), Page::Link(crate::app::shell::LinkPage::Home));
    assert_eq!(app.page_body(Page::Link(crate::app::shell::LinkPage::Home)), Body::Page(crate::app::shell::LinkPage::Home));
    let view = app.frame_view();
    assert_eq!(view["front"], "home");
    assert_eq!(view["strip"][0], json!({"key": "home", "title": "Home", "pinned": false, "front": true}));
    assert_eq!(view["strip"][1], json!({"key": "world", "title": "World", "pinned": true, "front": false}));
}

/// A drawn body that is not the front page's is kept once while it lasts
/// and again when it comes back; nothing is checked before a frame draws.
#[test]
fn a_body_that_disagrees_with_the_front_page_is_kept_once() {
    let t = Temp::new("frame-check");
    let mut app = level_app(&t.0);
    app.check_body(Page::World, Body::Dock);
    assert_eq!(app.frame_view()["mismatches"]["count"], 0);

    app.frame.body_drawn = Some("dock");
    app.check_body(Page::World, Body::Dock);
    let view = app.frame_view();
    assert_eq!(view["front"], "world");
    assert_eq!((view["body"].clone(), view["agrees"].clone()), (json!("dock"), json!(true)));
    assert_eq!(view["strip"][0]["front"], false);
    assert_eq!(view["strip"][1]["front"], true);

    // A full-width bench (the VR page) drawn while World is in front.
    app.frame.body_drawn = Some("bench");
    for _ in 0..3 {
        app.check_body(Page::World, Body::Dock);
    }
    let view = app.frame_view();
    assert_eq!(view["agrees"], false);
    assert_eq!(view["mismatches"]["count"], 1);
    assert_eq!(
        view["mismatches"]["kept"][0],
        json!({"n": 1, "page": "world", "expected": "dock", "drawn": "bench"})
    );

    app.frame.body_drawn = Some("dock");
    app.check_body(Page::World, Body::Dock);
    app.frame.body_drawn = Some("bench");
    app.check_body(Page::World, Body::Dock);
    assert_eq!(app.frame_view()["mismatches"]["count"], 2);
}

/// The keys `shell.tabs` lists under `frame.strip`, and the one lit.
fn strip(app: &App) -> (Vec<String>, Vec<String>) {
    let view = app.frame_view();
    let pages = view["strip"].as_array().unwrap();
    let key = |p: &Value| p["key"].as_str().unwrap().to_owned();
    (pages.iter().map(key).collect(), pages.iter().filter(|p| p["front"] == true).map(key).collect())
}

/// VR over World: an old open action opens the VR page, a tab of its own
/// in front, drawing the full-width bench; World again leaves it in the
/// strip, and Close page takes it out (docs/apps/studio/frame.md, "Pages
/// and focus").
#[test]
fn a_link_page_is_its_own_page_not_a_body_over_world() {
    let t = Temp::new("link-page");
    let mut app = level_app(&t.0);
    assert_eq!(app.front_page(), Page::World);

    app.dispatch(Action::OpenEngineVr);
    assert_eq!(app.front_page(), Page::Link(LinkPage::Vr));
    assert_eq!(app.page_body(app.front_page()), Body::Page(LinkPage::Vr));
    let (keys, lit) = strip(&app);
    // The level's scripts and cinematics join the strip once they are opened.
    assert_eq!(keys, ["home", "world", "vr"]);
    assert_eq!(lit, ["vr"], "one tab lit, the page the body draws");
    assert_ne!(app.frame_view()["body"], "bench");

    app.dispatch(Action::FocusDoc(Doc::Map));
    assert_eq!(app.front_page(), Page::World);
    let (keys, lit) = strip(&app);
    assert!(keys.contains(&"vr".to_owned()), "{keys:?}");
    assert_eq!(lit, ["world"]);

    app.open_page("vr").unwrap();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Vr));
    // The other old open actions are pages too, over the full width, never
    // in the dock's Bench, which can be hidden.
    app.dispatch(Action::OpenFonts);
    assert_eq!(app.front_page(), Page::Link(LinkPage::Fonts));
    assert_eq!(app.page_body(app.front_page()), Body::Page(LinkPage::Fonts));
    app.dispatch(Action::OpenPage("session".into()));
    assert_eq!(app.front_page(), Page::Link(LinkPage::Session));
    assert_eq!(app.page_body(app.front_page()), Body::Page(LinkPage::Session));
    assert_eq!(strip(&app).0[2..], ["vr", "fonts", "session"]);

    app.close_link_page(LinkPage::Session);
    assert_eq!(app.front_page(), Page::World, "the page under it shows");
    app.close_link_page(LinkPage::Vr);
    assert_eq!(strip(&app).0[2..], ["fonts"]);
    assert!(app.open_page("no-such-page").is_err());
}

/// The pages the menus open, with what each is.
fn menu_pages() -> [(&'static str, Page); 14] {
    [
        ("engine-session", Page::Link(LinkPage::Session)),
        ("engine-rendering", Page::Link(LinkPage::Rendering)),
        ("engine-objects", Page::Link(LinkPage::Objects)),
        ("profiler", Page::Link(LinkPage::Profiler)),
        ("engine-vr", Page::Link(LinkPage::Vr)),
        ("engine-ui", Page::Doc(Doc::Ui)),
        ("engine-hud", Page::Doc(Doc::Hud)),
        ("text", Page::Link(LinkPage::Strings)),
        ("fonts", Page::Link(LinkPage::Fonts)),
        ("controls", Page::Link(LinkPage::Controls)),
        ("films", Page::Link(LinkPage::Films)),
        ("devices", Page::Link(LinkPage::Devices)),
        ("pose", Page::Link(LinkPage::Pose)),
        ("extract", Page::Link(LinkPage::Extract)),
    ]
}

/// Each page the menus open is a page of the strip, one of each: its menu
/// row and its key bring the same page forward, with no game paired, no
/// headset, no screen and no HUD; a second open is still one page; World
/// and back finds it as it was. The Inspect pages and Devices draw their
/// own page, the others the full-width Bench, never the dock's
/// (docs/apps/studio/frame.md, "Pages and focus").
#[test]
fn each_menu_page_opens_once_from_its_row_and_its_key() {
    use super::commands::BarTarget;
    use super::commands::menu_bar::bar_target;
    let t = Temp::new("menu-pages");
    let mut app = level_app(&t.0);
    assert_eq!(app.front_page(), Page::World);
    for (id, page) in menu_pages() {
        let key = app.page_key(page);
        // Devices has no row of its own here, its key the same.
        let action = match bar_target(&app, id) {
            Some(BarTarget::Action(action)) => action,
            _ if id == "devices" => Action::OpenPage(key.clone()),
            _ => panic!("{id} has no action"),
        };
        assert_eq!(action, Action::OpenPage(key.clone()), "{id} opens its page by its key");
        app.dispatch(action.clone());
        app.sync_pages();
        assert_eq!(app.front_page(), page, "{id}");
        app.dispatch(action);
        app.sync_pages();
        let (keys, lit) = strip(&app);
        assert_eq!(keys.iter().filter(|k| **k == key).count(), 1, "{id}: one page, {keys:?}");
        assert_eq!(lit, std::slice::from_ref(&key), "{id}: the one tab lit");
        let body = app.page_body(page);
        assert!(body != Body::Dock, "{id}: never in the dock's Bench");
        if let Page::Link(link) = page {
            assert_eq!(body, link.body(), "{id}");
        }
        // World, then the page again by its key: the same page.
        app.dispatch(Action::OpenPage("world".into()));
        assert_eq!(app.front_page(), Page::World, "{id}");
        assert!(strip(&app).0.contains(&key) , "{id} stays in the strip");
        app.open_page(&key).unwrap();
        assert_eq!(app.front_page(), page, "{id} by key");
        app.dispatch(Action::OpenPage("world".into()));
    }
    assert!(app.open_page("no-such-page").is_err());
}

/// Closing a page from World shows World again and takes the page out of
/// the strip: a link page's Close page, the UI's and the HUD's tab close.
/// The Engine pages open and close with no level open too, and say they
/// have no game.
#[test]
fn a_closed_menu_page_gives_the_front_back() {
    let t = Temp::new("menu-pages-close");
    let mut app = level_app(&t.0);
    for (id, page) in menu_pages() {
        let key = app.page_key(page);
        app.open_page(&key).unwrap();
        assert_eq!(app.front_page(), page, "{id}");
        match page {
            Page::Link(link) => app.close_link_page(link),
            Page::Doc(doc) => app.dispatch(Action::CloseDoc(doc)),
            _ => continue,
        }
        app.sync_pages();
        assert_eq!(app.front_page(), Page::World, "{id} closed");
        assert!(!strip(&app).0.contains(&key), "{id} left the strip");
    }

    // No level, no game: the Engine pages, Devices and Games still open
    // and close.
    let mut bare = App::new();
    bare.set_data_root(t.0.join("bare"));
    for link in [LinkPage::Session, LinkPage::Rendering, LinkPage::Objects, LinkPage::Profiler, LinkPage::Devices, LinkPage::Games, LinkPage::Pose, LinkPage::Mocap, LinkPage::Extract] {
        bare.open_page(link.key()).unwrap();
        assert_eq!(bare.front_page(), Page::Link(link));
        assert_eq!(bare.page_body(Page::Link(link)), Body::Page(link));
        bare.close_link_page(link);
        assert_eq!(bare.front_page(), Page::Link(crate::app::shell::LinkPage::Home), "{link:?} was the last tab: Home");
    }
    // Two pages open: closing the front one brings the other forward;
    // closing that one too lands on Home.
    bare.open_page(LinkPage::Devices.key()).unwrap();
    bare.open_page(LinkPage::Games.key()).unwrap();
    bare.close_link_page(LinkPage::Games);
    assert_eq!(bare.front_page(), Page::Link(LinkPage::Devices));
    bare.close_link_page(LinkPage::Devices);
    assert_eq!(bare.front_page(), Page::Link(crate::app::shell::LinkPage::Home));
    // The UI and HUD tabs open with nothing in them, and close.
    for (key, doc) in [("ui", Doc::Ui), ("hud", Doc::Hud)] {
        bare.open_page(key).unwrap();
        assert_eq!(bare.front_page(), Page::Doc(doc), "{key}");
        assert!(bare.tabs().iter().any(|t| t.doc == doc), "{key} has a tab");
        bare.dispatch(Action::CloseDoc(doc));
        assert!(!bare.tabs().iter().any(|t| t.doc == doc), "{key} closed");
    }
    assert!(bare.open_page("world").is_err(), "World needs a level");
}

/// Home is in front while its link is. Go > Home shows it; a
/// jump from it to the editor leaves it in the strip behind the front tab's
/// page, and the description says so.
#[test]
fn home_is_in_front_only_while_home_is_shown() {
    let t = Temp::new("home-front");
    let mut app = level_app(&t.0);
    app.dispatch(Action::ShowHome);
    assert_eq!((app.front_page(), app.page_body(Page::Link(crate::app::shell::LinkPage::Home))), (Page::Link(crate::app::shell::LinkPage::Home), Body::Page(crate::app::shell::LinkPage::Home)));
    assert_eq!(strip(&app).1, ["home"], "Home is the tab lit");

    // Return to editor: Home stays in the strip, behind World.
    app.leave_home();
    assert!(!app.home_front());
    assert!(strip(&app).0.contains(&"home".to_owned()));
    assert_eq!(app.front_page(), Page::World);
    assert_eq!(app.frame_view()["body"], "dock");
    assert_eq!(strip(&app).1, ["world"]);
}

/// A level that lands after another page came to the front opens its tab
/// behind that page; left alone, it comes to the front.
#[test]
fn a_level_that_lands_late_does_not_take_the_front() {
    let opened = |tag: &str| {
        let t = Temp::new(tag);
        std::fs::write(t.0.join("alpha.map"), fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.loads.background = true;
        app.dispatch(Action::OpenSource(t.0.clone()));
        app.wait_loads();
        app.dispatch(Action::SelectMap("alpha".into()));
        assert!(app.loads.busy());
        (t, app)
    };

    let (_t, mut app) = opened("late-load-alone");
    app.wait_loads();
    assert_eq!(app.front_doc(), Some(Doc::Map));
    assert_eq!(app.front_page(), Page::World);

    let (_t, mut app) = opened("late-load-moved");
    app.dispatch(Action::NewHopper);
    assert_eq!(app.front_page(), Page::Doc(Doc::Playlists));
    app.wait_loads();
    assert!(app.session.is_open());
    assert!(docs(&app).contains(&Doc::Map), "the level's tab opens");
    assert_eq!(app.front_doc(), Some(Doc::Playlists));
    assert_eq!(app.front_page(), Page::Doc(Doc::Playlists));

    // A page with no document of its own stays in front as well.
    let (_t, mut app) = opened("late-load-link");
    app.open_link_page(LinkPage::Fonts);
    app.wait_loads();
    app.sync_bench();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Fonts));
    app.dispatch(Action::FocusDoc(Doc::Map));
    app.sync_bench();
    assert_eq!(app.front_page(), Page::World);
}

/// The page opened last is in front, though no frame drew the document
/// opened before it.
#[test]
fn a_page_opened_before_a_frame_draws_the_last_document_stays_in_front() {
    let t = Temp::new("link-after-doc");
    let mut app = app(&t.0);
    for doc in ["ui", "rules", "skulls"] {
        app.open_page(doc).unwrap();
        for page in ["fonts", "history", "make", "controls"] {
            app.open_page(page).unwrap();
            app.sync_bench();
            assert_eq!(app.front_page(), Page::Link(LinkPage::from_key(page).unwrap()), "{page} after {doc}");
            app.open_page(doc).unwrap();
        }
    }
}

#[test]
fn a_page_opened_after_a_placement_pick_stays_in_front() {
    let t = Temp::new("link-after-placement");
    let mut app = level_app(&t.0);
    app.sync_bench();
    let placement = (BlockKind::Weapons, 0);
    app.dispatch(Action::Select(Some(placement)));
    app.open_page("history").unwrap();
    app.sync_bench();
    assert_eq!(app.front_page(), Page::Link(LinkPage::History));
    assert_eq!(app.session.selection(), vec![placement]);
}

#[test]
fn a_pick_in_a_forge_variant_leaves_the_variant_in_front() {
    let t = Temp::new("forge-pick-front");
    let mut app = level_app(&t.0);
    app.sync_bench();
    app.forge_mode_begin("fixture", forge_doc::Sha256::of(b"an invented map")).unwrap();
    app.sync_bench();
    assert_eq!(app.front_page(), Page::Doc(Doc::Forge));
    let placement = (BlockKind::Weapons, 0);
    for pick in [Some(placement), None, Some(placement)] {
        app.dispatch(Action::Select(pick));
        app.sync_bench();
        assert_eq!(app.session.selection(), Vec::from_iter(pick));
        assert_eq!(app.front_page(), Page::Doc(Doc::Forge), "after picking {pick:?}");
    }
    // The level in front again has the pick, as one made in it.
    app.dispatch(Action::FocusDoc(Doc::Map));
    app.sync_bench();
    assert_eq!(app.front_page(), Page::World);
    assert_eq!(app.session.selection(), vec![placement]);
}

/// A level opened from a link page takes the front from it; one opened
/// after the level is in keeps it.
#[test]
fn a_level_takes_the_front_from_the_page_it_was_opened_from() {
    let t = Temp::new("load-from-link");
    std::fs::write(t.0.join("alpha.map"), fixture::fixture()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.open_link_page(LinkPage::Fonts);
    app.dispatch(Action::SelectMap("alpha".into()));
    assert_eq!(app.front_page(), Page::Link(LinkPage::Fonts));
    app.wait_loads();
    assert_eq!(app.front_page(), Page::World);
    // Before the first frame has seen the level.
    app.open_link_page(LinkPage::Fonts);
    app.sync_bench();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Fonts));
}

/// One asset, one tab: a page key (a review's tag), a field (a Problems
/// row's finding), a document and a queued route all land on the same tab.
#[test]
fn the_same_tag_opens_one_tab_from_every_route() {
    let t = Temp::new("go-same-tab");
    let mut app = level_app(&t.0);
    let kit = Doc::Tag(kit_id());
    // The key is read from a probe with its tags loaded (`sync_tags`): the
    // app the routes run in is the level just opened, its tag list not yet
    // read, as a review's or Problems' key finds it.
    let asset = {
        let probe = Temp::new("go-same-tab-probe");
        let mut probe = level_app(&probe.0);
        probe.sync_tags();
        let tag = probe.tags.tag(kit_id()).unwrap();
        format!("tag:{}:{}", tags::defs::fourcc_text(tag.group), tag.name)
    };
    app.go(Dest::Key(asset.clone())).unwrap();
    assert_eq!(app.front_doc(), Some(kit));
    let tabs = app.tabs().len();
    let routes = [
        Dest::Field { asset: asset.clone(), field: "count".into() },
        Dest::Doc(kit),
        Dest::Key(asset.clone()),
    ];
    for dest in routes {
        app.dispatch(Action::FocusDoc(Doc::Map));
        assert_eq!(app.front_page(), Page::World);
        app.go(dest.clone()).unwrap();
        assert_eq!(app.front_doc(), Some(kit), "{dest:?}");
        assert_eq!(app.tabs().len(), tabs, "{dest:?} opened no second tab");
    }
    app.dispatch(Action::FocusDoc(Doc::Map));
    app.dispatch(Action::Go(Dest::Key(asset)));
    assert_eq!((app.front_doc(), app.tabs().len()), (Some(kit), tabs));
    // A tag the open level lacks is refused, nothing opened.
    assert!(app.go(Dest::Key("tag:weap:objects\\nothing".into())).is_err());
    assert_eq!(app.tabs().len(), tabs);
}

/// A route that edits the level brings World forward over whatever is in
/// front: a tab, the Tags home, Scripts. A level tool comes with it, as a
/// pick in the viewport asks. With no level, the Tags home shows.
#[test]
fn routes_that_edit_the_level_bring_world_forward() {
    let t = Temp::new("go-world");
    let mut app = level_app(&t.0);
    app.dispatch(Action::OpenDoc(Doc::Tag(kit_id())));
    assert_eq!(app.front_page(), Page::Doc(Doc::Tag(kit_id())));
    app.go(Dest::Level).unwrap();
    assert_eq!(app.front_page(), Page::World);

    app.dispatch(Action::NewHopper);
    assert_eq!(app.front_page(), Page::Doc(Doc::Playlists));
    app.go(Dest::Tool(ToolKind::Scenario)).unwrap();
    assert_eq!((app.front_page(), app.tool), (Page::World, ToolKind::Scenario));

    let scripts = app.page_key(Page::Scripts);
    app.open_page(&scripts).unwrap();
    assert_eq!(app.front_page(), Page::Scripts);
    app.go(Dest::Level).unwrap();
    assert_eq!(app.front_page(), Page::World, "Scripts gives way to World");

    let mut bare = App::new();
    bare.set_data_root(t.0.join("bare"));
    bare.go(Dest::Level).unwrap();
    // With no level, World is the Library: it shows, the front stays Home.
    assert_eq!(bare.front_page(), Page::Link(crate::app::shell::LinkPage::Home));
    assert!(bare.library_open());
}

/// A session keeps a page by the address of its link, so each page's reads
/// back as that page.
#[test]
fn every_pages_address_reads_back() {
    for page in LinkPage::ALL {
        let address = page.address();
        assert_eq!(crate::app::graph::Address::parse(&address.to_string()), Ok(address.clone()), "{page:?}");
        assert_eq!(LinkPage::of(&address), Some(page));
    }
}

/// The window is named after the tab in front, whatever page it is and
/// whatever document was in front before it.
#[test]
fn the_window_title_names_the_tab_in_front() {
    let t = Temp::new("title-pages");
    let mut app = level_app(&t.0);
    app.open_page("game-content").unwrap();
    let titled = |app: &App, name: &str| assert_eq!(app.title(), crate::brand::title(Some(name)));
    titled(&app, "Game content");
    for link in LinkPage::ALL {
        app.open_page(link.key()).unwrap();
        assert_eq!(app.front_page(), Page::Link(link));
        titled(&app, &app.page_title(Page::Link(link)));
    }
    for (page, name) in [(Page::Scripts, "Scripts"), (Page::Cinematics, "Cinematics")] {
        let key = app.page_key(page);
        app.open_page(&key).unwrap();
        titled(&app, name);
    }
    for key in ["playlists", "skulls", "campaigns", "ui"] {
        app.open_page(key).unwrap();
        let Page::Doc(doc) = app.front_page() else { panic!("{key} is a document") };
        titled(&app, &app.doc_title(doc));
    }
    app.open_page("world").unwrap();
    titled(&app, &app.doc_title(Doc::Map));
    app.open_page("home").unwrap();
    titled(&app, "Home");
}

/// The level's Scripts and Cinematics are keyed by the level: the open
/// one's keys open them, another level's are refused.
#[test]
fn scripts_and_cinematics_are_keyed_by_the_open_level() {
    let t = Temp::new("go-level-keys");
    let mut app = level_app(&t.0);
    for page in [Page::Scripts, Page::Cinematics, Page::Sky] {
        let key = app.page_key(page);
        let (word, map) = key.split_once(':').expect("a level's key names it");
        assert_eq!(Some(map), app.loaded_map());
        app.open_page(&key).unwrap();
        assert_eq!(app.front_page(), page);
        assert!(app.open_page(&format!("{word}:elsewhere")).is_err(), "{word} of a level not open");
        assert_eq!(app.front_page(), page);
    }
}

/// The close commands cannot remove Home or let a background close
/// take the keyboard away from it. File > Close scenario closes the map.
#[test]
fn home_closes_as_any_tab_and_stays_through_close_others_and_close_scenario() {
    use super::shell::CloseBatch;
    let t = Temp::new("home-closes");
    let mut app = level_app(&t.0);
    let kit = Doc::Tag(kit_id());
    app.dispatch(Action::OpenDoc(kit));
    app.dispatch(Action::ShowHome);
    let before = app.strip_pages();
    assert_eq!(before.first(), Some(&Page::Link(LinkPage::Home)));
    app.close_front_page().unwrap();
    assert!(!app.home_front(), "what was behind it comes in front");
    assert_eq!(app.strip_pages(), before[1..]);
    app.dispatch(Action::ShowHome);
    app.sync_pages();
    assert_eq!(app.strip_pages(), before);

    app.dispatch(Action::CloseBatch(Some(Doc::Map), CloseBatch::Others));
    assert!(!app.strip_pages().contains(&Page::Doc(kit)));
    assert!(app.home_front());
    assert_eq!(strip(&app).0[0], "home");
    app.open_page("world").unwrap();
    app.dispatch(Action::CloseDoc(Doc::Map));
    assert_eq!(app.strip_pages(), [Page::Link(LinkPage::Home)]);
    assert!(app.home_front());
    app.close_front_page().unwrap();
    assert!(app.strip_pages().is_empty());
    assert!(app.close_front_page().is_err(), "nothing is open");
}

/// The keyboard's way through the strip: the next and the previous page,
/// wrapping, and Close page on a tab; World stays.
#[test]
fn the_strip_steps_and_closes_from_the_keyboard() {
    let t = Temp::new("go-step");
    let mut app = level_app(&t.0);
    let kit = Doc::Tag(kit_id());
    app.dispatch(Action::OpenDoc(kit));
    let strip = app.strip_pages();
    assert_eq!(strip.last(), Some(&Page::Doc(kit)));
    app.step_page(true).unwrap();
    assert_eq!(app.front_page(), strip[0], "the last page wraps to the first");
    app.step_page(false).unwrap();
    assert_eq!(app.front_page(), Page::Doc(kit), "and back");
    for _ in 0..strip.len() {
        app.step_page(true).unwrap();
    }
    assert_eq!(app.front_page(), Page::Doc(kit), "a full turn comes home");

    app.close_front_page().unwrap();
    assert!(!app.tabs().iter().any(|t| t.doc == kit));
    app.go(Dest::Level).unwrap();
    assert!(app.close_front_page().is_err(), "World is pinned");
    assert_eq!(app.front_page(), Page::World);
}

/// Films and clips open through the same keys: a film's key brings
/// Captures forward, a clip that is not listed is refused in words.
#[test]
fn films_and_clips_open_by_key() {
    let t = Temp::new("go-films");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let film = t.0.join("data/films/none.film");
    app.open_page(&format!("{}:{}", super::films::FILM, film.display())).unwrap();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Films));
    let e = app.open_page("clip:0-1:nowhere").unwrap_err();
    assert!(e.contains("films.clips.list"), "{e}");
}

/// The deep links write no focus of their own: Problems rows, reviews,
/// viewport picks, a field's references, the chain's hops and the Rules
/// rows go through the one resolver (`App::go`, `App::open_page`,
/// `App::hop_to`). The old writers stay at zero: a tool switch, the
/// setup-page switch, the lens hop beside the resolver, a direct tool
/// write.
#[test]
fn deep_links_write_no_focus_of_their_own() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let read = |rel: &str| std::fs::read_to_string(src.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let old = [
        concat!("Action::", "SetTool("),
        concat!("Action::", "Show(Surface"),
        concat!("self.", "tool = "),
        concat!("app.", "tool = "),
        concat!(".set_", "tool("),
    ];
    let deep_links = [
        "app/problems.rs",
        "app/review.rs",
        "fields.rs",
        "ui.rs",
        "ui/tags.rs",
        "ui/level_assets.rs",
        "ui/frame.rs",
        "ui/content_rows.rs",
        "ui/screens/setup/mod.rs",
        "ui/screens/setup/campaign.rs",
        "app/game_setup.rs",
        "app/game_setup/game_content.rs",
        "app/game_setup/game_type.rs",
    ];
    let mut found = Vec::new();
    for rel in deep_links {
        for (n, line) in read(rel).lines().enumerate() {
            for writer in old.iter().filter(|w| line.contains(**w)) {
                found.push(format!("{rel}:{}: {writer}", n + 1));
            }
        }
    }
    // The setup-page switch and the lens hop are gone from the crate.
    let gone = [concat!("Setup", "Page"), concat!("hop", "_lens")];
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                for word in gone.iter().filter(|w| text.contains(**w)) {
                    found.push(format!("{}: {word}", path.display()));
                }
            }
        }
    }
    assert_eq!(found, Vec::<String>::new(), "focus written beside the resolver");
}

/// Save and Undo resolve from the page in front: a page that edits no
/// document saves nothing of the changed level behind it, Strings saves
/// its own drafts, and an Undo there brings the level's editor forward
/// before it steps.
#[test]
fn save_and_undo_follow_the_page_in_front() {
    use super::commands::MenuCommand;
    use super::string_drafts::DraftKey;
    let t = Temp::new("visible-save");
    let mut app = app(&t.0);
    let first = count(&app);
    set(&mut app, kit_id(), "count", json!(first + 1));
    assert_eq!(app.visible_doc(), Some(Doc::Map));
    for key in ["session", "devices", "strings", "controls"] {
        app.open_page(key).unwrap();
        assert_eq!(app.visible_doc(), None, "{key}");
        assert!(app.save_action().is_err(), "{key} saves nothing of the level");
        assert!(MenuCommand::Save.item(&app).action.is_none(), "{key}: File > Save is off");
    }
    assert_eq!(app.edit_owner(true), None, "a cursor edit cannot reach the level behind it");
    app.dispatch(Action::Undo);
    assert_eq!(count(&app), first + 1);
    assert_eq!(app.front_page(), Page::Link(LinkPage::Controls));
    app.open_page("strings").unwrap();
    let draft = DraftKey { map: "alpha".into(), language: "English".into(), id: "x".into(), package: String::new() };
    app.string_drafts.set(draft, "words".into());
    // Another group in view: the draft is not the page's to save.
    let shown = |language: &str| super::string_drafts::DraftGroup { map: "alpha".into(), language: language.into(), package: String::new() };
    app.string_drafts.listed = Some(shown("French"));
    assert!(app.save_action().is_err(), "Strings saves only the group it lists");
    app.string_drafts.listed = Some(shown("English"));
    assert_eq!(app.save_action(), Ok(Action::SaveStrings), "Strings saves its drafts");
    assert_eq!(MenuCommand::Save.item(&app).action, Some(Action::SaveStrings));

    app.open_page("session").unwrap();
    app.dispatch(Action::Undo);
    assert_eq!(count(&app), first, "the level's step is taken");
    assert_eq!(app.front_page(), Page::World, "and the level is in sight");
}

/// An open brings the bench to the tag it puts in front, as a tab click
/// does: the selected tab, the header's link and the work area's lens name
/// one document. Open as Tag data shows the field panel also for a tag whose
/// link remembered another lens on an earlier visit.
#[test]
fn an_open_brings_the_bench_to_the_tag_in_front() {
    let t = Temp::new("open-bench");
    let mut app = app(&t.0);
    let asset = |app: &App, id: TagId| {
        let tag = app.tags.tag(id).unwrap();
        format!("tag:{}:{}", tags::defs::fourcc_text(tag.group), tag.name)
    };
    // The tag the header's link addresses, and its lens.
    let bench = |app: &App| -> Option<(TagId, String)> {
        let link = app.frame.chain.current()?;
        let super::graph::Address::Tag { key, .. } = &link.address else {
            return None;
        };
        let id = app.tags.tags().iter().find(|t| t.group == key.group && t.name == key.path)?.id;
        Some((id, link.lens.clone()))
    };
    let (weap, kit) = (asset(&app, weap_id()), asset(&app, kit_id()));

    app.dispatch(Action::OpenAsset { asset: weap.clone(), map: None });
    assert_eq!(app.front_doc(), Some(Doc::Tag(weap_id())));
    assert_eq!(bench(&app).map(|b| b.0), Some(weap_id()));

    app.dispatch(Action::OpenFields { asset: kit.clone(), map: None });
    assert_eq!(app.front_doc(), Some(Doc::Tag(kit_id())));
    assert_eq!(bench(&app), Some((kit_id(), "data".to_owned())));

    // Back to the weapon, then the weapon as fields: its remembered link
    // takes the field panel.
    app.dispatch(Action::OpenAsset { asset: weap.clone(), map: None });
    assert_eq!(bench(&app).map(|b| b.0), Some(weap_id()));
    app.dispatch(Action::OpenFields { asset: weap, map: None });
    assert_eq!(app.front_doc(), Some(Doc::Tag(weap_id())));
    assert_eq!(bench(&app), Some((weap_id(), "data".to_owned())));
}

/// The side panel's Inspector beside the World edits a placement's tag in
/// place (docs/apps/studio/editor-tags.md, "Beside the World"): the write
/// is the tag's change in the one document, the World stays in front with
/// the placement selected, the paired game is sent it, and the tag's own
/// Undo takes it back. A refusal is kept for the Inspector to say, with
/// the page unchanged.
#[test]
fn a_side_inspector_edit_keeps_the_world_and_reaches_the_game() {
    let t = Temp::new("side-inspector-edit");
    let mut app = level_app(&t.0);
    app.sync_tags();
    let placement = (BlockKind::Weapons, 0);
    app.dispatch(Action::Select(Some(placement)));
    let (page, front) = (app.front_page(), app.front_doc());
    assert_eq!(page, Page::World);
    let kept = |app: &App| {
        assert_eq!(app.front_page(), page, "the page stays");
        assert_eq!(app.front_doc(), front, "the tab stays");
        assert_eq!(app.session.selection(), vec![placement], "the selection stays");
    };

    let write = set_field(&app.tags, weap_id(), "speed", &json!(3.5)).unwrap();
    app.dispatch(Action::InspectorTag(write));
    app.dispatch(Action::InspectorTag(TagAction::Seal));
    assert_eq!(speed(&app), 3.5);
    assert!(app.tags.is_changed(weap_id()), "the tag is changed, as a Tags page edit marks it");
    kept(&app);

    // What the paired game is sent: the document's diff from what it holds.
    let (writes, _) = crate::play::tag_sync::diff(&crate::play::tag_sync::TagBaseline::default(), &app.tags);
    assert!(
        writes.iter().any(|w| w.tag == weap_id() && w.at == tag_tests::WEAP && w.value == 3.5f32.to_le_bytes()),
        "the speed write goes to the game"
    );

    // The tag's Undo, the Inspector's row: the edit goes, the World stays.
    assert!(app.doc_can(Doc::Tag(weap_id())).0, "the tag's Undo is on");
    app.dispatch(Action::UndoDoc(Doc::Tag(weap_id())));
    assert_eq!(speed(&app), 2.5);
    assert!(!app.tags.is_changed(weap_id()));
    kept(&app);

    // A refused edit is said for its tag, beside the World.
    app.dispatch(Action::InspectorTag(TagAction::Write(TagWrite {
        tag: weap_id(),
        address: 0xffff_ff00,
        bytes: vec![0; 4],
        label: "nowhere".into(),
        merge: None,
    })));
    assert!(app.tag_refusal(weap_id()).is_some_and(|why| why.contains("outside")), "{:?}", app.tag_refusal(weap_id()));
    kept(&app);
    let write = set_field(&app.tags, weap_id(), "speed", &json!(4.0)).unwrap();
    app.dispatch(Action::InspectorTag(write));
    assert!(app.tag_refusal(weap_id()).is_none(), "an edit made clears it");
}

#[test]
fn the_controls_tab_owns_its_history_and_unsaved_row() {
    use super::controls::View;
    use super::edit_owner::EditOwner;
    use super::level_file::tests::Temp as Package;
    let temp = Package::with("controls-shell", &fixture::fixture_at_end());
    let mut app = temp.open();
    app.open_page("controls").unwrap();
    app.controls_open(View::Headset).unwrap();
    let mut headset = app.controls.headset();
    headset.dominant_left = !headset.dominant_left;
    app.controls_edit_headset(headset).unwrap();
    assert_eq!(app.edit_owner(true), Some(EditOwner::Controls));
    assert_eq!(app.save_action(), Ok(Action::SaveControls));
    let frame = app.frame_view();
    assert_eq!(frame["body"], "page:controls");
    let page = frame["strip"].as_array().unwrap().iter().find(|p| p["key"] == "controls").unwrap();
    assert_eq!(page["dirty"], true);
    assert_eq!(page["can_undo"], true);
    assert_eq!(page["can_redo"], false);
    app.dispatch(Action::Undo);
    assert!(!app.controls.dirty());
    assert_eq!(app.edit_owner(false), Some(EditOwner::Controls));
    app.dispatch(Action::Redo);
    app.close_link_page(LinkPage::Controls);

    let edits = app.unsaved_rows();
    let (row, _) = edits.iter().find(|(_, label)| label == "Cursors and buttons").unwrap();
    assert!(row.saves_here());
    app.review_pending(row);
    assert_eq!(app.front_page(), Page::Link(LinkPage::Controls));
    assert_eq!(app.controls.headset(), headset);
    assert!(app.save_pending(std::slice::from_ref(row)).is_empty());
    assert!(!app.controls.dirty());
    app.dispatch(Action::Undo);
    assert!(app.controls.dirty());
    app.discard_pending(row);
    assert!(!app.controls.dirty());
    assert_eq!(app.controls.headset(), headset);
}
