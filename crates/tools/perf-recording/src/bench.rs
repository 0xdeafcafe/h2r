//! What a lab bench and a frame table leave on disk
//! (docs/tools/perf/profiling.md): `h2 lab bench` fetches a folder with the
//! capture, the counters and a table of every frame.

use std::path::Path;

use serde_json::Value;

use crate::{Frame, Recording, Source};

/// The parts of a frame a table has a column for.
const PHASES: [&str; 9] = ["cpu", "decode", "encode", "submit", "gpu-wait", "pace", "render-wait", "render", "d3d"];

/// A frame table: a capture's (`present,end_ms,tick,map,total_us,busy_us,`)
/// or a whole run's (`frame,end_ms,total_us,`), then its parts and counts.
pub fn table(text: &str) -> Result<Vec<Frame>, String> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().unwrap_or("").split(',').collect();
    let column = |name: &str| head.iter().position(|c| *c == name);
    let number = column("present").or_else(|| column("frame"));
    let (Some(number), Some(total)) = (number, column("total_us")) else {
        return Err("it is not a table of frames: its first line has no total_us".into());
    };
    let (tick, map, busy, end) = (column("tick"), column("map"), column("busy_us"), column("end_ms"));
    let phases: Vec<(&str, usize)> = PHASES.iter().filter_map(|p| Some((*p, column(&format!("{p}_us"))?))).collect();
    let named = [Some(number), Some(total), tick, map, busy, end];
    let counts: Vec<(usize, &str)> =
        head.iter().copied().enumerate().filter(|(n, _)| !named.contains(&Some(*n)) && !phases.iter().any(|(_, at)| at == n)).collect();
    let mut out = Vec::new();
    for (row, line) in lines.enumerate() {
        let cells: Vec<&str> = line.split(',').collect();
        let ms = |at: usize| cells.get(at).and_then(|c| c.parse::<f64>().ok()).map(|us| us / 1000.0);
        // A run stopped in the middle of a write leaves half a line.
        if cells.len() < head.len() {
            continue;
        }
        let (Some(n), Some(took)) = (cells[number].parse::<u64>().ok(), ms(total)) else {
            return Err(format!("line {} is not a frame", row + 2));
        };
        out.push(Frame {
            number: n,
            ms: took,
            busy_ms: busy.and_then(ms),
            tick: tick.and_then(|at| cells[at].parse().ok()),
            map: map.map(|at| cells[at]).filter(|m| !m.is_empty()).map(str::to_owned),
            phases: phases.iter().filter_map(|(p, at)| Some(((*p).to_owned(), ms(*at)?))).collect(),
            counts: counts.iter().filter_map(|(at, name)| Some(((*name).to_owned(), cells[*at].parse().ok()?))).collect(),
            ..Frame::default()
        });
    }
    if out.is_empty() { Err("it has no frames".into()) } else { Ok(out) }
}

fn json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// A bench's folder. Its frames are the table's; what the capture lists of
/// a frame (its tick, what the game blames) is put on the frame it is of.
pub fn folder(dir: &Path) -> Result<Recording, String> {
    let capture = json(&dir.join("capture.json"));
    let mut r = Recording { source: Source::Bench, ..Recording::default() };
    let tables = ["frames.csv", "capture.csv"].map(|n| std::fs::read_to_string(dir.join(n)).ok());
    if let Some(text) = tables.into_iter().flatten().next() {
        r.frames = table(&text).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut listed = Recording::default();
    if let Some(v) = &capture {
        listed.take_capture(v);
        (r.functions, r.samples, r.no_functions) = (std::mem::take(&mut listed.functions), listed.samples, listed.no_functions.take());
    }
    if r.frames.is_empty() {
        r.frames = listed.frames;
    } else {
        for full in listed.frames {
            if let Some(f) = r.frames.iter_mut().find(|f| f.number == full.number && (f.ms - full.ms).abs() < 0.1) {
                *f = full;
            }
        }
    }
    if let Some(v) = json(&dir.join("render-stats.json")) {
        r.take_targets(if v["result"].is_object() { &v["result"] } else { &v });
    }
    if r.frames.is_empty() {
        return Err(format!("{} has no capture.json or frames.csv", dir.display()));
    }
    r.no_gpu = Some("A lab bench does not time the GPU".into());
    r.name = dir.file_name().map_or_else(|| "Bench".to_owned(), |n| n.to_string_lossy().into_owned());
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPTURE: &str = "present,end_ms,tick,map,total_us,busy_us,cpu_us,gpu-wait_us,draws,file_io_us\n\
        7,100.0,31,coagulation,8000,7000,5000,2000,480,12\n\
        8,108.0,,,9000,9000,6000,3000,481,0\n\
        9,117.0,31,coag";

    #[test]
    fn a_capture_s_table_keeps_its_parts_and_counts_apart() {
        let frames = table(CAPTURE).unwrap();
        assert_eq!(frames.len(), 2, "half a line is not a frame");
        let f = &frames[0];
        assert_eq!((f.number, f.ms, f.busy_ms, f.tick, f.map.as_deref()), (7, 8.0, Some(7.0), Some(31), Some("coagulation")));
        assert_eq!(f.phases, [("cpu".to_owned(), 5.0), ("gpu-wait".to_owned(), 2.0)].into());
        assert_eq!(f.counts, [("draws".to_owned(), 480), ("file_io_us".to_owned(), 12)].into());
        assert_eq!((frames[1].tick, frames[1].map.as_deref()), (None, None));
    }

    #[test]
    fn a_whole_run_s_table_reads_too_and_another_file_does_not() {
        let frames = table("frame,end_ms,total_us,cpu_us,draws\n0,8,8000,5000,3\n").unwrap();
        assert_eq!((frames[0].ms, frames[0].busy_ms), (8.0, None));
        assert!(table("name,size\na,1\n").unwrap_err().contains("total_us"));
        assert!(table("frame,total_us\n").unwrap_err().contains("no frames"));
        assert!(table("frame,total_us\nx,y\n").unwrap_err().contains("line 2"));
    }

    #[test]
    fn a_bench_s_folder_joins_the_table_and_the_capture() {
        let dir = std::env::temp_dir().join(format!("perf-recording-bench-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(folder(&dir).unwrap_err().contains("no capture.json"));
        std::fs::write(dir.join("frames.csv"), CAPTURE).unwrap();
        let spike = serde_json::json!({"present": 8, "ms": 9.0, "phases": {"cpu": 6.0}, "causes": ["guest_cpu"]});
        std::fs::write(dir.join("capture.json"), serde_json::json!({"spikes": [spike]}).to_string()).unwrap();
        let r = folder(&dir).unwrap();
        assert_eq!((r.frames.len(), r.source), (2, Source::Bench));
        assert_eq!(r.frames[1].causes, ["guest_cpu"]);
        assert!(r.no_gpu.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
