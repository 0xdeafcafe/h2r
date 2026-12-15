//! Campaign Evolved conversion controls in the Imports drawer.
use std::sync::{Mutex, OnceLock};

use super::controls;
use crate::app::App;
use crate::theme;
use dear_imgui_rs::Ui;

#[derive(Default)]
struct Form {
    container: String,
    stem: String,
    definitions: String,
    data: String,
    job: Option<u64>,
    imported_stem: String,
    note: Option<String>,
}

static FORM: OnceLock<Mutex<Form>> = OnceLock::new();

/// Start and monitor an Evolved import from the same drawer as other imports.
pub(super) fn draw(ui: &Ui, app: &mut App) {
    if !theme::fold(ui, "Campaign Evolved import##evolved-import", false) {
        return;
    }
    let mut form = FORM
        .get_or_init(|| Mutex::new(Form::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    ui.text("Source container");
    ui.input_text("##evolved-container", &mut form.container)
        .hint("Path to .utoc")
        .build();
    ui.text("Level stem");
    ui.input_text("##evolved-stem", &mut form.stem)
        .hint("e10")
        .build();
    ui.text("Definitions folder");
    ui.input_text("##evolved-definitions", &mut form.definitions)
        .hint("Owner-supplied definitions")
        .build();
    ui.text("Data root (blank uses current root)");
    ui.input_text("##evolved-data", &mut form.data)
        .hint("Current data root")
        .build();
    if controls::action(ui, "Import", "evolved-import-start") {
        let data = (!form.data.trim().is_empty()).then_some(form.data.trim());
        let definitions = (!form.definitions.trim().is_empty()).then_some(form.definitions.trim());
        match app.evolved_import_start(form.container.trim(), form.stem.trim(), data, definitions) {
            Ok(value) => {
                form.job = value.get("id").and_then(|v| v.as_u64());
                form.imported_stem = form.stem.trim().to_owned();
                form.note = None;
            }
            Err(error) => form.note = Some(error),
        }
    }
    if let Some(note) = &form.note {
        ui.text_wrapped(note);
    }
    if let Some(id) = form.job {
        match app.evolved_import_progress(id) {
            Ok(progress) => {
                let status = progress["status"].as_str().unwrap_or("unknown");
                let stage = progress["stage"].as_str().unwrap_or("");
                let done = progress["done"].as_u64().unwrap_or(0);
                let total = progress["total"].as_u64().unwrap_or(0);
                ui.text_wrapped(format!("{status}: {stage} ({done}/{total})"));
                if total > 0 {
                    ui.progress_bar((done as f32 / total as f32).min(1.0))
                        .size([ui.content_region_avail()[0], 0.0])
                        .build();
                }
                if let Some(error) = progress["error"].as_str() {
                    ui.text_wrapped(error);
                }
                if let Some(losses) = progress["losses"].as_object() {
                    for (reason, count) in losses {
                        ui.text_wrapped(format!("{reason}: {count}"));
                    }
                }
                if status == "done" && controls::action(ui, "Open level", "evolved-import-open") {
                    let game =
                        h1_store::key::Game::from_dir("evolved").expect("Evolved store game");
                    form.note = app.imports_open(game, &form.imported_stem).err();
                }
            }
            Err(error) => ui.text_wrapped(error),
        }
    }
}
