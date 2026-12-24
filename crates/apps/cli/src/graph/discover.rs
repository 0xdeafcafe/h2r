//! Rank possible desktop lift cuts from one image analysis. Only the
//! unmodified profile determines the inventory. No report changes a plan.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use analyze::prune::{Graph, Keep, gaps};
use analyze::{Analysis, Source};
use anyhow::{Context, Result, ensure};
use cli_common::safe_out::OutDir;
use emit::pruned::{Replaced, Root};
use xbe::Xbe;

mod batches;
mod evidence;
mod links;
mod report;
mod symbols;
mod tables;
#[cfg(test)]
mod tests;

use batches::{Batch, Kind};
use links::Links;
use report::addresses;

type Entries = BTreeSet<u32>;

/// The graph and pruning policy always describe the same image. All trials
/// use fresh replacement sets and share these immutable inputs.
struct Desktop<'a> {
    x: &'a Xbe<'a>,
    analysis: Analysis,
    graph: Graph,
    keep: Keep,
    plan: Replaced,
}

impl<'a> Desktop<'a> {
    fn load(x: &'a Xbe<'a>) -> Result<Self> {
        let (analysis, _) = recomp::analyze_cached(x, None)?;
        let plan =
            recomp::prune::replacements(&analysis)?.context("discover requires the desktop lift pruning plan")?;
        let graph = Graph::build(x, &analysis);
        let keep = plan.keep_graph(x, &graph).keep;
        let emitted = emit::lifted_entries(&analysis, Some(&keep));
        ensure!(
            emitted.iter().eq(keep.kept.iter()),
            "emission disagrees with the keep walk"
        );
        Ok(Self {
            x,
            analysis,
            graph,
            keep,
            plan,
        })
    }

    fn bytes(&self, entries: &Entries) -> u64 {
        entries.iter().map(|e| u64::from(self.graph.functions[e].bytes)).sum()
    }

    fn replay(&self, ports: &Entries) -> Result<Entries> {
        if ports.is_empty() {
            return Ok(Entries::new());
        }
        let mut proposed = self.plan.clone();
        for &entry in ports {
            proposed.entries.insert(
                entry,
                Root {
                    entry,
                    point: format!("{entry:08x}"),
                    feature: "discovery".into(),
                },
            );
        }
        let after = proposed.keep_graph(self.x, &self.graph).keep;
        ensure!(
            after.kept.is_subset(&self.keep.kept),
            "proposed cut introduced new lifted entries"
        );
        Ok(self.keep.kept.difference(&after.kept).copied().collect())
    }
}

/// Facts derived once from live bodies. Names never enter the keep walk.
struct Inventory {
    symbols: symbols::Symbols,
    links: Links,
    shapes: BTreeMap<u32, String>,
    hits: BTreeMap<u32, gaps::Hits>,
}

impl Inventory {
    fn collect(d: &Desktop<'_>, symbols: symbols::Symbols) -> Result<Self> {
        let links = Links::build(&d.graph, &d.keep, &d.plan.calls);
        let gaps = d
            .keep
            .kept
            .iter()
            .copied()
            .filter(|e| d.graph.functions[e].source == Source::GapScan);
        let hits = gaps::scan(d.x, &d.analysis, gaps)?;
        let shapes = d
            .keep
            .kept
            .iter()
            .filter_map(|&e| {
                let size = d.graph.functions[&e].bytes as usize;
                if !(1..=64).contains(&size) {
                    return None;
                }
                Some((e, evidence::shape(d.x.bytes_at(e, size).ok()?)?))
            })
            .collect();
        Ok(Self {
            symbols,
            links,
            shapes,
            hits,
        })
    }

    fn rank(&self, d: &Desktop<'_>, callbacks: Entries) -> Vec<Batch> {
        let mut groups = BTreeMap::<_, Entries>::new();
        let mut eligible = Entries::new();
        for (&e, row) in &self.links.incoming {
            let n = &d.graph.functions[&e];
            if !row.pinned() && n.source != Source::Entry && !d.plan.entries.contains_key(&e) {
                eligible.insert(e);
            }
            if n.source == Source::GapScan
                && !row.referenced
                && !d.graph.stored.contains(&e)
                && row.slots.is_empty()
                && !self.hits.contains_key(&e)
            {
                groups
                    .entry((Kind::Gap, "no static reference".to_owned()))
                    .or_default()
                    .insert(e);
            }
            if let Some(shape) = self.shapes.get(&e) {
                groups.entry((Kind::Shape, shape.clone())).or_default().insert(e);
            }
            if let Some(s) = self.symbols.get(&e).filter(|s| !s.module.is_empty()) {
                groups.entry((Kind::Module, s.module.clone())).or_default().insert(e);
            }
        }
        groups.insert((Kind::Stored, "review native table users".to_owned()), callbacks);
        let mut ranked = batches::candidates(&d.keep, &self.links, &eligible, groups);
        ranked.sort_by_cached_key(|b| std::cmp::Reverse((b.estimate.len(), d.bytes(&b.estimate))));
        ranked
    }
}

pub(super) fn run(args: &super::Args) -> Result<()> {
    let [image, dest] = args.pos.as_slice() else {
        anyhow::bail!("discover needs an XBE or ISO and an output directory")
    };
    ensure!(args.names.is_none(), "discover uses the desktop start addresses");
    let data = cli_common::load_xbe(Path::new(image))?;
    let x = Xbe::parse(&data)?;
    let names = args.symbol_tables.as_ref().map(|dir| dir.join("names.tsv"));
    let annotations = crate::entry_names::Entries::read(&x, names.as_deref())?;
    let symbols = args
        .symbol_tables
        .as_deref()
        .map(|dir| symbols::read(dir, &annotations.names))
        .transpose()?
        .unwrap_or_default();
    let desktop = Desktop::load(&x)?;
    let inventory = Inventory::collect(&desktop, symbols)?;
    let out = OutDir::new(dest, false)?;
    let (runs, callbacks) = tables::report(&desktop.graph, &desktop.keep, &inventory.links, &desktop.plan);
    let ranked = inventory.rank(&desktop, callbacks);
    let trials = batches::verify(&desktop, &ranked, args.verify.unwrap_or(1))?;
    let goal = args
        .target
        .map(|target| {
            let (ports, steps) = batches::toward(&ranked, &inventory.links, target);
            let removed = desktop.replay(&ports)?;
            Ok::<_, anyhow::Error>(batches::Route {
                target,
                ports,
                steps,
                removed,
            })
        })
        .transpose()?;
    report::write(
        &out,
        &annotations.digest,
        &desktop,
        &inventory,
        &runs,
        &trials,
        goal.as_ref(),
    )?;
    println!("Reports in {dest}");
    Ok(())
}
