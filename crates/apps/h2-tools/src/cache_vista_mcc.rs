//! `h2 cache export|check --target vista|mcc`: an Xbox map's tags written as
//! a Halo 2 Vista or MCC cache (docs/formats/map/cache-targets.md, "Vista
//! and MCC"). The Xbox map is read as tags with its shared caches (beside
//! it, in `--caches`' folder or on the disc image `--caches` names); shader templates, passes and the cursor come from the Vista/MCC maps of
//! `--target-maps`.
use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use map::{CacheTarget, FourCC, Map, ResourceFile, TagId};
use vista_mcc_map::{VistaMccKind, VistaMccMap};
use vista_mcc_tags::export::{ExportOptions, ExportReport, Pick, Refitted, to_vista_mcc_map};
use vista_mcc_tags::import_shaders::How;
use serde_json::{Value, json};
use tag_repo_build::{MapSource, SharedFiles};
use tags::repo::TagKey;
use tags::schema::Schema;

use crate::cache_cmd::Args;
use crate::safe_out::OutDir;

/// The Xbox shared caches a map's raw pointers name, by file name.
const CACHES: [(&str, ResourceFile); 3] = [
    ("mainmenu.map", ResourceFile::MainMenu),
    ("shared.map", ResourceFile::Shared),
    ("single_player_shared.map", ResourceFile::SinglePlayerShared),
];

/// How many keys a report line lists.
const LISTED: usize = 12;

/// What every Vista/MCC export says after its report: the parts no conversion
/// covers, which the output carries as the Xbox map had them.
pub(crate) const CARRIED: [&str; 3] = [
    "shaders keep the part compiled for the Xbox templates (a shader the Vista/MCC template differs for draws wrong)",
    "script opcodes are the Xbox game's",
    "WMA sounds keep their Xbox framing",
];

fn kind_of(target: CacheTarget) -> VistaMccKind {
    match target {
        CacheTarget::Mcc => VistaMccKind::Mcc,
        _ => VistaMccKind::Vista,
    }
}

/// Seconds since 1970 as a FILETIME (100 ns ticks since 1601).
fn filetime(now: SystemTime) -> u64 {
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    (secs + 11_644_473_600) * 10_000_000
}

/// Every map of `dir` that is a `kind` cache, by path.
fn donors(dir: &Path, kind: VistaMccKind) -> Result<Vec<(PathBuf, VistaMccMap)>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")))
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        // Another game's map in the folder is not a donor, and not an error.
        if let Ok(map) = VistaMccMap::open(&path)
            && map.kind() == kind
        {
            out.push((path, map));
        }
    }
    if out.is_empty() {
        bail!("no {kind} map in {}", dir.display());
    }
    Ok(out)
}

/// The shared map's tags as the donors list them: key and datum. Two
/// donors that give one key two datums were built against two shared maps.
fn shared_slots(donors: &[(PathBuf, VistaMccMap)]) -> Result<Vec<(TagKey, TagId)>> {
    let mut seen: BTreeMap<TagKey, (TagId, &Path)> = BTreeMap::new();
    for (path, map) in donors {
        for tag in map.tags().filter(|t| map.is_shared(t)) {
            let Some(name) = map.name(tag.id.index()) else { continue };
            let key = TagKey::new(tag.group, name);
            match seen.get(&key) {
                Some((id, first)) if *id != tag.id => bail!(
                    "{key} is shared slot {:#010x} in {} and {:#010x} in {}: the donors were built against two shared maps",
                    id.0,
                    first.display(),
                    tag.id.0,
                    path.display()
                ),
                Some(_) => {}
                None => {
                    seen.insert(key, (tag.id, path));
                }
            }
        }
    }
    Ok(seen.into_iter().map(|(k, (id, _))| (k, id)).collect())
}

/// The game's bump palette, which P8 bump and P8 images widen through: the
/// scene palette of the Xbox disc's `default.xbe`
/// (`tags::lighting::scene_palette`), from `disc` (an image or the XBE),
/// else the default disc. A `disc` given that does not give one is an
/// error; with no default disc there is none, and each P8 bump or P8 image
/// is refused saying to pass `--disc`.
fn bump_palette(disc: Option<&Path>) -> Result<Option<[u32; 256]>> {
    let read = |path: &Path| -> Result<[u32; 256]> {
        let bytes = crate::load_xbe(path)?;
        let xbe = xbe::Xbe::parse(&bytes).with_context(|| format!("reading the XBE of {}", path.display()))?;
        tags::lighting::scene_palette(|va, len| xbe.bytes_at(va, len).ok())
            .map_err(|e| anyhow!("{}: {e}", path.display()))
    };
    match disc {
        Some(path) => read(path).map(Some).context("--disc gives no bump palette"),
        None => Ok(crate::default_disc().ok().and_then(|path| read(&path).ok())),
    }
}

/// The export of `args.map`, and its report; nothing is written.
fn build(args: &Args) -> Result<(Vec<u8>, ExportReport)> {
    let kind = kind_of(args.target);
    let donors = match &args.target_maps {
        Some(dir) => donors(dir, kind)?,
        None => Vec::new(),
    };
    let shared = if args.shared { shared_slots(&donors)? } else { Vec::new() };
    if args.shared && shared.is_empty() {
        bail!("--shared needs a {kind} map in --target-maps that names the shared map's tags (a multiplayer or campaign map)");
    }

    let schema = Schema::builtin();
    let open = |path: &Path| -> Result<Map<BufReader<File>>> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        Map::from_reader(BufReader::new(file)).with_context(|| format!("reading {}", path.display()))
    };
    let map = open(&args.map)?;
    let header = map.header().clone();
    let key = |t: &map::Tag| TagKey::new(t.group, t.name.clone().unwrap_or_default());
    let scenario = map.scenario().map(key).context("the map names no scenario")?;
    let globals = map.globals().map(key).context("the map names no globals")?;
    let gestalts = map.tags().iter().filter(|t| t.group == FourCC(*b"ugh!")).map(key);
    let roots: Vec<TagKey> = [globals.clone(), scenario.clone()].into_iter().chain(gestalts).collect();
    // A Vista/MCC map's string ids start with its game's own; a donor that names
    // the shared map carries that table whole.
    let strings = donors
        .iter()
        .find(|(_, d)| d.tags().any(|t| d.is_shared(t)))
        .or(donors.first())
        .map(|(_, d)| (0..d.string_count()).map(|i| d.string(i).map(str::to_owned)).collect())
        .unwrap_or_else(|| map.strings().to_vec());

    let caches = args.caches.as_deref().or(args.map.parent()).unwrap_or(Path::new("."));
    let mut files = SharedFiles::default();
    if caches.is_file() {
        // A disc image: each cache is a region of it.
        let image = || File::open(caches).with_context(|| format!("opening {}", caches.display()));
        let mut iso = xiso::Xiso::open(BufReader::new(image()?))
            .with_context(|| format!("{} is neither a folder nor an Xbox disc image", caches.display()))?;
        let partition = iso.partition_offset();
        for e in iso.entries()? {
            let name = e.path.rsplit(['/', '\\']).next().unwrap_or("");
            let Some((_, file)) = CACHES.iter().find(|(n, _)| !e.is_dir && name.eq_ignore_ascii_case(n)) else {
                continue;
            };
            let base = partition + u64::from(e.sector) * xiso::SECTOR;
            let cache = Map::from_region(BufReader::new(image()?), base, e.size.into())
                .with_context(|| format!("reading {name} on {}", caches.display()))?;
            files.set(schema, *file, cache)?;
        }
    } else {
        for (name, file) in CACHES {
            let path = caches.join(name);
            if path.is_file() {
                files.set(schema, file, open(&path)?)?;
            }
        }
    }
    let mut src = MapSource::new(schema, map, &mut files)?;
    let maps: Vec<&VistaMccMap> = donors.iter().map(|(_, m)| m).collect();
    let opts = ExportOptions {
        kind,
        cache_type: header.cache_type,
        name: header.name.clone(),
        scenario,
        globals,
        created: filetime(SystemTime::now()),
        strings,
        donors: &maps,
        shared,
        bump_palette: bump_palette(args.disc.as_deref())?,
    };
    to_vista_mcc_map(&mut src, &roots, &opts).map_err(|e| anyhow!("{e}"))
}

fn listed(out: &mut String, what: &str, keys: &[TagKey]) {
    if keys.is_empty() {
        return;
    }
    out.push_str(&format!("  {what}: {}\n", keys.len()));
    for k in keys.iter().take(LISTED) {
        out.push_str(&format!("    {k}\n"));
    }
    if keys.len() > LISTED {
        out.push_str(&format!("    and {} more\n", keys.len() - LISTED));
    }
}

pub(crate) fn report_text(r: &ExportReport) -> String {
    let mut out = format!("  converted {} tags\n", r.converted);
    listed(&mut out, "taken from the Vista/MCC maps", &r.from_donor);
    listed(&mut out, "left to the shared map", &r.shared);
    listed(&mut out, "removed (this engine's groups)", &r.removed);
    if !r.refitted.is_empty() {
        out.push_str(&format!(
            "  refitted onto another Vista template (no Vista/MCC map at hand holds their own): {}\n",
            r.refitted.len()
        ));
        // Every one, by name: its look is the donor template's, and a
        // defaulted slot is a guess.
        for f in &r.refitted {
            out.push_str(&format!("    {}\n", refit_line(f)));
        }
    }
    if !r.approximated.is_empty() {
        out.push_str(&format!("  approximated (not converted exactly): {}\n", r.approximated.len()));
        // Every one, by name: each is a guess to check in the game.
        for (k, why) in &r.approximated {
            out.push_str(&format!("    {k}: {why}\n"));
        }
    }
    out.push_str("  carried as the Xbox map had them (no conversion yet):\n");
    for line in CARRIED {
        out.push_str(&format!("    {line}\n"));
    }
    out
}

/// One refitted shader: its own template, the one it took and how.
fn refit_line(f: &Refitted) -> String {
    let how = match f.how {
        How::Approximated {
            resolved,
            by_role,
            defaulted,
            dropped_animations,
        } => format!(
            "approximated: {resolved} slots from its own, {by_role} from its own maps, {defaulted} defaulted to the Vista/MCC maps' usual, {dropped_animations} animations dropped"
        ),
        How::Reslotted { dropped_animations } => format!("re-slotted: {dropped_animations} animations dropped"),
        h => h.word().to_ascii_lowercase(),
    };
    let picked = match f.pick {
        Pick::Passes => String::new(),
        Pick::Roles { roles, unheld } => {
            format!(" (no shared pass: picked by {roles} roles of its maps, {unheld} slots no Vista/MCC map's shader holds)")
        }
    };
    format!("{}: {} onto {}{picked}, {how}", f.shader, f.own, f.onto)
}

/// One refitted shader for `--json`: the rule's word and its counts.
fn refit_json(f: &Refitted) -> Value {
    let mut v = json!({
        "tag": f.shader.to_string(),
        "own": f.own.to_string(),
        "onto": f.onto.to_string(),
        "how": f.how.word(),
    });
    match f.how {
        How::Approximated {
            resolved,
            by_role,
            defaulted,
            dropped_animations,
        } => {
            v["resolved"] = json!(resolved);
            v["by_role"] = json!(by_role);
            v["defaulted"] = json!(defaulted);
            v["dropped_animations"] = json!(dropped_animations);
        }
        How::Reslotted { dropped_animations } => v["dropped_animations"] = json!(dropped_animations),
        How::Copied | How::Recoloured => {}
    }
    match f.pick {
        Pick::Passes => v["pick"] = json!("passes"),
        Pick::Roles { roles, unheld } => {
            v["pick"] = json!("roles");
            v["roles"] = json!(roles);
            v["unheld"] = json!(unheld);
        }
    }
    v
}

pub(crate) fn report_json(r: &ExportReport) -> Value {
    let keys = |k: &[TagKey]| k.iter().map(ToString::to_string).collect::<Vec<_>>();
    json!({
        "converted": r.converted,
        "from_donor": keys(&r.from_donor),
        "shared": keys(&r.shared),
        "removed": keys(&r.removed),
        "refitted": r.refitted.iter().map(refit_json).collect::<Vec<_>>(),
        "approximated": r
            .approximated
            .iter()
            .map(|(k, why)| json!({ "tag": k.to_string(), "why": why }))
            .collect::<Vec<_>>(),
        "carried": CARRIED,
    })
}

/// Run `export` or `check` for a Vista/MCC target.
pub(crate) fn run(args: &Args) -> Result<()> {
    let label = args.target.label();
    let (bytes, report) = build(args).with_context(|| format!("exporting {} for {label}", args.map.display()))?;
    let mut v = report_json(&report);
    v["target"] = json!(args.target.word());
    v["bytes"] = json!(bytes.len());
    if !args.export {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&v)?);
        } else {
            println!("{}: for {label}, {} bytes", args.map.display(), bytes.len());
            print!("{}", report_text(&report));
        }
        return Ok(());
    }
    let out = args.out.as_deref().expect("parse requires --out for export");
    let name = out.file_name().context("--out names a file")?.to_string_lossy().into_owned();
    let dir = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let path = OutDir::new(dir, args.force)?.protecting(&args.map).write(&[name], &bytes)?;
    if args.json {
        v["out"] = json!(path.display().to_string());
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        println!("{}: for {label}, {} bytes", path.display(), bytes.len());
        print!("{}", report_text(&report));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filetime_counts_from_1601() {
        assert_eq!(filetime(UNIX_EPOCH), 116_444_736_000_000_000);
    }

    #[test]
    fn the_report_lists_what_it_did_and_what_it_carried() {
        let key = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
        let r = ExportReport {
            converted: 7,
            from_donor: vec![key(b"stem", "invented\\template")],
            shared: Vec::new(),
            removed: (0..14).map(|i| key(b"clds", &format!("invented\\sky {i}"))).collect(),
            refitted: vec![Refitted {
                shader: key(b"shad", "invented\\shader"),
                own: key(b"stem", "invented\\xbox template"),
                onto: key(b"stem", "invented\\vista template"),
                how: How::Approximated {
                    resolved: 2,
                    by_role: 1,
                    defaulted: 3,
                    dropped_animations: 0,
                },
                pick: Pick::Passes,
            }],
            approximated: Vec::new(),
            refused: Vec::new(),
        };
        let t = report_text(&r);
        assert!(t.starts_with("  converted 7 tags\n  taken from the Vista/MCC maps: 1\n"), "{t}");
        assert!(!t.contains("left to the shared map"), "{t}");
        assert!(t.contains("removed (this engine's groups): 14") && t.contains("and 2 more"), "{t}");
        assert!(t.contains("refitted onto another Vista template (no Vista/MCC map at hand holds their own): 1"), "{t}");
        assert!(
            t.contains("invented\\shader.shad: invented\\xbox template.stem onto invented\\vista template.stem, approximated: 2 slots from its own, 1 from its own maps, 3 defaulted"),
            "{t}"
        );
        for line in CARRIED {
            assert!(t.contains(line), "{t}");
        }
        let v = report_json(&r);
        assert_eq!((v["converted"].clone(), v["removed"].as_array().unwrap().len()), (json!(7), 14));
        assert_eq!(v["refitted"][0]["onto"], json!(r.refitted[0].onto.to_string()));
        assert_eq!((v["refitted"][0]["how"].clone(), v["refitted"][0]["defaulted"].clone()), (json!("Approximated"), json!(3)));
        assert_eq!(v["refitted"][0]["pick"], json!("passes"));
        assert!(!t.contains("approximated (not converted exactly)"), "{t}");
    }

    #[test]
    fn the_report_lists_every_approximated_tag() {
        let key = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
        let f = Refitted {
            shader: key(b"shad", "invented\\shader"),
            own: key(b"stem", "invented\\xbox template"),
            onto: key(b"stem", "invented\\vista template"),
            how: How::Approximated {
                resolved: 0,
                by_role: 2,
                defaulted: 4,
                dropped_animations: 1,
            },
            pick: Pick::Roles { roles: 2, unheld: 1 },
        };
        let picture = key(b"bitm", "invented\\picture");
        let r = ExportReport {
            approximated: vec![
                (f.shader.clone(), f.approximation().unwrap()),
                (picture.clone(), "image 0 is P8 (not bump), widened through the scene palette".into()),
            ],
            refitted: vec![f],
            ..Default::default()
        };
        let t = report_text(&r);
        assert!(t.contains("approximated (not converted exactly): 2\n"), "{t}");
        assert!(t.contains("    invented\\picture.bitm: image 0 is P8"), "{t}");
        assert!(t.contains("no shared pass: picked by 2 roles of its maps, 1 slots"), "{t}");
        let v = report_json(&r);
        assert_eq!(v["approximated"].as_array().unwrap().len(), 2);
        assert_eq!(v["approximated"][1]["tag"], json!(picture.to_string()));
        assert_eq!((v["refitted"][0]["pick"].clone(), v["refitted"][0]["roles"].clone()), (json!("roles"), json!(2)));
    }

    #[test]
    fn mcc_and_vista_pick_their_layouts() {
        assert_eq!(kind_of(CacheTarget::Vista), VistaMccKind::Vista);
        assert_eq!(kind_of(CacheTarget::Mcc), VistaMccKind::Mcc);
    }
}
