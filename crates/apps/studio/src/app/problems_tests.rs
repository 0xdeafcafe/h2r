//! The Problems list over invented checks and invented packages (no game
//! data): findings from two sources list together, a row opens its
//! document and field, and packages report their own problems.

use std::path::Path;

use super::problems::{SOURCES, source_of};
use super::shell_tests::{Temp, app, kit_id};
use super::*;
use crate::api::checks::{ContentCheck, Finding, Severity};

const KIT: &str = "itmc:objects\\test\\kit";

fn finding(area: &'static str, severity: Severity, target: &str, message: &str) -> Finding {
    Finding {
        area,
        code: format!("{area}.invented"),
        severity,
        message: message.into(),
        target: target.into(),
        path: None,
    }
}

fn model_check(_: &mut App, _: Option<&str>) -> Result<Vec<Finding>, String> {
    Ok(vec![finding(
        "models",
        Severity::Warning,
        KIT,
        "count is nonsense (tag.set path count)",
    )])
}

fn ui_check(_: &mut App, _: Option<&str>) -> Result<Vec<Finding>, String> {
    Ok(vec![finding("ui", Severity::Error, "screen/one", "text overflows")])
}

fn hud_cannot(_: &mut App, _: Option<&str>) -> Result<Vec<Finding>, String> {
    Err("no level is open in the HUD tool".into())
}

const INVENTED: &[ContentCheck] = &[
    ContentCheck { area: "models", name: "model.check", run: model_check },
    ContentCheck { area: "ui", name: "ui.check", run: ui_check },
    ContentCheck { area: "hud", name: "hud.check", run: hud_cannot },
];

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Two packages: `bad` has a bitmap item whose file is not a picture, and
/// `broken` names a file it does not have.
fn packages(data: &Path) {
    let manifest = |id: &str, source: &str| {
        format!(
            "[package]\nformat = 1\nid = \"{id}\"\nname = \"{id}\"\n\n[[item]]\nkind = \"bitmap\"\nsource = \"{source}\"\ntag = \"ui\\\\{id}\"\n"
        )
    };
    let bad = data.join("packages/bad");
    write(&bad.join("package.toml"), &manifest("bad", "art/bad.png"));
    write(&bad.join("art/bad.png"), "not a picture");
    let broken = data.join("packages/broken");
    write(&broken.join("package.toml"), &manifest("broken", "art/gone.png"));
}

fn index_of(app: &App, source: &str) -> usize {
    app.problems.rows.iter().position(|p| p.source == source).unwrap()
}

#[test]
fn findings_from_two_sources_list_together_worst_first() {
    let t = Temp::new("problems-two");
    let mut app = app(&t.0);
    app.set_data_root(t.0.join("data"));
    for source in ["check", "ui", "hud"] {
        app.refresh_problems_over(Some(source), INVENTED);
    }
    let rows = &app.problems.rows;
    assert_eq!(rows.iter().map(|p| p.source).collect::<Vec<_>>(), ["ui", "check"]);
    assert_eq!(rows[0].severity, Severity::Error);
    assert_eq!(rows[1].asset.as_deref(), Some(&format!("tag:{KIT}")[..]));
    assert_eq!(rows[1].field.as_deref(), Some("count"));
    assert_eq!(rows[0].tool, Some(ToolKind::UiScreens));
    // A check that cannot run is said, not a row.
    assert_eq!(app.problems.skipped.len(), 1);
    assert_eq!(app.problems.skipped[0]["source"], "hud");
    assert_eq!(app.problems.counts(None)["total"], 2);
    assert_eq!(app.problems.counts(Some("ui"))["error"], 1);
    for s in SOURCES {
        assert_eq!(source_of(if s == "check" { "sounds" } else { s }), s);
    }
}

#[test]
fn hud_picture_warning_names_its_weapon_and_survives_refresh() {
    use ::workspace::sandbox_source::WeaponPictureGap;

    let t = Temp::new("problems-weapon-picture");
    let mut app = app(&t.0);
    app.set_data_root(t.0.join("data"));
    let weapon = tags::repo::TagKey::new(map::FourCC(*b"weap"), r"weapons\test gun");
    let panel = tags::repo::TagKey::new(map::FourCC(*b"nhdt"), r"ui\hud\test gun");
    app.problems.set_weapon_picture_gaps(&[WeaponPictureGap {
        weapon: weapon.clone(),
        panel: Some(panel),
        why: "The HUD has no picture slot".into(),
    }]);
    app.refresh_problems_over(Some("hud"), INVENTED);
    let rows = app.problems.of(Some("hud")).collect::<Vec<_>>();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].target, weapon.to_string());
    assert!(rows[0].message.starts_with("The test gun has no picture of its own on the HUD. "), "{}", rows[0].message);
    assert_eq!(rows[0].severity, Severity::Warning);
    app.problems.set_weapon_picture_gaps(&[]);
    assert_eq!(app.problems.of(Some("hud")).count(), 0);
}

#[test]
fn opening_a_row_focuses_the_document_and_the_field() {
    let t = Temp::new("problems-open");
    let mut app = app(&t.0);
    app.set_data_root(t.0.join("data"));
    for source in ["check", "ui"] {
        app.refresh_problems_over(Some(source), INVENTED);
    }
    app.dispatch(Action::OpenProblem(index_of(&app, "check")));
    assert_eq!(app.front_doc(), Some(Doc::Tag(kit_id())));
    assert_eq!(app.nav_location().path.as_deref(), Some("count"));
    assert_eq!(app.desk().location(), Some(&app.nav_location()), "the viewport reads the same place");
    // A screen's finding opens the UI tab, through the one resolver.
    app.dispatch(Action::OpenProblem(index_of(&app, "ui")));
    assert_eq!(app.tool, ToolKind::UiScreens);
    assert_eq!(app.front_doc(), Some(Doc::Ui));
    // A row that is not in the list is said in the log.
    let before = app.log().len();
    app.dispatch(Action::OpenProblem(99));
    assert!(app.log().len() > before);
}

#[test]
fn packages_report_item_findings_and_load_errors_and_open_in_the_browser() {
    let t = Temp::new("problems-packages");
    let mut app = app(&t.0);
    let data = t.0.join("data");
    app.set_data_root(data.clone());
    packages(&data);
    app.refresh_problems_over(Some("package"), &[]);
    let item = &app.problems.rows[index_of(&app, "package")];
    assert_eq!(item.asset.as_deref(), Some("item:bad:0"));
    assert_eq!(item.code, "package.item");
    assert_eq!(item.severity, Severity::Error);
    assert_eq!(item.path.as_deref(), Some("art/bad.png"));
    // The build source is what the set refuses to load; reading it keeps
    // the package rows.
    app.refresh_problems_over(Some("build"), &[]);
    let build: Vec<_> = app.problems.of(Some("build")).collect();
    assert_eq!(build.len(), 1);
    assert!(build[0].message.contains("broken"), "{}", build[0].message);
    assert_eq!(app.problems.of(Some("package")).count(), 1);
    // A package item's row opens the package's page.
    app.dispatch(Action::OpenProblem(index_of(&app, "package")));
    assert_eq!(app.package_document.id(), Some("bad"));
}

#[test]
fn the_open_script_lists_its_diagnostics_and_a_row_opens_its_line() {
    let t = Temp::new("problems-script");
    let mut app = app(&t.0);
    app.set_data_root(t.0.join("data"));
    // Nothing is listed while no script is open.
    app.refresh_problems_over(Some("check"), &[]);
    assert_eq!(app.problems.of(Some("check")).count(), 0);
    let package = app.data_root().join("packages/mode-test");
    write(
        &package.join("package.toml"),
        "[package]\nformat = 1\nid = \"mode-test\"\nname = \"Mode test\"\n\n[[item]]\nkind = \"rules\"\nsource = \"sample.rules\"\n",
    );
    let script = package.join("sample.rules");
    write(&script, "this is not a script {{{ ((");
    app.rules.path = Some(script);
    app.rules.set_text("this is not a script {{{ ((".into());
    app.rules.opened = true;
    let narrowed = app
        .refresh_asset_problems("item:mode-test:0", Some("check"), INVENTED)
        .unwrap();
    let expected = super::rules_edit::problems(&app.rules.text, &app.rules.analysis.diagnostics);
    assert!(!expected.is_empty());
    let rows: Vec<_> = app.problems.of(Some("check")).filter(|p| p.area == "scripts").collect();
    assert_eq!(rows.len(), expected.len());
    assert_eq!(narrowed.rows.iter().collect::<Vec<_>>(), rows);
    assert!(rows.iter().all(|p| p.at.is_some() && p.tool == Some(ToolKind::Playlists)));
    // The header of the script reads the same rows.
    assert_eq!(app.doc_problem_count(Doc::Rules), expected.len());
    // Opening one shows the script editor with the cursor on the finding.
    let index = app.problems.rows.iter().position(|p| p.area == "scripts").unwrap();
    let (line, col) = app.problems.rows[index].at.unwrap();
    app.dispatch(Action::OpenProblem(index));
    assert_eq!(app.front_doc(), Some(Doc::Rules));
    let row = expected.iter().find(|r| r.line == line && r.col == col).unwrap();
    assert_eq!(app.rules.want_cursor, Some(row.at));
}

#[test]
fn a_documents_count_is_the_list_narrowed_to_its_asset() {
    let t = Temp::new("problems-count");
    let mut app = app(&t.0);
    app.set_data_root(t.0.join("data"));
    for source in ["check", "ui", "hud"] {
        app.refresh_problems_over(Some(source), INVENTED);
    }
    let asset = format!("tag:{KIT}");
    let rows = app.asset_problems(&asset);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].message, "count is nonsense (tag.set path count)");
    assert_eq!(app.doc_problem_count(Doc::Tag(kit_id())), rows.len());
    // The slash form names the same asset.
    assert_eq!(app.asset_problems(&asset.replace('\\', "/")).len(), 1);
}

/// What the running game says has a count, a time and a place in
/// `problems.list`, and a note of the program's does not raise the badge.
#[test]
fn a_row_of_the_running_game_says_how_often_and_where() {
    use super::problems::{Problem, Problems, Seen};
    let row = |code: &str, severity| Problem {
        source: super::game_says::AREA, area: super::game_says::AREA.into(), code: code.into(), severity,
        message: "It has no material".into(), target: "warthog".into(), path: None,
        asset: Some("tag:vehi:x\\warthog".into()), tool: None, field: None, at: None,
    };
    let mut problems = Problems::default();
    problems.replace_rows(super::game_says::AREA, vec![row("game.1", Severity::Warning), row("game.2", Severity::Note)]);
    problems.seen.insert("game.1".into(), Seen {
        times: 24, first: Some(3.5), kind: "model", position: Some([1.0, 2.0, 3.0]), said: "raw".into(), line: None,
    });
    let json = problems.json(Some("game"));
    let first = &json["problems"][0];
    assert_eq!((&first["times"], &first["first_seen"], &first["position"][2]), (&24.into(), &3.5.into(), &3.0.into()));
    assert!(first.get("script").is_none(), "an unknown is left out, not made up");
    assert!(json["problems"][1].get("times").is_none());
    assert_eq!((problems.badge(super::problems::Here { ui: false, hud: false }), json["counts"]["by_source"]["game"].clone()), ((1, Severity::Warning), 2.into()));
}

/// A weapon the disc ships with no first-person model is not a problem to
/// put right, and one that was edited to have none is.
#[test]
fn a_tag_as_the_disc_has_it_is_no_problem() {
    fn weapon(_: &mut App, _: Option<&str>) -> Result<Vec<Finding>, String> {
        let of = |target| Finding {
            code: "model.first_person_no_model".into(),
            ..finding("models", Severity::Error, target, "first_person[1].model is null (tag.set path first_person[1].model)")
        };
        Ok(vec![of(KIT), of("weap:objects\\test\\not_in_the_map")])
    }
    let t = Temp::new("problems-shipped");
    let mut app = app(&t.0);
    app.refresh_problems_over(Some("check"), &[ContentCheck { area: "models", name: "model.check", run: weapon }]);
    let rows: Vec<_> = app.problems.rows.iter().filter(|p| p.area == "models").collect();
    assert_eq!(rows.len(), 1, "only the one that is not the disc's");
    assert_eq!(rows[0].target, "weap:objects\\test\\not_in_the_map");
    assert_eq!(rows[0].words(), "first_person[1].model is null");
}

/// What asks nothing of anyone is no row, and with a level in front the
/// menus' and the HUDs' findings are left to their own pages.
#[test]
fn the_list_holds_what_can_be_put_right_of_what_is_open() {
    fn notes(_: &mut App, _: Option<&str>) -> Result<Vec<Finding>, String> {
        let note = |area, code: &str| Finding { code: code.into(), ..finding(area, Severity::Note, "fixture", "as it is") };
        Ok(vec![note("ui", "ui.layout.note"), note("models", "model.tag_memory"), note("hud", "hud.kit.glyphs.skipped"), note("models", "model.other")])
    }
    let t = Temp::new("problems-here");
    let mut app = app(&t.0);
    app.set_data_root(t.0.join("data"));
    app.refresh_problems_over(None, &[ContentCheck { area: "models", name: "model.check", run: notes }]);
    let of = |p: &&super::problems::Problem| ["models", "ui", "hud"].contains(&p.area.as_str());
    let codes: Vec<&str> = app.problems.rows.iter().filter(of).map(|p| p.code.as_str()).collect();
    assert_eq!(codes, ["model.other"], "a note that can be acted on stays");
    assert_eq!(app.problems.badge(app.problems_here()).0, 0, "and is not counted");

    for source in ["check", "ui"] {
        app.refresh_problems_over(Some(source), INVENTED);
    }
    let level = super::problems::Here { ui: false, hud: false };
    let sources = |app: &App, here| app.problems.listed(None, here).map(|p| p.source).collect::<Vec<_>>();
    assert_eq!(sources(&app, level), ["check"]);
    assert_eq!(sources(&app, super::problems::Here { ui: true, hud: false }), ["ui", "check"]);
    assert_eq!(app.problems.listed(Some("ui"), level).count(), 1, "the source picked is listed anywhere");
    assert_eq!(app.problems.badge(level), (1, Severity::Warning));
}

/// Its own name for the screens' check, so the round runs it whole.
const ROUND: &[ContentCheck] = &[
    ContentCheck { area: "models", name: "model.invented", run: model_check },
    ContentCheck { area: "ui", name: "ui.invented", run: ui_check },
    ContentCheck { area: "hud", name: "hud.invented", run: hud_cannot },
];

/// Pressing Check keeps the window going: the rows stand while a round is
/// under way, and at its end they are those a whole check finds.
#[test]
fn a_check_between_frames_finds_what_a_whole_one_does() {
    use std::time::{Duration, Instant};

    let t = Temp::new("problems-round");
    let mut app = app(&t.0);
    app.set_data_root(t.0.join("data"));
    packages(&t.0.join("data"));
    app.refresh_problems_over(Some("ui"), ROUND);
    assert_eq!(app.problems.counts(None)["total"], 1);
    app.start_check(None, ROUND);
    assert_eq!(app.checking().as_deref(), Some("Checking the models"));
    app.go_on_checking(ROUND, Duration::ZERO);
    assert_eq!(app.problems.counts(None)["total"], 1, "the list waits for the round's end");
    assert_eq!(app.checking().as_deref(), Some("Checking the menus' screens"));
    let began = Instant::now();
    while app.checking().is_some() {
        assert!(began.elapsed() < Duration::from_secs(60), "{:?}", app.checking());
        app.go_on_checking(ROUND, Duration::ZERO);
        std::thread::yield_now();
    }
    let rows = |app: &App| app.problems.rows.iter().map(|p| (p.source, p.target.clone(), p.message.clone())).collect::<Vec<_>>();
    let (found, skipped) = (rows(&app), app.problems.skipped.clone());
    assert!(found.iter().any(|r| r.0 == "package"), "{found:?}");
    app.refresh_problems_over(None, ROUND);
    assert_eq!(found, rows(&app));
    assert_eq!(skipped.len(), app.problems.skipped.len());
}
