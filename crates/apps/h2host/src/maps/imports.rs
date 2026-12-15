//! The device seed is a fresh converter output, never a desktop data root.
//! Accept selected games and their shared Halo 2 tag dependencies, and
//! custom map packages with the files their manifests name, only.
//! Paths are enumerated locally. The transfer marker supplies no paths.
//! ship/platform/pack-content.sh writes the seed.

use content::manifest::{MANIFEST_FILE, is_map_name, relative};
use level_store::{LevelEntry, key::Game};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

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

/// What a seed's marker selects: `v1 <id>`, then `halo1`, `halo3` and
/// `maps` (custom maps) in that order, at least one.
#[derive(Clone, Copy)]
struct Selection {
    games: &'static [Game],
    maps: bool,
}

fn selection(marker: &str) -> io::Result<Selection> {
    let fields: Vec<_> = marker.split_ascii_whitespace().collect();
    let bad = || invalid("invalid device-imports marker");
    let ["v1", id, rest @ ..] = fields.as_slice() else {
        return Err(bad());
    };
    if !hex(id, 32) {
        return Err(bad());
    }
    let (games, maps) = match rest {
        [games @ .., "maps"] => (games, true),
        games => (games, false),
    };
    let games: &'static [Game] = match games {
        [] if maps => &[],
        ["halo1"] => &[Game::Halo1],
        ["halo3"] => &[Game::Halo3],
        ["halo1", "halo3"] => &[Game::Halo1, Game::Halo3],
        _ => return Err(bad()),
    };
    Ok(Selection { games, maps })
}

/// The custom map packages of a seed: each package directory's name and
/// the files it may hold, its manifest and the files that names
/// (`content::Manifest::files`).
type Packages = BTreeMap<String, BTreeSet<PathBuf>>;

fn sha256(path: &Path) -> io::Result<content_hash::Sha256> {
    let mut file = fs::File::open(path)?;
    let mut hasher = content_hash::Hasher::default();
    let mut buf = vec![0; 1 << 20];
    loop {
        match file.read(&mut buf)? {
            0 => return Ok(hasher.finish()),
            n => hasher.update(&buf[..n]),
        }
    }
}

// Read every package's manifest as the game will and check that each file
// it names is there. With `hash`, check each against the manifest's hash
// too, so a stale map or a truncated transfer installs nothing.
fn packages(root: &Path, hash: bool) -> io::Result<Packages> {
    let dir = content::store::maps_dir(root);
    directory(&dir)?;
    let mut out = Packages::new();
    for entry in fs::read_dir(&dir)? {
        let name = entry?.file_name();
        let Some(name) = name.to_str().filter(|n| !n.starts_with('.')) else {
            continue;
        };
        if name == content::CACHE_DIR || !is_map_name(name) {
            return Err(invalid(&format!("invalid custom map name {name:?}")));
        }
        let package = dir.join(name);
        directory(&package)?;
        let manifest = text(&package.join(MANIFEST_FILE), 1 << 20)?;
        let manifest = content::Manifest::from_toml(&manifest)
            .map_err(|e| invalid(&format!("custom map {name}: {e}")))?;
        let mut files = BTreeSet::from([PathBuf::from(MANIFEST_FILE)]);
        for (file, want) in manifest.files() {
            let rel: PathBuf = relative(file)
                .map_err(|e| invalid(&format!("custom map {name}: {e}")))?
                .components()
                .filter(|c| matches!(c, Component::Normal(_)))
                .collect();
            let path = package.join(&rel);
            regular(&path)?;
            if hash && want.is_some_and(|want| sha256(&path).ok() != Some(want)) {
                return Err(invalid(&format!(
                    "custom map {name}: {file} does not match its manifest"
                )));
            }
            files.insert(rel);
        }
        out.insert(name.to_owned(), files);
    }
    if out.is_empty() {
        return Err(invalid("no custom maps in the device import"));
    }
    Ok(out)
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

// Only the importers' runtime outputs and the files custom map manifests
// name. Do not accept settings, package scripts, saves, source logs, build
// caches, Studio's map sources and receipts or arbitrary campaign files.
fn allowed(rel: &Path, dir: bool, games: &[Game], packages: &Packages) -> bool {
    let h1 = games.contains(&Game::Halo1);
    let h3 = games.contains(&Game::Halo3);
    let maps = !packages.is_empty();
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
        ["h3" | "materials"] => dir && h3,
        ["lightmaps"] => dir && (h3 || maps),
        ["h3", "weapon-glyphs.h3wg"] => !dir && h3,
        ["materials", name] => dir && h3 && bsp(name),
        ["lightmaps", name] => dir && (h3 || maps) && bsp(name),
        ["materials", name, "textures.h2tp" | "water.h2wp"] => !dir && h3 && bsp(name),
        // Halo 3's transport, and Halo 3's or a custom map's baked bundles.
        ["lightmaps", name, file] => {
            !dir && bsp(name)
                && ((h3 && *file == "transport.h2gi")
                    || ((h3 || maps)
                        && file.strip_suffix(".h2lm").is_some_and(|hash| hex(hash, 64))))
        }
        ["maps"] => dir && maps,
        ["maps", name, rest @ ..] => packages.get(*name).is_some_and(|files| {
            let rel: PathBuf = rest.iter().collect();
            match (rest.is_empty(), dir) {
                (true, _) => dir,
                (false, true) => files.iter().any(|f| *f != rel && f.starts_with(&rel)),
                (false, false) => files.contains(&rel),
            }
        }),
        _ => false,
    }
}

/// Seed the selected store and custom maps on the guest worker. Publish its
/// receipt last so an interrupted install resumes. Only tvOS may evict
/// individual files in a live store, so it always walks the seed to repair
/// missing files.
pub(crate) fn install(from: &Path, to: &Path) -> io::Result<usize> {
    if from.is_symlink() || to.is_symlink() {
        return Err(invalid("device import root is a link"));
    }
    let source = from.join(MARKER);
    if !source.try_exists()? {
        return Ok(0);
    }
    let marker = text(&source, 128)?;
    let Selection { games, maps } = selection(&marker)?;
    let receipt = to.join(MARKER);
    let installed = boot::store_status::root(to);
    let keys = boot::finish_stamp::levels_index_path(to);
    if keys.parent().is_some_and(Path::is_symlink) {
        return Err(invalid("level index directory is a link"));
    }
    let current = text(&receipt, 128).as_deref().ok() == Some(marker.as_str())
        && (games.is_empty() || regular(&keys).is_ok());
    // A current receipt has had every hash checked already.
    let carried = if maps { packages(from, !current)? } else { Packages::new() };
    if !cfg!(target_os = "tvos")
        && current
        && (games.is_empty() || directory(&installed).is_ok())
        && games.iter().all(|game| {
            let dir = installed.join(game.dir());
            directory(&dir).is_ok()
                && regular(&dir.join("revision")).is_ok()
                && directory(&dir.join("levels")).is_ok()
        })
        && carried.keys().all(|name| {
            regular(&content::store::maps_dir(to).join(name).join(MANIFEST_FILE)).is_ok()
        })
    {
        return Ok(0);
    }
    if !games.is_empty() {
        validate(&boot::store_status::root(from), games)?;
    }
    let copied = super::transfer(from, to, false, |rel, dir| {
        if !allowed(rel, dir, games, &carried) {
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
        // Custom maps need no index: the game lists <data>/maps at boot.
        if !games.is_empty() {
            boot::store_status::build_levels_index(to).map_err(io::Error::other)?;
        }
        super::copy_atomic(&source, &receipt, None)?;
    }
    Ok(copied)
}

#[cfg(test)]
pub(crate) mod tests;
