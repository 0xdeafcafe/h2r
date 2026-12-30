//! The `model` builder: a model of the package as the tags a map holds one by
//! (docs/apps/studio/studio-redesign.md, "Contents").
//!
//! The source is a `.glb`, a mesh file brought in with how it is taken inside
//! it (`structure_import::model`,
//! docs/apps/studio/structure-import.md, "A model of its own"), or a look of
//! the Pogo Stick. A `.glb` becomes `mode`, `coll`, `phmo`, `jmad` and `hlmt` at the
//! item's `tag`, and a `bitm` and `shad` for each material under it
//! (`content_kit::brought`).
//!
//! A look's source is our primitive YAML (`content_kit::source`: nodes, markers and
//! lathes, sweeps and boxes), and the file its `atlas` names, `<atlas>.png`
//! beside it, is the paint. The package names both (the atlas as a `data`
//! item), so the package's identity covers both. The item's `tag` is the
//! look's path; the builder adds, all at that path:
//!
//! - `bitm`: the atlas as a compressed mip chain;
//! - `shad`: written on a shader template the map has (`h1_convert::shad`),
//!   with the atlas as its base map;
//! - `mode`: the mesh;
//! - `hlmt`: the render model, the shared physics model and one of the
//!   map's global materials.
//!
//! The look's physics model (`phmo`) and an empty weapon HUD (`nhdt`) are
//! shared by every look of the package: they are named `pogo` in the folder
//! above the look's folder (`<folder>\unsc\pogo_unsc` gives `<folder>\pogo`)
//! and are added by the first model item that needs them. The weapon is a
//! `tag` item of its own.
//!
//! What the map lends (the shader template, the material) is read from it
//! once by [`crate::build_map`]; nothing is copied from a retail tag.
use content::disc_mark;
use content_kit::brought;
use content_kit::kit::{self, Models, Shared};
use content_kit::source::{self, Source};
use content_kit::texture::{self, Rgba};
use structure_import::model::{self as file, Plan, Skeleton, Take};

use map::FourCC;
use map::build::TagSet;
use tags::repo::TagKey;

use crate::assets::Assets;
use crate::build::{Cx, Failure};
use crate::builders::Job;

/// The folder shared tags are named in, and their name, for a look at
/// `path` (`a\b\c` gives `a\pogo`).
pub fn shared_path(path: &str) -> Result<String, String> {
    let segs: Vec<&str> = path.split('\\').filter(|s| !s.is_empty()).collect();
    match segs.as_slice() {
        [folder @ .., _, _] if !folder.is_empty() => Ok(format!("{}\\pogo", folder.join("\\"))),
        _ => Err(format!(
            "a model's tag {path:?} is <folder>\\<look>\\<name>: the shared tags go in <folder>"
        )),
    }
}

/// The package file the source's atlas is: `<atlas>.png` beside the source.
fn atlas_file(item_source: &str, atlas: &str) -> Result<String, String> {
    if atlas.is_empty() || atlas.contains(['/', '\\']) || atlas.contains("..") {
        return Err(format!("atlas {atlas:?} is not a file name"));
    }
    Ok(match item_source.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/{atlas}.png"),
        None => format!("{atlas}.png"),
    })
}

/// Whether an item's source is a mesh file brought in, by its first bytes.
fn is_brought(source: &[u8]) -> bool {
    source.starts_with(b"glTF")
}

/// The path a model item's `tag` names.
fn path_of(job: &Job<'_>) -> Result<String, String> {
    let tag = job.item.tag.as_deref().map(|t| t.strip_prefix("vehi:").unwrap_or(t)).filter(|t| !t.is_empty());
    Ok(tag.ok_or("a model item needs `tag`, the path of the model it adds")?.replace('/', "\\"))
}

fn names_vehicle(job: &Job<'_>) -> bool {
    job.item.tag.as_deref().is_some_and(|tag| tag.starts_with("vehi:"))
}

const VEHICLE_GLB: &str = "model.file: use the GLB with the vehicle document in it. Compile the asset in Studio and use the mesh it makes";
const VEHICLE_BONES: &str = "model.bones: the vehicle already has its own parts. Clear the borrowed bones and compile it again";

fn check_vehicle_source(job: &Job<'_>, take: &Take, path: &str) -> Result<(), String> {
    let Some(asset) = &take.vehicle else {
        return if names_vehicle(job) {
            Err(format!("This GLB has no vehicle document. {VEHICLE_GLB}"))
        } else {
            Ok(())
        };
    };
    asset.check().map_err(|e| format!("asset: {e}. Open the asset and correct the named field"))?;
    if take.bones.is_some() {
        return Err(VEHICLE_BONES.into());
    }
    // In its package's own folder, whose name says nothing of the vehicle.
    if !content::package::short_path(path).eq_ignore_ascii_case(&asset.tag_path()) {
        return Err(format!("model.path: this vehicle belongs at {}. Use that path in the patch", asset.tag_path()));
    }
    Ok(())
}

/// Find the disc map to take the vehicle from when none of its requested
/// donor addresses is already present in the level.
pub(crate) fn disc_donor(
    set: &TagSet,
    paths: Vec<String>,
    assets: &mut dyn Assets,
) -> Result<Option<(TagKey, String)>, asset_compile::Refusal> {
    let group = FourCC(*b"vehi");
    if paths.is_empty() || set.slots.iter().any(|slot| {
        slot.tag.as_ref().is_some_and(|tag| tag.group == group)
            && slot.name.as_ref().is_some_and(|name| paths.iter().any(|path| path.eq_ignore_ascii_case(name)))
    }) {
        return Ok(None);
    }
    let keys: Vec<_> = paths.into_iter().map(|path| TagKey::new(group, path)).collect();
    assets.donor_map(&keys).map_err(donor_refusal)
}

pub(crate) fn donor_refusal(why: String) -> asset_compile::Refusal {
    asset_compile::Refusal::new("start", why, "Read the local disc tags again or choose a donor in this level")
}

pub(crate) fn donor_loan(key: &TagKey, map: &str) -> asset_compile::Borrowed {
    asset_compile::Borrowed {
        slot: "disc donor and its dependencies".to_owned(),
        from: format!("{} in {map}", crate::edits::key_text(key)),
    }
}

/// The last of a tag path: what a model is called.
pub(crate) fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// The mesh file `source` planned as the model at `path`, on the bones
/// `skeleton` finds when it is taken with a game model's.
pub(crate) fn planned(source: &[u8], path: &str, skeleton: impl FnOnce(&str) -> Result<Skeleton, String>) -> Result<(Plan, Option<Skeleton>, Take), String> {
    let mut model = file::read(source).map_err(|e| e.to_string())?;
    if let Some(asset) = &model.take.vehicle
        && asset.materials.values().any(|m| m.shader.is_none() && m.way == asset_flow::Way::Import && m.colour.is_some())
    {
        let files = file::vehicle_inputs(source).map_err(|why| why.to_string())?;
        for material in &mut model.scene.materials {
            let Some(path) = asset.materials.get(&material.name)
                .filter(|m| m.shader.is_none() && m.way == asset_flow::Way::Import).and_then(|m| m.colour.as_ref()) else { continue };
            let bytes = files.get(path).ok_or_else(|| format!("{}'s colours are missing from the vehicle file", material.name))?;
            let (width, height, rgba) = bitmap_edit::decode_png(bytes)
                .map_err(|why| format!("{}'s colours: {why}", material.name))?;
            material.picture = Some(structure_import::Picture { width, height, rgba, name: material.name.clone() });
            material.colour = [1.0; 4];
        }
    }
    if model.take.vehicle.is_some() && model.take.bones.is_some() {
        return Err(VEHICLE_BONES.into());
    }
    let skeleton = model.take.bones.as_deref().map(skeleton).transpose()?;
    let plan = file::plan(&model, leaf(path), skeleton.as_ref()).map_err(|e| e.to_string())?;
    Ok((plan, skeleton, model.take))
}

/// A mesh file as the tags of a model.
fn apply_brought(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let path = path_of(job)?;
    let (plan, skeleton, take) = planned(job.source, &path, |tag| {
        let (group, at) = crate::edit::parse_group_ref(tag)?;
        let id = cx.find(&Cx::key(group, &at)).ok_or_else(|| format!("its bones are those of {tag}, which this map does not have"))?;
        Skeleton::of(leaf(&at), &cx.read_block(id)?).map_err(|e| e.to_string())
    })?;
    check_vehicle_source(job, &take, &path)?;
    for (group, at) in brought::paths(&plan.model, &path) {
        cx.check_free(&Cx::key(group, &at))?;
    }
    let asset = take.vehicle.as_ref();
    if asset.is_some() {
        cx.check_free(&Cx::key(FourCC(*b"vehi"), &path))?;
    }
    let shading = cx.shading()?;
    let source = if let (Some(asset), Some(assets)) = (asset, cx.assets.as_deref_mut()) {
        let paths = asset_compile::Donor::candidates(asset).map_err(|e| e.to_string())?;
        disc_donor(cx.set, paths, assets).map_err(|e| e.to_string())?
    } else {
        None
    };
    if let Some((key, map)) = &source {
        cx.take(key, map).map_err(|why| donor_refusal(why).to_string())?;
    }
    let donor = asset.map(|asset| {
        asset_compile::Donor::read(asset, cx.set, |id| cx.read_owned_block(id))
    }).transpose().map_err(|e| e.to_string())?;
    kit::make_index_room(cx.set);
    let added = if let Some((asset, donor)) = asset.zip(donor.as_ref()) {
        let files = file::vehicle_inputs(job.source).map_err(|why| why.to_string())?;
        let damaged = crate::vehicle_files::damage(asset, &files).map_err(|why| why.to_string())?;
        let asset = crate::vehicle_files::resolve(cx, &path, asset, &files).map_err(|why| why.to_string())?;
        let (added, mut report) = asset_compile::install_with_damage(cx.set, shading, &path, &plan.model, &asset, donor, &damaged).map_err(|e| e.to_string())?;
        if let Some((key, map)) = &source {
            report.borrowed.push(donor_loan(key, map));
        }
        for loan in report.borrowed {
            cx.note(format!("{path} borrows {} from {}", loan.slot, loan.from));
        }
        added
    } else {
        let animation = skeleton.and_then(|s| s.animation);
        brought::install(cx.set, shading, &path, &plan.model, animation).map_err(|e| format!("{path}: {e:#}"))?.0
    };
    for (group, at, id) in added.tags {
        cx.note_added(&Cx::key(group, &at), id);
    }
    // What is made of the player's disc says so, and so does its map.
    if disc_mark::holds(job.source) {
        cx.set.add_raw(disc_mark::MARK.to_vec(), 4);
    }
    Ok(())
}

struct Parts {
    path: String,
    source: Source,
    atlas: Rgba,
}

fn parts(job: &Job<'_>) -> Result<Parts, Failure> {
    let path = path_of(job)?;
    shared_path(&path)?;
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not UTF-8 text: {e}"))?;
    let source = source::parse(text).map_err(|e| Failure {
        why: format!("{e:#}"),
        line: None,
    })?;
    let from = job.item.source.as_deref().unwrap_or("");
    let file = atlas_file(from, &source.atlas)?;
    let png = job.files.get(&file).ok_or_else(|| {
        format!("the model's atlas {file:?} is not in the package (name it as a `data` item)")
    })?;
    let atlas = texture::decode(png).map_err(|e| format!("{file}: {e:#}"))?;
    Ok(Parts {
        path,
        source,
        atlas,
    })
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    if is_brought(job.source) {
        // Whose bones it has is a map's to say: its own stand in for them.
        let mut source = file::read(job.source).map_err(|e| e.to_string())?;
        let path = path_of(job)?;
        check_vehicle_source(job, &source.take, &path)?;
        source.take.bones = None;
        file::plan(&source, leaf(&path), None).map_err(|e| e.to_string())?;
        return Ok(());
    }
    if names_vehicle(job) {
        return Err(VEHICLE_GLB.into());
    }
    let p = parts(job)?;
    content_kit::mesh::build(&p.source).map_err(|e| format!("{}: {e:#}", p.source.name))?;
    let (w, h) = (u32::from(source::atlas_size().0), u32::from(source::atlas_size().1));
    if (p.atlas.width, p.atlas.height) != (w, h) {
        return Err(format!(
            "the atlas is {}x{}, want {w}x{h}",
            p.atlas.width, p.atlas.height
        )
        .into());
    }
    Ok(())
}

pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    if is_brought(job.source) {
        return apply_brought(cx, job);
    }
    if names_vehicle(job) {
        return Err(VEHICLE_GLB.into());
    }
    let Parts {
        path,
        source,
        atlas,
    } = parts(job)?;
    let shading = cx.shading()?;
    let shared_at = shared_path(&path)?;
    for group in [b"bitm", b"shad", b"mode", b"hlmt"] {
        cx.check_free(&Cx::key(FourCC(*group), &path))?;
    }
    // The map's index gains room for the tags (a no-op after the first).
    kit::make_index_room(cx.set);
    let fresh = [b"phmo", b"nhdt"].map(|g| cx.find(&Cx::key(FourCC(*g), &shared_at)).is_none());
    let shared: Shared = kit::install_shared_at(cx.set, &shared_at, &shading.material.0, true)
        .map_err(|e| format!("{e:#}"))?;
    for ((group, id), fresh) in [(b"phmo", shared.physics), (b"nhdt", shared.hud)]
        .into_iter()
        .zip(fresh)
    {
        if fresh {
            cx.note_added(&Cx::key(FourCC(*group), &shared_at), id);
        }
    }
    let models: Models = kit::install_model(cx.set, shading, shared, &path, &source, &atlas)
        .map_err(|e| format!("{path}: {e:#}"))?;
    for (group, id) in [
        (b"bitm", models.bitmap),
        (b"shad", models.shader),
        (b"mode", models.render),
        (b"hlmt", models.model),
    ] {
        cx.note_added(&Cx::key(FourCC(*group), &path), id);
    }
    Ok(())
}

#[cfg(test)]
#[path = "model_brought_tests.rs"]
pub(crate) mod tests;
