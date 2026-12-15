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
use super::environment_undo::DraftEdit;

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
            SurveyPart { shader: p.shader.clone(), directions: p.directions.clone(), colour, coverage, drawn, bitmap: p.bitmap.clone() }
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
/// (`day_cycle::set_sky_3d`) and the bodies (`sky_bodies::set_bodies`). A
/// sky the host has not resolved yet (a saved pick whose bodies
/// [`materialize`] has not made: no level survey yet) leaves the bodies in
/// force as the map's load put them, never clearing what it resolved.
pub fn put(doc: &env::EnvDoc) {
    let on = doc.sky == SkyChoice::Threed;
    if native_render::day_cycle::sky_3d() != on {
        native_render::day_cycle::set_sky_3d(on);
    }
    if on && doc.resolved && doc.bodies.is_empty() {
        return;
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

/// The preset's air (its atmosphere dials over the map's look, its eye, its
/// cloud layer) for the draft, when the 3D sky is on and a preset is picked:
/// the one overlay over the base look. Under the original sky, or with no
/// pick, there is none, and the base look is back with no reload.
fn air_of(app: &App) -> Option<(level_light::sky_preset_package::Hand, bool)> {
    let d = &app.pairing.environment.draft;
    if d.sky != SkyChoice::Threed || !d.resolved {
        return None;
    }
    let pick = d.preset.as_deref()?;
    let lib = super::sky_library::read(app).ok()?;
    let map = open_map(app).ok()?;
    level_light::sky_selection::plan(&lib.presets, &map, Some(pick), &d.edits).ok()??.hand(&lib.dir)
}

/// What the air was last put as: the pick, none for no overlay.
static AIR: std::sync::Mutex<Option<Option<String>>> = std::sync::Mutex::new(None);

/// Puts the draft's air in force when it changed (the pick, or the sky
/// choice that switches it on and off). A frame's call: it reads the disk
/// only then.
pub fn sync_air(app: &App) {
    let d = &app.pairing.environment.draft;
    let now = (d.sky == SkyChoice::Threed && d.resolved).then(|| d.preset.clone()).flatten();
    let mut last = AIR.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref() == Some(&now) {
        return;
    }
    level_light::sky_preset_package::apply(air_of(app));
    *last = Some(now);
}

/// The selection `pick` (else the map's own preset) with `edits`, resolved on
/// the open level's sky by the one resolution every entry point ends in
/// (`level_light::sky_selection`).
struct Selected {
    plan: level_light::sky_selection::Plan,
    resolution: sky_light::preset::Resolution,
}

fn resolve_selection(app: &App, pick: Option<&str>, edits: &[sky_light::selection::BodyEdit]) -> Result<Selected, String> {
    let map = open_map(app)?;
    let found = presets(app)?;
    let plan = level_light::sky_selection::plan(&found, &map, pick, edits)?
        .ok_or_else(|| "this level has no sky preset of its own: pick one".to_owned())?;
    let parts = survey_parts(app)?;
    let resolution = plan.resolve(&parts);
    Ok(Selected { plan, resolution })
}

impl Selected {
    /// A pick commits only when every part the preset requires is in the
    /// level's sky: a partial sky is a refusal with what is missing, never a
    /// success.
    fn whole(&self) -> Result<(), String> {
        if !self.resolution.complete() {
            return Err(format!(
                "preset {:?} needs parts this level's sky does not hold: {}",
                self.plan.label,
                self.resolution.failures.join("; ")
            ));
        }
        Ok(())
    }
}

/// What the first toggle to the 3D sky gives a map that was never given one:
/// the map's own preset resolved whole (the same resolution a pick and a
/// reload use), else the level's own sky read by the survey.
struct First {
    resolved: bool,
    bodies: Vec<Body>,
    said: String,
}

fn first_sky(app: &App) -> Result<First, String> {
    let why = match resolve_selection(app, None, &[]) {
        Ok(sel) if sel.resolution.complete() && !sel.resolution.bodies.is_empty() => {
            return Ok(First { resolved: true, bodies: sel.resolution.bodies, said: format!("3D sky, preset {:?}: {}", sel.plan.label, sel.resolution.notes.join(", ")) });
        }
        Ok(sel) => format!("preset {:?} is not whole on this sky: {}", sel.plan.label, sel.resolution.said().join("; ")),
        Err(why) => why,
    };
    let (read, notes) = survey(app)?;
    if read.is_empty() {
        return Err(format!("this level's sky has no ring, planet or moon to rebuild ({}; {why})", notes.join("; ")));
    }
    Ok(First { resolved: false, bodies: read, said: format!("3D sky from the level's sky: {}", notes.join(", ")) })
}

/// Chooses the map's sky. The 3D sky's first choice on a map is the map's
/// own preset resolved ([`first_sky`]), else the level's sky read by the
/// survey; a map whose sky has neither is refused, its original sky kept.
/// Back to the original keeps the sky for the next time and takes the
/// preset's air off. One undo step.
pub fn choose(app: &mut App, choice: SkyChoice) -> Result<String, String> {
    env::ensure(app)?;
    match choice {
        SkyChoice::Original => {
            edit(app, DraftEdit::Choice, |d| d.sky = SkyChoice::Original);
            sync_air(app);
            Ok("Original sky: the level's sky as painted".to_owned())
        }
        SkyChoice::Threed => {
            // A saved pick whose bodies were not made yet is made now.
            let _ = materialize(app);
            let d = &app.pairing.environment.draft;
            let never = !d.resolved && d.bodies.is_empty() && d.preset.is_none();
            let first = if never { Some(first_sky(app)?) } else { None };
            let said = first.as_ref().map_or_else(|| "3D sky".to_owned(), |f| f.said.clone());
            edit(app, DraftEdit::Choice, |d| {
                d.sky = SkyChoice::Threed;
                if let Some(f) = first {
                    d.resolved = f.resolved;
                    d.bodies = f.bodies;
                }
            });
            sync_air(app);
            Ok(said)
        }
    }
}

/// Makes the draft's bodies from its selection when they are not made (a
/// file saved as a pick and edits, read before the level's sky was): the
/// same resolution as a map load's. The bodies are a view of the selection,
/// not an edit: no undo step. `Err` says what the sky lacks; the bodies it
/// could place are in force.
pub fn materialize(app: &mut App) -> Result<(), String> {
    let d = &app.pairing.environment.draft;
    if !d.resolved || !d.bodies.is_empty() {
        return Ok(());
    }
    let (pick, edits) = (d.preset.clone(), d.edits.clone());
    let selected = resolve_selection(app, pick.as_deref(), &edits)?;
    let whole = selected.whole();
    app.pairing.environment.draft.bodies = selected.resolution.bodies;
    put(&app.pairing.environment.draft);
    sync_air(app);
    whole
}

/// The sky presets as Studio reads them: the `content/sky` package's (the
/// package the paired game read, else the checkout's), a local `sky-*`
/// package's over a shipped one of its name, and a draft held in the
/// library over either (`app::sky_library::read`).
pub fn presets(app: &App) -> Result<level_light::sky_preset_package::Presets, String> {
    super::sky_library::read(app).map(|lib| lib.presets)
}

/// What [`rewear`] did: whether the bodies were placed again, and what was
/// said.
#[derive(Clone, Debug, PartialEq)]
pub struct Rewear {
    pub bodies: bool,
    pub said: Vec<String>,
}

/// Puts preset `name` in force again after its source changed (a library
/// draft set, reverted or saved, `app::sky_library`), when the sky wears
/// it: the bodies resolved again with the owner's edits over them, by the
/// one resolution a pick and a load use, and the air put again. The pick
/// and the edits stay; no undo step (the bodies are a view of the pick, as
/// in [`materialize`]). A resolution that is not whole leaves the bodies as
/// they were and says why. `None` when the sky does not wear `name`.
pub fn rewear(app: &mut App, name: &str) -> Option<Rewear> {
    if super::sky_library::worn(app).as_deref() != Some(name) {
        return None;
    }
    let d = &app.pairing.environment.draft;
    let (pick, edits) = (d.preset.clone(), d.edits.clone());
    let mut out = Rewear { bodies: false, said: Vec::new() };
    match resolve_selection(app, pick.as_deref(), &edits) {
        Ok(sel) if sel.resolution.complete() => {
            app.pairing.environment.draft.bodies = sel.resolution.bodies;
            put(&app.pairing.environment.draft);
            out.bodies = true;
            out.said = sel.resolution.notes;
        }
        Ok(sel) => out.said.push(format!("the bodies stay as they were: {}", sel.resolution.failures.join("; "))),
        Err(why) => out.said.push(format!("the bodies stay as they were: {why}")),
    }
    *AIR.lock().unwrap_or_else(|e| e.into_inner()) = None;
    sync_air(app);
    Some(out)
}

/// The open level's bare name.
pub(super) fn open_map(app: &App) -> Result<String, String> {
    app.session.map_name().map(crate::play::look::bare).ok_or_else(|| "no level open".to_owned())
}

/// The shader names of the open level's sky model's parts, with nothing
/// read of their pictures: what a preset's art is checked against
/// ([`crate::app::patch_store::sky_acquire::art_of`]). `None` while the
/// level's sky is not read (no level scene, no sky model drawn): the picker
/// works then.
pub(super) fn held_parts(app: &App) -> Option<Vec<SurveyPart>> {
    let sky = app.session.scene()?.sky.as_ref()?;
    Some(
        sky.parts
            .iter()
            .map(|p| SurveyPart { shader: p.shader.clone(), directions: Vec::new(), colour: [0.5; 3], coverage: 0.0, drawn: Vec::new(), bitmap: p.bitmap.clone() })
            .collect(),
    )
}

/// Picks preset `name` for the map: the 3D sky, the pick kept apart from
/// the edits (saved as `"sky": {"preset"}` and `"edits"`). What the preset
/// draws is part of the level: the art its bodies wear (the donor sky it was
/// read from) and its far models are copied from the user's installed maps
/// into the map's package as take patches (`App::acquire_copy`). When the
/// level's sky holds the art, the preset is resolved against it by the one
/// resolution a reload uses ([`survey`]) and its bodies kept in the draft as
/// the dials to tune; when it does not (or is not read yet) the draft keeps
/// none, and the bodies are placed from the copied sky when the level loads.
/// Everything is checked before anything is written: a preset that cannot
/// be drawn, lacks a required part or whose source is missing is refused
/// with the reason and nothing changes. A pick clears the edits of the pick
/// before. One undo step; live at once.
pub fn choose_preset(app: &mut App, name: &str) -> Result<String, String> {
    use super::patch_store::sky_acquire::{Art, art_of};
    env::ensure(app)?;
    let map = open_map(app)?;
    let found = presets(app)?;
    let (listed, own) = level_light::sky_preset_package::pick_for(&found, &map, Some(name))?.ok_or_else(|| format!("no sky preset {name:?}"))?;
    let label = listed.preset.label.clone();
    let have = held_parts(app);
    let deferred = !matches!(art_of(&listed.preset, have.as_deref(), own), Art::Held);
    // Resolved (or, with the art still to copy, planned) before anything is
    // written, so a refusal changes nothing.
    let held = if deferred {
        level_light::sky_selection::plan(&found, &map, Some(name), &[])?;
        None
    } else {
        let selected = resolve_selection(app, Some(name), &[])?;
        selected.whole()?;
        Some(selected)
    };
    let brought = app.acquire_copy(&listed.preset, &map, own, have.as_deref()).map_err(|why| format!("preset {label:?} is refused: {why}"))?;
    let (picked, bodies, mut said) = match held {
        Some(Selected { plan, resolution }) => (plan.name, resolution.bodies, resolution.notes),
        None => (listed.name.clone(), Vec::new(), vec!["bodies placed from the copied sky when the level loads".to_owned()]),
    };
    edit(app, DraftEdit::Pick, |d| {
        d.sky = SkyChoice::Threed;
        d.preset = Some(picked);
        d.edits.clear();
        d.resolved = true;
        d.bodies = bodies;
    });
    sync_air(app);
    said.extend(brought.into_iter().map(|b| format!("copied: {b}")));
    Ok(format!("3D sky, preset {label:?}: {}", said.join(", ")))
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
/// one picked, else the level's own), every edit of a body gone. Nothing
/// else changes: the pick, the choice of sky. One undo step; live at once.
pub fn reset_to_preset(app: &mut App) -> Result<String, String> {
    env::ensure(app)?;
    let pick = app.pairing.environment.draft.preset.clone();
    if pick.is_none() && current_preset(app).is_none() {
        return Err("no preset picked and none is this level's own: pick one".to_owned());
    }
    let selected = resolve_selection(app, pick.as_deref(), &[])?;
    selected.whole()?;
    let said = selected.resolution.notes.join(", ");
    let bodies = selected.resolution.bodies;
    edit(app, DraftEdit::Reset, |d| {
        d.edits.clear();
        d.resolved = true;
        d.bodies = bodies;
    });
    Ok(format!("dials back to the preset: {said}"))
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

/// What the seeder made: the preset's YAML, what the survey said, the file
/// it was written to and whether that replaced one.
#[derive(Clone, Debug, PartialEq)]
pub struct Seeded {
    pub yaml: String,
    pub said: Vec<String>,
    pub written: Option<std::path::PathBuf>,
    pub replaced: bool,
}

/// The seeder: a preset written from the open level's sky (`SkyPreset::
/// from_survey`, each body fixed at what the survey reads), as the YAML of a
/// `tags/<name>.skyp.yaml` and what the survey said. The whole request is
/// checked before anything is written: a name and a label that parse back, a
/// sky that holds bodies, and the YAML read back as a preset. `write` puts it
/// in the package as `tags/<name>.skyp.yaml` beside the manifest (the item
/// that gives it maps is the author's), **create-only**: a file already
/// there is refused unless `replace` is set, and the write is atomic (the
/// file appears whole or not at all).
pub fn seed_preset(app: &App, name: &str, label: &str, write: bool, replace: bool) -> Result<Seeded, String> {
    if !sky_light::environment::valid_preset_name(name) {
        return Err(format!("a preset's name is lower case letters, digits and _, not {name:?}"));
    }
    if label.trim().is_empty() {
        return Err("a preset has a label: seed.label is not empty".to_owned());
    }
    if replace && !write {
        return Err("seed.replace says to overwrite a file: it goes with seed.write".to_owned());
    }
    let scene = app.session.scene().ok_or("no level open: a preset is read from the level's own sky")?;
    let seed = scene.sky.as_ref().map(|s| s.name.clone());
    let parts = survey_parts(app)?;
    let (preset, said) = sky_light::preset::SkyPreset::from_survey(label, seed.as_deref(), &parts);
    if preset.bodies.is_empty() {
        return Err(format!("this level's sky has no ring, planet or moon to seed from ({})", said.join("; ")));
    }
    let yaml = preset.to_yaml();
    sky_light::preset::SkyPreset::parse(&yaml).map_err(|why| format!("the seeded preset does not read back ({why}): nothing written"))?;
    if !write {
        return Ok(Seeded { yaml, said, written: None, replaced: false });
    }
    let dir = super::sky_tags::sky_dir(app).ok_or("no content/sky package to write to")?;
    let path = dir.join("tags").join(format!("{name}{}", sky_light::preset::SUFFIX));
    let exists = path.exists();
    if exists && !replace {
        return Err(format!("{} already exists: seed.replace overwrites it", path.display()));
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, &yaml).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let placed = if replace {
        std::fs::rename(&tmp, &path)
    } else {
        // Create-only and whole: the link fails if the name was taken since.
        let linked = std::fs::hard_link(&tmp, &path);
        let _ = std::fs::remove_file(&tmp);
        linked
    };
    placed.map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Seeded { yaml, said, written: Some(path), replaced: exists })
}

/// Reads the sky from the level again: the survey's bodies over the ones
/// edited. **The pick is cleared** with the edits (the sky is the level's own
/// reading again, not a preset's); to take the pick's bodies back and keep
/// the pick, use Reset to preset. One undo step.
pub fn resurvey(app: &mut App) -> Result<String, String> {
    env::ensure(app)?;
    let (bodies, said) = survey(app)?;
    if bodies.is_empty() {
        return Err(format!("this level's sky has no ring, planet or moon to rebuild ({})", said.join("; ")));
    }
    edit(app, DraftEdit::Read, |d| {
        d.preset = None;
        d.edits.clear();
        d.resolved = false;
        d.bodies = bodies;
    });
    sync_air(app);
    Ok(format!("read again from the level's sky (the pick cleared): {}", said.join(", ")))
}

/// The edit `fields` made to `body`, keyed by the body's identity: the
/// fields named, as the body now holds them (`distance_km` is the radius).
fn edit_of(body: &Body, fields: &Value) -> sky_light::selection::BodyEdit {
    let mut m = serde_json::Map::new();
    for k in fields.as_object().into_iter().flat_map(|o| o.keys()) {
        let (name, v) = match k.as_str() {
            "yaw" => ("yaw", json!(body.yaw)),
            "pitch" => ("pitch", json!(body.pitch)),
            "size" => ("size", json!(body.size)),
            "tilt" => ("tilt", json!(body.tilt)),
            "colour" => ("colour", json!(body.colour)),
            "radius_km" | "distance_km" => ("radius_km", json!(body.radius_km)),
            _ => continue,
        };
        m.insert(name.to_owned(), v);
    }
    sky_light::selection::BodyEdit::new(sky_light::selection::BodyKey::of(body), m)
}

/// `e` in `edits`: over the edit of the same body when there is one.
fn merge_edit(edits: &mut Vec<sky_light::selection::BodyEdit>, e: sky_light::selection::BodyEdit) {
    if e.fields.is_empty() {
        return;
    }
    match edits.iter_mut().find(|x| x.key == e.key) {
        Some(x) => x.fields.extend(e.fields),
        None => edits.push(e),
    }
}

/// Changes body `index`'s fields named in `fields` (`yaw`, `pitch`,
/// `size`, `distance_km`, `tilt`, `colour`), checked; live at once. A sky
/// that is a preset's records the change as an edit of that body, keyed by
/// the part it wears, over the preset. A run of changes to one control of
/// one body within the undo's merge time is one step (a drag); nothing else
/// joins.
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
    // larger sphere would swap the planet's and the moon's roles, so it is
    // refused, not drawn swapped.
    let mut bodies = app.pairing.environment.draft.bodies.clone();
    bodies[index] = body.clone();
    sky3d::check(&bodies)?;
    let record = app.pairing.environment.draft.resolved.then(|| edit_of(&body, fields));
    let mut names: Vec<&str> = fields.as_object().into_iter().flat_map(|o| o.keys().map(String::as_str)).filter(|k| *k != "index").collect();
    names.sort_unstable();
    edit(app, DraftEdit::Body { index, fields: names.join("+") }, |d| {
        d.bodies[index] = body;
        if let Some(e) = record {
            merge_edit(&mut d.edits, e);
        }
    });
    Ok(())
}

/// A request to `env.sky`, as far as it changes the sky: checked whole by
/// [`predict`] before any of it is done.
#[derive(Clone, Debug, Default)]
pub struct Request<'a> {
    pub choice: Option<SkyChoice>,
    pub resurvey: bool,
    pub preset: Option<&'a str>,
    /// A body's edit, `index` among its fields.
    pub body: Option<&'a Value>,
    pub save: bool,
}

/// The draft the request would leave, worked out without changing the draft,
/// the renderer or any file: every refusal a request could meet while being
/// done is met here first (ambiguous combinations, a pick that does not
/// resolve whole, a body edit out of range, a save the validator refuses).
pub fn predict(app: &App, req: &Request<'_>) -> Result<env::EnvDoc, String> {
    if req.preset.is_some() && req.resurvey {
        return Err("give a preset or resurvey, not both: a pick is the sky, and reading it again clears the pick".to_owned());
    }
    if req.choice == Some(SkyChoice::Original) && (req.preset.is_some() || req.resurvey) {
        return Err("choice original with a preset or resurvey: a pick or a read is the 3D sky".to_owned());
    }
    let mut d = app.pairing.environment.draft.clone();
    if req.resurvey {
        let (bodies, said) = survey(app)?;
        if bodies.is_empty() {
            return Err(format!("this level's sky has no ring, planet or moon to rebuild ({})", said.join("; ")));
        }
        (d.preset, d.resolved, d.bodies) = (None, false, bodies);
        d.edits.clear();
    }
    if let Some(name) = req.preset {
        // As [`choose_preset`] does it: refused when a source is missing;
        // resolved on the level's sky when it holds the art, else planned and
        // placed from the copied sky at load.
        use super::patch_store::sky_acquire::{Art, art_of};
        let (map, found) = (open_map(app)?, presets(app)?);
        let (listed, own) = level_light::sky_preset_package::pick_for(&found, &map, Some(name))?.ok_or_else(|| format!("no sky preset {name:?}"))?;
        let have = held_parts(app);
        if let Some(why) = app.acquire_refusal(&listed.preset, own, have.as_deref()) {
            return Err(format!("preset {:?} is refused: {why}", listed.preset.label));
        }
        if matches!(art_of(&listed.preset, have.as_deref(), own), Art::Held) {
            let selected = resolve_selection(app, Some(name), &[])?;
            selected.whole()?;
            d.preset = Some(selected.plan.name);
            (d.resolved, d.bodies) = (true, selected.resolution.bodies);
        } else {
            level_light::sky_selection::plan(&found, &map, Some(name), &[])?;
            d.preset = Some(listed.name.clone());
            (d.resolved, d.bodies) = (true, Vec::new());
        }
        d.edits.clear();
    }
    if let Some(c) = req.choice {
        d.sky = c;
        if c == SkyChoice::Threed && !d.resolved && d.bodies.is_empty() && d.preset.is_none() {
            let first = first_sky(app)?;
            (d.resolved, d.bodies) = (first.resolved, first.bodies);
        }
    }
    if req.preset.is_some() {
        d.sky = SkyChoice::Threed;
    }
    if let Some(b) = req.body {
        let index = b.get("index").and_then(Value::as_u64).ok_or("body.index is the body's place in sky.bodies")? as usize;
        let mut body = d.bodies.get(index).cloned().ok_or_else(|| format!("no body {index}: this sky has {}", d.bodies.len()))?;
        body.edit(b)?;
        let mut bodies = d.bodies.clone();
        bodies[index] = body.clone();
        sky3d::check(&bodies)?;
        let record = d.resolved.then(|| edit_of(&body, b));
        d.bodies[index] = body;
        if let Some(e) = record {
            merge_edit(&mut d.edits, e);
        }
    }
    if req.save {
        check_doc(app, &d)?;
    }
    Ok(d)
}

/// Whether `d` can be saved: the one strict validator
/// (`level_light::sky_selection::validate`) for a 3D sky that is not the
/// map's saved one. A map already saved with a sky that cannot be drawn
/// (an old file with no bodies on a map no preset takes) may still save an
/// unrelated time edit, and the old sky stays as it is until it is repaired
/// with a pick or a read.
fn check_doc(app: &App, d: &env::EnvDoc) -> Result<(), String> {
    let verdict = match (presets(app), open_map(app)) {
        (Ok(p), Ok(map)) => level_light::sky_selection::validate(&p, &map, d),
        _ if d.sky == SkyChoice::Threed && d.resolved => Err("the 3D sky is a preset's and no content/sky package reads: pick again or read the level's sky".to_owned()),
        _ => d.check(),
    };
    let Err(why) = verdict else { return Ok(()) };
    let unchanged = app.pairing.environment.saved.as_ref().is_some_and(|s| s.sky == d.sky && s.preset == d.preset && s.edits == d.edits && s.bodies == d.bodies && s.resolved == d.resolved);
    if unchanged && d.check().is_ok() { Ok(()) } else { Err(why) }
}

/// Whether the draft's sky can be saved ([`check_doc`]).
pub fn check_draft(app: &App) -> Result<(), String> {
    check_doc(app, &app.pairing.environment.draft)
}

/// One draft edit: noted for Cmd+Z as `kind`, then put in force.
fn edit(app: &mut App, kind: DraftEdit, change: impl FnOnce(&mut env::EnvDoc)) {
    super::environment_undo::note_draft_as(app, kind);
    change(&mut app.pairing.environment.draft);
    put(&app.pairing.environment.draft);
}

/// The package's presets for the Sky section's picker and `env.sky`: each
/// one's `name`, `label`, `about`, `seed` sky, picker `family`, whether it
/// is the open level's own sky (`own`), the `bodies` and `layers` it holds,
/// why it is `unavailable` (nothing of it can be drawn yet) and what is
/// `held` and not drawn, why a pick would be `refused`, and whether it is the
/// one the sky is on (`picked`). Empty when the package does not read.
fn preset_list(app: &App) -> Value {
    let (Ok(found), Ok(map)) = (presets(app), open_map(app)) else { return json!([]) };
    // Reachable before the level's sky is read: with no parts read the art is
    // unknown and only what the Index and the preset say refuses a row.
    let have = held_parts(app);
    let on = current_preset(app);
    let list: Vec<Value> = super::sky_presets::entries_of(&found, &map)
        .iter()
        .map(|e| {
            json!({
                "name": e.name, "label": e.label, "about": e.about, "seed": e.seed, "family": e.family.label(),
                "own": e.own, "bodies": e.bodies, "layers": e.layers, "picked": on.as_deref() == Some(e.name.as_str()),
                "refused": e.refused.clone().or_else(|| found.named(&e.name).and_then(|l| app.acquire_refusal(&l.preset, e.own, have.as_deref()))), "unavailable": e.unavailable, "held": e.held,
            })
        })
        .collect();
    Value::Array(list)
}

/// The sky as `env.get` and `env.sky` give it: the choice, the pick and the
/// edits apart, the bodies with their ranges, and whether it differs from
/// what is saved.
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
            // The distance range the slider has: pair-aware, so a moon stops
            // short of the planet's radius and the roles never swap.
            let dist = if b.kind.sphere() { sky3d::distance_range(&e.draft.bodies, i) } else { dist };
            let mut v = b.json();
            v["index"] = json!(i);
            v["ranges"] = json!({"size": size, "distance_km": dist, "radius_km": b.radius_range(), "tilt": tilt});
            v
        })
        .collect();
    let sky_of = |d: &env::EnvDoc| env::EnvDoc { sky: d.sky, preset: d.preset.clone(), edits: d.edits.clone(), resolved: d.resolved, bodies: d.bodies.clone(), ..Default::default() };
    let dirty = !saved.map(sky_of).unwrap_or_default().same_file(&sky_of(&e.draft));
    json!({
        "choice": e.draft.sky.name(),
        "preset": e.draft.preset,
        "edits": sky_light::selection::edits_json(&e.draft.edits),
        "resolved": e.draft.resolved,
        "presets": preset_list(app),
        "bodies": bodies,
        "dirty": dirty,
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
