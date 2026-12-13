//! The Environment tool's Sky section head (docs/apps/studio/light-lens.md,
//! "Original sky or 3D sky"): the **Original sky | 3D sky** choice, and
//! under the 3D sky the preset it is on (**Choose preset...** opens a
//! grouped, searchable dialog of the package's presets, `app::sky_presets`;
//! **Reset to preset** takes the dials back) and its bodies, the ring,
//! planet and moon, as dials over that preset. Each is moved by dragging something that looks
//! like it (docs/apps/studio/design-standards.md, "Visual tools"): the ball
//! for where a sphere stands, a compass for the ring's axis, a knob for a
//! lean, bars for size and distance, a swatch for colour; no number box.
//! Every control calls `app::sky3d`, which `env.sky` calls too.
use dear_imgui_rs::Ui;
use serde_json::json;
use sky_light::environment::SkyChoice;
use sky_light::sky3d::BodyKind;

use super::controls::{self, Dial};
use crate::app::App;
use crate::app::sky3d;
use crate::app::sky_presets;
use crate::theme::{self, ValueBar};

/// The preset picker's dialog.
const POPUP: &str = "Sky presets###env-sky-presets";

/// The preset the sky is on, **Choose preset...** and **Reset to preset**,
/// and the picker dialog while it is up. What a pick or a reset said.
fn preset_row(ui: &Ui, app: &mut App) -> Option<String> {
    let mut said = None;
    // Read once per level; Choose preset... reads the package again.
    sky_presets::refresh(app);
    let now = sky_presets::current(app).map(|e| (e.name.clone(), e.label.clone(), e.own));
    let on = now.as_ref().map(|(name, ..)| name.clone());
    let line = match &now {
        Some((_, label, true)) => format!("Preset: {label} (this level's own)"),
        Some((_, label, false)) => format!("Preset: {label}"),
        None => "Preset: none (the bodies read from the level's sky)".to_owned(),
    };
    controls::readout(ui, &line, None);
    if controls::action(ui, "Choose preset...", "env-sky-preset-open") {
        sky_presets::open(app);
    }
    ui.set_item_tooltip("Pick the 3D sky from the package's presets: Halo 1, 2 and 3, Earth, Space");
    ui.same_line();
    let off = on.is_none().then_some("No preset to go back to: pick one");
    if controls::action_off(ui, "Reset to preset", "env-sky-preset-reset", off) {
        said = Some(sky3d::reset_to_preset(app).unwrap_or_else(|why| why));
    }
    if off.is_none() {
        ui.set_item_tooltip("Put every dial back to what the preset gives this level");
    }
    dialog(ui, app, on.as_deref()).or(said)
}

/// The picker: a search, then the presets in groups (Halo 1, Halo 2, Halo 3,
/// Earth, Space), each row its label, the bodies and layers it holds and the
/// sky it is read from; the level's own is marked and the one in force is
/// selected. A pick sets the preset and closes it.
fn dialog(ui: &Ui, app: &mut App, on: Option<&str>) -> Option<String> {
    let picker = &mut app.pairing.environment.sky_picker;
    let mut want = picker.open;
    let mut query = std::mem::take(&mut picker.query);
    let rows = picker.rows.take();
    let (problems, refusal) = (picker.problems.clone(), picker.refusal.clone());
    let mut picked = None;
    controls::dialog(ui, POPUP, &mut want, [440.0, 320.0], [600.0, 680.0], || {
        let width = ui.content_region_avail()[0];
        theme::section(ui, "Sky presets");
        theme::search(ui, "env-sky-preset-search", "Search presets", &mut query, width);
        let rows = match &rows {
            Some(Ok(rows)) => rows.as_slice(),
            Some(Err(why)) => {
                crate::ui::states::empty(ui, why);
                return controls::ghost(ui, "Close", "env-sky-preset-close");
            }
            None => &[],
        };
        // A package that did not read is said, never "No preset matches".
        for why in &problems {
            crate::ui::states::empty(ui, why);
        }
        if let Some(why) = &refusal {
            crate::ui::states::empty(ui, why);
        }
        let groups = sky_presets::grouped(rows, &query);
        if groups.is_empty() && problems.is_empty() {
            crate::ui::states::empty(ui, "No preset matches");
        }
        let count: usize = groups.iter().map(|g| g.entries.len() + 1).sum();
        theme::bounded_list(ui, "##env-sky-preset-list", width, 38.0, count, 10, || {
            let inner = ui.content_region_avail()[0];
            for g in &groups {
                theme::list_caption(ui, g.family.label());
                for e in &g.entries {
                    let mut item = controls::MenuItem::new((), format!("env-sky-preset-{}", e.name), theme::icon::MAP, e.label.clone(), sky_presets::summary(e))
                        .current(on == Some(e.name.as_str()))
                        .off(e.unavailable.clone().or_else(|| e.refused.clone()));
                    if e.own {
                        item = item.shortcut("This level's");
                    }
                    if controls::rich_row(ui, &item, inner) && item.off.is_none() {
                        picked = Some(e.name.clone());
                    }
                    if let Some(about) = &e.about {
                        ui.set_item_tooltip(about);
                    }
                }
            }
        });
        controls::ghost(ui, "Close", "env-sky-preset-close")
    });
    let picker = &mut app.pairing.environment.sky_picker;
    picker.open = want;
    picker.query = query;
    picker.rows = rows;
    // A pick that is refused keeps the dialog up, with its query, and says
    // why in it; one that is made closes it.
    let name = picked?;
    match sky3d::choose_preset(app, &name) {
        Ok(said) => {
            let picker = &mut app.pairing.environment.sky_picker;
            (picker.open, picker.refusal) = (false, None);
            Some(said)
        }
        Err(why) => {
            app.pairing.environment.sky_picker.refusal = Some(why.clone());
            Some(why)
        }
    }
}

/// The ball's size.
const BALL: f32 = 96.0;
/// The bars' width.
const BAR: f32 = 170.0;

const CHOICES: [SkyChoice; 2] = [SkyChoice::Original, SkyChoice::Threed];

/// Draws the choice and, under the 3D sky, the bodies. What a change said.
pub(super) fn draw(ui: &Ui, app: &mut App) -> Option<String> {
    crate::app::environment::ensure(app).ok()?;
    let mut said = None;
    let choice = app.pairing.environment.draft.sky;
    let at = CHOICES.iter().position(|c| *c == choice).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &["Original sky", "3D sky"], "env-sky-choice", at) {
        said = Some(sky3d::choose(app, CHOICES[i]).unwrap_or_else(|why| why));
    }
    ui.set_item_tooltip(
        "3D sky: the level's own ring, planet and moon as 3D bodies, lit by the live sun",
    );
    if app.pairing.environment.draft.sky != SkyChoice::Threed {
        return said;
    }
    said = preset_row(ui, app).or(said);
    let bodies = app.pairing.environment.draft.bodies.clone();
    for (i, b) in bodies.iter().enumerate() {
        let source = b.source.as_deref().map(|s| s.rsplit(['\\', '/']).next().unwrap_or(s)).unwrap_or("placed by hand");
        theme::group_header(ui, b.kind.label());
        ui.set_item_tooltip(format!("Read from the level's sky part {source}"));
        let id = |what: &str| format!("env-sky-{i}-{what}");
        let (size, dist, tilt) = b.ranges();
        let mut edit = serde_json::Map::new();
        let (mut yaw, mut pitch, mut sz, mut lean, mut colour) = (b.yaw, b.pitch, b.size, b.tilt, b.colour);
        // Distance as a power of ten: a bar from a thousand km to millions.
        let mut log_km = b.distance_km().log10();
        if b.kind.sphere() {
            if controls::direction_ball(ui, &id("ball"), &mut yaw, &mut pitch, BALL, -90.0) {
                edit.insert("yaw".into(), json!(yaw.rem_euclid(360.0)));
                edit.insert("pitch".into(), json!(pitch.clamp(-90.0, 90.0)));
            }
            ui.set_item_tooltip("Where it stands in the sky: drag round for the orbit angle, out and in for its height");
        } else {
            let turn = Dial { label: "Axis", lo: 0.0, hi: 360.0, unit: "\u{b0}", decimals: 0, compass: true };
            let mut y = yaw.rem_euclid(360.0);
            if controls::dial(ui, &id("axis"), &mut y, turn) {
                edit.insert("yaw".into(), json!(y));
            }
            ui.set_item_tooltip("The ring's spin axis: turns the arch about the zenith");
        }
        ui.same_line();
        ui.group(|| {
            // Only the controls that change the picture: a sphere's band lean
            // turns an axis its frame does not use, and only the ring's
            // colour is read (it tints the light the ring shines).
            if !b.kind.sphere() {
                let knob = Dial { label: "Lean", lo: tilt.0, hi: tilt.1, unit: "\u{b0}", decimals: 0, compass: false };
                if controls::dial(ui, &id("tilt"), &mut lean, knob) {
                    edit.insert("tilt".into(), json!(lean));
                }
                ui.same_line();
                if controls::swatch(ui, &id("colour"), &mut colour, "Its colour: tints the light the ring shines") {
                    edit.insert("colour".into(), json!(colour.map(|c| c.clamp(0.0, 1.0))));
                }
            }
            let size_bar = ValueBar { label: if b.kind == BodyKind::Ring { "Width" } else { "Size" }, lo: size.0, hi: size.1, decimals: 2, unit: "\u{b0}" };
            if controls::value_bar(ui, &id("size"), &mut sz, BAR, size_bar) {
                edit.insert("size".into(), json!(sz.clamp(size.0, size.1)));
            }
            ui.set_item_tooltip(if b.kind == BodyKind::Ring { "The band's width overhead" } else { "How large it looks: its angular radius" });
            // The bar runs over what the radius limits allow at this size,
            // and a moon's stops short of the planet's radius.
            let dist = if b.kind.sphere() { sky_light::sky3d::distance_range(&bodies, i) } else { dist };
            let (lo, hi) = (dist.0.max(1.0).log10(), dist.1.max(dist.0.max(1.0) * 1.001).log10());
            log_km = log_km.clamp(lo, hi);
            let dist_bar = ValueBar { label: if b.kind == BodyKind::Ring { "Radius" } else { "Distance" }, lo, hi, decimals: 1, unit: "" };
            if controls::value_bar_shown(ui, &id("distance"), &mut log_km, BAR, dist_bar, &sky3d::km_text(b.distance_km())) {
                edit.insert("distance_km".into(), json!(10f32.powf(log_km.clamp(lo, hi))));
            }
            ui.set_item_tooltip(if b.kind == BodyKind::Ring { format!("{:.0} km: the ring's radius", b.distance_km()) } else { format!("{:.0} km off, {:.0} km in radius: farther keeps its size on screen and makes it larger", b.distance_km(), b.radius_km) });
        });
        if !edit.is_empty()
            && let Err(why) = sky3d::set_body(app, i, &serde_json::Value::Object(edit))
        {
            said = Some(why);
        }
    }
    if controls::ghost(ui, "Read again", "env-sky-resurvey") {
        said = Some(sky3d::resurvey(app).unwrap_or_else(|why| why));
    }
    ui.set_item_tooltip("Read the ring, planet and moon from the level's sky again");
    said
}
