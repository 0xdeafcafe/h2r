//! `h2 palettes list [MAP...]`: everything the disc's maps place, and the
//! loose rocks and plants in the levels' own geometry, sorted into the
//! palettes a level is filled from (docs/apps/studio/level-palettes.md).
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use cli_help::Help;
use editor_core::MapSource;
use level_palettes::{Palette, Show};
use level_read::palettes::{self, Ask};

/// Maps read at once: each holds a whole level in memory.
const AT_ONCE: usize = 6;

pub(crate) static HELP: Help = Help {
    name: "h2 palettes",
    usage: &[
        "h2 palettes list [MAP...] [--palette <NAME>] [--unsorted] [--aside] [--full] [--no-geometry] [--json <FILE>] [--disc <ISO>]",
    ],
    summary: "List everything the disc's maps place, sorted into palettes for filling a level.",
    commands: &[(
        "list [MAP...]",
        "every thing once, with its size, style, maps and whether it moves (default: every map)",
    )],
    options: &[
        (
            "--palette <NAME>",
            "one palette: rocks, plants, cover, animals, human, covenant, forerunner, flood, vehicles, weapons, lights, game, wreckage or decals",
        ),
        ("--unsorted", "only what could not be sorted, with why"),
        (
            "--aside",
            "name what is set aside as well: broken pieces, cutscene props, helpers",
        ),
        (
            "--full",
            "each thing's tag or place, materials, what it needs and why it is there",
        ),
        (
            "--no-geometry",
            "tags only; leave the levels' own rocks and plants out (much faster)",
        ),
        (
            "--json <FILE>",
            "write the whole catalogue as well; not inside the Git checkout",
        ),
        (
            "--disc <ISO>",
            "the disc to read (default: $H2_DISC, else disc/*.iso)",
        ),
    ],
    sections: &[],
    examples: &[
        "h2 palettes list",
        "h2 palettes list --palette rocks --full",
        "h2 palettes list zanzibar lockout --json ~/palettes.json",
    ],
    see: &["docs/apps/studio/level-palettes.md"],
};

#[derive(Debug, PartialEq)]
struct Opts {
    maps: Vec<String>,
    show: Show,
    geometry: bool,
    json: Option<PathBuf>,
    disc: Option<PathBuf>,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("list") => {}
        Some("-h" | "--help") => HELP.exit(),
        Some(other) => return Err(HELP.error(format!("no command `{other}`"))),
        None => return Err(HELP.error("say what to do: list")),
    }
    let mut o = Opts {
        maps: Vec::new(),
        show: Show::default(),
        geometry: true,
        json: None,
        disc: None,
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--palette" => {
                let name = args.next().context("--palette needs NAME")?;
                let palette = Palette::of_key(&name.to_ascii_lowercase());
                o.show.palette = Some(palette.ok_or_else(|| {
                    let names = Palette::ALL.map(Palette::key).join(", ");
                    HELP.error(format!("no palette `{name}`; there is {names}"))
                })?);
            }
            "--unsorted" => o.show.unsorted = true,
            "--aside" => o.show.aside = true,
            "--full" => o.show.full = true,
            "--no-geometry" => o.geometry = false,
            "--json" => o.json = Some(PathBuf::from(args.next().context("--json needs FILE")?)),
            "--disc" => o.disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => o.maps.push(a.to_ascii_lowercase()),
        }
    }
    if o.show.unsorted && o.show.palette.is_some() {
        return Err(HELP.error("--unsorted is what no palette has; leave --palette out"));
    }
    Ok(o)
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let o = parse(args)?;
    if let Some(file) = &o.json {
        hud_kit::preview::guard(file)?;
    }
    let disc = o.disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
    let source = MapSource::open(&disc)?;
    let start = Instant::now();
    let ask = Ask {
        maps: &o.maps,
        geometry: o.geometry,
        at_once: AT_ONCE,
        turn: None,
        parts: None,
    };
    let found = palettes::read(&source, &ask, &forge::palette::names, &|_, _, _| {})?;
    print!("{}", found.catalogue.text(&o.show));
    if let Some(file) = &o.json {
        std::fs::write(file, serde_json::to_vec_pretty(&found.catalogue)?)
            .with_context(|| format!("write {}", file.display()))?;
        println!("Written to {}", file.display());
    }
    eprintln!(
        "{} things in {} maps, {:.1} s",
        found.catalogue.entries.len(),
        found.maps,
        start.elapsed().as_secs_f32()
    );
    if found.problems.is_empty() {
        return Ok(());
    }
    for p in &found.problems {
        eprintln!("{p}");
    }
    Err(anyhow!("{} things could not be read", found.problems.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(args: &[&str]) -> Result<Opts> {
        parse(args.iter().map(|a| a.to_string()).collect())
    }

    #[test]
    fn help_names_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    #[test]
    fn one_palette_is_asked_for_by_name() {
        let o = opts(&["list", "Zanzibar", "--palette", "Rocks", "--full"]).expect("good");
        assert_eq!(o.maps, ["zanzibar"]);
        assert_eq!(o.show.palette, Some(Palette::Rocks));
        assert!(o.show.full && o.geometry && !o.show.unsorted);
        let wrong = opts(&["list", "--palette", "stones"]).unwrap_err();
        assert!(wrong.to_string().contains("rocks, plants"), "{wrong}");
        assert!(opts(&["list", "--palette", "rocks", "--unsorted"]).is_err());
        assert!(opts(&["show"]).is_err());
    }
}
