//! The Multiplayer Map Pack in the browser (docs/apps/web-runtime/web-content.md,
//! "The Map Pack"): `h2 import-mappack`'s install onto the memory hard
//! disk. The disc is the visitor's own second file ([`crate::extra`]).
//!
//! The same plan runs as natively (`mappack_layout::Plan`, `layout`: one
//! package a map, a signed `ContentMeta.xbx`, a version 2 `patch.lvl`).
//! What differs is where the map goes: `T:\$c\<offer>\<map>.map` on
//! Partition1 is a read-only stream node
//! ([`vfs::MemoryBackend::mount_stream`]) over the map's bytes on the
//! disc, so the 430 MB never enter memory or the kept saves; only the
//! small generated files are written. The game lists the packages as it
//! does on a console: it finds each `patch.lvl` under `$c`.

use crate::extra::{ExtraDiscs, Kind};
use crate::storage::Storage;
use mappack_layout::{CONTENT_META_NAME, HALO2_TITLE, PATCH_V2, Plan};
use std::sync::Arc;
use vfs::{Backend, MemoryBackend, StreamFile};

/// What an install put in.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// Each map's file stem, in disc order.
    pub maps: Vec<String>,
    /// Bytes written into memory: the small files.
    pub written: u64,
    /// Bytes the maps read in place from the disc.
    pub streamed: u64,
}

impl Installed {
    pub fn line(&self) -> String {
        format!(
            "map pack: {} maps ({} MB on the disc, {} kB in memory)",
            self.maps.len(),
            self.streamed / 1_000_000,
            self.written / 1_000
        )
    }
}

pub(crate) fn make_dirs(v: &mut MemoryBackend, path: &str) -> Result<(), String> {
    let mut at = String::new();
    for part in path.split('\\') {
        if !at.is_empty() {
            at.push('\\');
        }
        at.push_str(part);
        match v.create(&at, true, 0) {
            Ok(()) | Err(vfs::Error::ObjectNameCollision) => {}
            Err(e) => return Err(format!("{at}: {e:?}")),
        }
    }
    Ok(())
}

/// `bytes` as the file at `path`, replacing one a kept disk has from
/// the last visit.
pub(crate) fn put(v: &mut MemoryBackend, path: &str, bytes: &[u8]) -> Result<(), String> {
    let e = |e: vfs::Error| format!("{path}: {e:?}");
    match v.create(path, false, 0) {
        Ok(()) => {}
        Err(vfs::Error::ObjectNameCollision) => v.set_len(path, 0).map_err(e)?,
        Err(err) => return Err(e(err)),
    }
    v.write_at(path, 0, bytes).map_err(e)?;
    Ok(())
}

/// Install the map pack disc the page gave onto Partition1; `Ok(None)`
/// without one. Run every boot: what a kept disk already has is replaced.
pub fn install(extras: &ExtraDiscs, store: &Storage) -> Result<Option<Installed>, String> {
    let Some(reader) = extras.reader(Kind::MapPack) else {
        return Ok(None);
    };
    let name = Kind::MapPack.name();
    let mut iso = xiso::Xiso::open(StreamFile::whole(Arc::clone(&reader)).reader())
        .map_err(|e| format!("{name} disc: {e}"))?;
    let entries = iso.entries().map_err(|e| format!("{name} disc: {e}"))?;
    let plan = Plan::from_entries(&entries).map_err(|e| format!("{name} disc: {e:#}"))?;
    let packages = mappack_layout::layout(&mut iso, &plan, &|meta| {
        kernel::content::sign(meta, HALO2_TITLE).map_err(anyhow::Error::from)
    })
    .map_err(|e| format!("{name} disc: {e:#}"))?;
    store
        .volume(1, |v| {
            let mut done = Installed::default();
            for p in &packages {
                let dir = format!(
                    "TDATA\\{HALO2_TITLE:08X}\\{}\\{}",
                    vfs::CONTENT_DIR,
                    vfs::content_dir_name(p.offer)
                );
                make_dirs(v, &dir)?;
                for (file, bytes) in [(CONTENT_META_NAME, &p.meta), (PATCH_V2, &p.patch_lvl)] {
                    put(v, &format!("{dir}\\{file}"), bytes)?;
                    done.written += bytes.len() as u64;
                }
                // ContentImage.xbx: a few kB.
                for f in &p.extras {
                    let bytes = iso.read(f).map_err(|e| format!("{}: {e}", f.path))?;
                    put(
                        v,
                        &format!("{dir}\\{}", mappack_layout::file_name(f)),
                        &bytes,
                    )?;
                    done.written += bytes.len() as u64;
                }
                let (offset, len) = iso.file_range(&p.map);
                let file = mappack_layout::file_name(&p.map);
                v.mount_stream(
                    &format!("{dir}\\{file}"),
                    StreamFile {
                        reader: Arc::clone(&reader),
                        offset,
                        len,
                    },
                )
                .map_err(|e| format!("{dir}\\{file}: {e:?}"))?;
                done.streamed += len;
                done.maps.push(
                    file.trim_end_matches(".map")
                        .trim_end_matches(".MAP")
                        .to_owned(),
                );
            }
            Ok(done)
        })
        .map(Some)
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn log(line: &str) {
    crate::host::log_line(line);
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn log(line: &str) {
    eprintln!("{line}");
}

/// [`install`], its outcome on the console. A bad second disc leaves
/// Halo 2 running without it.
pub fn install_logged(extras: &ExtraDiscs, store: &Storage) {
    match install(extras, store) {
        Ok(Some(done)) => log(&done.line()),
        Ok(None) => {}
        Err(e) => log(&format!("map pack: not installed: {e}")),
    }
}
