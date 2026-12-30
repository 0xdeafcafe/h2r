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
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use building_kit::geom::{self, Vec3, cross, dot, sub};
use building_kit::picture::{ANYWHERE, Paint, Pane, View};
use building_kit::{Face, Library, MaterialKind, Style};
use content::disc_mark;
use content::package::{LOCK_FILE, Lock, MANIFEST_FILE};
use content::store::write_atomic;
use content_hash::Sha256;
use editor_core::MapSource;
use structure_pack::pack::{Drawn, FOLDER, INDEX, Row, Unreadable, file_of, picture_of};
use structure_pack::recipe::{LevelRow, Recipe};
use structure_pack::{Index, Kind, Level, Packed, Placements, Proposal, Recipes, Taken, Words, placed};

use crate::elsewhere::{Sources, Stood, Then};
use crate::looks::{Looks, Rgb, TEXTURES, keep};
use crate::ready::Stop;
use crate::side_by_side;
use crate::structures::Structures;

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

/// A portrait's pixels, and how high the eyes of who stands before it are.
const PORTRAIT: [usize; 2] = [1600, 900];
const EYES: f32 = 0.62;
const SKY: Rgb = [112, 124, 138];
/// A material whose texture could not be read.
const PLAIN: Rgb = [176, 172, 164];

/// What someone standing before a structure sees, in its materials' average
/// colours.
pub fn portrait(cut: &Cut<'_>, p: &Proposal) -> Result<Vec<u8>> {
    let mut pane = Pane::new(PORTRAIT, SKY);
    let (s, c) = p.recipe.front.to_radians().sin_cos();
    let height = p.recipe.ground + EYES;
    let view = View::standing([c, s, 0.0], height, p.taken.bounds, PORTRAIT);
    let mut draw = |face: &Face, has_back: bool| {
        let own = cut.colours.get(usize::from(face.material));
        let colour = own.copied().flatten().unwrap_or(PLAIN);
        let material = &cut.level.structure.materials[usize::from(face.material)];
        // Seen into: the near walls of a room, and what is of glass.
        let is_through = p.recipe.kind == Kind::Room || material.kind == MaterialKind::Clear;
        let dark = colour.map(|c| (u16::from(c) * 2 / 5) as u8);
        let paint = Paint {
            colour,
            back: (has_back && !is_through).then_some(dark),
            lines: false,
            within: ANYWHERE,
        };
        pane.face(&view, shown(face), &paint);
    };
    p.taken.faces.iter().for_each(|f| draw(&f.face, true));
    let patches = p.settled.closed.closed.iter().flat_map(|(_, p)| p);
    patches.flat_map(|p| &p.faces).for_each(|f| draw(&f.face, false));
    let picture = structure_import::Picture {
        name: p.recipe.key.clone(),
        width: PORTRAIT[0] as u32,
        height: PORTRAIT[1] as u32,
        rgba: pane.rgba(),
    };
    Ok(structure_import::picture::encode_png(&picture)?)
}

/// A face's corners, counter-clockwise from the side its normals show.
fn shown(face: &Face) -> [Vec3; 3] {
    let [a, b, c] = face.corners.map(|c| c.position);
    let normal = face.corners.iter().fold([0.0; 3], |sum, c| geom::add(sum, c.normal));
    if dot(cross(sub(b, a), sub(c, a)), normal) < 0.0 {
        [a, c, b]
    } else {
        [a, b, c]
    }
}

/// Cuts structures out of one level and writes their files to `dir`. One
/// with no `portrait` has no picture in the library.
pub fn cut(
    source: &MapSource,
    row: &LevelRow,
    recipes: &[&Recipe],
    dir: &Path,
    portrait: Option<Portrait<'_>>,
) -> Result<Vec<Row>> {
    cut_while(source, row, recipes, dir, portrait, &|| false)?.context("the cut was stopped")
}

/// The same for as long as `stop` says no; `None` once it said yes. What it
/// wrote by then is on no list, and goes with the next [`finish`].
fn cut_while(
    source: &MapSource,
    row: &LevelRow,
    recipes: &[&Recipe],
    dir: &Path,
    portrait: Option<Portrait<'_>>,
    stop: Stop,
) -> Result<Option<Vec<Row>>> {
    let watch = Watch {
        stop,
        say: &|_| {},
    };
    let cutting = Cutting {
        row,
        recipes,
        dir,
        portrait,
        watch,
    };
    Sources::disc(source).read(&row.name, cutting)
}

/// Asked and told while structures are cut.
#[derive(Copy, Clone)]
pub struct Watch<'a> {
    pub stop: Stop<'a>,
    pub say: &'a (dyn Fn(Step) + Sync),
}

/// How far a cut is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// The level is being read.
    Reading,
    /// Its faces are being taken out.
    Cutting,
    /// This many of the materials' pictures are read, and how many there are.
    Pictures(usize, usize),
    Writing,
}

/// Structures to cut out of one level into the pack in `dir`.
struct Cutting<'a> {
    row: &'a LevelRow,
    recipes: &'a [&'a Recipe],
    dir: &'a Path,
    portrait: Option<Portrait<'a>>,
    watch: Watch<'a>,
}

impl Then<Option<Vec<Row>>> for Cutting<'_> {
    fn with<R: Read + Seek>(
        self,
        read: Structures,
        looks: Looks<R>,
    ) -> Result<Option<Vec<Row>>> {
        cut_open(&read, looks, &self)
    }
}

fn cut_open<R: Read + Seek>(
    read: &Structures,
    mut looks: Looks<R>,
    cutting: &Cutting<'_>,
) -> Result<Option<Vec<Row>>> {
    let Cutting {
        row,
        recipes,
        dir,
        portrait,
        watch: Watch { stop, say },
    } = *cutting;
    let words = row.words();
    if let Some(r) = recipes.iter().find(|r| r.bsp as usize >= read.levels.len()) {
        bail!("{}: no structure BSP {}", r.key, r.bsp);
    }
    let mut rows: Vec<Option<Row>> = vec![None; recipes.len()];
    let shaders = read.shaders.iter().zip(&read.checksums);
    for (level, (shaders, checksum)) in read.levels.iter().zip(shaders) {
        let here = recipes.iter().enumerate();
        let here: Vec<(usize, &Recipe)> = here
            .filter(|(_, r)| r.bsp == level.structure.bsp)
            .map(|(i, r)| (i, *r))
            .collect();
        if here.is_empty() {
            continue;
        }
        say(Step::Cutting);
        looks.stand_in(Stood {
            bsp: level.structure.bsp,
            checksum: *checksum,
        });
        let style = Style::of_level(&row.name);
        // Nothing of a whole level is cut open, so no piece closes it.
        let library = if here.iter().all(|(_, r)| r.is_whole()) {
            Library::of_modules(&style, Vec::new())
        } else {
            Library::read_pieces(
                &style,
                std::slice::from_ref(&level.structure),
                &building_kit::Settings::default(),
            )?
        };
        let cut = side_by_side(AT_ONCE, here.len(), |i| {
            if stop() {
                return None;
            }
            // Closing it takes it out of the level as well.
            let mut p = Proposal::new(here[i].1.clone(), Taken::default());
            p.close(level, &words, &library);
            Some(p)
        });
        let Some(cut) = cut.into_iter().collect::<Option<Vec<Proposal>>>() else {
            return Ok(None);
        };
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
        let all = used.len();
        for (n, material) in used.into_iter().enumerate() {
            say(Step::Pictures(n, all));
            if stop() {
                return Ok(None);
            }
            let name = &level.structure.materials[usize::from(material)].name;
            let shader = shaders[usize::from(material)];
            if let Some(picture) = looks.picture(shader, name) {
                pictures.push((material, looks.cuts_out(shader), picture));
            }
        }
        let files = side_by_side(AT_ONCE, pictures.len(), |i| keep(dir, &pictures[i].2));
        let mut textures = BTreeMap::new();
        for ((material, cut_out, _), file) in pictures.iter().zip(files) {
            let (file, cut_out) = (file?, *cut_out);
            textures.insert(*material, Drawn { file, cut_out });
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
        say(Step::Writing);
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
    Ok(Some(rows.into_iter().flatten().collect()))
}

/// Adds `recipes` to the pack of the data directory `data`, and makes the
/// pack when there is none. One it has already, cut the same way, stays as
/// it is. Answers how many it cut.
pub fn add(source: &MapSource, data: &Path, recipes: &[Recipe]) -> Result<usize> {
    let watch = Watch {
        stop: &|| false,
        say: &|_| {},
    };
    add_from(Sources::disc(source), data, recipes, None, watch)?.context("the cut was stopped")
}

/// The same for as long as `stop` says no, each with a `portrait`. `None`
/// once it said yes, and the pack is as it was.
pub(crate) fn add_while(
    source: &MapSource,
    data: &Path,
    recipes: &[Recipe],
    portrait: Option<Portrait<'_>>,
    stop: Stop,
) -> Result<Option<usize>> {
    let watch = Watch {
        stop,
        say: &|_| {},
    };
    add_from(Sources::disc(source), data, recipes, portrait, watch)
}

/// The same from any level there is, with word of how far it is. A level that
/// is not on this machine is said before anything is cut.
pub fn add_from(
    sources: Sources<'_>,
    data: &Path,
    recipes: &[Recipe],
    portrait: Option<Portrait<'_>>,
    watch: Watch<'_>,
) -> Result<Option<usize>> {
    let _held = hold(data)?;
    let dir = data.join(FOLDER);
    let mut index = had(&dir)?;
    let missing = missing(&index, recipes);
    if missing.is_empty() {
        return Ok(Some(0));
    }
    let mut rows = Vec::new();
    let levels: BTreeSet<&str> = missing.iter().map(|r| r.level.as_str()).collect();
    let levels = levels.into_iter().map(|name| sources.row(name));
    let levels: Vec<LevelRow> = levels.collect::<Result<_>>()?;
    for row in &levels {
        let name = row.name.as_str();
        let here: Vec<&Recipe> = missing
            .iter()
            .copied()
            .filter(|r| r.level == name)
            .collect();
        (watch.say)(Step::Reading);
        let cutting = Cutting {
            row,
            recipes: &here,
            dir: &dir,
            portrait,
            watch,
        };
        let done = sources.read(name, cutting);
        match done.with_context(|| name.to_owned())? {
            Some(done) => rows.extend(done),
            None => return Ok(None),
        }
    }
    index.renew(rows);
    finish(&dir, &index)?;
    Ok(Some(missing.len()))
}

/// Those of `recipes` the pack lacks, or has cut another way, each once.
pub(crate) fn missing<'a>(index: &Index, recipes: &'a [Recipe]) -> Vec<&'a Recipe> {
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

/// The rows of the pack in `dir` that are of levels the disc does not have.
/// Whoever builds the pack from a disc alone leaves them as they are.
pub fn brought(dir: &Path, recipes: &Recipes) -> Index {
    let mut index = had(dir).unwrap_or_default();
    index
        .structures
        .retain(|row| recipes.level(&row.summary.recipe.level).is_none());
    index
}

fn marked(png: &[u8]) -> Result<Vec<u8>> {
    disc_mark::seal_png(png).context("a picture was not written as a PNG")
}

/// The list of the pack that is there: empty with none, and with one an
/// older build cut, which this build reads nothing of and cuts again. An
/// error for one that does not read.
pub fn had(dir: &Path) -> Result<Index> {
    let at = dir.join(INDEX);
    let file = match hostfs::read(&at) {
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
    match Index::decode(list) {
        Err(Unreadable::Format(n)) if n < structure_pack::pack::FORMAT => Ok(Index::default()),
        read => read.map_err(|e| unread(e.to_string())),
    }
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
