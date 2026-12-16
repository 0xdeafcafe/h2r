//! The Look tab's **Lighting** card (docs/apps/studio/pose-studio.md,
//! "Lighting"): the presets as lit spheres, the key's direction ball, the
//! key, fill and rim (a swatch and a strength each; the fill's and rim's
//! directions under a fold), the ambient's sky and ground, Follow camera
//! and the exposure; **Save as...** and **Reset** in the head. Every
//! control sets `app.pose.light` (`app::stage_light`), as `pose.light` does.

use super::*;
use crate::app::stage_light::{self, AMBIENT_MAX, EXPOSURE, FILL_MAX, KEY_MAX, Lamp, PRESETS, RIM_MAX, Rig};
use controls::drawer::Act;
use controls::Thumb;

/// A preset tile's picture, square.
const TILE: f32 = 72.0;
/// The key's direction ball, and the fill's and rim's.
const BALL: f32 = 96.0;
const SMALL_BALL: f32 = 64.0;
/// A sphere tile's cell, in points.
const CELL: f32 = 3.0;

/// The card, after the Stage card.
pub(super) fn lighting_card(ui: &Ui, app: &mut App, st: &mut PoseUi) {
    let changed = app.pose.light.changed();
    let acts = [
        Act::button("Save as\u{2026}", "pose-light-save", ButtonKind::Ghost).tip("Keep this light under a name of your own"),
        Act::button("Reset", "pose-light-reset", ButtonKind::Ghost).off((!changed).then_some("The light is as its preset has it")).tip("Back to the preset as it was"),
    ];
    let head = controls::CardHead::new("Lighting").acts(&acts);
    match controls::card(ui, "##pose-lighting-card", head, || body(ui, app, st)) {
        Some(0) => st.light_name = Some(String::new()),
        Some(_) => app.pose.light.reset(),
        None => {}
    }
}

fn body(ui: &Ui, app: &mut App, st: &mut PoseUi) {
    presets(ui, app);
    if st.light_name.as_mut().is_some_and(|name| save_as(ui, app, name)) {
        st.light_name = None;
    }
    let mut rig = app.pose.light.rig;
    let column = controls::field_column(ui, &[("Key", ""), ("Fill", ""), ("Rim", ""), ("Ambient", ""), ("Exposure", "EV")]);
    controls::field_row(ui, "Key", "", column, |w| {
        let (mut yaw, mut pitch) = (rig.key.yaw, rig.key.pitch);
        if controls::direction_ball(ui, "pose-light-key-ball", &mut yaw, &mut pitch, BALL, -90.0) {
            rig.key.yaw = yaw;
            rig.key.pitch = pitch;
        }
        ui.set_item_tooltip("Where the key light comes from: the bottom of the ball is the camera's side (\u{2325} drag on the stage turns it too)");
        lamp(ui, "key", "Key", &mut rig.key, KEY_MAX, w);
    });
    controls::field_row(ui, "Fill", "", column, |w| lamp(ui, "fill", "Fill", &mut rig.fill, FILL_MAX, w));
    controls::field_row(ui, "Rim", "", column, |w| lamp(ui, "rim", "Rim", &mut rig.rim, RIM_MAX, w));
    if theme::fold(ui, "Fill and rim directions##pose-light-more", false) {
        for (id, l) in [("fill", &mut rig.fill), ("rim", &mut rig.rim)] {
            let (mut yaw, mut pitch) = (l.yaw, l.pitch);
            if controls::direction_ball(ui, &format!("pose-light-{id}-ball"), &mut yaw, &mut pitch, SMALL_BALL, -90.0) {
                l.yaw = yaw;
                l.pitch = pitch;
            }
            ui.set_item_tooltip(format!("Where the {id} light comes from"));
            if id == "fill" {
                ui.same_line();
            }
        }
    }
    controls::field_row(ui, "Ambient", "", column, |w| {
        controls::swatch(ui, "pose-light-sky", &mut rig.ambient.sky, "The ambient from above (the sky): click to pick");
        ui.same_line_with_spacing(0.0, 4.0);
        controls::swatch(ui, "pose-light-ground", &mut rig.ambient.ground, "The ambient from below (the ground): click to pick");
        ui.same_line_with_spacing(0.0, 6.0);
        let room = (w - 2.0 * theme::control_h() - 10.0).max(60.0);
        let bar = ValueBar { label: "Strength", lo: 0.0, hi: AMBIENT_MAX, decimals: 2, unit: "\u{d7}" };
        controls::value_bar(ui, "pose-light-ambient", &mut rig.ambient.strength, room, bar);
        ui.set_item_tooltip("How strong the light from everywhere is");
    });
    controls::toggle(ui, "Follow camera", "pose-light-follow", &mut rig.follow_camera);
    ui.set_item_tooltip("On, the lights turn with the camera as it orbits; off, they stay with the stage");
    controls::field_row(ui, "Exposure", "EV", column, |w| {
        let bar = ValueBar { label: "", lo: EXPOSURE[0], hi: EXPOSURE[1], decimals: 1, unit: " EV" };
        controls::value_bar(ui, "pose-light-exposure", &mut rig.exposure, w, bar);
        ui.set_item_tooltip("Brighter or darker by stops: every light times 2 to the exposure");
    });
    let rig = rig.clamped();
    if rig != app.pose.light.rig {
        app.pose.light.rig = rig;
    }
}

/// A lamp's swatch and strength, on one row `w` wide.
fn lamp(ui: &Ui, id: &str, name: &str, l: &mut Lamp, hi: f32, w: f32) {
    controls::swatch(ui, &format!("pose-light-{id}-colour"), &mut l.colour, &format!("The {} light's colour: click to pick", name.to_lowercase()));
    ui.same_line_with_spacing(0.0, 6.0);
    let room = (w - theme::control_h() - 6.0).max(60.0);
    let bar = ValueBar { label: "Strength", lo: 0.0, hi, decimals: 2, unit: "\u{d7}" };
    controls::value_bar(ui, &format!("pose-light-{id}"), &mut l.strength, room, bar);
    ui.set_item_tooltip(format!("How strong the {} light is (0 is off)", name.to_lowercase()));
}

/// The fixed presets as tiles, the saved rigs after them, and the name
/// of the rig under them.
fn presets(ui: &Ui, app: &mut App) {
    let saved: Vec<stage_light::SavedRig> = app.pose_lights_saved().map(<[_]>::to_vec).unwrap_or_default();
    let mut tiles: Vec<Thumb> = PRESETS.iter().map(|p| Thumb::new(format!("pose-light-{}", p.id), p.label, p.tip)).collect();
    tiles.extend(saved.iter().map(|r| Thumb::new(format!("pose-light-saved-{}", r.name), r.name.clone(), "A light of your own")));
    let rigs: Vec<Rig> = PRESETS.iter().map(|p| p.rig).chain(saved.iter().map(|r| r.rig)).collect();
    let on = match &app.pose.light.from {
        stage_light::Source::Preset(i) => Some(*i),
        stage_light::Source::Saved(n) => saved.iter().position(|r| &r.name == n).map(|i| PRESETS.len() + i),
    };
    let picked = controls::thumbnail_grid(ui, &tiles, on, [TILE, TILE], |dl, i, a, b| sphere(dl, &rigs[i], a, b));
    match picked {
        Some(i) if i < PRESETS.len() => app.pose.light.pick(i),
        Some(i) => {
            let _ = app.pose_light_pick(&saved[i - PRESETS.len()].name);
        }
        None => {}
    }
    let name = app.pose.light.name();
    controls::note(ui, &format!("{name} \u{b7} {} steps the presets", keys::keys("light_next")), Some(theme::DIM));
}

/// The name field and Save, under the presets while Save as is open:
/// whether the light was saved.
fn save_as(ui: &Ui, app: &mut App, name: &mut String) -> bool {
    ui.set_next_item_width((ui.content_region_avail()[0] - 80.0).max(80.0));
    ui.input_text("##pose-light-name", name).hint("Name this light").build();
    ui.same_line();
    let off = name.trim().is_empty().then_some("Name the light first");
    if controls::action_off(ui, "Save", "pose-light-save-name", off) {
        let r = app.pose_light_save(name).map(|path| format!("Saved the light {} to {}", name.trim(), path.display()));
        let done = r.is_ok();
        app.pose.said = Some(r);
        return done;
    }
    false
}

/// A sphere lit by `rig`'s record, as the character's front faces it:
/// what the preset's tile shows. The record is the one the game's object
/// shaders take (`Rig::object_light`), on a grey of half range.
fn sphere(dl: &theme::Paint, rig: &Rig, a: [f32; 2], b: [f32; 2]) {
    dl.add_rect(a, b, theme::STAGE).filled(true).build();
    // The stage's frame, so a rig that follows the camera shows as one
    // that does not: x right, y away from the viewer.
    let record = Rig { follow_camera: false, ..*rig }.object_light(&Camera::default());
    let (w, h) = (b[0] - a[0], b[1] - a[1]);
    let r = w.min(h) * 0.42;
    let c = [a[0] + w * 0.5, a[1] + h * 0.5];
    let n = (2.0 * r / CELL).ceil() as i32;
    for j in 0..n {
        for i in 0..n {
            let (px, py) = (c[0] - r + (i as f32 + 0.5) * CELL, c[1] - r + (j as f32 + 0.5) * CELL);
            let (sx, sy) = ((px - c[0]) / r, (c[1] - py) / r);
            let d = sx * sx + sy * sy;
            if d > 1.0 {
                continue;
            }
            let sz = (1.0 - d).sqrt();
            // The stage's frame in the world: x = +y, away = -x, up = +z.
            let [lr, lg, lb] = stage_light::lit(&record, [sz, sx, sy]);
            let colour = [lr.min(1.0), lg.min(1.0), lb.min(1.0), 1.0];
            let p0 = [px - CELL * 0.5, py - CELL * 0.5];
            dl.add_rect(p0, [p0[0] + CELL, p0[1] + CELL], colour).filled(true).build();
        }
    }
}
