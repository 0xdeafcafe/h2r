//! `h2 structures find|show [LEVEL...] --out DIR`, with `pack` in
//! `structures_pack.rs`: proposes whole
//! structures to cut from the disc's levels, and draws them, or the recipe
//! file's own, for a person to judge (docs/apps/studio/structure-pack.md).
//! The pictures are the game's own geometry, so the folder must be outside
//! the Git checkout.
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use building_kit::{Library, Style};
use cli_help::Help;
use editor_core::MapSource;
use level_read::looks::Looks;
use level_read::structures;
use map::TagId;
use structure_pack::pieces::{loose, pieces};
use structure_pack::recipe::{FORMAT, LevelRow};
use structure_pack::{
    Found, Level, Proposal, Recipe, Recipes, Settings, Taken, Through, choose, find, number,
    stand_alone, take,
};

use super::structures_sheet::{self, Drawn, counted};

/// Proposals a level unless `--most` says otherwise.
const MOST: usize = 24;
/// Levels read at once: each holds a whole level in memory.
const AT_ONCE: usize = 6;
/// Places listed where one structure can be walked through.
const PLACES: usize = 8;
/// Materials listed a structure BSP.
const MATERIALS: usize = 40;

pub(crate) static HELP: Help = Help {
    name: "h2 structures",
    usage: &[
        "h2 structures find [LEVEL...] --out <DIR> [--most <N>] [--no-pictures] [--recipes <FILE>] [--disc <ISO>]",
        "h2 structures show [LEVEL...] --out <DIR> [--move] [--no-pictures] [--recipes <FILE>] [--disc <ISO>]",
        "h2 structures pack [LEVEL...] [--only <KEY>] [--recipes <FILE>] [--data <DIR>] [--disc <ISO>]",
    ],
    summary: "Cut whole structures from your disc's levels: propose them, draw them, and build your pack.",
    commands: &[
        (
            "find [LEVEL...]",
            "propose bases, towers, bridges and rooms as recipe rows, with a picture sheet (default: every level)",
        ),
        (
            "show [LEVEL...]",
            "draw the recipe file's own rows the same way",
        ),
        (
            "pack [LEVEL...]",
            "build the pack Studio places structures from (default: every level)",
        ),
    ],
    options: &[
        (
            "--out <DIR>",
            "find, show: where the files go; not inside the Git checkout",
        ),
        (
            "--only <KEY>",
            "pack: this structure only, and leave the rest as it is; repeat it for more",
        ),
        (
            "--data <DIR>",
            "pack: the data directory (default: where Studio keeps its packages)",
        ),
        (
            "--most <N>",
            "find: proposals a level, and parts of each, the largest first (default 24)",
        ),
        (
            "--move",
            "show: move each cut to the level's own edges where that leaves fewer holes, and write the rows to moved.toml",
        ),
        (
            "--no-pictures",
            "find, show: write the lists only, which is much quicker",
        ),
        (
            "--recipes <FILE>",
            "the recipe file to read (default: the committed one)",
        ),
        (
            "--disc <ISO>",
            "the disc to read (default: $H2_DISC, else disc/*.iso)",
        ),
    ],
    sections: &[],
    examples: &[
        "h2 structures find --out ~/structures",
        "h2 structures find zanzibar lockout --most 40 --out ~/structures",
        "h2 structures pack",
    ],
    see: &["docs/apps/studio/structure-pack.md"],
};

#[derive(Debug, PartialEq)]
struct Opts {
    find: bool,
    levels: Vec<String>,
    out: PathBuf,
    most: usize,
    pictures: bool,
    /// The recipe file's cuts are moved where that leaves fewer holes.
    moved: bool,
    recipes: Option<PathBuf>,
    disc: Option<PathBuf>,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let mut args = args.into_iter();
    let find = match args.next().as_deref() {
        Some("find") => true,
        Some("show") => false,
        Some("-h" | "--help") => HELP.exit(),
        Some(other) => return Err(HELP.error(format!("no command `{other}`"))),
        None => return Err(HELP.error("say what to do: find, show or pack")),
    };
    let (mut pictures, mut moved) = (true, false);
    let (mut levels, mut out, mut most, mut recipes, mut disc) =
        (Vec::new(), None, MOST, None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs DIR")?)),
            "--no-pictures" => pictures = false,
            "--move" => moved = true,
            "--recipes" => {
                recipes = Some(PathBuf::from(args.next().context("--recipes needs FILE")?))
            }
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            "--most" => {
                most = args
                    .next()
                    .context("--most needs N")?
                    .parse()
                    .context("--most needs a whole number")?
            }
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => levels.push(a.to_ascii_lowercase()),
        }
    }
    let out = out.ok_or_else(|| HELP.error("it needs --out DIR"))?;
    if find && moved {
        return Err(HELP.error("--move is for show: find moves its cuts already"));
    }
    Ok(Opts {
        find,
        levels,
        out,
        most,
        pictures,
        moved,
        recipes,
        disc,
    })
}

/// The recipes of `file`, or the committed ones.
pub(super) fn committed_or(file: Option<&Path>) -> Result<Recipes> {
    let Some(file) = file else {
        return Recipes::built_in().map_err(|e| anyhow!("the committed recipes: {e}"));
    };
    let text = std::fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
    Recipes::parse(&text).map_err(|e| anyhow!("{}: {e}", file.display()))
}

pub(super) fn run(mut args: Vec<String>) -> Result<()> {
    if args.first().is_some_and(|a| a == "pack") {
        args.remove(0);
        return super::structures_pack::run(args);
    }
    let o = parse(args)?;
    hud_kit::preview::guard(&o.out)?;
    let recipes = committed_or(o.recipes.as_deref())?;
    let rows = rows(&recipes, &o)?;
    if rows.is_empty() {
        bail!("the recipe file has no structures to show; `h2 structures find` proposes some");
    }
    let disc = o.disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
    let source = MapSource::open(&disc)?;
    std::fs::create_dir_all(o.out.join("each"))
        .with_context(|| format!("create {}", o.out.display()))?;

    let start = Instant::now();
    let done = side_by_side(rows.len(), |i| one(&source, rows[i], &recipes, &o));
    let (mut structures, mut parts, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    let (mut report, mut holes, mut materials) = (String::new(), String::new(), String::new());
    for (row, level) in rows.iter().zip(done) {
        match level {
            Ok(level) => {
                structures.extend(level.proposals.into_iter().map(|p| p.recipe));
                parts.extend(level.merged);
                report += &level.report;
                holes += &level.holes;
                materials += &level.materials;
            }
            Err(e) => {
                eprintln!("{}: {e:#}", row.name);
                failed.push(row.name.as_str());
            }
        }
    }
    print!("{report}");
    std::fs::write(o.out.join("report.txt"), &report)?;
    std::fs::write(o.out.join("holes.txt"), &holes)?;
    if o.find {
        std::fs::write(o.out.join("materials.txt"), &materials)?;
    }
    let mut files = Vec::new();
    if o.find {
        files.push(("proposed.toml", "proposal", structures));
        files.push(("parts.toml", "part", parts));
    } else if o.moved {
        files.push(("moved.toml", "structure", structures));
    }
    for (name, what, structures) in files {
        let count = structures.len();
        let levels = rows.iter().map(|r| (*r).clone()).collect();
        let file = Recipes {
            format: FORMAT,
            levels,
            structures,
        };
        let path = o.out.join(name);
        std::fs::write(&path, file.to_toml())?;
        println!("{} in {}", counted(count, what), path.display());
    }
    println!("Written to {}", o.out.display());
    eprintln!("{:.1} s", start.elapsed().as_secs_f32());
    if failed.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("could not read {}", failed.join(", ")))
    }
}

/// The levels asked for, in the file's order.
fn rows<'a>(recipes: &'a Recipes, o: &Opts) -> Result<Vec<&'a LevelRow>> {
    if let Some(missing) = o.levels.iter().find(|l| recipes.level(l).is_none()) {
        bail!("the recipe file has no level {missing}");
    }
    let wanted = |row: &&LevelRow| {
        (o.levels.is_empty() || o.levels.contains(&row.name))
            && (o.find || recipes.structures.iter().any(|s| s.level == row.name))
    };
    Ok(recipes.levels.iter().filter(wanted).collect())
}

/// `job` for each of `0..count`, a few at once, in order.
pub(super) fn side_by_side<T: Send>(count: usize, job: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = AtomicUsize::new(0);
    let done: Vec<Mutex<Option<T>>> = (0..count).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..cores.min(AT_ONCE).min(count) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(place) = done.get(i) else { break };
                    let result = job(i);
                    *place.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                }
            });
        }
    });
    done.into_iter()
        .filter_map(|d| d.into_inner().unwrap_or_else(|e| e.into_inner()))
        .collect()
}

/// What one level gave.
struct Done {
    proposals: Vec<Proposal>,
    /// The parts offered only in the whole, as rows to cut by hand from.
    merged: Vec<Recipe>,
    report: String,
    /// Each hole left open, and why.
    holes: String,
    materials: String,
}

fn one(source: &MapSource, row: &LevelRow, recipes: &Recipes, o: &Opts) -> Result<Done> {
    let start = Instant::now();
    let read = structures::level(source, &row.name, false)?;
    let levels = read.levels;
    let read_in = start.elapsed().as_secs_f32();
    let words = row.words();

    let mut report = format!("{} ({})", row.title, row.name);
    let (mut materials, mut holes) = (String::new(), String::new());
    let mut proposals = Vec::new();
    let mut small = 0;
    let (mut left, mut merged) = (Vec::new(), Vec::new());
    if o.find {
        let found: Vec<Found> = levels
            .iter()
            .map(|l| find(l, row, &Settings::default()))
            .collect();
        for (level, f) in levels.iter().zip(&found) {
            listed(&mut materials, level, f);
        }
        small = found.iter().map(|f| f.small).sum::<usize>();
        proposals = found.into_iter().flat_map(|f| f.proposals).collect();
        left = choose(&mut proposals, o.most);
    } else {
        for recipe in recipes.structures.iter().filter(|s| s.level == row.name) {
            let level = levels.get(recipe.bsp as usize);
            let level = level
                .with_context(|| format!("{}: no structure BSP {}", recipe.key, recipe.bsp))?;
            let taken = take(level, recipe, &words);
            if taken.faces.is_empty() {
                bail!("{}: nothing of the level is inside its volume", recipe.key);
            }
            proposals.push(Proposal::new(recipe.clone(), taken));
        }
        let _ = write!(report, ": {}", counted(proposals.len(), "structure"));
    }
    let mut aside = String::new();
    if read.failed > 0 {
        let _ = write!(
            aside,
            ", {} did not decode",
            counted(read.failed, "section")
        );
    }

    for note in &read.notes {
        let _ = write!(aside, ", {note}");
    }

    let found_in = start.elapsed().as_secs_f32();
    let drawn: Vec<_> = proposals.iter().map(|p| p.recipe.cut.clone()).collect();
    let how = match (o.find, o.moved) {
        (true, _) => Moves::Always,
        (false, true) => Moves::IfFewer,
        (false, false) => Moves::Never,
    };
    proposals = cut(&levels, row, proposals, how)?;
    if o.find {
        merged = stand_alone(&mut proposals);
        number(&mut proposals, row);
        let whole = proposals.iter().filter(|p| p.of.is_none());
        let (backdrop, whole): (Vec<_>, Vec<_>) = whole.partition(|p| p.backdrop.is_some());
        let _ = write!(
            report,
            ": {}, {} of them, {} of backdrop, {} left out, {} only in the whole, {small} too small",
            counted(whole.len(), "proposal"),
            counted(proposals.len() - whole.len() - backdrop.len(), "part"),
            counted(backdrop.len(), "piece"),
            left.len(),
            counted(merged.len(), "part"),
        );
    }
    report += &aside;
    let cut_in = start.elapsed().as_secs_f32();
    if o.pictures {
        draw(source, row, &levels, &read.shaders, &proposals, &o.out)?;
    }
    let _ = writeln!(
        report,
        "; read in {read_in:.1} s, found in {:.1} s, cut in {:.1} s, drawn in {:.1} s",
        found_in - read_in,
        cut_in - found_in,
        start.elapsed().as_secs_f32() - cut_in
    );

    let splits = side_by_side(proposals.len(), |i| {
        let p = &proposals[i];
        in_bsp(&levels, p).map(|level| (level, made_of(level, &p.taken)))
    });
    for (i, (p, split)) in proposals.iter().zip(splits).enumerate() {
        let Some((level, split)) = split else {
            continue;
        };
        let [name, size, note] = structures_sheet::about(p);
        let _ = writeln!(report, "  {}: {name}; {size}; {note}", p.recipe.bsp);
        if !p.taken.straddling.is_empty() {
            let _ = writeln!(
                report,
                "     left behind, partly inside: objects {:?}",
                p.taken.straddling
            );
        }
        if o.moved && drawn[i] != p.recipe.cut {
            let _ = writeln!(report, "     its cut is moved: fewer holes stay open");
        }
        for line in brought(level, p).iter().chain(&joined(p)).chain([&split]) {
            let _ = writeln!(report, "     {line}");
        }
        open(&mut holes, p);
    }
    for (p, why) in &merged {
        let _ = writeln!(report, "  {}; only in the whole: {why}", placed(p));
    }
    for p in &left {
        let part = if p.of.is_some() { ", a part" } else { "" };
        let _ = writeln!(report, "  {}; left out{part}", placed(p));
    }
    let merged = merged.iter().enumerate().map(|(i, (p, why))| {
        let mut recipe = p.recipe.clone();
        let n = i + 1;
        recipe.key = format!("{}-part-{n}", row.name.replace('_', "-"));
        recipe.name = format!("{} part {n}", row.title);
        recipe.note = format!("Only in the whole: {why}.");
        recipe.part_of = None;
        recipe
    });
    let merged = merged.collect();
    Ok(Done {
        proposals,
        merged,
        report,
        holes,
        materials,
    })
}

/// The structure BSP a structure is in.
fn in_bsp<'a>(levels: &'a [Level], p: &Proposal) -> Option<&'a Level> {
    levels.iter().find(|l| l.structure.bsp == p.recipe.bsp)
}

/// Whether cuts are moved to the level's own edges.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Moves {
    Never,
    Always,
    IfFewer,
}

/// Each structure cut and closed.
fn cut(
    levels: &[Level],
    row: &LevelRow,
    proposals: Vec<Proposal>,
    moves: Moves,
) -> Result<Vec<Proposal>> {
    let words = row.words();
    let style = Style::of_level(&row.name);
    let libraries = side_by_side(levels.len(), |i| -> Result<Option<Library>> {
        let structure = &levels[i].structure;
        if !proposals.iter().any(|p| p.recipe.bsp == structure.bsp) {
            return Ok(None);
        }
        let settings = building_kit::Settings::default();
        let library = Library::read(&style, std::slice::from_ref(structure), &settings)?;
        Ok(Some(library))
    });
    let libraries = libraries.into_iter().collect::<Result<Vec<_>>>()?;
    let done = side_by_side(proposals.len(), |i| {
        let mut p = proposals[i].clone();
        let mut own = levels.iter().zip(&libraries);
        let own = own.find(|(l, _)| l.structure.bsp == p.recipe.bsp);
        if let Some((level, Some(library))) = own {
            match moves {
                Moves::Never => p.close(level, &words, library),
                Moves::Always => p.settle(level, &words, library),
                Moves::IfFewer => p.settle_if_closer(level, &words, library),
            }
        }
        p
    });
    Ok(done)
}

/// Draws each structure BSP's sheet, and each structure's own picture.
fn draw(
    source: &MapSource,
    row: &LevelRow,
    levels: &[Level],
    shaders: &[Vec<TagId>],
    proposals: &[Proposal],
    out: &Path,
) -> Result<()> {
    let mut looks = Looks::open(source, &row.name)?;
    let words = row.words();
    for (level, shaders) in levels.iter().zip(shaders) {
        let bsp = level.structure.bsp;
        let here: Vec<&Proposal> = proposals.iter().filter(|p| p.recipe.bsp == bsp).collect();
        if here.is_empty() {
            continue;
        }
        let drawn = Drawn {
            level,
            words: &words,
            colours: &looks.colours(shaders),
        };
        let title = format!(
            "{} ({}), structure BSP {bsp}: {}",
            row.title,
            row.name,
            counted(here.len(), "structure")
        );
        drawn
            .sheet(&title, &here)
            .write(&sheet_file(out, &row.name, bsp))?;
        let each = side_by_side(here.len(), |i| {
            let file = format!("{}.png", here[i].recipe.key);
            drawn.single(here[i]).write(&out.join("each").join(file))
        });
        each.into_iter().collect::<Result<Vec<_>>>()?;
    }
    Ok(())
}

/// Something that has no number: what it is, how large, and where.
fn placed(p: &Proposal) -> String {
    let [low, high] = p.taken.bounds;
    format!(
        "{}: {}, {} at {:.0} {:.0}",
        p.recipe.bsp,
        p.recipe.kind.key(),
        structures_sheet::size(p),
        0.5 * (low[0] + high[0]),
        0.5 * (low[1] + high[1]),
    )
}

/// Where another piece can join a structure.
fn joined(p: &Proposal) -> Option<String> {
    let joints = p.settled.joints.iter().map(|j| {
        let [wide, high] = j.size.map(|x| x * structures_sheet::METRES);
        let [x, y, z] = j.at;
        format!("{} {wide:.1} x {high:.1} m at {x:.1} {y:.1} {z:.1}", j.name)
    });
    let joints: Vec<String> = joints.collect();
    (!joints.is_empty()).then(|| format!("joints: {}", joints.join(", ")))
}

/// What came with a structure, and what is wrong with it, a line each.
fn brought(level: &Level, p: &Proposal) -> Vec<String> {
    let c = &p.settled.collided;
    let mut out = Vec::new();
    if !c.collision.solids.is_empty() || c.open > 0.0 {
        let mut line = format!(
            "collision: {}, {} split",
            counted(c.collision.solids.len(), "solid face"),
            c.split
        );
        for (n, what) in [(c.ladders, "of a ladder"), (c.breakable, "can break")] {
            if n > 0 {
                let _ = write!(line, ", {n} {what}");
            }
        }
        out.push(line);
    }
    if c.open >= 1.0 {
        let all = 100.0 * c.open / p.taken.area.max(1.0);
        out.push(format!(
            "collision: {:.0} square units drawn can be walked through, {all:.0}% of it",
            c.open
        ));
        out.extend(c.through.iter().take(PLACES).map(|t| through(level, t)));
    }
    if !c.open_objects.is_empty() {
        out.push(format!(
            "collision: objects not solid: {:?}",
            c.open_objects
        ));
    }
    if !c.apart.is_empty() {
        let hidden = c.apart.iter().filter(|a| a.invisible).count();
        out.push(format!(
            "collision: left behind, nothing of it near: {}, {hidden} of them invisible",
            counted(c.apart.len(), "solid face")
        ));
    }
    let along = &p.settled.along;
    let counts: Vec<String> = along
        .counts(level)
        .into_iter()
        .map(|(kind, n)| format!("{n} {}", kind.name()))
        .collect();
    if !counts.is_empty() {
        out.push(format!("comes along: {}", counts.join(", ")));
    }
    let named = |list: &[u32]| {
        let things = list.iter().map(|i| &level.things[*i as usize]);
        let name = |t: &structure_pack::Thing| {
            let tag = t.tag.rsplit('\\').next().unwrap_or_default();
            format!("{} {} {tag}", t.kind.name(), t.index)
                .trim_end()
                .to_string()
        };
        things.map(name).collect::<Vec<_>>().join(", ")
    };
    for (list, what) in [
        (&along.nature, "left with the ground"),
        (&along.one_ended, "the other end is elsewhere"),
        (&along.parted, "works with one that is left behind"),
    ] {
        if !list.is_empty() {
            out.push(format!("{what}: {}", named(list)));
        }
    }
    out
}

/// Where something can be walked through, as Studio's coordinates.
fn through(level: &Level, t: &Through) -> String {
    let [low, high] = t.bounds;
    let [x, y, z] = [0, 1, 2].map(|k| 0.5 * (low[k] + high[k]));
    let [a, b, c] = [0, 1, 2].map(|k| high[k] - low[k]);
    let material = level.structure.materials.get(usize::from(t.material));
    let of = match t.placement {
        Some(number) => format!(", object {number}"),
        None => String::new(),
    };
    format!(
        "  {:.1} at {x:.1} {y:.1} {z:.1}, {a:.1} x {b:.1} x {c:.1}, {}{of}",
        t.area,
        material.map_or("no material", |m| m.name.as_str())
    )
}

/// The pieces a structure splits into, by what each is.
fn made_of(level: &Level, taken: &Taken) -> String {
    let library = match pieces(level, taken) {
        Ok(library) => library,
        Err(e) => return format!("pieces: none: {e}"),
    };
    let counts = library.counts().into_iter().filter(|(_, n)| *n > 0);
    let counts: Vec<String> = counts
        .map(|(role, n)| format!("{n} {}", role.name()))
        .collect();
    format!(
        "pieces: {} ({}), {} in none",
        library.pieces.len(),
        counts.join(", "),
        counted(loose(&library, taken), "triangle")
    )
}

/// Each hole of a structure still open, the longest way round first.
fn open(out: &mut String, p: &Proposal) {
    let mut left: Vec<_> = p.settled.closed.left.iter().collect();
    left.sort_by(|a, b| b.0.length.total_cmp(&a.0.length));
    if !left.is_empty() {
        let _ = writeln!(out, "{}: {}", p.recipe.key, counted(left.len(), "hole"));
    }
    for (hole, why) in left {
        let [x, y, z] = [0, 1, 2].map(|k| 0.5 * (hole.bounds[0][k] + hole.bounds[1][k]));
        let _ = writeln!(
            out,
            "  {:.1} units round at {x:.1} {y:.1} {z:.1}, to {:?}: {why}",
            hole.length, hole.was
        );
    }
}

fn sheet_file(out: &Path, level: &str, bsp: u32) -> PathBuf {
    out.join(format!("{level}-{bsp}.png"))
}

/// What each material was taken for, by area.
fn listed(out: &mut String, level: &Level, found: &Found) {
    let _ = writeln!(out, "{} {}", level.structure.level, level.structure.bsp);
    for (name, matter, area) in found.materials.iter().take(MATERIALS) {
        let _ = writeln!(out, "  {area:>9.0}  {:<7} {name}", matter.name());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn help_names_every_flag() {
        // structures_pack.rs reads these two.
        cli_help::assert_help_documented!(super::HELP, &["--only", "--data"]);
    }

    #[test]
    fn it_says_what_to_do_and_where_to_write() {
        assert!(parse(words(&[])).is_err());
        assert!(parse(words(&["find", "lockout"])).is_err());
        assert!(parse(words(&["cut", "--out", "x"])).is_err());
        let o = parse(words(&["find", "Lockout", "--out", "x", "--most", "7"])).unwrap();
        assert_eq!((o.find, o.levels, o.most), (true, words(&["lockout"]), 7));
    }

    #[test]
    fn levels_come_in_the_files_order_and_show_wants_structures() {
        let recipes = Recipes::built_in().unwrap();
        let names = |o: Opts| {
            rows(&recipes, &o).map(|r| r.iter().map(|r| r.name.clone()).collect::<Vec<_>>())
        };
        let o = |args: &[&str]| parse(words(args)).unwrap();
        assert_eq!(
            names(o(&["find", "--out", "x"])).unwrap().len(),
            recipes.levels.len()
        );
        assert_eq!(
            names(o(&["find", "zanzibar", "lockout", "--out", "x"])).unwrap(),
            ["lockout", "zanzibar"]
        );
        assert!(names(o(&["find", "nowhere", "--out", "x"])).is_err());
        let shown = names(o(&["show", "--out", "x"])).unwrap();
        assert!(
            shown
                .iter()
                .all(|l| recipes.structures.iter().any(|s| s.level == *l))
        );
    }

    #[test]
    fn pictures_are_drawn_unless_it_is_told_not_to() {
        assert!(parse(words(&["find", "--out", "x"])).unwrap().pictures);
        let o = parse(words(&["show", "--no-pictures", "--out", "x"])).unwrap();
        assert!(!o.pictures && !o.find);
    }

    #[test]
    fn only_the_recipe_files_own_cuts_are_moved_on_request() {
        let args = |what| parse(words(&[what, "--move", "--out", "x"]));
        assert!(args("show").unwrap().moved);
        assert!(args("find").is_err());
        assert!(!parse(words(&["show", "--out", "x"])).unwrap().moved);
    }

    #[test]
    fn jobs_come_back_in_order() {
        assert_eq!(
            side_by_side(50, |i| i * 3),
            (0..50).map(|i| i * 3).collect::<Vec<_>>()
        );
        assert!(side_by_side(0, |i| i).is_empty());
    }

    /// Two towers on open ground, as the sheet is handed them.
    #[test]
    fn a_sheet_has_the_level_and_a_picture_of_each() {
        use building_kit::{Corner, Face, Material, Part, Structure};
        let mut faces = Vec::new();
        let mut quad = |p: [[f32; 3]; 4], normal: [f32; 3], material: u16| {
            for t in [[p[0], p[1], p[2]], [p[0], p[2], p[3]]] {
                let corners = t.map(|position| Corner {
                    position,
                    normal,
                    uv: [0.0; 2],
                });
                faces.push(Face {
                    corners,
                    material,
                    part: Part::Room(0),
                });
            }
        };
        quad(
            [
                [-30.0, -30.0, 0.0],
                [30.0, -30.0, 0.0],
                [30.0, 30.0, 0.0],
                [-30.0, 30.0, 0.0],
            ],
            [0.0, 0.0, 1.0],
            1,
        );
        for (x, h) in [(-15.0, 6.0), (10.0, 9.0)] {
            let (u, d) = (x + 5.0, 5.0);
            quad(
                [[x, 0.0, 0.0], [u, 0.0, 0.0], [u, 0.0, h], [x, 0.0, h]],
                [0.0, -1.0, 0.0],
                0,
            );
            quad(
                [[u, d, 0.0], [x, d, 0.0], [x, d, h], [u, d, h]],
                [0.0, 1.0, 0.0],
                0,
            );
            quad(
                [[x, d, 0.0], [x, 0.0, 0.0], [x, 0.0, h], [x, d, h]],
                [-1.0, 0.0, 0.0],
                0,
            );
            quad(
                [[u, 0.0, 0.0], [u, d, 0.0], [u, d, h], [u, 0.0, h]],
                [1.0, 0.0, 0.0],
                0,
            );
            quad(
                [[x, 0.0, h], [u, 0.0, h], [u, d, h], [x, d, h]],
                [0.0, 0.0, 1.0],
                0,
            );
        }
        let level = Level {
            structure: Structure {
                level: "invented".into(),
                materials: vec![
                    Material::new("stone_wall", false),
                    Material::new("rough_ground", false),
                ],
                faces,
                ..Structure::default()
            },
            ..Level::default()
        };
        let row = LevelRow {
            name: "invented".into(),
            title: "Invented".into(),
            ..Recipes::built_in().unwrap().levels[0].clone()
        };
        let mut proposals = find(&level, &row, &Settings::default()).proposals;
        assert_eq!(proposals.len(), 2);
        number(&mut proposals, &row);
        let shown: Vec<&Proposal> = proposals.iter().collect();
        let dir = tempfile_dir();
        let file = sheet_file(&dir, "invented", 0);
        let words = row.words();
        let drawn = Drawn {
            level: &level,
            words: &words,
            colours: &[Some([90, 120, 200])],
        };
        drawn.sheet("Invented", &shown).write(&file).unwrap();
        drawn
            .single(&proposals[0])
            .write(&dir.join("one.png"))
            .unwrap();
        let size = |f: &Path| {
            let reader =
                png::Decoder::new(std::io::BufReader::new(std::fs::File::open(f).unwrap()))
                    .read_info()
                    .unwrap();
            [reader.info().width, reader.info().height]
        };
        let (sheet, single) = (size(&file), size(&dir.join("one.png")));
        std::fs::remove_dir_all(&dir).unwrap();
        // The towers stand in a long row, so the level takes the least height.
        assert_eq!((sheet[0], single), (1920, [1600, 1650]));
        assert!(sheet[1] > 600 + 410);
    }

    fn tempfile_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h2-structures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
