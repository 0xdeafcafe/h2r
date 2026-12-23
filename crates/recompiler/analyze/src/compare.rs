//! Compare our function starts with Zword's sweep candidates. An address
//! annotation alone supplies a name for profiling, without asserting a start.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, ErrorKind};

use crate::{Analysis, Source};

pub const ZWORD_HEADER: &str = "entry\tconfidence\tname";
pub const NAME_ONLY: &str = "name_only";

#[derive(Debug, Clone)]
pub struct ExternalFunction<'a> {
    pub entry: u32,
    pub confidence: &'a str,
    pub name: &'a str,
}

impl ExternalFunction<'_> {
    pub fn is_start(&self) -> bool {
        self.confidence != NAME_ONLY
    }
}

/// Read the sorted, unique guest addresses exported by `h2 zword`.
pub fn parse_zword_tsv(text: &str) -> io::Result<Vec<ExternalFunction<'_>>> {
    let mut lines = text.lines();
    if lines.next() != Some(ZWORD_HEADER) {
        return Err(io::Error::new(ErrorKind::InvalidData, "expected a Zword functions TSV"));
    }
    let mut rows = Vec::new();
    let mut previous = None;
    for (i, line) in lines.enumerate() {
        let invalid = || io::Error::new(ErrorKind::InvalidData, format!("invalid Zword row at line {}", i + 2));
        let mut cols = line.split('\t');
        let hex = cols.next().ok_or_else(invalid)?;
        let entry = u32::from_str_radix(hex.strip_prefix("0x").unwrap_or(hex), 16).map_err(|_| invalid())?;
        let confidence = cols.next().filter(|s| !s.is_empty()).ok_or_else(invalid)?;
        let name = cols.next().ok_or_else(invalid)?.trim();
        if cols.next().is_some() || previous >= Some(entry) || (confidence == NAME_ONLY && name.is_empty()) {
            return Err(invalid());
        }
        rows.push(ExternalFunction { entry, confidence, name });
        previous = Some(entry);
    }
    if !rows.iter().any(ExternalFunction::is_start) {
        return Err(io::Error::new(ErrorKind::InvalidData, "Zword TSV has no function starts"));
    }
    Ok(rows)
}

pub struct Comparison {
    pub both: usize,
    /// Their starts we don't have, by what we have there:
    /// 'I' an instruction inside another function, 'i' mid-instruction,
    /// 'd' data, '?' undecoded.
    pub only_theirs_by_claim: BTreeMap<char, Vec<u32>>,
    pub only_ours: BTreeMap<Source, Vec<u32>>,
    pub only_theirs: Vec<u32>,
    /// Our conflict addresses that the other tool treats as a function start.
    pub conflicts_at_their_starts: usize,
    /// Functions the other tool has a real name for, per our section.
    pub named: BTreeMap<String, usize>,
    pub named_examples: Vec<(u32, String)>,
}

pub fn compare(ours: &Analysis, theirs: &[ExternalFunction<'_>]) -> Comparison {
    let in_code = |va: u32| ours.section_of(va).is_some();
    let their_starts: BTreeSet<u32> =
        theirs.iter().filter(|f| f.is_start()).map(|f| f.entry).filter(|v| in_code(*v)).collect();
    let mut c = Comparison {
        both: 0,
        only_theirs_by_claim: BTreeMap::new(),
        only_ours: BTreeMap::new(),
        only_theirs: Vec::new(),
        conflicts_at_their_starts: ours.conflicts.iter().filter(|c| their_starts.contains(&c.va)).count(),
        named: BTreeMap::new(),
        named_examples: Vec::new(),
    };
    for (va, f) in &ours.functions {
        if their_starts.contains(va) {
            c.both += 1;
        } else {
            c.only_ours.entry(f.source).or_default().push(*va);
        }
    }
    c.only_theirs = their_starts.iter().copied().filter(|v| !ours.functions.contains_key(v)).collect();
    for &v in &c.only_theirs {
        let claim = ours.claim(v).map_or(' ', |(ch, _)| ch);
        c.only_theirs_by_claim.entry(claim).or_default().push(v);
    }
    for f in theirs {
        if f.is_start()
            && !f.name.is_empty()
            && let Some(sec) = ours.section_of(f.entry)
        {
            *c.named.entry(sec.to_owned()).or_default() += 1;
            if c.named_examples.len() < 15 && sec != ".text" {
                c.named_examples.push((f.entry, f.name.to_owned()));
            }
        }
    }
    c
}

impl fmt::Display for Comparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "function starts in both: {}", self.both)?;
        writeln!(f, "only ours:")?;
        for (src, v) in &self.only_ours {
            let sample: Vec<String> = v.iter().take(5).map(|a| format!("{a:#x}")).collect();
            writeln!(f, "  {src:?}: {} (e.g. {})", v.len(), sample.join(" "))?;
        }
        let sample: Vec<String> = self.only_theirs.iter().take(8).map(|a| format!("{a:#x}")).collect();
        writeln!(f, "only theirs: {} (e.g. {})", self.only_theirs.len(), sample.join(" "))?;
        for (claim, v) in &self.only_theirs_by_claim {
            let what = match claim {
                'I' => "inside another of our functions",
                'i' => "mid-instruction for us",
                'd' => "data for us",
                '?' => "undecoded for us",
                _ => "other",
            };
            let sample: Vec<String> = v.iter().take(6).map(|a| format!("{a:#x}")).collect();
            writeln!(f, "  {what}: {} (e.g. {})", v.len(), sample.join(" "))?;
        }
        writeln!(f, "our conflicts at their function starts: {}", self.conflicts_at_their_starts)?;
        writeln!(f, "named starts in the index, per section: {:?}", self.named)?;
        for (va, name) in &self.named_examples {
            writeln!(f, "  {va:#010x} {name}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_export() {
        let tsv = "entry\tconfidence\tname\n\
                   00012000\tspeculative\t\n\
                   00012100\tname_only\tlabel\n\
                   0x003f5240\tuser\tD3DDevice_Clear\n";
        let f = parse_zword_tsv(tsv).unwrap();
        assert_eq!(f.len(), 3);
        assert!(f[0].is_start());
        assert!(f[0].name.is_empty());
        assert!(!f[1].is_start());
        assert_eq!(f[2].entry, 0x3f5240);
        assert_eq!(f[2].name, "D3DDevice_Clear");
    }

    #[test]
    fn refuses_wrong_format_or_incomplete_rows() {
        assert!(parse_zword_tsv("entry\tname\n10000\tmain\n").is_err());
        for rows in ["", "???\tuser\tx", "10000\tuser", "10000\tname_only\tx", "1\tuser\tx\n1\tuser\ty"] {
            assert!(parse_zword_tsv(&format!("{ZWORD_HEADER}\n{rows}")).is_err());
        }
    }
}
