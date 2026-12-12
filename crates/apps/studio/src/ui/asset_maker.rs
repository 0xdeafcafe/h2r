//! The Make window (docs/apps/studio/asset-makers.md): "Make one like
//! this" and "Make with code" for the image the Image editor has open. Both
//! keep into the one destination the window shows, checked before Keep.
//! State lives in [`crate::asset_maker::MakeUi`]; the work is `App::make_*`,
//! the same calls `make.*` runs. Keep is the owner's click here.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use dear_imgui_rs::{Condition, Ui};
use serde_json::Value;

use super::controls;
use super::new_asset::pick_dialog;
use crate::app::App;
use crate::app::asset_maker::check_code_name;
use crate::app::new_asset::{Made, keep_words};
use crate::theme;

/// How often the local packages are listed again.
const LIST_EVERY: Duration = Duration::from_secs(2);
const PACKAGE_POPUP: &str = "Package###make-package-dialog";

pub fn window(ui: &Ui, app: &mut App) {
    // A run finished or an edited script seen, even with the window shut.
    if let Some(id) = app.make_code_tick() {
        app.maker.ui.line = format!("the script changed: run {id} started");
    }
    if !app.maker.ui.open {
        return;
    }
    app.imagegen.poll();
    let mut open = true;
    let view = ui.main_viewport().work_size();
    ui.window("Make###asset-make")
        .size([520.0_f32.min(view[0] * 0.9), 640.0_f32.min(view[1] * 0.9)], Condition::FirstUseEver)
        .opened(&mut open)
        .build(|| body(ui, app));
    app.maker.ui.open = open;
}

/// A field across the window, `hint` shown while it is empty.
fn text(ui: &Ui, id: &str, hint: &str, buf: &mut String) {
    ui.set_next_item_width(ui.content_region_avail()[0]);
    ui.input_text(id, buf).hint(hint).build();
}

fn body(ui: &Ui, app: &mut App) {
    let like = app.maker.ui.like.clone();
    theme::section(ui, "Make one like this");
    match &like {
        None => ui.text_disabled("Open an image in the Image editor, then Make one like this."),
        Some((bitmap, image)) => {
            controls::readout(ui, &format!("Like {bitmap} image {image}"), None);
            text(ui, "##make-notes", "what it shows (optional)", &mut app.maker.ui.notes);
            let off = app.imagegen.busy().then_some("A picture is being made");
            if controls::action_off(ui, "Make three like it", "make-like-go", off) {
                let notes = Some(app.maker.ui.notes.clone()).filter(|n| !n.trim().is_empty());
                app.maker.ui.line = match app.make_like_quick(bitmap, *image, notes) {
                    Ok(id) => format!("set {id} started"),
                    Err(e) => e,
                };
            }
        }
    }

    theme::section(ui, "Make with code");
    code_source(ui, app, like.as_ref());

    theme::section(ui, "Keep it in");
    target(ui, app);

    like_set(ui, app);
    code_run(ui, app);
    if !app.maker.ui.line.is_empty() {
        ui.separator();
        ui.text_wrapped(&app.maker.ui.line);
    }
}

/// The package and the tag both routes keep into.
fn target(ui: &Ui, app: &mut App) {
    let stale = app.maker.ui.packages.as_ref().is_none_or(|(at, _)| at.elapsed() > LIST_EVERY);
    if stale {
        app.maker.ui.packages = Some((Instant::now(), app.new_asset_packages()));
    }
    let packages = app.maker.ui.packages.as_ref().map(|(_, p)| p.clone()).unwrap_or_default();
    if packages.is_empty() {
        app.maker.ui.package.clear();
        ui.text_disabled("No local package yet: make one in the Package menu");
    } else {
        if !packages.contains(&app.maker.ui.package) {
            app.maker.ui.package = app.edit_target().filter(|t| packages.contains(t)).unwrap_or_else(|| packages[0].clone());
        }
        let current = app.maker.ui.package.clone();
        if controls::picker(ui, &current, "make-package") {
            app.maker.ui.package_query.clear();
            ui.open_popup(PACKAGE_POPUP);
        }
        ui.set_item_tooltip("The local package Keep writes into");
        let rows: Vec<(String, String)> = packages.iter().map(|p| (p.clone(), p.clone())).collect();
        if let Some(p) = pick_dialog(ui, PACKAGE_POPUP, "make-package-pick", &mut app.maker.ui.package_query, &rows, &current) {
            app.maker.ui.package = p;
        }
    }
    text(ui, "##make-tag", "tag path, such as ui\\icons\\badge", &mut app.maker.ui.tag);
}

/// What Keep would write for `made`, under the result it belongs to. `Some`
/// is why Keep is off.
fn keep_off(ui: &Ui, app: &mut App, made: Made) -> Option<String> {
    if app.maker.ui.package.is_empty() {
        return Some("Make a package first".to_owned());
    }
    if app.maker.ui.tag.trim().is_empty() {
        controls::readout(ui, "Give a tag path to keep it", Some(theme::FAINT));
        return Some("Give a tag path".to_owned());
    }
    let data = app.data_root();
    let m = &mut app.maker.ui;
    match m.check.get(&data, &m.package, made, &m.tag) {
        Ok(t) => {
            controls::readout(ui, &format!("Keep writes {} and {} into {}", t.tag, t.file, m.package), None);
            None
        }
        Err(why) => {
            crate::ui::states::failed(ui, "It cannot be kept: change the tag or the package", &why);
            Some(why)
        }
    }
}

fn like_set(ui: &Ui, app: &mut App) {
    let Ok(r) = app.make_like_report(None, 1) else {
        return;
    };
    theme::section(ui, "Candidates");
    ui.text(format!("Set {}: {}", r["set"], r["state"].as_str().unwrap_or("")));
    ui.text_wrapped(r["cite"].as_str().unwrap_or(""));
    ui.text_disabled(r["source"]["note"].as_str().unwrap_or(""));
    if let Some(sheet) = r["sheet"].as_str()
        && controls::ghost(ui, "Open the original beside the candidates", "make-sheet")
    {
        let _ = std::process::Command::new("open").arg(sheet).spawn();
    }
    if let Some(tag) = r["kept"]["tag"].as_str() {
        kept(ui, tag, r["kept"]["package"].as_str().unwrap_or(""));
    }
    let off = keep_off(ui, app, Made::Bitmap);
    let set = r["set"].as_u64().unwrap_or(0);
    for c in r["candidates"].as_array().into_iter().flatten() {
        let i = c["index"].as_u64().unwrap_or(0) as usize;
        ui.text(format!("Candidate {i}: {}", c["state"].as_str().unwrap_or("")));
        if let Some(why) = c["why"].as_str() {
            ui.text_wrapped(why);
        }
        if c["state"] == "done" {
            ui.same_line();
            if controls::action_off(ui, "Keep", &format!("make-keep-{i}"), off.as_deref()) {
                let (p, t) = (app.maker.ui.package.clone(), app.maker.ui.tag.clone());
                app.maker.ui.line = match app.make_like_keep(set, i, &p, &t) {
                    Ok(_) => String::new(),
                    Err(e) => keep_words(&e),
                };
                app.maker.ui.check.clear();
            }
        }
    }
}

fn kept(ui: &Ui, tag: &str, package: &str) {
    controls::readout(ui, &format!("Kept as {tag} in {package}"), Some(theme::OK));
    controls::readout(ui, "A new tag shows in the game after a build and a load", None);
}

/// The script's name and path, and the two ways on.
fn code_source(ui: &Ui, app: &mut App, like: Option<&(String, usize)>) {
    text(ui, "##make-name", "name (lowercase, digits, - and _)", &mut app.maker.ui.name);
    text(ui, "##make-script", "path of the script (.py)", &mut app.maker.ui.script);
    let name_off = check_code_name(&app.maker.ui.name).err();
    let script_off = app.maker.ui.script.trim().is_empty().then_some("Give the script's path");
    let ask_off = name_off.as_deref().or(script_off);
    if controls::action_off(ui, "Ask the Chat to write it", "make-ask", ask_off) {
        let name = app.maker.ui.name.clone();
        let script = PathBuf::from(&app.maker.ui.script);
        let l = like.map(|(b, i)| (b.clone(), *i));
        app.maker.ui.line = match ask(app, &name, &script, l) {
            Ok(()) => "asked the Chat; the script runs here once it is saved".to_owned(),
            Err(e) => e,
        };
    }
    ui.same_line();
    if controls::action_off(ui, "Run", "make-run", ask_off) {
        let script = PathBuf::from(&app.maker.ui.script);
        let values = app.maker.ui.values.clone();
        let name = app.maker.ui.name.clone();
        app.maker.ui.line = match app.make_code_run(&script, &name, &values) {
            Ok(id) => format!("run {id} started"),
            Err(e) => format!("{}: {}", e.kind, e.why),
        };
    }
}

/// The newest run: its output, a control for each param and Keep.
fn code_run(ui: &Ui, app: &mut App) {
    let Ok(run) = app.make_code_report(None) else {
        return;
    };
    theme::section(ui, "Script output");
    ui.text(format!("Run {}: {}", run["id"], run["state"].as_str().unwrap_or("")));
    if let Some(out) = run["output"]["path"].as_str() {
        ui.text_wrapped(out);
        if controls::ghost(ui, "Open the output", "make-out") {
            let _ = std::process::Command::new("open").arg(out).spawn();
        }
    }
    if let Some(why) = run["why"].as_str() {
        ui.text_wrapped(format!("{}: {why}", run["error"].as_str().unwrap_or("")));
    }
    // Each param the script exposes is a control; a change runs it again.
    let mut changed = false;
    for p in run["params"].as_array().cloned().unwrap_or_default() {
        let name = p["name"].as_str().unwrap_or("").to_owned();
        let cur = app.maker.ui.values.get(&name).cloned().unwrap_or_else(|| run["values"][&name].clone());
        let label = format!("{}##make-p-{name}", p["label"].as_str().unwrap_or(&name));
        let new = match p["type"].as_str().unwrap_or("") {
            "float" | "int" => {
                let (lo, hi) = (p["min"].as_f64().unwrap_or(0.0) as f32, p["max"].as_f64().unwrap_or(1.0) as f32);
                let mut v = cur.as_f64().unwrap_or(lo as f64) as f32;
                (ui.slider_f32(&label, &mut v, lo, hi)).then(|| {
                    if p["type"] == "int" { Value::from(v.round() as i64) } else { Value::from(v as f64) }
                })
            }
            "bool" => {
                let mut v = cur.as_bool().unwrap_or(false);
                theme::checkbox(ui, &label, &mut v).then(|| Value::from(v))
            }
            _ => None,
        };
        if let Some(v) = new {
            app.maker.ui.values.insert(name, v);
            changed = true;
        }
    }
    if changed {
        let script = std::path::PathBuf::from(&app.maker.ui.script);
        let (values, name) = (app.maker.ui.values.clone(), app.maker.ui.name.clone());
        if let Err(e) = app.make_code_run(&script, &name, &values) {
            app.maker.ui.line = format!("{}: {}", e.kind, e.why);
        }
    }
    let id = run["id"].as_u64().unwrap_or(0);
    if let Some(tag) = run["kept"]["tag"].as_str() {
        kept(ui, tag, run["kept"]["package"].as_str().unwrap_or(""));
    }
    if run["state"] == "done" {
        let made = if run["output_kind"] == "wav" { Made::Sound } else { Made::Bitmap };
        let off = keep_off(ui, app, made);
        if controls::primary_action_off(ui, "Keep the script and its output", "make-code-keep", off.as_deref()) {
            let (p, t) = (app.maker.ui.package.clone(), app.maker.ui.tag.clone());
            app.maker.ui.line = match app.make_code_keep(id, &p, &t) {
                Ok(_) => String::new(),
                Err(e) => keep_words(&e),
            };
            app.maker.ui.check.clear();
        }
    }
}

fn ask(app: &mut App, name: &str, script: &std::path::Path, like: Option<(String, usize)>) -> Result<(), String> {
    let (game, brief) = match &like {
        Some((b, _)) => {
            let n = app.make_bitmap_name(b)?;
            let game = crate::api::tag_search_game_of(&n).to_owned();
            let brief = if game == "halo2" { crate::api::reference::image_brief(app, None).ok().flatten() } else { None };
            (game, brief)
        }
        None => (String::new(), None),
    };
    let l = like.as_ref().map(|(b, i)| (b.as_str(), *i, game.as_str(), brief));
    let (text, _) = app.make_code_ask(name, "bitmap", script, l, None)?;
    app.make_code_send_to_chat(&text)
}
