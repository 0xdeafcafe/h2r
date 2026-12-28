//! `map.new`'s refusals (docs/apps/studio/agent-api/agent-api.md, "New maps"): the build
//! itself is `starter-map`'s tests; here the wire says why it can't start.

use super::*;

#[test]
fn map_fork_scopes_only_selected_items() {
    let t = Temp::new("map-fork");
    let mut app = app(&t);
    let mut api = Api::new();
    call(
        &mut api,
        &mut app,
        m::PACKAGE_NEW,
        json!({"id": "mine", "name": "Mine"}),
    );
    let dir = t.path("data/packages/mine");
    for (file, maps) in [("art.yaml", json!("all")), ("other.yaml", json!(["example"]))] {
        std::fs::write(dir.join(file), "[]\n").unwrap();
        call(
            &mut api,
            &mut app,
            m::PACKAGE_ITEM_ADD,
            json!({
                "id": "mine", "item": {"kind": "edits", "source": file, "maps": maps},
            }),
        );
    }
    let applied = call(&mut api, &mut app, m::PATCHES_ADD, json!({
        "package": "mine", "maps": ["example"], "tag": "jpt!:invented\\impact",
        "path": "damage_lower_bound", "value": 2.0,
    }));
    assert_eq!(applied["patch"]["maps"], json!(["example"]));
    let manifest = dir.join("package.toml");
    let before = std::fs::read(&manifest).unwrap();
    for indices in [json!([0, 9]), json!([0, 0])] {
        assert_eq!(
            code_of(api.call(
                &mut app,
                m::MAP_FORK,
                json!({
                    "base": "example", "name": "Orphaned", "package": "mine", "items": indices,
                })
            )),
            code::INVALID_PARAMS
        );
    }
    assert_eq!(std::fs::read(&manifest).unwrap(), before);
    assert!(!dir.join("maps/orphaned.toml").exists());
    let params = json!({"base": "example", "name": "Orphaned", "package": "mine", "items": [0, 2]});
    let fork = call(&mut api, &mut app, m::MAP_FORK, params.clone());
    assert_eq!(fork["project"], "mine/orphaned");
    let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
    let lock = ::workspace::read_lock(&dir).unwrap().unwrap();
    assert!(::workspace::lock_findings(&lock, &loaded.package.lock).is_empty());
    let items = &loaded.package.manifest.items;
    assert_eq!(
        items[0].maps,
        ::content::package::Maps::Names(vec!["orphaned".into()])
    );
    assert_eq!(
        items[1].maps,
        ::content::package::Maps::Names(vec!["example".into()])
    );
    assert_eq!(items[2].maps, items[0].maps);
    let patch = std::fs::read_to_string(dir.join("patches.yaml")).unwrap();
    assert_eq!(::workspace::patches::parse(&patch).unwrap()[0].maps, items[0].maps);
    let source = &loaded.files[items[3].source.as_ref().unwrap()];
    let spec = ::workspace::MapSpec::parse(source).unwrap();
    assert_eq!(
        (spec.name.as_str(), spec.base.as_str()),
        ("orphaned", "example")
    );
    assert!(spec.studio);
    assert_eq!(
        code_of(api.call(&mut app, m::MAP_FORK, params)),
        code::REFUSED
    );
}

#[test]
fn map_new_names_why_it_cannot_start() {
    let t = Temp::new("map-new");
    let mut app = app(&t);
    let mut api = Api::new();
    // The invented source has no coagulation or 05a_deltaapproach.
    for kind in ["multiplayer", "campaign"] {
        let r = api.call(&mut app, m::MAP_NEW, json!({"name": "Yard", "kind": kind}));
        let e = r.as_ref().expect_err("refused").message.clone();
        assert_eq!(code_of(r), code::REFUSED, "{kind}");
        assert!(e.contains("coagulation") || e.contains("05a_deltaapproach"), "{e}");
    }
    assert_eq!(
        code_of(api.call(&mut app, m::MAP_NEW, json!({"name": "Yard", "kind": "firefight"}))),
        code::INVALID_PARAMS
    );
    assert_eq!(code_of(api.call(&mut app, m::MAP_NEW, json!({"name": "9 lives"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::MAP_NEW, json!({}))), code::INVALID_PARAMS);
    assert!(app.new_map_running().is_none());
    let yard = t.path("data").join("maps").join("yard");
    assert!(!yard.exists(), "nothing written");
    // A name that is taken is said at once, not after the build.
    std::fs::create_dir_all(&yard).unwrap();
    let taken = api.call(&mut app, m::MAP_NEW, json!({"name": "Yard"})).unwrap_err();
    assert_eq!(taken.code, code::REFUSED);
    assert!(taken.message.contains("a level called yard already exists"), "{}", taken.message);
    assert!(app.new_map_running().is_none());
}

#[test]
fn map_share_names_why_it_cannot_start() {
    let t = Temp::new("map-share");
    let mut app = app(&t);
    let mut api = Api::new();
    let mut why = |params: Value| {
        let r = api.call(&mut app, m::MAP_SHARE, params);
        let says = r.as_ref().expect_err("refused").message.clone();
        (code_of(r), says)
    };
    assert_eq!(why(json!({})).0, code::NO_DOCUMENT, "no package is open");
    assert_eq!(why(json!({"map": "../yard"})).0, code::INVALID_PARAMS);
    let (code, says) = why(json!({"map": "yard"}));
    assert!(code == code::REFUSED && says.contains("made by map.new"), "{says}");
    // One New map made, and no whole disc to build it from.
    let dir = t.path("data").join("maps").join("yard");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer","template":"ground"}"#).unwrap();
    let (code, says) = why(json!({"map": "yard"}));
    assert!(code == code::REFUSED && says.starts_with("Open your Halo 2 disc first"), "{says}");
    assert!(app.sharing().is_none());
    assert_eq!(std::fs::read_dir(t.path("data").join("maps")).unwrap().count(), 1, "nothing written");
}

#[test]
fn maps_custom_lists_the_packages_studio_made() {
    let t = Temp::new("maps-custom");
    let mut app = app(&t);
    let mut api = Api::new();
    let maps = t.path("data").join("maps");
    let package = |dir: &str, extra: &str| {
        let d = maps.join(dir);
        std::fs::create_dir_all(&d).unwrap();
        let body = format!("the map file of {dir}").into_bytes();
        std::fs::write(d.join(format!("{dir}.map")), &body).unwrap();
        std::fs::write(
            d.join("manifest.toml"),
            format!(
                "[package]\nformat = 1\nname = \"{dir} title\"\n{extra}\n[base]\nmap = \"{dir}\"\nderived = true\n\n[[patch]]\nfile = \"{dir}.map\"\nsha256 = \"{}\"\n",
                content_hash::Sha256::of(&body)
            ),
        )
        .unwrap();
    };
    let empty = api.call(&mut app, m::MAPS_CUSTOM, json!({})).unwrap();
    assert_eq!(empty["maps"], json!([]), "no maps folder yet");
    package("yard", "tool = \"studio\"");
    package("snow", "");
    let v = api.call(&mut app, m::MAPS_CUSTOM, json!({})).unwrap();
    let listed = v["maps"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{v}");
    assert_eq!(listed[0]["dir"], "yard");
    assert_eq!(listed[0]["map"], "yard");
    assert_eq!(listed[0]["name"], "yard title");
    assert_eq!(listed[0]["derived"], true);
    assert_eq!(listed[0]["map_id"].as_str().unwrap().len(), 64);
}

/// `map.templates` lists every starter `map.new` takes, with the spawns
/// each holds, so a new map is known to be playable before it is built.
#[test]
fn map_templates_lists_each_starter_and_what_it_holds() {
    let t = Temp::new("map-templates");
    let mut app = app(&t);
    let mut api = Api::new();
    let got = call(&mut api, &mut app, m::MAP_TEMPLATES, json!({}));
    let names: Vec<&str> = got["templates"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["ground", "empty", "courtyard", "range", "incursion"]);
    for t in got["templates"].as_array().unwrap() {
        assert!(!t["title"].as_str().unwrap().is_empty() && !t["description"].as_str().unwrap().is_empty());
        assert!(t["multiplayer"]["spawns"].as_u64().unwrap() >= 1, "{t}");
        assert!(!t["multiplayer"]["modes"].as_array().unwrap().is_empty(), "{t}");
        assert_eq!(t["campaign"]["start"], 1);
    }
    // A starter whose ground is laid live says where it may be laid, what
    // it keeps of the base and what each ground role draws with.
    let all = got["templates"].as_array().unwrap();
    let incursion = all.iter().find(|t| t["name"] == "incursion").unwrap();
    assert_eq!(incursion["volume"]["min"].as_array().unwrap().len(), 3);
    assert_eq!(incursion["volume"]["max"].as_array().unwrap().len(), 3);
    assert_eq!(incursion["multiplayer"]["modes"], json!(["slayer"]));
    assert!(!incursion["multiplayer"]["keep"].as_array().unwrap().is_empty());
    assert!(incursion["multiplayer"]["roles"]["ground.grass"].is_string());
    for t in all.iter().filter(|t| t["name"] != "incursion") {
        assert!(t["volume"].is_null(), "{t}");
        assert!(t["multiplayer"]["keep"].as_array().unwrap().is_empty(), "{t}");
    }
}

#[test]
fn compose_accepts_a_disc_manifest_and_validates_its_scenario_edits() {
    let t = Temp::new("compose-disc");
    let mut app = app(&t);
    assets_tests::tree(&app.tags_root());
    let mut api = Api::new();
    // The invented disc tree has a scenario manifest but no decodable tag bytes.
    // Reject a caller-supplied root before resolving any of those bytes.
    let params = json!({
        "level": "alpha", "name": "Overlook", "check": true,
        "scenario": {"tag": "scnr:scenarios\\beta", "set": []},
    });
    assert_eq!(code_of(api.call(&mut app, m::MAP_COMPOSE, params)), code::INVALID_PARAMS);
    assert!(!t.path("data/maps/overlook").exists());
}

#[test]
fn compose_checks_the_destination_before_reading_the_store() {
    let t = Temp::new("compose-name");
    let mut app = app(&t);
    let mut api = Api::new();
    let dir = t.path("data/maps/valley");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("owner"), "untouched").unwrap();
    for (name, reason) in [
        ("../valley", code::INVALID_PARAMS),
        ("Valley", code::REFUSED),
        ("example", code::REFUSED),
        ("Missing", code::REFUSED),
    ] {
        let params = json!({"level":"missing", "name":name, "scenario":{"set":[]}});
        assert_eq!(code_of(api.call(&mut app, m::MAP_COMPOSE, params)), reason);
    }
    assert_eq!(std::fs::read_to_string(dir.join("owner")).unwrap(), "untouched");
    assert!(!t.path("data/maps/missing").exists());
}

#[test]
fn incursion_sources_reject_landmarks_and_wrong_roles() {
    use crate::api::new_map::check_incursion_sources as check;
    let recipe: Value = serde_json::from_str(include_str!(
        "../../../../../../content/incursion/maps/overlook.studio.json"
    )).unwrap();
    let uses = &recipe["incursion_sources"];
    let mut edits = recipe["scenario"]["set"].clone();
    check(uses, &edits).unwrap();
    assert!(check(&json!({}), &edits).is_err());
    let pipe = edits.as_array_mut().unwrap().iter_mut()
        .find(|e| e["path"] == "scenery_palette[54].object").unwrap();
    pipe["value"] = json!("scen:invented");
    assert!(check(uses, &edits).unwrap_err().contains("unclassified"));
    for (tag, reason) in [
        (r"mach:scenarios\objects\solo\sentinelhq\door_piston\door_piston", "door piston"),
        (r"mach:scenarios\objects\solo\deltacontrolroom\control_boss_platform\control_boss_platform", "original setting"),
    ] {
        let sources = json!({"machines_palette[0].object":{"role":"bridge", "map":"06a_sentinelwalls"}});
        let set = json!([{"path":"machines_palette[0].object", "value":tag}]);
        assert!(check(&sources, &set).unwrap_err().contains(reason));
    }
}
