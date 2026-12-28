//! `h2 import halo1` into the tag store: the CLI over `h1-import`
//! (docs/games/h1/asset-store.md, "Import CLI"), and `h2 h1 store
//! status|errors`. The import itself, shared with the browser, is
//! `h1_import::import`; everything it exports answers here too.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use cli_help::Help;
use h1_store::Store;

pub use h1_import::import::*;

/// [`h1_import::import::import`], with the Halo 1 disc recorded as a
/// read-only input of the process (`safe_out::protect`) first. After an
/// import that wrote, the old converter's campaign maps of the levels the
/// store holds go ([`drop_converted_maps`]).
pub fn import(
    r: &Request,
    say_out: &mut dyn FnMut(String),
) -> Result<Summary> {
    import_told(r, say_out, &workspace::Told::default())
}

/// [`import`], with `told` as each level starts.
pub fn import_told(r: &Request, say_out: &mut dyn FnMut(String), told: &workspace::Told) -> Result<Summary> {
    let iso = r.iso.filter(|p| p.is_file());
    if let Some(p) = iso {
        crate::safe_out::protect(p);
    }
    let disc = |p: &Path| h1_import::disc::DiscRef::Path(p.to_owned());
    let sum = import_discs_until(r, iso.map(disc), &disc(r.h2_disc), say_out,
        &mut |done, total, stem| told.starts(done, total, stem), &|| told.cancelled())?;
    if !r.dry_run {
        for path in drop_converted_maps(r.data) {
            say_out(format!("removed {}: the store holds its level", path.display()));
        }
        // The images the import left nothing building (same-revision
        // duplicates, a replaced revision).
        let images = sweep_images(r.data);
        if images != 0 {
            say_out(format!("removed {images} level image(s) nothing builds any more"));
        }
    }
    Ok(sum)
}

/// [`workspace::level_sandbox::sweep_data`]: the level images nothing builds
/// any more after an import changed the store; their number.
pub fn sweep_images(data: &Path) -> usize {
    workspace::level_sandbox::sweep_data(data).len()
}

/// Removes `<data>/campaigns/halo1/<level>.map` and `h2/<level>.map`, the
/// old converter's output (docs/games/h1/asset-store.md, "Import CLI"),
/// for each Halo 1 campaign level the store holds: the game takes those
/// levels from the store, and the art takes their cards. The folder's
/// `campaign.toml`, `cards/`, `*.hud.toml`, `import.stamp` and
/// `import-timing.txt` stay. Returns the files removed.
pub fn drop_converted_maps(data: &Path) -> Vec<PathBuf> {
    use h1_store::key::Game;
    let dir = crate::h1_import::campaign_dir(data);
    let store = content::store::tags_root(data);
    let mut gone = Vec::new();
    for entry in h1_store::LevelEntry::list_in(Game::Halo1, &store) {
        if entry.kind != h1_store::LevelKind::Campaign {
            continue;
        }
        // The campaign list names a level by its scenario's name.
        let scenario = entry.scenario.path.rsplit('\\').next().unwrap_or(&entry.stem);
        let mut names = vec![entry.stem.to_ascii_lowercase(), scenario.to_ascii_lowercase()];
        names.dedup();
        for name in names {
            for path in [dir.join(format!("{name}.map")), dir.join("h2").join(format!("{name}.map"))] {
                if path.is_file() && std::fs::remove_file(&path).is_ok() {
                    gone.push(path);
                }
            }
        }
    }
    let _ = std::fs::remove_dir(dir.join("h2"));
    gone
}

pub static STORE_HELP: Help = Help {
    name: "h2 h1 store",
    usage: &["h2 h1 store status|errors [--data DIR]"],
    summary: "Show what the tag store holds of Halo 1, and the conversion errors it recorded.",
    commands: &[
        ("status", "the sources imported, the levels listed, the keys per group, the variants and the errors"),
        ("errors", "each conversion error with its key, and each level not listed with the keys its closure reaches"),
    ],
    options: &[("--data <DIR>", "the data root holding the store (default: h2's)")],
    sections: &[],
    examples: &["h2 h1 store status", "h2 h1 store errors"],
    see: &["docs/games/h1/asset-store.md"],
};

/// `h2 h1 store <sub>`.
pub fn run_store(args: &[String]) -> Result<()> {
    let Some((sub, rest)) = args.split_first() else {
        return Err(STORE_HELP.error("expected `status` or `errors`"));
    };
    if sub == "-h" || sub == "--help" {
        STORE_HELP.exit();
    }
    if !matches!(sub.as_str(), "status" | "errors") {
        return Err(STORE_HELP.error(format!("unknown store command {sub}")));
    }
    let mut data = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data" => data = Some(PathBuf::from(it.next().context("--data needs a directory")?)),
            "-h" | "--help" => STORE_HELP.exit(),
            other => return Err(STORE_HELP.unknown(other)),
        }
    }
    let data = data.unwrap_or_else(content::store::default_data_root);
    let root = content::store::tags_root(&data);
    let store = Store::open(&root).map_err(|e| anyhow!("{}: {e}", root.display()))?;
    match sub.as_str() {
        "status" => print!("{}", status_text(&store)),
        _ => print!("{}", errors_text(&store)),
    }
    Ok(())
}

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::STORE_HELP, &[]);
    }
}

#[cfg(test)]
mod converted_map_tests {
    use super::*;
    use h1_store::key::Game;

    /// A store level entry for the campaign level `stem`.
    fn enter(data: &Path, stem: &str) {
        let entry = h1_store::LevelEntry {
            stem: stem.to_owned(),
            kind: h1_store::LevelKind::Campaign,
            source: h1_store::SourceKind::Disc,
            sandbox: "h1".to_owned(),
            scenario: tags::repo::TagKey::new(map::FourCC(*b"scnr"), format!("halo1\\levels\\{stem}\\{stem}")),
            variants: Default::default(),
            info: Default::default(),
        };
        let levels = content::store::tags_root(data).join(Game::Halo1.dir()).join("levels");
        std::fs::create_dir_all(&levels).unwrap();
        std::fs::write(levels.join(format!("{stem}.toml")), entry.to_toml()).unwrap();
    }

    #[test]
    fn the_converted_maps_of_stored_levels_go_and_the_rest_stays() {
        let data = tempfile::tempdir().unwrap();
        let data = data.path();
        enter(data, "a10");
        assert_eq!(h1_store::LevelEntry::list_in(Game::Halo1, &content::store::tags_root(data)).len(), 1);
        let dir = crate::h1_import::campaign_dir(data);
        std::fs::create_dir_all(dir.join("h2")).unwrap();
        std::fs::create_dir_all(dir.join(content::names::CARDS_DIR)).unwrap();
        let kept = [
            dir.join("campaign.toml"),
            dir.join("cards/a10.png"),
            dir.join("a10.hud.toml"),
            dir.join("import.stamp"),
            dir.join("import-timing.txt"),
            // A level the store does not hold keeps its map.
            dir.join("b30.map"),
        ];
        for p in kept.iter().chain([&dir.join("a10.map"), &dir.join("h2/a10.map")]) {
            std::fs::write(p, b"x").unwrap();
        }
        let gone = drop_converted_maps(data);
        assert_eq!(gone, vec![dir.join("a10.map"), dir.join("h2/a10.map")]);
        for p in &kept {
            assert!(p.is_file(), "{} stays", p.display());
        }
        assert!(!dir.join("h2").exists(), "the emptied h2 folder goes");
        assert!(drop_converted_maps(data).is_empty(), "nothing left the second time");
    }
}
