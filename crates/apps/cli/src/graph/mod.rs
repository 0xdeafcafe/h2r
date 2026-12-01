//! `h2 graph`: the retail image's functions, calls and global data in one
//! database, and queries over it to decide what to port to Rust and what stays
//! lifted behind generated interop (docs/apps/cli/graph.md).
//!
//! - `build` analyses an XBE or disc image, adds the ownership overlay (the
//!   boot plans' replaced functions and declared guest callees, the named
//!   regions) and writes SQLite under `~/Library/Caches/h2recomp/graph/`
//!   ([`build`], [`model`]).
//! - The other commands read it and answer ([`query`]).

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use cli_common::{load_xbe, repo_root};

pub mod analysis;
pub mod brief;
pub mod build;
pub mod grade;
pub mod islands;
pub mod model;
pub mod query;
pub mod ran;

#[cfg(test)]
mod tests;

use model::{Model, Side};
use query::{Report, SideFilter};

const USAGE: &str = "usage:
  h2 graph build <xbe|iso> [--db <file>] [--no-symbols] [--symbols-db <dir>] [--no-locations]
  h2 graph callers|callees <fn> [--depth N] [--direct] [--json] [--db <file>]
  h2 graph path <a> <b> [--direct] [--json]
  h2 graph reach <fn> [--limit N] [--direct] [--json]
  h2 graph touches <region|addr> [--span BYTES] [--json]
  h2 graph regions [<filter>] [--json]
  h2 graph boundary <@owned|file|a,b,c> [--json]
  h2 graph vital [--root <fn>] [--top N] [--side lifted|rust|dropped|all] [--direct] [--json]
  h2 graph dead [--root <fn>] [--top N] [--json]
  h2 graph grade [--limit N] [--ledger <file>] [--json] [--db <file>]
  h2 graph clusters [--min N] [--top N] [--resolution G] [--max-size N] [--json]
  h2 graph core [--root <fn>] [--top N] [--samples N] [--json]
  h2 graph cut <cluster ids|@owned|file|a,b,c> [--json]
  h2 graph brief <cluster id|fn> | --island <entry> [--image <xbe|iso>] [--limit N] [--json]
  h2 graph islands [--limit N] [--ledger <file>] [--json] [--db <file>]
  h2 graph unused [--min-sessions N] [--limit N] [--ledger <file>] [--json] [--db <file>]
<fn> is a hex address (inside a function counts) or a point or library name";

#[derive(Debug, Default)]
struct Args {
    pos: Vec<String>,
    db: Option<PathBuf>,
    ledger: Option<PathBuf>,
    min_sessions: Option<u64>,
    image: Option<PathBuf>,
    symbols_db: Option<PathBuf>,
    depth: Option<u32>,
    limit: Option<usize>,
    span: Option<u32>,
    top: Option<usize>,
    min: Option<usize>,
    samples: Option<usize>,
    resolution: Option<f64>,
    max_size: Option<usize>,
    root: Option<String>,
    island: Option<String>,
    side: Option<String>,
    json: bool,
    direct: bool,
    no_symbols: bool,
    no_locations: bool,
}

fn parse(args: Vec<String>) -> Result<Args> {
    let mut a = Args::default();
    let mut it = args.into_iter();
    fn num<T: std::str::FromStr>(v: Option<String>, flag: &str) -> Result<T> {
        v.with_context(|| format!("{flag} needs a value"))?.parse().map_err(|_| anyhow::anyhow!("{flag} needs a number"))
    }
    while let Some(s) = it.next() {
        match s.as_str() {
            "--db" => a.db = Some(it.next().context("--db needs a file")?.into()),
            "--ledger" => a.ledger = Some(it.next().context("--ledger needs a file")?.into()),
            "--min-sessions" => a.min_sessions = Some(num(it.next(), "--min-sessions")?),
            "--image" => a.image = Some(it.next().context("--image needs an xbe or iso")?.into()),
            "--symbols-db" => a.symbols_db = Some(it.next().context("--symbols-db needs a directory")?.into()),
            "--depth" => a.depth = Some(num(it.next(), "--depth")?),
            "--limit" => a.limit = Some(num(it.next(), "--limit")?),
            "--span" => a.span = Some(num(it.next(), "--span")?),
            "--top" => a.top = Some(num(it.next(), "--top")?),
            "--min" => a.min = Some(num(it.next(), "--min")?),
            "--samples" => a.samples = Some(num(it.next(), "--samples")?),
            "--resolution" => a.resolution = Some(num(it.next(), "--resolution")?),
            "--max-size" => a.max_size = Some(num(it.next(), "--max-size")?),
            "--root" => a.root = Some(it.next().context("--root needs a function")?),
            "--island" => a.island = Some(it.next().context("--island needs an entry function")?),
            "--side" => a.side = Some(it.next().context("--side needs a value")?),
            "--json" => a.json = true,
            "--direct" => a.direct = true,
            "--no-symbols" => a.no_symbols = true,
            "--no-locations" => a.no_locations = true,
            f if f.starts_with("--") => bail!("unknown option {f}\n{USAGE}"),
            _ => a.pos.push(s),
        }
    }
    Ok(a)
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut it = args.into_iter();
    let Some(cmd) = it.next() else { bail!("{USAGE}") };
    let a = parse(it.collect())?;
    if cmd == "build" {
        return run_build(&a);
    }
    let db = a.db.clone().unwrap_or_else(build::default_db);
    let mut m = Model::load(&db)?;
    let pos = |n: usize, what: &str| positional(&a, n, &cmd, what);
    let report: Report = match cmd.as_str() {
        "callers" | "callees" => {
            let root = query::resolve(&m, pos(0, "a function")?)?;
            query::neighbours(&m, root, cmd == "callees", a.depth.unwrap_or(1), a.direct)
        }
        "path" => {
            let (x, y) = (query::resolve(&m, pos(0, "two functions")?)?, query::resolve(&m, pos(1, "two functions")?)?);
            query::path(&m, x, y, a.direct)
        }
        "reach" => query::reach(&m, query::resolve(&m, pos(0, "a function")?)?, a.direct, a.limit.unwrap_or(40)),
        "touches" => query::touches(&m, pos(0, "a region name or address")?, a.span.unwrap_or(0))?,
        "regions" => query::regions(&m, a.pos.first().map(String::as_str)),
        "boundary" => query::boundary(&m, &query::parse_set(&m, pos(0, "a set (@owned, a file, or a,b,c)")?)?),
        "vital" => {
            let root = match &a.root {
                Some(r) => query::resolve(&m, r)?,
                None => query::TICK,
            };
            let side = match a.side.as_deref().unwrap_or("lifted") {
                "all" => SideFilter::All,
                s @ ("lifted" | "rust" | "dropped") => SideFilter::Only(Side::parse(s)),
                other => bail!("--side is lifted, rust, dropped or all, not {other:?}"),
            };
            query::vital(&m, root, a.direct, side, a.top.unwrap_or(40))
        }
        "dead" => {
            let extra = match &a.root {
                Some(r) => vec![query::resolve(&m, r)?],
                None => Vec::new(),
            };
            analysis::dead(&m, &extra, a.top.unwrap_or(40))
        }
        "islands" => {
            let ledger = ran::load(a.ledger.as_deref())?;
            islands::islands_with(&m, a.limit.unwrap_or(islands::DEFAULT_LIMIT), ledger.as_ref().map(|l| &l.1))
        }
        "grade" => {
            let ledger = ran::load(a.ledger.as_deref())?;
            grade::grade_with(&m, a.limit.unwrap_or(40), ledger.as_ref().map(|l| &l.1))
        }
        "unused" => {
            let Some((path, l)) = ran::load(a.ledger.as_deref())? else {
                bail!("no coverage ledger: run the game with H2_COVERAGE=all (docs/apps/cli/graph.md, \"Coverage\"), or pass --ledger")
            };
            ran::unused(&m, &path, &l, a.min_sessions.unwrap_or(1), a.limit.unwrap_or(40))
        }
        "clusters" => {
            let o = analysis::ClusterOptions {
                resolution: a.resolution.unwrap_or(analysis::DEFAULT_RESOLUTION),
                max_size: a.max_size.unwrap_or(analysis::DEFAULT_MAX_SIZE),
            };
            for (addr, id) in analysis::cluster_ids_with(&m, o) {
                m.analysis.entry(addr).or_default().cluster = id;
            }
            m.save_analysis(&db)?;
            analysis::clusters_report(&m, a.min.unwrap_or(2), a.top.unwrap_or(40))
        }
        "core" => {
            if m.analysis.values().all(|x| x.cluster == 0) {
                for (addr, id) in analysis::cluster_ids(&m) {
                    m.analysis.entry(addr).or_default().cluster = id;
                }
            }
            for (addr, (core, between)) in analysis::core_metrics(&m, a.samples.unwrap_or(256)) {
                let x = m.analysis.entry(addr).or_default();
                x.kcore = core;
                x.between = between;
            }
            m.save_analysis(&db)?;
            let root = match &a.root {
                Some(r) => query::resolve(&m, r)?,
                None => query::TICK,
            };
            analysis::core_report(&m, root, a.top.unwrap_or(20))
        }
        "cut" => analysis::cut(&m, &analysis::parse_cut_set(&m, pos(0, "a set (cluster ids, @owned, a file, or a,b,c)")?)?),
        "brief" => {
            let s = match &a.island {
                Some(e) => brief::island_scope(&m, e)?,
                None => brief::scope(&m, pos(0, "a cluster id or a function")?)?,
            };
            // The disassembly reads the image given, else the one the
            // database was built from; without one the brief leaves it out.
            let image = a.image.clone().or_else(|| m.meta.get("image").map(PathBuf::from));
            let data = image.as_ref().and_then(|p| load_xbe(p).map_err(|e| eprintln!("warning: disassembly left out: {e:#}")).ok());
            let x = data.as_ref().and_then(|d| xbe::Xbe::parse(d).map_err(|e| eprintln!("warning: disassembly left out: {e}")).ok());
            let read = |va: u32, len: usize| x.as_ref().and_then(|x| x.bytes_at(va, len).ok().map(<[u8]>::to_vec));
            let code: Option<brief::CodeBytes<'_>> = if x.is_some() { Some(&read) } else { None };
            brief::brief(&m, &s, code, a.limit.unwrap_or(brief::DEFAULT_MAX_INSNS))
        }
        _ => bail!("unknown graph command {cmd}\n{USAGE}"),
    };
    if a.json {
        println!("{}", serde_json::to_string_pretty(&report.json)?);
    } else {
        print!("{}", report.text);
    }
    Ok(())
}

fn positional<'a>(a: &'a Args, n: usize, cmd: &str, what: &str) -> Result<&'a str> {
    a.pos.get(n).map(String::as_str).with_context(|| format!("{cmd} needs {what}\n{USAGE}"))
}

fn run_build(a: &Args) -> Result<()> {
    let path = PathBuf::from(a.pos.first().context("build needs an xbe or iso")?);
    let db = a.db.clone().unwrap_or_else(build::default_db);
    build::check_db_path(&db)?;
    let repo = repo_root();

    let data = load_xbe(&path)?;
    let x = xbe::Xbe::parse(&data)?;
    let analysis = analyze::analyze(&x)?;

    // The knowledge export is the overlay's source: points, labels, plan
    // owners, library names, and the prune state of every function.
    let mut k = crate::ghidra::export::collect_static(&repo);
    let facts = boot::registration::plan_facts();
    crate::ghidra::export::add_plan(&mut k, &facts, &boot::registration::host_answers());
    crate::ghidra::export::add_image(&mut k, &x, &analysis, &facts.replaced);
    if !a.no_symbols {
        let sdb = a.symbols_db.clone().unwrap_or_else(|| symbols::default_db_dir(&repo));
        match symbols::identify(&x, &sdb) {
            Ok(r) => crate::ghidra::export::add_libraries(&mut k, &r),
            Err(e) => eprintln!("warning: library names skipped: {e} (scripts/setup-xbsymboldb.sh)"),
        }
    }
    let consts = crate::ghidra::scan::scan_consts_in(&repo, "crates/rewrites/sim-bridge/src");
    let overlay = build::overlay(&x, &k, &facts.replaced, &facts.feature_calls, &facts.tick_edges, &consts);
    let mut m = build::from_analysis(&x, &analysis, &overlay);
    m.meta.insert("image".into(), path.display().to_string());
    if !a.no_locations {
        // Every lifted function's sites, and the live in of each guest
        // function Rust calls (docs/recompiler/locate/locate.md).
        let callees: std::collections::BTreeSet<u32> = overlay.owners.iter().filter(|o| o.side == "guest_call").map(|o| o.addr).collect();
        let (locations, live_in) = build::locations(&x, &analysis, &callees)?;
        m.locations = locations;
        m.live_in = live_in;
    }
    m.write(&db)?;

    let by = |s: Side| m.funcs.values().filter(|f| f.side == s).count();
    println!(
        "wrote {}: {} functions ({} lifted, {} rust, {} dropped), {} edges, {} indirect calls, {} access rows, {} regions, {} owners, {} located sites ({} residue), {} live-in rows",
        db.display(),
        m.funcs.len(),
        by(Side::Lifted),
        by(Side::Rust),
        by(Side::Dropped),
        m.edges.len(),
        m.indirect.len(),
        m.accesses.len(),
        m.regions.len(),
        m.owners.len(),
        m.locations.len(),
        m.locations.iter().filter(|l| l.verdict == "residue").count(),
        m.live_in.len(),
    );
    Ok(())
}
