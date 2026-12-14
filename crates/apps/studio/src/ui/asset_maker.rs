//! The Make window (docs/apps/studio/asset-makers.md): the capability
//! table of each kind by its Classic and AI maker, then the maker chosen
//! in it. Nothing generates before a maker is chosen and asked; Keep comes
//! after the preview. The bitmap's two makers are built: "Make one like
//! this" (AI) and "Make with code" (Classic), both keeping into the one
//! destination the window shows, checked before Keep. State lives in
//! [`crate::asset_maker::MakeUi`]; the work is `App::make_*`, the same
//! calls `make.*` runs. Keep is the owner's click here.

use std::path::PathBuf;

use dear_imgui_rs::{Condition, Ui};
use serde_json::Value;

use super::controls::{self, ViewState};
use crate::app::App;
use crate::app::asset_maker::{MakeKind, MakeRoute, MakerCell, check_code_name, recipe_dir};
use crate::app::assets::{NewTagContext, NewTagScope};
use crate::app::new_asset::{Made, keep_words};
use crate::theme;

pub fn window(ui: &Ui, app: &mut App) {
    // A run finished or an edited script seen, even with the window shut.
    if let Some(id) = app.make_code_tick() {
        if let Some(run) = app.maker.runs.last()
            && run.script == std::path::Path::new(&app.maker.ui.script)
        {
            app.maker.ui.values.retain(|key, value| run.described.params.iter()
                .any(|p| p.name == *key && p.check(value).is_ok()));
        }
        app.maker.ui.line = format!("the script changed: run {id} started");
    }
    if !app.maker.ui.open {
        return;
    }
    app.imagegen.poll();
    let mut open = true;
    let view = ui.main_viewport().work_size();
    let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding(theme::space().window_padding));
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
    let cells = app.make_capabilities(false);
    table(ui, app, &cells);
    let Some((kind, route)) = app.maker.ui.chosen else {
        controls::view_state(
            ui,
            ViewState::Empty,
            "Choose a maker",
            "Pick a kind's Classic or AI maker above. Nothing is made until you choose one and ask it to.",
            None,
        );
        return;
    };
    let Some(cell) = cells.iter().find(|c| c.kind == kind && c.route == route) else {
        return;
    };
    theme::section(ui, &format!("{} by {}", kind.label(), route.label()));
    let missing = cell.missing();
    if !missing.is_empty() {
        controls::view_state(ui, ViewState::NoSource, "It cannot run yet", &format!("It needs {}.", missing.join(", ")), None);
    }
    if let Some(source) = cell.source {
        controls::note(ui, &format!("Generates with {source}. Words and measured traits only: no retail picture is sent."), None);
    }
    let like = app.maker.ui.like.clone();
    match (kind, route) {
        (MakeKind::Bitmap, MakeRoute::Ai) => {
            like_this(ui, app, like.as_ref(), !missing.is_empty());
            target(ui, app);
            like_set(ui, app);
        }
        (MakeKind::Bitmap | MakeKind::Sound, MakeRoute::Classic) => {
            controls::note(ui, cell.input, None);
            code_source(ui, app, like.as_ref());
            target(ui, app);
            code_run(ui, app);
        }
        (MakeKind::Shader | MakeKind::Effect, MakeRoute::Classic) => {
            let group = if kind == MakeKind::Shader { *b"shad" } else { *b"effe" };
            let off = (!missing.is_empty()).then_some("It cannot run yet");
            if controls::action_off(ui, &format!("New {} tag", kind.label().to_lowercase()), "make-new-tag", off) {
                let context = NewTagContext { group: Some(map::FourCC(group)), ..Default::default() };
                super::new_tag::open_with(app, NewTagScope::Repository, context);
            }
        }
        _ => {
            controls::note(ui, cell.input, None);
            controls::note(ui, &format!("Runs as {}.", cell.methods.join(", ")), None);
        }
    }
    if !app.maker.ui.line.is_empty() {
        ui.separator();
        ui.text_wrapped(&app.maker.ui.line);
    }
}

/// The capability table: each kind's Classic and AI maker, bitmap first.
/// A row is a choice; one Studio does not have is off, with why.
fn table(ui: &Ui, app: &mut App, cells: &[MakerCell]) {
    if !controls::page_section(ui, "make-kinds", "What each kind is made with", None, app.maker.ui.chosen.is_none()) {
        return;
    }
    for kind in MakeKind::ALL {
        ui.text_disabled(kind.label());
        for cell in cells.iter().filter(|c| c.kind == kind) {
            let chosen = app.maker.ui.chosen == Some((cell.kind, cell.route));
            let label = format!(
                "{}: {}###make-{}-{}",
                cell.route.label(),
                if cell.maker.is_empty() { "none" } else { cell.maker },
                kind.id(),
                cell.route.id()
            );
            let picked = {
                let _off = ui.begin_disabled_with_cond(cell.none.is_some());
                controls::list_row(ui, &label, chosen)
            };
            ui.set_item_tooltip(cell_tip(cell));
            if picked && let Err(why) = app.make_choose(cell.kind, cell.route) {
                app.maker.ui.line = why;
            }
        }
    }
}

/// A cell's tooltip: why there is none, or its state and each need.
fn cell_tip(cell: &MakerCell) -> String {
    if let Some(why) = cell.none {
        return why.to_owned();
    }
    let mut lines = vec![match cell.state() {
        "ready" => "Ready".to_owned(),
        _ => format!("Needs {}", cell.missing().join(", ")),
    }];
    lines.extend(cell.needs.iter().map(|n| {
        let mark = if n.met { "met" } else if n.required { "missing" } else { "optional, missing" };
        format!("{}: {mark}", n.what)
    }));
    lines.push(format!("Runs {}", cell.methods.join(", ")));
    lines.join("\n")
}

/// "Make one like this" for the image the Image editor has open: the
/// explicit ask that starts the candidates. `blocked`: a prerequisite is
/// unmet.
fn like_this(ui: &Ui, app: &mut App, like: Option<&(String, usize)>, blocked: bool) {
    match like {
        None => ui.text_disabled("Open an image in the Image editor, then Make one like this. New picture makes one from words alone."),
        Some((bitmap, image)) => {
            controls::readout(ui, &format!("Like {bitmap} image {image}"), None);
            text(ui, "##make-notes", "what it shows (optional)", &mut app.maker.ui.notes);
            let off = if blocked {
                Some("It cannot run yet")
            } else {
                app.imagegen.busy().then_some("A picture is being made")
            };
            if controls::action_off(ui, "Make three like it", "make-like-go", off) {
                let notes = Some(app.maker.ui.notes.clone()).filter(|n| !n.trim().is_empty());
                app.maker.ui.line = match app.make_like_quick(bitmap, *image, notes) {
                    Ok(id) => format!("set {id} started"),
                    Err(e) => e,
                };
            }
        }
    }
}

/// The package and the tag both routes keep into.
fn target(ui: &Ui, app: &mut App) {
    let mut destination = std::mem::take(&mut app.maker.ui.destination);
    let mut package = app.maker.ui.package.clone();
    destination.draw(ui, app, ui.content_region_avail()[0].max(1.0), &mut package);
    app.maker.ui.destination = destination;
    app.maker.ui.package = package;
    text(ui, "##make-tag", "tag path, such as ui\\icons\\badge", &mut app.maker.ui.tag);
}

/// What Keep would write for `made`, under the result it belongs to, with
/// the script's recipe folder when `recipe` (Make with code). `Some` is why
/// Keep is off.
fn keep_off(ui: &Ui, app: &mut App, made: Made, recipe: bool) -> Option<String> {
    if let Some(reason) = app.maker.ui.destination.blocked(&app.maker.ui.package) {
        return Some(reason.to_owned());
    }
    if app.maker.ui.tag.trim().is_empty() {
        controls::readout(ui, "Give a tag path to keep it", Some(theme::FAINT));
        return Some("Give a tag path".to_owned());
    }
    let data = app.data_root();
    let m = &mut app.maker.ui;
    let t = match m.check.get(&data, &m.package, made, &m.tag) {
        Ok(t) => t,
        Err(why) => {
            crate::ui::states::failed(ui, "It cannot be kept: change the tag or the package", &why);
            return Some(why);
        }
    };
    if !recipe {
        controls::note(ui, &format!("Keep adds {} and {}", t.tag, t.file), None);
        return None;
    }
    // Each asset's script, values and record go in a folder of its own.
    let dir = recipe_dir(&t.dir, &t.file);
    let rel = dir.strip_prefix(&t.dir).unwrap_or(&dir).to_string_lossy().replace('\\', "/");
    controls::note(ui, &format!("Keep adds {} and {}, and the script, its values and its record in {rel}/", t.tag, t.file), None);
    if !dir.exists() {
        m.replace_recipe = false;
        return None;
    }
    controls::readout(ui, &format!("{rel}/ holds a recipe already, from another asset"), Some(theme::WARN));
    theme::checkbox(ui, "Replace that recipe##make-replace-recipe", &mut m.replace_recipe);
    (!m.replace_recipe).then(|| "Choose another tag, or replace the recipe there".to_owned())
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
    let off = keep_off(ui, app, Made::Bitmap, false);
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
    if ui.is_item_edited() {
        app.maker.ui.values.clear();
        app.maker.ui.pending_run = false;
        app.maker.ui.line.clear();
    }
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
    controls::same_line_if_fits(ui, "Run");
    let running = app.maker.runs.last().is_some_and(|r| {
        r.script == std::path::Path::new(&app.maker.ui.script) && r.state_name() == "running"
    });
    if controls::action_off(ui, "Run", "make-run", ask_off.or(running.then_some("This script is running"))) {
        app.maker.ui.pending_run = false;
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
    if run["script"].as_str() != Some(app.maker.ui.script.as_str()) {
        return;
    }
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
    // Keep the interactive draft separate from the last completed output.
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
            "choice" => {
                let mut picked = None;
                if let Some(_list) = theme::combo(ui, &label, cur.as_str().unwrap_or("Choose…"), ui.content_region_avail()[0] * 0.55) {
                    for option in p["options"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        if controls::option_row(ui, option, cur == option) {
                            picked = Some(Value::from(option));
                        }
                    }
                }
                picked
            }
            "color" => cur.as_str().and_then(crate::fields::colour::parse_hex).and_then(|[r, g, b, _]| {
                let mut rgb = [r, g, b];
                ui.color_edit3(&label, &mut rgb).then(|| {
                    let [r, g, b] = rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                    Value::String(format!("#{r:02x}{g:02x}{b:02x}"))
                })
            }),
            _ => {
                ui.text_colored(theme::ERROR, format!("Unsupported parameter {name}"));
                None
            }
        };
        if let Some(v) = new {
            app.maker.ui.values.insert(name, v);
            changed = true;
        }
    }
    let busy = run["state"] == "running" || ui.is_mouse_down(dear_imgui_rs::MouseButton::Left);
    if preview_due(&mut app.maker.ui.pending_run, changed, busy) {
        let script = std::path::PathBuf::from(&app.maker.ui.script);
        let (values, name) = (app.maker.ui.values.clone(), app.maker.ui.name.clone());
        if let Err(e) = app.make_code_run(&script, &name, &values) {
            app.maker.ui.line = format!("{}: {}", e.kind, e.why);
        }
        return;
    } else if app.maker.ui.pending_run {
        ui.text_disabled("Preview changes pending");
        return;
    }
    // Keep can only write the exact values behind the displayed output.
    if app.maker.ui.values.iter().any(|(k, v)| &run["values"][k] != v) {
        return;
    }
    let id = run["id"].as_u64().unwrap_or(0);
    if let Some(tag) = run["kept"]["tag"].as_str() {
        kept(ui, tag, run["kept"]["package"].as_str().unwrap_or(""));
    }
    if run["state"] != "done" {
        return;
    }
    // Keep writes the run's own name and script: either changed since, and
    // the output is not theirs until it runs again.
    if run["name"].as_str() != Some(app.maker.ui.name.as_str()) {
        controls::readout(ui, &format!("The name changed since run {id}: Run again to keep it"), Some(theme::WARN));
        return;
    }
    if run["script_current"] == false {
        controls::readout(ui, &format!("The script changed since run {id}: it runs again"), Some(theme::WARN));
        return;
    }
    let made = if run["output_kind"] == "wav" { Made::Sound } else { Made::Bitmap };
    let off = keep_off(ui, app, made, true);
    if controls::primary_action_off(ui, "Keep the script and its output", "make-code-keep", off.as_deref()) {
        let (p, t, replace) = (app.maker.ui.package.clone(), app.maker.ui.tag.clone(), app.maker.ui.replace_recipe);
        app.maker.ui.line = match app.make_code_keep(id, &p, &t, replace) {
            Ok(_) => String::new(),
            Err(e) => keep_words(&e),
        };
        app.maker.ui.replace_recipe = false;
        app.maker.ui.check.clear();
    }
}

fn ask(app: &mut App, name: &str, script: &std::path::Path, like: Option<(String, usize)>) -> Result<(), String> {
    // A sound script makes a WAV: no image traits go with it.
    let sound = app.maker.ui.chosen.is_some_and(|(k, _)| k == MakeKind::Sound);
    let like = like.filter(|_| !sound);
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
    let (text, _) = app.make_code_ask(name, if sound { "sound" } else { "bitmap" }, script, l, None)?;
    app.make_code_send_to_chat(&text)
}

/// Coalesce pointer edits and edits made while the previous run is active.
fn preview_due(pending: &mut bool, changed: bool, busy: bool) -> bool {
    *pending |= changed;
    !busy && std::mem::take(pending)
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn generator_edits_coalesce_until_the_runner_and_pointer_are_free() {
        let mut pending = false;
        for _ in 0..10 {
            assert!(!preview_due(&mut pending, true, true));
        }
        assert!(!preview_due(&mut pending, false, true));
        assert!(preview_due(&mut pending, false, false));
        assert!(!preview_due(&mut pending, false, false));
        assert!(preview_due(&mut pending, true, false));
    }
}
