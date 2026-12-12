//! The Sky section's preset picker (docs/apps/studio/light-lens.md, "Original
//! sky or 3D sky"; docs/engine/native-render/notes/2026-12-07-3d-sky.md,
//! "Presets"): every `sky-preset` item of the `content/sky` package as a row
//! of a grouped, searchable dialog (`ui::light_sky3d`). The rows and their
//! grouping and filtering are here, so the dialog and `env.sky`'s `presets`
//! answer alike; a pick is [`super::sky3d::choose_preset`].
use level_light::sky_preset_package::Presets;
use sky_light::preset::Family;
use sky_light::sky3d::BodyKind;

use super::App;

/// What the dialog keeps between frames.
#[derive(Clone, Debug, Default)]
pub struct Picker {
    /// The dialog is up.
    pub open: bool,
    /// The search box's text.
    pub query: String,
    /// The package's rows as [`open`] read them (why they did not read).
    pub rows: Option<Result<Vec<Entry>, String>>,
    /// The level the rows were read for.
    pub map: Option<String>,
    /// Which items of the package did not read, each with its reason: shown
    /// in the dialog, so a broken package is not "No preset matches".
    pub problems: Vec<String>,
    /// Why the last pick was refused: the dialog stays up, with the query,
    /// and says it.
    pub refusal: Option<String>,
}

/// The package's items that did not read.
fn problems_for(app: &App) -> Vec<String> {
    super::sky3d::presets(app).map(|p| p.problems).unwrap_or_default()
}

/// Reads the rows once, and again when the open level changes (a frame's
/// call: it reads the disk only then).
pub fn refresh(app: &mut App) {
    let map = super::sky3d::open_map(app).ok();
    let p = &app.pairing.environment.sky_picker;
    if p.rows.is_none() || p.map != map {
        let rows = rows_for(app);
        let problems = problems_for(app);
        let p = &mut app.pairing.environment.sky_picker;
        p.rows = Some(rows);
        p.problems = problems;
        p.map = map;
    }
}

/// The rows for the open level: the package read once, `Err` with the
/// reason when it or the level is not there.
pub fn rows_for(app: &App) -> Result<Vec<Entry>, String> {
    let found = super::sky3d::presets(app)?;
    let map = super::sky3d::open_map(app)?;
    let mut rows = entries_of(&found, &map);
    // Reachable before the level's sky is read: with no parts read only what
    // the Index and the preset say refuses a row.
    let have = super::sky3d::held_parts(app);
    for (row, listed) in rows.iter_mut().zip(&found.items) {
        row.refused = row.refused.take().or_else(|| app.acquire_refusal(&listed.preset, row.own, have.as_deref()));
    }
    Ok(rows)
}

/// The preset the draft's sky is on, from the rows already read (a frame's
/// call, no disk): the one picked, else the level's own (the last row that
/// is, as the package's resolver takes it).
pub fn current(app: &App) -> Option<&Entry> {
    let e = &app.pairing.environment;
    let rows = e.sky_picker.rows.as_ref()?.as_ref().ok()?;
    match &e.draft.preset {
        Some(name) => rows.iter().find(|r| &r.name == name),
        None => rows.iter().rev().find(|r| r.own),
    }
}

/// Opens the dialog with a fresh search and the package read again.
pub fn open(app: &mut App) {
    let rows = rows_for(app);
    let problems = problems_for(app);
    let map = super::sky3d::open_map(app).ok();
    let p = &mut app.pairing.environment.sky_picker;
    p.map = map;
    p.open = true;
    p.query.clear();
    p.rows = Some(rows);
    p.problems = problems;
    p.refusal = None;
}

/// One preset as a row of the dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The item's source name (`delta_halo`).
    pub name: String,
    /// The name the row shows.
    pub label: String,
    pub about: Option<String>,
    /// The retail sky the preset was seeded from.
    pub seed: Option<String>,
    pub family: Family,
    /// The open level's own sky is this preset's.
    pub own: bool,
    /// The body kinds it holds (`ring`, `planet`, `moon`).
    pub bodies: Vec<&'static str>,
    /// The layers it holds (`backdrop`, `stars`, `horizon`, `clouds`).
    pub layers: Vec<&'static str>,
    /// Why a pick would be refused (a far source that cannot be found).
    pub refused: Option<String>,
    /// Why nothing of the preset can be drawn yet (`SkyPreset::support`): the
    /// row is listed, marked, and not picked.
    pub unavailable: Option<String>,
    /// What of it is held and not drawn (`SkyPreset::support`'s notes).
    pub held: Vec<String>,
}

/// A group of the dialog: a family's rows that match the search.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub family: Family,
    pub entries: Vec<Entry>,
}

/// The package's presets as rows, for the map `map` (a bare or path name):
/// each marked `own` where its `maps` take the map.
pub fn entries_of(found: &Presets, map: &str) -> Vec<Entry> {
    found
        .items
        .iter()
        .map(|l| Entry {
            name: l.name.clone(),
            label: l.preset.label.clone(),
            about: l.preset.about.clone(),
            seed: l.preset.seed.clone(),
            family: l.preset.family(&l.name),
            own: crate::play::look::takes(&l.maps, &crate::play::look::bare(map)),
            bodies: l.preset.bodies.iter().filter_map(|b| BodyKind::parse(&b.kind)).map(BodyKind::name).collect(),
            layers: l.preset.layer_names(),
            refused: None,
            unavailable: l.preset.support().as_ref().err().cloned(),
            held: l.preset.support().unwrap_or_default(),
        })
        .collect()
}

/// The seed sky's last path segment: `coagulation` for
/// `scenarios\skies\multi\halo\coagulation`.
pub fn seed_name(seed: &str) -> &str {
    seed.rsplit(['\\', '/']).next().unwrap_or(seed)
}

/// What a row says under its label: the bodies and layers it has, then the
/// seed sky it is read from.
pub fn summary(e: &Entry) -> String {
    let mut parts: Vec<String> = Vec::new();
    let names: Vec<&str> = e.bodies.iter().filter_map(|k| BodyKind::parse(k)).map(BodyKind::label).collect();
    parts.push(if names.is_empty() { "no bodies".to_owned() } else { names.join(", ") });
    if !e.layers.is_empty() {
        parts.push(e.layers.join(", "));
    }
    if let Some(seed) = &e.seed {
        parts.push(format!("from {}", seed_name(seed)));
    }
    if let Some(why) = &e.unavailable {
        parts.push(format!("unavailable: {why}"));
    }
    parts.join(" \u{b7} ")
}

/// Whether `e` matches the search `query`: every word of it is in the
/// row's label, name, about, seed sky, family, bodies or layers (case, and
/// spaces and punctuation in a word, do not matter: `halo2` is `Halo 2`).
/// The word `own` means exactly this level's own preset and the word
/// `unavailable` exactly one that cannot be drawn: neither is looked for in
/// the text, so `own` does not find "downtown". An empty query matches every
/// row.
pub fn matches(e: &Entry, query: &str) -> bool {
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let hay = squash(&format!(
        "{} {} {} {} {} {} {}",
        e.label,
        e.name,
        e.about.as_deref().unwrap_or(""),
        e.seed.as_deref().unwrap_or(""),
        e.family.label(),
        e.bodies.join(" "),
        e.layers.join(" "),
    ));
    query.split_whitespace().all(|w| match w.to_lowercase().as_str() {
        "own" => e.own,
        "unavailable" => e.unavailable.is_some(),
        _ => {
            let w = squash(w);
            w.is_empty() || hay.contains(&w)
        }
    })
}

/// The rows that match `query`, in the picker's families (Halo 1, Halo 2,
/// Halo 3, Earth, Space, then any other), a family with no match left out,
/// the level's own first in a family and then by label.
pub fn grouped(entries: &[Entry], query: &str) -> Vec<Group> {
    Family::ALL
        .into_iter()
        .filter_map(|family| {
            let mut rows: Vec<Entry> = entries.iter().filter(|e| e.family == family && matches(e, query)).cloned().collect();
            rows.sort_by(|a, b| b.own.cmp(&a.own).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase())));
            (!rows.is_empty()).then_some(Group { family, entries: rows })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::package::Maps;
    use level_light::sky_preset_package::Listed;
    use sky_light::preset::SkyPreset;

    fn listed(name: &str, yaml: &str, maps: &[&str]) -> Listed {
        Listed {
            name: name.to_owned(),
            source: format!("tags/{name}.skyp.yaml").into(),
            maps: Maps::Names(maps.iter().map(|m| (*m).to_owned()).collect()),
            preset: SkyPreset::parse(yaml).unwrap(),
        }
    }

    /// Three presets: Delta Halo (Coagulation's own), Alpha Halo, Earth coast.
    pub(crate) fn package() -> Presets {
        Presets {
            items: vec![
                listed(
                    "delta_halo",
                    "format: 1\nlabel: Delta Halo\nabout: The ring and Substance\nseed: 'scenarios\\skies\\multi\\halo\\coagulation'\nbodies: [{kind: ring}, {kind: planet}, {kind: moon}]\nlayers: {cloud: multiplayer}\n",
                    &["coagulation"],
                ),
                listed("alpha_halo", "format: 1\nlabel: Alpha Halo\nbodies: [{kind: ring}, {kind: planet}]\n", &["bloodgulch"]),
                listed(
                    "earth_coast",
                    "format: 1\nlabel: Earth coast\nseed: 'scenarios\\skies\\multi\\zanzibar'\nbodies: [{kind: moon}]\nlayers: {cloud: zanzibar}\n",
                    &["zanzibar"],
                ),
            ],
            problems: Vec::new(),
        }
    }

    #[test]
    fn rows_say_what_each_preset_holds_and_which_is_the_levels_own() {
        let rows = entries_of(&package(), r"scenarios\multi\coagulation\coagulation");
        assert_eq!(rows.len(), 3);
        let delta = &rows[0];
        assert!(delta.own && !rows[1].own && !rows[2].own);
        assert_eq!((delta.family, delta.bodies.clone(), delta.layers.clone()), (Family::Halo2, vec!["ring", "planet", "moon"], vec!["clouds"]));
        assert_eq!(summary(delta), "Ring, Planet, Moon \u{b7} clouds \u{b7} from coagulation");
        assert_eq!(summary(&rows[1]), "Ring, Planet");
    }

    #[test]
    fn the_dialog_groups_by_family_in_order_and_the_search_narrows_it() {
        let rows = entries_of(&package(), "coagulation");
        let families = |q: &str| grouped(&rows, q).iter().map(|g| g.family).collect::<Vec<_>>();
        assert_eq!(families(""), [Family::Halo1, Family::Halo2, Family::Earth]);
        assert_eq!(families("moon"), [Family::Halo2, Family::Earth], "by the bodies it holds");
        assert_eq!(families("ZANZIBAR"), [Family::Earth], "by the seed sky, any case");
        assert_eq!(families("ring planet"), [Family::Halo1, Family::Halo2], "every word must match");
        assert_eq!(families("halo 1"), [Family::Halo1], "each word on its own, the family's name among the text");
        assert_eq!(families("clouds"), [Family::Halo2, Family::Earth], "by layer");
        assert_eq!(families("own"), [Family::Halo2], "the level's own");
        assert!(grouped(&rows, "nothing like it").is_empty());
        let all = grouped(&rows, "");
        assert_eq!(all[1].entries[0].name, "delta_halo");
    }

    /// `own` is the level's own and nothing else: it does not find
    /// "downtown"; `halo2` finds "Halo 2"; a row that cannot be drawn says
    /// why and is found by `unavailable`.
    #[test]
    fn the_special_words_are_exact_and_a_word_ignores_spaces() {
        let mut rows = entries_of(&package(), "coagulation");
        let mut town = rows[2].clone();
        town.label = "Earth city downtown".into();
        town.own = false;
        assert!(!matches(&town, "own"), "own is a flag, not a substring of downtown");
        assert!(matches(&rows[0], "own") && !matches(&rows[1], "own"));
        assert!(matches(&rows[0], "halo2") && matches(&rows[0], "Halo 2") && !matches(&rows[1], "halo2"));
        assert!(matches(&rows[0], "halo-2"), "punctuation aside");
        rows[1].unavailable = Some("it is flat cards and mattes alone".into());
        assert!(matches(&rows[1], "unavailable") && !matches(&rows[0], "unavailable"));
        assert!(summary(&rows[1]).contains("unavailable: it is flat cards"));
    }
}
