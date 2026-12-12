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
    // Against the bodies asked for, not the ones in force: a body whose part
    // the camera's sky does not hold is asked for and not in force.
    if native_render::sky_bodies::wanted_placed() != placed {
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
fn open_map(app: &App) -> Result<String, String> {
    app.session.map_name().map(crate::play::look::bare).ok_or_else(|| "no level open".to_owned())
}

/// The shader names of the open level's sky model's parts, with nothing
/// read of their pictures: what a preset's art is checked against
/// ([`crate::app::patch_store::sky_acquire::art_of`]). `None` while the
/// level's sky is not read (no level scene, no sky model drawn): the picker
/// works then.
fn held_parts(app: &App) -> Option<Vec<SurveyPart>> {
    let sky = app.session.scene()?.sky.as_ref()?;
    Some(
        sky.parts
            .iter()
            .map(|p| SurveyPart { shader: p.shader.clone(), directions: Vec::new(), colour: [0.5; 3], coverage: 0.0, drawn: Vec::new() })
            .collect(),
    )
}

/// Picks preset `name` for the map: the 3D sky, kept in the draft with the
/// pick (saved as `"sky": {"preset"}`). What the preset draws is part of
/// the level: the art its bodies wear (the donor sky it was read from) and
/// its far models are copied from the user's installed maps into the map's
/// package as take patches, or the pick is refused with the reason and
/// nothing is written (`App::acquire_copy`). The picker needs no local
/// survey: when the level's sky holds the art, the bodies are resolved
/// against it ([`survey`]) and kept in the draft as the dials to tune; when
/// it does not (or is not read yet) the draft keeps none, and the bodies are
/// placed from the copied sky when the level loads. One undo step.
pub fn choose_preset(app: &mut App, name: &str) -> Result<String, String> {
    use super::patch_store::sky_acquire::{Art, art_of};
    env::ensure(app)?;
    let map = open_map(app)?;
    let found = presets(app)?;
    let (listed, own) = level_light::sky_preset_package::pick_for(&found, &map, Some(name))?.ok_or_else(|| format!("no sky preset {name:?}"))?;
    let have = held_parts(app);
    // The preset is part of the level: refused with the reason when a source
    // cannot be found (or is unsupported), else its tags are brought into
    // the open map with their dependency closure.
    let brought = app
        .acquire_copy(&listed.preset, &map, own, have.as_deref())
        .map_err(|why| format!("preset {:?} is refused: {why}", listed.preset.label))?;
    let deferred = !matches!(art_of(&listed.preset, have.as_deref(), own), Art::Held);
    let (bodies, mut said) = if deferred {
        (Vec::new(), vec!["bodies placed from the copied sky when the level loads".to_owned()])
    } else {
        let parts = survey_parts(app)?;
        let (bodies, said) = listed.preset.resolve(&parts, own);
        if bodies.is_empty() && listed.preset.far.is_empty() {
            return Err(format!("preset {:?} draws no body on this level ({})", listed.preset.label, said.join("; ")));
        }
        (bodies, said)
    };
    let name = listed.name.clone();
    edit(app, |d| {
        d.sky = SkyChoice::Threed;
        d.preset = Some(name);
        d.bodies = bodies;
    });
    said.extend(brought.into_iter().map(|b| format!("copied: {b}")));
    Ok(format!("3D sky, preset {:?}: {}", listed.preset.label, said.join(", ")))
}

/// Before the environment is saved: a draft whose preset needs sources the
/// map lacks is refused with the reason when one is missing or unsupported,
/// and the tags are brought into the map when it lacks them
/// (`App::acquire_copy`).
pub fn acquire_for_save(app: &mut App) -> Result<(), String> {
    let Some(name) = app.pairing.environment.draft.preset.clone() else { return Ok(()) };
    let map = open_map(app)?;
    let found = presets(app)?;
    let Some((listed, own)) = level_light::sky_preset_package::pick_for(&found, &map, Some(name.as_str()))? else { return Ok(()) };
    let have = held_parts(app);
    app.acquire_copy(&listed.preset, &map, own, have.as_deref()).map(|_| ()).map_err(|why| format!("preset {:?} is refused: {why}", listed.preset.label))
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
    edit(app, |d| d.bodies[index] = body);
    Ok(())
}

/// One draft edit: noted for Cmd+Z, then put in force.
fn edit(app: &mut App, change: impl FnOnce(&mut env::EnvDoc)) {
    super::environment_undo::note_draft(app);
    change(&mut app.pairing.environment.draft);
    put(&app.pairing.environment.draft);
}

/// A saved ring whose width is more than this times the painted band's is
/// from the survey that read the width off the sky's cards (about twice the
/// painted band), before the drawn-width fit (`sky3d::ring_of_drawn`).
const STALE_WIDTH: f32 = 1.3;

/// Whether `saved` is a ring of the card-based survey: the same painted part
/// as `fresh`'s ring and far wider than the drawn band.
pub fn ring_is_stale(saved: &Body, fresh: &Body) -> bool {
    saved.kind == sky3d::BodyKind::Ring
        && fresh.kind == sky3d::BodyKind::Ring
        && saved.source.is_some()
        && saved.source == fresh.source
        && saved.size > fresh.size * STALE_WIDTH
}

/// A saved environment whose ring predates the drawn-width fit is read
/// again, its width (and nothing else a hand moved) taking the survey's.
/// Once the level's sky is there to read; `Some(what was said)` when a ring
/// changed, `Err` while there is no sky to read. The change is one undo step, live at once.
pub fn refit_stale(app: &mut App) -> Result<Option<String>, String> {
    if app.pairing.environment.draft.sky != SkyChoice::Threed || app.pairing.environment.draft.bodies.is_empty() {
        return Ok(None);
    }
    let (fresh, _) = survey(app)?;
    let mut widths = Vec::new();
    for (i, saved) in app.pairing.environment.draft.bodies.iter().enumerate() {
        if let Some(f) = fresh.iter().find(|f| ring_is_stale(saved, f)) {
            widths.push((i, f.size));
        }
    }
    if widths.is_empty() {
        return Ok(None);
    }
    edit(app, |d| {
        for (i, w) in &widths {
            d.bodies[*i].size = *w;
        }
    });
    Ok(Some(format!("3D sky: the saved ring was read from the sky's cards, twice the painted band; its width is refitted to the drawn band ({} ring)", widths.len())))
}

/// The package's presets for the Sky section's picker: each `name`, its
/// `label`, whether it is the open level's own sky (`own`) and the body
/// kinds it holds. Empty when the package does not read.
fn preset_list(app: &App) -> Value {
    let (Ok(found), Ok(map)) = (presets(app), open_map(app)) else { return json!([]) };
    // Reachable before the level's sky is read: with no parts read the art is
    // unknown and only what the Index and the preset say refuses a row.
    let have = held_parts(app);
    let list: Vec<Value> = found
        .items
        .iter()
        .map(|l| {
            let kinds: Vec<&str> = l.preset.bodies.iter().map(|b| b.kind.as_str()).collect();
            let own = level_light::sky_light_package::takes(&l.maps, &map);
            json!({"name": l.name, "label": l.preset.label, "own": own, "bodies": kinds, "refused": app.acquire_refusal(&l.preset, own, have.as_deref())})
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

    fn ring(size: f32, source: Option<&str>) -> Body {
        Body { size, source: source.map(str::to_owned), ..Body::of(BodyKind::Ring) }
    }

    #[test]
    fn a_ring_twice_the_drawn_band_is_stale_and_one_near_it_or_by_hand_is_not() {
        let fresh = ring(4.0, Some("coag_ring"));
        assert!(ring_is_stale(&ring(8.0, Some("coag_ring")), &fresh), "the card-based width");
        assert!(!ring_is_stale(&ring(4.4, Some("coag_ring")), &fresh), "within the fit");
        assert!(!ring_is_stale(&ring(8.0, Some("other")), &fresh), "another part");
        assert!(!ring_is_stale(&ring(8.0, None), &fresh), "placed by hand");
        assert!(!ring_is_stale(&Body::of(BodyKind::Planet), &fresh));
    }
}
