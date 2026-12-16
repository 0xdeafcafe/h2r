//! `imports.*` over an invented disc folder (two Custom Edition maps) and
//! invented store files: no converter runs.
use super::content_tests::folder;
use super::*;

/// A Halo 1 store where `alpha` converted (with a loss) and `beta` failed.
fn store(data: &Path) {
    let dir = ::content::store::tags_root(data).join("halo1");
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    std::fs::write(
        dir.join("levels/alpha.toml"),
        "stem = \"alpha\"\nkind = \"multiplayer\"\nsource = \"ce\"\nsandbox = \"halo1\"\nscenario = \"scnr:halo1\\\\levels\\\\alpha\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("errors.txt"),
        "error\tbeta\tscnr\thalo1\\levels\\beta\tthe map has no BSP\th1.9\nerror\talpha\tbitm\thalo1\\a\tno Halo 2 form\n",
    )
    .unwrap();
    std::fs::write(dir.join("converter"), "h1.9\n").unwrap();
}

fn ready(t: &Temp) -> (App, Api) {
    let dir = t.path("disc");
    folder(&dir);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    store(&t.path("data"));
    let mut api = Api::new();
    call(&mut api, &mut app, m::CONTENT_SOURCES, json!({"folder": dir.display().to_string(), "wait": true}));
    (app, api)
}

#[test]
fn imports_lists_and_selects_registered_evolved_store() {
    let t = Temp::new("imports-evolved");
    let (mut app, mut api) = ready(&t);
    let levels = ::content::store::tags_root(&t.path("data")).join("campaign-evolved/levels");
    std::fs::create_dir_all(&levels).unwrap();
    std::fs::write(levels.join("e10.toml"), "stem = \"e10\"\nkind = \"campaign\"\nsource = \"disc\"\nsandbox = \"halo2\"\nscenario = \"scnr:campaign-evolved\\\\levels\\\\e10\"\n").unwrap();
    let list = call(&mut api, &mut app, m::IMPORTS_LIST, json!({"game":"campaign-evolved", "refresh":true}));
    assert_eq!(list["games"][0]["maps"][0]["map"], "e10");
    assert_eq!(list["games"][0]["maps"][0]["state"], "converted");
    let view = call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"game":"campaign-evolved", "open":true}));
    assert_eq!(view["game"], "campaign-evolved");
}

#[test]
fn imports_list_states_each_map_and_its_gaps() {
    let t = Temp::new("imports-list");
    let (mut app, mut api) = ready(&t);
    let r = call(&mut api, &mut app, m::IMPORTS_LIST, json!({"game": "halo1"}));
    let g = &r["games"][0];
    assert_eq!(g["game"], "halo1");
    assert_eq!(g["converter"], "h1.9");
    assert_eq!(g["sources"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(g["sources"][0]["kind"], "ce");
    let maps = g["maps"].as_array().unwrap();
    let alpha = maps.iter().find(|m| m["map"] == "alpha").unwrap();
    assert_eq!((alpha["state"].clone(), alpha["kind"].clone()), (json!("converted"), json!("multiplayer")));
    assert_eq!(alpha["gaps"], 1, "its one named error is a gap");
    let beta = maps.iter().find(|m| m["map"] == "beta").unwrap();
    assert_eq!(beta["state"], "failed");
    assert!(beta["error"].as_str().unwrap().contains("no BSP"), "{beta}");
    assert_eq!((g["counts"]["converted"].clone(), g["counts"]["failed"].clone()), (json!(1), json!(1)));
    // A map is listed by its title and group, and its gaps by tag kind.
    assert_eq!((alpha["title"].clone(), alpha["group"].clone()), (json!("Alpha"), json!("multiplayer")));
    assert_eq!(alpha["gap_groups"][0], json!({"kind": "bitm", "severity": "error", "count": 1}));
    // The summary counts gaps by severity.
    assert_eq!(g["counts"]["gaps"], json!({"errors": 2, "refused": 0, "left_out": 0}));
    // One of the source's two maps is in the store: the source is partly converted,
    // whatever the installer's own dry run says.
    assert_eq!((g["sources"][0]["state"].clone(), g["sources"][0]["converted"].clone(), g["sources"][0]["maps"].clone()), (json!("partial"), json!(1), json!(2)));
    // The installer also requires a Halo 1 disc, absent from this fixture.
    assert_eq!(g["sources"][0]["install"], "probe_failed");
    // Both games answer by default; Halo 3's store is empty.
    let both = call(&mut api, &mut app, m::IMPORTS_LIST, json!({}));
    assert_eq!(both["games"].as_array().unwrap().len(), h1_store::key::Game::all().len());
    assert_eq!(both["games"][1]["maps"], json!([]));
    // A state and a search narrow the list.
    let failed = call(&mut api, &mut app, m::IMPORTS_LIST, json!({"game": "halo1", "state": "failed"}));
    assert_eq!(failed["games"][0]["maps"].as_array().unwrap().len(), 1);
    let found = call(&mut api, &mut app, m::IMPORTS_LIST, json!({"game": "halo1", "query": "alp"}));
    assert_eq!(found["games"][0]["maps"][0]["map"], "alpha");
    assert_eq!(code_of(api.call(&mut app, m::IMPORTS_LIST, json!({"state": "lost"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::IMPORTS_LIST, json!({"game": "halo2"}))), code::INVALID_PARAMS);
}

#[test]
fn imports_log_reads_a_maps_lines() {
    let t = Temp::new("imports-log");
    let (mut app, mut api) = ready(&t);
    let none = call(&mut api, &mut app, m::IMPORTS_LOG, json!({"game": "halo3"}));
    assert_eq!((none["exists"].clone(), none["lines"].clone()), (json!(false), json!([])));
    let log = ::content::store::tags_root(&t.path("data")).join("halo1/import.log");
    std::fs::write(&log, "== alpha ==\nok\n== beta ==\nthe map has no BSP\n").unwrap();
    let r = call(&mut api, &mut app, m::IMPORTS_LOG, json!({"game": "halo1", "map": "beta"}));
    assert_eq!((r["exists"].clone(), r["lines"].clone(), r["total"].clone()), (json!(true), json!(["the map has no BSP"]), json!(4)));
    let all = call(&mut api, &mut app, m::IMPORTS_LOG, json!({"game": "halo1", "lines": 1}));
    assert_eq!(all["lines"], json!(["the map has no BSP"]));
    call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"game":"halo1","map":"alpha","log":true}));
    assert_eq!(app.imports.log.as_ref().unwrap().lines, ["ok"]);
    call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"map":"beta"}));
    assert!(app.imports.log.is_none());
}

#[test]
fn imports_actions_refuse_what_they_cannot_do() {
    let t = Temp::new("imports-actions");
    let (mut app, mut api) = ready(&t);
    // Halo 3 has no source in the folder; an unknown map has no source.
    for params in [json!({"game": "halo3"}), json!({"game": "halo1", "map": "zzz"}), json!({"game": "halo1", "source": "halo3"})] {
        assert_eq!(code_of(api.call(&mut app, m::IMPORTS_CONVERT, params.clone())), code::REFUSED, "{params}");
    }
    // A failed map does not open.
    let e = api.call(&mut app, m::IMPORTS_OPEN, json!({"game": "halo1", "map": "beta"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("failed"), "{}", e.message);
    assert_eq!(code_of(api.call(&mut app, m::IMPORTS_OPEN, json!({"game": "halo1", "map": "zzz"}))), code::REFUSED);
}

#[test]
fn imports_view_opens_the_page_tab() {
    use crate::app::shell::{LinkPage, Page};
    let t = Temp::new("imports-view");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"open": true, "game": "halo3", "problems": true, "query": "ri"}));
    assert_eq!(v, json!({"open": true, "game": "halo3", "problems": true, "query": "ri", "map": null, "mode": "overview"}));
    assert!(app.imports_visible());
    assert_eq!(app.front_page(), Page::Link(LinkPage::Imports));
    assert_eq!(app.frame.drawer, None, "Imports is a page, not a drawer tab");
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert_eq!(tabs["frame"]["front"], "imports", "{tabs}");
    assert_eq!(tabs["frame"]["body"], "page:imports", "{tabs}");
    // A second open focuses the one tab.
    call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"open": true}));
    let strip = call(&mut api, &mut app, m::SHELL_TABS, Value::Null)["frame"]["strip"].clone();
    assert_eq!(strip.as_array().unwrap().iter().filter(|p| p["key"] == "imports").count(), 1, "{strip}");
    let v = call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"map": "alpha", "open": false}));
    assert_eq!((v["open"].clone(), v["map"].clone()), (json!(false), json!("alpha")));
    assert_ne!(app.front_page(), Page::Link(LinkPage::Imports), "closing takes the page out of the strip");
    let strip = call(&mut api, &mut app, m::SHELL_TABS, Value::Null)["frame"]["strip"].clone();
    assert!(strip.as_array().unwrap().iter().all(|p| p["key"] != "imports"), "{strip}");
    let v = call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"map": null, "log": true}));
    assert_eq!(v["map"], Value::Null);
    assert!(app.imports_visible());
    assert!(app.imports.log.as_ref().unwrap().path.is_none());
    assert_eq!(code_of(api.call(&mut app, m::IMPORTS_VIEW, json!({"game": "nope"}))), code::INVALID_PARAMS);
}

/// The Content menu's Imports..., `shell.panel` and `shell.open` all
/// bring the one Imports page to the front.
#[test]
fn imports_menu_panel_and_page_key_open_the_page() {
    use crate::app::shell::{LinkPage, Page};
    let t = Temp::new("imports-open-ways");
    let (mut app, mut api) = ready(&t);
    call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "imports"}));
    assert_eq!(app.front_page(), Page::Link(LinkPage::Imports));
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "tags"}));
    assert!(!app.imports_visible());
    call(&mut api, &mut app, m::SHELL_PANEL, json!({"panel": "imports"}));
    assert_eq!(app.front_page(), Page::Link(LinkPage::Imports));
    assert_eq!(app.frame.drawer, None);
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "tags"}));
    let opened = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "imports"}));
    assert_eq!(opened["frame"]["front"], "imports", "{opened}");
}

/// `lighting.lightmaps` reads each BSP's bundle off the disk and the
/// World's shadings, with no bake and no game; a map that is not custom
/// has the shadings alone.
#[test]
fn lighting_lightmaps_reads_the_disk_and_the_shadings() {
    let t = Temp::new("lightmaps-status");
    let mut app = app(&t);
    let mut api = Api::new();
    let r = call(&mut api, &mut app, m::LIGHTING_LIGHTMAPS, json!({"map": "ascension"}));
    assert_eq!((r["custom"].clone(), r["bsps"].clone(), r["bake"].clone()), (json!(false), json!([]), Value::Null));
    assert!(r["refused"].as_str().unwrap().contains("not a custom map"), "{r}");
    crate::app::light_bake::gate::studio_map(&t.path("data"), "ascension");
    app.package_sets.changed();
    let r = call(&mut api, &mut app, m::LIGHTING_LIGHTMAPS, json!({"map": "ascension"}));
    assert_eq!((r["map"].clone(), r["baked"].clone(), r["custom"].clone()), (json!("ascension"), json!(0), json!(true)));
    assert_eq!(r["bsps"], json!([]));
    assert_eq!(r["view"]["shading"], "game");
    let ids: Vec<&str> = r["view"]["shadings"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&"lightmap_density"), "{ids:?}");
    let dir = t.path("data").join("lightmaps/ascension-bsp0");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("abc.h2lm"), vec![0u8; 64]).unwrap();
    let r = call(&mut api, &mut app, m::LIGHTING_LIGHTMAPS, json!({"map": "ascension"}));
    assert_eq!((r["baked"].clone(), r["bsps"][0]["state"].clone(), r["bsps"][0]["bytes"].clone()), (json!(1), json!("abc"), json!(64)));
    assert!(r["last_baked_ms"].as_u64().is_some());
    // The density view is set as any shading is.
    let set = call(&mut api, &mut app, m::VIEW_LIGHTING, json!({"mode": "lightmap_density"}));
    assert_eq!(set["mode"], "lightmap_density");
    let r = call(&mut api, &mut app, m::LIGHTING_LIGHTMAPS, json!({}));
    assert_eq!(r["view"]["shading"], "lightmap_density");
}

/// `lighting.view` shows the World's Environment tool on its Bake section
/// (the lightmaps' home, with no window of their own), sets the shading,
/// and says what the game was told (nothing with no game). The Bake
/// confirm is lighting.bake's.
#[test]
fn lighting_view_shows_the_bake_section_in_the_world() {
    let t = Temp::new("lightmaps-section");
    let mut app = app(&t);
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::LIGHTING_VIEW, json!({}));
    assert_eq!((v["open"].clone(), v["shading"].clone()), (json!(false), json!("game")));
    assert!(v.get("confirm").is_none());
    assert_eq!(v["game"], json!({"told": null, "mode": null}));
    for bad in [json!({"confirm": true}), json!({"open": false}), json!({"shading": "nope"})] {
        assert_eq!(code_of(api.call(&mut app, m::LIGHTING_VIEW, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    // The side panel the session kept hidden shows the section.
    let index = app.dock_index();
    app.frame.docks[index].side_hidden = true;
    let v = call(&mut api, &mut app, m::LIGHTING_VIEW, json!({"open": true, "shading": "lightmap"}));
    assert_eq!((v["open"].clone(), v["shading"].clone()), (json!(true), json!("lightmap")));
    assert_eq!(app.lighting.id(), "lightmap");
    assert_eq!(app.level_tab(), Some(crate::app::level_tab::LevelTab::Environment));
    assert_eq!(app.env_tab.now, app.lightmaps_section());
    assert!(app.frame.docks[app.dock_index()].side_open());
    // Content > Lightmaps is the same, and brings the World forward.
    app.choose_level_tab(crate::app::level_tab::LevelTab::Outliner);
    app.frame.home = true;
    app.dispatch(crate::app::Action::OpenLightmaps);
    assert!(app.lightmaps_shown());
    assert!(!app.frame.home, "the World is in front of Home");
    // With no level, there is nothing to show.
    let mut blank = App::new();
    assert_eq!(code_of(api.call(&mut blank, m::LIGHTING_VIEW, json!({"open": true}))), code::REFUSED);
}

/// The Bake button asks first: `ask` does what the click does and starts
/// nothing, `confirm` settles it.
#[test]
fn lighting_bake_asks_before_it_starts() {
    let t = Temp::new("lightmaps-bake-confirm");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::LIGHTING_BAKE, json!({"confirm": true}))), code::REFUSED, "nothing waits");
    // A disc map is not baked: not even its confirm is armed.
    assert_eq!(code_of(api.call(&mut app, m::LIGHTING_BAKE, json!({"map": "ascension", "ask": true}))), code::REFUSED);
    assert!(app.light_bake.confirm.is_none());
    crate::app::light_bake::gate::studio_map(&t.path("data"), "ascension");
    app.package_sets.changed();
    let v = call(&mut api, &mut app, m::LIGHTING_BAKE, json!({"map": "ascension", "all": true, "tier": "draft", "ask": true}));
    assert_eq!(v["asked"], true);
    assert_eq!(v["question"], "Bake every BSP of ascension at draft? About 6 seconds a BSP.");
    assert!(app.light_bake.last().is_none(), "no bake started");
    assert!(app.light_bake.confirm.is_some());
    let v = call(&mut api, &mut app, m::LIGHTING_BAKE, json!({"confirm": false}));
    assert_eq!(v["dropped"], true);
    assert!(app.light_bake.confirm.is_none());
    assert!(app.light_bake.last().is_none());
}

#[test]
fn imports_view_evolved_tab_has_no_conversion_log() {
    let t = Temp::new("imports-view-evolved");
    let mut app = app(&t);
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"game":"campaign-evolved"}));
    assert_eq!(v["game"], "campaign-evolved");
    assert_eq!(code_of(api.call(&mut app, m::IMPORTS_VIEW, json!({"log":true}))), code::REFUSED);
    let v = call(&mut api, &mut app, m::IMPORTS_VIEW, json!({"map":"e10"}));
    assert_eq!(v["game"], "campaign-evolved");
    assert_eq!(v["map"], "e10");
}
