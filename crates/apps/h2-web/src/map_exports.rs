//! What the page calls to build a map of the visitor's own
//! ([`crate::made_maps`]), a package on a level ([`crate::package_build`]), and
//! a level for the original Xbox ([`crate::xbox`]).

use std::io;
use std::path::Path;
use std::sync::Arc;

use hostfs::{MemFs, Overlay, ReadOnly};
use serde::Serialize;

use super::answer;
use super::buildings::{Blocks, MAPS, says};
use super::editor::{LevelFile, page_region, path_arg, save};
use super::{forge_maps, forge_variant};
use super::level_glb;
use super::made_maps::{self, Ask, Made};
use super::package_build::{self, Part as Run};
use super::xbox;

/// Studio's files, by the same path as in Studio.
const DATA: &str = "/data";

/// One file of an answer. Their bytes are the binary result, one after
/// another.
#[derive(Serialize)]
struct Part {
    path: String,
    len: usize,
}

#[derive(Serialize)]
struct Answer {
    name: String,
    notes: Vec<String>,
    files: Vec<Part>,
    gone: Vec<String>,
    /// The SHA-256 of the map itself, the first layer of its package, when it
    /// is among the files.
    layer: Option<String>,
}

#[derive(Serialize)]
struct BuiltLevel {
    row: workspace::one_level::LevelRow,
    parts: Vec<Run>,
}

#[derive(Serialize)]
struct ForXbox {
    check: workspace::xbox::Check,
    /// Whether the file is in the binary result.
    file: bool,
    of_disc: bool,
}

fn whole(file: &impl ReadOnly) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; file.size() as usize];
    let mut has = 0;
    while has < bytes.len() {
        match file.read_at(has as u64, &mut bytes[has..])? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => has += n,
        }
    }
    Ok(bytes)
}

/// Runs `job` over `files`, a JSON list of `{name, handle, inside?}`: those
/// under `/data/` are Studio's own and can be written, and the rest are the
/// disc's maps by their file name.
fn over<T>(files: &str, job: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let files: Vec<LevelFile> = serde_json::from_str(files).map_err(|e| e.to_string())?;
    let (own, maps): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|f| f.name.strip_prefix(DATA).is_some_and(|rest| rest.starts_with('/')));
    let mut disc = Overlay::new(Arc::new(MemFs::new()));
    for f in &maps {
        disc.add(&Path::new(MAPS).join(&f.name), Blocks::of(page_region(f)?)).map_err(|e| format!("{}: {e}", f.name))?;
    }
    hostfs::scoped(Arc::new(disc), || {
        for f in &own {
            let at = Path::new(&f.name);
            let put = |bytes: Vec<u8>| {
                at.parent().map_or(Ok(()), |folder| hostfs::create_dir_all(folder))?;
                hostfs::write(at, bytes)
            };
            whole(&page_region(f)?).and_then(put).map_err(|e| format!("{}: {e}", f.name))?;
        }
        job()
    })
}

/// Does `ask` (JSON, [`Ask`]) over `files`, which are Studio's own files that
/// the map has and every map of the disc. The files of Studio's it changed go
/// in the binary result; answers `{name, notes, files: [{path, len}], gone,
/// layer}`, each path from `/data` on. `h2w.heard` hears how far it is.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_map_build(files_ptr: *const u8, files_len: u32, ask_ptr: *const u8, ask_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, ask) = unsafe { (path_arg(files_ptr, files_len), path_arg(ask_ptr, ask_len)) };
    let _ = super::registry();
    answer(over(&files, || {
        let ask: Ask = serde_json::from_str(&ask).map_err(|e| e.to_string())?;
        let Made { name, notes, files, gone } = made_maps::run(&ask, Path::new(DATA), Path::new(MAPS), says)?;
        let layer = files.get(&format!("maps/{name}/{name}.map")).map(|map| super::scenario::sum(map).sha256);
        let path = |path: String| format!("{DATA}/{path}");
        let mut bytes = Vec::with_capacity(files.values().map(Vec::len).sum());
        let mut parts = Vec::with_capacity(files.len());
        for (at, one) in files {
            parts.push(Part { path: path(at), len: one.len() });
            bytes.extend_from_slice(&one);
        }
        save(bytes);
        Ok(Answer { name, notes, files: parts, gone: gone.into_iter().map(path).collect(), layer })
    }))
}

/// The map of the package `name` whole, out of its `files` as
/// [`h2w_map_build`] takes them, into the binary result. Answers its size.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_map_whole(files_ptr: *const u8, files_len: u32, name_ptr: *const u8, name_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, name) = unsafe { (path_arg(files_ptr, files_len), path_arg(name_ptr, name_len)) };
    answer(over(&files, || {
        let bytes = made_maps::whole(Path::new(DATA), &name)?;
        let len = bytes.len();
        save(bytes);
        Ok(len)
    }))
}

/// Writes the first BSP of the first file as a GLB in the binary result.
/// The other files are the shared caches, as with `h2w_scenario_open`.
///
/// # Safety
/// The file list and its length are from `h2w_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_structure_export(files_ptr: *const u8, files_len: u32, from_disc: u32) -> u32 {
    // SAFETY: the caller's contract.
    let files = unsafe { path_arg(files_ptr, files_len) };
    let _ = super::registry();
    answer(over(&files, || {
        let all: Vec<LevelFile> = serde_json::from_str(&files).map_err(|why| why.to_string())?;
        let first = all.first().ok_or("Open a level to export its structure")?;
        let source = scenario_edit::MapSource::file(Path::new(MAPS).join(&first.name));
        let (info, glb) = level_glb::export(&source, from_disc != 0)?;
        save(glb);
        Ok(info)
    }))
}

/// Builds the Forge variant at `variant_ptr` (what its file holds) for a round
/// of the game type `type` ([`forge_variant::build`]) into the first of `files`, which has the shared caches too, as
/// [`h2w_structure_export`] takes them. The whole map is the binary result.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_variant_build(files_ptr: *const u8, files_len: u32, variant_ptr: *const u8, variant_len: u32, type_ptr: *const u8, type_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, variant, game_type) = unsafe { (path_arg(files_ptr, files_len), path_arg(variant_ptr, variant_len), path_arg(type_ptr, type_len)) };
    let _ = super::registry();
    answer(over(&files, || {
        let all: Vec<LevelFile> = serde_json::from_str(&files).map_err(|why| why.to_string())?;
        let built = forge_variant::build(&variant, &game_type, |map| {
            let name = format!("{map}.map");
            all.iter().find(|f| f.name.eq_ignore_ascii_case(&name)).map(|f| scenario_edit::MapSource::file(Path::new(MAPS).join(&f.name)))
        })?;
        let bytes = built.len();
        save(built);
        Ok(serde_json::json!({ "bytes": bytes }))
    }))
}

/// Builds the package of `ask` (JSON, [`package_build::Ask`]) on the first map
/// of `files`, which has the disc's others and the packages' files too, as
/// [`h2w_map_build`] takes them.
/// The build's own bytes go in the binary result; answers `{row, parts}`, or
/// null when the package has nothing for the map. The parts are the built map:
/// runs of the page's file, and of those bytes ([`package_build::Part`]).
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_package_level(files_ptr: *const u8, files_len: u32, ask_ptr: *const u8, ask_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, ask) = unsafe { (path_arg(files_ptr, files_len), path_arg(ask_ptr, ask_len)) };
    let _ = super::registry();
    answer(over(&files, || {
        let ask: package_build::Ask = serde_json::from_str(&ask).map_err(|e| e.to_string())?;
        let all: Vec<LevelFile> = serde_json::from_str(&files).map_err(|e| e.to_string())?;
        let map = all.iter().find(|f| !f.name.starts_with(DATA)).ok_or("there is no map to build it on")?;
        let begins = page_region(map)?.begins();
        let level = package_build::level(&ask, &Path::new(MAPS).join(&map.name))?;
        Ok(level.map(|package_build::Level { row, built }| {
            let (parts, own) = built.map(|built| package_build::parts(&built, begins)).unwrap_or_default();
            save(own);
            BuiltLevel { row, parts }
        }))
    }))
}

/// Does what the game's lobby asks of Forge and Firefight (`ask`, JSON, [`forge_maps::Ask`])
/// over `files`, the maps of the disc. Answers [`forge_maps::Answer`], a built
/// package's files one after another in the binary result. `h2w.heard` hears
/// how far it is.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_forge_make(files_ptr: *const u8, files_len: u32, ask_ptr: *const u8, ask_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, ask) = unsafe { (path_arg(files_ptr, files_len), path_arg(ask_ptr, ask_len)) };
    let _ = super::registry();
    answer(over(&files, || {
        let ask: forge_maps::Ask = serde_json::from_str(&ask).map_err(|e| e.to_string())?;
        let (said, bytes) = forge_maps::run(ask, Path::new(MAPS), &content::store::tags_root(Path::new(DATA)), says);
        save(bytes);
        Ok(said)
    }))
}

/// Makes the level of `ask` (JSON, [`xbox::Ask`]) for the original Xbox, over
/// `files` as [`h2w_map_build`] takes them, into the binary result. Answers
/// `{check, file, of_disc}`; `file` is false when something stops it.
/// `h2w.heard` hears how far it is.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_xbox_make(files_ptr: *const u8, files_len: u32, ask_ptr: *const u8, ask_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, ask) = unsafe { (path_arg(files_ptr, files_len), path_arg(ask_ptr, ask_len)) };
    let _ = super::registry();
    answer(over(&files, || {
        let ask: xbox::Ask = serde_json::from_str(&ask).map_err(|e| e.to_string())?;
        let xbox::Made { check, bytes, of_disc } = xbox::make(&ask, Path::new(DATA), Path::new(MAPS), says)?;
        let file = bytes.is_some();
        save(bytes.unwrap_or_default());
        Ok(ForXbox { check, file, of_disc })
    }))
}

/// The room a tag is tried in, over the first of `files` (the level that is
/// open) and beside the shared maps, into the binary result
/// (docs/tools/try-range/try-range.md). `ask` is JSON, [`TryAsk`]. Answers its
/// size.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_try_range(files_ptr: *const u8, files_len: u32, ask_ptr: *const u8, ask_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, ask) = unsafe { (path_arg(files_ptr, files_len), path_arg(ask_ptr, ask_len)) };
    let _ = super::registry();
    answer(over(&files, || {
        let ask: TryAsk = serde_json::from_str(&ask).map_err(|e| e.to_string())?;
        let all: Vec<LevelFile> = serde_json::from_str(&files).map_err(|e| e.to_string())?;
        let level = all.first().ok_or("Open a level to try the tag in")?;
        let source = scenario_edit::MapSource::file(Path::new(MAPS).join(&level.name));
        let group = <[u8; 4]>::try_from(ask.group.as_bytes()).map_err(|_| format!("{} is no kind of tag", ask.group))?;
        let subject = tags::repo::TagKey::new(map::FourCC(group), ask.name);
        let wish = try_range::room::Wish { subject, driven: ask.driven, colours: ask.colours };
        let room = try_range::room::plain(&source, wish).map_err(|e| format!("Making the range: {e:#}"))?;
        let len = room.len();
        save(room);
        Ok(len)
    }))
}

/// What the room is made for: the tag by its four letters and its name.
#[derive(serde::Deserialize)]
struct TryAsk {
    group: String,
    name: String,
    driven: bool,
    colours: try_range::Colours,
}
