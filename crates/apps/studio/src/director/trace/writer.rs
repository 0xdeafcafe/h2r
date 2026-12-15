//! The run file: `<dir>/<run_id>.jsonl`, one flushed JSON line a row.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use super::{Row, RunRow};

pub struct Writer {
    file: File,
    path: PathBuf,
}

impl Writer {
    /// Creates `<dir>/<run.run>.jsonl` (never overwrites) and writes the
    /// `Run` row first.
    pub fn create(dir: &Path, run: &RunRow) -> io::Result<Writer> {
        if !valid_id(&run.run) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "run id has characters outside a-z, 0-9, '-'",
            ));
        }
        fs::create_dir_all(dir)?;
        let path = dir.join(format!("{}.jsonl", run.run));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let mut w = Writer { file, path };
        w.push(&Row::Run(run.clone()))?;
        Ok(w)
    }

    /// Appends one row and flushes it.
    pub fn push(&mut self, row: &Row) -> io::Result<()> {
        let mut line = serde_json::to_vec(row).map_err(io::Error::other)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.flush()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Every row of a run file, in order. A line that does not parse is an error.
pub fn read_rows(path: &Path) -> io::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        rows.push(serde_json::from_str(&line).map_err(io::Error::other)?);
    }
    Ok(rows)
}

/// `YYYYMMDD-HHMMSS-xxxx` (UTC) from a unix time and a 16 bit salt.
pub fn run_id(unix: u64, salt: u16) -> String {
    let days = (unix / 86_400) as i64;
    let rem = unix % 86_400;
    // Civil date from days since 1970-01-01 (Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}-{salt:04x}",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}
