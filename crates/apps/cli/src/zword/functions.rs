//! Publish Zword's function starts and saved names without decompiling every
//! candidate. A sweep pins the discovery result, including user definitions.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use analyze::compare::{NAME_ONLY, ZWORD_HEADER};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::invoke;

#[derive(Deserialize)]
struct Sweep {
    binary_id: String,
    sweep_id: String,
    candidate_count: usize,
    discovery_status: String,
}

#[derive(Deserialize)]
struct Candidate {
    address: u32,
    confidence: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct Name {
    key: String,
    value: String,
}

#[derive(Deserialize)]
struct Page<T> {
    binary_id: String,
    sweep_id: Option<String>,
    revision: Option<u64>,
    status: String,
    offset: usize,
    next_offset: Option<usize>,
    total: usize,
    #[serde(alias = "functions", alias = "entries")]
    rows: Vec<T>,
}

// Partial discovery still yields valid starts. A partial read of the pages
// themselves would drop starts, so require a contiguous, stable snapshot.
fn pages<T: DeserializeOwned>(
    binary: &str,
    sweep: Option<&str>,
    mut read: impl FnMut(usize) -> Result<Value>,
) -> Result<Vec<T>> {
    let mut rows = Vec::new();
    let mut snapshot = None;
    loop {
        let offset = rows.len();
        let reply = read(offset)?;
        let page: Page<T> = serde_json::from_value(reply).context("invalid Zword page")?;
        ensure!(
            page.status == "complete" || (sweep.is_some() && page.status == "partial"),
            "Zword page status: {}",
            page.status
        );
        ensure!(
            page.binary_id == binary
                && page.sweep_id.as_deref() == sweep
                && (sweep.is_some() || page.revision.is_some()),
            "unexpected Zword binary, sweep or annotation revision"
        );
        let pin = (page.total, page.revision);
        ensure!(*snapshot.get_or_insert(pin) == pin, "Zword results changed during export");
        ensure!(page.offset == offset, "unexpected Zword page offset {}", page.offset);
        rows.extend(page.rows);
        match page.next_offset {
            Some(next) if next == rows.len() && next > offset && next < page.total => {}
            None if rows.len() == page.total => return Ok(rows),
            _ => anyhow::bail!("incomplete Zword results at offset {offset} of {}", page.total),
        }
    }
}

fn table(candidates: Vec<Candidate>, names: Vec<Name>) -> Result<String> {
    let mut rows = BTreeMap::new();
    for f in candidates {
        ensure!(
            f.confidence != NAME_ONLY && !f.confidence.is_empty() && !f.confidence.contains(['\t', '\r', '\n']),
            "invalid Zword confidence at {:#x}",
            f.address
        );
        let prev = rows.insert(f.address, (f.confidence, f.name.unwrap_or_default()));
        ensure!(prev.is_none(), "duplicate Zword start at {:#x}", f.address);
    }
    for Name { key, value } in names {
        let va = u32::from_str_radix(key.strip_prefix("0x").unwrap_or(&key), 16)
            .with_context(|| format!("invalid Zword function name key {key}"))?;
        ensure!(!value.trim().is_empty(), "empty Zword function name at {va:#x}");
        rows.entry(va).or_insert_with(|| (NAME_ONLY.to_owned(), String::new())).1 = value;
    }
    let mut tsv = format!("{ZWORD_HEADER}\n");
    for (va, (confidence, name)) in rows {
        let name = name.replace(['\t', '\r', '\n'], " ");
        writeln!(tsv, "{va:08x}\t{confidence}\t{name}")?;
    }
    Ok(tsv)
}

pub(super) fn write_functions(zword: &Path, store: &Path, image: &Path, out: &Path) -> Result<()> {
    let run = |cmd: &str| {
        let mut command = Command::new(zword);
        command.arg(cmd).arg("--store").arg(store);
        command
    };
    let plan = invoke(run("sweep-prepare").arg(image))?;
    ensure!(
        matches!(plan["status"].as_str(), Some("pending" | "running" | "partial" | "complete")),
        "Zword sweep preparation failed: {plan}"
    );
    let sweep: Sweep = serde_json::from_value(plan).context("invalid Zword sweep")?;
    ensure!(sweep.candidate_count > 0, "Zword discovered no functions");
    match sweep.discovery_status.as_str() {
        "complete" => {}
        "partial" => eprintln!("warning: Zword discovery is partial, some function starts may be missing"),
        status => anyhow::bail!("Zword discovery status: {status}"),
    }
    let starts = pages(&sweep.binary_id, Some(&sweep.sweep_id), |offset| {
        invoke(run("functions").arg(&sweep.binary_id).arg("--sweep-id").arg(&sweep.sweep_id).args([
            "--limit",
            "128",
            "--offset",
            &offset.to_string(),
        ]))
    })
    .context("reading Zword function starts")?;
    ensure!(starts.len() == sweep.candidate_count, "Zword sweep candidate count changed");
    let names = pages(&sweep.binary_id, None, |offset| {
        invoke(run("annotations").arg(&sweep.binary_id).args([
            "--kind",
            "function_name",
            "--full",
            "--limit",
            "256",
            "--offset",
            &offset.to_string(),
        ]))
    })
    .context("reading Zword function names")?;
    let tsv = table(starts, names)?;
    crate::write_guarded(out, image, true, tsv.as_bytes())?;
    println!("wrote {} function starts to {}", sweep.candidate_count, out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn joins_names_without_promoting_annotations_to_starts() {
        let starts = vec![
            Candidate { address: 0x12130, confidence: "speculative".into(), name: None },
            Candidate { address: 0x12000, confidence: "user".into(), name: Some("old".into()) },
        ];
        let names = vec![
            Name { key: "0x12000".into(), value: "saved".into() },
            Name { key: "0x12008".into(), value: "second\tname".into() },
        ];
        let text = table(starts, names).unwrap();
        let rows = analyze::compare::parse_zword_tsv(&text).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "saved");
        assert_eq!(rows[1].name, "second name");
        assert!(!rows[1].is_start());
        assert_eq!(rows[2].entry, 0x12130);
        assert!(rows[2].name.is_empty());
    }

    #[test]
    fn pages_partial_discovery_and_rejects_broken_cursors() {
        let read = |next: Option<usize>| {
            pages::<u32>("id", Some("sweep"), |offset| {
                Ok(json!({
                    "binary_id":"id", "sweep_id":"sweep", "status":"partial",
                    "offset":offset, "functions":[offset], "total":2,
                    "next_offset":if offset == 0 { next } else { None },
                }))
            })
        };
        assert_eq!(read(Some(1)).unwrap(), [0, 1]);
        assert!(read(None).is_err());
        assert!(read(Some(0)).is_err());
        assert!(read(Some(2)).is_err());
    }

    #[test]
    fn empty_annotation_set_is_valid() {
        let names = pages::<Name>("id", None, |_| {
            Ok(json!({
                "binary_id":"id", "revision":0, "status":"complete",
                "offset":0, "entries":[], "total":0, "next_offset":null,
            }))
        })
        .unwrap();
        assert!(names.is_empty());
    }

    #[test]
    fn refuses_concurrent_annotation_edits_and_error_replies() {
        let changed = pages::<u32>("id", None, |offset| {
            Ok(json!({
                "binary_id":"id", "revision":offset, "status":"complete",
                "offset":offset, "entries":[offset], "total":2,
                "next_offset":if offset == 0 { Some(1) } else { None },
            }))
        });
        assert!(changed.is_err());
        let error = pages::<u32>("id", None, |_| Ok(json!({"status":"error","message":"failed"})));
        assert!(error.is_err());
    }
}
