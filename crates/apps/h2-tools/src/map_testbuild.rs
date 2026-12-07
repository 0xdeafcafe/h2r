//! `h2 map testbuild`: write builder load-test maps for `H2_MAP_DIR`.
//! See docs/formats/map/map-builder.md, "Load tests".
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use cli_help::Help;
use map::Map;

use crate::safe_out::{self, OutDir};

pub(crate) static HELP: Help = Help {
    name: "h2 map",
    usage: &["h2 map testbuild [DISC] --out <DIR> [OPTIONS]"],
    summary: "Write builder load-test maps to load with H2_MAP_DIR.",
    commands: &[("testbuild [DISC]", "write DIR/moved/NAME.map and DIR/<fresh variant>/NAME.map from the disc's map")],
    options: &[
        ("--out <DIR>", "where to write (required)"),
        ("--map <NAME>", "the disc map to rebuild (default lockout)"),
        ("--keep-tail", "write only the fresh variant, keeping the retail index tail"),
        ("--keep-header", "write only the fresh variant, keeping the retail header"),
        ("--relocate-all", "write only DIR/relocated/NAME.map, every relocatable tag at a new address"),
        ("--force", "overwrite existing output"),
    ],
    sections: &[("ENVIRONMENT", &[("H2_MAP_DIR", "set it to DIR/<variant> to load a written map: h2 play DISC --level NAME")])],
    examples: &["h2 map testbuild --out /tmp/lt", "h2 map testbuild disc/halo2.iso --map 01a_tutorial --out /tmp/lt --relocate-all"],
    see: &["docs/formats/map/map-builder.md", "docs/formats/tags/tag-schema.md"],
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Args {
    pub disc: Option<PathBuf>,
    pub out: PathBuf,
    pub map: String,
    pub keep_tail: bool,
    pub keep_header: bool,
    pub relocate_all: bool,
    pub force: bool,
}

impl Args {
    /// Subfolder of the fresh variant: `fresh`, plus one suffix per kept
    /// retail part, so bisecting loads never overwrite each other.
    pub fn fresh_dir(&self) -> String {
        let mut name = String::from("fresh");
        if self.keep_tail {
            name.push_str("-keep-tail");
        }
        if self.keep_header {
            name.push_str("-keep-header");
        }
        name
    }
}

/// Parse the arguments after `h2 map`. `Ok(None)` means help was printed.
pub(crate) fn parse(args: &[String]) -> Result<Option<Args>> {
    let mut it = args.iter();
    match it.next().map(String::as_str) {
        Some("testbuild") => {}
        Some("-h" | "--help") => return Ok(None),
        _ => return Err(HELP.error("expected `testbuild`")),
    }
    let mut disc = None;
    let mut out = None;
    let mut map = None;
    let (mut keep_tail, mut keep_header, mut force) = (false, false, false);
    let mut relocate_all = false;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--out" => {
                if out.is_some() {
                    return Err(HELP.error("--out specified twice"));
                }
                out = Some(PathBuf::from(
                    it.next().context("--out requires a directory")?,
                ));
            }
            "--map" => {
                if map.is_some() {
                    return Err(HELP.error("--map specified twice"));
                }
                map = Some(it.next().context("--map requires a map name")?.clone());
            }
            "--keep-tail" => keep_tail = true,
            "--keep-header" => keep_header = true,
            "--relocate-all" => relocate_all = true,
            "--force" => force = true,
            "-h" | "--help" => return Ok(None),
            a if a.starts_with('-') => return Err(HELP.unknown(a)),
            a => {
                if disc.is_some() {
                    return Err(HELP.unknown(a));
                }
                disc = Some(PathBuf::from(a));
            }
        }
    }
    if relocate_all && (keep_tail || keep_header) {
        bail!("--relocate-all writes its own variant; drop --keep-tail/--keep-header");
    }
    let map = map.unwrap_or_else(|| "lockout".into());
    let map = map.strip_suffix(".map").unwrap_or(&map).to_owned();
    if map.is_empty() || !map.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        bail!("--map takes a disc map name such as lockout or 01a_tutorial");
    }
    Ok(Some(Args {
        disc,
        out: out.ok_or_else(|| HELP.error("--out is required"))?,
        map,
        keep_tail,
        keep_header,
        relocate_all,
        force,
    }))
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let Some(args) = parse(&args)? else {
        print!("{}", HELP.render());
        return Ok(());
    };
    let disc = args
        .disc
        .clone()
        .map(Ok)
        .unwrap_or_else(super::default_disc)?;
    safe_out::protect(&disc);
    let mut iso = xiso::Xiso::open(BufReader::new(
        File::open(&disc).with_context(|| format!("opening {}", disc.display()))?,
    ))?;
    let wanted = format!("{}.map", args.map);
    let entries = iso.entries()?;
    let entry = entries
        .iter()
        .find(|e| {
            !e.is_dir
                && e.path
                    .rsplit(['/', '\\'])
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
        })
        .with_context(|| format!("{wanted} is not on {}", disc.display()))?;
    let mut map = crate::maps::disc_map(&disc, iso.partition_offset(), entry)?;
    map.validate_checksum()
        .context("the disc map's checksum does not match")?;
    let out = OutDir::new(&args.out, args.force)?.protecting(&disc);

    if args.relocate_all {
        return relocated(&args, &disc, &out, &wanted, &mut map);
    }

    // The keep flags only bisect the fresh variant; moved doesn't change.
    if !(args.keep_tail || args.keep_header) {
        let (moved, summary) = tags::rebuild::moved_variant(&mut map)?;
        let (bytes, layout) = moved
            .build()
            .context("building the moved variant (try a smaller map, e.g. lockout)")?;
        check(&bytes, &map)?;
        let path = out.write(&["moved".into(), wanted.clone()], &bytes)?;
        println!(
            "moved: {} ({} bytes): {}/{} bitmaps at new addresses, {} LODs ({} bytes) of pixels in new raw data, metadata {:#x}",
            path.display(),
            layout.file_size,
            summary.relocated,
            summary.bitmaps,
            summary.moved.moved_lods,
            summary.moved.moved_bytes,
            layout.memory_size,
        );
    }

    let (fresh, cleared) =
        tags::rebuild::fresh_variant(&mut map, args.keep_tail, args.keep_header)?;
    let (bytes, layout) = fresh.build().context("building the fresh variant")?;
    check(&bytes, &map)?;
    let path = out.write(&[args.fresh_dir(), wanted.clone()], &bytes)?;
    println!(
        "{}: {} ({} bytes): index tail {}, header {}, retail salts",
        args.fresh_dir(),
        path.display(),
        layout.file_size,
        if args.keep_tail {
            "kept".to_string()
        } else {
            format!("cleared ({cleared} nonzero bytes)")
        },
        if args.keep_header {
            "kept"
        } else {
            "from scratch (low-detail fields kept)"
        },
    );
    println!(
        "load with: H2_MAP_DIR={}/<variant> h2 play {} --level {}",
        args.out.display(),
        disc.display(),
        args.map
    );
    Ok(())
}

/// `--relocate-all`: every movable tag rebuilt from the inferred schema and
/// placed in reverse slot order (so each lands elsewhere), or in slot order
/// if fragmentation would overflow the tag memory.
fn relocated<R: std::io::Read + std::io::Seek>(
    args: &Args,
    disc: &std::path::Path,
    out: &OutDir,
    wanted: &str,
    map: &mut Map<R>,
) -> Result<()> {
    let mut order = "reverse slot";
    let (ids, bytes, layout) = match tags::schema::relocated_variant(map, true, true)
        .map_err(anyhow::Error::from)
        .and_then(|(set, ids)| Ok((ids, set.build()?)))
    {
        Ok((ids, (bytes, layout))) => (ids, bytes, layout),
        Err(e) => {
            println!("reverse order failed ({e}); trying slot order");
            order = "slot";
            let (set, ids) = tags::schema::relocated_variant(map, false, true)?;
            let (bytes, layout) = set
                .build()
                .context("building the relocated variant (this map is at the tag-memory bound)")?;
            (ids, bytes, layout)
        }
    };
    check(&bytes, map)?;
    let built = Map::from_reader(Cursor::new(&bytes))?;
    let moved = ids
        .iter()
        .filter(|id| {
            let a = map
                .tag(**id)
                .ok()
                .and_then(|t| t.location)
                .map(|l| l.address);
            let b = built
                .tag(**id)
                .ok()
                .and_then(|t| t.location)
                .map(|l| l.address);
            a != b
        })
        .count();
    let path = out.write(&["relocated".into(), wanted.to_owned()], &bytes)?;
    println!(
        "relocated: {} ({} bytes): {}/{} tags rebuilt from the schema ({order} order), {moved} at new addresses, metadata {:#x}",
        path.display(),
        layout.file_size,
        ids.len(),
        map.tags().len(),
        layout.memory_size,
    );
    println!(
        "load with: H2_MAP_DIR={}/relocated h2 play {} --level {}",
        args.out.display(),
        disc.display(),
        args.map
    );
    Ok(())
}

/// The built map must read back with the same tags and a valid checksum.
fn check<R: std::io::Read + std::io::Seek>(bytes: &[u8], source: &Map<R>) -> Result<()> {
    let mut built = Map::from_reader(Cursor::new(bytes))?;
    built.validate_checksum()?;
    if built.tags().len() != source.tags().len()
        || built
            .tags()
            .iter()
            .zip(source.tags())
            .any(|(a, b)| (a.id, a.group, &a.name) != (b.id, b.group, &b.name))
    {
        bail!("built map's tags differ from the source");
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

    fn args(s: &str) -> Result<Option<Args>> {
        parse(&s.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn defaults_and_flags() {
        let a = args("testbuild --out /tmp/x").unwrap().unwrap();
        assert_eq!(
            a,
            Args {
                disc: None,
                out: "/tmp/x".into(),
                map: "lockout".into(),
                keep_tail: false,
                keep_header: false,
                relocate_all: false,
                force: false,
            }
        );
        let a = args("testbuild --out o --relocate-all --map zanzibar")
            .unwrap()
            .unwrap();
        assert!(a.relocate_all);
        assert_eq!(a.map, "zanzibar");
        assert_eq!(a.fresh_dir(), "fresh");
        let a = args("testbuild disc/halo2.iso --map 01a_tutorial.map --keep-header --out o --keep-tail --force")
            .unwrap()
            .unwrap();
        assert_eq!(a.disc, Some("disc/halo2.iso".into()));
        assert_eq!(a.map, "01a_tutorial");
        assert!(a.keep_tail && a.keep_header && a.force);
        assert_eq!(a.fresh_dir(), "fresh-keep-tail-keep-header");
        assert_eq!(
            args("testbuild --out o --keep-header")
                .unwrap()
                .unwrap()
                .fresh_dir(),
            "fresh-keep-header"
        );
    }

    #[test]
    fn bad_arguments_are_rejected() {
        assert!(args("testbuild").is_err()); // no --out
        assert!(args("other --out o").is_err());
        assert!(args("").is_err());
        assert!(args("testbuild --out").is_err());
        assert!(args("testbuild --out a --out b").is_err());
        assert!(args("testbuild --out a --map").is_err());
        assert!(args("testbuild --out a --map ../x").is_err());
        assert!(args("testbuild --out a --bogus").is_err());
        assert!(args("testbuild --out a --relocate-all --keep-tail").is_err());
        assert!(args("testbuild a.iso b.iso --out o").is_err());
        assert!(args("--help").unwrap().is_none());
        assert!(args("testbuild --help").unwrap().is_none());
    }
}
