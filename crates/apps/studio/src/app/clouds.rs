//! The map's cloud layer as Studio edits it (docs/apps/studio/light-lens.md,
//! "Clouds"): its fields set over the layer's own by the game's
//! `clouds.<field>` names (`coverage`, the cloud cover, first), kept in
//! the environment's draft (`EnvState::draft.clouds`), sent live to a
//! paired game while a control drags, undone a gesture at a time, and
//! saved per map through one seam, [`CloudStore`], picked by [`store`].
//!
//! The store in use keeps the fields in the map's environment file
//! (`sky_light::environment`, `clouds`), which the game reads at a map
//! load. The cloud layer becomes a tag (a cloud tag group the map's sky
//! references); its store takes this one's place here and in [`store`]
//! alone, writing the fields through the tag edit path (field writes,
//! undo, map or all-maps scope, package patches). Nothing here writes
//! `content/sky/*.clouds.yaml`.
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::app::App;
use crate::app::environment::{self as env, Sent};

/// The cloud field that is the cover: the share of the sky that is cloud,
/// 0 clear to 1 overcast.
pub const COVERAGE: &str = sky_light::environment::COVERAGE;

/// The game's parameter of a cloud field.
pub fn param_of(field: &str) -> String {
    format!("clouds.{field}")
}

/// Every read and write of a map's cloud fields. What a tag store needs
/// from the cloud tag: a field a `sky_clouds::FIELDS` name (or a map from
/// those names to its own), each a real; the map's tag found from the
/// map's sky; a write that leaves the fields it is not given alone.
pub trait CloudStore {
    /// The fields the map sets over its layer; empty when none.
    fn load(&self, map: &str) -> Result<BTreeMap<String, f32>, String>;
    /// Keeps `fields` as the map's (an empty map: the layer's own).
    fn save(&self, map: &str, fields: &BTreeMap<String, f32>) -> Result<(), String>;
    /// Where the map's cloud fields live, for the panel and `env.get`.
    fn place(&self, map: &str) -> String;
}

/// The fields in the map's environment file under the data root, beside
/// its time of day.
pub struct EnvFileClouds {
    pub root: PathBuf,
}

impl CloudStore for EnvFileClouds {
    fn load(&self, map: &str) -> Result<BTreeMap<String, f32>, String> {
        sky_light::environment::load(&self.root, map).map(|d| d.map(|d| d.clouds).unwrap_or_default())
    }

    fn save(&self, map: &str, fields: &BTreeMap<String, f32>) -> Result<(), String> {
        let doc = sky_light::environment::load(&self.root, map)?.unwrap_or_default();
        sky_light::environment::save(&self.root, map, &sky_light::environment::EnvDoc { clouds: fields.clone(), ..doc })
    }

    fn place(&self, map: &str) -> String {
        sky_light::environment::path(&self.root, map).display().to_string()
    }
}

/// The store in use.
pub fn store(app: &App) -> Box<dyn CloudStore> {
    Box::new(EnvFileClouds { root: app.data_root() })
}

/// Sets cloud field `field` over the layer's (`None`: the layer's own) in
/// the draft, and on a paired game at once (one param a frame: the
/// engine keeps the newest ask of a name). `begin` starts an undo step: a
/// drag passes it on its first frame only, so the drag undoes whole.
/// Refused for a value out of the field's range where one is known
/// (`coverage` 0 to 1).
pub fn set_field(app: &mut App, field: &str, value: Option<f32>, begin: bool) -> Result<Option<Sent>, String> {
    if let Some(v) = value {
        if !v.is_finite() {
            return Err(format!("clouds.{field} is a number"));
        }
        if field == COVERAGE && !(0.0..=1.0).contains(&v) {
            return Err("clouds.coverage is 0 (clear) to 1 (overcast)".into());
        }
    }
    env::ensure(app)?;
    let state = &mut app.pairing.environment;
    if begin {
        state.cloud_undo.push(state.draft.clouds.clone());
    }
    match value {
        Some(v) => state.draft.clouds.insert(field.to_owned(), v),
        None => state.draft.clouds.remove(field),
    };
    Ok(send(app, field, value))
}

/// The cloud cover, 0 clear to 1 overcast ([`set_field`] of `coverage`).
pub fn set_cover(app: &mut App, cover: Option<f32>, begin: bool) -> Result<Option<Sent>, String> {
    set_field(app, COVERAGE, cover, begin)
}

/// Puts one field on the paired game, if one is.
fn send(app: &mut App, field: &str, value: Option<f32>) -> Option<Sent> {
    app.pairing.published.as_ref()?;
    let mut sent = Sent::default();
    let name = param_of(field);
    app.pairing.engine.set_param(&name, value.map(f64::from));
    sent.params.push((name, value.map(f64::from)));
    Some(sent)
}

/// Takes back the last cloud edit (a whole drag), on the game too.
/// `false` when there is nothing to undo.
pub fn undo(app: &mut App) -> bool {
    let state = &mut app.pairing.environment;
    let Some(before) = state.cloud_undo.pop() else { return false };
    let now = std::mem::replace(&mut state.draft.clouds, before.clone());
    let changed: Vec<(String, Option<f32>)> = now
        .keys()
        .chain(before.keys())
        .filter(|k| now.get(*k) != before.get(*k))
        .map(|k| (k.clone(), before.get(k).copied()))
        .collect();
    for (field, v) in changed {
        send(app, &field, v);
    }
    true
}

/// Saves the draft's cloud fields for the map through [`store`].
pub fn save(app: &mut App) -> Result<String, String> {
    let map = env::ensure(app)?;
    let s = store(app);
    let fields = app.pairing.environment.draft.clouds.clone();
    s.save(&map, &fields)?;
    if let Some(saved) = &mut app.pairing.environment.saved {
        saved.clouds = fields;
    } else {
        app.pairing.environment.saved = Some(sky_light::environment::EnvDoc { clouds: fields, ..Default::default() });
    }
    Ok(s.place(&map))
}

/// One row of the inspector's Clouds panel (docs/apps/studio/light-lens.md,
/// "Sky, clouds and sun in the viewport"): a cloud field by its
/// `sky_clouds::FIELDS` name, the value shown, the control and its range.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub field: String,
    pub label: String,
    /// The draft's value when set, else the paired game's (the layer in
    /// force), else the layer's default; `None` while the game has not
    /// said.
    pub value: Option<f32>,
    /// Set over the layer in the draft: Reset puts the layer's back.
    pub set: bool,
    pub about: String,
    pub control: crate::play::look::Control,
}

/// Every cloud field, coverage first: the paired game's `clouds.*` params
/// in its order (`play::look::dials`, valued from the layer in force),
/// else every `sky_clouds::FIELDS` name with the layer's default and the
/// range `play::look` gives it. The draft's value wins either way.
pub fn fields(app: &App) -> Vec<Field> {
    use crate::play::look::{self, Group};
    let draft = &app.pairing.environment.draft.clouds;
    let from_game: Vec<Field> = look::dials(&app.pairing.engine)
        .into_iter()
        .filter(|d| d.group == Group::Clouds)
        .filter_map(|d| {
            let field = d.name.strip_prefix(crate::play::engine::CLOUDS_PREFIX)?.to_owned();
            let set = draft.get(&field).copied();
            Some(Field {
                value: set.or(d.value.map(|v| v as f32)),
                set: set.is_some(),
                label: d.label,
                about: d.about,
                control: d.control,
                field,
            })
        })
        .collect();
    let mut rows = if from_game.is_empty() {
        let layer = sky_clouds::SkyClouds::default();
        sky_clouds::FIELDS
            .iter()
            .map(|(field, about)| {
                let set = draft.get(*field).copied();
                let value = set.or_else(|| layer.field(field));
                let param = param_of(field);
                Field {
                    field: (*field).to_owned(),
                    label: look::label_of(&param, Group::Clouds),
                    value,
                    set: set.is_some(),
                    about: (*about).to_owned(),
                    control: look::control_of(&param, &serde_json::Value::Null, value.map(f64::from)),
                }
            })
            .collect()
    } else {
        from_game
    };
    rows.sort_by_key(|r| r.field != COVERAGE);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_store_keeps_the_fields_beside_the_time_of_day() {
        let root = std::env::temp_dir().join(format!("studio-clouds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let s = EnvFileClouds { root: root.clone() };
        assert!(s.load("ascension").unwrap().is_empty());
        let timed = sky_light::environment::EnvDoc { hour: Some(18.0), ..Default::default() };
        sky_light::environment::save(&root, "ascension", &timed).unwrap();
        let fields = BTreeMap::from([(COVERAGE.to_owned(), 0.75), ("wind.x".to_owned(), 4.0)]);
        s.save("ascension", &fields).unwrap();
        assert_eq!(s.load("ascension").unwrap(), fields);
        let doc = sky_light::environment::load(&root, "ascension").unwrap().unwrap();
        assert_eq!((doc.hour, doc.cloud_cover()), (Some(18.0), Some(0.75)), "the time of day stays");
        assert!(s.place("ascension").ends_with("ascension.json"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn with_no_game_the_panel_lists_every_field_coverage_first_with_the_layers_defaults() {
        let mut app = App::new();
        app.pairing.environment.draft.clouds.insert("wind.x".to_owned(), 7.5);
        let rows = fields(&app);
        assert_eq!(rows.len(), sky_clouds::FIELDS.len());
        assert_eq!(rows[0].field, COVERAGE, "coverage first");
        let wind = rows.iter().find(|r| r.field == "wind.x").unwrap();
        assert_eq!((wind.value, wind.set, wind.label.as_str()), (Some(7.5), true, "Wind x"), "the draft's value wins");
        let cover = &rows[0];
        assert!(!cover.set);
        assert_eq!(cover.value, sky_clouds::SkyClouds::default().field(COVERAGE));
        assert!(
            matches!(cover.control, crate::play::look::Control::Slider { min, max } if min == 0.0 && max == 1.0),
            "{:?}",
            cover.control
        );
    }
}
