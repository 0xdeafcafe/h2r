//! What one test leaves for `cargo xtask import-check`: a small text file,
//! one `name<TAB>value` a line.

use std::io;
use std::path::Path;

/// One part of one map, judged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub game: String,
    pub part: String,
    pub map: String,
    pub seconds: f64,
    /// Faults the list of known ones does not name.
    pub new: Vec<String>,
    /// Faults it names, each with its reason.
    pub known: Vec<(String, String)>,
    /// Faults it names that were not met.
    pub gone: Vec<String>,
    /// Counts and the like.
    pub notes: Vec<String>,
}

impl Report {
    /// No new fault, and every known one still there.
    pub fn passed(&self) -> bool {
        self.new.is_empty() && self.gone.is_empty()
    }

    /// The file's name in the report directory.
    pub fn file_name(game: &str, part: &str, map: &str) -> String {
        format!("{game}.{part}.{map}.txt")
    }

    /// Writes the report into `dir`, whole or not at all: a reader may be
    /// looking at the directory.
    pub fn write(&self, dir: &Path) -> io::Result<()> {
        let mut out = format!(
            "game\t{}\npart\t{}\nmap\t{}\nseconds\t{:.1}\n",
            self.game, self.part, self.map, self.seconds
        );
        let mut line = |name: &str, value: &str| {
            out.push_str(name);
            out.push('\t');
            out.push_str(value);
            out.push('\n');
        };
        self.new.iter().for_each(|f| line("new", f));
        self.known.iter().for_each(|(f, why)| line("known", &format!("{f}\t{why}")));
        self.gone.iter().for_each(|f| line("gone", f));
        self.notes.iter().for_each(|n| line("note", n));
        std::fs::create_dir_all(dir)?;
        let name = Self::file_name(&self.game, &self.part, &self.map);
        let unfinished = dir.join(format!(".{name}"));
        std::fs::write(&unfinished, out)?;
        std::fs::rename(unfinished, dir.join(name))
    }

    /// The report in `text`; `None` when it is not one.
    pub fn parse(text: &str) -> Option<Self> {
        let mut out = Self::default();
        for line in text.lines() {
            let (name, value) = line.split_once('\t')?;
            match name {
                "game" => out.game = value.to_owned(),
                "part" => out.part = value.to_owned(),
                "map" => out.map = value.to_owned(),
                "seconds" => out.seconds = value.parse().ok()?,
                "new" => out.new.push(value.to_owned()),
                "known" => {
                    let (fault, why) = value.split_once('\t')?;
                    out.known.push((fault.to_owned(), why.to_owned()));
                }
                "gone" => out.gone.push(value.to_owned()),
                "note" => out.notes.push(value.to_owned()),
                _ => return None,
            }
        }
        (!out.map.is_empty()).then_some(out)
    }

    /// For a person: the result in one line, then what is wrong.
    pub fn text(&self) -> String {
        let mut out = format!(
            "{} {} of {}: {} new, {} known, {} gone, {:.1} s",
            if self.passed() { "ok  " } else { "FAIL" },
            self.part,
            self.map,
            self.new.len(),
            self.known.len(),
            self.gone.len(),
            self.seconds
        );
        self.new.iter().for_each(|f| out.push_str(&format!("\n  new: {f}")));
        self.gone.iter().for_each(|f| out.push_str(&format!("\n  gone, take it off the known list: {f}")));
        self.notes.iter().for_each(|n| out.push_str(&format!("\n  {n}")));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_reads_back_as_it_was_written() {
        let report = Report {
            game: "halo3".into(),
            part: "structure".into(),
            map: "010_jungle".into(),
            seconds: 12.5,
            new: vec!["bsp 1: no page".into(), "bsp 2: no plane".into()],
            known: vec![("bsp 3: a mask".into(), "the disc".into())],
            gone: vec!["bsp 4: *".into()],
            notes: vec!["12 structures".into()],
        };
        let dir = tempfile::tempdir().unwrap();
        report.write(dir.path()).unwrap();
        let file = dir.path().join(Report::file_name("halo3", "structure", "010_jungle"));
        assert_eq!(Report::parse(&std::fs::read_to_string(file).unwrap()), Some(report.clone()));
        assert!(!report.passed());
        assert!(report.text().contains("bsp 2: no plane"));
        assert_eq!(Report::parse("nonsense"), None);
    }
}
