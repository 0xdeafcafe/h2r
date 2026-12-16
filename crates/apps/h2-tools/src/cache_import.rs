//! `h2 cache import`: a Halo 2 Vista map written as a cache file for this
//! engine (docs/formats/map/vista-import.md). The map's own tags are
//! converted to the Xbox layouts; the tags it leaves to Vista's shared map
//! come from the Xbox tag store.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use map::ResourceFile;
use vista_mcc_map::{VistaMccKind, VistaMccMap};
use vista_mcc_tags::import::{ImportReport, to_xbox_map_over_store};
use vista_mcc_tags::import_shaders::How;
use serde_json::{Value, json};
use tags::repo::TagKey;

use crate::cache_cmd::HELP;
use crate::safe_out::OutDir;

/// The Vista shared caches a map's raw pointers name, by file name.
const CACHES: [(&str, ResourceFile); 3] = [
    ("mainmenu.map", ResourceFile::MainMenu),
    ("shared.map", ResourceFile::Shared),
    ("single_player_shared.map", ResourceFile::SinglePlayerShared),
];

/// How many keys a report line lists.
const LISTED: usize = 12;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Args {
    pub map: PathBuf,
    pub out: PathBuf,
    /// The Xbox tag store (default: the data root's).
    pub tags: Option<PathBuf>,
    /// The folder of the Vista shared caches (default: the map's).
    pub caches: Option<PathBuf>,
    pub json: bool,
    pub force: bool,
}

/// Parse the arguments after `h2 cache import`. `Ok(None)` means help was
/// asked for.
pub(crate) fn parse(args: &[String]) -> Result<Option<Args>> {
    let (mut map, mut out, mut tags, mut caches) = (None, None, None, None);
    let (mut json, mut force) = (false, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--out" | "-o" => out = Some(PathBuf::from(it.next().context("--out needs a file")?)),
            "--tags" => tags = Some(PathBuf::from(it.next().context("--tags needs a folder")?)),
            "--caches" => caches = Some(PathBuf::from(it.next().context("--caches needs a folder")?)),
            "--json" => json = true,
            "--force" => force = true,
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
    let out = out.ok_or_else(|| HELP.error("--out is required"))?;
    Ok(Some(Args { map, out, tags, caches, json, force }))
}

/// The import of `args.map`, and its report; nothing is written.
fn build(args: &Args) -> Result<(Vec<u8>, ImportReport)> {
    let map = VistaMccMap::open(&args.map).with_context(|| format!("reading {}", args.map.display()))?;
    if map.kind() != VistaMccKind::Vista {
        bail!("{} is a {} map; only Halo 2 Vista maps import", args.map.display(), map.kind().label());
    }
    let dir = args.caches.as_deref().or(args.map.parent()).unwrap_or(Path::new("."));
    let mut caches: Vec<(ResourceFile, VistaMccMap)> = Vec::new();
    for (name, file) in CACHES {
        let path = dir.join(name);
        if path.is_file() {
            let cache = VistaMccMap::open(&path).with_context(|| format!("reading {}", path.display()))?;
            caches.push((file, cache));
        }
    }
    let caches: Vec<(ResourceFile, &VistaMccMap)> = caches.iter().map(|(f, m)| (*f, m)).collect();
    let store = match &args.tags {
        Some(dir) => dir.clone(),
        None => content::store::tags_root(&content::store::default_data_root()),
    };
    to_xbox_map_over_store(&map, &caches, &store)
        .map_err(|e| anyhow!("{e}"))
        .with_context(|| format!("over the tag store at {}", store.display()))
}

fn by_group(keys: impl Iterator<Item = TagKey>) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for k in keys {
        *out.entry(k.group.to_string()).or_insert(0) += 1;
    }
    out
}

fn counts(by: &BTreeMap<String, usize>) -> String {
    by.iter().map(|(g, n)| format!("{g} {n}")).collect::<Vec<_>>().join(", ")
}

pub(crate) fn report_text(r: &ImportReport) -> String {
    let mut out = format!("  converted {} of the map's own tags\n", r.converted);
    out.push_str(&format!("  took {} tags from the Xbox tag store\n", r.from_base.len()));
    if r.sounds > 0 {
        out.push_str(&format!("  merged {} of the map's own sounds into the sound table\n", r.sounds));
    }
    if r.store_sounds > 0 {
        out.push_str(&format!(
            "  merged {} sounds the Xbox shared map leaves to other maps, from those maps\n",
            r.store_sounds
        ));
    }
    if !r.vista_shaders.is_empty() {
        let mut how: BTreeMap<String, usize> = BTreeMap::new();
        for (_, h) in &r.vista_shaders {
            *how.entry(h.word().to_string()).or_insert(0) += 1;
        }
        out.push_str(&format!(
            "  refitted {} shaders onto the Xbox templates ({})\n",
            r.vista_shaders.len(),
            counts(&how)
        ));
        // Every approximated shader, by name: its look is a guess.
        for (k, h) in &r.vista_shaders {
            if let How::Approximated {
                resolved,
                by_role,
                defaulted,
                dropped_animations,
            } = h
            {
                out.push_str(&format!(
                    "    approximated {k}: {resolved} slots from Vista, {by_role} from its own maps, {defaulted} from the store's usual, {dropped_animations} animations dropped\n"
                ));
            }
        }
    }
    if r.lightmap_pages_p8 > 0 || !r.lightmap_pages.is_empty() {
        out.push_str(&lightmap_text(r));
    }
    if !r.dropped.is_empty() {
        out.push_str(&format!("  dropped {} mouse cursor tags\n", r.dropped.len()));
    }
    if !r.absent.is_empty() {
        out.push_str(&format!(
            "  left out {} tags only Vista's shared map holds ({}); what they placed is missing from the map:\n",
            r.absent.len(),
            counts(&by_group(r.absent.iter().map(|(k, _)| k.clone())))
        ));
        for (key, by) in r.absent.iter().take(LISTED) {
            out.push_str(&format!("    {key} (named by {by})\n"));
        }
        if r.absent.len() > LISTED {
            out.push_str(&format!("    and {} more\n", r.absent.len() - LISTED));
        }
    }
    out
}

/// The lightmap lines: the pages made P8, and each page not exactly Vista's.
fn lightmap_text(r: &ImportReport) -> String {
    use vista_mcc_tags::raws::PageHow;
    let (mut texels, mut exact) = (0u64, 0u64);
    for (_, p) in &r.lightmap_pages {
        if let PageHow::Palette { fit, .. } = &p.how {
            texels += u64::from(fit.texels);
            exact += u64::from(fit.exact);
        }
    }
    let mut out = format!(
        "  made {} lightmap pages P8 through their lightmap palettes; {} are approximated ({exact} of {texels} of their texels are palette entries)\n",
        r.lightmap_pages_p8,
        r.lightmap_pages.len()
    );
    for (key, p) in r.lightmap_pages.iter().take(LISTED) {
        let line = match &p.how {
            PageHow::Palette { group, index, fit, others } => format!(
                "{} of {} texels exact, {} translucent, colour off by up to {}, palette {index} of group {group}{}",
                fit.exact,
                fit.texels,
                fit.translucent,
                fit.max_error,
                if *others > 0 { format!(", {others} more palettes named and not used") } else { String::new() }
            ),
            PageHow::Colour => "kept a colour page".to_string(),
            PageHow::Unnamed => "named by no render info: kept 32-bit".to_string(),
        };
        out.push_str(&format!("    {key} page {}: {line}\n", p.image));
    }
    if r.lightmap_pages.len() > LISTED {
        out.push_str(&format!("    and {} more (--json lists them)\n", r.lightmap_pages.len() - LISTED));
    }
    out
}

pub(crate) fn report_json(r: &ImportReport) -> Value {
    json!({
        "converted": r.converted,
        "from_store": r.from_base.len(),
        "sounds": r.sounds,
        "store_sounds": r.store_sounds,
        "shaders": r.vista_shaders.iter().map(|(k, h)| json!({"tag": k.to_string(), "how": format!("{h:?}")})).collect::<Vec<_>>(),
        "dropped": r.dropped.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "absent": r.absent.iter().map(|(k, by)| json!({"tag": k.to_string(), "named_by": by.to_string()})).collect::<Vec<_>>(),
        "lightmap_pages_p8": r.lightmap_pages_p8,
        "lightmap_pages_approximated": r.lightmap_pages.iter().map(|(k, p)| json!({"bitmap": k.to_string(), "page": p.image, "how": format!("{:?}", p.how)})).collect::<Vec<_>>(),
    })
}

/// Run `h2 cache import`.
pub(crate) fn run(args: &[String]) -> Result<()> {
    let Some(args) = parse(args)? else {
        print!("{}", HELP.render());
        return Ok(());
    };
    let (bytes, report) = build(&args).with_context(|| format!("importing {}", args.map.display()))?;
    let name = args.out.file_name().context("--out names a file")?.to_string_lossy().into_owned();
    let dir = args.out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let path = OutDir::new(dir, args.force)?.protecting(&args.map).write(&[name], &bytes)?;
    if args.json {
        let mut v = report_json(&report);
        v["out"] = json!(path.display().to_string());
        v["bytes"] = json!(bytes.len());
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        println!("{}: from Halo 2 Vista, {} bytes", path.display(), bytes.len());
        print!("{}", report_text(&report));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::FourCC;

    #[test]
    fn help_documents_every_import_flag() {
        // The rest are export's and check's (cache_cmd.rs).
        cli_help::assert_help_documented!(HELP, &["--target", "--target-maps", "--shared", "--disc"]);
    }

    fn args(s: &str) -> Result<Option<Args>> {
        parse(&s.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn import_needs_a_map_and_an_output() {
        let a = args("a.map --out b.map --tags store --caches pc --force").unwrap().unwrap();
        assert_eq!(
            a,
            Args {
                map: "a.map".into(),
                out: "b.map".into(),
                tags: Some("store".into()),
                caches: Some("pc".into()),
                json: false,
                force: true,
            }
        );
        assert!(args("a.map").is_err(), "no output");
        assert!(args("--out b.map").is_err(), "no map");
        assert!(args("a.map c.map --out b.map").is_err(), "two maps");
        assert!(args("a.map --out b.map --target xbox").is_err(), "an export flag");
        assert!(args("--help").unwrap().is_none());
    }

    #[test]
    fn the_report_names_what_is_missing_from_the_map() {
        let key = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
        let r = ImportReport {
            converted: 5,
            from_base: vec![key(b"stem", "invented\\template")],
            dropped: vec![key(b"mcsr", "invented\\cursor")],
            vista_shaders: vec![
                (key(b"shad", "invented\\shader"), How::Copied),
                (
                    key(b"shad", "invented\\guess"),
                    How::Approximated {
                        resolved: 2,
                        by_role: 1,
                        defaulted: 3,
                        dropped_animations: 0,
                    },
                ),
            ],
            refused: Vec::new(),
            absent: vec![(key(b"scen", "invented\\rock"), key(b"scnr", "invented\\level"))],
            sounds: 2,
            store_sounds: 3,
            lightmap_pages_p8: 0,
            lightmap_pages: Vec::new(),
        };
        let t = report_text(&r);
        assert!(t.starts_with("  converted 5 of the map's own tags\n  took 1 tags from the Xbox tag store\n"), "{t}");
        assert!(t.contains("merged 2 of the map's own sounds"), "{t}");
        assert!(t.contains("merged 3 sounds the Xbox shared map leaves to other maps"), "{t}");
        assert!(t.contains("refitted 2 shaders onto the Xbox templates (Approximated 1, Copied 1)"), "{t}");
        assert!(t.contains("approximated invented\\guess.shad: 2 slots from Vista, 1 from its own maps, 3 from the store's usual"), "{t}");
        assert!(t.contains("left out 1 tags only Vista's shared map holds (scen 1)"), "{t}");
        assert!(t.contains("invented\\rock") && t.contains("named by"), "{t}");
        let v = report_json(&r);
        assert_eq!(v["absent"][0]["tag"], key(b"scen", "invented\\rock").to_string());
        assert_eq!(v["from_store"], 1);
    }
}
