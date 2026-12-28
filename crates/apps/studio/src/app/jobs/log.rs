use std::{
    collections::VecDeque,
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Seek, SeekFrom, Write},
};

use serde_json::{Value, json};

use super::now_ms;
use crate::api::checks::Severity;

pub(super) const RING_LINES: usize = 1024;

/// One finished solver page. Keep the decoded picture with its log line,
/// so the two panes can share it and eviction bounds the memory in use.
pub(crate) struct BakePage {
    pub area: u16,
    pub tier: String,
    pub index: usize,
    pub done: usize,
    pub total: usize,
    pub picture: Option<std::sync::Arc<crate::app::map_pack::Picture>>,
}

impl BakePage {
    fn read(line: &str) -> Option<Self> {
        let mut words = line.strip_prefix("lightmaps: page ")?.split_ascii_whitespace();
        let area = words.next()?.parse().ok()?;
        let tier = words.next()?.to_owned();
        let index = words.next()?.parse().ok()?;
        let done = words.next()?.parse().ok()?;
        let total = words.next()?.parse().ok()?;
        if done == 0 || done > total { return None; }
        let picture = if let Some(w) = words.next() {
            let w: usize = w.parse().ok()?;
            let h: usize = words.next()?.parse().ok()?;
            let hex = words.next()?;
            if !(1..=16).contains(&w) || !(1..=16).contains(&h)
                || hex.len() != 8*w*h || !hex.is_ascii() || words.next().is_some() { return None; }
            let pixels = (0..hex.len()).step_by(8)
                .map(|i| u32::from_str_radix(&hex[i..i+8], 16).ok()).collect::<Option<Vec<_>>>()?;
            Some(std::sync::Arc::new(crate::app::lightmaps_view::thumbnail(&pixels, w, h)))
        } else { None };
        Some(Self { area, tier, index, done, total, picture })
    }
}

pub(super) struct JobLine {
    pub page: Option<BakePage>,
    pub seq: u64,
    pub stream: &'static str,
    pub text: String,
    pub at: u64,
}

impl JobLine {
    pub fn json(&self) -> Value {
        let mut row = json!({"seq":self.seq,"at":self.at,"stream":self.stream,"text":self.text});
        if let Some(p) = &self.page {
            row["step"] = json!({"name":self.text,"area":p.area,"tier":p.tier,"page":p.index,
                "done":p.done,"total":p.total,"partial":p.picture.is_some()});
        } else if let Some(step) = bake_step(&self.text) {
            row["step"] = step;
        }
        row
    }

    fn diagnostic(&self) -> Option<Severity> {
        let text = self.text.trim_start().to_ascii_lowercase();
        let messages = std::iter::once(text.as_str())
            .chain(text.match_indices(": ").map(|(at, _)| &text[at + 2..]));
        for message in messages {
            if ["error:", "error[", "fatal:", "problem:"]
                .iter()
                .any(|prefix| message.starts_with(prefix))
            {
                return Some(Severity::Error);
            }
            if message.starts_with("warning:") || message.starts_with("warning[") {
                return Some(Severity::Warning);
            }
        }
        None
    }
}

pub(super) struct Ring {
    pub lines: VecDeque<JobLine>,
    pub last: u64,
    capacity: usize,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            last: 0,
            capacity,
        }
    }

    fn push(&mut self, stream: &'static str, text: String) {
        if self.lines.len() == self.capacity {
            self.lines.pop_front();
        }
        self.last += 1;
        let page = BakePage::read(&text);
        let text = if let Some(p) = &page {
            format!("Bake sheet {} ({} of {})", p.index + 1, p.done, p.total)
        } else if text.starts_with("lightmaps: page ") {
            "The baker sent an unreadable sheet".into()
        } else { text };
        self.lines.push_back(JobLine {
            page,
            seq: self.last,
            stream,
            text,
            at: now_ms(),
        });
    }

    pub fn json(&self, after: u64) -> Value {
        let lines: Vec<_> = self
            .lines
            .iter()
            .filter(|l| l.seq > after)
            .map(JobLine::json)
            .collect();
        json!({"first": self.lines.front().map_or(self.last + 1, |l| l.seq), "next":self.last, "lines":lines})
    }
}

pub(super) struct Diagnostic {
    pub seq: u64,
    pub severity: Severity,
    pub text: String,
    // Byte offset in the on-disk JSONL, for a Problems jump after eviction.
    offset: u64,
}

pub(super) struct Log {
    pub ring: Ring,
    file: BufWriter<File>,
    offset: u64,
    pub disk_error: Option<String>,
    pub diagnostics_changed: bool,
    /// The error and warning lines stay in Problems for the life of the
    /// job, including those whose surrounding log has rolled off screen.
    pub diagnostics: Vec<Diagnostic>,
    // Report one log IO error through the ring even if the disk is full.
    dirty: bool,
    /// The newest error line the job's own output printed, the newest
    /// other line it wrote to stderr, and the newest error the editor
    /// itself added (the exit status): what a failed job says.
    last_error: Option<String>,
    last_stderr: Option<String>,
    last_system: Option<String>,
}

impl Log {
    pub fn new(file: File) -> Self {
        Self {
            ring: Ring::new(RING_LINES),
            file: BufWriter::new(file),
            offset: 0,
            disk_error: None,
            diagnostics_changed: false,
            diagnostics: Vec::new(),
            dirty: false,
            last_error: None,
            last_stderr: None,
            last_system: None,
        }
    }

    /// Why a job failed, in one line: the last error its output printed,
    /// else the last line it wrote to stderr, else the editor's own (the
    /// exit status). `None` while the log holds none of these.
    pub fn reason(&self) -> Option<&str> {
        self.last_error
            .as_deref()
            .or(self.last_stderr.as_deref())
            .or(self.last_system.as_deref())
    }

    pub fn line(&mut self, stream: &'static str, text: String) {
        self.ring.push(stream, text);
        let line = self.ring.lines.back().unwrap();
        let trimmed = line.text.trim();
        if !trimmed.is_empty() {
            match (line.stream, line.diagnostic()) {
                ("system", Some(Severity::Error)) => self.last_system = Some(trimmed.to_owned()),
                ("system", _) => {}
                (_, Some(Severity::Error)) => self.last_error = Some(trimmed.to_owned()),
                ("stderr", _) => self.last_stderr = Some(trimmed.to_owned()),
                _ => {}
            }
        }
        if let Some(severity) = line.diagnostic() {
            self.diagnostics.push(Diagnostic {
                seq: line.seq,
                severity,
                text: line.text.clone(),
                offset: self.offset,
            });
            self.diagnostics_changed = true;
        }
        if self.disk_error.is_none() {
            let encoded = line.json().to_string();
            let result = writeln!(self.file, "{encoded}");
            self.offset += encoded.len() as u64 + 1;
            self.dirty = true;
            self.check_write(result);
        }
    }

    /// Read only the lines at the diagnostic; a large build log stays on disk.
    pub fn saved_context(&self, mut file: File, seq: u64) -> Result<Vec<Value>, String> {
        let diagnostic = self
            .diagnostics
            .iter()
            .find(|d| d.seq == seq)
            .ok_or_else(|| format!("no diagnostic at line {seq}"))?;
        file.seek(SeekFrom::Start(diagnostic.offset))
            .map_err(|e| e.to_string())?;
        let mut rows = Vec::new();
        for line in BufReader::new(file).lines().take(16) {
            let row: Value = serde_json::from_str(&line.map_err(|e| e.to_string())?)
                .map_err(|e| format!("invalid saved log: {e}"))?;
            if row["seq"].as_u64() != Some(seq + rows.len() as u64) {
                return Err(format!("saved log does not match line {seq}"));
            }
            rows.push(row);
        }
        if rows.is_empty() {
            return Err(format!("saved log is missing line {seq}"));
        }
        Ok(rows)
    }

    pub fn flush(&mut self) {
        if self.dirty && self.disk_error.is_none() {
            self.dirty = false;
            let result = self.file.flush();
            self.check_write(result);
        }
    }

    fn check_write(&mut self, result: io::Result<()>) {
        if let Err(error) = result {
            self.disk_error = Some(error.to_string());
            self.line("system", format!("error: writing job log: {error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_survives_ring_eviction() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut log = Log::new(file.reopen().unwrap());
        log.line("stdout", "building".into());
        log.line("stderr", "maps/x:9: error: missing input".into());
        for i in 0..RING_LINES {
            log.line("stdout", format!("step {i}"));
        }
        log.flush();
        assert!(log.ring.lines.front().unwrap().seq > 2);
        assert_eq!(log.diagnostics.len(), 1);
        assert_eq!(log.diagnostics[0].seq, 2);
        assert_eq!(log.diagnostics[0].severity, Severity::Error);
        let context = log.saved_context(file.reopen().unwrap(), 2).unwrap();
        assert_eq!(context.len(), 16);
        assert_eq!(context[0]["text"], "maps/x:9: error: missing input");
        assert_eq!(context[1]["text"], "step 0");
    }

    fn log() -> Log {
        Log::new(tempfile::NamedTempFile::new().unwrap().reopen().unwrap())
    }

    #[test]
    fn a_failed_job_says_the_error_its_output_printed() {
        let mut log = log();
        assert_eq!(log.reason(), None);
        log.line("stdout", "baking BSP 0".into());
        log.line("stderr", "Error: range 0x80186424 + 0xb0 is outside this tag's payload".into());
        log.line("stderr", "  caused by: tag 3".into());
        log.line("system", "error: h2 exited with exit status: 1".into());
        assert_eq!(log.reason(), Some("Error: range 0x80186424 + 0xb0 is outside this tag's payload"));
    }

    #[test]
    fn with_no_error_line_the_last_stderr_line_is_the_reason() {
        let mut log = log();
        log.line("stderr", "cannot open the disc".into());
        log.line("stdout", "done?".into());
        log.line("system", "error: h2 exited with exit status: 1".into());
        assert_eq!(log.reason(), Some("cannot open the disc"));
        let mut quiet = self::log();
        quiet.line("system", "error: h2 exited with exit status: 1".into());
        assert_eq!(quiet.reason(), Some("error: h2 exited with exit status: 1"));
    }

    #[test]
    fn ring_eviction_and_exclusive_cursors() {
        let mut ring = Ring::new(2);
        assert_eq!(ring.json(0), json!({"first":1,"next":0,"lines":[]}));
        for text in ["first", "middle", "last"] {
            ring.push("stdout", text.into());
        }
        let page = ring.json(0);
        assert_eq!(page["first"], 2);
        assert_eq!(page["lines"][0]["text"], "middle");
        assert_eq!(ring.json(2)["lines"][0]["seq"], 3);
        assert_eq!(ring.json(3)["lines"], json!([]));
    }
}

/// Only report steps the tool actually announced. Sequence and time live
/// on the enclosing line, including in the saved log.
fn bake_step(text: &str) -> Option<Value> {
    use level_light::rebake_job::{Line, parse_line};
    let (name, bsp, preview) = match parse_line(text) {
        Line::Booting => ("Read level files", None, false),
        Line::Starting { bsp } => ("Bake lighting", Some(bsp), false),
        Line::Transport { bsp } => ("Trace reflected light", Some(bsp), false),
        Line::Preview { bsp } => ("Write preview", Some(bsp), true),
        Line::Ended { bsp, status } => (if status == "kept" { "Keep existing light" } else { "Write lightmaps" }, Some(bsp), true),
        Line::NoLightmap { bsp } => ("No lightmap in this area", Some(bsp), false),
        Line::Progress { percent, left_s } => return Some(json!({"percent":percent,"left_s":left_s})),
        Line::Failed { bsp: Some(bsp), .. } => ("Bake failed", Some(bsp), false),
        _ => return None,
    };
    Some(json!({"name":name, "area":bsp, "preview":preview}))
}

#[test]
fn a_sheet_keeps_its_picture_out_of_the_printed_log() {
    let mut ring = Ring::new(1);
    ring.push("stdout", "lightmaps: page 2 draft 0 1 4 1 1 12345678".into());
    let line = &ring.json(0)["lines"][0];
    assert_eq!(line["step"]["partial"], true);
    assert_eq!(line["step"]["total"], 4);
    assert!(!line["text"].as_str().unwrap().contains("12345678"));
    assert!(BakePage::read("lightmaps: page 2 draft 0 1 4 16 16 a").is_none());
}

#[test]
fn lighting_events_keep_the_source_sequence_and_preview_area() {
    let line = JobLine { page: None, seq: 9, at: 101, stream: "stdout", text: "lightmaps: mine BSP 1 standard: baked in 2 s, 12 bytes".into() };
    let v = line.json();
    assert_eq!(v["seq"], 9);
    assert_eq!(v["step"]["area"], 1);
    assert_eq!(v["step"]["preview"], true);
    assert_eq!(bake_step("lightmaps: progress 26%, about 8 s left").unwrap()["left_s"], 8);
    assert!(bake_step("unrelated log line").is_none());
}
