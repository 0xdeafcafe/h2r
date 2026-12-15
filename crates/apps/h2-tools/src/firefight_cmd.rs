//! `h2 firefight kit`: build a Firefight package from the user's disc.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use cli_help::Help;
use vfs::Backend;
use firefight_kit::{ClassSpec, Classes, Config, Dropship, Faction, Mode, Team};
use scenario_edit::{MapSource, recipe};

pub(crate) static HELP: Help = Help {
    name: "h2 firefight",
    usage: &["h2 firefight kit MAP [OPTIONS]"],
    summary: "Build a Firefight package, <data>/maps/firefight-MAP, from a multiplayer map on the disc.",
    commands: &[("kit MAP", "build the package from the disc map MAP (e.g. beavercreek)")],
    options: &[
        ("--disc <PATH>", "the disc, an .iso or extracted folder (default: the default disc)"),
        ("--data <DIR>", "the data folder (default: the user's data directory)"),
        ("--tags <DIR>", "the tag tree the Elite, classes and ships are read from (default: <data>/tags)"),
        ("--home <red|blue>", "the team whose base is the home base (default red)"),
        ("--replace", "update an existing package of the same name"),
        ("--probe", "build the firefight-probe test map, one squad of two Elites"),
        ("--open", "build the open kit, firefight-open-MAP: no drop zones or bases, squads placed at run time"),
    ],
    sections: &[
        (
            "CLASS OPTIONS",
            &[
                ("--retail-classes", "put the retail class table first: Grunt, Jackal, Drone, Brute, Hunter"),
                ("--class <SPEC>", "add a class, NAME=DONOR:CHAR_PATH (or NAME@FACTION=...); repeats"),
                ("--classes <FILE>", "read one class per line from FILE (blank lines and # are skipped)"),
                ("--cut", "drop classes from the end of the list until the build fits"),
            ],
        ),
        (
            "LAYOUT OPTIONS",
            &[
                ("--layout", "take the drops from the map's authored layout (coagulation, zanzibar)"),
                ("--layout-report", "print the map's flags, anchors and costs; build nothing"),
                ("--dropship <auto|phantom|spirit|none>", "the ship squads arrive by (default auto)"),
            ],
        ),
    ],
    examples: &[
        "h2 firefight kit beavercreek",
        "h2 firefight kit coagulation --layout --retail-classes --replace",
        "h2 firefight kit zanzibar --layout-report",
    ],
    see: &[],
};

struct Args {
    base: String,
    disc: Option<PathBuf>,
    data: Option<PathBuf>,
    /// `--tags`: the tag tree the Elite's rows are read from.
    tags: Option<PathBuf>,
    probe: bool,
    /// `--open`: the open kit (`Mode::Open`), no zones and no bases.
    open: bool,
    replace: bool,
    config: Config,
    classes: Vec<Wanted>,
    /// `--retail-classes`: the retail class table before `classes`.
    retail: bool,
    cut: bool,
    /// `--layout-report`: print the census and build nothing.
    report: bool,
}

/// One requested class: a donor disc map and a `char` tag in it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    name: String,
    donor: String,
    path: String,
    faction: Faction,
}

/// `NAME=DONOR:CHAR_PATH`, or `NAME@FACTION=DONOR:CHAR_PATH` with FACTION
/// `covenant` (the default), `flood` or `human`.
fn parse_class(text: &str) -> Result<Wanted> {
    let bad = || format!("a class is NAME=DONOR:CHAR_PATH, got {text:?}");
    let (name, rest) = text.split_once('=').with_context(bad)?;
    let (name, faction) = match name.split_once('@') {
        None => (name, Faction::Covenant),
        Some((name, faction)) => (
            name,
            Faction::ALL
                .into_iter()
                .find(|f| f.name() == faction.trim())
                .with_context(bad)?,
        ),
    };
    let (donor, path) = rest.split_once(':').with_context(bad)?;
    let (name, donor, path) = (name.trim(), donor.trim().to_ascii_lowercase(), path.trim());
    let donor = donor.strip_suffix(".map").unwrap_or(&donor).to_owned();
    if name.is_empty() || path.is_empty() || !content::manifest::is_map_name(&donor) {
        bail!("{}", bad());
    }
    Ok(Wanted {
        name: name.to_owned(),
        donor,
        path: path.to_owned(),
        faction,
    })
}

/// A class table: one class per line, `#` comments and blank lines skipped.
fn parse_table(text: &str) -> Result<Vec<Wanted>> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|(i, l)| parse_class(l).with_context(|| format!("class table line {}", i + 1)))
        .collect()
}

/// The retail class table ([`firefight_kit::retail`]) with each class's
/// first donor `on_disc` says the disc has.
fn retail_wanted(on_disc: impl FnMut(&str) -> bool) -> Result<Vec<Wanted>> {
    Ok(firefight_kit::retail::choose(on_disc)
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .map(|(name, donor, path)| Wanted {
            name: name.to_owned(),
            donor: donor.to_owned(),
            path: path.to_owned(),
            faction: Faction::Covenant,
        })
        .collect())
}

/// The donor maps the list names, first use first, and each class as a
/// spec indexing them. A name used twice is an error: palette rows and
/// costs are by name.
fn plan(wanted: &[Wanted]) -> Result<(Vec<String>, Vec<ClassSpec>)> {
    let mut donors: Vec<String> = Vec::new();
    let mut specs: Vec<ClassSpec> = Vec::new();
    for w in wanted {
        if specs.iter().any(|s| s.name == w.name) {
            bail!("class {} is listed twice", w.name);
        }
        let donor = match donors.iter().position(|d| *d == w.donor) {
            Some(i) => i,
            None => {
                donors.push(w.donor.clone());
                donors.len() - 1
            }
        };
        specs.push(ClassSpec {
            name: w.name.clone(),
            donor,
            path: w.path.clone(),
            faction: w.faction,
        });
    }
    Ok((donors, specs))
}

/// The class list over the tag tree at `tree`, `names` the donor maps
/// (`h2 tags extract`'s manifests) the tags are read as.
fn classes_from<'a>(
    tree: &'a std::path::Path,
    names: &'a [String],
    specs: Vec<ClassSpec>,
    cut_to_fit: bool,
) -> Classes<'a> {
    Classes {
        tree,
        donors: names.iter().map(String::as_str).collect(),
        specs,
        cut_to_fit,
    }
}

/// The tag tree: `--tags`, else `<data>/tags`.
fn tag_tree(tags: Option<&std::path::Path>, data: Option<&std::path::Path>) -> PathBuf {
    match tags {
        Some(tags) => tags.to_path_buf(),
        None => data
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(content::store::default_data_root)
            .join("tags"),
    }
}

/// Whether the tree at `tree` has a manifest for the retail map `donor`.
fn extracted(tree: &std::path::Path, donor: &str) -> bool {
    tags::repo::TagRepo::open(tree).is_ok_and(|repo| repo.has_manifest(donor))
}

/// The campaign Elite's behaviour rows, from the tag tree: `--tags`, else
/// `<data>/tags`.
fn elite_rows(
    tags: Option<&std::path::Path>,
    data: Option<&std::path::Path>,
) -> Result<firefight_kit::EliteRows> {
    firefight_kit::EliteRows::from_tree(&tag_tree(tags, data)).map_err(anyhow::Error::msg)
}

fn read_disc_map(disc: &std::path::Path, name: &str) -> Result<Vec<u8>> {
    let file = vfs::open_disc(disc)
        .with_context(|| format!("opening the disc {}", disc.display()))?
        .host_file(&format!("maps\\{name}.map"))
        .with_context(|| format!("{} has no maps/{name}.map", disc.display()))?;
    Ok(MapSource::region(file.path, Some((file.offset, file.len))).read_base()?)
}

fn parse(words: Vec<String>) -> Result<Option<Args>> {
    let mut it = words.into_iter();
    match it.next().as_deref() {
        Some("kit") => {}
        Some("-h" | "--help") => return Ok(None),
        _ => return Err(HELP.error("expected `kit`")),
    }
    let mut base = None;
    let mut disc = None;
    let mut data = None;
    let mut tags = None;
    let mut probe = false;
    let mut open = false;
    let mut replace = false;
    let mut config = Config::default();
    let mut classes = Vec::new();
    let mut retail = false;
    let mut cut = false;
    let mut report = false;
    let mut layout = false;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--probe" => probe = true,
            "--open" => open = true,
            "--replace" => replace = true,
            "--cut" => cut = true,
            "--layout" => layout = true,
            "--layout-report" => report = true,
            "--retail-classes" => retail = true,
            "--class" => {
                classes.push(parse_class(&it.next().context("--class requires NAME=DONOR:CHAR_PATH")?)?)
            }
            "--classes" => {
                let file = it.next().context("--classes requires a file")?;
                let text = std::fs::read_to_string(&file)
                    .with_context(|| format!("reading the class table {file}"))?;
                classes.extend(parse_table(&text)?);
            }
            "--dropship" => {
                let kind = it.next().context("--dropship requires auto, phantom, spirit or none")?;
                config.dropship = Dropship::parse(&kind).with_context(|| {
                    format!("--dropship takes auto, phantom, spirit or none, got {kind:?}")
                })?;
            }
            "--home" => {
                let team = it.next().context("--home requires red or blue")?;
                config.home = Team::parse(&team)
                    .with_context(|| format!("--home takes red or blue, got {team:?}"))?;
            }
            "--disc" => disc = Some(PathBuf::from(it.next().context("--disc requires a path")?)),
            "--data" => {
                data = Some(PathBuf::from(
                    it.next().context("--data requires a directory")?,
                ))
            }
            "--tags" => tags = Some(PathBuf::from(it.next().context("--tags requires a directory")?)),
            name if base.is_none() && !name.starts_with('-') => {
                let name = name.to_ascii_lowercase();
                let name = name.strip_suffix(".map").unwrap_or(&name);
                if !content::manifest::is_map_name(name) {
                    bail!("expected a disc map name such as coagulation, got {arg:?}");
                }
                base = Some(name.to_owned());
            }
            _ => return Err(HELP.unknown(&arg)),
        }
    }
    let base = base.ok_or_else(|| HELP.error("kit needs a MAP"))?;
    if open && (probe || layout) {
        bail!("--open places no drops: it takes neither --probe nor --layout");
    }
    if layout {
        config.layout = Some(
            firefight_kit::builtin::for_map(&base)
                .with_context(|| format!("{base} has no authored layout"))?,
        );
    }
    Ok(Some(Args {
        base,
        disc,
        data,
        tags,
        probe,
        open,
        replace,
        config,
        classes,
        retail,
        cut,
        report,
    }))
}

pub fn run(words: Vec<String>) -> Result<()> {
    let Some(mut args) = parse(words)? else {
        print!("{}", HELP.render());
        return Ok(());
    };
    if args.report {
        let disc = args.disc.map(Ok).unwrap_or_else(crate::default_disc)?;
        let bytes = read_disc_map(&disc, &args.base)?;
        let elite = elite_rows(args.tags.as_deref(), args.data.as_deref())?;
        print!(
            "{}",
            firefight_kit::builtin::layout_report(&bytes, &args.base, &args.config, &elite)?
        );
        return Ok(());
    }
    let (mode, dir) = if args.probe {
        let recipe = recipe::built_in_named("firefight-probe")?.on_base(&args.base)?;
        (Mode::Probe, recipe.package_dir())
    } else if args.open {
        (Mode::Open, format!("firefight-open-{}", args.base))
    } else {
        (Mode::Kit, format!("firefight-{}", args.base))
    };
    let disc = args.disc.map(Ok).unwrap_or_else(crate::default_disc)?;
    let bytes = read_disc_map(&disc, &args.base)?;
    if args.probe && (!args.classes.is_empty() || args.retail || args.cut) {
        bail!("--probe takes no classes");
    }
    // The classes, ships and pods are tags of the tag tree; a donor is a
    // campaign map whose tags it has extracted.
    let tree = tag_tree(args.tags.as_deref(), args.data.as_deref());
    let mut wanted = Vec::new();
    if args.retail {
        wanted = retail_wanted(|donor| extracted(&tree, donor))?;
    }
    wanted.extend(args.classes);
    let (mut donor_names, specs) = plan(&wanted)?;
    // The ships come from campaign maps, when the tree has them and no
    // class already named them.
    if !args.probe && matches!(args.config.dropship, Dropship::Auto | Dropship::Phantom) {
        for donor in firefight_kit::builtin::SHIP_DONORS {
            if !donor_names.iter().any(|d| d == donor) && extracted(&tree, donor) {
                donor_names.push(donor.to_owned());
            }
        }
    }
    // How high the campaign holds the ships over the floor, when ships are asked.
    if !args.probe && args.config.dropship != Dropship::None {
        let mut survey = firefight_kit::ship::HoverSurvey::default();
        for name in firefight_kit::builtin::HOVER_MAPS {
            let Ok(bytes) = read_disc_map(&disc, name) else { continue };
            let mut map = map::Map::from_reader(std::io::Cursor::new(bytes))
                .with_context(|| format!("reading {name}"))?;
            survey.add_map(name, &mut map).with_context(|| format!("surveying {name}"))?;
        }
        // The tool builds once: the survey lives as long as the process.
        args.config.ship_hovers = Some(Box::leak(Box::new(survey)));
    }
    let classes = (!specs.is_empty() || !donor_names.is_empty())
        .then(|| classes_from(&tree, &donor_names, specs, args.cut));
    let elite = elite_rows(args.tags.as_deref(), args.data.as_deref())?;
    let data = args.data.unwrap_or_else(content::store::default_data_root);
    let maps = content::store::maps_dir(&data);
    let saved = firefight_kit::build_package_with(
        &bytes,
        &args.base,
        mode,
        &args.config,
        classes.as_ref(),
        &elite,
        &maps,
        &dir,
        args.replace,
    )?;
    println!("{}", maps.join(dir).display());
    println!("MapId {}", saved.id);
    println!("{} drop zones, {} squads", saved.zones, saved.squads);
    let [home, other] = saved.bases.points;
    println!(
        "home base ({:?} team) at {home:?}, other base at {other:?}, from the {:?}",
        saved.bases.home, saved.bases.source
    );
    println!("{}", saved.costs);
    for c in &saved.classes {
        println!(
            "class {}: {} tags, {} sounds, {} bytes of tag memory",
            c.name, c.tags, c.sounds, c.bytes
        );
    }
    for ship in [&saved.ship, &saved.pelican].into_iter().flatten() {
        println!("{ship}");
    }
    if let Some(pods) = &saved.pods {
        println!("{pods}");
    }
    for step in &saved.fitted {
        println!("fit: {step}: {} (short of tag headroom)", step.reason());
    }
    for name in &saved.cut {
        println!("cut {name} (over the tag headroom)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    use super::*;

    fn args(words: &str) -> Result<Option<Args>> {
        parse(words.split_whitespace().map(str::to_owned).collect())
    }

    #[test]
    fn the_tag_tree_is_named_by_tags_and_a_missing_one_is_named() {
        let a = args("kit lockout --tags own-tags").unwrap().unwrap();
        assert_eq!(a.tags.unwrap(), PathBuf::from("own-tags"));
        assert!(args("kit lockout").unwrap().unwrap().tags.is_none());
        assert!(args("kit lockout --tags").is_err());
        let error = elite_rows(Some(std::path::Path::new("/no/such/tags")), None).unwrap_err();
        assert!(error.to_string().contains("/no/such/tags"), "{error}");
    }

    #[test]
    fn open_builds_no_drops_and_takes_no_probe_or_layout() {
        let a = args("kit coagulation --open").unwrap().unwrap();
        assert!(a.open && !a.probe);
        assert!(!args("kit coagulation").unwrap().unwrap().open);
        for bad in ["kit coagulation --open --probe", "kit coagulation --probe --open", "kit coagulation --open --layout"] {
            let error = args(bad).err().expect(bad).to_string();
            assert!(error.contains("--open"), "{bad}: {error}");
        }
    }

    #[test]
    fn the_probe_builds_on_a_named_disc_map() {
        let a = args("kit Lockout.map --probe --disc disc.iso --data own-data --replace")
            .unwrap()
            .unwrap();
        assert_eq!(a.base, "lockout");
        assert!(a.probe && a.replace);
        assert_eq!(a.disc.unwrap(), PathBuf::from("disc.iso"));
        assert_eq!(a.data.unwrap(), PathBuf::from("own-data"));
        assert!(!args("kit lockout").unwrap().unwrap().probe);
        assert_eq!(args("kit lockout").unwrap().unwrap().config.home, Team::Red);
        for bad in [
            "kit",
            "kit ../some-file",
            "kit one two",
            "kit one --disc",
            "kit one --home",
            "kit one --home green",
        ] {
            assert!(args(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_layout_options_name_the_maps_authored_layout() {
        let plain = args("kit coagulation").unwrap().unwrap();
        assert!(plain.config.layout.is_none() && !plain.report);
        let a = args("kit coagulation --layout").unwrap().unwrap();
        assert_eq!(a.config.layout.unwrap().map, "coagulation");
        let r = args("kit Zanzibar.map --layout-report").unwrap().unwrap();
        assert!(r.report && r.config.layout.is_none());
        // A map with no layout is named, not quietly built without one.
        let err = args("kit lockout --layout").err().unwrap();
        assert!(format!("{err:#}").contains("lockout has no authored layout"));
    }

    #[test]
    fn the_home_option_picks_a_team() {
        let a = args("kit beavercreek --home blue").unwrap().unwrap();
        assert_eq!(a.base, "beavercreek");
        assert_eq!(a.config.home, Team::Blue);
        let red = args("kit beavercreek --home Red").unwrap().unwrap();
        assert_eq!(red.config.home, Team::Red);
    }

    #[test]
    fn classes_are_named_by_donor_and_char_path() {
        let a = args(
            "kit beavercreek --class grunt=01b_Spacestation.map:characters\\grunt\\grunt --cut",
        )
        .unwrap()
        .unwrap();
        assert!(a.cut);
        assert_eq!(
            a.classes,
            vec![Wanted {
                name: "grunt".into(),
                donor: "01b_spacestation".into(),
                path: "characters\\grunt\\grunt".into(),
                faction: Faction::Covenant,
            }]
        );
        for bad in [
            "kit one --class grunt",
            "kit one --class grunt=donor",
            "kit one --class =d:p",
            "kit one --class g=:p",
            "kit one --class g=../d:p",
            "kit one --class g=d:",
            "kit one --class",
            "kit one --classes /no/such/class-table",
        ] {
            assert!(args(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_retail_table_comes_first_from_the_discs_own_maps() {
        let a = args("kit zanzibar --retail-classes --class mine=03a_oldmombasa:x --cut")
            .unwrap()
            .unwrap();
        assert!(a.retail && a.cut);
        assert!(!args("kit zanzibar").unwrap().unwrap().retail);
        let mut wanted = retail_wanted(|_| true).unwrap();
        let names: Vec<_> = wanted.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["grunt", "jackal", "drone", "brute", "hunter"]);
        assert_eq!(wanted[3].donor, "08a_deltacliffs");
        assert_eq!(wanted[0].path, r"objects\characters\grunt\ai\grunt");
        // Outskirts gives four classes: one donor read for them.
        wanted.extend(a.classes);
        let (donors, specs) = plan(&wanted).unwrap();
        assert_eq!(donors, ["03a_oldmombasa", "08a_deltacliffs"]);
        assert_eq!(specs.len(), 6);
        // A class listed by hand under a table name is refused.
        let twice = [retail_wanted(|_| true).unwrap(), parse_table("grunt=a:b").unwrap()].concat();
        assert!(plan(&twice).is_err());
        // A disc without any of a class's donors is refused by class.
        let error = retail_wanted(|d| d.starts_with("03")).unwrap_err().to_string();
        assert!(error.contains("brute"), "{error}");
    }

    #[test]
    fn a_class_may_name_its_faction() {
        let list = parse_table("g=a:x\nf@flood=b:y\nm@human=a:z\n").unwrap();
        let factions: Vec<_> = list.iter().map(|w| w.faction).collect();
        assert_eq!(factions, [Faction::Covenant, Faction::Flood, Faction::Human]);
        assert_eq!(list[1].name, "f");
        let (_, specs) = plan(&list).unwrap();
        assert_eq!(specs[1].faction, Faction::Flood);
        assert!(parse_table("f@elves=b:y").is_err());
    }

    #[test]
    fn a_table_skips_comments_and_names_its_bad_line() {
        let table = "# invented\n\ngrunt=a:c\\grunt\n  jackal = b : c\\jackal \n";
        let list = parse_table(table).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!((list[1].name.as_str(), list[1].donor.as_str()), ("jackal", "b"));
        assert_eq!(list[1].path, "c\\jackal");
        let error = format!("{:#}", parse_table("a=b:c\nnope\n").unwrap_err());
        assert!(error.contains("line 2"), "{error}");
    }

    #[test]
    fn the_plan_shares_donors_in_first_use_order() {
        let list = parse_table("g=a:x\nj=b:y\nb=a:z\n").unwrap();
        let (donors, specs) = plan(&list).unwrap();
        assert_eq!(donors, ["a", "b"]);
        let at: Vec<_> = specs.iter().map(|s| (s.name.as_str(), s.donor)).collect();
        assert_eq!(at, [("g", 0), ("j", 1), ("b", 0)]);
        assert_eq!(specs[2].path, "z");
        let twice = parse_table("g=a:x\ng=b:y\n").unwrap();
        assert!(plan(&twice).unwrap_err().to_string().contains("twice"));
        assert!(plan(&[]).unwrap().1.is_empty());
    }

    #[test]
    fn the_class_list_keeps_donor_names_and_order() {
        let list = parse_table("g=a:x\nj=b:y\n").unwrap();
        let (names, specs) = plan(&list).unwrap();
        let tree = std::path::Path::new("own-tags");
        let with = classes_from(tree, &names, specs, true);
        assert!(with.cut_to_fit);
        assert_eq!(with.tree, tree);
        assert_eq!(with.donors, ["a", "b"]);
        assert_eq!(with.specs[1].name, "j");
        // A tree with no manifest for a donor does not have it extracted.
        assert!(!extracted(std::path::Path::new("/no/such/tags"), "a"));
    }
}
