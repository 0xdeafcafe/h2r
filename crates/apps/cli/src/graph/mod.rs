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
use cli_help::Help;

pub mod analysis;
pub mod brief;
pub mod build;
mod discover;
pub mod grade;
pub mod islands;
pub mod model;
pub mod query;
pub mod ran;

use model::{Model, Side};
use query::{Report, SideFilter};

static HELP: Help = Help {
    name: "h2 graph",
    usage: &["h2 graph build XBE_OR_ISO [OPTIONS]", "h2 graph COMMAND [ARGS] [OPTIONS]"],
    summary: "Build and query the database of the retail image's functions, calls and data.",
    commands: &[
        ("build <xbe|iso>", "analyse the image and write the database"),
        ("discover <xbe|iso> <dir>", "rank desktop lift cuts and export their evidence"),
        ("callers <fn>", "who calls a function (--depth N levels)"),
        ("callees <fn>", "what a function calls (--depth N levels)"),
        ("path <a> <b>", "a call path from one function to another"),
        ("reach <fn>", "everything a function reaches"),
        ("touches <region|addr>", "the functions that touch a region or address"),
        ("regions [filter]", "the named data regions"),
        ("boundary <set>", "the calls that cross the edge of a set"),
        ("vital", "the functions the tick cannot do without"),
        ("dead", "functions nothing reaches"),
        ("grade", "grade the functions by how ready they are to port"),
        ("clusters", "group the functions into clusters"),
        ("core", "the core functions by k-core and betweenness"),
        ("cut <set>", "what porting a set would cut"),
        ("brief <cluster|fn>", "a porting brief for a cluster or function"),
        ("islands", "the islands of lifted code"),
        ("unused", "functions the coverage ledger never saw run"),
    ],
    options: &[
        ("--symbol-tables <DIR>", "discover: optional functions.tsv and labels.tsv"),
        ("--target <N>", "discover: combine cuts toward N remaining bodies"),
        ("--verify <N>", "discover: replay the top N batches of each kind (default 1)"),
        ("--db <FILE>", "the database (default: ~/Library/Caches/h2recomp/graph/h2.db)"),
        ("--json", "print JSON instead of text"),
        ("--direct", "follow direct calls only"),
        ("--depth <N>", "callers, callees: levels to follow (default 1)"),
        ("--limit <N>", "reach, grade, islands, unused, brief: rows to show"),
        ("--top <N>", "vital, dead, clusters, core: rows to show"),
        ("--root <FN>", "vital, dead, core: start from this function (default: the tick)"),
        ("--side <SIDE>", "vital: lifted|rust|dropped|all (default lifted)"),
        ("--span <BYTES>", "touches: bytes after the address to include (default 0)"),
        ("--min <N>", "clusters: smallest cluster to list (default 2)"),
        ("--resolution <G>", "clusters: grouping resolution (default 1.0)"),
        ("--max-size <N>", "clusters: largest cluster (default 300)"),
        ("--samples <N>", "core: betweenness samples (default 256)"),
        ("--island <FN>", "brief: brief the island with this entry function"),
        ("--image <FILE>", "brief: the xbe or iso to disassemble (default: the build's)"),
        ("--ledger <FILE>", "grade, islands, unused: the coverage ledger"),
        ("--min-sessions <N>", "unused: runs a function must be missing from (default 1)"),
    ],
    sections: &[
        (
            "BUILD OPTIONS",
            &[
                ("--no-symbols", "skip naming library functions"),
                ("--symbols-db <DIR>", "the library symbol database (default: the repo's)"),
                ("--names <FILE>", "supply image-bound starts and labels (as for h2 zword build)"),
                ("--no-locations", "skip the per-function call sites"),
            ],
        ),
        (
            "ARGUMENTS",
            &[
                ("<fn>", "a hex address (inside a function counts), a point or a library name"),
                ("<set>", "@owned, a file of names, or a,b,c (cut: cluster ids)"),
            ],
        ),
    ],
    examples: &[
        "h2 graph build disc/default.xbe",
        "h2 graph callers 0x0012a3c0 --depth 2",
        "h2 graph vital --top 20 --side lifted",
        "h2 graph clusters --top 10 --json",
    ],
    see: &["docs/apps/cli/graph.md"],
};

#[derive(Debug, Default)]
struct Args {
    pos: Vec<String>,
    db: Option<PathBuf>,
    ledger: Option<PathBuf>,
    min_sessions: Option<u64>,
    image: Option<PathBuf>,
    symbols_db: Option<PathBuf>,
    symbol_tables: Option<PathBuf>,
    verify: Option<usize>,
    target: Option<usize>,
    names: Option<PathBuf>,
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
            "--symbol-tables" => a.symbol_tables = Some(it.next().context("--symbol-tables needs a directory")?.into()),
            "--target" => a.target = Some(num(it.next(), "--target")?),
            "--verify" => a.verify = Some(num(it.next(), "--verify")?),
            "--db" => a.db = Some(it.next().context("--db needs a file")?.into()),
            "--ledger" => a.ledger = Some(it.next().context("--ledger needs a file")?.into()),
            "--min-sessions" => a.min_sessions = Some(num(it.next(), "--min-sessions")?),
            "--image" => a.image = Some(it.next().context("--image needs an xbe or iso")?.into()),
            "--symbols-db" => a.symbols_db = Some(it.next().context("--symbols-db needs a directory")?.into()),
            "--names" => a.names = Some(it.next().context("--names needs a file")?.into()),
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
            "-h" | "--help" => HELP.exit(),
            f if f.starts_with("--") => return Err(HELP.unknown(f)),
            _ => a.pos.push(s),
        }
    }
    Ok(a)
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut it = args.into_iter();
    let Some(cmd) = it.next() else {
        return Err(HELP.error("expected a command"));
    };
    if matches!(cmd.as_str(), "-h" | "--help") {
        HELP.exit();
    }
    let a = parse(it.collect())?;
    if cmd == "discover" {
        return discover::run(&a);
    }
    if a.symbol_tables.is_some() || a.verify.is_some() || a.target.is_some() {
        bail!("--symbol-tables, --verify and --target are graph discover options");
    }
    if cmd == "build" {
        return run_build(&a);
    }
    if a.names.is_some() {
        bail!("--names is a graph build option");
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
        _ => return Err(HELP.error(format!("unknown graph command {cmd}"))),
    };
    if a.json {
        println!("{}", serde_json::to_string_pretty(&report.json)?);
    } else {
        print!("{}", report.text);
    }
    Ok(())
}

fn positional<'a>(a: &'a Args, n: usize, cmd: &str, what: &str) -> Result<&'a str> {
    a.pos.get(n).map(String::as_str).ok_or_else(|| HELP.error(format!("{cmd} needs {what}")))
}

fn run_build(a: &Args) -> Result<()> {
    let path = PathBuf::from(a.pos.first().context("build needs an xbe or iso")?);
    let db = a.db.clone().unwrap_or_else(build::default_db);
    build::check_db_path(&db)?;
    if let Some(names) = a.names.as_deref() {
        cli_common::safe_out::guard_target(&db, Some(names))?;
    }
    let repo = repo_root();

    let data = load_xbe(&path)?;
    let x = xbe::Xbe::parse(&data)?;
    let entries = crate::entry_names::Entries::read(&x, a.names.as_deref())?;
    let analysis = entries.analyze(&x)?;

    // The knowledge export is the overlay's source: points, labels, plan
    // owners, library names, and the prune state of every function.
    let mut k = crate::zword::export::collect_static(&repo);
    let facts = boot::registration::plan_facts();
    crate::zword::export::add_plan(&mut k, &facts, &boot::registration::host_answers());
    crate::zword::export::add_image(&mut k, &x, &analysis, &facts.replaced);
    if !a.no_symbols {
        let sdb = a.symbols_db.clone().unwrap_or_else(|| symbols::default_db_dir(&repo));
        match symbols::identify(&x, &sdb) {
            Ok(r) => crate::zword::export::add_libraries(&mut k, &r),
            Err(e) => eprintln!("warning: library names skipped: {e} (scripts/setup-xbsymboldb.sh)"),
        }
    }
    let consts = crate::zword::scan::scan_consts_in(&repo, "crates/engine/sim-bridge/src");
    let mut overlay = build::overlay(&x, &k, &facts.replaced, &facts.feature_calls, &facts.tick_edges, &consts);
    overlay.names.extend(entries.names.into_iter().filter(|(_, name)| !name.is_empty()));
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
