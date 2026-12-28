//! Halo 1 in the browser (docs/apps/web-runtime/web-content.md, "Halo 1"):
//! the visitor's own Halo 1 disc ([`crate::extra`], kind 1) and loose Halo 1
//! PC and Custom Edition map folders ([`crate::sources`], the import's
//! Custom Edition folders) converted into
//! the data root's tag store by the converter `h2 import halo1` runs
//! (`h1_import::import::import_discs`), so the game lists and loads the
//! levels as it does natively. Nothing from the disc is served or baked.
//!
//! The disc is read in place through its shared block cache
//! (`h1_import::disc::DiscRef::Reader`), one map at a time; the converted
//! tags go to the data root's file system (`hostfs`, under
//! `content::store::tags_root`), not into the machine's memory.
//!
//! The import needs Halo 2's tags in that store (its levels name Halo 2
//! templates by key), which the import's first step extracts from the page's
//! Halo 2 disc (`crate::imports`, `crate::halo2_tags`). When they are not
//! there [`convert`] stops with that error named ([`missing_halo2`]). A disc that is not Halo 1,
//! or a map that does not convert, is a named error or a refused level in
//! the summary, never a quiet fallback.

use crate::extra::{ExtraDiscs, Kind};
use h1_import::disc::DiscRef;
use h1_import::import::{Request, Summary, halo2_extracted, import_discs_progress};
use std::path::{Path, PathBuf};

/// What a conversion did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Converted {
    /// Levels the game lists.
    pub entered: usize,
    /// Levels the store lists with errors, not to the game.
    pub refused: usize,
    /// Levels already converted by an earlier visit, left alone.
    pub kept: usize,
}

impl Converted {
    fn of(sum: &Summary) -> Self {
        let kept = sum
            .sources
            .iter()
            .filter(|s| matches!(s.result, h1_import::import::LevelResult::Skipped(_)))
            .count();
        Self { entered: sum.entered(), refused: sum.refused(), kept }
    }

    /// The outcome as a console line.
    pub fn line(&self) -> String {
        let mut line = format!("Halo 1: {} levels converted", self.entered);
        if self.kept > 0 {
            line.push_str(&format!(", {} already converted by an earlier visit and kept", self.kept));
        }
        if self.refused > 0 {
            line.push_str(&format!(", {} not listed (the import log names why)", self.refused));
        }
        line
    }
}

/// The error when Halo 2's tags are not in the data root's store.
pub fn missing_halo2(tags: &Path) -> String {
    format!(
        "Halo 1: not converted: Halo 2's tags are not extracted into {} (the Halo 1 levels name Halo 2 templates by key)",
        tags.display()
    )
}

/// The Halo 1 disc of `extras` as a disc to read, `None` without one.
pub fn disc(extras: &ExtraDiscs) -> Option<DiscRef> {
    extras.reader(Kind::Halo1).map(|reader| DiscRef::Reader {
        label: format!("{} disc", Kind::Halo1.name()),
        reader,
    })
}

/// Convert the Halo 1 disc of `extras` and the Custom Edition folders `ce`
/// (the loose map folders, [`crate::sources`]) into the store under `data`,
/// `say` carrying the import's console lines and `progress(done, total, stem)`
/// told as each level starts. `halo2` is Halo 2's disc, for the campaign's
/// script tables; its tags must be in the store (the import's first step).
/// `Ok(None)` when the page gave neither.
pub fn convert(
    extras: &ExtraDiscs,
    ce: &[PathBuf],
    halo2: &DiscRef,
    data: &Path,
    only: &[String],
    say: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<Option<Converted>, String> {
    let halo1 = disc(extras);
    if halo1.is_none() && ce.is_empty() {
        return Ok(None);
    }
    // The Halo 1 levels name Halo 2's templates by key.
    let tags = content::store::tags_root(data);
    if !halo2_extracted(&tags) {
        return Err(missing_halo2(&tags));
    }
    // The disc and Halo 2's are `DiscRef`s: the request's paths are unread.
    let request = Request {
        iso: None,
        ce,
        data,
        h2_disc: Path::new(""),
        force: false,
        only,
        need_halo2: true,
        dry_run: false,
        verify_memo: false,
    };
    let sum = import_discs_progress(&request, halo1, halo2, say, progress)
        .map_err(|e| format!("Halo 1: not converted: {e:#}"))?;
    Ok(Some(Converted::of(&sum)))
}

/// What the boot's conversion said, for the page: `Ok` the notice line, `Err`
/// the named error. `None` before it ran and when there was nothing to say.
static OUTCOME: std::sync::Mutex<Option<Result<String, String>>> = std::sync::Mutex::new(None);

/// The outcome of [`at_boot`], once.
pub fn take_outcome() -> Option<Result<String, String>> {
    OUTCOME.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn say_outcome(o: Result<String, String>) {
    let mut slot = OUTCOME.lock().unwrap_or_else(|e| e.into_inner());
    *slot = Some(match (slot.take(), o) {
        (None, result) => result,
        (Some(Ok(a)), Ok(b)) => Ok(format!("{a}\n{b}")),
        (Some(Ok(a) | Err(a)), Ok(b) | Err(b)) => Err(format!("{a}\n{b}")),
    });
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn log(line: &str) {
    crate::host::log_line(line);
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn log(line: &str) {
    eprintln!("{line}");
}

#[cfg(feature = "services")]
pub type Installed = crate::levels::Installed;
#[cfg(not(feature = "services"))]
pub type Installed = std::convert::Infallible;

/// List and serve the levels the store holds, before the VFS mounts: the
/// imports ran before the boot as their own steps (`crate::imports`,
/// `h2rt_import`); the boot converts nothing. An error listing them is
/// said through [`take_outcome`]; Halo 2 still boots.
///
/// Returns the level backend's inputs, `None` with no level in the store.
pub fn at_boot(
    data: &Path,
    halo2: std::sync::Arc<dyn vfs::ReadAt + Send + Sync>,
    store: &crate::storage::Storage,
    #[cfg(feature = "services")] set: &crate::content::Packages,
) -> Option<Installed> {
    let halo2 = halo2_disc(halo2);
    if let Err(e) = crate::data_root::sync() {
        log(&e);
        say_outcome(Err(e));
    }
    #[cfg(feature = "services")]
    {
        let level_serve = match crate::levels::prepare(data, halo2, set, store) {
            Ok(serve) => serve,
            Err(e) => {
                say_outcome(Err(format!("The map list was not made, so imported levels and Forge's maps are not in it: {e:#}")));
                return None;
            }
        };
        // Generated content is rebuilt from the store at every boot.
        let _ = store.take_changed();
        level_serve
    }
    #[cfg(not(feature = "services"))]
    {
        let _ = (data, halo2, store);
        None
    }
}

/// Halo 2's disc as the import reads it: the machine's shared reader.
pub fn halo2_disc(reader: std::sync::Arc<dyn vfs::ReadAt + Send + Sync>) -> DiscRef {
    DiscRef::Reader { label: "Halo 2 disc".into(), reader }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::BytesDisc;

    fn halo2() -> DiscRef {
        halo2_disc(std::sync::Arc::new(crate::storage::SharedDisc::new(BytesDisc(vec![0; 16]))))
    }

    #[test]
    fn no_halo_1_disc_converts_nothing_and_says_nothing() {
        let mut said = Vec::new();
        let r = convert(&ExtraDiscs::none(), &[], &halo2(), Path::new("/data"), &[], &mut |l| said.push(l), &mut |_, _, _| {});
        assert_eq!(r, Ok(None));
        assert!(said.is_empty());
    }

    #[test]
    fn a_store_without_halo_2s_tags_is_a_named_error_and_extracts_nothing() {
        let extras = ExtraDiscs::none().with(Kind::Halo1, BytesDisc(vec![0; 16]));
        let mut said = Vec::new();
        let e = convert(&extras, &[], &halo2(), Path::new("/no-such-data-root"), &[], &mut |l| said.push(l), &mut |_, _, _| {}).unwrap_err();
        assert_eq!(e, missing_halo2(&content::store::tags_root(Path::new("/no-such-data-root"))));
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn loose_map_folders_convert_without_a_halo_1_disc() {
        let ce = [PathBuf::from("/sources/h1pc"), PathBuf::from("/sources/h1pcce")];
        let e = convert(&ExtraDiscs::none(), &ce, &halo2(), Path::new("/no-such-data-root"), &[], &mut |_| {}, &mut |_, _, _| {}).unwrap_err();
        assert!(e.starts_with("Halo 1: not converted: Halo 2's tags are not extracted"), "{e}");
    }

    #[test]
    fn the_outcome_line_counts_levels_and_names_the_refused() {
        let c = Converted { entered: 3, ..Default::default() };
        assert_eq!(c.line(), "Halo 1: 3 levels converted");
        assert!(Converted { entered: 2, refused: 1, ..Default::default() }.line().contains("1 not listed"));
        let k = Converted { entered: 3, kept: 3, ..Default::default() }.line();
        assert!(k.contains("3 already converted by an earlier visit and kept"), "{k}");
    }
}

#[cfg(all(test, feature = "services"))]
mod boot_tests {
    use super::*;

    #[test]
    fn a_boot_with_no_kept_levels_says_nothing_and_serves_nothing() {
        let halo2 = std::sync::Arc::new(crate::storage::SharedDisc::new(crate::disc::BytesDisc(vec![0; 16])));
        let store = crate::storage::Storage::new(mappack_layout::HALO2_TITLE).unwrap();
        let data = std::env::temp_dir().join(format!("h2-web-empty-{}", std::process::id()));
        let packages = crate::services::content_set();
        assert!(at_boot(&data, halo2, &store, &packages).is_none());
        assert!(take_outcome().is_none());
    }
}
