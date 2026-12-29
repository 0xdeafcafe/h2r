//! `h2 structures pack`: builds the player's pack of structures from their
//! own disc (docs/apps/studio/structure-pack.md, "The pack"), whole or in
//! part. How a structure is cut and written is `level_read::pack`'s.
use std::fmt::Write;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use editor_core::MapSource;
use level_read::pack::{self, Cut};
use structure_pack::pack::{FOLDER, Row, Summary};
use structure_pack::recipe::{LevelRow, Recipe};
use structure_pack::{Index, Proposal, Recipes};

use super::structures_cmd::{HELP, committed_or, side_by_side};
use super::structures_sheet::{Drawn, METRES, counted};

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
    let dir = data.join(FOLDER);
    hud_kit::preview::guard(&dir)?;
    let recipes = pack::with_used(committed_or(o.recipes.as_deref())?, &data);
    let wanted = wanted(&recipes, &o)?;
    let disc = o.disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
    let source = MapSource::open(&disc)?;
    // Studio adds to the same pack.
    let _held = pack::hold(&data)?;
    // What is not built now stays, so it has to be of this build's making.
    let kept = match o.whole() {
        true => None,
        false => Some(pack::had(&dir)?),
    };

    let start = Instant::now();
    let done = side_by_side(wanted.len(), |i| {
        let (level, structures) = &wanted[i];
        pack::cut(&source, level, structures, &dir, Some(&portrait))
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
    let mut index = match kept {
        Some(kept) => kept,
        // Nor does the disc have the levels of another game, and they stay.
        None if failed.is_empty() => pack::brought(&dir, &recipes),
        None => pack::had(&dir).unwrap_or_else(|why| {
            eprintln!("the pack that is there is left out: {why:#}");
            Index::default()
        }),
    };
    index.renew(rows);
    pack::in_order(&mut index, &recipes);
    pack::finish(&dir, &index)?;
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

/// What the library shows of a structure.
fn portrait(cut: &Cut<'_>, p: &Proposal) -> Result<Vec<u8>> {
    let drawn = Drawn {
        level: cut.level,
        words: cut.words,
        colours: cut.colours,
    };
    drawn.portrait(p).png()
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
            pictures: Vec::new(),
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
}
