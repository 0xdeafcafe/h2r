//! One resolved 3D sky from one selection (docs/engine/native-render/notes/
//! 2026-12-07-3d-sky.md, "One resolved sky"): the pick, the owner's edits
//! and the loaded sky's parts become the bodies and the air in a single
//! place, whoever asks.
//!
//! | Entry point | Calls |
//! |---|---|
//! | A map load in the game (`sky_light_package`) | [`plan`], then `Plan::resolve` as the sky's parts arrive (`native_render::sky_paint`) |
//! | Studio's first toggle, a pick, Reset, load, save and its preview | the same [`plan`] and `Plan::resolve` on the open level's survey |
//! | The pair's message and `render.environment` | the bodies Studio resolved, or the same selection resolved on the game's sky |
//!
//! The pick is persisted apart from the edits (`sky_light::environment::
//! EnvDoc`); a plan is made fresh from them, so a file reads as the same sky
//! through every one of those. [`validate`] is the one strict check of a
//! document in its resolved state, held at a save, a load and the game's API.
use std::path::Path;

use sky_light::environment::{EnvDoc, SkyChoice};
use sky_light::preset::{Resolution, SkyPreset};
use sky_light::selection::BodyEdit;
use sky_light::sky3d::SurveyPart;

use crate::sky_preset_package::{self as package, Hand, Presets};

/// What a selection resolves from: the preset (the pick, else the map's own),
/// whether the map is one the preset names, and the edits over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The preset's file name.
    pub name: String,
    pub label: String,
    pub preset: SkyPreset,
    /// The map's own sky is the preset's (`SkyPreset::resolve_all`'s `own`).
    pub own: bool,
    /// The preset was picked, not only the map's default. A map's own default
    /// leaves the frame as it was before presets: it sets no air.
    pub explicit: bool,
    pub edits: Vec<BodyEdit>,
}

/// The plan for `pick` (else `map`'s own preset) with `edits` over it. `None`
/// when no preset takes the map and none is picked; `Err` for a pick the
/// package lacks or one that cannot be drawn (`SkyPreset::support`).
pub fn plan(presets: &Presets, map: &str, pick: Option<&str>, edits: &[BodyEdit]) -> Result<Option<Plan>, String> {
    plan_at(presets, map, package::At::default(), pick, edits)
}

/// [`plan`] for a level at `at`: the map's own preset is the one that takes
/// its game and sky slot, not the bare name.
pub fn plan_at(presets: &Presets, map: &str, at: package::At<'_>, pick: Option<&str>, edits: &[BodyEdit]) -> Result<Option<Plan>, String> {
    let Some((listed, own)) = package::pick_at(presets, map, at, pick)? else { return Ok(None) };
    if pick.is_some() {
        listed.preset.support().map_err(|why| format!("preset {:?} is unavailable: {why}", listed.preset.label))?;
    }
    Ok(Some(Plan {
        name: listed.name.clone(),
        label: listed.preset.label.clone(),
        preset: listed.preset.clone(),
        own,
        explicit: pick.is_some(),
        edits: edits.to_vec(),
    }))
}

impl Plan {
    /// The bodies for the loaded sky's survey `parts`: the preset resolved,
    /// then the edits, with what failed and what was said.
    pub fn resolve(&self, parts: &[SurveyPart]) -> Resolution {
        self.preset.resolve_with_edits(parts, self.own, &self.edits)
    }

    /// The layers and the air to put in force, read from the package at
    /// `dir`: only for a preset picked, so a map's own default draws the
    /// frame it drew before presets.
    pub fn hand(&self, dir: &Path) -> Option<(Hand, bool)> {
        self.explicit.then(|| (package::hand(&self.preset, dir), self.own))
    }
}

/// The strict check of `doc` for `map` in its resolved state: the file's own
/// fields ([`EnvDoc::check`]), and under the 3D sky a sky that can be
/// drawn: bodies of its own, or a preset (the pick, else the map's own) the
/// package holds and the renderer can show. The original sky keeps any pick
/// as it is. Studio's save, the game's API and a map load ask this alone.
pub fn validate(presets: &Presets, map: &str, doc: &EnvDoc) -> Result<(), String> {
    doc.check()?;
    if doc.sky != SkyChoice::Threed || !doc.resolved {
        return if doc.sky == SkyChoice::Threed && doc.bodies.is_empty() {
            Err("the 3D sky has no body to draw and no preset: pick a preset, or read the bodies from the level's sky".to_owned())
        } else {
            Ok(())
        };
    }
    match plan(presets, map, doc.preset.as_deref(), &doc.edits)? {
        Some(_) => Ok(()),
        None => Err("the 3D sky has no body to draw: no preset is picked and none is this map's own: pick one".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::selection::BodyKey;
    use sky_light::sky3d::{self, Body, BodyKind};

    fn presets() -> Presets {
        let d = std::env::temp_dir().join(format!("h2-sky-selection-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("tags")).unwrap();
        std::fs::write(
            d.join(content::package::MANIFEST_FILE),
            "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n\
             [[item]]\nkind = \"sky-preset\"\nsource = \"tags/delta_halo.skyp.yaml\"\nmaps = [\"coagulation\"]\n\n\
             [[item]]\nkind = \"sky-preset\"\nsource = \"tags/flat_only.skyp.yaml\"\nmaps = []\n",
        )
        .unwrap();
        std::fs::write(
            d.join("tags/delta_halo.skyp.yaml"),
            "format: 1\nlabel: Delta Halo\nbodies:\n  - kind: planet\n    art: {shader: 'a\\shaders\\coag_moon'}\n  - kind: moon\n    art: {shader: 'a\\shaders\\coag_moon2'}\natmosphere: {mie: 2.0}\n",
        )
        .unwrap();
        std::fs::write(d.join("tags/flat_only.skyp.yaml"), "format: 1\nlabel: Flat\nlayers: {backdrop: {shader: s, flat: true}}\n").unwrap();
        let p = package::load_dir(&d);
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(p.problems, Vec::<String>::new());
        p
    }

    fn part(shader: &str, yaw: f32, pitch: f32, h: f32) -> SurveyPart {
        let dir = |yaw: f32, pitch: f32| {
            let (y, p) = (yaw.to_radians(), pitch.to_radians());
            [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
        };
        let directions = [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(a, b)| dir(yaw + a / pitch.to_radians().cos(), pitch + b)).to_vec();
        SurveyPart { shader: shader.into(), directions, colour: [0.6; 3], coverage: 0.785, drawn: Vec::new(), bitmap: None }
    }

    fn sky() -> Vec<SurveyPart> {
        vec![part(r"a\shaders\coag_moon", 200.0, 15.0, 10.0), part(r"a\shaders\coag_moon2", 150.0, 40.0, 2.0)]
    }

    /// The same document is the same sky through the game's map load, a Studio
    /// load, the API's and the pair: the plan from the doc's selection and the
    /// one resolution. A pick with no edit, and one dial changed.
    #[test]
    fn one_file_is_one_sky_through_every_entry_point() {
        let presets = presets();
        let moon = Body { source: Some(r"a\shaders\coag_moon2".into()), ..Body::of(BodyKind::Moon) };
        let text = |edits: &str| format!(r#"{{"sky": {{"choice": "3d", "preset": "delta_halo"}}, "edits": {edits}}}"#);
        let plain = EnvDoc::parse(&text("[]")).unwrap();
        let tuned = EnvDoc::parse(&text(&format!(r#"[{{"kind": "moon", "source": {:?}, "yaw": 77.0}}]"#, moon.source.clone().unwrap()))).unwrap();
        for (doc, yaw) in [(&plain, None), (&tuned, Some(77.0))] {
            // The game's map load: start -> plan -> resolve as the parts arrive.
            let start = doc.start();
            let game = plan(&presets, "coagulation", start.preset.as_deref(), &start.edits).unwrap().unwrap().resolve(&sky());
            // Studio's load of the same file, and the pair's message (the bodies it resolved).
            let studio = EnvDoc::parse(&doc.to_text()).unwrap();
            let studio = plan(&presets, "coagulation", studio.preset.as_deref(), &studio.edits).unwrap().unwrap().resolve(&sky());
            // The agent's `render.environment {preset, edits}`: the selection the API reads.
            let api = EnvDoc::from_json(&serde_json::json!({"sky": {"preset": "delta_halo"}, "edits": doc.json().get("edits").cloned().unwrap_or(serde_json::json!([]))})).unwrap();
            let api = plan(&presets, "coagulation", api.preset.as_deref(), &api.edits).unwrap().unwrap().resolve(&sky());
            assert_eq!(game, studio);
            assert_eq!(game, api);
            assert!(game.complete(), "{game:?}");
            assert_eq!(game.bodies.len(), 2);
            assert_eq!(game.bodies[1].kind, BodyKind::Moon);
            assert_eq!(yaw.map(|y| game.bodies[1].yaw == y), yaw.map(|_| true));
            // The sky as a whole still holds.
            sky3d::check(&game.bodies).unwrap();
        }
        let key = BodyKey::of(&moon);
        assert_eq!(tuned.edits[0].key, key);
    }

    /// A pick of another preset keeps the edits whose bodies it holds and
    /// leaves the others in the file, unapplied and said.
    #[test]
    fn edits_follow_the_body_across_a_pick() {
        let presets = presets();
        let edit = BodyEdit::new(
            BodyKey { kind: BodyKind::Moon, source: Some(r"a\shaders\gone".into()) },
            serde_json::from_value(serde_json::json!({"yaw": 5.0})).unwrap(),
        );
        let r = plan(&presets, "coagulation", Some("delta_halo"), &[edit]).unwrap().unwrap().resolve(&sky());
        assert!(r.complete() && r.bodies[1].yaw != 5.0 && r.notes.iter().any(|n| n.contains("left")), "{r:?}");
    }

    /// Only a picked preset sets the air: a map's own default is the frame it
    /// drew before presets. A preset nothing of which draws is refused at the
    /// pick, with the reason.
    #[test]
    fn only_a_pick_sets_the_air_and_an_unavailable_preset_is_refused() {
        let presets = presets();
        let dir = std::path::Path::new("/nonexistent");
        let own = plan(&presets, "coagulation", None, &[]).unwrap().unwrap();
        assert!(own.own && own.hand(dir).is_none());
        let picked = plan(&presets, "coagulation", Some("delta_halo"), &[]).unwrap().unwrap();
        let (hand, _) = picked.hand(dir).expect("a pick sets the air");
        assert_eq!(hand.dials.mie, Some(2.0));
        let why = plan(&presets, "coagulation", Some("flat_only"), &[]).unwrap_err();
        assert!(why.contains("unavailable") && why.contains("flat"), "{why}");
        assert!(plan(&presets, "coagulation", Some("nope"), &[]).is_err());
        assert_eq!(plan(&presets, "ascension", None, &[]), Ok(None));
    }

    /// The one validator: a 3D sky must be drawable, in every resolved state.
    #[test]
    fn the_validator_holds_a_3d_sky_to_something_drawable() {
        let presets = presets();
        let ok = |text: &str, map: &str| validate(&presets, map, &EnvDoc::parse(text).unwrap());
        assert!(ok(r#"{"sky": {"preset": "delta_halo"}}"#, "ascension").is_ok(), "a pick on any map");
        assert!(ok(r#"{"sky": "3d"}"#, "coagulation").is_ok(), "the map's own preset");
        assert!(ok(r#"{"sky": "3d"}"#, "ascension").is_err(), "no preset, no bodies");
        assert!(ok(r#"{"sky": "3d", "bodies": [{"kind": "ring"}]}"#, "ascension").is_ok(), "bodies of its own");
        assert!(ok(r#"{"sky": {"preset": "nope"}}"#, "coagulation").is_err(), "a pick the package lacks");
        assert!(ok(r#"{"sky": {"preset": "flat_only"}}"#, "coagulation").is_err(), "a preset nothing of which draws");
        assert!(ok(r#"{"sky": "original"}"#, "ascension").is_ok());
        assert!(ok(r#"{"sky": {"choice": "original", "preset": "nope"}}"#, "ascension").is_ok(), "the original sky keeps a pick as it is");
    }
}
