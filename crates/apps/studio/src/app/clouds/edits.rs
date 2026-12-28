//! The edits of a level's clouds with depth, in both builds. Each build has
//! its own place for the layer: `find` and `now` read it, `put` writes it
//! and `note` begins a step of Undo.

use std::time::Duration;

use sky_clouds::SkyClouds;
use sky_edit::Kind;
use timeline::host_clock::Instant;

use super::{CloudTag, Layer, Weather, Wrote, before_drag, find, follow, listed, none, note, now, put};
use crate::app::App;

/// The cloud field that is the cover: the share of the sky that is cloud,
/// 0 clear to 1 overcast.
pub const COVERAGE: &str = sky_light::environment::COVERAGE;

/// The fields whose values differ between two layers, in
/// `sky_clouds::FIELDS` order.
pub fn changed(a: &SkyClouds, b: &SkyClouds) -> Vec<&'static str> {
    sky_clouds::FIELDS.iter().map(|f| f.0).filter(|f| a.field(f) != b.field(f)).collect()
}

/// Sets cloud field `field` (a `sky_clouds::FIELDS` name) to `value`, or
/// back to the source's value with `None`. `begin` starts an undo step: a
/// drag passes it on its first frame only, so the drag undoes whole.
/// Refused for a field no layer has, a value the layer cannot run on
/// (`SkyClouds::check`), or a map with no `clds` tag.
pub fn set_field(app: &mut App, field: &str, value: Option<f32>, begin: bool) -> Result<Wrote, String> {
    set_fields(app, &[(field, value)], &format!("clouds {field}"), begin)
}

/// [`set_field`] of several fields at once, as one edit (`label` names
/// its undo step): a style, or a handle that moves two fields.
pub fn set_fields(app: &mut App, fields: &[(&str, Option<f32>)], label: &str, begin: bool) -> Result<Wrote, String> {
    for (field, value) in fields {
        if let Some(v) = value {
            if !v.is_finite() {
                return Err(format!("clouds.{field} is a number"));
            }
            if *field == COVERAGE && !(0.0..=1.0).contains(v) {
                return Err("clouds.coverage is 0 (clear) to 1 (overcast)".into());
            }
        }
    }
    let t = open(app)?;
    let before = now(app, &t).ok_or_else(|| none(&t))?;
    let mut after = before;
    for (field, value) in fields {
        let target = match value {
            Some(v) => *v,
            None => t.saved.or(t.built).unwrap_or_default().field(field).ok_or_else(|| format!("no cloud field {field:?}"))?,
        };
        if !after.set_field(field, target) {
            return Err(format!("no cloud field {field:?} (sky_clouds::FIELDS names them)"));
        }
    }
    let named: Vec<&str> = fields.iter().map(|f| f.0).collect();
    after.check().map_err(|e| format!("clouds {}: {e}", named.join(", ")))?;
    if begin {
        note(app, &t, before);
    }
    put(app, &t, after, How::Step(label, begin))
}

/// Puts a whole layer in force as one edit (a style, `clouds.style`),
/// checked first.
pub fn set_layer(app: &mut App, layer: SkyClouds, label: &str) -> Result<Wrote, String> {
    layer.check().map_err(|e| format!("{label}: {e}"))?;
    let t = open(app)?;
    let before = now(app, &t).ok_or_else(|| none(&t))?;
    note(app, &t, before);
    put(app, &t, layer, How::Step(label, true))
}

/// Why the clouds with depth are not changed by themselves in a level whose own
/// sky has its clouds.
pub const IN_ITS_SKY: &str = "This level's clouds are part of its sky: pick Clouds in the list of what is in it. A build gives them their depth";

/// Whether the clouds of the level are the painted ones of a sky of its own: a
/// map's made here, and any level's that was given a sky with some. What has
/// depth stands in for them, so there is one set to change
/// (docs/apps/studio/design/skybox.md, "One set of clouds").
pub fn in_its_sky(app: &App) -> bool {
    app.pairing.environment.own.made_here() || app.level_sky().is_some_and(has_clouds)
}

fn has_clouds(sky: &sky_edit::Sky) -> bool {
    sky.layers.iter().any(|l| matches!(l.kind, Kind::Clouds(_)))
}

/// Opens the clouds' pane in the World with them picked: a double-click on the
/// clouds in the viewport, and the Clouds tab of their tag.
pub fn open_editor(app: &mut App) -> Result<(), String> {
    app.open_world()?;
    app.sky_pick_volume()
}

/// The map's clouds, for a change of them by hand.
fn open(app: &mut App) -> Result<CloudTag, String> {
    if in_its_sky(app) {
        return Err(IN_ITS_SKY.to_owned());
    }
    changeable(app)
}

fn changeable(app: &mut App) -> Result<CloudTag, String> {
    let t = find(app)?;
    match t.stays() {
        Some(why) => Err(why.to_owned()),
        None => Ok(t),
    }
}

/// The clouds with depth a ready-made sky gives the level, `sky`'s own
/// ([`sky_edit::Sky::depth`]). `None` where the level has no layer to change: a
/// map made here gets one from its build.
pub(in crate::app) fn of_look(app: &mut App, sky: &sky_edit::Sky) -> Option<Layer> {
    if app.pairing.environment.cloud_removed || app.pairing.environment.own.made_here() {
        return None;
    }
    changeable(app).ok().filter(CloudTag::found)?;
    sky.depth(sky.day.hour(0.0))
}

/// Puts a whole layer in force with no step of its own: the caller has it in
/// one with what else it changes (`app::environment_undo`). Answers the layer
/// before, `None` when that was the same.
pub(in crate::app) fn put_unlisted(app: &mut App, layer: Layer) -> Result<Option<Layer>, String> {
    layer.check().map_err(|e| format!("the clouds: {e}"))?;
    let t = changeable(app)?;
    let before = now(app, &t).ok_or_else(|| none(&t))?;
    if before == layer {
        return Ok(None);
    }
    put(app, &t, layer, How::Unlisted)?;
    Ok(Some(before))
}

/// The `clds` light fields the cover's weather moves.
pub const WEATHER_FIELDS: [&str; 7] =
    ["sun_strength", "sun_tint.r", "sun_tint.g", "sun_tint.b", "ambient.r", "ambient.g", "ambient.b"];

/// The cloud cover, 0 clear to 1 overcast: `coverage` and, with it, the
/// layer's light fields by the cover's [`weather`] ([`WEATHER_FIELDS`]),
/// as one edit. The weather is taken from an anchor so a drag back to
/// where it started gives the same light: the source's layer, else the
/// layer when the drag began. `None` puts the source's coverage and light
/// back.
pub fn set_cover(app: &mut App, cover: Option<f32>, begin: bool) -> Result<Wrote, String> {
    let Some(c) = cover else {
        let mut fields: Vec<(&str, Option<f32>)> = vec![(COVERAGE, None)];
        fields.extend(WEATHER_FIELDS.iter().map(|f| (*f, None)));
        return set_fields(app, &fields, "cloud cover", begin);
    };
    let t = open(app)?;
    let now_layer = now(app, &t).ok_or_else(|| none(&t))?;
    let anchor = match t.saved {
        Some(s) => s,
        None if begin => now_layer,
        None => before_drag(app).unwrap_or(now_layer),
    };
    let w = Weather::change(anchor.coverage, c);
    let lit = |x: f32, k: f32| Some(x * k);
    let fields: [(&str, Option<f32>); 8] = [
        (COVERAGE, Some(c)),
        ("sun_strength", lit(anchor.sun_strength, w.sun)),
        ("sun_tint.r", lit(anchor.sun_tint[0], w.tint[0])),
        ("sun_tint.g", lit(anchor.sun_tint[1], w.tint[1])),
        ("sun_tint.b", lit(anchor.sun_tint[2], w.tint[2])),
        ("ambient.r", lit(anchor.ambient[0], w.ambient[0])),
        ("ambient.g", lit(anchor.ambient[1], w.ambient[1])),
        ("ambient.b", lit(anchor.ambient[2], w.ambient[2])),
    ];
    set_fields(app, &fields, "cloud cover", begin)
}

/// The cover now and the cover the map's lighting was baked under (the
/// open map's tag as built, else the source's); `None` with no cloud
/// layer or nothing to compare with.
pub fn cover_over_built(app: &mut App) -> Option<(f32, f32)> {
    let t = find(app).ok().filter(|_| !in_its_sky(app))?;
    let c = now(app, &t)?;
    let base = t.built.or(t.saved)?;
    Some((c.coverage, base.coverage))
}

/// How an edit is kept for Undo.
pub(super) enum How<'a> {
    /// As the tag document's step of this name, and whether it begins one.
    Step(&'a str, bool),
    /// By another history.
    Unlisted,
}

/// Puts `layer` in the process-global cloud state the renderer reads
/// (`sky_clouds::set`; the game's frame graph, the pictures of the clouds' pane
/// and the World viewport's clouds all take it from `sky_clouds::get`), so
/// an edit shows the same frame with no engine process
/// (docs/apps/studio/clouds-editor.md, "In the viewport"). Every edit
/// ([`put`]) does it.
pub fn publish(layer: Option<SkyClouds>) {
    sky_clouds::set(layer);
    crate::perf::keep_drawing("clouds edit");
}

/// How long a layer that is shown for a moment stays after it was last asked
/// for: a few frames, so a pane that closes leaves none behind.
const LOOK_STAYS: Duration = Duration::from_millis(250);

/// Shows `layer` in place of the map's in every picture: a ready-made sky
/// under the pointer, or the clouds as they were saved. Asked for each frame,
/// and gone soon after the last. It changes nothing that is kept.
pub fn show_now(app: &mut App, layer: SkyClouds) {
    app.pairing.environment.cloud_look = Some((layer, Instant::now()));
    crate::perf::keep_drawing("clouds shown for a moment");
}

/// The map's clouds are shown again at once.
pub fn show_over(app: &mut App) {
    app.pairing.environment.cloud_look = None;
    sync(app);
}

/// The layer [`show_now`] was given, while it is shown.
fn look(app: &App) -> Option<SkyClouds> {
    let (layer, at) = app.pairing.environment.cloud_look?;
    (Instant::now().duration_since(at) <= LOOK_STAYS).then_some(layer)
}

/// Hides the clouds or shows them again, until ick closes or another map
/// opens. The level keeps them.
pub fn set_hidden(app: &mut App, hidden: bool) {
    app.pairing.environment.cloud_hidden = hidden;
    sync(app);
}

pub fn hidden(app: &App) -> bool {
    app.pairing.environment.cloud_hidden
}

/// The layer the viewport must draw, the one the Clouds panels describe:
/// the open map's tag (or its source with the draft over it), and none
/// when the map has none, when no level is open, after a Remove, or while they
/// are hidden. A layer shown for a moment ([`show_now`]) comes first. None
/// either where the picture has a sky of the level's own with clouds in it
/// ([`painted_whole`]). The only source of what the picture draws ([`sync`]
/// puts it in force).
pub fn drawn(app: &mut App) -> Option<SkyClouds> {
    if app.pairing.environment.cloud_removed {
        return None;
    }
    if let Some(layer) = look(app) {
        return Some(layer);
    }
    if painted_whole(app) { None } else { of_the_level(app) }
}

/// The layer the level has in the game, where Studio paints its clouds whole
/// ([`painted_whole`]) too; none while they are hidden.
pub fn of_the_level(app: &mut App) -> Option<SkyClouds> {
    if app.pairing.environment.cloud_removed || hidden(app) {
        return None;
    }
    find(app).ok().filter(CloudTag::found).and_then(|t| now(app, &t))
}

/// Whether the picture's sky is one of the level's own, or of a look that is
/// pointed at, with its clouds painted: Studio paints such a sky whole, and a
/// sky has one kind of cloud.
fn painted_whole(app: &App) -> bool {
    in_its_sky(app) || app.pairing.environment.own.look().is_some_and(|look| has_clouds(&look.sky))
}

/// Makes the state the renderer reads exactly [`drawn`]: the open map's
/// layer, or no clouds. Called every frame the viewport draws, so a layer
/// a map load, an earlier map or another route left in the process-global
/// state never outlives what the panels say. Writes only when it differs.
pub fn sync(app: &mut App) {
    // What is shown for a moment is shown whole, with nothing set over it.
    let alone = look(app).is_some();
    if !alone {
        app.pairing.environment.cloud_look = None;
    }
    sky_clouds::set_alone(alone);
    follow(app);
    let layer = drawn(app);
    if sky_clouds::loaded() != layer {
        publish(layer);
    }
    let listed = listed(app);
    if sky_clouds::painted() != listed {
        sky_clouds::set_painted(listed);
    }
}

/// The cloud cover now and whether it differs from the source's (the
/// open map's tag as built, with no source); `None`
/// when the map has no cloud layer, or its clouds are in its sky.
pub fn cover(app: &mut App) -> Option<(f32, bool)> {
    let t = find(app).ok().filter(|_| !in_its_sky(app))?;
    let c = now(app, &t)?;
    let saved = t.saved.or(t.built).map(|s| s.coverage);
    Some((c.coverage, saved.is_some_and(|s| s != c.coverage)))
}

/// Whether the map has a cloud layer (a `clds` tag in the open map or a
/// source that gives it one).
pub fn has_layer(app: &mut App) -> bool {
    find(app).is_ok_and(|t| t.found())
}
