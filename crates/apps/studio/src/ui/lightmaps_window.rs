//! The Lightmaps window (docs/apps/studio/light-lens.md, "Lightmaps"):
//! Content > Lightmaps. How the World shades the level (Game, Flat,
//! Lightmap only, Texel density, Collision, with the density's legend), each
//! BSP's lightmap with an atlas thumbnail, its size, when it was baked in the
//! machine's time and whether it is out of date, and Bake behind a confirm.
//! The state is the app's (`app::lightmaps_view`), shared with `lighting.view`.
//! The BSP rows and Bake are a custom map's only (`app::light_bake::gate`):
//! any other map shows the shading and why it is not baked.
use dear_imgui_rs::{Key, Ui, WindowFlags};

use super::controls;
use super::map_list::MapListUi;
use crate::app::lightmaps_view::{age, local_stamp};
use crate::app::App;
use crate::app::Action;
use crate::theme;
use crate::viewport::Gpu;

const POPUP: &str = "Lightmaps###lightmaps-window";
/// The thumbnail's drawn height, points.
const THUMB: f32 = 72.0;
const TIER_LABELS: [&str; 3] = ["Draft", "Standard", "Final"];

/// What the density shading's ramp means, as the renderer draws it.
pub const DENSITY_LEGEND: &str = "Texel density: a colour ramp from 1/4 to 16 lightmap texels a world unit";

/// Draws the window while it is open.
pub(super) fn window(ui: &Ui, app: &mut App, pics: &mut MapListUi, gpu: &mut Gpu<'_>) {
    let open = app.lightmaps_view.open;
    if !open && !ui.is_popup_open(POPUP) {
        return;
    }
    if open && !ui.is_popup_open(POPUP) {
        ui.open_popup(POPUP);
    }
    controls::next_popup_centred(ui);
    let Some(_modal) = ui
        .begin_modal_popup_config(POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS)
        .begin()
    else {
        return;
    };
    if !open {
        // Closed by `lighting.view`: the popup ends with its window.
        ui.close_current_popup();
        return;
    }
    let Some(map) = app.light_bake_map(None) else {
        controls::readout(ui, "Open a level first: its lightmaps belong to it", Some(theme::WARN));
        if controls::action(ui, "Close", "lightmaps-close") || ui.is_key_pressed(Key::Escape) {
            close(ui, app);
        }
        return;
    };
    ui.text(format!("Lightmaps of {map}"));
    ui.text_disabled("How the World shades the level, and each BSP's baked lightmap");
    ui.separator();

    shading(ui, app);
    ui.spacing();
    if let Err(why) = app.light_bake_verdict(&map) {
        // Its shipped lighting is kept: nothing of Studio's to list or bake.
        controls::readout(ui, &why, Some(theme::FAINT));
        ui.separator();
        app.lightmaps_view.confirm = false;
        if controls::ghost(ui, "Close", "lightmaps-close") {
            close(ui, app);
        }
    } else {
        rows(ui, app, &map, pics, gpu);
        ui.separator();
        foot(ui, app, &map);
    }
    if ui.is_key_pressed(Key::Escape) {
        close(ui, app);
    }
}

fn close(ui: &Ui, app: &mut App) {
    ui.close_current_popup();
    app.lightmaps_view.open = false;
    app.lightmaps_view.confirm = false;
}

/// The shading segments, and the density's legend while it is chosen.
fn shading(ui: &Ui, app: &mut App) {
    ui.text_disabled("Shading");
    let looks = scenario_edit::native_view::Lighting::ALL;
    let names: Vec<&str> = looks.iter().map(|l| l.name()).collect();
    let at = looks.iter().position(|l| *l == app.lighting).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &names, "lightmaps-shading", at)
        && app.perform(Action::SetLighting(looks[i]), false).is_err()
    {
        app.lightmaps_view.note = Some("The look did not change".to_owned());
    }
    ui.set_item_tooltip("How the World draws: game look, flat, lightmap, texel density or collision");
    if app.lighting == scenario_edit::native_view::Lighting::LightmapDensity {
        controls::readout(ui, DENSITY_LEGEND, None);
    }
}

/// One row a BSP: its atlas, size, bake time and age, and whether it is old.
fn rows(ui: &Ui, app: &mut App, map: &str, pics: &mut MapListUi, gpu: &mut Gpu<'_>) {
    ui.text_disabled("BSPs");
    let disk = super::light_bake::disk_of(app, map);
    if disk.is_empty() {
        controls::readout(ui, "No lightmap baked for this map yet", Some(theme::FAINT));
    }
    let now = crate::app::films::now_ms();
    let stale = app.lightmaps_stale();
    for b in &disk {
        let thumb = app.lightmaps_view.thumb(&b.bundle);
        let tex = thumb.as_ref().and_then(|p| pics.picture(gpu, &format!("lightmaps/{}", b.bundle.display()), p));
        match (tex, &thumb) {
            (Some(tex), Some(p)) => {
                // Fit the atlas in the square, keeping its aspect.
                ui.image(tex, thumb_size(p.width as f32, p.height as f32));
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
                Some(ms) => controls::readout(ui, &format!("Baked {} \u{b7} {}", local_stamp(ms), age(ms, now)), None),
                None => controls::readout(ui, "Baked at an unknown time", Some(theme::FAINT)),
            }
            if let Some(why) = stale {
                controls::readout(ui, why, Some(theme::WARN));
            } else if b.live_bounce {
                controls::readout(ui, "Live bounce beside it", Some(theme::FAINT));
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

/// Bake behind its confirm, the queue dialog and Close.
fn foot(ui: &Ui, app: &mut App, map: &str) {
    if let Some(note) = &app.lightmaps_view.note {
        controls::readout(ui, note, Some(theme::WARN));
    }
    let running = app.light_bake.queue.active() || app.light_bake.running_job().is_some();
    if app.lightmaps_view.confirm {
        controls::readout(ui, &format!("Bake every BSP of {map}? About 6 seconds a BSP at Standard."), None);
        if let Some(i) = controls::segmented(ui, &TIER_LABELS, "lightmaps-tier", app.light_bake.pick_tier) {
            app.light_bake.pick_tier = i;
        }
        ui.set_item_tooltip("Draft and Standard bake at 1x; Final at the recipe's density");
        if controls::primary_action_off(ui, "Bake", "lightmaps-bake-go", running.then_some("A bake is running")) {
            let _ = app.lightmaps_bake(map);
        }
        ui.same_line();
        if controls::ghost(ui, "Not now", "lightmaps-bake-no") {
            app.lightmaps_view.confirm = false;
        }
        return;
    }
    let off = running.then_some("A bake is running");
    if controls::action_off(ui, "Bake", "lightmaps-bake", off) {
        app.lightmaps_view.confirm = true;
    }
    ui.same_line();
    if controls::picker(ui, "Several maps", "lightmaps-queue") {
        app.light_bake.dialog.open = true;
        close(ui, app);
        return;
    }
    ui.set_item_tooltip("Bake several maps, one after another, with a tier and a memory profile");
    ui.same_line();
    if controls::ghost(ui, "Close", "lightmaps-close") {
        close(ui, app);
    }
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
