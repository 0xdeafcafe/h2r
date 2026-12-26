//! The player's pack of structures, built from their own disc
//! (docs/apps/studio/structure-pack.md, "The pack").
//!
//! The pack is a package of the data directory, and every file of it with
//! the disc's geometry or pictures in it is marked, so it never leaves the
//! machine. The same disc and recipes give the same bytes.
//!
//! `h2 structures pack` builds it whole ([`cut`], then [`finish`]); Studio
//! adds what a level is about to use ([`add`]).
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use building_kit::{Library, Style};
use content::disc_mark;
use content::package::{LOCK_FILE, Lock, MANIFEST_FILE};
use content::store::write_atomic;
use content_hash::{Hasher, Sha256};
use editor_core::MapSource;
use structure_import::Picture;
use structure_pack::pack::{FOLDER, INDEX, Row, file_of, picture_of};
use structure_pack::recipe::{LevelRow, Recipe};
use structure_pack::{Index, Level, Packed, Placements, Proposal, Recipes, Words, placed, take};

use crate::looks::{Looks, Rgb};
use crate::{side_by_side, structures};

const MANIFEST: &str = "[package]
format = 1
id = \"disc-structures\"
name = \"Structures from your disc\"
description = \"Whole structures and their pieces, cut from the levels of your own disc.\"
built_from_disc = true

[[item]]
kind = \"data\"
source = \"structures.h2s\"
";
/// Where the materials' pictures are.
const TEXTURES: &str = "textures";
/// Structures of a level cut at once.
const AT_ONCE: usize = 4;

/// A level's structures as they are cut, for what draws them.
pub struct Cut<'a> {
    pub level: &'a Level,
    pub words: &'a Words,
    /// By material: its texture's average colour.
    pub colours: &'a [Option<Rgb>],
}

/// Draws a structure for the library, as a PNG.
pub type Portrait<'a> = &'a (dyn Fn(&Cut<'_>, &Proposal) -> Result<Vec<u8>> + Sync);

/// Cuts structures out of one level and writes their files to `dir`. One
/// with no `portrait` has no picture in the library.
pub fn cut(
    source: &MapSource,
    row: &LevelRow,
    recipes: &[&Recipe],
    dir: &Path,
    portrait: Option<Portrait<'_>>,
) -> Result<Vec<Row>> {
    let read = structures::level(source, &row.name, false)?;
    let mut looks = Looks::open(source, &row.name)?;
    let words = row.words();
    if let Some(r) = recipes.iter().find(|r| r.bsp as usize >= read.levels.len()) {
        bail!("{}: no structure BSP {}", r.key, r.bsp);
    }
    let mut rows: Vec<Option<Row>> = vec![None; recipes.len()];
    for (level, shaders) in read.levels.iter().zip(&read.shaders) {
        let here = recipes.iter().enumerate();
        let here: Vec<(usize, &Recipe)> = here
            .filter(|(_, r)| r.bsp == level.structure.bsp)
            .map(|(i, r)| (i, *r))
            .collect();
        if here.is_empty() {
            continue;
        }
        let library = Library::read(
            &Style::of_level(&row.name),
            std::slice::from_ref(&level.structure),
            &building_kit::Settings::default(),
        )?;
        let cut = side_by_side(AT_ONCE, here.len(), |i| {
            let recipe = here[i].1;
            let taken = take(level, recipe, &words);
            let mut p = Proposal::new(recipe.clone(), taken);
            p.close(level, &words, &library);
            p
        });
        if let Some(p) = cut.iter().find(|p| p.taken.faces.is_empty()) {
            bail!(
                "{}: nothing of the level is inside its volume",
                p.recipe.key
            );
        }

        let taken = cut.iter().flat_map(|p| {
            let patches = p.settled.closed.closed.iter().flat_map(|(_, p)| p);
            let patches = patches.flat_map(|p| p.faces.iter().map(|f| f.face.material));
            let own = p.taken.faces.iter().map(|f| f.face.material);
            own.chain(patches)
        });
        let used: BTreeSet<u16> = taken.collect();
        let mut pictures = Vec::new();
        for material in used {
            let name = &level.structure.materials[usize::from(material)].name;
            let shader = shaders[usize::from(material)];
            if let Some(picture) = looks.picture(shader, name) {
                pictures.push((material, picture));
            }
        }
        let files = side_by_side(AT_ONCE, pictures.len(), |i| texture(dir, &pictures[i].1));
        let mut textures = BTreeMap::new();
        for ((material, _), file) in pictures.iter().zip(files) {
            textures.insert(*material, file?);
        }

        let colours = match portrait {
            Some(_) => looks.colours(shaders),
            None => Vec::new(),
        };
        let seen = Cut {
            level,
            words: &words,
            colours: &colours,
        };
        let written = side_by_side(AT_ONCE, cut.len(), |i| -> Result<Row> {
            let p = &cut[i];
            let packed = Packed::new(level, p, &row.title, &|m| textures.get(&m).cloned());
            let key = &p.recipe.key;
            write_atomic(&dir.join(file_of(key)), &disc_mark::seal(&packed.encode()))?;
            if let Some(portrait) = portrait {
                let png = marked(&portrait(&seen, p)?)?;
                write_atomic(&dir.join(picture_of(key)), &png)?;
            }
            Ok(packed.row())
        });
        for ((i, _), row) in here.iter().zip(written) {
            rows[*i] = Some(row?);
        }
    }
    Ok(rows.into_iter().flatten().collect())
}

/// Adds `recipes` to the pack of the data directory `data`, and makes the
/// pack when there is none. One it has already, cut the same way, stays as
/// it is. Answers how many it cut.
pub fn add(source: &MapSource, data: &Path, recipes: &[Recipe]) -> Result<usize> {
    let known = Recipes::built_in().map_err(|e| anyhow!("the committed levels: {e}"))?;
    let _held = hold(data)?;
    let dir = data.join(FOLDER);
    let mut index = had(&dir)?;
    let missing = missing(&index, recipes);
    if missing.is_empty() {
        return Ok(0);
    }
    let mut rows = Vec::new();
    let levels: BTreeSet<&str> = missing.iter().map(|r| r.level.as_str()).collect();
    for name in levels {
        let row = known
            .level(name)
            .with_context(|| format!("no structure is cut from a level called {name}"))?;
        let here: Vec<&Recipe> = missing
            .iter()
            .copied()
            .filter(|r| r.level == name)
            .collect();
        rows.extend(cut(source, row, &here, &dir, None).with_context(|| name.to_owned())?);
    }
    index.renew(rows);
    finish(&dir, &index)?;
    Ok(missing.len())
}

/// Those of `recipes` the pack lacks, or has cut another way, each once.
fn missing<'a>(index: &Index, recipes: &'a [Recipe]) -> Vec<&'a Recipe> {
    let mut out: Vec<&Recipe> = Vec::new();
    for r in recipes {
        let has = index
            .get(&r.key)
            .is_some_and(|row| row.summary.recipe.cuts_as(r));
        if !has && out.iter().all(|o| o.key != r.key) {
            out.push(r);
        }
    }
    out
}

/// The pack of `data`, held against another process that would write it.
/// It is let go when the file is dropped.
pub fn hold(data: &Path) -> Result<File> {
    let at = data.join(FOLDER).with_extension("lock");
    let open = || -> std::io::Result<File> {
        if let Some(dir) = at.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&at)?;
        file.lock()?;
        Ok(file)
    };
    open().with_context(|| at.display().to_string())
}

/// The recipes with those the player's own levels use, which may come from
/// someone else's file or from the palettes.
pub fn with_used(mut recipes: Recipes, data: &Path) -> Recipes {
    let folders = |dir: &Path| {
        let read = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut found: Vec<PathBuf> = read.map(|e| e.path()).filter(|p| p.is_dir()).collect();
        found.sort();
        found
    };
    for package in folders(&content::store::maps_dir(data)) {
        for level in folders(&package.join("sources")) {
            let file = level.join(placed::FILE);
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            match Placements::parse(&text) {
                Ok(used) => {
                    for r in used.recipes {
                        let known = recipes.structures.iter().any(|had| had.key == r.key);
                        if !known && recipes.level(&r.level).is_some() {
                            recipes.structures.push(r);
                        }
                    }
                }
                Err(e) => eprintln!("{}: {e}", file.display()),
            }
        }
    }
    recipes
}

/// Writes a material's picture, named by what is in it: levels share most
/// of theirs, and one that is there already is the same.
fn texture(dir: &Path, picture: &Picture) -> Result<String> {
    let mut hash = Hasher::default();
    hash.update(&picture.width.to_le_bytes());
    hash.update(&picture.height.to_le_bytes());
    hash.update(&picture.rgba);
    let name = format!("{TEXTURES}/{}.png", hash.finish());
    let file = dir.join(&name);
    if !file.is_file() {
        let png = structure_import::picture::encode_png(picture)?;
        write_atomic(&file, &marked(&png)?)?;
    }
    Ok(name)
}

fn marked(png: &[u8]) -> Result<Vec<u8>> {
    disc_mark::seal_png(png).context("a picture was not written as a PNG")
}

/// The list of the pack that is there: empty with none, an error for one
/// that does not read.
pub fn had(dir: &Path) -> Result<Index> {
    let at = dir.join(INDEX);
    let file = match std::fs::read(&at) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Index::default()),
        Err(e) => return Err(e).with_context(|| at.display().to_string()),
    };
    let unread = |why: String| {
        anyhow!(
            "{} does not read ({why}): `h2 structures pack` builds it again",
            at.display()
        )
    };
    let list = disc_mark::open(&file).map_err(|e| unread(e.to_string()))?;
    Index::decode(list).map_err(|e| unread(e.to_string()))
}

/// In the recipe file's order, then by key, however the pack was built.
pub fn in_order(index: &mut Index, recipes: &Recipes) {
    let mut place = BTreeMap::new();
    for (i, r) in recipes.structures.iter().enumerate() {
        place.insert(r.key.as_str(), i);
    }
    index.structures.sort_by_cached_key(|r| {
        let key = &r.summary.recipe.key;
        (
            place.get(key.as_str()).copied().unwrap_or(usize::MAX),
            key.clone(),
        )
    });
}

/// Writes the list and the package round it, and removes what the list no
/// longer names.
pub fn finish(dir: &Path, index: &Index) -> Result<()> {
    let list = disc_mark::seal(&index.encode());
    write_atomic(&dir.join(INDEX), &list)?;
    write_atomic(&dir.join(MANIFEST_FILE), MANIFEST.as_bytes())?;
    let lock = Lock::new(BTreeMap::from([(INDEX.to_owned(), Sha256::of(&list))]));
    write_atomic(&dir.join(LOCK_FILE), lock.to_toml().as_bytes())?;

    let mut listed = BTreeSet::new();
    for row in &index.structures {
        let key = &row.summary.recipe.key;
        listed.extend([file_of(key), picture_of(key)]);
        listed.extend(row.pictures.iter().cloned());
    }
    for folder in ["structures", "pictures", TEXTURES] {
        let Ok(files) = std::fs::read_dir(dir.join(folder)) else {
            continue;
        };
        for file in files.flatten() {
            let name = format!("{folder}/{}", file.file_name().to_string_lossy());
            if !listed.contains(&name) {
                std::fs::remove_file(file.path())
                    .with_context(|| format!("remove {}", file.path().display()))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "pack_tests.rs"]
mod tests;
