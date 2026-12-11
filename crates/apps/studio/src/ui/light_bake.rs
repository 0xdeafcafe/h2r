//! The Environment tool's Bake and Recipe groups (docs/apps/studio/light-lens.md,
//! "Bake" and "Recipe"): bake the level's lightmaps beside Studio (one BSP
//! or all, at a tier), its progress and last result, and
//! the map's lightmap recipe with a "rebake needed" mark. The state is the
//! app's (`app::light_bake`), shared with the `lighting.*` methods.
use std::cell::RefCell;
use std::time::{Duration, Instant};

use dear_imgui_rs::Ui;

use super::controls;
use crate::app::lightmap_status::{self, BspDisk};
use crate::app::{Action, App};
use crate::app::light_bake::{BakeAsk, BakeStatus, Bsps, Reload, TIERS};
use crate::app::light_recipe::{RecipeEdit, SHADE_DENSITIES};
use crate::theme;

const TIER_LABELS: [&str; 3] = ["Draft", "Standard", "Final"];

/// Draws the groups for the open level (or the paired game's map); nothing
/// with no map.
pub fn draw(ui: &Ui, app: &mut App) {
    let Some(map) = app.light_bake_map(None) else { return };
    theme::group_header(ui, "Bake");
    let status = app.light_bake.last().map(|r| r.job).and_then(|job| app.light_bake_status(job).ok());
    bake_row(ui, app, &map, status.as_ref());
    if let Some(s) = &status {
        result(ui, app, s);
    }
    if let Some(note) = &app.light_bake.note {
        controls::readout(ui, note, Some(theme::WARN));
    }
    lightmaps(ui, app, &map);
    theme::group_header(ui, "Recipe");
    recipe(ui, app, &map);
}

/// The map's lightmaps on disk, read again at most every 2 s.
fn disk_of(app: &App, map: &str) -> Vec<BspDisk> {
    thread_local! {
        static DISK: RefCell<Option<(Instant, String, Vec<BspDisk>)>> = const { RefCell::new(None) };
    }
    DISK.with(|d| {
        let mut d = d.borrow_mut();
        let fresh = d.as_ref().is_some_and(|(at, m, _)| m == map && at.elapsed() < Duration::from_secs(2));
        if !fresh {
            *d = Some((Instant::now(), map.to_owned(), lightmap_status::read_disk(&app.data_root(), map)));
        }
        d.as_ref().map(|(_, _, v)| v.clone()).unwrap_or_default()
    })
}

/// Lightmaps at a glance (docs/apps/studio/light-lens.md, "Lightmaps"): how
/// the World draws the level (Game, Flat, Lightmap only, Texel density,
/// Collision: the View menu's Shading, here beside the bake), each BSP's
/// lightmap on disk with when it was baked, and whether it is out of date.
/// `lighting.lightmaps` answers the same.
fn lightmaps(ui: &Ui, app: &mut App, map: &str) {
    theme::group_header(ui, "Lightmaps");
    let looks = scenario_edit::native_view::Lighting::ALL;
    let names: Vec<&str> = looks.iter().map(|l| l.name()).collect();
    let at = looks.iter().position(|l| *l == app.lighting).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &names, "light-shading", at)
        && app.perform(Action::SetLighting(looks[i]), false).is_err()
    {
        app.light_bake.note = Some("The look did not change".to_owned());
    }
    ui.set_item_tooltip("How the World draws: game look, flat, lightmap, texel density or collision");
    let disk = disk_of(app, map);
    if disk.is_empty() {
        controls::readout(ui, "No lightmap baked for this map yet", Some(theme::FAINT));
    }
    for b in &disk {
        let when = b.baked_ms.map_or_else(|| "unknown".to_owned(), crate::app::imports::stamp);
        let live = if b.live_bounce { " \u{b7} live bounce" } else { "" };
        controls::readout(ui, &format!("BSP {} \u{b7} {} \u{b7} baked {when}{live}", b.bsp, megabytes(b.bytes)), None);
        ui.set_item_tooltip(format!("{} ({}, {} older)", b.bundle.file_name().map_or_else(|| b.bundle.display().to_string(), |n| n.to_string_lossy().into_owned()), b.state, b.older));
    }
    if app.light_bake.rebake_needed {
        controls::readout(ui, "Out of date: the recipe was saved after the last bake", Some(theme::WARN));
    }
}

/// Megabytes as the bake's lines say them (`{:.1} MB`).
fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

/// BSP or all, the tier, and Bake (Cancel while one runs).
fn bake_row(ui: &Ui, app: &mut App, map: &str, status: Option<&BakeStatus>) {
    let queued = app.light_bake.queue.active();
    let running = status.is_some_and(|s| !s.done) || queued;
    let st = &mut app.light_bake;
    if controls::switch(ui, "All BSPs", "light-bake-all", st.pick_all) {
        st.pick_all = !st.pick_all;
    }
    ui.set_item_tooltip("Bake every BSP of the map; off, the one below");
    if !st.pick_all {
        ui.same_line();
        ui.set_next_item_width(90.0);
        if ui.input_int("BSP###light-bake-bsp", &mut st.pick_bsp) {
            st.pick_bsp = st.pick_bsp.clamp(0, i32::from(u16::MAX));
        }
    }
    if let Some(i) = controls::segmented(ui, &TIER_LABELS, "light-bake-tier", st.pick_tier) {
        st.pick_tier = i;
    }
    ui.set_item_tooltip("Draft and Standard bake at 1x (about 6 s a BSP); Final at the recipe's density");
    let off = running.then_some(if queued { "A bake queue is running" } else { "A bake is running" });
    if controls::action_off(ui, &format!("Bake {map}"), "light-bake", off) {
        let ask = BakeAsk {
            map: map.to_owned(),
            bsps: if st.pick_all { Bsps::All } else { Bsps::One(st.pick_bsp.max(0) as u16) },
            tier: TIERS[st.pick_tier.min(TIERS.len() - 1)].to_owned(),
            pages: Vec::new(),
            background: false,
            memory: None,
            resume: false,
        };
        app.light_bake.note = app.light_bake_start(ask).err();
    }
    if off.is_none() {
        ui.set_item_tooltip(
            "Bakes with h2 lighting lightmaps; a running game takes the result at once",
        );
    }
    if let Some(s) = status.filter(|s| !s.done) {
        controls::readout(ui, &s.progress(), Some(theme::DIM));
        ui.same_line();
        if controls::ghost(ui, "Cancel", "light-bake-cancel") {
            app.light_bake.note = app.light_bake_cancel(s.job).err();
        }
    }
    if controls::ghost(ui, "Generate lightmaps...", "light-bake-dialog") {
        app.light_bake.dialog.open = true;
    }
    ui.set_item_tooltip("Bake several maps, one after another, with a tier and a memory profile");
}

/// The status line of a bake that worked: `Baked in N s · live in the game`
/// once the paired game has taken it, the map's name before.
pub fn success_line(map: &str, seconds: f64, app: &App) -> String {
    let live = app.light_bake.last().is_some_and(|r| r.applied_ms.is_some());
    if live {
        format!("Baked in {seconds:.1} s · live in the game")
    } else {
        format!("Baked {map} in {seconds:.1} s")
    }
}

/// The last bake: its outcome, each BSP's line and steps.
fn result(ui: &Ui, app: &App, s: &BakeStatus) {
    if !s.done {
        for b in s.bsps.iter().filter(|b| b.state != "running") {
            controls::readout(ui, &b.line(), None);
        }
        return;
    }
    let map = app.light_bake.last().map(|r| r.ask.map.as_str()).unwrap_or("");
    let (head, colour) = match (s.state.as_str(), &s.error) {
        ("success", _) => (success_line(map, s.seconds, app), theme::OK),
        ("stopped", _) => (format!("Cancelled after {:.1} s", s.seconds), theme::WARN),
        (_, Some(e)) => (format!("Failed: {e}"), theme::ERROR),
        _ => ("Failed (see the console)".to_owned(), theme::ERROR),
    };
    controls::readout(ui, &head, Some(colour));
    if let Reload::Refused(why) = &app.light_bake.reload {
        controls::readout(ui, &format!("Not live in the game: {why}"), Some(theme::WARN));
    }
    for b in &s.bsps {
        let colour = (b.state == "failed").then_some(theme::ERROR);
        controls::readout(ui, &b.line(), colour);
        if let Some(phases) = &b.phases {
            ui.set_item_tooltip(format!("memory {}: {phases}", b.memory.as_deref().unwrap_or("?")));
        }
    }
}

/// The map's recipe fields, Save and Revert, and the marks.
fn recipe(ui: &Ui, app: &mut App, map: &str) {
    let stale = match &app.light_bake.recipe {
        Some(Ok(edit)) => edit.file.map != map,
        Some(Err(_)) => false,
        None => true,
    };
    if stale {
        app.light_bake.recipe = Some(app.light_recipe_read(map));
    }
    let mut held = app.light_bake.recipe.take();
    let next = match &mut held {
        Some(Ok(edit)) => recipe_fields(ui, app, edit),
        Some(Err(why)) => {
            controls::readout(ui, why, Some(theme::ERROR));
            controls::ghost(ui, "Read again", "light-recipe-reread").then(|| app.light_recipe_read(map))
        }
        None => None,
    };
    if next.is_some() {
        held = next;
    }
    app.light_bake.recipe = held;
}

/// The fields; a save's outcome to hold in the editor's place.
fn recipe_fields(ui: &Ui, app: &mut App, edit: &mut RecipeEdit) -> Option<Result<RecipeEdit, String>> {
    let file = edit.file.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    controls::readout(ui, &format!("{}: {file}", edit.file.package), Some(theme::DIM));
    ui.set_item_tooltip(&edit.file.path.display().to_string());
    if edit.file.shared {
        controls::readout(ui, "Shared: its item takes other maps, and a save changes their recipe too", Some(theme::WARN));
    }
    let v = &mut edit.values;
    slider(ui, "Sun radius (deg)", "light-recipe-sun", &mut v.sun_radius_deg, 0.05, 10.0);
    ui.set_item_tooltip("The sun disc's angular radius: wider softens far shadows");
    let at = SHADE_DENSITIES.iter().position(|d| *d == v.shade_density).unwrap_or(0);
    let labels: Vec<String> = SHADE_DENSITIES.iter().map(|d| format!("Shade {d}x")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    if let Some(i) = controls::segmented(ui, &labels, "light-recipe-shade", at) {
        v.shade_density = SHADE_DENSITIES[i];
    }
    slider(ui, "Sky gain", "light-recipe-sky", &mut v.sky_gain, 0.0, 4.0);
    ui.set_item_tooltip("What the sky's fitted radiance is multiplied by");
    slider(ui, "Fill", "light-recipe-fill", &mut v.fill, 0.0, 4.0);
    ui.set_item_tooltip("Scale on the fitted fill: the retail light the fitted sources leave out");

    let dirty = edit.dirty();
    if dirty {
        controls::readout(ui, "Edited, not saved: a rebake is needed once saved", Some(theme::WARN));
    } else if app.light_bake.rebake_needed {
        controls::readout(ui, "Rebake needed: the bundles are of the old recipe", Some(theme::WARN));
    }
    let off = (!dirty).then_some("No field changed");
    let mut out = None;
    if controls::action_off(ui, "Save recipe", "light-recipe-save", off) {
        match app.light_recipe_write(edit) {
            Ok(back) => {
                app.light_bake.note = None;
                out = Some(Ok(back));
            }
            Err(why) => app.light_bake.note = Some(why),
        }
    }
    ui.same_line();
    if controls::ghost(ui, "Revert", "light-recipe-revert") {
        edit.values = edit.file.values();
    }
    out
}

fn slider(ui: &Ui, label: &str, id: &str, v: &mut f32, min: f32, max: f32) {
    ui.set_next_item_width(180.0);
    let _ = ui.slider_f32(&format!("{label}###{id}"), v, min, max.max(*v));
}
