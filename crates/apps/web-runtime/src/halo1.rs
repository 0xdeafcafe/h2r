//! Halo 1 in the browser (docs/apps/web-runtime/web-content.md, "Halo 1"):
//! the visitor's own Halo 1 disc ([`crate::extra`], kind 1) converted into
//! the data root's tag store by the converter `h2 import halo1` runs
//! (`h1_import::import::import_discs`), so the game lists and loads the
//! levels as it does natively. Nothing from the disc is served or baked.
//!
//! The disc is read in place through its shared block cache
//! (`h1_import::disc::DiscRef::Reader`), one map at a time; the converted
//! tags go to the data root's file system (`hostfs`, under
//! `content::store::tags_root`), not into the machine's memory.
//!
//! The import needs Halo 2's tags extracted into that store (its levels name
//! Halo 2 templates by key): when they are not, it stops with that error
//! named ([`missing_halo2`]) and converts nothing. A disc that is not Halo 1,
//! or a map that does not convert, is a named error or a refused level in
//! the summary, never a quiet fallback.

use crate::extra::{ExtraDiscs, Kind};
use h1_import::disc::DiscRef;
use h1_import::import::{Request, Summary, halo2_extracted, import_discs};
use std::path::Path;

/// What a conversion did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Converted {
    /// Levels the game lists.
    pub entered: usize,
    /// Levels the store lists with errors, not to the game.
    pub refused: usize,
}

impl Converted {
    fn of(sum: &Summary) -> Self {
        Self { entered: sum.entered(), refused: sum.refused() }
    }

    /// The outcome as a console line.
    pub fn line(&self) -> String {
        match self.refused {
            0 => format!("Halo 1: {} levels converted", self.entered),
            n => format!(
                "Halo 1: {} levels converted, {n} not listed (the import log names why)",
                self.entered
            ),
        }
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

/// Convert the Halo 1 disc of `extras` into the store under `data`, `say`
/// carrying the import's console lines. `halo2` is Halo 2's disc, for the
/// campaign's script tables. `Ok(None)` when the page gave no Halo 1 disc.
pub fn convert(
    extras: &ExtraDiscs,
    halo2: &DiscRef,
    data: &Path,
    say: &mut dyn FnMut(String),
) -> Result<Option<Converted>, String> {
    let Some(halo1) = disc(extras) else {
        return Ok(None);
    };
    let tags = content::store::tags_root(data);
    if !halo2_extracted(&tags) {
        return Err(missing_halo2(&tags));
    }
    // The disc and Halo 2's are `DiscRef`s: the request's paths are unread.
    let request = Request {
        iso: None,
        ce: &[],
        data,
        h2_disc: Path::new(""),
        force: false,
        only: &[],
        need_halo2: true,
        dry_run: false,
        verify_memo: false,
    };
    let sum = import_discs(&request, Some(halo1), halo2, say)
        .map_err(|e| format!("Halo 1: not converted: {e:#}"))?;
    Ok(Some(Converted::of(&sum)))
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
        let r = convert(&ExtraDiscs::none(), &halo2(), Path::new("/data"), &mut |l| said.push(l));
        assert_eq!(r, Ok(None));
        assert!(said.is_empty());
    }

    #[test]
    fn a_store_without_halo_2_is_a_named_error() {
        let extras = ExtraDiscs::none().with(Kind::Halo1, BytesDisc(vec![0; 16]));
        // An empty file system holds no `extract.toml`.
        let e = convert(&extras, &halo2(), Path::new("/no-such-data-root"), &mut |_| {}).unwrap_err();
        assert!(e.contains("Halo 2's tags are not extracted"), "{e}");
        assert!(e.contains("tags"), "{e}");
    }

    #[test]
    fn the_outcome_line_counts_levels_and_names_the_refused() {
        assert_eq!(Converted { entered: 3, refused: 0 }.line(), "Halo 1: 3 levels converted");
        assert!(Converted { entered: 2, refused: 1 }.line().contains("1 not listed"));
    }
}
