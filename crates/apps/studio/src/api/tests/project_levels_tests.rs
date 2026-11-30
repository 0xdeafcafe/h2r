//! A project is a package and each `map` item a level
//! (docs/tools/workspace/tag-workspace.md, "Projects"): `project.list` names the
//! levels, `project.build` of a package builds each and answers per level,
//! and `doc.open {project, level}` opens one.

use super::*;

/// A local package `levels` of two onto levels, `east` and `west`, with a
/// `project.toml` (the shared assets: here, only the package's own edit
/// file).
fn two_levels(t: &Temp) {
    let package = t.path("data/packages/levels");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("package.toml"),
        "[package]\nformat = 1\nid = \"levels\"\nname = \"Levels\"\n\
         [[item]]\nkind = \"map\"\nsource = \"east.toml\"\nmaps = \"all\"\n\
         [[item]]\nkind = \"map\"\nsource = \"west.toml\"\nmaps = \"all\"\n",
    )
    .unwrap();
    for name in ["east", "west"] {
        std::fs::write(
            package.join(format!("{name}.toml")),
            format!("name = \"{name}\"\nmode = \"onto\"\nbase = \"example\"\n"),
        )
        .unwrap();
    }
    std::fs::write(package.join("project.toml"), "").unwrap();
}

#[test]
fn project_list_names_the_levels_and_build_reports_each_one() {
    let t = Temp::new("project-levels");
    let (mut app, mut api) = project_tree(&t);
    two_levels(&t);

    let listed = call(&mut api, &mut app, m::PROJECT_LIST, json!({}));
    let package = listed["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["package"] == "levels")
        .unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(package["levels"], json!(["east", "west"]), "{listed}");
    let rows: Vec<&Value> = listed["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["package"] == "levels")
        .collect();
    assert_eq!(rows[1]["level"], "levels/west", "{listed}");

    // One edit in the package's own edit file: the shared assets.
    call(
        &mut api,
        &mut app,
        m::EDITS_SET,
        json!({"file": "levels", "tag": KIT_TAG, "path": "respawn_time", "value": 12}),
    );
    let read = call(&mut api, &mut app, m::PROJECT_READ, json!({"project": "levels", "level": "west"}));
    assert_eq!(read["edit_files"], json!(["levels"]), "{read}");
    assert_eq!(read["problems"], json!([]), "{read}");

    // A package of several levels builds each and answers per level.
    let built = call(&mut api, &mut app, m::PROJECT_BUILD, json!({"project": "levels"}));
    assert_eq!(built["ok"], true, "{built}");
    let rows = built["levels"].as_array().unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r["level"].as_str().unwrap()).collect();
    assert_eq!(names, ["east", "west"], "{built}");
    for row in rows {
        assert_eq!(row["ok"], true, "{row}");
        assert_eq!(row["receipt"]["shared_edit_files"], json!(["levels"]), "{row}");
        let dir = Path::new(row["dir"].as_str().unwrap());
        assert!(dir.ends_with(row["level"].as_str().unwrap()), "{row}");
        assert!(dir.join(row["file"].as_str().unwrap()).is_file(), "{row}");
    }
    // `level` builds one, as a one-level project answers.
    let one = call(
        &mut api,
        &mut app,
        m::PROJECT_BUILD,
        json!({"project": "levels", "level": "east"}),
    );
    assert!(one["dir"].as_str().unwrap().ends_with("east"), "{one}");
    assert_eq!(one["unchanged"], true, "{one}");
    let by_path = call(&mut api, &mut app, m::PROJECT_BUILD, json!({"project": "levels/west"}));
    assert!(by_path["dir"].as_str().unwrap().ends_with("west"), "{by_path}");
    // One-level packages are as they were.
    let mine = call(&mut api, &mut app, m::PROJECT_BUILD, json!({"project": "mine"}));
    assert!(mine["dir"].as_str().unwrap().ends_with("mine"), "{mine}");
    // A level a package does not have is the caller's mistake.
    let e = api
        .call(&mut app, m::PROJECT_BUILD, json!({"project": "levels", "level": "north"}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("levels/east, levels/west"), "{}", e.message);
}

#[test]
fn doc_open_takes_a_level_and_a_package_of_several_asks_for_one() {
    let t = Temp::new("project-levels-open");
    let (mut app, mut api) = project_tree(&t);
    two_levels(&t);
    let e = api
        .call(&mut app, m::DOC_OPEN, json!({"project": "levels"}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("name the level"), "{}", e.message);

    let opened = call(
        &mut api,
        &mut app,
        m::DOC_OPEN,
        json!({"project": "levels", "level": "west"}),
    );
    assert_eq!(opened["doc"], "map", "{opened}");
    assert_eq!(opened["project"]["name"], "west", "{opened}");
    assert!(
        opened["project"]["edit_file"].as_str().unwrap().ends_with("workspace/edits/west.yaml"),
        "{opened}"
    );
    assert_eq!(app.edit_project().map(|(n, _)| n), Some("west"));
}
