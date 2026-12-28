//! What every map of the disc can place, for Studio's palettes
//! (docs/apps/studio-web/web-editor.md, "What every map has"): what
//! `h2studio` reads with `level_read::palettes::read`, a map at a time. The
//! page runs each in a worker of its own, keeps what comes out in the
//! browser's own storage, and joins the parts once it has them all. It is
//! made of the visitor's game, and goes nowhere else.

use std::path::Path;

use hostfs::portable as fs;
use level_read::palettes::{self, Part};

use super::buildings::{MAPS, with_disc};
use super::editor::{page_region_key, path_arg, save};
use super::{answer, registry};

/// What the part of a map is kept under: the map as `h2w_tag_list_key` takes
/// it, and the reader that makes a part of it. Answers the key.
///
/// # Safety
/// `path_ptr..+path_len` is from `h2w_alloc` (or `path_len` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_palettes_key(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let path = unsafe { path_arg(path_ptr, path_len) };
    answer(page_region_key(handle, &path).map(|key| palettes::part_key(&key)))
}

/// Reads what the map `level` of `files` adds to the palettes, `files` as
/// `h2w_buildings_key` takes them. The part goes in the binary result;
/// answers how many bytes it is.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_palettes_part(files_ptr: *const u8, files_len: u32, level_ptr: *const u8, level_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, level) = unsafe { (path_arg(files_ptr, files_len), path_arg(level_ptr, level_len)) };
    let _ = registry();
    answer(with_disc(&files, |disc| {
        let part = palettes::part(disc, &level).and_then(|part| part.to_bytes());
        let bytes = part.map_err(|e| format!("{e:#}"))?;
        let len = bytes.len();
        save(bytes);
        Ok(len)
    }))
}

/// Makes the catalogue of the parts in `files`, which are named in the order
/// the disc has their maps. `names` is not read. The catalogue as JSON goes in
/// the binary result; answers `{maps, problems}`.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_palettes_join(files_ptr: *const u8, files_len: u32, _ptr: *const u8, _len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let files = unsafe { path_arg(files_ptr, files_len) };
    answer(with_disc(&files, |_| {
        let mut parts = Vec::new();
        let mut there: Vec<_> = fs::read_dir(Path::new(MAPS)).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        there.sort();
        for path in there {
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            parts.push(Part::from_bytes(&bytes).map_err(|e| format!("{e:#}"))?);
        }
        let found = palettes::join(parts, &forge::palette::names).map_err(|e| format!("{e:#}"))?;
        save(serde_json::to_vec(&found.catalogue).map_err(|e| e.to_string())?);
        Ok(serde_json::json!({ "maps": found.maps, "problems": found.problems }))
    }))
}
