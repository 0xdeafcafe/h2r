//! The Environment tool's Sky section head (docs/apps/studio/light-lens.md,
//! "Original sky or 3D sky"): the **Original sky | 3D sky** choice, and
//! under the 3D sky its bodies, the level's ring, planet and moon as its
//! sky model paints them. Each is moved by dragging something that looks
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
use crate::theme::{self, ValueBar};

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
            let knob = Dial { label: if b.kind.sphere() { "Bands" } else { "Lean" }, lo: tilt.0, hi: tilt.1, unit: "\u{b0}", decimals: 0, compass: false };
            if controls::dial(ui, &id("tilt"), &mut lean, knob) {
                edit.insert("tilt".into(), json!(lean));
            }
            ui.same_line();
            if controls::swatch(ui, &id("colour"), &mut colour, "Its colour, from the painted part's picture") {
                edit.insert("colour".into(), json!(colour.map(|c| c.clamp(0.0, 1.0))));
            }
            let size_bar = ValueBar { label: if b.kind == BodyKind::Ring { "Width" } else { "Size" }, lo: size.0, hi: size.1, decimals: 2, unit: "\u{b0}" };
            if controls::value_bar(ui, &id("size"), &mut sz, BAR, size_bar) {
                edit.insert("size".into(), json!(sz.clamp(size.0, size.1)));
            }
            ui.set_item_tooltip(if b.kind == BodyKind::Ring { "The band's width overhead" } else { "How large it looks: its angular radius" });
            let (lo, hi) = (dist.0.log10(), dist.1.log10());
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
