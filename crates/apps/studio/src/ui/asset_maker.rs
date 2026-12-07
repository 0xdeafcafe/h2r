//! The Make window (docs/apps/studio/asset-makers.md): "Make one like
//! this" and "Make with code" for the image the Image editor has open.
//! State lives in [`crate::asset_maker::MakeUi`]; the work is `App::make_*`,
//! the same calls `make.*` runs. Keep is the owner's click here.

use dear_imgui_rs::{Condition, Ui};
use serde_json::Value;

use crate::app::App;
use crate::theme;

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
    ui.window("Make###asset-make")
        .size([520.0, 640.0], Condition::FirstUseEver)
        .opened(&mut open)
        .build(|| body(ui, app));
    app.maker.ui.open = open;
}

fn text(ui: &Ui, label: &str, buf: &mut String) {
    ui.input_text(label, buf).build();
}

fn body(ui: &Ui, app: &mut App) {
    let like = app.maker.ui.like.clone();
    theme::section(ui, "Make one like this");
    match &like {
        None => ui.text_disabled("Open an image in the Image editor, then Make one like this."),
        Some((bitmap, image)) => {
            ui.text(format!("{bitmap} image {image}"));
            text(ui, "What it shows (optional)##make-notes", &mut app.maker.ui.notes);
            let busy = app.imagegen.busy();
            let d = ui.begin_disabled_with_cond(busy);
            if ui.button("Make three like it##make-like-go") {
                let notes = Some(app.maker.ui.notes.clone()).filter(|n| !n.trim().is_empty());
                app.maker.ui.line = match app.make_like_quick(bitmap, *image, notes) {
                    Ok(id) => format!("set {id} started"),
                    Err(e) => e,
                };
            }
            d.end();
        }
    }
    like_set(ui, app);
    theme::section(ui, "Make with code");
    code(ui, app, like.as_ref());
    if !app.maker.ui.line.is_empty() {
        ui.separator();
        ui.text_wrapped(&app.maker.ui.line);
    }
}

fn like_set(ui: &Ui, app: &mut App) {
    let Ok(r) = app.make_like_report(None, 1) else {
        return;
    };
    ui.text(format!("Set {}: {}", r["set"], r["state"].as_str().unwrap_or("")));
    ui.text_wrapped(r["cite"].as_str().unwrap_or(""));
    ui.text_disabled(r["source"]["note"].as_str().unwrap_or(""));
    if let Some(sheet) = r["sheet"].as_str() {
        ui.text_wrapped(format!("Original beside the candidates: {sheet}"));
        if ui.button("Open the sheet##make-sheet") {
            let _ = std::process::Command::new("open").arg(sheet).spawn();
        }
    }
    text(ui, "Package##make-pack", &mut app.maker.ui.package);
    text(ui, "Tag (ui\\\\name)##make-tag", &mut app.maker.ui.tag);
    let set = r["set"].as_u64().unwrap_or(0);
    for c in r["candidates"].as_array().cloned().unwrap_or_default() {
        let i = c["index"].as_u64().unwrap_or(0) as usize;
        ui.text(format!("Candidate {i}: {}", c["state"].as_str().unwrap_or("")));
        if let Some(why) = c["why"].as_str() {
            ui.text_wrapped(why);
        }
        if c["state"] == "done" {
            ui.same_line();
            if ui.button(format!("Keep##make-keep-{i}")) {
                let (p, t) = (app.maker.ui.package.clone(), app.maker.ui.tag.clone());
                app.maker.ui.line = match app.make_like_keep(set, i, &p, &t) {
                    Ok(v) => format!("kept {}: {}", v["tag"].as_str().unwrap_or(""), v["cite"].as_str().unwrap_or("")),
                    Err(e) => format!("{e:?}"),
                };
            }
        }
    }
}

fn code(ui: &Ui, app: &mut App, like: Option<&(String, usize)>) {
    text(ui, "Name##make-name", &mut app.maker.ui.name);
    text(ui, "Script (.py)##make-script", &mut app.maker.ui.script);
    if ui.button("Ask the Chat to write it##make-ask") {
        let name = app.maker.ui.name.clone();
        let script = std::path::PathBuf::from(&app.maker.ui.script);
        let l = like.map(|(b, i)| (b.clone(), *i));
        app.maker.ui.line = match ask(app, &name, &script, l) {
            Ok(()) => "asked the Chat; the script runs here once it is saved".to_owned(),
            Err(e) => e,
        };
    }
    ui.same_line();
    if ui.button("Run##make-run") {
        let script = std::path::PathBuf::from(&app.maker.ui.script);
        let values = app.maker.ui.values.clone();
        let name = app.maker.ui.name.clone();
        app.maker.ui.line = match app.make_code_run(&script, &name, &values) {
            Ok(id) => format!("run {id} started"),
            Err(e) => format!("{}: {}", e.kind, e.why),
        };
    }
    let Ok(run) = app.make_code_report(None) else {
        return;
    };
    ui.text(format!("Run {}: {}", run["id"], run["state"].as_str().unwrap_or("")));
    if let Some(out) = run["output"]["path"].as_str() {
        ui.text_wrapped(out);
        if ui.button("Open the output##make-out") {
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
    if run["state"] == "done" && ui.button("Keep the script and its output##make-code-keep") {
        let (p, t) = (app.maker.ui.package.clone(), app.maker.ui.tag.clone());
        app.maker.ui.line = match app.make_code_keep(id, &p, &t) {
            Ok(v) => format!("kept {}", v["tag"].as_str().unwrap_or("")),
            Err(e) => format!("{e:?}"),
        };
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
