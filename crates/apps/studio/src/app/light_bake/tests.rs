//! The bake job over a fake `h2` (a shell script that prints what
//! `h2 lighting lightmaps` prints), the log's parse, cancel, and the
//! recipe read and written through the store.
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::app::light_recipe::{PackageStore, RecipeValues, set_line};

/// What `h2 lighting lightmaps ascension --bsp 0 --tier standard` prints
/// for one BSP baked after a trace change (`gi::lightmaps`).
const BAKED: &str = "\
lightmaps: ascension BSP 0: baking at standard
ascension BSP 0: transport 20.1 s, fit 2.0 s, cached in /d/lightmaps/ascension-bsp0
ascension BSP 0: transport phases: setup 0.1 s, surfels 0.2, shoot 0.3; 1.0 M rays, 0.10 M sent on, 0.00 M on the CPU
ascension BSP 0: standard 5.9 s (6.3 s with the read), 12 pages, 100 texels, 4 samples, 52428800 bytes, paths gpu (12 of 12 pages on the GPU), sky fitted, state abc
  /d/lightmaps/ascension-bsp0/abc.h2lm
  phases, memory balanced: setup 0.12 s, raster 0.30 s, sun 1.50 s, paths 3.00 s; 3 groups
lightmaps: ascension BSP 0 standard: baked in 6.3 s, 52428800 bytes";

#[test]
fn the_log_reads_as_each_bsps_phases_and_outcome() {
    let mut text = BAKED.to_owned();
    text.push_str(
        "\nlightmaps: ascension BSP 1: no lightmap\
         \nlightmaps: ascension BSP 2: baking at the recipe's tier\
         \nlightmaps: ascension BSP 2: failed in 1.5 s: no GPU device for the bake",
    );
    let bsps = parse_log(text.lines());
    assert_eq!(bsps.len(), 3);
    let b = &bsps[0];
    assert_eq!((b.bsp, b.state.as_str(), b.tier.as_deref()), (0, "baked", Some("standard")));
    assert_eq!((b.seconds, b.bytes), (Some(6.3), Some(52_428_800)));
    assert_eq!(b.memory.as_deref(), Some("balanced"));
    assert_eq!(b.bundle.as_deref(), Some(Path::new("/d/lightmaps/ascension-bsp0/abc.h2lm")));
    assert!(b.transport_phases.as_deref().unwrap().starts_with("setup 0.1 s, surfels 0.2"));
    let steps = phase_list(b.phases.as_deref().unwrap());
    assert_eq!(steps[0], json!({"name": "setup", "seconds": 0.12}));
    assert_eq!(steps[3], json!({"name": "paths", "seconds": 3.0}));
    assert_eq!(steps.as_array().unwrap().len(), 4, "the groups count is not a step");
    assert_eq!(bsps[1].state, "none");
    assert_eq!((bsps[2].state.as_str(), bsps[2].tier.as_deref()), ("failed", None));
    assert_eq!(bsps[2].error.as_deref(), Some("no GPU device for the bake"));
    assert_eq!(bsps[0].line(), "BSP 0 standard: baked in 6.3 s, 52.4 MB");
}

#[test]
fn a_first_bake_says_the_game_is_being_got_ready() {
    let building = ["analyze: 0.0s, 18790 functions", "lift: 1.0s, 7148 lifted, 0 not lifted"];
    assert!(getting_game_ready(building));
    assert!(getting_game_ready(["tier: clang's background build is running (log /d/x.log); waiting for it"]));
    assert!(!getting_game_ready(["analyze: 0.0s, 18790 functions"]));
    assert!(!getting_game_ready(building.into_iter().chain(BAKED.lines())), "a BSP has begun");
}

/// A fake `h2` that writes its arguments to `args` and runs `body`.
#[cfg(unix)]
fn fake_h2(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("h2");
    let args = dir.join("args");
    std::fs::write(&script, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n{body}\n", args.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
fn app_with(dir: &Path, body: &str) -> App {
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.jobs.set_program(fake_h2(dir, body));
    // The test map is a custom one, as File > New scenario writes it (`gate`).
    gate::studio_map(&dir.join("data"), "ascension");
    app
}

/// Polls the jobs until bake `id` ends.
#[cfg(unix)]
fn wait(app: &mut App, id: u64) -> BakeStatus {
    for _ in 0..400 {
        app.poll_jobs();
        let s = app.light_bake_status(id).unwrap();
        if s.done {
            return s;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("bake {id} did not end");
}

fn ask(bsps: Bsps) -> BakeAsk {
    BakeAsk { map: "ascension".into(), bsps, tier: "standard".into(), pages: Vec::new(), background: false, memory: None, resume: false }
}

#[cfg(unix)]
#[test]
fn a_bake_job_runs_the_command_parses_its_phases_and_asks_the_reload() {
    let t = tempfile::tempdir().unwrap();
    let body = format!("cat <<'EOF'\n{BAKED}\nEOF");
    let mut app = app_with(t.path(), &body);
    let id = app.light_bake_start(ask(Bsps::One(0))).unwrap();
    let s = wait(&mut app, id);
    assert_eq!((s.state.as_str(), s.done, s.failed), ("success", true, false));
    let args = std::fs::read_to_string(t.path().join("args")).unwrap();
    let data = t.path().join("data");
    assert_eq!(
        args.lines().collect::<Vec<_>>(),
        ["lighting", "lightmaps", "ascension", "--bsp", "0", "--tier", "standard", "--page-progress", "--data", data.to_str().unwrap()]
    );
    let v = s.json(app.light_bake.run(id).unwrap(), &app.light_bake.reload);
    assert_eq!(v["bsps"][0]["state"], "baked");
    assert_eq!(v["bsps"][0]["phases"][1]["name"], "raster");
    assert_eq!(v["outputs"], json!(["/d/lightmaps/ascension-bsp0/abc.h2lm"]));
    assert_eq!((v["bsp"].clone(), v["all"].clone()), (json!(0), json!(false)));
    assert!(v["seconds"].as_f64().unwrap() >= 0.0);
    assert!(!app.light_bake.reload_outbox);
    app.light_bake_settle();
    assert!(app.light_bake.reload_outbox, "a finished bake asks the paired game to swap");
    assert_eq!(app.light_bake.reload_for, Some(id), "the swap is of this bake");
    let applied = |app: &App| s.json(app.light_bake.run(id).unwrap(), &app.light_bake.reload);
    assert_eq!(applied(&app)["applied"], false, "not applied until the game answers");
    assert!(applied(&app)["applied_at_ms"].is_null());
    app.light_bake_applied(id);
    assert_eq!(applied(&app)["applied"], true);
    assert!(applied(&app)["applied_at_ms"].as_u64().unwrap() > 0);
    app.light_bake.reload_outbox = false;
    app.light_bake_settle();
    assert!(!app.light_bake.reload_outbox, "once per bake");
}

#[cfg(unix)]
#[test]
fn a_failed_bake_says_why_and_asks_no_reload() {
    let t = tempfile::tempdir().unwrap();
    let body = "echo 'lightmaps: ascension BSP 0: baking at standard'\n\
                echo 'lightmaps: ascension: no GPU device for the bake' >&2\nexit 1";
    let mut app = app_with(t.path(), body);
    let id = app.light_bake_start(ask(Bsps::All)).unwrap();
    let args = || std::fs::read_to_string(t.path().join("args")).unwrap_or_default();
    let s = wait(&mut app, id);
    assert!(args().lines().any(|a| a == "--all"));
    assert_eq!((s.state.as_str(), s.failed), ("failed", true));
    assert_eq!(s.bsps[0].state, "failed", "a BSP cut short by the failure");
    assert_eq!(s.error.as_deref(), Some("lightmaps: ascension: no GPU device for the bake"));
    app.light_bake_settle();
    assert!(!app.light_bake.reload_outbox);
}

#[cfg(unix)]
#[test]
fn a_running_bake_refuses_a_second_and_cancels() {
    let t = tempfile::tempdir().unwrap();
    let body = "echo 'plan: 3.2s' >&2\necho 'lightmaps: ascension BSP 0: baking at standard'\nsleep 30";
    let mut app = app_with(t.path(), body);
    let id = app.light_bake_start(ask(Bsps::One(0))).unwrap();
    let again = app.light_bake_start(ask(Bsps::One(1))).unwrap_err();
    assert!(again.contains("is running"), "{again}");
    assert!(app.light_bake_cancel(id + 100).is_err(), "not a bake of this session");
    for _ in 0..400 {
        app.poll_jobs();
        if !app.light_bake_status(id).unwrap().bsps.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    app.light_bake_cancel(id).unwrap();
    let s = wait(&mut app, id);
    assert_eq!((s.state.as_str(), s.failed), ("stopped", true));
    assert_eq!(s.error.as_deref(), Some("cancelled"), "not the last it said of how far it was");
    assert!(s.seconds < 30.0);
    assert!(app.light_bake_start(ask(Bsps::One(1))).is_ok(), "a new bake once it stopped");
}

#[test]
fn a_bake_refuses_an_unknown_tier_or_no_map() {
    let mut app = App::new();
    let mut a = ask(Bsps::All);
    a.tier = "ultra".into();
    assert!(app.light_bake_start(a).unwrap_err().contains("tier"));
    let mut a = ask(Bsps::All);
    a.map = " ".into();
    assert!(app.light_bake_start(a).unwrap_err().contains("no level to bake"));
}

#[test]
fn a_map_that_is_not_custom_never_bakes_and_keeps_its_recipe() {
    let t = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(t.path().join("data"));
    let why = app.light_bake_start(ask(Bsps::All)).unwrap_err();
    assert!(why.contains("ascension is not a level made in ick") && why.contains(gate::KEPT_WORDS), "{why}");
    assert!(app.light_bake.last().is_none(), "no run is kept");
    // A package that patches the disc's map is the disc's lighting too.
    let sha = content_hash::Sha256::of(b"disc");
    gate::write_package(&t.path().join("data"), "ascension-edit", "ascension", "tool = \"studio\"\n", &format!("sha256 = \"{sha}\"\n"));
    app.package_sets.changed();
    let why = app.light_bake_start(ask(Bsps::All)).unwrap_err();
    assert!(why.contains("patches a level on the disc"), "{why}");
    // Its recipe is not written either: it would feed no bake.
    app.light_bake.store = Box::new(PackageStore { checkout: Some(checkout(t.path(), false)) });
    let mut edit = app.light_recipe_read("ascension").unwrap();
    edit.values.sun_radius_deg = 0.25;
    assert!(app.light_recipe_write(&edit).is_err());
    assert!(!app.light_bake.rebake_needed);
}

const DEFAULT_RECIPE: &str = "\
# The default recipe.
format: 1
density: 2
# The sun disc's angular radius in degrees.
sun_radius_deg: 2.0
sky_gain: 1.0 # the sky
tier: final
";

/// A checkout's `content/lighting` with the default item for every map
/// and, with `own`, an item for `ascension` alone after it.
fn checkout(dir: &Path, own: bool) -> PathBuf {
    let pkg = dir.join("checkout/content/lighting");
    std::fs::create_dir_all(pkg.join("lightmaps")).unwrap();
    let mut manifest = String::from(
        "[package]\nformat = 1\nid = \"lighting\"\nname = \"Lighting\"\n\n\
         [[item]]\nkind = \"lightmap\"\nsource = \"lightmaps/default.lightmap.yaml\"\nmaps = \"all\"\n",
    );
    std::fs::write(pkg.join("lightmaps/default.lightmap.yaml"), DEFAULT_RECIPE).unwrap();
    if own {
        manifest.push_str("\n[[item]]\nkind = \"lightmap\"\nsource = \"lightmaps/ascension.lightmap.yaml\"\nmaps = [\"ascension\"]\n");
        std::fs::write(pkg.join("lightmaps/ascension.lightmap.yaml"), "sun_radius_deg: 0.5\n").unwrap();
    }
    std::fs::write(pkg.join("package.toml"), manifest).unwrap();
    dir.join("checkout")
}

fn recipe_app(dir: &Path, own: bool) -> App {
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    gate::studio_map(&dir.join("data"), "ascension");
    app.light_bake.store = Box::new(PackageStore { checkout: Some(checkout(dir, own)) });
    app
}

#[test]
fn the_recipe_reads_the_maps_file_and_writes_only_the_changed_lines() {
    let t = tempfile::tempdir().unwrap();
    let mut app = recipe_app(t.path(), false);
    let edit = app.light_recipe_read("maps/Ascension.map").unwrap();
    assert_eq!(edit.file.map, "ascension");
    assert!(edit.file.shared, "the default item takes every map");
    assert!(edit.file.path.ends_with("lightmaps/default.lightmap.yaml"));
    assert_eq!(edit.values, RecipeValues { sun_radius_deg: 2.0, shade_density: 1, sky_gain: 1.0 });
    assert!(!edit.dirty());
    assert!(!app.light_recipe_write(&edit).unwrap().dirty());
    assert!(!app.light_bake.rebake_needed, "nothing changed, nothing written");

    let mut edited = edit.clone();
    edited.values.sky_gain = 1.5;
    edited.values.shade_density = 4;
    assert!(edited.dirty());
    let back = app.light_recipe_write(&edited).unwrap();
    assert_eq!((back.values.sky_gain, back.values.shade_density), (1.5, 4));
    assert!(app.light_bake.rebake_needed, "a written recipe needs a rebake");
    let text = std::fs::read_to_string(&edit.file.path).unwrap();
    assert!(text.contains("sky_gain: 1.5 # the sky"), "{text}");
    assert!(text.contains("# The sun disc's angular radius in degrees.\nsun_radius_deg: 2.0\n"), "{text}");
    assert!(text.ends_with("shade_density: 4\n"), "a field the file lacks is added: {text}");

    // The file read before the write is stale now.
    let mut stale = edit.clone();
    stale.values.sun_radius_deg = 0.75;
    assert!(app.light_recipe_write(&stale).unwrap_err().contains("changed since"));
    // Out of the recipe's range: nothing written.
    let mut bad = back.clone();
    bad.values.shade_density = 3;
    assert!(app.light_recipe_write(&bad).unwrap_err().contains("shade_density"));
    assert_eq!(std::fs::read_to_string(&edit.file.path).unwrap(), text);
}

#[test]
fn a_maps_own_item_is_the_one_written() {
    let t = tempfile::tempdir().unwrap();
    let app = recipe_app(t.path(), true);
    let edit = app.light_recipe_read("ascension").unwrap();
    assert!(!edit.file.shared);
    assert!(edit.file.path.ends_with("lightmaps/ascension.lightmap.yaml"));
    assert_eq!((edit.values.sun_radius_deg, edit.values.sky_gain), (0.5, 1.0), "laid over the default");
    let other = app.light_recipe_read("lockout").unwrap();
    assert!(other.file.path.ends_with("lightmaps/default.lightmap.yaml"));
    assert_eq!(
        edit.values.with_json(&json!({"sun_radius_deg": 0.27, "shade_density": 2})).unwrap().shade_density,
        2
    );
    assert!(edit.values.with_json(&json!({"density": 4})).unwrap_err().contains("unknown field"));
}

#[test]
fn a_line_is_set_in_place_or_added() {
    assert_eq!(set_line("a: 1\nsky_gain: 1.0\n", "sky_gain", "0.5"), "a: 1\nsky_gain: 0.5\n");
    assert_eq!(set_line("# sky_gain: 2\nsky_gain_x: 1", "sky_gain", "0.5"), "# sky_gain: 2\nsky_gain_x: 1\nsky_gain: 0.5\n");
}

#[cfg(unix)]
#[test]
fn a_bake_after_a_recipe_save_clears_rebake_needed() {
    let t = tempfile::tempdir().unwrap();
    let mut app = recipe_app(t.path(), true);
    app.jobs.set_program(fake_h2(t.path(), &format!("cat <<'EOF'\n{BAKED}\nEOF")));
    let mut edit = app.light_recipe_read("ascension").unwrap();
    edit.values.sun_radius_deg = 0.25;
    app.light_recipe_write(&edit).unwrap();
    assert!(app.light_bake.rebake_needed);
    let id = app.light_bake_start(ask(Bsps::One(0))).unwrap();
    wait(&mut app, id);
    app.light_bake_settle();
    assert!(!app.light_bake.rebake_needed);
}

#[test]
fn the_api_lists_the_bake_and_reads_and_writes_the_recipe() {
    use studio_proto::method as m;
    let t = tempfile::tempdir().unwrap();
    let mut app = recipe_app(t.path(), true);
    let mut api = crate::api::Api::new();
    let names: Vec<&str> = api.methods().iter().map(|d| d.name).collect();
    for name in [
        m::LIGHTING_BAKE,
        m::LIGHTING_BAKE_RESULT,
        m::LIGHTING_BAKE_CANCEL,
        m::LIGHTING_BAKE_RELOAD,
        m::LIGHTING_RECIPE,
        m::LIGHTING_RECIPE_SET,
    ] {
        assert!(names.contains(&name), "{name} is listed");
    }
    let v = api.call(&mut app, m::LIGHTING_RECIPE, json!({"map": "ascension"})).unwrap();
    assert_eq!(v["shared"], false);
    assert_eq!(v["values"], json!({"sun_radius_deg": 0.5, "shade_density": 1, "sky_gain": 1.0}));
    for key in ["fill", "calibrate"] {
        assert!(v["recipe"].get(key).is_none());
    }
    let v = api
        .call(&mut app, m::LIGHTING_RECIPE_SET, json!({"map": "ascension", "values": {"sky_gain": 1.25}}))
        .unwrap();
    assert_eq!((v["written"].clone(), v["values"]["sky_gain"].clone(), v["rebake_needed"].clone()), (json!(true), json!(1.25), json!(true)));
    for key in ["tier", "fill", "calibrate"] {
        let e = api.call(&mut app, m::LIGHTING_RECIPE_SET, json!({"map": "ascension", "values": {(key): 1}})).unwrap_err();
        assert_eq!(e.code, studio_proto::code::INVALID_PARAMS);
    }
    let e = api.call(&mut app, m::LIGHTING_BAKE_RELOAD, json!({})).unwrap_err();
    assert!(e.message.contains("no game paired"), "{}", e.message);
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"map": "ascension", "bsp": 1, "all": true})).unwrap_err();
    assert_eq!(e.code, studio_proto::code::INVALID_PARAMS);
    assert!(api.call(&mut app, m::LIGHTING_BAKE_RESULT, json!({})).is_err(), "no bake yet");
}

/// The Light tool draws no Reload control: a finished bake swaps by itself.
#[test]
fn the_light_tool_draws_no_reload_control() {
    let ui = include_str!("../../ui/screens/world/light/baked.rs");
    let label = ["Reload", " game"].concat();
    assert!(!ui.contains(&format!("\"{label}\"")), "no {label} button");
    assert!(!ui.contains("light-bake-reload"));
}

#[cfg(unix)]
#[test]
fn a_panicked_bake_keeps_start_first_panic_and_cleanup_apart() {
    let t = tempfile::tempdir().unwrap();
    let body = "echo 'lightmaps: ascension BSP 0: baking at standard'\n\
                echo \"thread 'main' panicked at src/bsp.rs:10:5:\" >&2\n\
                echo 'index out of bounds' >&2\n\
                echo 'note: run with `RUST_BACKTRACE=1` to display a backtrace' >&2\nexit 101";
    let mut app = app_with(t.path(), body);
    let id = app.light_bake_start(ask(Bsps::One(0))).unwrap();
    let s = wait(&mut app, id);
    let p = &s.phases;
    let started = p.started_ms.expect("the worker's start is logged");
    let (panic_at, panic) = p.panic.clone().expect("the panic is its own phase");
    assert_eq!(panic, "thread 'main' panicked at src/bsp.rs:10:5: index out of bounds");
    let (cleanup_at, how) = p.cleanup.clone().expect("the cleanup is its own phase");
    assert_eq!(how, "failed");
    assert!(started <= panic_at && panic_at <= cleanup_at);
    assert!(p.output.is_empty());
    assert_eq!(s.error.as_deref(), Some(panic.as_str()), "the first panic, not the backtrace note");
    let v = s.json(app.light_bake.run(id).unwrap(), &app.light_bake.reload);
    assert_eq!(v["lifecycle"]["panic"]["text"], panic);
    assert_eq!(v["lifecycle"]["cleanup"]["how"], "failed");
    assert_eq!(v["lifecycle"]["reload"]["state"], "waiting");
    app.light_bake_settle();
    assert!(!app.light_bake.reload_outbox);
    assert_eq!(app.light_bake.run(id).unwrap().reload_json()["state"], "not_applied");
}

#[cfg(unix)]
#[test]
fn a_bakes_reload_only_applies_to_its_own_map() {
    let t = tempfile::tempdir().unwrap();
    let body = format!("cat <<'EOF'\n{BAKED}\nEOF");
    let mut app = app_with(t.path(), &body);
    let id = app.light_bake_start(ask(Bsps::One(0))).unwrap();
    let s = wait(&mut app, id);
    assert_eq!(s.phases.output, [PathBuf::from("/d/lightmaps/ascension-bsp0/abc.h2lm")]);
    assert!(s.phases.started_ms.is_some() && s.phases.panic.is_none());
    app.light_bake_settle();
    let bake = &app.light_bake;
    assert_eq!(bake.reload_refusal(Some(id), Some("ascension")), None);
    assert_eq!(bake.reload_refusal(Some(id), Some("maps/Ascension.map")), None);
    let other = bake.reload_refusal(Some(id), Some("zanzibar")).unwrap();
    assert!(other.contains("zanzibar"), "{other}");
    assert!(bake.reload_refusal(Some(id), None).is_some(), "a game whose map is not known");
    assert_eq!(bake.reload_refusal(None, Some("zanzibar")), None, "lighting.reload with no bake");
    app.light_bake.skip_reload(id, other.clone());
    let reload = app.light_bake.run(id).unwrap().reload_json();
    assert_eq!((reload["state"].clone(), reload["why"].clone()), (json!("skipped"), json!(other)));
}

#[test]
fn the_pane_names_the_map_a_bake_is_of() {
    // Own map baking: the bare progress, a plain Cancel.
    assert_eq!(progress_line("ascension", "ascension", "Baking BSP 0 (0 done) \u{b7} 3 s"), "Baking BSP 0 (0 done) \u{b7} 3 s");
    assert_eq!(progress_line("Ascension", "maps/ascension.map", "x"), "x", "the same map under another spelling");
    assert_eq!(cancel_label("ascension", "ascension", false), "Cancel");
    assert_eq!(cancel_label("ascension", "ascension", true), "Cancel queue");
    assert_eq!(bake_off_reason("ascension", true, None, false).as_deref(), Some("ascension is baking"));
    // Another map baking: both maps are named, and Cancel is of the other.
    let line = progress_line("yard", "ascension", "Baking BSP 0 (0 done) \u{b7} 3 s");
    assert!(line.starts_with("yard is not baking"), "{line}");
    assert!(line.contains("ascension is baking") && line.contains("Baking BSP 0"), "{line}");
    assert_eq!(cancel_label("yard", "ascension", false), "Cancel ascension's bake");
    assert!(cancel_label("yard", "ascension", true).contains("ascension"));
    let off = bake_off_reason("yard", false, Some("ascension"), false).unwrap();
    assert!(off.contains("ascension is baking") && off.contains("bake yard"), "{off}");
    assert_eq!(bake_off_reason("yard", false, None, false), None, "Bake of the open map when nothing runs");
    assert_eq!(bake_off_reason("yard", false, None, true).as_deref(), Some("A bake queue is running"));
}

#[test]
fn a_result_names_its_map_and_where_its_lightmaps_are() {
    let head = |map: &str, state: &str, error: Option<&str>, landing: Landing| result_head(map, state, error, 6.3, &landing);
    // A result of the open map keeps its name in each phase.
    assert_eq!(head("yard", "success", None, Landing::Applied), "Baked yard in 6.3 s \u{b7} live in the game");
    assert_eq!(head("yard", "success", None, Landing::Waiting), "Baked yard in 6.3 s \u{b7} written, waiting for the game to reload");
    assert_eq!(head("yard", "success", None, Landing::Written), "Baked yard in 6.3 s \u{b7} written");
    let skipped = head("yard", "success", None, Landing::Skipped("the paired game plays zanzibar".into()));
    assert!(skipped.starts_with("Baked yard") && skipped.contains("not live: the paired game plays zanzibar"), "{skipped}");
    assert_eq!(head("yard", "stopped", None, Landing::Written), "Cancelled yard after 6.3 s");
    assert_eq!(head("yard", "failed", Some("no GPU"), Landing::Written), "yard failed: no GPU");
    assert_eq!(head("yard", "failed", None, Landing::Written), "yard failed (see Jobs)");
    // The result of another map's bake reads with that map's name.
    assert!(head("ascension", "success", None, Landing::Applied).contains("Baked ascension"));
}

#[test]
fn a_run_is_found_by_its_map_and_lands_in_phases() {
    let mut bake = LightBake::default();
    let run = |job: u64, map: &str| BakeRun {
        job,
        ask: BakeAsk { map: map.into(), ..ask(Bsps::One(0)) },
        recipe_saves: 0,
        settled: true,
        applied_ms: None,
        reload_skipped: None,
    };
    bake.runs.push(run(1, "ascension"));
    bake.runs.push(run(2, "yard"));
    bake.runs.push(run(3, "ascension"));
    assert_eq!(bake.run_for("Ascension").map(|r| r.job), Some(3), "the newest of the map");
    assert_eq!(bake.run_for("yard").map(|r| r.job), Some(2));
    assert!(bake.run_for("zanzibar").is_none());
    assert!(same_map("maps/Yard.map", "yard") && !same_map("yard", "ascension"));
    // Written, then waiting for the reload, then applied; or skipped.
    assert_eq!(bake.landing(2), Some(Landing::Written));
    bake.reload_outbox = true;
    bake.reload_for = Some(2);
    assert_eq!(bake.landing(2), Some(Landing::Waiting), "queued");
    assert_eq!(bake.landing(1), Some(Landing::Written), "another bake's reload is not this one's");
    bake.reload_outbox = false;
    bake.reload_for = None;
    bake.reload_inflight = Some(2);
    assert_eq!(bake.landing(2), Some(Landing::Waiting), "asked, no answer");
    bake.runs[1].applied_ms = Some(5);
    assert_eq!(bake.landing(2), Some(Landing::Applied));
    bake.skip_reload(1, "another map".into());
    assert_eq!(bake.landing(1), Some(Landing::Skipped("another map".into())));
    assert_eq!(bake.landing(9), None);
}

#[cfg(unix)]
#[test]
fn the_active_bake_is_of_its_map_not_the_open_one() {
    let t = tempfile::tempdir().unwrap();
    let mut app = app_with(t.path(), "echo \"lightmaps: $3 BSP 0: baking at standard\"\nsleep 1");
    assert!(app.light_bake_active().is_none());
    let id = app.light_bake_start(ask(Bsps::One(0))).unwrap();
    let (map, status) = app.light_bake_active().expect("a bake runs");
    assert_eq!((map.as_str(), status.job), ("ascension", id));
    assert!(app.light_bake.run_for("yard").is_none(), "another map has no bake to show");
    assert_eq!(app.light_bake.run_for("ascension").map(|r| r.job), Some(id));
    app.light_bake_cancel(id).unwrap();
    wait(&mut app, id);
    assert!(app.light_bake_active().is_none());
}
