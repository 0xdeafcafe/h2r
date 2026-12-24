//! Stable tabular exports. The summary is published last, once all
//! requested reports have been written.
use std::fmt::Write as _;

use cli_common::safe_out::OutDir;
use serde_json::{Value, json};

use super::batches::{Route, Trials};
use super::{Desktop, Entries, Inventory, Result, Source, symbols};

pub(super) fn addresses(entries: &Entries) -> String {
    entries.iter().map(|a| format!("{a:08x}")).collect::<Vec<_>>().join(",")
}

fn functions(d: &Desktop<'_>, inv: &Inventory) -> Result<String> {
    let mut rows = String::from(
        "entry\tmodule\tname\tbytes\tsection\tsource\twhy\tcallers\tslots\tinterior\trust\tgap_words\tgap_branches\tshape\tlabels\n",
    );
    let blank = symbols::Symbol::default();
    for (&e, row) in &inv.links.incoming {
        let symbol = inv.symbols.get(&e).unwrap_or(&blank);
        let n = &d.graph.functions[&e];
        let gap = n.source == Source::GapScan;
        let h = inv.hits.get(&e);
        let words = h.map_or(0, |h| h.words);
        let branches = h.map_or(0, |h| h.branches);
        let shape = inv.shapes.get(&e).map_or("", String::as_str);
        writeln!(
            rows,
            "{e:08x}\t{}\t{}\t{}\t{}\t{:?}\t{:x?}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            symbol.module,
            symbol.name,
            n.bytes,
            d.analysis.functions[&e].section,
            n.source,
            d.keep.why[&e],
            addresses(&row.callers),
            addresses(&row.slots),
            addresses(&row.interior),
            addresses(&row.rust),
            if gap { words.to_string() } else { String::new() },
            if gap { branches.to_string() } else { String::new() },
            shape,
            symbol.labels.iter().cloned().collect::<Vec<_>>().join(",")
        )?;
    }
    Ok(rows)
}

fn batches(d: &Desktop<'_>, trials: &Trials<'_>) -> Result<String> {
    let mut rows = String::from(
        "kind\trank\tkey\tports\testimate\testimate_bytes\tremoved\tremoved_bytes\tentries\testimated_entries\tremoved_entries\tsurviving_ports\n",
    );
    for trial in &trials.rows {
        let b = trial.batch;
        write!(
            rows,
            "{}\t{}\t{}\t{}\t{}\t{}\t",
            b.kind.name(),
            trial.rank,
            b.key,
            b.ports.len(),
            b.estimate.len(),
            d.bytes(&b.estimate)
        )?;
        if let Some(cut) = &trial.removed {
            write!(rows, "{}\t{}", cut.len(), d.bytes(cut))?;
            println!(
                "{} #{}: {} proposed entries, {} bodies, {} guest bytes",
                b.kind.name(),
                trial.rank,
                b.ports.len(),
                cut.len(),
                d.bytes(cut)
            );
        } else {
            rows.push('\t');
        }
        write!(rows, "\t{}\t{}\t", addresses(&b.ports), addresses(&b.estimate))?;
        if let Some(cut) = &trial.removed {
            writeln!(
                rows,
                "{}\t{}",
                addresses(cut),
                addresses(&b.ports.difference(cut).copied().collect())
            )?;
        } else {
            rows.push_str("\t\n");
        }
    }
    Ok(rows)
}

fn route(d: &Desktop<'_>, goal: &Route<'_>, out: &OutDir) -> Result<Value> {
    let mut steps = String::from("kind\tkey\tnew_ports\tnew_bodies\tremaining_estimate\tentries\n");
    for step in &goal.steps {
        writeln!(
            steps,
            "{}\t{}\t{}\t{}\t{}\t{}",
            step.batch.kind.name(),
            step.batch.key,
            step.added.len(),
            step.removed,
            step.remaining,
            addresses(&step.added)
        )?;
    }
    out.write(&["target.tsv".into()], steps.as_bytes())?;
    let remaining = d.keep.kept.len() - goal.removed.len();
    println!(
        "Target {}: {} proposed entries, {remaining} remaining in replay",
        goal.target,
        goal.ports.len()
    );
    Ok(json!({
        "target":goal.target, "ports":goal.ports.len(), "removed":goal.removed.len(),
        "guest_bytes":d.bytes(&goal.removed), "remaining":remaining,
        "surviving_ports":addresses(&goal.ports.difference(&goal.removed).copied().collect()),
        "removed_entries":addresses(&goal.removed)
    }))
}

pub(super) fn write(
    out: &OutDir,
    digest: &str,
    d: &Desktop<'_>,
    inv: &Inventory,
    runs: &str,
    trials: &Trials<'_>,
    goal: Option<&Route<'_>>,
) -> Result<()> {
    let save = |name: &str, body: &str| out.write(&[name.to_owned()], body.as_bytes());
    save("functions.tsv", &functions(d, inv)?)?;
    let mut edges = String::from("from\tkind\ttarget\towner\n");
    for &(from, kind, at, to) in &inv.links.edges {
        writeln!(edges, "{from:08x}\t{kind}\t{at:08x}\t{to:08x}")?;
    }
    save("edges.tsv", &edges)?;
    save("tables.tsv", runs)?;
    save("batches.tsv", &batches(d, trials)?)?;
    let goal = goal.map(|r| route(d, r, out)).transpose()?;
    let live = &d.keep.kept;
    let labels = live.iter().filter_map(|e| inv.symbols.get(e));
    let named = labels.clone().filter(|s| !s.name.is_empty()).count();
    let labelled = labels.filter(|s| !s.labels.is_empty()).count();
    let summary = json!({
        "goal":goal,
        "image_sha256":digest, "keep_digest":format!("{:016x}",d.keep.digest),
        "discovered":d.analysis.functions.len(),
        "discovered_guest_bytes":d.graph.functions.values().map(|n| u64::from(n.bytes)).sum::<u64>(),
        "omitted":d.keep.dropped.len(),
        "emitted":live.len(), "guest_bytes":d.bytes(live),
        "named":named, "labelled":labelled, "batches":trials.counts,
        "hypothetical_union":{
            "ports":trials.ports.len(),"removed":trials.removed.len(),"guest_bytes":d.bytes(&trials.removed),
            "remaining":live.len()-trials.removed.len(),"entries":addresses(&trials.ports),
            "removed_entries":addresses(&trials.removed)
        }
    });
    save("summary.json", &serde_json::to_string_pretty(&summary)?)?;
    println!(
        "{} discovered, {} emitted, {} guest bytes, {named} named, {labelled} labelled",
        d.analysis.functions.len(),
        live.len(),
        d.bytes(live)
    );
    println!(
        "Combined hypothetical cut: {} entries, {} bodies.",
        trials.ports.len(),
        trials.removed.len()
    );
    Ok(())
}
