//! `h2 structures pack`: builds the player's pack of structures from their
//! own disc (docs/apps/studio/structure-pack.md, "The pack").
//!
//! The pack is a package of the data directory, and every file of it with
//! the disc's geometry or pictures in it is marked, so it never leaves the
//! machine. The same disc and recipes give the same bytes.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use building_kit::{Library, Style};
use content::disc_mark;
use content::store::write_atomic;
use content_hash::Hasher;
use editor_core::MapSource;
use level_read::structures;
use structure_import::Picture;
use structure_pack::pack::{INDEX, PACKAGE, Row, Summary, file_of, picture_of};
use structure_pack::recipe::{LevelRow, Recipe};
use structure_pack::{Index, Packed, Placements, Proposal, Recipes, placed, take};

use super::structures_cmd::{HELP, committed_or, side_by_side};
use super::structures_look::Looks;
use super::structures_sheet::{Drawn, METRES, counted};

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

#[derive(Debug, Default, PartialEq)]
struct Opts {
    levels: Vec<String>,
    only: Vec<String>,
    recipes: Option<PathBuf>,
    data: Option<PathBuf>,
    disc: Option<PathBuf>,
}

impl Opts {
    /// Whether it builds the whole pack.
    fn whole(&self) -> bool {
        self.levels.is_empty() && self.only.is_empty()
    }
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let mut args = args.into_iter();
    let mut o = Opts::default();
    while let Some(a) = args.next() {
        let mut value = |what: &str| args.next().with_context(|| format!("{a} needs {what}"));
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--only" => o.only.push(value("KEY")?),
            "--recipes" => o.recipes = Some(value("FILE")?.into()),
            "--data" => o.data = Some(value("DIR")?.into()),
            "--disc" => o.disc = Some(value("ISO")?.into()),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => o.levels.push(a.to_ascii_lowercase()),
        }
    }
    Ok(o)
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let o = parse(args)?;
    let data = o
        .data
        .clone()
        .unwrap_or_else(content::store::default_data_root);
    let dir = data.join(workspace::PACKAGES_DIR).join(PACKAGE);
    hud_kit::preview::guard(&dir)?;
    let recipes = with_used(committed_or(o.recipes.as_deref())?, &data);
    let wanted = wanted(&recipes, &o)?;
    let disc = o.disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
    let source = MapSource::open(&disc)?;

    let start = Instant::now();
    let done = side_by_side(wanted.len(), |i| {
        let (level, structures) = &wanted[i];
        one(&source, level, structures, &dir)
    });
    let (mut rows, mut failed) = (Vec::new(), Vec::new());
    for ((level, _), done) in wanted.iter().zip(done) {
        match done {
            Ok(done) => rows.extend(done),
            Err(e) => {
                eprintln!("{}: {e:#}", level.name);
                failed.push(level.name.as_str());
            }
        }
    }
    print!("{}", report(&rows));
    // What did not read keeps the structures it had.
    let mut index = if o.whole() && failed.is_empty() {
        Index::default()
    } else {
        had(&dir)
    };
    index.renew(rows);
    in_order(&mut index, &recipes);
    finish(&dir, &index)?;
    println!(
        "{} in {}",
        counted(index.structures.len(), "structure"),
        dir.display()
    );
    eprintln!("{:.1} s", start.elapsed().as_secs_f32());
    if failed.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("could not read {}", failed.join(", ")))
    }
}

/// The recipes with those the player's own levels use, which may come from
/// someone else's file.
fn with_used(mut recipes: Recipes, data: &Path) -> Recipes {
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

/// Which structures to build, by level, in the file's order.
fn wanted<'a>(recipes: &'a Recipes, o: &Opts) -> Result<Vec<(&'a LevelRow, Vec<&'a Recipe>)>> {
    if let Some(missing) = o.levels.iter().find(|l| recipes.level(l).is_none()) {
        bail!("the recipe file has no level {missing}");
    }
    let has = |key: &String| recipes.structures.iter().any(|s| s.key == *key);
    if let Some(missing) = o.only.iter().find(|key| !has(key)) {
        bail!("the recipe file has no structure {missing}");
    }
    let mut out = Vec::new();
    for level in &recipes.levels {
        if !o.levels.is_empty() && !o.levels.contains(&level.name) {
            continue;
        }
        let here = recipes
            .structures
            .iter()
            .filter(|s| s.level == level.name && (o.only.is_empty() || o.only.contains(&s.key)));
        let here: Vec<&Recipe> = here.collect();
        if !here.is_empty() {
            out.push((level, here));
        }
    }
    if out.is_empty() {
        bail!("the recipe file has no structures there; `h2 structures find` proposes some");
    }
    Ok(out)
}

/// Cuts a level's structures and writes their files.
fn one(source: &MapSource, row: &LevelRow, recipes: &[&Recipe], dir: &Path) -> Result<Vec<Row>> {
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
        let cut = side_by_side(here.len(), |i| {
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
        let files = side_by_side(pictures.len(), |i| texture(dir, &pictures[i].1));
        let mut textures = BTreeMap::new();
        for ((material, _), file) in pictures.iter().zip(files) {
            textures.insert(*material, file?);
        }

        let drawn = Drawn {
            level,
            words: &words,
            colours: &looks.colours(shaders),
        };
        let written = side_by_side(cut.len(), |i| -> Result<Row> {
            let p = &cut[i];
            let packed = Packed::new(level, p, &row.title, &|m| textures.get(&m).cloned());
            let key = &p.recipe.key;
            write_atomic(&dir.join(file_of(key)), &disc_mark::seal(&packed.encode()))?;
            let png = marked(&drawn.portrait(p).png()?)?;
            write_atomic(&dir.join(picture_of(key)), &png)?;
            Ok(packed.row())
        });
        for ((i, _), row) in here.iter().zip(written) {
            rows[*i] = Some(row?);
        }
    }
    Ok(rows.into_iter().flatten().collect())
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

/// The list of the pack that is there, empty if it does not read.
fn had(dir: &Path) -> Index {
    let Ok(file) = std::fs::read(dir.join(INDEX)) else {
        return Index::default();
    };
    let read = disc_mark::open(&file)
        .map_err(|e| e.to_string())
        .and_then(|list| Index::decode(list).map_err(|e| e.to_string()));
    read.unwrap_or_else(|why| {
        eprintln!("the pack that is there is left out: {why}");
        Index::default()
    })
}

/// In the recipe file's order, then by key, however the pack was built.
fn in_order(index: &mut Index, recipes: &Recipes) {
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
fn finish(dir: &Path, index: &Index) -> Result<()> {
    write_atomic(&dir.join(INDEX), &disc_mark::seal(&index.encode()))?;
    write_atomic(
        &dir.join(content::package::MANIFEST_FILE),
        MANIFEST.as_bytes(),
    )?;
    let package = workspace::Loaded::from_dir(dir)?;
    let lock = package.package.lock.to_toml();
    write_atomic(&dir.join(content::package::LOCK_FILE), lock.as_bytes())?;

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

/// What each structure is, and what is wrong with it.
fn report(rows: &[Row]) -> String {
    let mut out = String::new();
    for row in rows {
        let s = &row.summary;
        let [x, y, z] = s.size.map(|x| x * METRES);
        let _ = writeln!(
            out,
            "{} ({}, {}): {x:.0} by {y:.0} by {z:.0} m, {}, {} closed, {} left, {}",
            s.recipe.key,
            s.recipe.name,
            s.from,
            counted(s.triangles, "triangle"),
            counted(s.holes_closed, "hole"),
            s.holes_left,
            counted(s.joints, "joint")
        );
        for line in wrong(s) {
            let _ = writeln!(out, "  {line}");
        }
    }
    out
}

fn wrong(s: &Summary) -> Vec<String> {
    let mut out = Vec::new();
    if !s.missing.is_empty() {
        let names = s.missing.join(", ");
        let count = counted(s.missing.len(), "material");
        out.push(format!("{count} with no picture: {names}"));
    }
    if s.solid_faces == 0 && s.objects == 0 {
        out.push("collision: none".into());
    } else if s.open >= 1.0 {
        out.push(format!(
            "collision: {:.0} square units drawn can be walked through",
            s.open
        ));
    }
    if s.open_objects > 0 {
        out.push(format!(
            "collision: {} not solid",
            counted(s.open_objects, "object")
        ));
    }
    if s.parted > 0 {
        out.push(format!(
            "{} parted from the other half",
            counted(s.parted, "teleporter or device")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure_pack::Stand;

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|w| w.to_string()).collect()
    }

    fn recipe(key: &str, level: &str) -> Recipe {
        let text = format!(
            "format = 1\n[[level]]\nname = \"{level}\"\ntitle = \"One\"\nstyle = \"human\"\n\
             [[structure]]\nkey = \"{key}\"\nname = \"One\"\nlevel = \"{level}\"\nstyle = \"human\"\n\
             kind = \"base\"\nground = 0.0\ncut = [{{ rooms = [1] }}]\n"
        );
        Recipes::parse(&text).unwrap().structures.remove(0)
    }

    fn row(key: &str) -> Row {
        Row {
            summary: Summary {
                recipe: recipe(key, "lockout"),
                from: "Lockout".into(),
                size: [2.0, 3.0, 4.0],
                triangles: 1,
                objects: 0,
                holes_closed: 1,
                holes_left: 2,
                joints: 1,
                rims: 0,
                solid_faces: 0,
                ladders: 0,
                open: 0.0,
                open_objects: 1,
                things: Vec::new(),
                parted: 0,
                missing: vec!["glass".into()],
            },
            pictures: vec![format!("{TEXTURES}/{key}.png")],
        }
    }

    #[test]
    fn it_takes_levels_and_keys() {
        let o = parse(words(&[
            "Lockout", "--only", "a", "--only", "b", "--data", "d",
        ]))
        .unwrap();
        assert_eq!(
            (o.levels.clone(), o.only.clone()),
            (words(&["lockout"]), words(&["a", "b"]))
        );
        assert!(!o.whole() && parse(Vec::new()).unwrap().whole());
        assert!(parse(words(&["--only"])).is_err());
        assert!(parse(words(&["--out", "x"])).is_err());
    }

    #[test]
    fn a_level_or_a_key_that_is_not_there_is_said() {
        let mut recipes = Recipes::built_in().unwrap();
        recipes.structures = vec![recipe("a", "lockout"), recipe("b", "zanzibar")];
        let ask = |args: &[&str]| {
            let o = parse(words(args)).unwrap();
            let keys = |(_, s): (&LevelRow, Vec<&Recipe>)| s[0].key.clone();
            wanted(&recipes, &o).map(|w| w.into_iter().map(keys).collect::<Vec<_>>())
        };
        assert_eq!(ask(&["zanzibar"]).unwrap(), ["b"]);
        assert_eq!(ask(&["--only", "a"]).unwrap(), ["a"]);
        assert_eq!(ask(&[]).unwrap().len(), 2);
        assert!(ask(&["nowhere"]).is_err());
        assert!(ask(&["--only", "c"]).is_err());
        assert!(ask(&["lockout", "--only", "b"]).is_err());
    }

    #[test]
    fn a_structure_a_level_uses_is_built_too() {
        let t = tempfile::tempdir().unwrap();
        let mut used = Placements::default();
        let stand = Stand {
            at: [0.0; 3],
            turn: 0.0,
        };
        used.add(&recipe("theirs", "lockout"), stand);
        let dir = content::store::maps_dir(t.path()).join("yard/sources/yard");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(placed::FILE), used.to_toml()).unwrap();
        let recipes = with_used(Recipes::built_in().unwrap(), t.path());
        assert!(recipes.structures.iter().any(|r| r.key == "theirs"));
    }

    #[test]
    fn the_package_says_it_is_from_the_disc_and_keeps_only_what_it_lists() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        let put = |name: &str| write_atomic(&dir.join(name), b"x").unwrap();
        let index = Index {
            structures: vec![row("kept")],
            ..Index::default()
        };
        [file_of("kept"), picture_of("kept"), file_of("gone")]
            .iter()
            .for_each(|name| put(name));
        put("textures/kept.png");
        put("textures/gone.png");
        finish(dir, &index).unwrap();
        for (name, there) in [
            (file_of("kept"), true),
            (picture_of("kept"), true),
            ("textures/kept.png".into(), true),
            (file_of("gone"), false),
            ("textures/gone.png".into(), false),
        ] {
            assert_eq!(dir.join(&name).is_file(), there, "{name}");
        }
        let package = workspace::Loaded::from_dir(dir).unwrap();
        assert!(package.package.manifest.package.built_from_disc);
        assert_eq!(package.package.manifest.package.id, PACKAGE);
        assert_eq!(had(dir), index);

        let read =
            || [INDEX, "package.toml", "package.lock"].map(|f| std::fs::read(dir.join(f)).unwrap());
        let before = read();
        assert!(disc_mark::holds(&before[0]));
        finish(dir, &index).unwrap();
        assert_eq!(read(), before);
    }

    #[test]
    fn the_order_is_the_recipe_files_however_it_was_built() {
        let mut recipes = Recipes::built_in().unwrap();
        recipes.structures = vec![recipe("b", "lockout"), recipe("a", "lockout")];
        let mut index = Index::default();
        index.renew(["z", "a", "y", "b"].map(row).into());
        in_order(&mut index, &recipes);
        let keys = index.structures.iter().map(|r| &r.summary.recipe.key);
        assert_eq!(keys.collect::<Vec<_>>(), ["b", "a", "y", "z"]);
    }

    #[test]
    fn the_report_says_what_is_wrong() {
        let said = report(&[row("one")]);
        for part in [
            "one (One, Lockout): 6 by 9 by 12 m, 1 triangle, 1 hole closed, 2 left, 1 joint",
            "1 material with no picture: glass",
            "collision: none",
            "collision: 1 object not solid",
        ] {
            assert!(said.contains(part), "{part}\n{said}");
        }
    }

    #[test]
    fn a_picture_is_written_once_and_marked() {
        let t = tempfile::tempdir().unwrap();
        let picture = Picture {
            name: "wall".into(),
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };
        let name = texture(t.path(), &picture).unwrap();
        let renamed = Picture {
            name: "other".into(),
            ..picture
        };
        assert_eq!(texture(t.path(), &renamed).unwrap(), name);
        let file = std::fs::read(t.path().join(&name)).unwrap();
        assert!(disc_mark::holds(&file));
        let read = structure_import::picture::decode(&file, "wall").unwrap();
        assert_eq!(read.rgba, renamed.rgba);
    }
}
