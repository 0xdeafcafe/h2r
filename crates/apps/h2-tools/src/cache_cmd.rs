//! `h2 cache export|check|import|info`: write a map as a cache file for another
//! engine, or another engine's as one for this (docs/formats/map/cache-targets.md).
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cli_help::Help;
use map::CacheTarget;
use serde_json::{Value, json};
use tags::cache_export::{Exported, Report, export_map, survey_map};

use crate::safe_out::OutDir;

pub(crate) static HELP: Help = Help {
    name: "h2 cache",
    usage: &[
        "h2 cache export MAP --target <TARGET> --out <FILE> [OPTIONS]",
        "h2 cache check MAP [--target <TARGET>] [OPTIONS]",
        "h2 cache import MAP --out <FILE> [--tags <DIR>] [--caches <DIR>] [OPTIONS]",
        "h2 cache info MAP [--json]",
    ],
    summary: "Export a map as a cache file for retail Xbox, this engine, Halo 2 Vista or MCC; import a Halo 2 Vista map.",
    commands: &[
        ("export MAP", "write MAP as a cache file for the target"),
        ("check MAP", "say what an export would change or refuse; write nothing"),
        ("import MAP", "write a Halo 2 Vista map as a cache file for this engine, over the Xbox tag store"),
        ("info MAP", "say which container a cache file is (Xbox, Vista or MCC) and what its index holds"),
    ],
    options: &[
        ("--target <TARGET>", "xbox, port, vista or mcc (export: required; check: xbox)"),
        ("-o, --out <FILE>", "the cache file to write (export, import: required)"),
        ("--json", "print the report as JSON"),
        ("--force", "overwrite an existing output"),
        ("--target-maps <DIR>", "vista, mcc: the target game's maps, for the shader templates, passes and cursor"),
        ("--shared", "vista, mcc: leave the tags the --target-maps name in the shared map to it"),
        ("--caches <PATH>", "vista, mcc: the folder or Halo 2 disc image with the Xbox shared caches MAP points into; import: the folder of the Vista ones (default: MAP's folder)"),
        ("--disc <ISO|XBE>", "vista, mcc: the Xbox disc or its default.xbe, for the scene palette P8 bump and P8 images widen through (default: $H2_DISC, then the disc in disc/)"),
        ("--tags <DIR>", "import: the Xbox tag store (default: the data root's)"),
    ],
    sections: &[(
        "TARGET",
        &[
            ("xbox", "retail Halo 2: this engine's tag groups, extension areas and raised bounds taken out"),
            ("port", "this engine: the map as it is, checked"),
            ("vista", "Halo 2 Vista: the tags in the Vista/MCC layouts and container; partly built, never loaded by the game"),
            ("mcc", "Halo 2 in The Master Chief Collection: as vista, with MCC's layouts; not checked on an MCC file"),
        ],
    )],
    examples: &[
        "h2 cache check maps/riverworld.map",
        "h2 cache export maps/riverworld.map --target xbox --out /tmp/xbox/riverworld.map",
        "h2 cache export maps/riverworld.map --target vista --target-maps ~/halo2-vista/maps --out /tmp/vista/riverworld.map",
        "h2 cache import ~/halo2-vista/maps/riverworld.map --out /tmp/port/riverworld.map",
    ],
    see: &["docs/formats/map/cache-targets.md"],
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Args {
    pub export: bool,
    pub map: PathBuf,
    pub target: CacheTarget,
    pub out: Option<PathBuf>,
    pub json: bool,
    pub force: bool,
    /// The target game's maps (Vista/MCC targets).
    pub target_maps: Option<PathBuf>,
    /// The folder of the Xbox shared caches (Vista/MCC targets).
    pub caches: Option<PathBuf>,
    /// Leave the shared map's tags to it (Vista/MCC targets).
    pub shared: bool,
    /// The Xbox disc or its `default.xbe`, for the bump palette (Vista/MCC targets).
    pub disc: Option<PathBuf>,
}

/// Parse the arguments after `h2 cache`. `Ok(None)` means help was asked for.
pub(crate) fn parse(args: &[String]) -> Result<Option<Args>> {
    let mut it = args.iter();
    let export = match it.next().map(String::as_str) {
        Some("export") => true,
        Some("check") => false,
        Some("-h" | "--help") => return Ok(None),
        _ => return Err(HELP.error("expected `export`, `check`, `import` or `info`")),
    };
    let (mut map, mut target, mut out) = (None, None, None);
    let (mut json, mut force, mut shared) = (false, false, false);
    let (mut target_maps, mut caches, mut disc) = (None, None, None);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--target" => {
                let word = it.next().context("--target needs xbox, port, vista or mcc")?;
                target = Some(word.parse::<CacheTarget>().map_err(|e| HELP.error(e.to_string()))?);
            }
            "--out" | "-o" => out = Some(PathBuf::from(it.next().context("--out needs a file")?)),
            "--json" => json = true,
            "--force" => force = true,
            "--shared" => shared = true,
            "--target-maps" => target_maps = Some(PathBuf::from(it.next().context("--target-maps needs a folder")?)),
            "--caches" => caches = Some(PathBuf::from(it.next().context("--caches needs a folder or a disc image")?)),
            "--disc" => disc = Some(PathBuf::from(it.next().context("--disc needs a disc image or default.xbe")?)),
            "-h" | "--help" => return Ok(None),
            a if a.starts_with('-') => return Err(HELP.unknown(a)),
            a => {
                if map.is_some() {
                    return Err(HELP.unknown(a));
                }
                map = Some(PathBuf::from(a));
            }
        }
    }
    let map = map.ok_or_else(|| HELP.error("expected a MAP file"))?;
    let target = match (target, export) {
        (Some(t), _) => t,
        (None, false) => CacheTarget::Xbox,
        (None, true) => return Err(HELP.error("--target is required")),
    };
    if export && out.is_none() {
        return Err(HELP.error("--out is required"));
    }
    if !export && out.is_some() {
        return Err(HELP.error("check writes nothing; drop --out"));
    }
    if !target.is_vista_mcc() && (shared || target_maps.is_some() || caches.is_some() || disc.is_some()) {
        return Err(HELP.error("--target-maps, --shared, --caches and --disc go with --target vista or mcc"));
    }
    if shared && target_maps.is_none() {
        return Err(HELP.error("--shared needs --target-maps"));
    }
    Ok(Some(Args { export, map, target, out, json, force, target_maps, caches, shared, disc }))
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    if args.first().map(String::as_str) == Some("info") {
        return crate::cache_info::run(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("import") {
        return crate::cache_import::run(&args[1..]);
    }
    let Some(args) = parse(&args)? else {
        print!("{}", HELP.render());
        return Ok(());
    };
    if args.target.is_vista_mcc() {
        return crate::cache_vista_mcc::run(&args);
    }
    let source = std::fs::read(&args.map).with_context(|| format!("reading {}", args.map.display()))?;
    if !args.export {
        return check(&args, &source);
    }
    let out = args.out.as_deref().expect("parse requires --out for export");
    let exported = export_map(&source, args.target)
        .with_context(|| format!("exporting {} for {}", args.map.display(), args.target.label()))?;
    let name = out.file_name().context("--out names a file")?.to_string_lossy().into_owned();
    let dir = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let path = OutDir::new(dir, args.force)?.protecting(&args.map).write(&[name], &exported.bytes)?;
    if args.json {
        let mut v = report_json(&exported.report);
        v["out"] = json!(path.display().to_string());
        v["bytes"] = json!(exported.bytes.len());
        v["source_bytes"] = json!(source.len());
        v["tag_memory"] = json!(exported.layout.as_ref().map(|l| l.memory_size));
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        println!("{}", summary(&path, &exported, source.len()));
        print!("{}", report_text(&exported.report));
    }
    Ok(())
}

/// `check`: the report of the export, and whether the result would lay out
/// within the target's bounds. Nothing is written.
fn check(args: &Args, source: &[u8]) -> Result<()> {
    let report = survey_map(source, args.target)
        .with_context(|| format!("checking {} for {}", args.map.display(), args.target.label()))?;
    // The bounds are the builder's to say: lay the export out, keep nothing.
    let laid_out = if report.refused.is_empty() { export_map(source, args.target).map(|_| ()) } else { Ok(()) };
    if args.json {
        let mut v = report_json(&report);
        v["fits"] = json!(laid_out.is_ok() && report.refused.is_empty());
        if let Err(e) = &laid_out {
            v["bounds"] = json!(e.to_string());
        }
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        println!("{}: for {}", args.map.display(), args.target.label());
        print!("{}", report_text(&report));
        if report.is_clean() && report.refused.is_empty() {
            println!("  nothing to take out");
        }
    }
    if !report.refused.is_empty() {
        bail!("{} cannot run this map as it stands", args.target.label());
    }
    laid_out.with_context(|| format!("the export does not fit {}", args.target.label()))
}

fn summary(path: &Path, exported: &Exported, source: usize) -> String {
    let mut line = format!(
        "{}: for {}, {} bytes (source {source})",
        path.display(),
        exported.report.target.label(),
        exported.bytes.len(),
    );
    match &exported.layout {
        Some(l) => line.push_str(&format!(", tag memory {:#x}", l.memory_size)),
        None => line.push_str(", the source's own bytes"),
    }
    line
}

/// The report as indented lines, one per kind of change; empty for a clean
/// report.
fn report_text(r: &Report) -> String {
    let mut out = String::new();
    let mut line = |s: String| {
        out.push_str("  ");
        out.push_str(&s);
        out.push('\n');
    };
    if !r.removed.is_empty() {
        let groups: Vec<String> = r.groups.iter().map(ToString::to_string).collect();
        let bytes: u64 = r.removed.iter().map(|x| x.bytes).sum();
        line(format!(
            "removed {} tags of this engine's groups ({}), {bytes:#x} bytes",
            r.removed.len(),
            groups.join(", ")
        ));
        for x in r.removed.iter().take(LISTED) {
            line(format!("  {}", x.tag));
        }
        if r.removed.len() > LISTED {
            line(format!("  and {} more", r.removed.len() - LISTED));
        }
    }
    if !r.cleared.is_empty() {
        let n: usize = r.cleared.iter().map(|c| c.to.len()).sum();
        line(format!("nulled {n} references to them in {} tags", r.cleared.len()));
        for c in r.cleared.iter().take(LISTED) {
            let from = c.from.as_ref().map_or("metadata no tag owns".to_owned(), ToString::to_string);
            line(format!("  {from}: {}", c.to.len()));
        }
        if r.cleared.len() > LISTED {
            line(format!("  and {} more", r.cleared.len() - LISTED));
        }
    }
    if !r.areas.is_empty() {
        let bytes: u64 = r.areas.iter().map(|a| u64::from(a.bytes)).sum();
        let cut = r.areas.iter().filter(|a| a.cut).count();
        line(format!(
            "removed {} engine extension areas, {bytes:#x} bytes ({cut} cut off, {} zeroed in place)",
            r.areas.len(),
            r.areas.len() - cut
        ));
    }
    if r.stale_index > 0 || r.freed > 0 {
        line(format!(
            "dropped {:#x} bytes of index tables moved into the metadata; gave back {:#x} bytes of tag memory",
            r.stale_index, r.freed
        ));
    }
    for s in r.suspect.iter().take(LISTED) {
        let from = s.from.as_ref().map_or("metadata no tag owns".to_owned(), ToString::to_string);
        line(format!("left a word that may name {}: {from} +{:#x}", s.to, s.offset));
    }
    if r.suspect.len() > LISTED {
        line(format!("and {} more such words", r.suspect.len() - LISTED));
    }
    for why in &r.refused {
        line(format!("refused: {why}"));
    }
    out
}

/// How many rows of a kind the text report lists before it counts the rest.
const LISTED: usize = 12;

fn report_json(r: &Report) -> Value {
    let name = |t: &tags::cache_export::TagName| json!({"group": t.group.to_string(), "name": t.name});
    json!({
        "target": r.target.word(),
        "clean": r.is_clean(),
        "removed": r.removed.iter().map(|x| json!({"tag": name(&x.tag), "bytes": x.bytes})).collect::<Vec<_>>(),
        "groups": r.groups.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "cleared": r.cleared.iter().map(|c| json!({
            "from": c.from.as_ref().map(name),
            "to": c.to.iter().map(name).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "suspect": r.suspect.iter().map(|s| json!({
            "from": s.from.as_ref().map(name),
            "offset": s.offset,
            "to": name(&s.to),
        })).collect::<Vec<_>>(),
        "areas": r.areas.iter().map(|a| json!({"tag": name(&a.tag), "bytes": a.bytes, "cut": a.cut})).collect::<Vec<_>>(),
        "stale_index": r.stale_index,
        "freed": r.freed,
        "refused": r.refused,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_documents_every_flag() {
        // --tags is import's (cache_import.rs).
        cli_help::assert_help_documented!(HELP, &["--tags"]);
    }

    fn args(s: &str) -> Result<Option<Args>> {
        parse(&s.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn export_needs_a_target_and_an_output() {
        let a = args("export a.map --target xbox --out b.map --force").unwrap().unwrap();
        assert_eq!(
            a,
            Args {
                export: true,
                map: "a.map".into(),
                target: CacheTarget::Xbox,
                out: Some("b.map".into()),
                json: false,
                force: true,
                target_maps: None,
                caches: None,
                shared: false,
                disc: None,
            }
        );
        assert!(args("export a.map --out b.map").is_err(), "no target");
        assert!(args("export a.map --target port").is_err(), "no output");
        assert!(args("export a.map --target ps2 --out b.map").is_err(), "no such target");
        assert!(args("export --target xbox --out b.map").is_err(), "no map");
        assert!(args("export a.map c.map --target xbox --out b.map").is_err(), "two maps");
        assert!(args("build a.map").is_err());
        assert!(args("--help").unwrap().is_none());
    }

    #[test]
    fn check_defaults_to_xbox_and_writes_nothing() {
        let a = args("check a.map --json").unwrap().unwrap();
        assert_eq!((a.export, a.target, a.json), (false, CacheTarget::Xbox, true));
        assert_eq!(args("check a.map --target mcc").unwrap().unwrap().target, CacheTarget::Mcc);
        assert!(args("check a.map --out b.map").is_err());
    }

    #[test]
    fn the_vista_mcc_targets_take_their_maps_and_caches() {
        let a = args("export a.map --target vista --out b.map --target-maps v --shared --caches x").unwrap().unwrap();
        assert_eq!(a.target, CacheTarget::Vista);
        assert_eq!((a.target_maps, a.caches, a.shared), (Some("v".into()), Some("x".into()), true));
        let a = args("export a.map --target vista --out b.map --disc d.iso").unwrap().unwrap();
        assert_eq!(a.disc, Some("d.iso".into()));
        assert!(args("export a.map --target xbox --out b.map --disc d.iso").is_err(), "an Xbox export widens nothing");
        assert!(args("export a.map --target mcc --out b.map").unwrap().unwrap().target_maps.is_none());
        assert!(args("export a.map --target vista --out b.map --shared").is_err(), "--shared with no maps");
        assert!(args("export a.map --target xbox --out b.map --target-maps v").is_err(), "an Xbox export has no donors");
    }

    #[test]
    fn a_clean_report_prints_nothing_and_says_so_in_json() {
        let source = {
            use map::build::{Block, TagPayload, TagSet};
            let mut set = TagSet::new(map::CacheType::Multiplayer, "tiny", "invented\\tiny");
            set.groups = map::target::retail_groups();
            set.strings = vec![Some(String::new())];
            let cc = |s: &[u8; 4]| map::FourCC(*s);
            set.globals = set.add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40))).unwrap();
            set.scenario = set.add_tag(cc(b"scnr"), "invented\\tiny", TagPayload::Built(Block::zeroed(0x3e0))).unwrap();
            set.build().unwrap().0
        };
        let report = survey_map(&source, CacheTarget::Xbox).unwrap();
        assert_eq!(report_text(&report), "");
        let v = report_json(&report);
        assert_eq!(v["clean"], json!(true));
        assert_eq!(v["target"], json!("xbox"));
        assert_eq!(v["removed"], json!([]));
    }
}
