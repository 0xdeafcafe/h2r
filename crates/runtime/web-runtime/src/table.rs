//! The module table: which lifted function handles which guest address,
//! as the page hands it over after instantiating the lifted module. It is
//! `runtime::H2GenModule`'s rows with each handler named by its index in
//! the shared `__indirect_function_table` (on wasm32 a function pointer is
//! that index), so the page can build it from the lifted module's exports
//! without knowing the runtime's struct layout.
//!
//! ```text
//! header   magic "H2WM", abi_version u32, entry_count u32,
//!          resume_count u32, features u32
//! entries  entry_count x (addr u32, kind u32, function u32)
//! resumes  resume_count x (pc u32, owner u32, start u32)
//! ```
//!
//! Little-endian. `function` is the table index of a handler with the
//! signature in [`crate::abi`]; 0 is the null slot and is refused. Kind 0
//! is a function entry, 1 an interior label of the same handler, as in
//! `h2gen.h`.

pub const MAGIC: [u8; 4] = *b"H2WM";

/// `runtime::generated::FEATURE_DIRECT_CALLS | FEATURE_ENTRY_TABLE |
/// FEATURE_FLAT_RAM`: each needs the extended module layout (pcmap, fixup
/// rows) this format does not carry, so a table asking for one is refused
/// here rather than read past by the runtime.
pub const EXTENDED_FEATURES: u32 = 2 | 8 | 16;

/// One `H2GenEntry` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub addr: u32,
    pub kind: u32,
    pub function: u32,
}

/// One `H2GenResume` row: a return to `pc` resumes `owner` at `start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resume {
    pub pc: u32,
    pub owner: u32,
    pub start: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleTable {
    pub abi_version: u32,
    pub features: u32,
    pub entries: Vec<Entry>,
    pub resumes: Vec<Resume>,
}

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes(w.try_into().expect("four bytes")))
}

impl ModuleTable {
    /// The table in `bytes`. The runtime checks the rest (duplicates,
    /// owners, the ABI version) when the module registers.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 20 || bytes[..4] != MAGIC {
            return Err("module table: no H2WM header".into());
        }
        let mut head = words(&bytes[4..20]);
        let mut next = || head.next().expect("header word");
        let (abi_version, entry_count, resume_count, features) = (next(), next(), next(), next());
        if features & EXTENDED_FEATURES != 0 {
            return Err(format!(
                "module table: features {features:#x} need the extended module layout (pcmap, fixups), which a web module table does not carry"
            ));
        }
        let want = 20u64 + 12 * (u64::from(entry_count) + u64::from(resume_count));
        if bytes.len() as u64 != want {
            return Err(format!(
                "module table: {} bytes, {entry_count} entries and {resume_count} resumes need {want}",
                bytes.len()
            ));
        }
        let split = 20 + 12 * entry_count as usize;
        let rows = |b: &[u8]| -> Vec<[u32; 3]> {
            b.chunks_exact(12)
                .map(|r| {
                    let mut w = words(r);
                    [w.next().unwrap(), w.next().unwrap(), w.next().unwrap()]
                })
                .collect()
        };
        let mut entries = Vec::with_capacity(entry_count as usize);
        for (i, [addr, kind, function]) in rows(&bytes[20..split]).into_iter().enumerate() {
            if function == 0 {
                return Err(format!("module table: entry {i} ({addr:#010x}) has no function"));
            }
            if kind > 1 {
                return Err(format!("module table: entry {i} ({addr:#010x}) has kind {kind}"));
            }
            entries.push(Entry { addr, kind, function });
        }
        let resumes = rows(&bytes[split..])
            .into_iter()
            .map(|[pc, owner, start]| Resume { pc, owner, start })
            .collect();
        Ok(Self {
            abi_version,
            features,
            entries,
            resumes,
        })
    }

    /// The bytes [`ModuleTable::parse`] reads: for tests and tools that
    /// write a table.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for w in [
            self.abi_version,
            self.entries.len() as u32,
            self.resumes.len() as u32,
            self.features,
        ] {
            out.extend_from_slice(&w.to_le_bytes());
        }
        for e in &self.entries {
            for w in [e.addr, e.kind, e.function] {
                out.extend_from_slice(&w.to_le_bytes());
            }
        }
        for r in &self.resumes {
            for w in [r.pc, r.owner, r.start] {
                out.extend_from_slice(&w.to_le_bytes());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ModuleTable {
        ModuleTable {
            abi_version: 2,
            features: 1,
            entries: vec![
                Entry { addr: 0x11000, kind: 0, function: 5 },
                Entry { addr: 0x11020, kind: 1, function: 5 },
            ],
            resumes: vec![Resume { pc: 0x11008, owner: 0x11000, start: 0x11008 }],
        }
    }

    #[test]
    fn a_table_round_trips() {
        let t = sample();
        assert_eq!(ModuleTable::parse(&t.encode()).unwrap(), t);
    }

    #[test]
    fn malformed_tables_are_refused() {
        let good = sample().encode();
        assert!(ModuleTable::parse(&good[..good.len() - 1]).is_err());
        let mut longer = good.clone();
        longer.extend_from_slice(&[0; 12]);
        assert!(ModuleTable::parse(&longer).is_err());
        assert!(ModuleTable::parse(b"H2WM").is_err());
        let mut null = sample();
        null.entries[0].function = 0;
        assert!(ModuleTable::parse(&null.encode()).is_err());
        let mut kind = sample();
        kind.entries[1].kind = 2;
        assert!(ModuleTable::parse(&kind.encode()).is_err());
        let mut flat = sample();
        flat.features |= 8;
        assert!(ModuleTable::parse(&flat.encode()).is_err());
    }
}
