//! Author scenery from an extracted map as a scoped project package edit.

use std::fs::{self, OpenOptions};
use std::io::{Cursor, Write};
use std::path::Path;

use content::package::Manifest;
use content_hash::Sha256;
use map::{FourCC, Map, TagQuery};
use scenario_edit::{BlockKind, Scenario};
use tags::defs::{Defs, Target, Val, decode};
use tags::object::Context;
use tags::repo::{TagKey, TagRepo, TagSource};
use workspace::edits::{Origin, key_text, parse_key};
use workspace::project::{self, Roots};
use workspace::project_build::{self, Tools};
use workspace::{BlockLine, Mode, Op, SetLine, TagEdit, edits_text};

use super::{
    Failed, Item, Kind, Loaded, MANIFEST_FILE, Maps, Params, Refused, Res, Wrote, commit, json,
    give_space, loaded_local, own_path_of,
};

const SCEN: FourCC = FourCC(*b"scen");
const SCNR: FourCC = FourCC(*b"scnr");
const HLMT: FourCC = FourCC(*b"hlmt");
const MODE: FourCC = FourCC(*b"mode");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Collision {
    None,
    Keep,
}

#[derive(Debug)]
pub(crate) struct Placement {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: f32,
}

pub(crate) struct Placed {
    pub project: String,
    pub tag: String,
    pub palette: usize,
    pub indexes: Vec<usize>,
}

pub(crate) fn place(
    roots: &Roots,
    tools: &Tools<'_>,
    name: &str,
    from: &str,
    tag: &str,
    placements: &[Placement],
    collision: Collision,
) -> Res<Placed> {
    validate(placements)?;
    let donor = parse_key(tag).map_err(Params)?;
    if donor.group != SCEN {
        return Err(Params("tag must be a scen:<path> reference".into()));
    }
    let imported = from.strip_prefix("halo3:");
    let stem = imported.unwrap_or(from);
    if stem.is_empty()
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Params(
            "from must be an extracted map name or halo3:<installed map name>".into(),
        ));
    }

    let mut file = project::load(roots, name).map_err(refused)?;
    if file.origin != Origin::Local || file.project.mode != Mode::Onto {
        return Err(Refused(
            "scenery placement requires a local onto project".into(),
        ));
    }
    let (_, package_dir) = loaded_local(&roots.data, &file.package)?;
    if file.path.canonicalize().map_err(refused)? != package_dir.canonicalize().map_err(refused)? {
        return Err(Refused(
            "the project is outside Studio's local packages".into(),
        ));
    }
    let served = file.project.served();
    let package_index = file
        .packages
        .iter()
        .position(|p| p.package.name() == file.package)
        .ok_or_else(|| Refused("the project package is missing from its build".into()))?;
    let loaded = &file.packages[package_index];
    let mut manifest = loaded.package.manifest.clone();
    let mut sources = Vec::new();

    let (model, render) = donor_model(roots, &file.project.base, stem, imported.is_some(), &donor)?;

    let current = project_build::build(roots, &file, tools).map_err(refused)?;
    let mut map = Map::from_reader(Cursor::new(&current.bytes)).map_err(refused)?;
    let scenario = Scenario::read(&mut map).map_err(refused)?;
    let scnr = map
        .scenario()
        .and_then(|t| t.name.as_deref())
        .ok_or_else(|| Refused("the project scenario has no tag path".into()))?;
    let scnr = TagKey::new(SCNR, scnr);
    let block = scenario.block(BlockKind::Scenery);
    let first = block.len();
    let last = first.saturating_add(placements.len());
    if let Some(max) = block.def.max_count
        && last > max
    {
        return Err(Refused(format!(
            "the scenario allows {max} scenery placements"
        )));
    }

    let id = Sha256::of(format!("{served}\n{from}\n{}", donor.path).as_bytes()).to_string();
    let id = &id[..24];
    let prefix = format!("scenery/{served}");
    let placed = match collision {
        Collision::Keep => {
            if map.tag(TagQuery::NameInGroup(&donor.path, SCEN)).is_err() {
                sources.push((
                    item(
                        Kind::Tag,
                        format!("{prefix}/{id}.take.scen.yaml"),
                        Some(&donor),
                        &served,
                    ),
                    format!("take: {}\n", json!(from)).into_bytes(),
                ));
            }
            donor
        }
        Collision::None => {
            give_space(&mut manifest)?;
            let path = own_path_of(&manifest, &format!("studio\\scenery\\{id}\\decor"))?;
            let scen = TagKey::new(SCEN, &path);
            let hlmt = TagKey::new(HLMT, path);
            for (key, document) in [
                (
                    &hlmt,
                    format!(
                        "like: {}\nfields:\n  collision_model: null\n  phys_ref_18: null\n  physics_model: null\n",
                        json!(key_text(&model))
                    ),
                ),
                (
                    &scen,
                    format!(
                        "like: {}\nfields:\n  object.model: {}\n  object.crate_object: null\n  object.creation_effect: null\n  flags: 0\n  pathfinding_policy: pathfinding_none\n",
                        json!(key_text(&donor)),
                        json!(key_text(&hlmt))
                    ),
                ),
            ] {
                let source = format!("{prefix}/{id}.{}.yaml", tags::defs::fourcc_text(key.group));
                let entry = item(Kind::Tag, source.clone(), Some(key), &served);
                if manifest.items.contains(&entry)
                    && loaded
                        .files
                        .get(&source)
                        .is_some_and(|b| b == document.as_bytes())
                {
                    continue;
                }
                sources.push((entry, document.into_bytes()));
            }
            scen
        }
    };
    let palette = block.palette.iter().position(|reference| {
        reference.group == SCEN
            && scenario
                .tags
                .get(&reference.id)
                .is_some_and(|tag| tag.name.as_deref() == Some(placed.path.as_str()))
    });
    let append_palette = palette.is_none();
    let palette = palette.unwrap_or(block.palette.len());
    if i16::try_from(palette).is_err() {
        return Err(Refused("the scenery palette index exceeds i16".into()));
    }
    let edit = placement_edit(&scnr, &placed, palette, append_palette, first, placements)?;
    sources.push((
        item(
            Kind::Edits,
            format!("{prefix}/placements-{first}.yaml"),
            None,
            &served,
        ),
        edits_text(&[edit]).map_err(Failed)?.into_bytes(),
    ));
    drop(map);
    drop(current);

    let mut files = loaded.files.clone();
    for (entry, bytes) in &sources {
        let rel = source(entry);
        if files.insert(rel.to_owned(), bytes.clone()).is_some() {
            return Err(Refused(format!("the scenery source {rel} already exists")));
        }
        manifest.items.push(entry.clone());
    }
    files.insert(MANIFEST_FILE.to_owned(), manifest.to_toml().into_bytes());
    let mut candidate = Loaded::from_files(&file.package, &files).map_err(refused)?;
    let shared = "project.toml";
    if let Some(bytes) = files.remove(shared) {
        candidate.files.insert(shared.to_owned(), bytes);
    }
    let old = std::mem::replace(&mut file.packages[package_index], candidate);
    let cooked = project_build::build(roots, &file, tools).map_err(refused)?;
    verify(
        &cooked.bytes,
        &placed,
        &render,
        collision,
        first..last,
        palette,
        placements,
    )?;
    write_batch(&roots.data, &file.path, &old, &manifest, &sources)?;
    Ok(Placed {
        project: served,
        tag: key_text(&placed),
        palette,
        indexes: (first..last).collect(),
    })
}

fn refused(why: impl std::fmt::Display) -> super::Refusal {
    Refused(why.to_string())
}

fn donor_model(
    roots: &Roots,
    base: &str,
    from: &str,
    halo3: bool,
    donor: &TagKey,
) -> Res<(TagKey, TagKey)> {
    let repo = project::open_tree(roots, base).map_err(refused)?;
    let base_map = repo.manifest(base).map_err(refused)?;
    let (mut tree, variants) = if halo3 {
        let level = workspace::level_sandbox::level_ref(&roots.tree, from).map_err(refused)?;
        if !level.game.is_some_and(|game| game.dir() == "halo3")
            || !donor.path.starts_with("halo3\\")
        {
            return Err(Refused(format!(
                "{from} must be an imported Halo 3 map and {donor} a Halo 3 tag"
            )));
        }
        let scenario_path = repo.path_of(
            &level.scenario,
            level.variants.get(&level.scenario).map(String::as_str),
        );
        let scenario = tags::repo::format::decode(&fs::read(scenario_path).map_err(refused)?)
            .map_err(refused)?;
        if !scenario.references().contains(donor) {
            return Err(Refused(format!("{donor} is absent from {from}")));
        }
        (repo, level.variants)
    } else {
        let donor_map = repo.manifest(from).map_err(refused)?;
        if !donor_map.tags.iter().any(|(key, _)| key == donor) {
            return Err(Refused(format!("{donor} is absent from {from}")));
        }
        let variants = donor_map
            .tags
            .into_iter()
            .filter_map(|(key, variant)| variant.map(|v| (key, v)))
            .collect();
        (
            TagRepo::for_map(&roots.tree, from).map_err(refused)?,
            variants,
        )
    };
    // The onto builder reads the base's variant and takes the tree's main
    // copy for a new key. Check that the scenery's model chain resolves to
    // precisely the donor's files before the placement is committed.
    let check_variant = |key: &TagKey| {
        let base_variant = base_map
            .tags
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, variant)| variant.as_ref());
        if variants.get(key) != base_variant {
            return Err(Refused(format!(
                "{from}'s {key} has a different variant from the one the project can take"
            )));
        }
        Ok(())
    };
    check_variant(donor)?;
    let model = donor_ref(&mut tree, donor, "object.model", HLMT)?;
    check_variant(&model)?;
    let render = donor_ref(&mut tree, &model, "render_model", MODE)?;
    check_variant(&render)?;
    Ok((model, render))
}

fn validate(placements: &[Placement]) -> Res<()> {
    if placements.is_empty() {
        return Err(Params(
            "placements must contain at least one transform".into(),
        ));
    }
    for (i, p) in placements.iter().enumerate() {
        if !p.position.iter().chain(&p.rotation).all(|n| n.is_finite())
            || !p.scale.is_finite()
            || p.scale <= 0.0
        {
            return Err(Params(format!(
                "placements[{i}] needs a finite position and rotation and a positive finite scale"
            )));
        }
    }
    Ok(())
}

fn donor_ref(tree: &mut TagRepo, tag: &TagKey, field: &str, group: FourCC) -> Res<TagKey> {
    let loose = tree
        .read(tag)
        .map_err(refused)?
        .ok_or_else(|| Refused(format!("the donor tree cannot read {tag}")))?;
    let def = Defs::builtin()
        .group(tag.group)
        .ok_or_else(|| Refused(format!("no tag definition for {tag}")))?;
    let record = decode(def, &loose).map_err(refused)?;
    match record.at(field) {
        Some(Val::Ref {
            target: Target::Key(key),
            ..
        }) if key.group == group => Ok(key.clone()),
        _ => Err(Refused(format!(
            "{tag} has no {field} reference to {group}"
        ))),
    }
}

fn item(kind: Kind, path: String, tag: Option<&TagKey>, served: &str) -> Item {
    Item {
        kind,
        source: Some(path),
        inputs: Vec::new(),
        tag: tag.map(|t| t.path.clone()),
        maps: Maps::Names(vec![served.to_owned()]),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    }
}

fn source(entry: &Item) -> &str {
    entry
        .source
        .as_deref()
        .expect("scenery items have a source")
}

fn placement_edit(
    scnr: &TagKey,
    scenery: &TagKey,
    palette: usize,
    append_palette: bool,
    first: usize,
    placements: &[Placement],
) -> Res<TagEdit> {
    let mut edit = TagEdit {
        tag: key_text(scnr),
        was: None,
        block: Vec::new(),
        set: Vec::new(),
    };
    let append = |path: &str| BlockLine {
        path: path.into(),
        op: Op::Add,
        like: None,
        index: None,
        to: None,
    };
    if append_palette {
        edit.block.push(append("scenery_palette"));
        edit.set.push(
            SetLine::from_json(
                &format!("scenery_palette[{palette}].object"),
                &json!(key_text(scenery)),
            )
            .map_err(Failed)?,
        );
    }
    for (offset, p) in placements.iter().enumerate() {
        edit.block.push(append("scenery"));
        let i = first + offset;
        for (field, value) in [
            ("palette_index", json!(palette)),
            ("name_index", json!(-1)),
            ("position", json!(p.position)),
            ("rotation", json!(p.rotation)),
            ("scale", json!(p.scale)),
        ] {
            edit.set.push(
                SetLine::from_json(&format!("scenery[{i}].placement.{field}"), &value)
                    .map_err(Failed)?,
            );
        }
    }
    Ok(edit)
}

fn verify(
    bytes: &[u8],
    placed: &TagKey,
    render: &TagKey,
    collision: Collision,
    indexes: std::ops::Range<usize>,
    palette: usize,
    placements: &[Placement],
) -> Res<()> {
    let mut map = Map::from_reader(Cursor::new(bytes)).map_err(refused)?;
    let scenario = Scenario::read(&mut map).map_err(refused)?;
    let id = map
        .tag(TagQuery::NameInGroup(&placed.path, SCEN))
        .map_err(refused)?
        .id;
    let block = scenario.block(BlockKind::Scenery);
    if block.len() != indexes.end
        || block.palette.get(palette).is_none_or(|tag| tag.id != id)
        || indexes.clone().any(|i| {
            scenario
                .object_tag(BlockKind::Scenery, i)
                .is_none_or(|tag| tag.id != id)
        })
    {
        return Err(Refused(
            "the cooked scenario did not retain the scenery batch".into(),
        ));
    }
    for (i, placement) in indexes.zip(placements) {
        let value = |field| scenario.get(BlockKind::Scenery, i, field).map_err(refused);
        if value("name index")?.as_int() != Some(-1)
            || value("position")?.as_vec3() != Some(placement.position)
            || value("rotation")?.as_vec3() != Some(placement.rotation)
            || value("scale")?.as_f32() != Some(placement.scale)
        {
            return Err(Refused(format!(
                "the cooked scenario changed the transform for scenery {i}"
            )));
        }
    }
    let context = Context::read(&mut map).map_err(refused)?;
    let object = context.resolve_object(id).map_err(refused)?;
    let model = object
        .model
        .ok_or_else(|| Refused(format!("{placed} cooked without a model")))?;
    if model
        .render_model
        .as_ref()
        .is_none_or(|r| r.group != MODE || r.name.as_deref() != Some(render.path.as_str()))
    {
        return Err(Refused(format!(
            "{placed} cooked without the donor render model {render}"
        )));
    }
    let keeps_collision = model.tag.layer("hlmt").is_some_and(|root| {
        root.tag_ref("unknown_phys_ref_18")
            .is_some_and(|r| r.id != map::TagId::NULL)
            || root.elements("variants").iter().any(|variant| {
                variant.elements("objects").iter().any(|entry| {
                    entry
                        .tag_ref("object")
                        .is_some_and(|r| r.id != map::TagId::NULL)
                })
            })
    });
    if collision == Collision::None
        && (model.collision_model.is_some() || model.physics_model.is_some() || keeps_collision)
    {
        return Err(Refused(format!(
            "{placed} retains collision, physics or attached objects. Use collision keep to place the original tag"
        )));
    }
    Ok(())
}

fn write_batch(
    data: &Path,
    dir: &Path,
    old: &Loaded,
    manifest: &Manifest,
    sources: &[(Item, Vec<u8>)],
) -> Res<()> {
    if &Loaded::from_dir(dir).map_err(refused)? != old {
        return Err(Refused(
            "the project changed while its scenery batch was cooking".into(),
        ));
    }
    let mut created = Vec::new();
    let result = (|| {
        for (entry, bytes) in sources {
            let path = dir.join(source(entry));
            let write_error = |e| Failed(format!("{}: {e}", path.display()));
            fs::create_dir_all(path.parent().expect("scenery sources have a parent"))
                .map_err(write_error)?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(write_error)?;
            created.push(path.clone());
            file.write_all(bytes).map_err(write_error)?;
        }
        commit(data, dir, manifest)?;
        Ok(())
    })();
    if result.is_err() {
        for path in created {
            let _ = fs::remove_file(path);
        }
        return result;
    }
    let before = &old.package.manifest;
    Wrote {
        files: sources.iter().map(|(entry, bytes)| (source(entry), None, Some(bytes.as_slice()))).collect(),
        ..Wrote::manifest(before, manifest)
    }
    .record(&before.package.id, dir, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenery_batch_adds_one_palette_row_and_appends_every_transform() {
        let placements = [
            Placement {
                position: [1., 2., 3.],
                rotation: [0.; 3],
                scale: 1.,
            },
            Placement {
                position: [4., 5., 6.],
                rotation: [0.25, 0.5, 0.75],
                scale: 2.,
            },
        ];
        validate(&placements).unwrap();
        let scnr = TagKey::new(SCNR, "scenario");
        let scen = TagKey::new(SCEN, "decoration");
        let edit = placement_edit(&scnr, &scen, 4, true, 12, &placements).unwrap();
        let text = edits_text(&[edit]).unwrap();
        let edits = workspace::parse_edits(&text).unwrap();
        let [(edit, _)] = edits.as_slice() else {
            panic!("expected one scenario edit");
        };
        let blocks: Vec<_> = edit.block.iter().map(|line| line.path.as_str()).collect();
        assert_eq!(blocks, ["scenery_palette", "scenery", "scenery"]);
        assert!(text.contains("scenery_palette[4].object"));
        assert!(text.contains("scenery[12].placement.scale"));
        assert!(text.contains("scenery[13].placement.rotation"));
        assert_eq!(placements[0].scale, 1.0);
        assert_eq!(placements[0].rotation, [0.0; 3]);
        let repeated = placement_edit(&scnr, &scen, 4, false, 14, &placements).unwrap();
        assert_eq!(repeated.block.len(), 2);
        assert!(
            repeated
                .set
                .iter()
                .all(|line| line.path.starts_with("scenery["))
        );
    }
}
