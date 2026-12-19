//! Fits Incursion region controls to Halo 2's play spaces
//! (docs/apps/studio-director/incursion-regions.md).
//!
//! `REGION_RETAIL=<dir with tiles.jsonl and archetypes-14.json>
//! REGION_REPORT=<out.json> [REGION_BUDGET=600] [REGION_LEVELS=2]
//! cargo run --release -p studio-director --bin region-train`
//! The text table goes to stdout, progress to stderr.

use std::path::PathBuf;

use studio_director::director::live::place::region::fit::{Settings, train};

/// The report with one line a key, and one line a target.
fn layout(report: &serde_json::Value) -> String {
    let mut out = String::from("{\n");
    let map = report.as_object().expect("report is an object");
    for (k, v) in map.iter().filter(|(k, _)| *k != "targets") {
        out.push_str(&format!("  {}: {},\n", serde_json::json!(k), v));
    }
    let targets: Vec<String> = map["targets"].as_array().into_iter().flatten().map(|t| format!("    {t}")).collect();
    out.push_str(&format!("  \"targets\": [\n{}\n  ]\n}}\n", targets.join(",\n")));
    out
}

fn main() {
    let var = |k: &str| std::env::var(k).ok();
    let (Some(dir), Some(out)) = (var("REGION_RETAIL"), var("REGION_REPORT")) else {
        eprintln!("set REGION_RETAIL (retail play-space dir) and REGION_REPORT (output JSON)");
        std::process::exit(2);
    };
    let mut settings = Settings::default();
    if let Some(b) = var("REGION_BUDGET").and_then(|v| v.parse().ok()) {
        settings.budget = b;
    }
    if let Some(l) = var("REGION_LEVELS").and_then(|v| v.parse().ok()) {
        settings.levels = l;
    }
    let log = |s: &str| eprintln!("{s}");
    match train(&PathBuf::from(dir), settings, &log) {
        Ok((report, table)) => {
            let text = layout(&report);
            if let Err(e) = std::fs::write(&out, text) {
                eprintln!("{out}: {e}");
                std::process::exit(1);
            }
            print!("{table}");
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
