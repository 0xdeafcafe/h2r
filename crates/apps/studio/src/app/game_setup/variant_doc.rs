//! The map variant a Firefight or Siege setup saves as
//! (docs/apps/studio/game-setup.md, "Interfaces"): a Forge
//! document over the open map whose ops place the setup's marks and label
//! the base entries it names, with the setup's recipes and wave set. The
//! marks are written as Forge's own marker placing writes them
//! (`forge::Session::place_marker`: a netgame flag's `position`, `facing`
//! and `team`, then its label), and a supply as Forge's palette places a
//! spawner (`forge_variants::spawner_add`), so the game, the lobby and
//! the ground build read a Studio variant as they read one made in Forge.
use std::path::{Path, PathBuf};

use content::package::Kind as ItemKind;
use content_hash::Sha256;
use hostfs::{self as fs, PathExt};
use forge_doc::{
    BlockKind, BuilderVersions, Edit, Endpoint, F32, FieldWrite, Forge, ForgeDoc, GROUND_BLOCK, Label, Limits,
    MapRef, Op, OpId, Placement, Recipe, TagKey, Value,
};

use super::super::App;
use super::super::package_doc::{self, Refusal};

/// A mark the variant adds: a labelled netgame flag.
#[derive(Clone, Debug, PartialEq)]
pub struct FlagMark {
    pub label: String,
    pub number: Option<i32>,
    pub at: [f32; 3],
    pub facing: f32,
    pub team: u8,
}

/// A spawner the variant adds, with its label.
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnerMark {
    pub label: String,
    /// The item collection it spawns.
    pub item: TagKey,
    pub at: [f32; 3],
    pub facing: f32,
}

/// A label on an entry of the base map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseLabel {
    pub block: BlockKind,
    pub index: u32,
    pub label: String,
    pub number: Option<i32>,
}

/// Everything one variant holds.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    pub flags: Vec<FlagMark>,
    pub spawners: Vec<SpawnerMark>,
    pub labels: Vec<BaseLabel>,
    pub recipes: Vec<Recipe>,
    pub waves: Option<forge_doc::waves::Def>,
}

fn float(v: f32) -> Result<F32, String> {
    F32::new(v).map_err(|e| e.to_string())
}

fn vec3(v: [f32; 3]) -> Result<Value, String> {
    Ok(Value::Vec3([float(v[0])?, float(v[1])?, float(v[2])?]))
}

fn label(text: &str, number: Option<i32>) -> Result<Label, String> {
    Label::new(text, number).map_err(|e| format!("label {text:?}: {e}"))
}

/// The document `parts` make over `map`, whose file hashes to `sha256`.
/// It validates as a map variant, or the reason is answered.
pub fn compose(map: &str, sha256: Sha256, title: &str, description: &str, parts: &Parts) -> Result<ForgeDoc, String> {
    let mut ops = Vec::new();
    let mut next = 0u32;
    let mut push = |ops: &mut Vec<Op>, edit: Edit| -> OpId {
        next += 1;
        ops.push(Op { id: OpId(next), edit });
        OpId(next)
    };
    for f in &parts.flags {
        let fields = vec![
            FieldWrite { field: "position".into(), value: vec3(f.at)? },
            FieldWrite { field: "facing".into(), value: Value::Float(float(f.facing)?) },
            FieldWrite { field: "team".into(), value: Value::Int(i64::from(f.team)) },
        ];
        let id = push(&mut ops, Edit::Placement(Placement::Add { block: GROUND_BLOCK, like: None, fields }));
        let l = label(&f.label, f.number)?;
        push(&mut ops, Edit::Forge(Forge::Label { target: Endpoint::Added(id), label: Some(l) }));
    }
    for s in &parts.spawners {
        let add = super::super::forge_variants::spawner_add(s.item.clone(), s.at, [s.facing, 0.0, 0.0])?;
        let id = push(&mut ops, add);
        let l = label(&s.label, None)?;
        push(&mut ops, Edit::Forge(Forge::Label { target: Endpoint::Added(id), label: Some(l) }));
    }
    for b in &parts.labels {
        let l = label(&b.label, b.number)?;
        push(&mut ops, Edit::Forge(Forge::Label { target: Endpoint::base(b.block, b.index), label: Some(l) }));
    }
    let mut doc = ForgeDoc {
        format: forge_doc::FORMAT,
        builder: BuilderVersions::CURRENT,
        base: MapRef { map: map.to_owned(), sha256 },
        sources: Vec::new(),
        title: title.to_owned(),
        author: "Studio".to_owned(),
        description: description.to_owned(),
        recipes: parts.recipes.clone(),
        imports: Vec::new(),
        ops,
        waves: parts.waves.clone(),
        expect: None,
    };
    doc.format = doc.required_format();
    forge_doc::validate(&doc, &Limits::default()).map_err(|e| e.to_string())?;
    if doc.tier() != forge_doc::Tier::Variant {
        return Err(format!("{title} is not a map variant ({:?})", doc.tier()));
    }
    Ok(doc)
}

/// What a document holds, read back: its added flags and spawners with
/// their labels, and its labels on base entries. Ops of any other kind are
/// left out.
pub fn read(doc: &ForgeDoc) -> Parts {
    use std::collections::BTreeMap;
    let mut added: BTreeMap<OpId, (BlockKind, Vec<FieldWrite>)> = BTreeMap::new();
    let mut labels: BTreeMap<OpId, Label> = BTreeMap::new();
    let mut out = Parts { recipes: doc.recipes.clone(), waves: doc.waves.clone(), ..Parts::default() };
    for op in &doc.ops {
        match &op.edit {
            Edit::Placement(Placement::Add { block, fields, .. }) => {
                added.insert(op.id, (*block, fields.clone()));
            }
            Edit::Forge(Forge::Label { target: Endpoint::Added(id), label: Some(l) }) => {
                labels.insert(*id, l.clone());
            }
            Edit::Forge(Forge::Label { target: Endpoint::Base { block, index, .. }, label: Some(l) }) => {
                out.labels.retain(|b| (b.block, b.index) != (*block, *index));
                out.labels.push(BaseLabel { block: *block, index: *index, label: l.text.clone(), number: l.number });
            }
            _ => {}
        }
    }
    let field = |fields: &[FieldWrite], name: &str| fields.iter().rev().find(|f| f.field == name).map(|f| f.value.clone());
    let vec = |v: Option<Value>| match v {
        Some(Value::Vec3(v)) => [v[0].get(), v[1].get(), v[2].get()],
        _ => [0.0; 3],
    };
    for (id, (block, fields)) in added {
        let Some(l) = labels.get(&id) else { continue };
        let at = vec(field(&fields, "position"));
        if block == GROUND_BLOCK {
            let facing = match field(&fields, "facing") {
                Some(Value::Float(f)) => f.get(),
                _ => 0.0,
            };
            let team = match field(&fields, "team") {
                Some(Value::Int(t)) => u8::try_from(t).unwrap_or(0),
                _ => 0,
            };
            out.flags.push(FlagMark { label: l.text.clone(), number: l.number, at, facing, team });
        } else if block == BlockKind::NetgameEquipment {
            let Some(Value::Tag(Some(item))) = field(&fields, "item") else { continue };
            let facing = vec(field(&fields, "orientation"))[0];
            out.spawners.push(SpawnerMark { label: l.text.clone(), item, at, facing });
        }
    }
    out
}

/// The SHA-256 of the open map's file on disk (the base, never Studio's
/// unsaved bytes), the base a variant of it names (`forge::files`' check
/// compares it with the installed map's).
#[cfg(feature = "native")]
pub fn base_hash(app: &App) -> Result<Sha256, String> {
    let source = app.session.source().ok_or("no map is open")?;
    if let Some(hash) = source.base().store_hash() {
        return hash.parse().map_err(|e| format!("reading the store image hash: {e}"));
    }
    let bytes = source.read_base().map_err(|e| format!("reading the open map: {e}"))?;
    Ok(Sha256::of(&bytes))
}

/// The SHA-256 of the open map as the disc has it. The page holds only parts
/// of a map: the disc's worker sums it (`App::map_summed`), and Save goes on
/// from there.
#[cfg(not(feature = "native"))]
pub fn base_hash(app: &App) -> Result<Sha256, String> {
    app.map_sum().ok_or_else(|| "the map is not read whole yet".to_owned())
}

/// The longest name a map variant has (`forge_doc`'s refusal).
const MAX_TITLE: usize = 16;

/// A variant's name: `<kind> <map>`, cut to the 16 characters a map
/// variant's name may have (the kind alone when the map does not fit).
pub fn title(kind: &str, map: &str) -> String {
    let full = format!("{kind} {map}");
    if full.chars().count() <= MAX_TITLE { full } else { kind.chars().take(MAX_TITLE).collect() }
}

/// Where a setup of `kind` (`firefight`, `siege`) for `map` saves in a
/// package.
pub fn source_of(map: &str, kind: &str) -> String {
    format!("map-variants/{map}/{kind}.{}", ::workspace::MAP_VARIANT_EXT)
}

#[cfg(not(feature = "native"))]
pub fn save(app: &App, package: &str, rel: &str, doc: &ForgeDoc) -> Result<(), Refusal> {
    let text = doc.canonical_json().map_err(|e| Refusal::Refused(e.to_string()))?;
    package_doc::put_item_file(&app.data_root(), package, ItemKind::MapVariant, rel, Default::default(), &text).map(|_| ())
}

/// Write `doc` as a `map-variant` item of local package `package` at `rel`.
#[cfg(feature = "native")]
pub fn save(app: &App, package: &str, rel: &str, doc: &ForgeDoc) -> Result<PathBuf, Refusal> {
    let bytes = doc.canonical_json().map_err(|e| Refusal::Refused(e.to_string()))?;
    let data = app.data_root();
    let dir = package_dir(&data, package)?;
    let origin = dir.join(rel);
    let origin = origin.exists().then_some(origin);
    package_doc::put_document(&data, package, ItemKind::MapVariant, origin.as_deref(), rel, bytes.as_bytes())
}

/// Read the `map-variant` item at `rel` of local package `package`, when
/// there is one.
pub fn open(app: &App, package: &str, rel: &str) -> Result<Option<ForgeDoc>, Refusal> {
    let data = app.data_root();
    let Ok(dir) = package_dir(&data, package) else { return Ok(None) };
    match fs::read(dir.join(rel)) {
        Ok(bytes) => ::workspace::read_map_variant(&bytes)
            .map(Some)
            .map_err(|e| Refusal::Refused(format!("{rel}: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Refusal::Failed(format!("{rel}: {e}"))),
    }
}

fn package_dir(data: &Path, package: &str) -> Result<PathBuf, Refusal> {
    let dir = data.join(::workspace::PACKAGES_DIR).join(package);
    if dir.join(content::package::MANIFEST_FILE).fs_is_file() {
        Ok(dir)
    } else {
        Err(Refusal::Params(format!("no local package {package}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_reads_back_the_marks_and_labels_it_was_made_with() {
        let parts = Parts {
            flags: vec![
                FlagMark { label: "ff_drop".into(), number: None, at: [1.0, 2.0, 3.0], facing: 0.5, team: 0 },
                FlagMark { label: "ff_base".into(), number: None, at: [4.0, 5.0, 6.0], facing: 0.0, team: 1 },
            ],
            spawners: vec![SpawnerMark {
                label: "ff_weapon".into(),
                item: TagKey { group: "itmc".into(), path: "multiplayer\\rockets".into() },
                at: [7.0, 8.0, 9.0],
                facing: 1.0,
            }],
            labels: vec![BaseLabel { block: BlockKind::NetgameFlags, index: 3, label: "siege_site".into(), number: Some(1) }],
            recipes: vec![],
            waves: Some(forge_doc::waves::default_set()),
        };
        let doc = compose("court", Sha256::of(b"court"), "Firefight", "", &parts).unwrap();
        assert_eq!(doc.format, forge_doc::FORMAT_WAVES, "a wave set needs its format");
        let back = read(&doc);
        assert_eq!(back.flags, parts.flags);
        assert_eq!(back.spawners, parts.spawners);
        assert_eq!(back.labels, parts.labels);
        assert_eq!(back.waves, parts.waves);
        assert_eq!(title("Siege", "lockout"), "Siege lockout");
        assert_eq!(title("Firefight", "coagulation"), "Firefight");
        assert_eq!(source_of("lockout", "firefight"), "map-variants/lockout/firefight.h2mapvariant");
    }

    #[test]
    fn a_bad_label_is_refused_by_name() {
        let parts = Parts {
            flags: vec![FlagMark { label: "Bad Label".into(), number: None, at: [0.0; 3], facing: 0.0, team: 0 }],
            ..Parts::default()
        };
        let e = compose("court", Sha256::of(b"court"), "x", "", &parts).unwrap_err();
        assert!(e.contains("Bad Label"), "{e}");
    }
}
