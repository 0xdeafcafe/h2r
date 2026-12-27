//! The Make page (docs/apps/studio/asset-makers.md): the capability
//! table of each kind by its Classic and AI maker, then the maker chosen
//! in it. Nothing generates before a maker is chosen and asked; Keep comes
//! after the preview. The bitmap's two makers are built: "Make one like
//! this" (AI) and "Make with code" (Classic), both keeping into the one
//! destination the window shows, checked before Keep. State lives in
//! [`crate::asset_maker::MakeUi`]; the work is `App::make_*`, the same
//! calls `make.*` runs. Keep is the owner's click here.

use std::path::PathBuf;

use dear_imgui_rs::{Ui};
use serde_json::Value;

use super::controls::{self, ViewState};
use crate::app::App;
use crate::app::asset_maker::{MakeKind, MakeRoute, MakerCell, SOURCE, check_code_name, made_word, recipe_dir};
use crate::app::assets::{NewTagContext, NewTagScope};
use crate::app::new_asset::{Made, keep_words};
use crate::theme;
use crate::ui::kit::colour::{Colour, ColourField, Kept};
use crate::ui::kit::tips;
use tips::Tip;

/// A run finished or an edited script seen, even with the page shut: run
/// every frame.
pub fn tick(app: &mut App) {
    if let Some(id) = app.make_code_tick() {
        if let Some(run) = app.maker.runs.last()
            && run.script == std::path::Path::new(&app.maker.ui.script)
        {
            app.maker.ui.values.retain(|key, value| run.described.params.iter()
                .any(|p| p.name == *key && p.check(value).is_ok()));
        }
        app.maker.ui.line = format!("the script changed: run {id} started");
    }
}

/// The Make page's body (`LinkPage::Make`, docs/apps/studio/frame.md,
/// "Tool pages"). `dialogs`: file pickers may open (off under test).
pub fn page(ui: &Ui, app: &mut App, dialogs: bool) {
    app.imagegen.poll();
    body(ui, app, dialogs);
}

/// A field across the window, `hint` shown while it is empty and `does`
/// its tooltip.
fn text(ui: &Ui, id: &str, hint: &str, does: &str, buf: &mut String) {
    ui.set_next_item_width(ui.content_region_avail()[0]);
    tips::told(ui, ui.input_text(id, buf).hint(hint).build(), does);
}

fn body(ui: &Ui, app: &mut App, dialogs: bool) {
    // Make asks Codex who is signed in as it opens, on a thread of its own:
    // the table and the AI makers read that answer, not an empty or stale
    // cache another surface may have left.
    if app.imagegen.source_name() == "codex" {
        app.codex_settings();
        app.codex.refresh_if_stale();
    }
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
    // The image source says its own state (checking, signed out, the check
    // failed) with its way on; the rest are listed.
    let source_off = cell.source_missing().then(|| codex_state(ui, app));
    let others: Vec<&str> = missing.iter().copied().filter(|m| *m != SOURCE).collect();
    if !others.is_empty() {
        controls::view_state(ui, ViewState::NoSource, "It cannot run yet", &format!("It needs {}.", others.join(", ")), None);
    }
    let off = source_off.or((!others.is_empty()).then_some("It cannot run yet"));
    if let Some(source) = cell.source {
        controls::note(ui, &format!("Generates with {source}. Words and measured traits only: no retail picture is sent."), None);
    }
    let like = app.maker_like();
    // Every route ends in a control that does its work here, or opens the
    // place that does; the methods behind it are technical help.
    match (kind, route) {
        (MakeKind::Bitmap, MakeRoute::Ai) => {
            like_this(ui, app, like.as_ref(), off);
            target(ui, app);
            like_set(ui, app);
        }
        (MakeKind::Bitmap | MakeKind::Sound, MakeRoute::Classic) => {
            controls::note(ui, cell.input, None);
            target(ui, app);
            let label = if kind == MakeKind::Sound { "Import WAV\u{2026}" } else { "Import PNG\u{2026}" };
            import_file(ui, app, kind, label, dialogs, off);
            theme::section(ui, "Or make it with code");
            code_source(ui, app, like.as_ref());
            code_run(ui, app, if kind == MakeKind::Sound { Made::Sound } else { Made::Bitmap });
        }
        (MakeKind::Model, MakeRoute::Classic) => {
            controls::note(ui, cell.input, None);
            target(ui, app);
            import_file(ui, app, kind, "Choose model source\u{2026}", dialogs, off);
        }
        (MakeKind::Material, MakeRoute::Classic) => {
            controls::note(ui, cell.input, None);
            if tips::told(ui, controls::primary_action_off(ui, "Open block-out materials", "make-blockout-materials", off), "Turns block-out on and picks a brush, whose page sets a material for each face role") {
                app.maker.ui.line = app.make_open_blockout_materials().unwrap_or_else(|why| why);
            }
        }
        (MakeKind::Material, MakeRoute::Ai) => {
            controls::note(ui, cell.input, None);
            // The board is read and chosen in the Review panel whatever the
            // source's state; only painting it needs the source.
            if tips::told(ui, controls::primary_action_off(ui, "Open concepts", "make-open-concepts", None), "Opens the concept board, where paintings are asked for and one is picked") {
                app.maker.ui.line = app.make_open_concepts();
            }
        }
        (MakeKind::Shader | MakeKind::Effect, MakeRoute::Classic) => {
            let group = if kind == MakeKind::Shader { *b"shad" } else { *b"effe" };
            if tips::told(ui, controls::action_off(ui, &format!("New {} tag", kind.label().to_lowercase()), "make-new-tag", off), "Starts a tag of this kind in a package of yours, copied from one in the game") {
                let context = NewTagContext { group: Some(map::FourCC(group)), ..Default::default() };
                super::new_tag::open_with(app, NewTagScope::Repository, context);
            }
        }
        // `make_choose` refuses a route Studio has no maker for.
        _ => controls::note(ui, cell.input, None),
    }
    technical_help(ui, cell);
    if !app.maker.ui.line.is_empty() {
        ui.separator();
        ui.text_wrapped(&app.maker.ui.line);
    }
}

/// The chosen route's import: a file picked here into the window's package
/// and tag (`App::make_import`), as the Browser's import does.
fn import_file(ui: &Ui, app: &mut App, kind: MakeKind, label: &str, dialogs: bool, off: Option<&str>) {
    if !tips::told(ui, controls::primary_action_off(ui, label, &format!("make-import-{}", kind.id()), off), "Picks a file on this Mac and turns it into the tag named above") {
        return;
    }
    let (title, name, exts): (&str, &str, &[&str]) = match kind {
        MakeKind::Sound => ("Import a WAV", "WAV", &["wav"]),
        MakeKind::Model => ("Choose a model source", "Model source", &["yaml", "yml"]),
        _ => ("Import a PNG", "PNG", &["png"]),
    };
    let Some(file) = dialogs.then(|| crate::ui::file_dialog::FileDialog::new().set_title(title).add_filter(name, exts).pick_file()).flatten() else {
        return;
    };
    let (package, tag) = (app.maker.ui.package.clone(), app.maker.ui.tag.clone());
    app.maker.ui.line = app.make_import(kind, &file, &package, &tag).unwrap_or_else(|why| why);
    app.maker.ui.check.clear();
}

/// The methods a route runs, folded away: for the agent API and the docs,
/// not for choosing.
fn technical_help(ui: &Ui, cell: &MakerCell) {
    if cell.methods.is_empty() || !controls::page_section(ui, "make-tech", "Technical help", None, false) {
        return;
    }
    controls::note(ui, &format!("Runs {} (docs/apps/studio/asset-makers.md).", cell.methods.join(", ")), Some(theme::FAINT));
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
            // A route that cannot run yet says so before it is chosen.
            let label = format!(
                "{}: {}{}###make-{}-{}",
                cell.route.label(),
                if cell.maker.is_empty() { "none" } else { cell.maker },
                if cell.state() == "needs" { " \u{b7} not ready" } else { "" },
                kind.id(),
                cell.route.id()
            );
            let picked = {
                let _off = theme::off(ui, cell.none);
                controls::list_row(ui, &label, chosen)
            };
            tips::says(ui, cell_tip(cell));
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
    lines.join("\n")
}

/// Codex's state where an AI maker needs it and it is not ready: still
/// checking, signed out (with **Sign in**) or the check failed (with
/// **Check again**). Why the maker is off.
fn codex_state(ui: &Ui, app: &mut App) -> &'static str {
    let Some((st, _)) = app.codex.status_cached() else {
        crate::ui::states::loading_step(ui, "Checking the Codex sign-in");
        return "Checking the Codex sign-in";
    };
    if app.codex.checking() {
        crate::ui::states::loading_step(ui, "Checking the Codex sign-in again");
        return "Checking the Codex sign-in";
    }
    let off = if st.problem.is_some() || !st.installed {
        let what = if st.problem.is_some() { "The Codex check failed" } else { "Codex is not installed" };
        crate::ui::states::failed(ui, what, st.fix().unwrap_or_default());
        what
    } else if app.codex.signing_in() {
        controls::readout(ui, "Finish signing in to Codex, in your browser", Some(theme::WARN));
        "Codex is signing in"
    } else {
        controls::readout(ui, "Codex is signed out", Some(theme::WARN));
        if let Some(note) = app.codex.login_note() {
            controls::note(ui, &note, None);
        }
        if controls::primary_action_off(ui, "Sign in", "make-codex-sign-in", None) {
            app.maker.ui.line = match app.codex.sign_in() {
                Ok(line) => line,
                Err(e) => e.message,
            };
        }
        tips::says(ui, "Runs `codex login`: your browser opens for ChatGPT's sign-in");
        controls::same_line_if_fits(ui, "Check again");
        "Codex is signed out: Sign in"
    };
    if tips::told(ui, controls::action(ui, "Check again", "make-codex-check"), "Asks Codex again who is signed in") {
        app.codex.refresh();
    }
    off
}

/// "Make one like this" for the picture that was last worked on: the
/// explicit ask that starts the candidates. `off`: why it cannot run (an
/// unmet prerequisite).
fn like_this(ui: &Ui, app: &mut App, like: Option<&(String, usize)>, off: Option<&str>) {
    match like {
        None => ui.text_disabled("Open a picture of the level, then Make one like it. New picture makes one from words alone."),
        Some((bitmap, image)) => {
            controls::readout(ui, &format!("Like {bitmap} image {image}"), None);
            text(ui, "##make-notes", "what it shows (optional)", "Notes: what the picture shows, in your own words, for the picture maker", &mut app.maker.ui.notes);
            let off = off.or_else(|| app.imagegen.busy().then_some("A picture is being made"));
            if tips::told(ui, controls::action_off(ui, "Make three like it", "make-like-go", off), "Asks the picture maker for three new pictures in the style of this one") {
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
    text(ui, "##make-tag", "tag path, such as ui\\icons\\badge", "Tag path: the folders and name the new tag gets", &mut app.maker.ui.tag);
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
    tips::told(ui, theme::checkbox(ui, "Replace that recipe##make-replace-recipe", &mut m.replace_recipe), "Lets this one overwrite the recipe that made the other asset");
    (!m.replace_recipe).then(|| "Choose another tag, or replace the recipe there".to_owned())
}

/// The candidates made like the image the window is on: never another
/// image's set. Keep waits for the comparison sheet.
fn like_set(ui: &Ui, app: &mut App) {
    let Some((bitmap, image)) = app.maker_like() else {
        return;
    };
    let Some(id) = app.make_like_latest(&bitmap, image) else {
        return;
    };
    let Ok(r) = app.make_like_report(Some(id), 1) else {
        return;
    };
    theme::section(ui, "Candidates");
    ui.text(format!("Set {id} like {bitmap} image {image}: {}", r["state"].as_str().unwrap_or("")));
    ui.text_wrapped(r["cite"].as_str().unwrap_or(""));
    ui.text_disabled(r["source"]["note"].as_str().unwrap_or(""));
    // The comparison sheet: the original beside the candidates. Nothing is
    // kept before it is there to look at.
    let sheet_off = match r["sheet_state"].as_str().unwrap_or("") {
        "ready" => {
            if let Some(sheet) = r["sheet"].as_str()
                && controls::ghost(ui, "Open comparison", "make-sheet")
            {
                let _ = std::process::Command::new("open").arg(sheet).spawn();
            }
            tips::says(ui, "The original beside the candidates, at game size");
            None
        }
        "failed" => {
            crate::ui::states::failed(ui, "The comparison sheet was not made", r["sheet_error"].as_str().unwrap_or(""));
            if tips::told(ui, controls::action(ui, "Retry preview", "make-sheet-retry"), "Makes the sheet again, with the original beside the candidates") {
                app.make_like_retry_sheet(id);
            }
            Some("The comparison sheet failed: Retry preview")
        }
        "none" => Some("No candidate was made"),
        _ => {
            crate::ui::states::loading_step(ui, "Comparison pending: it is made once every candidate has finished");
            Some("Wait for the comparison sheet")
        }
    };
    if let Some(tag) = r["kept"]["tag"].as_str() {
        kept(ui, tag, r["kept"]["package"].as_str().unwrap_or(""));
    }
    let off = keep_off(ui, app, Made::Bitmap, false);
    let off = sheet_off.map(str::to_owned).or(off);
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
                app.maker.ui.line = match app.make_like_keep_for((bitmap.as_str(), image), id, i, &p, &t) {
                    Ok(_) => String::new(),
                    Err(e) => keep_words(&e),
                };
                app.maker.ui.check.clear();
            }
            tips::says(ui, format!("Keeps candidate {i} of set {id} as a bitmap, made like {bitmap} image {image}"));
        }
    }
}

fn kept(ui: &Ui, tag: &str, package: &str) {
    controls::readout(ui, &format!("Kept as {tag} in {package}"), Some(theme::OK));
    controls::readout(ui, "A new tag shows in the game after a build and a load", None);
}

/// The script's name and path, and the two ways on.
fn code_source(ui: &Ui, app: &mut App, like: Option<&(String, usize)>) {
    text(ui, "##make-name", "name (lowercase, digits, - and _)", "Name: what the script and the thing it makes are called", &mut app.maker.ui.name);
    text(ui, "##make-script", "path of the script (.go)", "Script: where the program is on this Mac. Run starts it", &mut app.maker.ui.script);
    if ui.is_item_edited() {
        app.maker.ui.values.clear();
        app.maker.ui.pending_run = false;
        app.maker.ui.line.clear();
    }
    let name_off = check_code_name(&app.maker.ui.name).err();
    let script_off = app.maker.ui.script.trim().is_empty().then_some("Give the script's path");
    let ask_off = name_off.as_deref().or(script_off);
    if tips::told(ui, controls::action_off(ui, "Ask the Chat to write it", "make-ask", ask_off), "Opens Chat with a request for a script that makes this") {
        let name = app.maker.ui.name.clone();
        let script = PathBuf::from(&app.maker.ui.script);
        let l = like.map(|(b, i)| (b.clone(), *i));
        app.maker.ui.line = match ask(app, &name, &script, l) {
            Ok(()) => "asked the Chat; the script runs here once it is saved".to_owned(),
            Err(e) => e,
        };
    }
    controls::same_line_if_fits(ui, "Run");
    let latest = app.make_code_latest(std::path::Path::new(&app.maker.ui.script));
    let running = latest.and_then(|id| app.maker.run(id)).is_some_and(|r| r.state_name() == "running");
    if tips::told(ui, controls::action_off(ui, "Run", "make-run", ask_off.or(running.then_some("This script is running"))), "Runs the script on this Mac with the values below and shows what it makes") {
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

/// The newest run of the script in the field: its output, a control for
/// each param and Keep, for the kind the chosen maker makes only.
fn code_run(ui: &Ui, app: &mut App, want: Made) {
    let Some(id) = app.make_code_latest(std::path::Path::new(&app.maker.ui.script)) else {
        return;
    };
    let Ok(run) = app.make_code_report(Some(id)) else {
        return;
    };
    let makes = if run["output_kind"] == "wav" { Made::Sound } else { Made::Bitmap };
    theme::section(ui, "Script output");
    ui.text(format!("Run {id} makes a {}: {}", made_word(makes), run["state"].as_str().unwrap_or("")));
    if let Some(out) = run["output"]["path"].as_str() {
        ui.text_wrapped(out);
        if tips::told(ui, controls::ghost(ui, "Open the output", "make-out"), "Opens the file it made in its own app") {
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
                (tips::told(ui, ui.slider_f32(&label, &mut v, lo, hi), format!("{}. One of the script's own values, {lo} to {hi}", label.split("##").next().unwrap_or("")))).then(|| {
                    if p["type"] == "int" { Value::from(v.round() as i64) } else { Value::from(v as f64) }
                })
            }
            "bool" => {
                let mut v = cur.as_bool().unwrap_or(false);
                tips::told(ui, theme::checkbox(ui, &label, &mut v), "Turns this part of the script on or off for the next run").then(|| Value::from(v))
            }
            "choice" => {
                let mut picked = None;
                if let Some(_list) = tips::told(ui, theme::combo(ui, &label, cur.as_str().unwrap_or("Choose…"), ui.content_region_avail()[0] * 0.55), "The choice the script is given on the next run") {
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
                let words = p["label"].as_str().unwrap_or(&name);
                let tip = Tip::new(words, "A colour the script is given");
                let picked = ColourField::new(&label, tip, 220.0, Kept::Screen).show(ui, &mut rgb).changed;
                ui.same_line();
                ui.text(words);
                picked.then(|| Value::String(Colour::plain(rgb).hex().to_lowercase()))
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
    // A bitmap maker keeps a bitmap and a sound maker a sound.
    if makes != want {
        controls::readout(
            ui,
            &format!(
                "This script makes a {}: choose {} by Classic to keep it",
                made_word(makes),
                if makes == Made::Sound { "Sound" } else { "Bitmap" }
            ),
            Some(theme::WARN),
        );
        return;
    }
    let off = keep_off(ui, app, makes, true);
    if tips::told(ui, controls::primary_action_off(ui, &format!("Keep the script and its {}", made_word(makes)), "make-code-keep", off.as_deref()), "Saves the script as the asset's recipe and what it made as the tag") {
        let (p, t, replace) = (app.maker.ui.package.clone(), app.maker.ui.tag.clone(), app.maker.ui.replace_recipe);
        app.maker.ui.line = match app.make_code_keep_as(want, id, &p, &t, replace) {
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
