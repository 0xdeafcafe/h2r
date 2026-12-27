//! A timeline of the game (`H2_TIMELINE`, docs/tools/perf/profiling.md):
//! Chrome's trace events. It is the one source that says when something
//! began, so a frame read from it is laid out as it ran.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{Frame, Recording, Source, Stretch};

/// The process ids a trace gives the machine's threads and the game's own.
const HOST: u64 = 1;
const GUEST: u64 = 2;

/// A trace's frames and what each thread did in them. Frames are between
/// one `frame` mark and the next, and what is before the first is left out.
pub fn read(text: &str) -> Result<Recording, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("it is not a trace: {e}"))?;
    let events = v["traceEvents"].as_array().ok_or("it is not a trace: it has no traceEvents")?;
    let mut names: BTreeMap<(u64, u64), String> = BTreeMap::new();
    let mut marks: Vec<(f64, u64)> = Vec::new();
    let mut spans: Vec<((u64, u64), f64, f64, &str)> = Vec::new();
    for e in events {
        let who = (e["pid"].as_u64().unwrap_or(0), e["tid"].as_u64().unwrap_or(0));
        let name = e["name"].as_str().unwrap_or("");
        let at = e["ts"].as_f64().unwrap_or(0.0) / 1000.0;
        match e["ph"].as_str() {
            Some("M") if name == "thread_name" => {
                names.insert(who, e["args"]["name"].as_str().unwrap_or("").to_owned());
            }
            Some("i") if name == "frame" && who.0 == HOST => marks.push((at, e["args"]["n"].as_u64().unwrap_or(marks.len() as u64))),
            // A guest thread's wait lasts while others run: it is no work.
            Some("X") if !(who.0 == GUEST && e["cat"] == "kernel") => spans.push((who, at, e["dur"].as_f64().unwrap_or(0.0) / 1000.0, name)),
            _ => {}
        }
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (Some(first), true) = (marks.first().copied(), marks.len() > 1) else {
        return Err("it marks no two frames: record its frame events".into());
    };
    let last = marks[marks.len() - 1].0;
    let frames = marks.windows(2).map(|w| Frame { number: w[1].1, ms: w[1].0 - w[0].0, ..Frame::default() }).collect();
    // The longer of two that begin together is the outer one.
    spans.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(b.2.total_cmp(&a.2)));
    let mut stretches = Vec::new();
    let mut open: Vec<f64> = Vec::new();
    let mut on = None;
    for (who, at, ms, name) in spans {
        if on != Some(who) {
            open.clear();
            on = Some(who);
        }
        // A thousandth of a millisecond is what the writer rounds to.
        while open.last().is_some_and(|end| *end <= at + 0.001) {
            open.pop();
        }
        let depth = open.len() as u32;
        open.push(at + ms);
        if at + ms <= first.0 || at >= last {
            continue;
        }
        let thread = names.get(&who).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| format!("thread {}", who.1));
        stretches.push(Stretch { thread, name: name.to_owned(), from: at - first.0, ms, depth });
    }
    Ok(Recording {
        source: Source::Trace,
        frames,
        stretches,
        no_gpu: Some("A trace does not time the GPU".into()),
        ..Recording::default()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn span(pid: u64, tid: u64, name: &str, ts: f64, dur: f64) -> Value {
        json!({"ph": "X", "pid": pid, "tid": tid, "name": name, "cat": "guest", "ts": ts, "dur": dur})
    }

    #[test]
    fn frames_are_between_marks_and_spans_nest_by_thread() {
        let mark = |n: u64, ts: f64| json!({"ph": "i", "pid": 1, "tid": 5, "name": "frame", "ts": ts, "args": {"n": n}});
        let wait = json!({"ph": "X", "pid": 2, "tid": 9, "name": "wait", "cat": "kernel", "ts": 1000, "dur": 9000});
        let events = json!({"traceEvents": [
            json!({"ph": "M", "pid": 1, "tid": 5, "name": "thread_name", "args": {"name": "guest"}}),
            mark(1, 1000.0), mark(2, 11000.0), mark(3, 31000.0), wait,
            span(1, 5, "ai", 12000.0, 2000.0), span(1, 5, "tick", 12000.0, 5000.0), span(1, 5, "draw", 17000.0, 1000.0),
            span(1, 6, "encode", 12000.0, 500.0), span(1, 5, "boot", 0.0, 900.0),
        ]});
        let r = read(&events.to_string()).unwrap();
        assert_eq!(r.frames.iter().map(|f| (f.number, f.ms)).collect::<Vec<_>>(), [(2, 10.0), (3, 20.0)]);
        let got: Vec<(&str, &str, f64, u32)> = r.stretches.iter().map(|s| (s.thread.as_str(), s.name.as_str(), s.from, s.depth)).collect();
        assert_eq!(got, [("guest", "tick", 11.0, 0), ("guest", "ai", 11.0, 1), ("guest", "draw", 16.0, 0), ("thread 6", "encode", 11.0, 0)]);
    }

    #[test]
    fn a_file_that_is_no_trace_says_so() {
        assert!(read("{").unwrap_err().contains("not a trace"));
        assert!(read("{}").unwrap_err().contains("traceEvents"));
        assert!(read(r#"{"traceEvents": []}"#).unwrap_err().contains("frames"));
    }
}
