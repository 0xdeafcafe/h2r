//! XBE annotations use absolute guest addresses. Zword's generic importer
//! has no XBE layout, so check the digest and section bounds here.
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::entry_names::Entries;
use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::{annotations, export::Knowledge, functions, invoke, write_export};

fn check_import(reply: &Value, digest: &str, preview: bool) -> Result<u64> {
    let ok = match reply["status"].as_str() {
        Some("dry_run") => preview,
        Some("applied" | "unchanged") => !preview,
        _ => false,
    };
    ensure!(ok, "Zword import {}: {}", reply["status"], reply["message"]);
    ensure!(
        reply["binary_id"] == digest && reply["verification"]["recorded_sha256"] == "match",
        "Zword image and annotation digests do not match"
    );
    ensure!(
        reply["addresses"]["delta"] == "0x0",
        "Zword rebased the guest addresses"
    );
    ensure!(
        reply["input_complete"] == true && reply["partial"].as_array().is_some_and(Vec::is_empty),
        "incomplete Zword import: {}",
        reply["partial"]
    );
    ensure!(
        reply["skipped"]["invalid"].as_u64().unwrap_or_default() == 0,
        "Zword rejected annotations: {}",
        reply["skipped_examples"]["invalid"]
    );
    reply["revision"].as_u64().context("missing Zword revision")
}

pub(super) fn apply(
    tool: &Path,
    dir: &Path,
    image: &Path,
    x: &xbe::Xbe<'_>,
    entries: Entries<'_>,
    mut k: Knowledge,
) -> Result<()> {
    let Entries {
        path: list,
        digest,
        names,
    } = entries;
    let store = dir.join("store");
    let csv = dir.join("annotations.csv");
    let json = dir.join("h2-knowledge.json");
    let out = dir.join("functions.tsv");
    if let Some(list) = list {
        for dest in [&csv, &json, &out] {
            cli_common::safe_out::guard_target(dest, Some(list))?;
        }
    }
    write_export(&k, image, &json)?;
    // Source scans also find constants in the guest address range that
    // are not mapped by this executable. Keep those in the JSON only.
    let mapped = |a| x.section_containing(a).is_some();
    k.functions.retain(|f| mapped(f.start));
    k.points.retain(|p| mapped(p.addr));
    k.libraries.retain(|l| mapped(l.addr));
    k.labels.retain(|l| mapped(l.addr));
    k.owners.retain(|o| mapped(o.addr));
    for d in &mut k.docs {
        d.addrs.retain(|&a| mapped(a));
    }
    let body = format!("# zword-binary-id: {digest}\n{}", annotations::annotations(&k, &names));
    crate::write_guarded(&csv, image, true, body.as_bytes())?;
    let command = |verb: &str| {
        let mut cmd = Command::new(tool);
        cmd.arg(verb).arg("--store").arg(&store).arg(image);
        cmd
    };
    let import = || {
        let mut cmd = command("interop-import");
        cmd.arg(&csv).args([
            "--image-base",
            "0x0",
            "--allow-other-binary",
            "--on-conflict",
            "keep",
            "--by",
            "agent",
        ]);
        cmd
    };
    let preview = invoke(import().arg("--dry-run"))?;
    let revision = check_import(&preview, &digest, true)?;
    let result = invoke(import().arg("--expected-revision").arg(revision.to_string()))?;
    check_import(&result, &digest, false)?;
    println!(
        "Zword annotations {} ({}), skipped {}",
        result["status"], result["changes"], result["skipped"]
    );

    // Names alone do not add starts to the index. Only define explicitly
    // supplied starts, keeping independent discovery useful for --against.
    let addresses: Vec<_> = names.keys().map(|a| format!("{a:#010x}")).collect();
    for chunk in addresses.chunks(4096) {
        let mut cmd = command("define-function");
        let mut child = cmd
            .args(["--from", "-", "--by", "agent"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let sent = child
            .stdin
            .take()
            .context("missing Zword stdin")?
            .write_all(chunk.join("\n").as_bytes());
        let reply = super::parse_output(&cmd, child.wait_with_output()?)?;
        sent.context("sending function starts to Zword")?;
        ensure!(
            reply["binary_id"] == digest
                && matches!(reply["status"].as_str(), Some("applied" | "unchanged"))
                && reply["defined"] == chunk.len()
                && reply["refused_count"] == 0,
            "Zword definitions {}: {} of {} accepted, refused {}",
            reply["status"],
            reply["defined"],
            chunk.len(),
            reply["refused"]
        );
    }
    functions::write_functions(tool, &store, image, &out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_wrong_incomplete_or_rebased_imports_even_on_successful_process_exit() {
        let mut v = json!({"status":"dry_run","binary_id":"abc","verification":{"recorded_sha256":"match"},"addresses":{"delta":"0x0"},
            "input_complete":true,"partial":[],"revision":7});
        assert_eq!(check_import(&v, "abc", true).unwrap(), 7);
        assert!(check_import(&v, "xyz", true).is_err());
        v["verification"]["recorded_sha256"] = json!("absent");
        assert!(check_import(&v, "abc", true).is_err());
        v["verification"]["recorded_sha256"] = json!("match");
        assert!(check_import(&v, "abc", false).is_err());
        v["partial"] = json!(["limit"]);
        assert!(check_import(&v, "abc", true).is_err());
        v["partial"] = json!([]);
        v["addresses"]["delta"] = json!("0x10000");
        assert!(check_import(&v, "abc", true).is_err());
    }
}
