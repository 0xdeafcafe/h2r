//! Offline UE5 packed UHT reflection records from PE data sections.
//!
//! Format reference: Marauder, MIT, Anastasios Antoniadis, commit
//! `58b385b63bd76f8353fa5aa28ac23e33635db2f0`, `engine/layouts.py` and
//! `engine/scan.py` (<https://github.com/anantoni/marauder>).
//! This reader does not load or execute the image. Constructor identities are
//! joined through validated registration records or one exact bounded native
//! singleton-getter instruction pattern referencing a validated parameter record.
//! Unresolved constructors and parent classes remain explicit; they are not
//! silently labelled as an empty schema.

use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

/// A generated property, with nested container types reconstructed.
#[derive(Clone, Debug, Serialize)]
pub struct Property {
    /// Generated reflected name, preserving source spelling.
    pub name: String,
    /// UE EPropertyGenFlags low six bits, not a canonical serialization enum.
    pub kind: u8,
    /// Number of fixed array slots occupied in the unversioned schema.
    pub array_dim: u16,
    /// Native memory offset, not a cooked byte offset.
    pub offset: u16,
    /// Original UE property flags.
    pub flags: u64,
    /// Type identity resolved by validated registration or parameter linkage.
    pub type_name: Option<String>,
    /// Original constructor address, retained when naming is unsupported.
    pub type_constructor: u64,
    /// Container child types, in key/value order for maps.
    pub children: Vec<Property>,
}

/// One declared class or script struct. Properties are in source declaration
/// order, before its inherited fields; array dimensions occupy separate slots.
#[derive(Clone, Debug, Serialize)]
pub struct Record {
    /// Native reflected name without class U/A/I prefix.
    pub name: String,
    /// Record family, `class` or `struct`.
    pub kind: &'static str,
    /// The resolved superclass or super-struct identity.
    pub parent: Option<String>,
    /// Original parent constructor, retained for incomplete inheritance.
    pub parent_constructor: u64,
    /// Own reflected fields in source order, excluding inherited slots.
    pub properties: Vec<Property>,
}

/// Recovered records; constructor identities without a validated name remain
/// listed on each property/record for a caller to reject or resolve separately.
#[derive(Clone, Debug, Serialize)]
pub struct Reflection {
    /// Unambiguous named records from the selected packed layout.
    pub records: BTreeMap<String, Record>,
    /// Number of unique validated registration function identities.
    pub registrations: usize,
}

#[derive(Clone)]
struct Section {
    start: u64,
    virtual_size: u64,
    bytes: Vec<u8>,
}
struct Image {
    data: Vec<Section>,
    code: (u64, u64),
    code_raw: u64,
    code_raw_size: u64,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    Ok(u16::from_le_bytes(
        b.get(at..at + 2)
            .ok_or("truncated PE word")?
            .try_into()
            .unwrap(),
    ))
}
fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(
        b.get(at..at + 4)
            .ok_or("truncated PE word")?
            .try_into()
            .unwrap(),
    ))
}
fn u64_at(b: &[u8], at: usize) -> Result<u64, String> {
    Ok(u64::from_le_bytes(
        b.get(at..at + 8)
            .ok_or("truncated PE word")?
            .try_into()
            .unwrap(),
    ))
}

impl Image {
    fn open(path: &Path) -> Result<Self, String> {
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        let file_size = f.metadata().map_err(|e| e.to_string())?.len();
        let mut dos = [0; 64];
        f.read_exact(&mut dos).map_err(|e| e.to_string())?;
        if &dos[..2] != b"MZ" {
            return Err("not a PE executable".into());
        }
        let pe = u32_at(&dos, 60)? as u64;
        if pe > 1 << 20 {
            return Err("PE header exceeds limit".into());
        }
        f.seek(SeekFrom::Start(pe)).map_err(|e| e.to_string())?;
        let mut coff = [0; 24];
        f.read_exact(&mut coff).map_err(|e| e.to_string())?;
        if &coff[..4] != b"PE\0\0" || u16_at(&coff, 4)? != 0x8664 {
            return Err("not an x64 PE image".into());
        }
        let n = u16_at(&coff, 6)? as usize;
        let opt = u16_at(&coff, 20)? as usize;
        if n == 0 || n > 128 || !(32..=4096).contains(&opt) {
            return Err("PE header counts exceed limits".into());
        }
        let mut optional = vec![0; opt];
        f.read_exact(&mut optional).map_err(|e| e.to_string())?;
        if u16_at(&optional, 0)? != 0x20b {
            return Err("not PE32+".into());
        }
        let base = u64_at(&optional, 24)?;
        let mut table = vec![0; n * 40];
        f.read_exact(&mut table).map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        let mut code = None;
        let mut code_raw = 0;
        let mut code_raw_size = 0;
        let mut total = 0usize;
        for row in table.chunks_exact(40) {
            let end = row[..8].iter().position(|v| *v == 0).unwrap_or(8);
            let name = &row[..end];
            let virtual_size = u32_at(row, 8)? as u64;
            let start = base
                .checked_add(u32_at(row, 12)? as u64)
                .ok_or("PE address overflow")?;
            let raw = u32_at(row, 20)? as u64;
            let size = u32_at(row, 16)? as u64;
            if name == b".text" {
                code = Some((
                    start,
                    start
                        .checked_add(virtual_size)
                        .ok_or("PE code range overflow")?,
                ));
                code_raw = raw;
                code_raw_size = size.min(virtual_size);
            }
            if name != b".rdata" && name != b".data" {
                continue;
            }
            let size = size.min(virtual_size);
            if size > 512 << 20 || raw.checked_add(size).is_none_or(|end| end > file_size) {
                return Err("PE data section exceeds file or budget".into());
            }
            total = total
                .checked_add(size as usize)
                .ok_or("PE data size overflow")?;
            if total > 768 << 20 {
                return Err("PE data budget exceeded".into());
            }
            let mut bytes = vec![0; size as usize];
            f.seek(SeekFrom::Start(raw)).map_err(|e| e.to_string())?;
            f.read_exact(&mut bytes).map_err(|e| e.to_string())?;
            data.push(Section {
                start,
                virtual_size,
                bytes,
            });
        }
        Ok(Self {
            data,
            code: code.ok_or("PE has no code section")?,
            code_raw,
            code_raw_size,
        })
    }
    fn bytes(&self, va: u64, n: usize) -> Option<&[u8]> {
        self.data.iter().find_map(|s| {
            let at = usize::try_from(va.checked_sub(s.start)?).ok()?;
            s.bytes.get(at..at.checked_add(n)?)
        })
    }
    fn q(&self, va: u64) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes(va, 8)?.try_into().ok()?))
    }
    fn u(&self, va: u64) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(va, 4)?.try_into().ok()?))
    }
    fn h(&self, va: u64) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(va, 2)?.try_into().ok()?))
    }
    fn code(&self, va: u64) -> bool {
        self.code.0 <= va && va < self.code.1
    }
    fn data(&self, va: u64) -> bool {
        self.data
            .iter()
            .any(|s| va >= s.start && va - s.start < s.virtual_size)
    }
    fn code_or_zero(&self, va: u64) -> bool {
        va == 0 || self.code(va)
    }
    fn ident(&self, va: u64, wide: bool) -> Option<String> {
        let mut out = String::new();
        for i in 0..256 {
            let c = if wide {
                self.h(va.checked_add(i * 2)?)?
            } else {
                *self.bytes(va.checked_add(i)?, 1)?.first()? as u16
            };
            if c == 0 {
                return (!out.is_empty()).then_some(out);
            }
            let c = char::from_u32(c as u32)?;
            if !c.is_ascii_alphanumeric() && c != '_' && (wide || !matches!(c, ' ' | ':' | '-')) {
                return None;
            }
            out.push(c);
        }
        None
    }
    fn array(&self, va: u64, n: usize) -> Option<Vec<u64>> {
        if n == 0 {
            return (va == 0).then(Vec::new);
        }
        if n > 4096 || va % 8 != 0 {
            return None;
        }
        let b = self.bytes(va, n.checked_mul(8)?)?;
        let values: Vec<_> = b
            .chunks_exact(8)
            .map(|w| u64::from_le_bytes(w.try_into().unwrap()))
            .collect();
        values.iter().all(|v| self.data(*v)).then_some(values)
    }
    fn prop(&self, va: u64) -> Option<Property> {
        if va % 8 != 0 {
            return None;
        }
        let name = self.ident(self.q(va)?, false)?;
        let rep = self.q(va + 8)?;
        if rep != 0 && self.ident(rep, false).is_none() {
            return None;
        }
        let g = self.u(va + 0x18)?;
        if g & 0xffffff00 != 0 {
            return None;
        }
        let kind = (g & 0x3f) as u8;
        if !matches!(kind,0..=7|0xa..=0x21|0x23..=0x24) {
            return None;
        }
        if !self.code_or_zero(self.q(va + 0x20)?) || !self.code_or_zero(self.q(va + 0x28)?) {
            return None;
        }
        let array_dim = self.h(va + 0x30)?;
        if array_dim == 0 || array_dim > 4096 {
            return None;
        }
        let offset = self.h(va + 0x32)?;
        let type_constructor = if matches!(kind,0|0xd..=0x13|0x19..=0x1c|0x1e) {
            let c = self.q(va + 0x38)?;
            if kind != 0 && !self.code(c) {
                return None;
            }
            if self.code(c) { c } else { 0 }
        } else {
            0
        };
        Some(Property {
            name,
            kind,
            array_dim,
            offset,
            flags: self.q(va + 0x10)?,
            type_name: None,
            type_constructor,
            children: Vec::new(),
        })
    }
    fn properties(&self, va: u64, n: usize) -> Option<Vec<Property>> {
        let array = self.array(va, n)?;
        let mut flat: Vec<_> = array
            .into_iter()
            .map(|v| self.prop(v))
            .collect::<Option<_>>()?;
        fn take(flat: &mut Vec<Property>, depth: usize) -> Option<Property> {
            if depth > 32 {
                return None;
            }
            let mut p = flat.pop()?;
            let count = match p.kind {
                0x16 | 0x18 | 0x1e | 0x21 => 1,
                0x17 => 2,
                _ => 0,
            };
            for _ in 0..count {
                p.children.push(take(flat, depth + 1)?);
            }
            Some(p)
        }
        let mut tree = Vec::new();
        while !flat.is_empty() {
            tree.push(take(&mut flat, 0)?);
        }
        tree.reverse();
        Some(tree)
    }
}

/// A complete 47-byte UHT singleton getter. The three references to its
/// singleton must agree, its conditional branch must skip construction, and
/// its second construction argument must point at a previously validated
/// named parameter record. An arbitrary LEA or byte-pattern inside a larger
/// function is not accepted. No instruction or target is executed.
fn getter_record(path: &Path, image: &Image, va: u64) -> Option<u64> {
    let offset = va.checked_sub(image.code.0)?;
    if offset.checked_add(47)? > image.code_raw_size {
        return None;
    }
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(image.code_raw.checked_add(offset)?))
        .ok()?;
    let mut b = [0u8; 47];
    file.read_exact(&mut b).ok()?;
    getter_record_bytes(&b, image, va)
}

fn getter_record_bytes(b: &[u8; 47], image: &Image, va: u64) -> Option<u64> {
    for (at, want) in [
        (0, &[0x48, 0x83, 0xec, 0x28][..]),
        (4, &[0x48, 0x8b, 0x05]),
        (11, &[0x48, 0x85, 0xc0, 0x75, 0x1a]),
        (16, &[0x48, 0x8d, 0x15]),
        (23, &[0x48, 0x8d, 0x0d]),
        (30, &[0xe8]),
        (35, &[0x48, 0x8b, 0x05]),
        (42, &[0x48, 0x83, 0xc4, 0x28, 0xc3]),
    ] {
        if b.get(at..at + want.len())? != want {
            return None;
        }
    }
    let target = |at: usize, end: u64| -> Option<u64> {
        let displacement = i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as i128;
        u64::try_from(va as i128 + end as i128 + displacement).ok()
    };
    let slot = target(7, 11)?;
    if !image.data(slot)
        || target(26, 30)? != slot
        || target(38, 42)? != slot
        || !image.code(target(31, 35)?)
    {
        return None;
    }
    let record = target(19, 23)?;
    image.data(record).then_some(record)
}

struct Raw {
    va: u64,
    kind: &'static str,
    name: Option<String>,
    identity: u64,
    parent: u64,
    properties: Vec<Property>,
}

/// Recover UE5.3–5.7 packed records with source identities. Different UHT
/// generations are explicitly unsupported instead of guessed from a version string.
pub fn recover(path: &Path) -> Result<Reflection, String> {
    let image = Image::open(path)?;
    let mut registrations = BTreeMap::new();
    let mut raw = Vec::new();
    for section in &image.data {
        for at in (0..section.bytes.len().saturating_sub(80)).step_by(8) {
            let va = section.start + at as u64;
            let Some(a) = image.q(va) else { continue };
            if !image.code(a) {
                continue;
            }
            let Some(b) = image.q(va + 8) else { continue };
            let Some(c) = image.q(va + 16) else { continue };
            let Some(d) = image.q(va + 24) else { continue };
            if image.code_or_zero(b) && image.data(c) && image.data(d) {
                if let Some(name) = image.ident(c, true) {
                    registrations.insert(a, name.clone());
                    if b != 0 {
                        registrations.insert(b, name);
                    }
                }
            }
            // FStructParams, packed UE5 form.
            if image.code_or_zero(b) && image.code_or_zero(c) {
                if let Some(name) = image.ident(d, false) {
                    let Some(n) = image.h(va + 0x28) else {
                        continue;
                    };
                    let Some(size) = image.h(va + 0x2a) else {
                        continue;
                    };
                    let Some(align) = image.bytes(va + 0x2c, 1).and_then(|b| b.first()).copied()
                    else {
                        continue;
                    };
                    if size > 0
                        && matches!(align, 1 | 2 | 4 | 8 | 16 | 32 | 64)
                        && size % u16::from(align) == 0
                    {
                        if let Some(properties) =
                            image.properties(image.q(va + 0x20).unwrap_or(0), n as usize)
                        {
                            raw.push(Raw {
                                va,
                                kind: "struct",
                                name: Some(name),
                                identity: c,
                                parent: b,
                                properties,
                            });
                        }
                    }
                }
            }
            // FClassParams, packed 4/11/11/6 count fields.
            if (b == 0 || image.ident(b, false).is_some()) && image.data(c) && image.data(d) {
                let Some(counts) = image.u(va + 0x38) else {
                    continue;
                };
                let nd = (counts & 15) as usize;
                let nf = ((counts >> 4) & 0x7ff) as usize;
                let np = ((counts >> 15) & 0x7ff) as usize;
                let ni = (counts >> 26) as usize;
                if nd == 0 || nd >= 16 || np >= 4096 || nf >= 4096 || ni >= 64 {
                    continue;
                }
                let Some(depbytes) = image.bytes(d, nd * 8) else {
                    continue;
                };
                let deps: Vec<_> = depbytes
                    .chunks_exact(8)
                    .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
                    .collect();
                if deps.iter().any(|v| !image.code(*v)) {
                    continue;
                }
                let Some(funcs) = image.q(va + 0x20) else {
                    continue;
                };
                let Some(ifaces) = image.q(va + 0x30) else {
                    continue;
                };
                if (nf == 0) != (funcs == 0)
                    || (ni == 0) != (ifaces == 0)
                    || (ni > 0 && !image.data(ifaces))
                {
                    continue;
                }
                if nf > 0 && image.bytes(funcs, nf * 16).is_none() {
                    continue;
                }
                let Some(properties) = image.properties(image.q(va + 0x28).unwrap_or(0), np) else {
                    continue;
                };
                raw.push(Raw {
                    va,
                    kind: "class",
                    name: None,
                    identity: a,
                    parent: deps[0],
                    properties,
                });
            }
        }
    }
    let count = registrations.len();
    // Struct registration names are F-prefixed or unprefixed; class names
    // carry U/A/I. Resolve struct operations identities before class stripping.
    let mut identities = BTreeMap::new();
    for record in &mut raw {
        if record.kind == "class" {
            record.name = registrations
                .get(&record.identity)
                .and_then(|n| n.strip_prefix(['U', 'A', 'I']))
                .map(str::to_owned);
        }
        if let Some(name) = &record.name {
            if record.identity != 0 {
                identities.insert(record.identity, name.clone());
            }
        }
    }
    for (ctor, name) in &registrations {
        if let Some(record) = raw.iter().find(|r| {
            r.name.as_ref().is_some_and(|n| {
                n == name || name.strip_prefix(['U', 'A', 'I']) == Some(n.as_str())
            })
        }) {
            if let Some(name) = &record.name {
                identities.insert(*ctor, name.clone());
            }
        }
    }
    // UHT's Z_Construct_* functions differ from registration StaticStruct /
    // operations functions. Resolve only exact singleton getters pointing at
    // a record already validated above; unknown function shapes stay unnamed.
    let parameters: BTreeMap<_, _> = raw
        .iter()
        .filter_map(|r| r.name.as_ref().map(|name| (r.va, name.clone())))
        .collect();
    fn constructors(p: &Property, out: &mut BTreeSet<u64>) {
        if p.type_constructor != 0 {
            out.insert(p.type_constructor);
        }
        for child in &p.children {
            constructors(child, out);
        }
    }
    let mut pending = BTreeSet::new();
    for r in &raw {
        if r.parent != 0 {
            pending.insert(r.parent);
        }
        for p in &r.properties {
            constructors(p, &mut pending);
        }
    }
    for constructor in pending {
        if identities.contains_key(&constructor) {
            continue;
        }
        if let Some(record) = getter_record(path, &image, constructor) {
            if let Some(name) = parameters.get(&record) {
                identities.insert(constructor, name.clone());
            }
        }
    }
    fn resolve(p: &mut Property, identities: &BTreeMap<u64, String>) {
        p.type_name = identities.get(&p.type_constructor).cloned();
        for c in &mut p.children {
            resolve(c, identities);
        }
    }
    let mut records = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for mut r in raw {
        let Some(name) = r.name else { continue };
        for p in &mut r.properties {
            resolve(p, &identities);
        }
        let record = Record {
            name: name.clone(),
            kind: r.kind,
            parent: identities.get(&r.parent).cloned(),
            parent_constructor: r.parent,
            properties: r.properties,
        };
        if records.insert(name.clone(), record).is_some() {
            ambiguous.insert(name);
        }
        let _ = r.va;
    }
    for name in ambiguous {
        records.remove(&name);
    }
    if records.is_empty() {
        return Err("no unambiguous supported UE5 packed reflection records".into());
    }
    Ok(Reflection {
        records,
        registrations: count,
    })
}

impl Reflection {
    /// Validated declaration slots through all resolved parents, plus the
    /// opaque identity of an unresolved tail. This prefix is useful when a
    /// selected source field lies before missing intrinsic metadata; callers
    /// must refuse any selected index beyond it.
    pub fn fields_prefix(&self, name: &str) -> Result<(Vec<&Property>, Option<u64>), String> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        let mut name = Some(name);
        while let Some(current) = name {
            if !seen.insert(current.to_owned()) {
                return Err("reflection inheritance cycle".into());
            }
            let r = self
                .records
                .get(current)
                .ok_or_else(|| format!("missing reflection schema {current:?}"))?;
            for p in &r.properties {
                for _ in 0..p.array_dim {
                    out.push(p);
                }
            }
            if r.parent_constructor != 0 && r.parent.is_none() {
                return Ok((out, Some(r.parent_constructor)));
            }
            name = r.parent.as_deref();
        }
        Ok((out, None))
    }

    /// Flatten declared property slots followed by the super's slots, as UE's
    /// unversioned schema enumerates them. Missing inheritance is an error.
    pub fn fields(&self, name: &str) -> Result<Vec<&Property>, String> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        let mut name = Some(name);
        while let Some(current) = name {
            if !seen.insert(current.to_owned()) {
                return Err("reflection inheritance cycle".into());
            }
            let r = self
                .records
                .get(current)
                .ok_or_else(|| format!("missing reflection schema {current:?}"))?;
            for p in &r.properties {
                for _ in 0..p.array_dim {
                    out.push(p);
                }
            }
            if r.parent_constructor != 0 && r.parent.is_none() {
                return Err(format!(
                    "unresolved parent of {current:?}: {:#x}",
                    r.parent_constructor
                ));
            }
            name = r.parent.as_deref();
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn singleton_alias_requires_complete_getter_and_matching_slot_references() {
        let image = Image {
            data: vec![Section {
                start: 0x3000,
                virtual_size: 128,
                bytes: vec![0; 128],
            }],
            code: (0x1000, 0x2000),
            code_raw: 0,
            code_raw_size: 0,
        };
        let mut b = [0u8; 47];
        for (at, want) in [
            (0, &[0x48, 0x83, 0xec, 0x28][..]),
            (4, &[0x48, 0x8b, 0x05]),
            (11, &[0x48, 0x85, 0xc0, 0x75, 0x1a]),
            (16, &[0x48, 0x8d, 0x15]),
            (23, &[0x48, 0x8d, 0x0d]),
            (30, &[0xe8]),
            (35, &[0x48, 0x8b, 0x05]),
            (42, &[0x48, 0x83, 0xc4, 0x28, 0xc3]),
        ] {
            b[at..at + want.len()].copy_from_slice(want);
        }
        for (at, end, target) in [
            (7usize, 11i32, 0x3000i32),
            (19, 23, 0x3040),
            (26, 30, 0x3000),
            (31, 35, 0x1100),
            (38, 42, 0x3000),
        ] {
            b[at..at + 4].copy_from_slice(&(target - 0x1000 - end).to_le_bytes());
        }
        assert_eq!(getter_record_bytes(&b, &image, 0x1000), Some(0x3040));
        b[15] = 0x19;
        assert!(getter_record_bytes(&b, &image, 0x1000).is_none());
        b[15] = 0x1a;
        b[38] ^= 1;
        assert!(getter_record_bytes(&b, &image, 0x1000).is_none());
    }

    #[test]
    fn reconstructs_generated_container_properties_and_checks_pointers() {
        let mut bytes = vec![0u8; 1024];
        let q = |bytes: &mut [u8], at: usize, value: u64| {
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes())
        };
        // UHT's array contains the inner property immediately before its owner.
        q(&mut bytes, 0x40, 0x20c0);
        q(&mut bytes, 0x48, 0x2080);
        for (at, name, kind) in [(0x80usize, 0x2200u64, 0x16u8), (0xc0, 0x2210, 0x12)] {
            q(&mut bytes, at, name);
            bytes[at + 0x18] = kind;
            bytes[at + 0x30..at + 0x32].copy_from_slice(&1u16.to_le_bytes());
        }
        q(&mut bytes, 0xc0 + 0x38, 0x1010);
        bytes[0x200..0x207].copy_from_slice(b"Meshes\0");
        bytes[0x210..0x21d].copy_from_slice(b"Meshes_Inner\0");
        let mut image = Image {
            data: vec![Section {
                start: 0x2000,
                virtual_size: 1024,
                bytes,
            }],
            code: (0x1000, 0x2000),
            code_raw: 0,
            code_raw_size: 0,
        };
        let properties = image.properties(0x2040, 2).unwrap();
        assert_eq!(properties.len(), 1);
        assert_eq!(properties[0].name, "Meshes");
        assert_eq!(properties[0].kind, 0x16);
        assert_eq!(properties[0].children[0].kind, 0x12);
        assert_eq!(properties[0].children[0].type_constructor, 0x1010);
        assert!(image.properties(0x2040, 4097).is_none());
        image.data[0].bytes[0xc0 + 0x18] = 9;
        assert!(image.properties(0x2040, 2).is_none());
    }

    #[test]
    fn inherited_slots_follow_declared_slots_and_missing_parent_refuses() {
        let p = Property {
            name: "own".into(),
            kind: 3,
            array_dim: 2,
            offset: 0,
            flags: 0,
            type_name: None,
            type_constructor: 0,
            children: vec![],
        };
        let mut r = Reflection {
            records: BTreeMap::new(),
            registrations: 0,
        };
        r.records.insert(
            "Child".into(),
            Record {
                name: "Child".into(),
                kind: "class",
                parent: Some("Base".into()),
                parent_constructor: 1,
                properties: vec![p.clone()],
            },
        );
        assert!(r.fields("Child").is_err());
        r.records.insert(
            "Base".into(),
            Record {
                name: "Base".into(),
                kind: "class",
                parent: None,
                parent_constructor: 0,
                properties: vec![Property {
                    name: "base".into(),
                    array_dim: 1,
                    ..p
                }],
            },
        );
        assert_eq!(
            r.fields("Child")
                .unwrap()
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["own", "own", "base"]
        );
    }
    #[test]
    fn installed_image_recovers_component_and_material_property_names() {
        let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_EXE") else {
            return;
        };
        let reflection = recover(Path::new(&path)).unwrap();
        for name in [
            "BlamMeshSynchronizationComponent",
            "MaterialInstanceConstant",
            "MaterialInstance",
            "MaterialInterface",
        ] {
            let r = reflection
                .records
                .get(name)
                .unwrap_or_else(|| panic!("missing {name}"));
            assert!(!r.properties.is_empty(), "empty {name}");
        }
        let base = &reflection.records["BlamMeshSynchronizationComponentBase"];
        let runtime = base
            .properties
            .iter()
            .find(|p| p.name == "RuntimeRegions")
            .unwrap();
        assert_eq!(
            runtime.children[1].type_name.as_deref(),
            Some("BlamMeshSynchronizationRuntimeRegion")
        );
        if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_REFLECTION_OUT") {
            std::fs::write(path, serde_json::to_vec_pretty(&reflection).unwrap()).unwrap();
        }
    }
}
