//! A recording on disk: a line that says what it is, then the whole of it.
//! A list of recordings reads only the first lines.

use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Recording, Source, Spread};

/// The version of the file.
const FORMAT: u32 = 1;
/// What a recording's file ends with.
pub const ENDING: &str = "h2perf";

/// What a list shows of a recording.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Head {
    pub format: u32,
    pub name: String,
    pub source: Source,
    pub map: Option<String>,
    pub build: Option<String>,
    pub ended: u64,
    pub length_ms: f64,
    pub spread: Option<Spread>,
}

impl Head {
    pub fn of(r: &Recording) -> Head {
        Head {
            format: FORMAT,
            name: r.name.clone(),
            source: r.source,
            map: r.map().map(str::to_owned),
            build: r.build.clone(),
            ended: r.ended,
            length_ms: r.length_ms(),
            spread: r.spread(),
        }
    }
}

/// Write `r` whole: a reader sees the old file or the new one.
pub fn save(r: &Recording, path: &Path) -> Result<(), String> {
    let why = |e: &dyn std::fmt::Display| format!("saving {}: {e}", path.display());
    let line = |v: serde_json::Result<String>| v.map_err(|e| why(&e));
    let text = format!("{}\n{}\n", line(serde_json::to_string(&Head::of(r)))?, line(serde_json::to_string(r))?);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| why(&e))?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, path)).map_err(|e| why(&e))
}

/// The first line of the recording at `path`.
pub fn head(path: &Path) -> Result<Head, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("opening {}: {e}", path.display()))?;
    let mut line = String::new();
    BufReader::new(file).read_line(&mut line).map_err(|e| format!("reading {}: {e}", path.display()))?;
    parse_head(&line).map_err(|e| format!("{}: {e}", path.display()))
}

fn parse_head(line: &str) -> Result<Head, String> {
    let head: Head = serde_json::from_str(line).map_err(|_| "it is not a recording".to_owned())?;
    if head.format > FORMAT {
        return Err(format!("it is of version {}, and this Studio reads {FORMAT}", head.format));
    }
    Ok(head)
}

/// Whatever `path` is: a recording, a bench's folder, a table of frames or
/// a trace.
pub fn open(path: &Path) -> Result<Recording, String> {
    if path.is_dir() {
        return crate::bench::folder(path);
    }
    let why = |e: String| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| why(e.to_string()))?;
    let stem = || path.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut r = match path.extension().and_then(|e| e.to_str()) {
        Some("csv") => Recording { source: Source::Table, frames: crate::bench::table(&text).map_err(why)?, no_gpu: Some("A table of frames has no GPU times".into()), ..Recording::default() },
        Some("json") => crate::trace::read(&text).map_err(why)?,
        _ => {
            let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
            parse_head(first).map_err(why)?;
            serde_json::from_str(rest).map_err(|e| why(format!("it is damaged: {e}")))?
        }
    };
    if r.name.is_empty() {
        r.name = stem();
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame;

    #[test]
    fn a_recording_comes_back_as_it_was_and_lists_by_its_first_line() {
        let dir = std::env::temp_dir().join(format!("perf-recording-file-{}", std::process::id()));
        let path = dir.join(format!("a.{ENDING}"));
        let r = Recording { name: "Before the change".into(), frames: vec![frame(1, 8.0), frame(2, 12.0)], ended: 5, ..Recording::default() };
        save(&r, &path).unwrap();
        assert_eq!(open(&path).unwrap(), r);
        let h = head(&path).unwrap();
        assert_eq!((h.name.as_str(), h.length_ms, h.spread.unwrap().max), ("Before the change", 20.0, 12.0));
        std::fs::write(&path, "hello\n").unwrap();
        assert!(head(&path).unwrap_err().contains("not a recording"));
        std::fs::write(&path, r#"{"format": 99, "name": "", "source": "game", "ended": 0, "length_ms": 0}"#).unwrap();
        assert!(open(&path).unwrap_err().contains("version 99"));
        let csv = dir.join("frames.csv");
        std::fs::write(&csv, "frame,total_us\n1,8000\n").unwrap();
        assert_eq!((open(&csv).unwrap().name.as_str(), open(&csv).unwrap().source), ("frames", Source::Table));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
