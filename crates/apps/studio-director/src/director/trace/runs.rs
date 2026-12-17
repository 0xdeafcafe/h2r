//! `director.rate` and `director.runs` over a runs directory.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

use super::writer::valid_id;
use super::{Feel, Rating, Row, read_rows, score};

/// `director.rate {run, good, feel?, note?}`: appends a `Score` row with the
/// rating; earlier rows stay as written. Returns the new `Score`.
pub fn rate(dir: &Path, params: &Value) -> Result<Value, String> {
    let run = params
        .get("run")
        .and_then(Value::as_str)
        .ok_or("run: a run id is required")?;
    if !valid_id(run) {
        return Err(format!("run: {run:?} is not a run id"));
    }
    let good = params
        .get("good")
        .and_then(Value::as_bool)
        .ok_or("good: true or false is required")?;
    let feel = match params.get("feel") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            serde_json::from_value::<Feel>(v.clone())
                .map_err(|_| "feel: one of easy, right, hard".to_string())?,
        ),
    };
    let note = match params.get("note") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err("note: a string".into()),
    };
    let path = dir.join(format!("{run}.jsonl"));
    if !path.is_file() {
        return Err(format!("no run {run}"));
    }
    let rows = read_rows(&path).map_err(|e| format!("read {run}: {e}"))?;
    let mut sc = score::of(&rows);
    sc.rating = Some(Rating { good, feel, note });
    let mut line = serde_json::to_vec(&Row::Score(sc.clone())).map_err(|e| e.to_string())?;
    line.push(b'\n');
    let mut f = OpenOptions::new()
        .append(true)
        .open(&path)
        .map_err(|e| format!("open {run}: {e}"))?;
    f.write_all(&line)
        .and_then(|_| f.flush())
        .map_err(|e| e.to_string())?;
    serde_json::to_value(&sc).map_err(|e| e.to_string())
}

/// `director.runs {limit?}`: the runs in `dir`, newest first.
pub fn runs(dir: &Path, params: &Value) -> Result<Value, String> {
    let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
    let mut out: Vec<(u64, Value)> = Vec::new();
    if dir.is_dir() {
        for e in fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "jsonl") {
                continue;
            }
            let Ok(rows) = read_rows(&p) else { continue };
            let Some(Row::Run(r)) = rows.first() else {
                continue;
            };
            let last = rows.iter().rev().find_map(|r| match r {
                Row::Score(s) => Some(s.clone()),
                _ => None,
            });
            let sc = last.unwrap_or_else(|| score::of(&rows));
            out.push((
                r.started_unix,
                json!({
                    "run": r.run,
                    "started": r.started_unix,
                    "seconds": sc.seconds,
                    "source": r.source,
                    "agent": r.agent,
                    "turns": sc.turns,
                    "total": sc.total,
                    "rating": sc.rating,
                }),
            ));
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.0));
    Ok(json!({ "runs": out.into_iter().take(limit).map(|x| x.1).collect::<Vec<_>>() }))
}
