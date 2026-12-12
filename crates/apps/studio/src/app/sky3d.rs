//! The Environment tool's sky choice and the 3D sky's bodies
//! (docs/apps/studio/light-lens.md, "Original sky or 3D sky"; the design:
//! docs/engine/native-render/notes/2026-12-07-3d-sky.md). The Sky section's
//! **Original sky | 3D sky** control, its body rows (`ui::light_sky3d`) and
//! `env.sky` (`api::environment`) call the functions here.
//!
//! The 3D sky is the level's own skybox rebuilt as 3D bodies: the bodies
//! come from the open level's sky model ([`survey`]: its ring, its one
//! planet and its one moon, where the retail sky paints them, as large and
//! in its bitmaps' colour), never invented. They live in the map's
//! environment draft (`EnvDoc::bodies`), so Save environment keeps them
//! with the choice, Cmd+Z takes an edit back, and the choice or an edit is
//! in Studio's renderer at once ([`put`]). The original sky is untouched:
//! choosing it draws no body and hides nothing.
use serde_json::{Value, json};
use sky_light::environment::SkyChoice;
use sky_light::sky3d::{self, Body, SurveyPart};

use super::App;
use super::environment as env;

/// A distance in km as the sky's bars say it: `384,000 km` up to a million,
/// then `2.5 million km`.
pub fn km_text(km: f32) -> String {
    if !km.is_finite() || km < 0.0 {
        return "? km".to_owned();
    }
    if km >= 1_000_000.0 {
        return format!("{:.1} million km", km / 1_000_000.0);
    }
    let whole = (km.round() as u64).to_string();
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{out} km")
}

/// The open level's sky model's parts as the survey reads them: each part's
/// shader, its vertex directions, its picture's colour and coverage and
/// where its picture is drawn. `Err` with no level open or no sky model
/// drawn.
pub fn survey_parts(app: &App) -> Result<Vec<SurveyPart>, String> {
    let scene = app.session.scene().ok_or("no level open: the 3D sky is read from the level's own sky model")?;
    let sky = scene.sky.as_ref().ok_or_else(|| {
        format!("the level draws no sky model ({}): nothing to rebuild in 3D", scene.sky_gap.as_deref().unwrap_or("no sky"))
    })?;
    Ok(sky
        .parts
        .iter()
        .map(|p| {
            let img = p.texture.and_then(|i| scene.textures.get(i));
            let (colour, coverage) = img.map_or(([0.5; 3], 1.0), |img| sky3d::picture_stats(&img.rgba));
            let drawn = img.map_or_else(Vec::new, |img| sky3d::drawn_directions(&p.corners, &img.rgba, img.width, img.height));
            SurveyPart { shader: p.shader.clone(), directions: p.directions.clone(), colour, coverage, drawn }
        })
        .collect())
}

/// The open level's sky model read as bodies: what its parts say and why
/// any were left. `Err` with no level open or no sky model drawn.
pub fn survey(app: &App) -> Result<(Vec<Body>, Vec<String>), String> {
    let parts = survey_parts(app)?;
    let sky = app.session.scene().and_then(|s| s.sky.as_ref()).ok_or("no level open")?;
    let (bodies, mut said) = sky3d::bodies_from_survey(&parts);
    if bodies.is_empty() {
        // The parts by name, so a refusal can be checked against the model.
        let mut names: Vec<&str> = parts.iter().map(|p| p.shader.rsplit(['\\', '/']).next().unwrap_or(&p.shader)).collect();
        names.dedup();
        said.push(format!("{}: no part painted as a ring, planet or moon (parts: {})", sky.name, names.join(", ")));
    }
    Ok((bodies, said))
}

/// Puts `doc`'s sky in force in this process's renderer: the choice
/// (`day_cycle::set_sky_3d`) and the bodies (`sky_bodies::set_bodies`).
pub fn put(doc: &env::EnvDoc) {
    let on = doc.sky == SkyChoice::Threed;
    if native_render::day_cycle::sky_3d() != on {
        native_render::day_cycle::set_sky_3d(on);
    }
    let placed: Vec<_> = doc.bodies.iter().map(native_render::sky_bodies::Placed::of).collect();
    // Against the bodies asked for (art included), not the ones in force: a
    // body whose part the camera's sky does not hold is asked for and not in
    // force, and the art a body wears is a change too.
    let asked: Vec<_> = doc.bodies.iter().take(sky3d::MAX_BODIES).cloned().collect();
    if native_render::sky_bodies::wanted_placed() != placed || native_render::sky_bodies::wanted() != asked {
        native_render::sky_bodies::set_bodies(&doc.bodies);
    }
}

/// Chooses the map's sky. The 3D sky's first choice on a map reads its
/// bodies from the level's sky ([`survey`]); a map whose sky has no ring,
/// planet or moon is refused, its original sky kept. Back to the original
/// keeps the bodies for the next time. One undo step.
pub fn choose(app: &mut App, choice: SkyChoice) -> Result<String, String> {
    env::ensure(app)?;
    let mut bodies = app.pairing.environment.draft.bodies.clone();
    let mut said = match choice {
        SkyChoice::Original => "Original sky: the level's sky as painted".to_owned(),
        SkyChoice::Threed => "3D sky".to_owned(),
    };
    if choice == SkyChoice::Threed && bodies.is_empty() {
        let (read, notes) = survey(app)?;
        if read.is_empty() {
            return Err(format!("this level's sky has no ring, planet or moon to rebuild ({})", notes.join("; ")));
        }
        said = format!("3D sky from the level's sky: {}", notes.join(", "));
        bodies = read;
    }
    edit(app, |d| {
        d.sky = choice;
        d.bodies = bodies;
    });
    // The 3D sky draws under every Lighting; only Dynamic relights the level
    // from the live sun, so the choice leaves the Lighting as it is.
    Ok(said)
}

/// The `content/sky` package's sky presets, as Studio reads them (the
/// package the paired game read, else the checkout's).
pub fn presets(app: &App) -> Result<level_light::sky_preset_package::Presets, String> {
    let dir = super::sky_tags::sky_dir(app).ok_or("no content/sky package: the game named none and Studio runs outside a checkout")?;
    Ok(level_light::sky_preset_package::load_dir(&dir))
}

/// The open level's bare name.
pub(super) fn open_map(app: &App) -> Result<String, String> {
    app.session.map_name().map(crate::play::look::bare).ok_or_else(|| "no level open".to_owned())
}

/// Picks preset `name` for the map: the 3D sky, the preset's bodies resolved
/// against the open level's sky ([`survey`]) and kept in the draft as the
/// dials to tune, the pick kept with them (saved as `"sky": {"preset"}`). A
/// preset that is not this level's own draws only the bodies whose art the
/// level's sky holds. One undo step; live at once.
pub fn choose_preset(app: &mut App, name: &str) -> Result<String, String> {
    env::ensure(app)?;
    let (name, label, bodies, said, preset) = resolve_preset(app, Some(name))?;
    // The preset's far items are part of the level: refused with the reason
    // when a source cannot be found (or is unsupported), else their tags are
    // brought into the open map with their dependency closure.
    let map = open_map(app)?;
    let brought = app.far_copy(&preset, &map).map_err(|why| format!("preset {label:?} is refused: {why}"))?;
    edit(app, |d| {
        d.sky = SkyChoice::Threed;
        d.preset = Some(name);
        d.bodies = bodies;
    });
    let mut said = said;
    said.extend(brought.into_iter().map(|b| format!("far: {b}")));
    Ok(format!("3D sky, preset {label:?}: {}", said.join(", ")))
}

/// Preset `pick`'s (else the level's own preset's) name, label, bodies
/// resolved on the open level's sky, what was said of each and the preset.
fn resolve_preset(app: &App, pick: Option<&str>) -> Result<(String, String, Vec<Body>, Vec<String>, sky_light::preset::SkyPreset), String> {
    let map = open_map(app)?;
    let found = presets(app)?;
    let (listed, own) = level_light::sky_preset_package::pick_for(&found, &map, pick)?
        .ok_or_else(|| pick.map_or_else(|| "this level has no sky preset of its own: pick one".to_owned(), |n| format!("no sky preset {n:?}")))?;
    let parts = survey_parts(app)?;
    let (bodies, said) = listed.preset.resolve(&parts, own);
    if bodies.is_empty() && listed.preset.far.is_empty() {
        return Err(format!("preset {:?} draws no body on this level ({})", listed.preset.label, said.join("; ")));
    }
    Ok((listed.name.clone(), listed.preset.label.clone(), bodies, said, listed.preset.clone()))
}

/// The preset the draft's sky is on: the one picked, else the level's own.
pub fn current_preset(app: &App) -> Option<String> {
    if let Some(p) = &app.pairing.environment.draft.preset {
        return Some(p.clone());
    }
    let map = open_map(app).ok()?;
    presets(app).ok()?.default_for(&map).map(|l| l.name.clone())
}

/// **Reset to preset**: the dials back to the preset the sky is on (the
/// one picked, else the level's own), over every edit of a body. One undo
/// step; live at once.
pub fn reset_to_preset(app: &mut App) -> Result<String, String> {
    env::ensure(app)?;
    let name = current_preset(app).ok_or("no preset picked and none is this level's own: pick one")?;
    choose_preset(app, &name).map(|said| format!("dials back to the preset: {said}"))
}

/// Before the environment is saved: a draft whose preset holds far items
/// is refused with the reason when a source is missing or unsupported, and
/// its tags are brought into the map when it lacks them (`App::far_copy`).
pub fn far_for_save(app: &mut App) -> Result<(), String> {
    let Some(name) = app.pairing.environment.draft.preset.clone() else { return Ok(()) };
    let map = open_map(app)?;
    let found = presets(app)?;
    let Some((listed, _)) = level_light::sky_preset_package::pick_for(&found, &map, Some(name.as_str()))? else { return Ok(()) };
    app.far_copy(&listed.preset, &map).map(|_| ()).map_err(|why| format!("preset {:?} is refused: {why}", listed.preset.label))
}

/// The seeder: a preset written from the open level's sky (`SkyPreset::
/// from_survey`, each body fixed at what the survey reads), as the YAML of a
/// `tags/<name>.skyp.yaml` and what the survey said. Written to the package
/// when `write` is set, as `tags/<name>.skyp.yaml` beside the manifest (the
/// item that gives it maps is the author's).
pub fn seed_preset(app: &App, name: &str, label: &str, write: bool) -> Result<(String, Vec<String>, Option<std::path::PathBuf>), String> {
    if !sky_light::environment::valid_preset_name(name) {
        return Err(format!("a preset's name is lower case letters, digits and _, not {name:?}"));
    }
    let scene = app.session.scene().ok_or("no level open: a preset is read from the level's own sky")?;
    let seed = scene.sky.as_ref().map(|s| s.name.clone());
    let parts = survey_parts(app)?;
    let (preset, said) = sky_light::preset::SkyPreset::from_survey(label, seed.as_deref(), &parts);
    if preset.bodies.is_empty() {
        return Err(format!("this level's sky has no ring, planet or moon to seed from ({})", said.join("; ")));
    }
    let yaml = preset.to_yaml();
    let written = if write {
        let dir = super::sky_tags::sky_dir(app).ok_or("no content/sky package to write to")?;
        let path = dir.join("tags").join(format!("{name}{}", sky_light::preset::SUFFIX));
        std::fs::write(&path, &yaml).map_err(|e| format!("{}: {e}", path.display()))?;
        Some(path)
    } else {
        None
    };
    Ok((yaml, said, written))
}

/// Reads the bodies from the level's sky again, over the ones edited.
pub fn resurvey(app: &mut App) -> Result<String, String> {
    env::ensure(app)?;
    let (bodies, said) = survey(app)?;
    if bodies.is_empty() {
        return Err(format!("this level's sky has no ring, planet or moon to rebuild ({})", said.join("; ")));
    }
    edit(app, |d| d.bodies = bodies);
    Ok(format!("read again from the level's sky: {}", said.join(", ")))
}

/// Changes body `index`'s fields named in `fields` (`yaw`, `pitch`,
/// `size`, `distance_km`, `tilt`, `colour`), checked; live at once. A run
/// of changes to the draft within the undo's merge time is one step (a
/// drag).
pub fn set_body(app: &mut App, index: usize, fields: &Value) -> Result<(), String> {
    env::ensure(app)?;
    let mut body = app
        .pairing
        .environment
        .draft
        .bodies
        .get(index)
        .cloned()
        .ok_or_else(|| format!("no body {index}: this sky has {}", app.pairing.environment.draft.bodies.len()))?;
    body.edit(fields)?;
    // The sky as a whole must still hold: a moon moved out until it is the
    // larger sphere would swap the planet's and the moon's roles in the
    // renderer, so it is refused, not drawn swapped.
    let mut bodies = app.pairing.environment.draft.bodies.clone();
    bodies[index] = body.clone();
    sky3d::check(&bodies)?;
    edit(app, |d| d.bodies[index] = body);
    Ok(())
}

/// Whether the draft's sky can be saved: the 3D sky needs bodies to draw,
/// its own (`resurvey`, a pick) or a preset the level resolves at its load
/// (a pick, or the level's own). A 3D sky with none would change the fog
/// and hide the sun's glow with nothing drawn in their place, so it is
/// refused, as choosing it is ([`choose`]).
pub fn check_draft(app: &App) -> Result<(), String> {
    let d = &app.pairing.environment.draft;
    if d.sky != SkyChoice::Threed || !d.bodies.is_empty() || d.preset.is_some() {
        return Ok(());
    }
    if current_preset(app).is_some() {
        return Ok(());
    }
    Err("the 3D sky has no body to draw and no preset: pick a preset, or read the bodies from the level's sky".to_owned())
}

/// One draft edit: noted for Cmd+Z, then put in force.
fn edit(app: &mut App, change: impl FnOnce(&mut env::EnvDoc)) {
    super::environment_undo::note_draft(app);
    change(&mut app.pairing.environment.draft);
    put(&app.pairing.environment.draft);
}

/// The package's presets for the Sky section's picker and `env.sky`: each
/// one's `name`, `label`, `about`, `seed` sky, picker `family`, whether it
/// is the open level's own sky (`own`), the `bodies` and `layers` it holds
/// and whether it is the one the sky is on (`picked`). Empty when the
/// package does not read.
fn preset_list(app: &App) -> Value {
    let (Ok(found), Ok(map)) = (presets(app), open_map(app)) else { return json!([]) };
    let on = current_preset(app);
    let list: Vec<Value> = super::sky_presets::entries_of(&found, &map)
        .iter()
        .map(|e| {
            json!({
                "name": e.name, "label": e.label, "about": e.about, "seed": e.seed, "family": e.family.label(),
                "own": e.own, "bodies": e.bodies, "layers": e.layers, "picked": on.as_deref() == Some(e.name.as_str()),
                "refused": e.refused,
            })
        })
        .collect();
    Value::Array(list)
}

/// The sky as `env.get` and `env.sky` give it: the choice, the bodies with
/// their ranges, and whether it differs from what is saved.
pub fn json(app: &App) -> Value {
    let e = &app.pairing.environment;
    let saved = e.saved.as_ref();
    let bodies: Vec<Value> = e
        .draft
        .bodies
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (size, dist, tilt) = b.ranges();
            let mut v = b.json();
            v["index"] = json!(i);
            v["ranges"] = json!({"size": size, "distance_km": dist, "radius_km": b.radius_range(), "tilt": tilt});
            v
        })
        .collect();
    json!({
        "choice": e.draft.sky.name(),
        "preset": e.draft.preset,
        "presets": preset_list(app),
        "bodies": bodies,
        "dirty": saved.map_or(
            e.draft.sky != SkyChoice::Original || !e.draft.bodies.is_empty() || e.draft.preset.is_some(),
            |s| s.sky != e.draft.sky || s.bodies != e.draft.bodies || s.preset != e.draft.preset,
        ),
        "drawn": native_render::day_cycle::sky_3d(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::sky3d::BodyKind;

    #[test]
    fn distances_read_in_km() {
        assert_eq!(km_text(384_400.0), "384,400 km");
        assert_eq!(km_text(950.0), "950 km");
        assert_eq!(km_text(2_500_000.0), "2.5 million km");
    }

    /// The distance a sphere's bar runs over comes from the radius limits
    /// at its size, and a moon's keeps it under the planet's radius.
    #[test]
    fn a_moons_distance_bar_stops_short_of_the_planets_radius() {
        let planet = Body::of(BodyKind::Planet);
        let moon = Body::of(BodyKind::Moon);
        let bodies = [planet.clone(), moon.clone()];
        let (lo, hi) = sky3d::distance_range(&bodies, 1);
        let (_, (_, own_hi), _) = moon.ranges();
        assert!(lo > 0.0 && hi < own_hi, "{lo} {hi}");
        let mut at_hi = moon;
        at_hi.edit(&json!({"distance_km": hi})).unwrap();
        assert!(sky3d::check(&[planet, at_hi]).is_ok(), "the top of the bar keeps the roles");
    }
}
