//! Convert the visitor's Halo 3 file through the native tag and scenario
//! importer. The page supplies a block reader, never a copy of the ISO.
use crate::extra::{ExtraDiscs, Kind};
use h3_import::DiscRef;
use h3_import::h3_store_console::Console;
use h3_import::h3_store_import::{Request, import_with_progress, playable_maps};
use h3_import::h3_store_level::ROW_FILES;
use std::path::Path;

pub fn disc(extras: &ExtraDiscs) -> Option<DiscRef> {
    extras.reader(Kind::Halo3).map(|reader| DiscRef::Reader {
        label: format!("{} disc", Kind::Halo3.name()),
        reader,
    })
}

fn selected_maps(iso: &DiscRef, only: &[String]) -> Result<Vec<String>, String> {
    let mut maps = playable_maps(iso).map_err(|e| format!("Halo 3: {e:#}"))?;
    if !only.is_empty() {
        maps.retain(|stem| only.iter().any(|name| stem.eq_ignore_ascii_case(name)));
        if maps.is_empty() {
            return Err(format!("Halo 3: no playable map {} on this disc", only.join(", ")));
        }
    }
    Ok(maps)
}

/// Stage only the converter's package inputs, under a private directory.
/// Paths come from the baked manifest, never from visitor-supplied names.
fn inputs(root: &Path) -> Result<(), String> {
    for &(package, entries) in crate::content::baked::BAKED {
        for &(relative, bytes) in entries {
            let name = format!("{package}/{relative}");
            if ROW_FILES.contains(&name.as_str())
                || (name.starts_with("halo3/levels/") && name.ends_with(".toml"))
            {
                let file = root.join(&name);
                hostfs::create_dir_all(file.parent().unwrap())
                    .and_then(|()| hostfs::write(&file, bytes))
                    .map_err(|e| format!("Halo 3: preparing {name}: {e}"))?;
            }
        }
    }
    Ok(())
}

/// Convert the Halo 3 disc of `extras` (those of `only`, or with none all its
/// maps) into the store under `data`, which holds Halo 2's tags from the import's first step
/// (`crate::imports`). `progress(done, total, stem)` as each map starts.
/// `Ok(None)` when the page gave no Halo 3 disc.
pub fn convert(
    extras: &ExtraDiscs,
    data: &Path,
    only: &[String],
    say: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<Option<String>, String> {
    let Some(iso) = disc(extras) else {
        return Ok(None);
    };
    let maps = selected_maps(&iso, only)?;
    let tags = content::store::tags_root(data);
    if !h1_import::import::halo2_extracted(&tags) {
        return Err(format!(
            "Halo 3: not converted: Halo 2's tags are not extracted into {} (the Halo 3 levels name Halo 2 templates by key)",
            tags.display()
        ));
    }
    let content = data.join("import-inputs/halo3");
    inputs(&content)?;
    let request = Request {
        iso: &iso,
        maps: &maps,
        data,
        content: &content,
        force: false,
        dry_run: false,
        verbose: false,
        // The browser has no folder beside the disc.
        loose: &[],
    };
    let summary = import_with_progress(&request, Console::default(), say, progress).map_err(|e| format!("Halo 3: {e:#}"))?;
    let entered = summary.maps.iter().filter(|m| m.level.entered).count();
    let kept = summary.maps.iter().filter(|m| m.skipped).count();
    let mut line = format!("Halo 3: {entered} levels converted, {kept} kept");
    let refused = summary
        .maps
        .iter()
        .filter(|m| !m.skipped && !m.level.entered)
        .map(|m| {
            format!(
                "{} ({})",
                m.stem,
                m.failed.as_deref().unwrap_or("see import.log")
            )
        })
        .collect::<Vec<_>>();
    if !refused.is_empty() {
        return Err(format!("{line}, not listed: {}", refused.join(", ")));
    }
    let errors = summary.rejection_count();
    if errors > 0 {
        line.push_str(&format!(
            ", {errors} conversion errors (see tags/halo3/import.log)"
        ));
    }
    Ok(Some(line))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::BytesDisc;
    use h3_import::fixtures::{RETAIL_MISSIONS, RETAIL_MULTIPLAYER, fixture_disc, retail_listing};

    #[test]
    fn reads_playable_maps_from_the_extra_disc_and_reopens_it() {
        let extras =
            ExtraDiscs::none().with(Kind::Halo3, BytesDisc(fixture_disc(&retail_listing())));
        let source = disc(&extras).unwrap();
        let maps = playable_maps(&source).unwrap();
        assert!(maps.iter().any(|s| s == "010_jungle"));
        assert!(maps.iter().any(|s| s == "100_citadel"));
        assert_eq!(maps.len(), RETAIL_MULTIPLAYER.len() + RETAIL_MISSIONS.len());
        assert_eq!(
            h3_import::h3_store_import::disc_maps(&source).unwrap(),
            [RETAIL_MULTIPLAYER.as_slice(), RETAIL_MISSIONS.as_slice()].concat()
        );
        assert_eq!(
            selected_maps(&source, &["Guardian".to_owned()]).unwrap(),
            ["guardian"]
        );
        assert!(selected_maps(&source, &["mainmenu".to_owned()]).is_err());
        assert!(disc(&ExtraDiscs::none()).is_none());
    }

    #[test]
    fn a_store_without_halo_2s_tags_is_a_named_error_and_starts_no_map() {
        let extras =
            ExtraDiscs::none().with(Kind::Halo3, BytesDisc(fixture_disc(&retail_listing())));
        let mut started = 0;
        let e = convert(&extras, Path::new("/no-such-data-root"), &[], &mut |_| {}, &mut |_, _, _| started += 1).unwrap_err();
        assert!(e.starts_with("Halo 3: not converted: Halo 2's tags are not extracted"), "{e}");
        assert_eq!(started, 0);
        assert_eq!(convert(&ExtraDiscs::none(), Path::new("/x"), &[], &mut |_| {}, &mut |_, _, _| {}), Ok(None));
    }

    #[test]
    fn baked_inputs_supply_the_native_sandbox_and_level_readers() {
        let root = tempfile::tempdir().unwrap();
        inputs(root.path()).unwrap();
        h3_import::h3_store_level::Rows::read(root.path()).unwrap();
        for stem in RETAIL_MULTIPLAYER {
            h3_import::h3_store_level::content_of(root.path(), stem).unwrap();
        }
    }
}
