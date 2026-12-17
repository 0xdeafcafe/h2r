//! The Environment tool's Bake and Recipe groups (docs/apps/studio/light-lens.md,
//! "Bake", "Lightmaps" and "Recipe"): bake the level's lightmaps beside
//! Studio (one BSP or all, at a tier), its progress and last result, how
//! the World shades and each BSP's lightmap with its atlas, and the map's
//! lightmap recipe with a "rebake needed" mark. The state is the
//! app's (`app::light_bake`), shared with the `lighting.*` methods. The
//! Environment tool shows this section for a custom map only
//! (`app::light_bake::gate`); with any other map it says why and draws no
//! control.
use std::cell::RefCell;
use std::time::{Duration, Instant};

use dear_imgui_rs::Ui;

use super::controls;
use super::map_list::MapListUi;
use crate::app::lightmap_status::{self, BspDisk};
use crate::app::lightmaps_view::{age, local_stamp};
use crate::app::{Action, App};
use crate::app::light_bake::{self, BakeAsk, BakeStatus, Bsps, Reload, TIERS};
use crate::app::light_recipe::{RecipeEdit, SHADE_DENSITIES};
use crate::theme;
use crate::viewport::Gpu;

const TIER_LABELS: [&str; 3] = ["Draft", "Standard", "Final"];
/// A BSP's atlas thumbnail's drawn height, points.
const THUMB: f32 = 72.0;

/// What the density shading's ramp means, as the renderer draws it.
pub const DENSITY_LEGEND: &str = "Texel density: a colour ramp from 1/4 to 16 lightmap texels a world unit";

/// Draws the groups for the open level (or the paired game's map); nothing
/// with no map. `pics` holds the BSPs' atlas thumbnails.
pub fn draw(ui: &Ui, app: &mut App, pics: &mut MapListUi, gpu: &mut Gpu<'_>) {
    let Some(map) = app.light_bake_map(None) else { return };
    if let Err(why) = app.light_bake_verdict(&map) {
        controls::note(ui, &why, Some(theme::FAINT));
        return;
    }
    // The open map's own bake, and the one running for another map: each
    // line below belongs to the map it names.
    let status = app
        .light_bake
        .run_for(&map)
        .map(|r| r.job)
        .and_then(|job| app.light_bake_status(job).ok());
    let other = app.light_bake_active().filter(|(m, _)| !light_bake::same_map(&map, m));
    bake_row(ui, app, &map, status.as_ref(), other.as_ref());
    confirm_dialog(ui, app);
    if let Some(s) = &status {
        result(ui, app, &map, s);
    }
    if let Some(note) = &app.light_bake.note {
        controls::note(ui, note, Some(theme::WARN));
    }
    theme::group_header(ui, "Lightmaps");
    shading(ui, app);
    bsps(ui, app, &map, pics, gpu);
    theme::group_header(ui, "Recipe");
    recipe(ui, app, &map);
}

/// The map's lightmaps on disk, read again at most every 2 s.
pub(super) fn disk_of(app: &App, map: &str) -> Vec<BspDisk> {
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

/// How the World shades (the preview of the bake), and the density's
/// legend while it is chosen.
fn shading(ui: &Ui, app: &mut App) {
    let looks = scenario_edit::native_view::Lighting::ALL;
    let names: Vec<&str> = looks.iter().map(|l| l.name()).collect();
    let at = looks.iter().position(|l| *l == app.lighting).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &names, "light-bake-shading", at)
        && app.perform(Action::SetLighting(looks[i]), false).is_err()
    {
        app.light_bake.note = Some("The look did not change".to_owned());
    }
    ui.set_item_tooltip("How the World draws: game look, flat, lightmap, texel density or collision");
    if app.lighting == scenario_edit::native_view::Lighting::LightmapDensity {
        controls::note(ui, DENSITY_LEGEND, None);
    }
}

/// One row a BSP: its atlas, size, bake time and age, and whether it is old.
fn bsps(ui: &Ui, app: &mut App, map: &str, pics: &mut MapListUi, gpu: &mut Gpu<'_>) {
    let disk = disk_of(app, map);
    if disk.is_empty() {
        controls::note(ui, "No lightmap baked for this map yet", Some(theme::FAINT));
    }
    let now = crate::app::films::now_ms();
    let stale = app.lightmaps_stale();
    for b in &disk {
        let thumb = app.lightmaps_view.thumb(&b.bundle);
        let tex = thumb.as_ref().and_then(|p| pics.picture(gpu, &format!("lightmaps/{}", b.bundle.display()), p));
        match (tex, &thumb) {
            // Fit the atlas in the square, keeping its aspect.
            (Some(tex), Some(p)) => {
                controls::media_image(ui, tex, thumb_size(p.width as f32, p.height as f32));
            }
            _ => {
                let loading = !app.lightmaps_view.thumb_done(&b.bundle);
                ui.dummy([THUMB, THUMB]);
                ui.set_item_tooltip(if loading { "Reading the atlas" } else { "This lightmap has no picture to show" });
            }
        }
        ui.same_line();
        ui.group(|| {
            ui.text(format!("BSP {} \u{b7} {}", b.bsp, megabytes(b.bytes)));
            match b.baked_ms {
                Some(ms) => controls::note(ui, &format!("Baked {} \u{b7} {}", local_stamp(ms), age(ms, now)), None),
                None => controls::note(ui, "Baked at an unknown time", Some(theme::FAINT)),
            }
            if let Some(why) = stale {
                controls::note(ui, why, Some(theme::WARN));
            }
        });
    }
}

/// The drawn size of an atlas `w` by `h` pixels: its longer side is
/// [`THUMB`] points and the aspect is kept.
pub fn thumb_size(w: f32, h: f32) -> [f32; 2] {
    let longest = w.max(h).max(1.0);
    [THUMB * w / longest, THUMB * h / longest]
}

/// Megabytes as the bake's lines say them.
fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

/// BSP or all, the tier, and Bake of the open map `map` (Cancel while a
/// bake runs). `status` is the open map's own bake; `other` the map and
/// status of a bake running for another map, which is named on its progress
/// line and its Cancel.
fn bake_row(ui: &Ui, app: &mut App, map: &str, status: Option<&BakeStatus>, other: Option<&(String, BakeStatus)>) {
    let queued = app.light_bake.queue.active();
    let own = status.filter(|s| !s.done);
    let off = light_bake::bake_off_reason(map, own.is_some(), other.map(|(m, _)| m.as_str()), queued);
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
    if controls::action_off(ui, &format!("Bake {map}"), "light-bake", off.as_deref()) {
        let ask = BakeAsk {
            map: map.to_owned(),
            bsps: if st.pick_all { Bsps::All } else { Bsps::One(st.pick_bsp.max(0) as u16) },
            tier: TIERS[st.pick_tier.min(TIERS.len() - 1)].to_owned(),
            pages: Vec::new(),
            background: false,
            memory: None,
            resume: false,
        };
        // A long bake: ask first (the dialog below; `lighting.bake {confirm}`).
        app.light_bake.confirm = Some(ask);
    }
    if off.is_none() {
        ui.set_item_tooltip(
            "Bakes with h2 lighting lightmaps; a running game takes the result at once",
        );
    }
    // Progress and Cancel belong to the job they name: the open map's, else
    // the other map's, with its name.
    let running = own.map(|s| (map, s)).or_else(|| other.map(|(m, s)| (m.as_str(), s)));
    if let Some((bake_map, s)) = running {
        controls::note(ui, &light_bake::progress_line(map, bake_map, &s.progress()), Some(theme::DIM));
        ui.same_line();
        if controls::ghost(ui, &light_bake::cancel_label(map, bake_map, queued), "light-bake-cancel") {
            app.light_bake.note = app.light_bake_cancel(s.job).err();
        }
    }
    if controls::ghost(ui, "Generate lightmaps...", "light-bake-dialog") {
        app.light_bake.dialog.open = true;
    }
    ui.set_item_tooltip("Bake several maps, one after another, with a tier and a memory profile");
}

const CONFIRM_POPUP: &str = "Bake lightmaps###light-bake-confirm";

/// The Bake confirm: what will bake, Bake and Not now. It is up while
/// `light_bake.confirm` holds an ask, so `lighting.bake {ask, confirm}`
/// open, settle and close the same dialog.
fn confirm_dialog(ui: &Ui, app: &mut App) {
    let Some(ask) = app.light_bake.confirm.clone() else {
        if ui.is_popup_open(CONFIRM_POPUP) {
            // Settled by the agent method: the dialog ends with its ask.
            let mut want = false;
            controls::dialog(ui, CONFIRM_POPUP, &mut want, [380.0, 110.0], [520.0, 260.0], || true);
        }
        return;
    };
    let mut want = true;
    controls::dialog(ui, CONFIRM_POPUP, &mut want, [380.0, 110.0], [520.0, 260.0], || {
        ui.text_wrapped(ask.question());
        ui.spacing();
        let mut done = false;
        if controls::primary_action_off(ui, "Bake", "light-bake-confirm-go", None) {
            let _ = app.light_bake_confirm(true);
            done = true;
        }
        ui.same_line();
        if controls::ghost(ui, "Not now", "light-bake-confirm-no") {
            done = true;
        }
        done
    });
    if !want {
        app.light_bake.confirm = None;
    }
}

/// The open map's last bake: its outcome with the map's name, where its
/// lightmaps are (written, waiting for the game, live), each BSP's line and
/// steps. `map` is the open map, which `s` is the bake of.
fn result(ui: &Ui, app: &App, map: &str, s: &BakeStatus) {
    if !s.done {
        for b in s.bsps.iter().filter(|b| b.state != "running") {
            controls::note(ui, &b.line(), None);
        }
        return;
    }
    let landing = app.light_bake.landing(s.job).unwrap_or(light_bake::Landing::Written);
    let colour = match (s.state.as_str(), &s.error) {
        ("success", _) => theme::OK,
        ("stopped", _) => theme::WARN,
        _ => theme::ERROR,
    };
    let head = light_bake::result_head(map, &s.state, s.error.as_deref(), s.seconds, &landing);
    controls::note(ui, &head, Some(colour));
    // The reload state is of the newest bake's swap.
    let newest = app.light_bake.last().is_some_and(|r| r.job == s.job);
    if let (Reload::Refused(why), true, false) =
        (&app.light_bake.reload, newest, matches!(landing, light_bake::Landing::Skipped(_)))
    {
        controls::note(ui, &format!("Not live in the game: {why}"), Some(theme::WARN));
    }
    for b in &s.bsps {
        let colour = (b.state == "failed").then_some(theme::ERROR);
        controls::note(ui, &b.line(), colour);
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
            controls::note(ui, why, Some(theme::ERROR));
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
    controls::note(ui, &format!("{}: {file}", edit.file.package), Some(theme::DIM));
    ui.set_item_tooltip(edit.file.path.display().to_string());
    if edit.file.shared {
        controls::note(ui, "Shared: its item takes other maps, and a save changes their recipe too", Some(theme::WARN));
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
        controls::note(ui, "Edited, not saved: a rebake is needed once saved", Some(theme::WARN));
    } else if app.light_bake.rebake_needed {
        controls::note(ui, "Rebake needed: the bundles are of the old recipe", Some(theme::WARN));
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

/// A recipe value as the tool's one bar, dragged along its fill.
fn slider(ui: &Ui, label: &str, id: &str, v: &mut f32, min: f32, max: f32) {
    let hi = max.max(*v);
    let width = ui.content_region_avail()[0].clamp(120.0, 220.0);
    let bar = theme::ValueBar { label, lo: min, hi, decimals: super::light::decimals(f64::from(min), f64::from(hi)), unit: "" };
    let _ = controls::value_bar(ui, id, v, width, bar);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumbnail_keeps_its_aspect_in_the_square() {
        assert_eq!(thumb_size(128.0, 64.0), [THUMB, THUMB / 2.0]);
        assert_eq!(thumb_size(64.0, 128.0), [THUMB / 2.0, THUMB]);
        assert_eq!(thumb_size(32.0, 32.0), [THUMB, THUMB]);
    }
}
