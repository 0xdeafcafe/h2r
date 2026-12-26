//! `h2 palettes list [MAP...]`: everything the disc's maps place, and the
//! loose rocks and plants in the levels' own geometry, sorted into the
//! palettes a level is filled from (docs/apps/studio/level-palettes.md).
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use cli_help::Help;
use editor_core::MapSource;
use forge::palette::{Group, labels};
use level_palettes::{Catalogue, Evidence, Loose, Palette, Show};
use structure_pack::Recipes;
use structure_pack::recipe::LevelRow;

use super::palettes_read;
use super::structures_cmd::side_by_side;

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
            "one palette: rocks, plants, animals, human, covenant, forerunner, flood, vehicles, weapons or lights",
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
    let recipes = Recipes::built_in().map_err(|e| anyhow!("the committed levels: {e}"))?;
    let disc = o.disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
    let source = MapSource::open(&disc)?;
    let maps = maps(source.map_names(), &recipes, &o.maps)?;

    let start = Instant::now();
    let (tags, mut problems) = read_tags(&source, &maps);
    let mut loose = Vec::new();
    if o.geometry {
        let rows: Vec<&LevelRow> = maps.iter().filter_map(|m| recipes.level(m)).collect();
        let (found, failed) = read_levels(&source, &rows);
        loose = found;
        problems.extend(failed);
    }
    if tags.is_empty() && loose.is_empty() {
        bail!("nothing could be read: {}", problems.join("; "));
    }

    let title = |level: &str| {
        recipes
            .level(level)
            .map_or_else(|| level.to_string(), |row| row.title.clone())
    };
    let catalogue = Catalogue::build(tags, loose, &title, &names);
    print!("{}", catalogue.text(&o.show));
    if let Some(file) = &o.json {
        std::fs::write(file, serde_json::to_vec_pretty(&catalogue)?)
            .with_context(|| format!("write {}", file.display()))?;
        println!("Written to {}", file.display());
    }
    eprintln!(
        "{} things in {} maps, {:.1} s",
        catalogue.entries.len(),
        maps.len(),
        start.elapsed().as_secs_f32()
    );
    if problems.is_empty() {
        return Ok(());
    }
    for p in &problems {
        eprintln!("{p}");
    }
    Err(anyhow!("{} things could not be read", problems.len()))
}

/// The maps to read: the levels first, in the recipe file's order, then the
/// menu and the shared ones, so that an entry is described by a real level.
fn maps(on_disc: Vec<String>, recipes: &Recipes, wanted: &[String]) -> Result<Vec<String>> {
    if let Some(missing) = wanted
        .iter()
        .find(|w| !on_disc.iter().any(|m| m.eq_ignore_ascii_case(w)))
    {
        bail!("the disc has no map {missing}");
    }
    let mut maps: Vec<String> = on_disc
        .into_iter()
        .filter(|m| wanted.is_empty() || wanted.iter().any(|w| w.eq_ignore_ascii_case(m)))
        .collect();
    let place = |m: &String| {
        let at = recipes.levels.iter().position(|l| l.name == *m);
        at.unwrap_or(usize::MAX)
    };
    maps.sort_by_key(place);
    Ok(maps)
}

fn read_tags(source: &MapSource, maps: &[String]) -> (Vec<Evidence>, Vec<String>) {
    let (mut tags, mut problems) = (Vec::new(), Vec::new());
    for (name, read) in maps.iter().zip(side_by_side(maps.len(), |i| {
        palettes_read::tags(source, &maps[i])
    })) {
        match read {
            Ok(read) => {
                tags.extend(read.evidence);
                problems.extend(read.failed);
            }
            Err(e) => problems.push(format!("{name}: {e:#}")),
        }
    }
    (tags, problems)
}

fn read_levels(source: &MapSource, rows: &[&LevelRow]) -> (Vec<Loose>, Vec<String>) {
    let (mut loose, mut problems) = (Vec::new(), Vec::new());
    let read = side_by_side(rows.len(), |i| palettes_read::level(source, rows[i]));
    for (row, read) in rows.iter().zip(read) {
        match read {
            Ok((found, failed)) => {
                loose.extend(found);
                if failed > 0 {
                    problems.push(format!("{}: {failed} sections did not decode", row.name));
                }
            }
            Err(e) => problems.push(format!("{}: {e:#}", row.name)),
        }
    }
    (loose, problems)
}

/// The Forge items browser's names, so a thing is called the same in both.
/// One group for the lot: the list is one kind already.
fn names(paths: &[String]) -> Vec<String> {
    labels(paths.iter().map(|p| (Group::Scenery, p.as_str())))
        .into_iter()
        .map(|(_, name)| name)
        .collect()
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

    #[test]
    fn levels_are_read_before_the_shared_maps() {
        let recipes = Recipes::built_in().expect("the committed file");
        let disc = ["shared", "zanzibar", "lockout", "mainmenu"];
        let all = || disc.iter().map(|m| m.to_string()).collect::<Vec<_>>();
        let read = maps(all(), &recipes, &[]).expect("all of them");
        assert_eq!(read, ["lockout", "zanzibar", "shared", "mainmenu"]);
        assert_eq!(
            maps(all(), &recipes, &["zanzibar".into()]).expect("one"),
            ["zanzibar"]
        );
        assert!(maps(all(), &recipes, &["nowhere".into()]).is_err());
    }

    #[test]
    fn two_things_of_one_name_are_told_apart() {
        let paths = [r"a\large\pillar".to_string(), r"a\small\pillar".to_string()];
        assert_eq!(names(&paths), ["Pillar (large)", "Pillar (small)"]);
    }
}
