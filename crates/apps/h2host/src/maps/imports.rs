//! The device seed is a fresh converter output, never a desktop data root.
//! Accept selected games and their shared Halo 2 tag dependencies only.
//! Paths are enumerated locally. The transfer marker supplies no paths.

use level_store::{LevelEntry, key::Game};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

const MARKER: &str = "device-imports";

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn stem(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn regular(path: &Path) -> io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(invalid(&format!(
            "expected a nonempty file at {}",
            path.display()
        )));
    }
    Ok(meta)
}

fn directory(path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(invalid(&format!(
            "expected a directory at {}",
            path.display()
        )));
    }
    Ok(())
}

fn text(path: &Path, limit: u64) -> io::Result<String> {
    if regular(path)?.len() > limit {
        return Err(invalid(&format!(
            "oversized import record at {}",
            path.display()
        )));
    }
    fs::read_to_string(path)
}

fn selection(marker: &str) -> io::Result<&'static [Game]> {
    let fields: Vec<_> = marker.split_ascii_whitespace().collect();
    match fields.as_slice() {
        ["v1", id, "halo1"] if hex(id, 32) => Ok(&[Game::Halo1]),
        ["v1", id, "halo3"] if hex(id, 32) => Ok(&[Game::Halo3]),
        ["v1", id, "halo1", "halo3"] if hex(id, 32) => Ok(&Game::ALL),
        _ => Err(invalid("invalid device-imports marker")),
    }
}

// Read the same canonical records the level builder uses. Recompute the
// digest before copying anything to catch a truncated transfer or stale
// entries in a reused staging directory.
fn validate(root: &Path, games: &[Game]) -> io::Result<()> {
    directory(root)?;
    if text(&root.join("repo.txt"), 128)?.lines().next() != Some("h2 tag repository") {
        return Err(invalid("missing Halo 2 repository header"));
    }
    regular(&root.join("extract.toml"))?;
    directory(&root.join("tags"))?;
    directory(&root.join("raw"))?;
    for &game in games {
        let dir = root.join(game.dir());
        directory(&dir)?;
        directory(&root.join("tags").join(game.dir()))?;
        directory(&dir.join("levels"))?;
        regular(&dir.join("sources.txt"))?;
        let revision = text(&dir.join("revision"), 128)?;
        let mut levels = BTreeMap::new();
        for file in fs::read_dir(dir.join("levels"))? {
            let path = file?.path();
            if path.extension().is_none_or(|ext| ext != "toml") {
                continue;
            }
            let record = text(&path, 16 << 20)?;
            let entry = LevelEntry::from_toml(&path.to_string_lossy(), &record)
                .map_err(io::Error::other)?;
            if !stem(&entry.stem)
                || path.file_stem().and_then(|s| s.to_str()) != Some(entry.stem.as_str())
                || !game.owns(&entry.scenario)
                || !safe_key(&entry.scenario.path)
                || entry
                    .variants
                    .iter()
                    .any(|(k, v)| !safe_key(&k.path) || !hex(v, 12))
            {
                return Err(invalid(&format!(
                    "invalid level entry at {}",
                    path.display()
                )));
            }
            levels.insert(entry.stem.clone(), entry);
        }
        let index = text(&dir.join("index"), 256 << 20)?;
        if levels.is_empty() || level_store::revision(&index, &levels) != revision.trim() {
            return Err(invalid(&format!("incomplete {} level store", game.dir())));
        }
    }
    Ok(())
}

fn safe_key(path: &str) -> bool {
    !path.contains(['/', ':', '\0']) && path.split('\\').all(|s| !matches!(s, "" | "." | ".."))
}

fn tag_name(name: &str) -> bool {
    let base = match name.rsplit_once('~') {
        Some((base, variant)) if hex(variant, 12) => base,
        _ => name,
    };
    base.rsplit_once('.').is_some_and(|(key, ext)| {
        !key.is_empty()
            && (hex(ext, 8)
                || (ext.len() == 4
                    && ext
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"!_-+".contains(&b))))
    })
}

fn bsp(name: &str) -> bool {
    name.rsplit_once("-bsp")
        .is_some_and(|(map, index)| stem(map) && index.parse::<u16>().is_ok())
}

// Only the importers' runtime outputs. Do not accept settings, package
// scripts, saves, source logs, build caches or arbitrary campaign files.
fn allowed(rel: &Path, dir: bool, games: &[Game]) -> bool {
    let h1 = games.contains(&Game::Halo1);
    let h3 = games.contains(&Game::Halo3);
    let parts: Vec<_> = rel.iter().map(|s| s.to_str().unwrap_or("")).collect();
    if parts
        .iter()
        .any(|s| s.is_empty() || s.starts_with('.') || s.contains([':', '\\']))
    {
        return false;
    }
    match parts.as_slice() {
        ["tags"] | ["tags", "tags" | "raw" | "maps"] => dir,
        [
            "tags",
            "repo.txt" | "extract.toml" | "assets.idx" | "groups.txt" | "strings.txt",
        ] => !dir,
        ["tags", "raw", prefix] => dir && hex(prefix, 2),
        ["tags", "raw", prefix, digest] => {
            !dir && hex(prefix, 2) && hex(digest, 64) && digest.starts_with(*prefix)
        }
        ["tags", "maps", name] => {
            !dir && name.rsplit_once('.').is_some_and(|(map, ext)| {
                stem(map) && matches!(ext, "txt" | "header" | "extents" | "skel" | "converted")
            })
        }
        ["tags", "tags", first, ..] => {
            let selected = Game::from_dir(first).is_none_or(|game| games.contains(&game));
            selected && (dir || tag_name(parts.last().unwrap()))
        }
        ["tags", game, tail @ ..] if games.iter().any(|g| g.dir() == *game) => match tail {
            [] | ["levels"] => dir,
            ["index" | "sources.txt" | "revision" | "converter"] => !dir,
            ["levels", name] if dir => stem(name),
            ["levels", name] => name.strip_suffix(".toml").is_some_and(stem),
            ["levels", name, file] => {
                !dir && stem(name)
                    && (level_store::PREVIEW_FILES.contains(file)
                        || *file == level_store::CLOUDS_FILE)
            }
            _ => false,
        },
        ["h1" | "campaigns" | "game-variants"]
        | ["campaigns", "halo1"]
        | ["campaigns", "halo1", "cards"] => dir && h1,
        ["h1", "weapon-glyphs.h1wg"] => !dir && h1,
        ["campaigns", "halo1", "cards", card] => {
            !dir && h1 && card.strip_suffix(".png").is_some_and(stem)
        }
        [
            "game-variants",
            "Halo 1 Rally.h2variant" | "Halo 1 Team Race.h2variant" | "Halo 1 Team Rally.h2variant",
        ] => !dir && h1,
        ["h3" | "lightmaps" | "materials"] => dir && h3,
        ["h3", "weapon-glyphs.h3wg"] => !dir && h3,
        ["materials" | "lightmaps", name] => dir && h3 && bsp(name),
        ["materials", name, "textures.h2tp" | "water.h2wp"] => !dir && h3 && bsp(name),
        ["lightmaps", name, file] => {
            !dir && h3
                && bsp(name)
                && (*file == "transport.h2gi"
                    || file.strip_suffix(".h2lm").is_some_and(|hash| hex(hash, 64)))
        }
        _ => false,
    }
}

/// Seed the selected store on the guest worker. Publish its receipt last
/// so an interrupted install resumes. Only tvOS may evict individual files
/// in a live store, so it always walks the seed to repair missing files.
pub(crate) fn install(from: &Path, to: &Path) -> io::Result<usize> {
    if from.is_symlink() || to.is_symlink() {
        return Err(invalid("device import root is a link"));
    }
    let source = from.join(MARKER);
    if !source.try_exists()? {
        return Ok(0);
    }
    let marker = text(&source, 128)?;
    let games = selection(&marker)?;
    let receipt = to.join(MARKER);
    let installed = boot::store_status::root(to);
    let keys = boot::finish_stamp::levels_index_path(to);
    if keys.parent().is_some_and(Path::is_symlink) {
        return Err(invalid("level index directory is a link"));
    }
    let current =
        text(&receipt, 128).as_deref().ok() == Some(marker.as_str()) && regular(&keys).is_ok();
    if !cfg!(target_os = "tvos")
        && current
        && directory(&installed).is_ok()
        && games.iter().all(|game| {
            let dir = installed.join(game.dir());
            directory(&dir).is_ok()
                && regular(&dir.join("revision")).is_ok()
                && directory(&dir.join("levels")).is_ok()
        })
    {
        return Ok(0);
    }
    validate(&boot::store_status::root(from), games)?;
    let copied = super::transfer(from, to, false, |rel, dir| {
        if !allowed(rel, dir, games) {
            return Ok(false);
        }
        // Player edits to variants are never replaced with the defaults.
        if !dir && rel.starts_with("game-variants") && to.join(rel).exists() {
            return Ok(false);
        }
        if !dir && rel.starts_with("tags/tags") {
            let mut magic = [0; 4];
            fs::File::open(from.join(rel)).and_then(|mut f| f.read_exact(&mut magic))?;
            if magic != *b"H2TG" {
                return Err(invalid("invalid loose tag in device import"));
            }
        }
        Ok(true)
    })?;
    if copied != 0 || !current {
        // Build from installed keys, including the other game if an earlier
        // transfer supplied it. A Mac's finish/ directory is never imported.
        boot::store_status::build_levels_index(to).map_err(io::Error::other)?;
        super::copy_atomic(&source, &receipt, None)?;
    }
    Ok(copied)
}

#[cfg(test)]
pub(crate) mod tests;
