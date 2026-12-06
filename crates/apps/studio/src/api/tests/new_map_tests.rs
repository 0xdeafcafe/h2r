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
        content::package::Maps::Names(vec!["orphaned".into()])
    );
    assert_eq!(
        items[1].maps,
        content::package::Maps::Names(vec!["example".into()])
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
    assert!(!t.path("data").join("maps").join("yard").exists(), "nothing written");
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
                content::Sha256::of(&body)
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
