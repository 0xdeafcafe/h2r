//! `h2 render-census`: every content item of a map (or of every disc map)
//! the native renderer would refuse, found offline with the game's own
//! acceptance code (`game::render_census`, docs/engine/native-render/world/render-census.md).
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use cli_help::Help;
use game::render_census::{self, MapCensus};

static HELP: Help = Help {
    name: "h2 render-census",
    usage: &["h2 render-census MAP|all [--disc ISO] [--out FILE] [--jobs N]"],
    summary: "List every content item of a map that the native renderer would refuse.",
    commands: &[],
    options: &[
        ("--disc <ISO>", "the disc to read, e.g. mappack.iso (default: the repo disc)"),
        ("--out <FILE>", "also write the ranked list of refusals to FILE"),
        ("--jobs <N>", "maps checked at once (default: half the cores)"),
        ("--all", "accepted and ignored; `all` as the target means every map"),
    ],
    sections: &[(
        "EXIT STATUS",
        &[("0", "nothing refused"), ("1", "something was refused or a step failed")],
    )],
    examples: &["h2 render-census lockout", "h2 render-census all --out /tmp/census.txt --jobs 4"],
    see: &["docs/engine/native-render/world/render-census.md"],
};

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    let (mut positional, mut disc, mut out, mut jobs) = (Vec::new(), None, None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--all" => {}
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs an ISO path")?)),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs a file")?)),
            "--jobs" => jobs = Some(args.next().context("--jobs needs N")?.parse::<usize>()?),
            "-h" | "--help" => HELP.exit(),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => positional.push(a),
        }
    }
    let [target] = positional.as_slice() else {
        return Err(HELP.error("expected one MAP, or `all`"));
    };
    let names: Vec<String> = if target == "all" {
        let path = disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
        let mut iso = super::open_iso(&path)?;
        let mut names: Vec<String> = iso
            .entries()?
            .iter()
            .filter(|e| !e.is_dir && e.path.to_ascii_lowercase().ends_with(".map"))
            .map(|e| e.path.rsplit('/').next().unwrap_or(&e.path).trim_end_matches(".map").to_owned())
            .collect();
        names.sort();
        names
    } else {
        vec![target.clone()]
    };
    let path = disc.clone().map(Ok).unwrap_or_else(super::default_disc)?;
    install_engine_tables(&path)?;
    let jobs = jobs.unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)));
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<MapCensus>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(names.len()) {
            scope.spawn(|| {
                loop {
                    let i = {
                        let mut n = next.lock().unwrap_or_else(|e| e.into_inner());
                        let i = *n;
                        *n += 1;
                        i
                    };
                    let Some(name) = names.get(i) else { break };
                    let open = || super::bitmap::open(name, disc.clone()).map_err(|e| format!("{e:#}"));
                    // The renderer's loaders panic on what they do not port; a
                    // map that panics is a finding, not the end of the run.
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render_census::run(name, &open)));
                    let census = result.unwrap_or_else(|p| {
                        let why = p
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                            .unwrap_or_default();
                        MapCensus { map: name.clone(), errors: vec![format!("panic: {why}")], ..Default::default() }
                    });
                    done.lock().unwrap_or_else(|e| e.into_inner()).push(census);
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_by(|a, b| a.map.cmp(&b.map));
    let (report, refused) = report(&done);
    print!("{report}");
    if let Some(path) = out {
        std::fs::write(&path, &report).with_context(|| format!("writing {}", path.display()))?;
    }
    if refused > 0 {
        bail!("{refused} refusals or failed steps in {} maps", done.len());
    }
    Ok(())
}

/// Installs the engine's wave and shape tables from the disc's executable,
/// as the running game does from its image
/// (`game::native_objects_glue::install_function_tables`): waves 3, 5 and
/// 7..=11 are baked data at `0x00468d48` that no code generates, and the
/// particle definition bakes a property function on one only when the
/// tables hold it. Without them every such system is refused as
/// `missing_table`.
fn install_engine_tables(disc: &std::path::Path) -> Result<()> {
    use tags::effects::function::Tables;
    let mut iso = super::open_iso(disc)?;
    let entry = iso.find("default.xbe").context("default.xbe is not on the disc")?;
    let bytes = iso.read(&entry)?;
    let image = xbe::Xbe::parse(&bytes).context("parsing default.xbe")?;
    let slab = image.bytes_at(Tables::ENGINE_SLAB.start, Tables::ENGINE_SLAB.len()).context("the engine's function tables")?;
    Tables::install_engine_slab(slab).context("installing the engine's function tables")?;
    Ok(())
}

/// The per-map counts and the combined list, and how many things were
/// refused or failed.
fn report(done: &[MapCensus]) -> (String, usize) {
    let mut text = String::new();
    let mut refused = 0;
    // (class, reason, tag) -> (items, maps)
    let mut combined: BTreeMap<(&str, &str, &str), (usize, Vec<&str>)> = BTreeMap::new();
    let mut failures: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for c in done {
        text += &format!("== {}\n", c.map);
        for (class, (asked, bad)) in &c.totals {
            text += &format!("  {class:<12} {asked:>7} asked  {bad:>6} refused\n");
            refused += bad;
        }
        let mut by_reason: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for f in &c.findings {
            *by_reason.entry((f.class, &f.reason)).or_default() += f.count;
            let slot = combined.entry((f.class, &f.reason, &f.tag)).or_default();
            slot.0 += f.count;
            if !slot.1.contains(&c.map.as_str()) {
                slot.1.push(&c.map);
            }
        }
        let mut reasons: Vec<_> = by_reason.into_iter().collect();
        reasons.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for ((class, reason), n) in reasons {
            text += &format!("    {n:>6}  {class}  {reason}\n");
        }
        for e in &c.errors {
            text += &format!("  FAILED {e}\n");
            refused += 1;
            failures.entry(e).or_default().push(&c.map);
        }
    }
    let mut rows: Vec<_> = combined.into_iter().collect();
    rows.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
    text += "\n== combined: count, class, reason, tag, maps\n";
    for ((class, reason, tag), (n, maps)) in rows {
        text += &format!("{n}\t{class}\t{reason}\t{tag}\t{} maps: {}\n", maps.len(), maps.join(","));
    }
    if !failures.is_empty() {
        text += "\n== steps that failed: step, maps\n";
        for (e, maps) in failures {
            text += &format!("{e}\t{}\n", maps.join(","));
        }
    }
    (text, refused)
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    use super::*;
    use render_census::Finding;

    fn census(map: &str, findings: Vec<Finding>) -> MapCensus {
        let mut c = MapCensus { map: map.into(), ..Default::default() };
        c.totals.insert("particle", (3, findings.len()));
        c.findings = findings;
        c
    }

    fn finding(reason: &str, tag: &str, count: usize) -> Finding {
        Finding { class: "particle", reason: reason.into(), tag: tag.into(), count }
    }

    #[test]
    fn the_combined_list_counts_a_tag_across_maps_most_frequent_first() {
        let done = [
            census("a", vec![finding("sprite_pages", "fx\\x", 1), finding("tint_scale", "fx\\y", 5)]),
            census("b", vec![finding("sprite_pages", "fx\\x", 1)]),
        ];
        let (text, refused) = report(&done);
        assert_eq!(refused, 3);
        let combined: Vec<_> = text.lines().skip_while(|l| !l.starts_with("== combined")).skip(1).collect();
        assert_eq!(combined[0], "5\tparticle\ttint_scale\tfx\\y\t1 maps: a");
        assert_eq!(combined[1], "2\tparticle\tsprite_pages\tfx\\x\t2 maps: a,b");
    }

    /// The whole disc, as `h2 render-census all`; the report goes to
    /// `H2_RENDER_CENSUS_OUT` (the test passes whatever the census finds).
    #[test]
    #[ignore = "reads the disc (H2_DISC or disc/)"]
    fn every_disc_map_runs_the_census() {
        let Ok(disc) = super::super::default_disc() else { return };
        if !disc.is_file() {
            return;
        }
        let mut args = vec!["all".to_owned(), "--disc".into(), disc.to_string_lossy().into_owned()];
        if let Some(out) = std::env::var_os("H2_RENDER_CENSUS_OUT") {
            args.extend(["--out".into(), out.to_string_lossy().into_owned()]);
        }
        let _ = run(args);
    }

    #[test]
    fn a_failed_step_counts_as_a_refusal() {
        let c = MapCensus { map: "a".into(), errors: vec!["bsp: no scenario".into()], ..Default::default() };
        assert_eq!(report(&[c]).1, 1);
        assert_eq!(report(&[MapCensus::default()]).1, 0);
    }
}
