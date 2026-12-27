//! `h2 building report [MAP...] --out DIR`: cuts the disc's levels into
//! building modules and says how well that went, a text file, a JSON file
//! and two picture sheets a style (docs/tools/building-kit/building-pieces.md, "The
//! disc report"). The sheets are the game's own geometry, so the folder
//! must be outside the Git checkout.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use building_kit::report::{self, Pick};
use building_kit::{Library, Report, Role, Settings, Style, Tries};
use cli_help::Help;
use editor_core::MapSource;
use level_read::building::{self, Placements};

use super::{building_make, building_sheet, building_stand};

/// Disc maps with no level of their own.
const NOT_LEVELS: [&str; 3] = ["mainmenu", "shared", "single_player_shared"];
/// Joins tried in each style unless `--edges` says otherwise.
const EDGES: usize = 100;
/// Joins tried in one go.
const BATCH: usize = 4;
/// Modules on a sheet.
const SHOWN: usize = 24;

pub(crate) static HELP: Help = Help {
    name: "h2 building",
    usage: &[
        "h2 building report [MAP...] --out <DIR> [--style <KEY>] [--edges <N>] [--no-pictures] [--disc <ISO>]",
        "h2 building make --style <KEY> --out <DIR> [--count <N>] [--tries <N>] [--plan <FILE>] [--spires] [--fresh] [--by-hand] [--no-pictures] [--disc <ISO>]",
        "h2 building stand <FILE|DIR>... --out <DIR> [--again] [--viewer <PROGRAM>] [--no-pictures] [--disc <ISO>]",
    ],
    summary: "Make new buildings from the disc's own structures, and report what its levels cut into.",
    commands: &[
        (
            "report [MAP...]",
            "each style's modules, sizes, repeats and joins as text and JSON, and two sheets of 24 modules: one of each size and role, one of the most repeated (default: every level)",
        ),
        (
            "make",
            "new buildings from a style's own whole structures, their bays, storeys, ends and tops repeated, left out, mirrored or swapped where the cuts match: pictures, a file for each, and a report beside the game's own numbers",
        ),
        (
            "stand <FILE|DIR>...",
            "buildings of `make` as the game shows them: each on the ground of a new map in its own materials, seen whole, from where a player stands, at its door and inside, with a Spartan for size",
        ),
    ],
    options: &[
        (
            "--out <DIR>",
            "where the files go; not inside the Git checkout",
        ),
        (
            "--style <KEY>",
            "only this style, such as delta-stone or forerunner-halls; a level with no named style is a style of its own name",
        ),
        (
            "--edges <N>",
            "how many joins a style to look for the level's own neighbour at (default 100)",
        ),
        (
            "--count <N>",
            "with make: how many buildings to keep (default 12)",
        ),
        ("--tries <N>", "with make: how many to try (default 4000)"),
        (
            "--plan <FILE>",
            "with make: a drawn building.yaml whose size, storeys and ways out to come near",
        ),
        (
            "--spires",
            "with make: spires and not buildings, begun from the style's tall structures with no way in",
        ),
        (
            "--fresh",
            "with make: read the structures off the disc again, not from the cache folder",
        ),
        (
            "--by-hand",
            "with make: also try what Studio changes by hand on each structure (storeys, roofs, openings, stairs), as a table and a sheet",
        ),
        (
            "--again",
            "with stand: build the maps again that are there already",
        ),
        (
            "--viewer <PROGRAM>",
            "with stand: the level-view to draw with (default: the one beside this program)",
        ),
        ("--no-pictures", "leave the sheets and the pictures out"),
        (
            "--disc <ISO>",
            "the disc to read (default: $H2_DISC, else disc/*.iso)",
        ),
    ],
    sections: &[],
    examples: &[
        "h2 building report --out ~/building",
        "h2 building report --style delta-stone --edges 1000 --out ~/building",
        "h2 building make --style forerunner-halls --out ~/building",
        "h2 building make --style delta-stone --plan temple.yaml --out ~/building",
        "h2 building stand ~/building/each --out ~/standing",
    ],
    see: &[
        "docs/tools/building-kit/building-pieces.md",
        "docs/tools/building-chunks/building-chunks.md",
    ],
};

struct Opts {
    maps: Vec<String>,
    style: Option<String>,
    out: PathBuf,
    disc: Option<PathBuf>,
    edges: usize,
    pictures: bool,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let (mut maps, mut style, mut out, mut disc) = (Vec::new(), None, None, None);
    let (mut edges, mut pictures) = (EDGES, true);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs DIR")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            "--style" => style = Some(args.next().context("--style needs KEY")?),
            "--edges" => {
                edges = args
                    .next()
                    .context("--edges needs N")?
                    .parse()
                    .context("--edges needs a whole number")?
            }
            "--no-pictures" => pictures = false,
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => maps.push(a.to_ascii_lowercase()),
        }
    }
    if style.is_some() && !maps.is_empty() {
        return Err(HELP.error("name maps or a --style, not both"));
    }
    Ok(Opts {
        maps,
        style,
        out: out.ok_or_else(|| HELP.error("report needs --out DIR"))?,
        disc,
        edges,
        pictures,
    })
}

pub(super) fn run(mut args: Vec<String>) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("report") => {
            args.remove(0);
            make_report(parse(args)?)
        }
        Some("make") => {
            args.remove(0);
            building_make::run(args)
        }
        Some("stand") => {
            args.remove(0);
            building_stand::run(args)
        }
        Some("-h" | "--help") => HELP.exit(),
        Some(other) => Err(HELP.error(format!("no command `{other}`"))),
        None => Err(HELP.error("say what to do: report, make or stand")),
    }
}

/// The styles asked for, by the levels on the disc: `maps`' styles, `style`
/// alone, or every level's.
pub(super) fn styles(
    on_disc: &[String],
    maps: &[String],
    style: Option<&str>,
) -> Result<Vec<Style>> {
    let has = |level: &str| on_disc.iter().any(|m| m == level);
    if let Some(key) = style {
        let named = Style::named(key).or_else(|| has(key).then(|| Style::of_level(key)));
        return Ok(vec![named.with_context(|| {
            format!("no style {key}: a named one or a level of the disc")
        })?]);
    }
    if let Some(missing) = maps.iter().find(|m| !has(m)) {
        bail!("no level {missing} on the disc");
    }
    let mut out: Vec<Style> = Vec::new();
    for level in if maps.is_empty() { on_disc } else { maps } {
        let style = Style::of_level(level);
        if !out.contains(&style) {
            out.push(style);
        }
    }
    Ok(out)
}

/// `job` for each of `0..count`, on every core, in order.
fn side_by_side<T: Send>(count: usize, job: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, T)>> = Mutex::new(Vec::with_capacity(count));
    std::thread::scope(|scope| {
        for _ in 0..cores.min(count) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= count {
                        break;
                    }
                    let result = job(i);
                    done.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((i, result));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// The disc, and the levels on it.
pub(super) fn open(disc: Option<PathBuf>) -> Result<(MapSource, Vec<String>)> {
    let disc = disc.map(Ok).unwrap_or_else(super::default_disc)?;
    let source = MapSource::open(&disc)?;
    let levels = source
        .map_names()
        .iter()
        .map(|n| n.to_ascii_lowercase())
        .filter(|n| !NOT_LEVELS.contains(&n.as_str()))
        .collect();
    Ok((source, levels))
}

pub(super) fn library(source: &MapSource, style: &Style) -> Result<Library> {
    let mut structures = Vec::new();
    for level in &style.levels {
        let read = building::level(source, level, Placements::First)
            .with_context(|| format!("reading {level}"))?;
        if read.failed > 0 {
            eprintln!("{level}: {} sections did not decode", read.failed);
        }
        structures.extend(read.structures);
    }
    Ok(Library::read(style, &structures, &Settings::default())?)
}

fn make_report(o: Opts) -> Result<()> {
    hud_kit::preview::guard(&o.out)?;
    let (source, on_disc) = open(o.disc)?;
    let styles = styles(&on_disc, &o.maps, o.style.as_deref())?;
    std::fs::create_dir_all(&o.out).with_context(|| format!("create {}", o.out.display()))?;

    let start = Instant::now();
    let read = side_by_side(styles.len(), |i| library(&source, &styles[i]));
    let (mut libraries, mut failed) = (Vec::new(), Vec::new());
    for (style, library) in styles.iter().zip(read) {
        match library {
            Ok(library) => libraries.push(library),
            Err(e) => {
                eprintln!("{}: {e:#}", style.key);
                failed.push(style.key.as_str());
            }
        }
    }
    let cut = start.elapsed();

    let picks: Vec<Vec<Pick>> = libraries
        .iter()
        .map(|l| report::picks(l, o.edges))
        .collect();
    let batches: Vec<(usize, &[Pick])> = picks
        .iter()
        .enumerate()
        .flat_map(|(i, picks)| picks.chunks(BATCH).map(move |b| (i, b)))
        .collect();
    let parts = side_by_side(batches.len(), |b| {
        let (i, picks) = batches[b];
        report::try_joins(&libraries[i], picks)
    });
    let mut tries = vec![Tries::default(); libraries.len()];
    for (&(i, _), part) in batches.iter().zip(&parts) {
        tries[i].add(part);
    }
    let fitted = start.elapsed();

    let written = side_by_side(libraries.len(), |i| {
        write(&o.out, &libraries[i], &tries[i], o.pictures)
    });
    let mut reports = Vec::new();
    for (library, report) in libraries.iter().zip(written) {
        reports.push(report.with_context(|| format!("writing {}", library.style.key))?);
    }
    print!("{}", table(&reports));
    println!("\nWritten to {}", o.out.display());
    eprintln!(
        "read and cut {:.1} s, fits {:.1} s, files {:.1} s",
        cut.as_secs_f32(),
        (fitted - cut).as_secs_f32(),
        (start.elapsed() - fitted).as_secs_f32()
    );
    if failed.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("could not read {}", failed.join(", ")))
    }
}

/// Writes one style's files.
fn write(out: &Path, library: &Library, tries: &Tries, pictures: bool) -> Result<Report> {
    let report = Report::new(library, tries.clone());
    let file = |kind: &str| out.join(format!("{}.{kind}", library.style.key));
    std::fs::write(file("txt"), report.to_string())?;
    std::fs::write(file("json"), serde_json::to_vec_pretty(&report)?)?;
    if pictures {
        let typical = report::typical(library, SHOWN);
        building_sheet::draw(library, &typical, "by role and size").write(&file("png"))?;
        let repeated = report::most_repeated(library, SHOWN);
        let sheet = building_sheet::draw(library, &repeated, "the most repeated first");
        sheet.write(&out.join(format!("{}-repeats.png", library.style.key)))?;
    }
    Ok(report)
}

/// A line a style: what to look at first.
fn table(reports: &[Report]) -> String {
    let mut out = format!(
        "{:<24}{:>8}{:>7}  {:<20}{:>7}{:>9}{:>7}{:>7}{:>9}\n",
        "style",
        "modules",
        "walls",
        "middle wall",
        "solid",
        "repeated",
        "first",
        "top 5",
        "refused"
    );
    for r in reports {
        let wall = r.roles.iter().find(|row| row.role == Role::Wall);
        let [w, d, h] = wall.map_or([0.0; 3], |row| row.middle);
        let of = |part: usize, whole: usize| {
            format!("{:.0}%", 100.0 * part as f32 / whole.max(1) as f32)
        };
        let solid: f32 = r
            .solids
            .iter()
            .filter(|row| row.solid.has_body())
            .map(|row| 100.0 * row.area)
            .sum();
        let t = &r.tries;
        out += &format!(
            "{:<24}{:>8}{:>7}  {:<20}{:>7}{:>9}{:>7}{:>7}{:>9}\n",
            r.style,
            r.modules,
            wall.map_or(0, |row| row.count),
            format!("{w:.1} x {d:.1} x {h:.1}"),
            format!("{solid:.0}%"),
            of(r.repeats.modules, r.modules),
            of(t.first, t.asked),
            of(t.first + t.top_five, t.asked),
            of(t.refused.values().sum(), t.asked),
        );
    }
    out += "solid: the share of area in modules with a body\n";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_names_every_flag() {
        // `make` is read in `building_make`, `stand` in `building_stand`.
        let elsewhere = [
            "--count",
            "--tries",
            "--plan",
            "--spires",
            "--fresh",
            "--by-hand",
            "--again",
            "--viewer",
        ];
        cli_help::assert_help_documented!(super::HELP, &elsewhere);
    }

    #[test]
    fn styles_come_from_the_levels_asked_for() {
        let disc = ["05a_deltaapproach", "zanzibar"].map(String::from);
        let keys = |maps: &[&str], style: Option<&str>| {
            let maps: Vec<String> = maps.iter().map(|m| m.to_string()).collect();
            styles(&disc, &maps, style)
                .map(|s| s.into_iter().map(|s| s.key).collect::<Vec<_>>())
                .map_err(|e| e.to_string())
        };
        let every = vec!["delta-stone".to_string(), "zanzibar".to_string()];
        assert_eq!(keys(&[], None), Ok(every));
        assert_eq!(
            keys(&["zanzibar", "zanzibar"], None),
            Ok(vec!["zanzibar".into()])
        );
        assert_eq!(
            keys(&[], Some("delta-stone")),
            Ok(vec!["delta-stone".into()])
        );
        assert_eq!(keys(&[], Some("zanzibar")), Ok(vec!["zanzibar".into()]));
        assert!(keys(&["midship"], None).is_err() && keys(&[], Some("boxes")).is_err());
    }

    #[test]
    fn jobs_come_back_in_order() {
        assert_eq!(
            side_by_side(100, |i| i * 2),
            (0..100).map(|i| i * 2).collect::<Vec<_>>()
        );
        assert!(side_by_side(0, |i| i).is_empty());
    }

    #[test]
    fn report_needs_somewhere_to_write() {
        let words = |w: &[&str]| w.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert!(parse(words(&["lockout"])).is_err());
        let o = parse(words(&[
            "Lockout",
            "--out",
            "x",
            "--edges",
            "7",
            "--no-pictures",
        ]))
        .unwrap();
        assert_eq!(
            (o.maps, o.edges, o.pictures),
            (words(&["lockout"]), 7, false)
        );
        assert!(parse(words(&["lockout", "--style", "lockout", "--out", "x"])).is_err());
    }
}
