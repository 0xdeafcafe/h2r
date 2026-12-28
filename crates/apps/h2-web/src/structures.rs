//! A level's ready-made structures, cut out for Studio's Library
//! (docs/apps/studio/structure-pack.md, "In the browser"): what
//! `h2 structures pack` builds on a computer, one level at a time. The page
//! runs these in a worker of their own and keeps what comes out in the
//! browser's own storage. It is the visitor's game's geometry and pictures,
//! each file marked as made from their disc, and goes nowhere else.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use level_read::pack_levels;
use serde::Serialize;

use super::buildings::{says, with_disc};
use super::editor::{path_arg, save};
use super::made_maps::files_of;
use super::{answer, registry};

/// Where the pack is written while a level is cut.
const PACK: &str = "/pack";

/// One file of the pack by its path in it. Their bytes are the binary
/// result, one after another.
#[derive(Serialize)]
struct Part {
    path: String,
    len: usize,
}

/// What the structures of `level` are kept under (`pack_levels::cut_key`):
/// `files` is a JSON list of `{name, handle, inside?}` with its map in it.
/// Answers the key.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_structures_key(files_ptr: *const u8, files_len: u32, level_ptr: *const u8, level_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, level) = unsafe { (path_arg(files_ptr, files_len), path_arg(level_ptr, level_len)) };
    answer(with_disc(&files, |disc| pack_levels::cut_key(disc, &level).map_err(|e| format!("{e:#}"))))
}

/// Cuts the structures of `level` out of `files`, as [`h2w_structures_key`]
/// takes them. The files of the pack go in the binary result; answers
/// `{structures, files: [{path, len}]}`. `h2w.heard` hears how far it is.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_structures_cut(files_ptr: *const u8, files_len: u32, level_ptr: *const u8, level_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, level) = unsafe { (path_arg(files_ptr, files_len), path_arg(level_ptr, level_len)) };
    let _ = registry();
    answer(with_disc(&files, |disc| {
        let words = |e: anyhow::Error| format!("{e:#}");
        let of = pack_levels::levels().map_err(words)?.into_iter().find(|l| l.name == level).map_or(0, |l| l.structures);
        says("Reading the level", 0, 0);
        let drawn = AtomicUsize::new(0);
        let portrait = |cut: &level_read::pack::Cut<'_>, p: &structure_pack::Proposal| {
            says("Cutting the structures", drawn.fetch_add(1, Ordering::Relaxed), of);
            level_read::pack::portrait(cut, p)
        };
        let structures = pack_levels::cut_level(disc, &level, Path::new(PACK), Some(&portrait)).map_err(words)?;
        let made = files_of(Path::new(PACK)).map_err(|e| e.to_string())?;
        let mut bytes = Vec::with_capacity(made.values().map(Vec::len).sum());
        let mut parts = Vec::with_capacity(made.len());
        for (path, one) in made {
            parts.push(Part { path, len: one.len() });
            bytes.extend_from_slice(&one);
        }
        save(bytes);
        Ok(serde_json::json!({ "structures": structures, "files": parts }))
    }))
}
