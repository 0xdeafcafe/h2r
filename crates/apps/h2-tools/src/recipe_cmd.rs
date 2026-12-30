//! `h2 recipe share|build|show`: a map made with New map, shared as its
//! recipe (docs/apps/studio/shared-recipes.md). What it builds holds pictures
//! of the disc, so the data directory must be outside the Git checkout.
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use cli_help::Help;
use content::Manifest;
use content::manifest::MANIFEST_FILE;
use content::map_recipe::MapRecipe;
use content_hash::Sha256;
use editor_core::MapSource;
use level_read::cutter::OffDisc;
use starter_map::shared::{self, Shared, Tools};

pub(crate) static HELP: Help = Help {
    name: "h2 recipe",
    usage: &[
        "h2 recipe share <MAP> [--data <DIR>] [--disc <ISO>]",
        "h2 recipe build <DIR> [--again] [--data <DIR>] [--disc <ISO>]",
        "h2 recipe show <DIR|FILE>",
    ],
    summary: "Share a map you made as its recipe, which other players build from their own disc.",
    commands: &[
        ("share <MAP>", "build the copy of a map of yours that others can play, beside it"),
        ("build <DIR>", "build the map of a shared package that came without it, and compare it with the maker's"),
        ("show <DIR|FILE>", "say what a recipe holds"),
    ],
    options: &[
        ("--again", "build: build and compare, though the package has its map"),
        ("--data <DIR>", "the data directory (default: where Studio keeps its packages)"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, else disc/*.iso)"),
    ],
    sections: &[],
    examples: &["h2 recipe share field", "h2 live maps publish <DIR> --unlisted"],
    see: &["docs/apps/studio/shared-recipes.md"],
};

#[derive(Debug, PartialEq)]
enum What {
    Share(String),
    Build(PathBuf),
    Show(PathBuf),
}

#[derive(Debug, PartialEq)]
struct Opts {
    what: What,
    again: bool,
    data: Option<PathBuf>,
    disc: Option<PathBuf>,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let (mut words, mut again, mut data, mut disc) = (Vec::new(), false, None, None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--again" => again = true,
            "--data" => data = Some(PathBuf::from(args.next().context("--data needs DIR")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => words.push(a),
        }
    }
    let what = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["share", map] => What::Share(map.to_ascii_lowercase()),
        ["build", dir] => What::Build(dir.into()),
        ["show", at] => What::Show(at.into()),
        ["share" | "build" | "show", ..] => return Err(HELP.error("name one map, folder or file")),
        [other, ..] => return Err(HELP.error(format!("no command `{other}`"))),
        [] => return Err(HELP.error("say what to do: share, build or show")),
    };
    if again && !matches!(what, What::Build(_)) {
        return Err(HELP.error("--again is for build"));
    }
    Ok(Opts { what, again, data, disc })
}

pub fn run(args: Vec<String>) -> Result<()> {
    let o = parse(args)?;
    let data = o.data.clone().unwrap_or_else(content::store::default_data_root);
    let off = || -> Result<OffDisc> {
        hud_kit::preview::guard(&data)?;
        let disc = o.disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
        Ok(OffDisc { source: MapSource::open(&disc)?, cache: agent_proto::cache_dir(), elsewhere: None })
    };
    let start = Instant::now();
    match &o.what {
        What::Show(at) => print!("{}", said(&read(at)?.1)?),
        What::Share(map) => {
            let off = off()?;
            let shared = with(&off, |tools| shared::share(&data, map, tools))?;
            print!("{}", told(&shared));
            println!("built in {:.1} s", start.elapsed().as_secs_f32());
        }
        What::Build(dir) => {
            let (m, file) = read(dir)?;
            let m = m.context("a recipe alone does not say what it builds to: name the folder it came in")?;
            let map = m.patches.first().context("the package names no map")?;
            let at = dir.join(content::manifest::relative(&map.file)?);
            let had = std::fs::read(&at).is_ok_and(|b| Sha256::of(&b) == map.sha256);
            if had && !o.again {
                println!("{} has its map already", dir.display());
                return Ok(());
            }
            let off = off()?;
            hud_kit::preview::guard(dir)?;
            let bytes = with(&off, |tools| shared::build_for(&m, &file, &data, tools))?;
            if !had {
                content::store::write_atomic(&at, &bytes)?;
            }
            println!("{} is the maker's, to the byte: {} bytes", m.package.name, bytes.len());
            println!("built in {:.1} s", start.elapsed().as_secs_f32());
        }
    }
    Ok(())
}

/// Runs `job` with what `off` reads and cuts.
fn with<T>(off: &OffDisc, job: impl FnOnce(&Tools) -> starter_map::Result<T>) -> Result<T> {
    let disc = |stem: &str| off.map(stem);
    let say = |line: &str| eprintln!("{line}");
    Ok(job(&Tools { disc: &disc, cut: off, say: &say })?)
}

/// The recipe at `at`, a file or the folder of a package, with the package's
/// manifest.
fn read(at: &Path) -> Result<(Option<Manifest>, Vec<u8>)> {
    let file = |at: &Path| std::fs::read(at).with_context(|| at.display().to_string());
    if !at.is_dir() {
        return Ok((None, file(at)?));
    }
    let text = std::fs::read_to_string(at.join(MANIFEST_FILE)).with_context(|| at.display().to_string())?;
    let m = Manifest::from_toml(&text)?;
    let Some(recipe) = &m.recipe else { bail!("{} is not shared as a recipe", m.package.name) };
    let bytes = file(&at.join(content::manifest::relative(&recipe.file)?))?;
    Ok((Some(m), bytes))
}

fn told(s: &Shared) -> String {
    let mut out = format!("{}\nmap      {}\nrecipe   {} ({} bytes)\n", s.dir.display(), s.map_id, s.recipe, s.bytes);
    for line in &s.left_out {
        let _ = writeln!(out, "left out {line}");
    }
    let _ = writeln!(out, "`h2 live maps publish {}` sends the recipe, never the map", s.dir.display());
    out
}

fn said(file: &[u8]) -> Result<String> {
    let r = MapRecipe::decode(file)?;
    let mut out = format!(
        "{} ({}, {}, from the template {})\nbuilt by {} and {}{}\n",
        r.title,
        r.name,
        r.kind,
        r.template,
        r.build.starter,
        r.build.stage,
        if r.build == shared::builders() { ", as this one is" } else { ", which this one is not" }
    );
    let _ = writeln!(out, "maps of the disc: {}", r.discs.keys().cloned().collect::<Vec<_>>().join(", "));
    let texts = r.texts.iter().map(|(name, text)| (name, text.len()));
    for (name, bytes) in texts.chain(r.parts.iter().map(|(name, part)| (name, part.len()))) {
        let _ = writeln!(out, "{bytes:>10}  {name}");
    }
    if let Some(level) = &r.level {
        let _ = writeln!(out, "{:>10}  placements", level.len());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn args(line: &str) -> Result<Opts> {
        parse(line.split(' ').map(str::to_owned).collect())
    }

    #[test]
    fn a_recipe_command_names_one_thing() {
        let o = args("share Field --data /d").unwrap();
        assert_eq!((o.what, o.data), (What::Share("field".into()), Some("/d".into())));
        assert_eq!(args("build /d/live-1 --again").unwrap().what, What::Build("/d/live-1".into()));
        for wrong in ["share", "share a b", "show x --again", "send x", "build x --quietly"] {
            assert!(args(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn show_says_what_a_recipe_holds() {
        let r = MapRecipe {
            build: shared::builders(),
            name: "field".into(),
            title: "Field".into(),
            kind: "multiplayer".into(),
            template: "ground".into(),
            discs: BTreeMap::from([("coagulation".into(), Sha256::of(b"map"))]),
            texts: BTreeMap::from([("terrain.json".into(), "{}".into())]),
            parts: BTreeMap::new(),
            level: None,
            space: None,
        };
        let text = said(&r.encode().unwrap()).unwrap();
        assert!(text.contains("as this one is") && text.contains("coagulation"), "{text}");
        assert!(text.contains("         2  terrain.json"), "{text}");
        assert!(said(b"no recipe").is_err());
    }

    #[test]
    fn a_folder_without_a_recipe_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).is_err());
        let m = Manifest::retail("lockout", Sha256::of(b"map"));
        std::fs::write(dir.path().join(MANIFEST_FILE), m.to_toml()).unwrap();
        assert!(read(dir.path()).unwrap_err().to_string().contains("not shared as a recipe"));
    }
}
