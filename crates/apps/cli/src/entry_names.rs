//! Optional function starts shared by the offline image tools. The game
//! and the ordinary lift do not read external files for discovery.
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use xbe::Xbe;

#[derive(Default)]
pub(crate) struct Entries<'a> {
    pub path: Option<&'a Path>,
    pub digest: String,
    pub names: BTreeMap<u32, String>,
}

impl<'a> Entries<'a> {
    pub fn read(x: &Xbe<'_>, path: Option<&'a Path>) -> Result<Self> {
        let digest = format!("{:x}", Sha256::digest(x.data()));
        let names = match path {
            None => BTreeMap::new(),
            Some(file) => {
                let text = fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
                starts(&text, &digest, |a| {
                    x.section_containing(a)
                        .is_some_and(|s| analyze::is_code_section(s) && a - s.va < s.raw_size)
                })?
            }
        };
        Ok(Self { path, digest, names })
    }

    pub fn analyze(&self, x: &Xbe<'_>) -> Result<analyze::Analysis> {
        if self.names.is_empty() {
            return Ok(analyze::analyze(x)?);
        }
        let entries = self.names.keys().copied().collect::<Vec<_>>();
        let a = analyze::analyze_with_entries(x, &entries)?;
        ensure!(a.converged, "function discovery did not converge");
        if let Some(c) = a.conflicts.first() {
            anyhow::bail!("function discovery conflict at {:#x}: {:?}", c.va, c.kind);
        }
        for entry in entries {
            ensure!(
                a.functions.contains_key(&entry) && matches!(a.claim(entry), Some(('I', _))),
                "supplied start {entry:#x} is not an instruction boundary"
            );
        }
        Ok(a)
    }
}

fn starts(text: &str, digest: &str, code: impl Fn(u32) -> bool) -> Result<BTreeMap<u32, String>> {
    let mut lines = text.lines();
    ensure!(
        lines.next().and_then(|line| line.strip_prefix("sha256\t")) == Some(digest),
        "expected a sha256 header matching the XBE"
    );
    let mut names = BTreeMap::new();
    for (i, line) in lines.enumerate() {
        let n = i + 2;
        let (addr, name) = line
            .split_once('\t')
            .with_context(|| format!("expected address and name on line {n}"))?;
        let va = u32::from_str_radix(addr.strip_prefix("0x").unwrap_or(addr), 16)
            .with_context(|| format!("invalid address on line {n}"))?;
        ensure!(code(va), "function {va:#x} on line {n} is outside file-backed code");
        ensure!(
            name.trim() == name && !name.chars().any(char::is_control),
            "invalid name on line {n}"
        );
        ensure!(
            names.insert(va, name.into()).is_none(),
            "duplicate function {va:#x} on line {n}"
        );
    }
    ensure!(!names.is_empty(), "no function starts in the names file");
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_image_bounds_duplicates_and_unnamed_starts() {
        let parse = |s| starts(s, "abc", |a| (0x12000..0x12100).contains(&a));
        let names = parse("sha256\tabc\n12000\tinit\n0x12080\t\n").unwrap();
        assert_eq!(names[&0x12000], "init");
        assert_eq!(names[&0x12080], "");
        for s in [
            "sha256\twrong\n12000\tinit",
            "sha256\tabc\n12100\tinit",
            "sha256\tabc\n12000\tfirst\n12000\tsecond",
            "sha256\tabc\n12000\ttwo\tnames",
        ] {
            assert!(parse(s).is_err());
        }
    }
}
