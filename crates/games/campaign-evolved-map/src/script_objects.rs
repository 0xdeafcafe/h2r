//! UE5 loader-global script object identities and exact native class paths.
//!
//! The reader consumes the global container's declared loader chunk. It never
//! hashes guessed class names or treats a script hash as a local name index.
//! Format reference: unrealfs `src/zen.rs`, MIT, commit
//! `e4f9b0f44ec1117ed178fb9f972194a6e7fca9f3`
//! (<https://github.com/lmmtrr/unrealfs>). This implementation validates name
//! ranges, full identities, hierarchy links and the complete chunk framing.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::{ChunkKind, Container, ObjectIndex, ObjectRef};

const NULL: u64 = u64::MAX;
const SCRIPT: u64 = 1u64 << 62;
const MASK: u64 = (1u64 << 62) - 1;
const MAX_ITEMS: usize = 1 << 20;
const MAX_BYTES: usize = 128 << 20;

/// A loader-global object row. Every identity retains all 64 serialized bits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptObject {
    /// Full loader-global script identity, including its type bits.
    pub id: u64,
    /// Resolved source FName, including its numbered suffix.
    pub name: String,
    /// Full outer identity, or u64::MAX for a root script package.
    pub outer: u64,
    /// Class identity of a default object, or u64::MAX for an ordinary row.
    pub cdo_class: u64,
}

/// Loader-global objects indexed by the exact identities exports contain.
#[derive(Clone, Debug)]
pub struct ScriptObjects {
    objects: BTreeMap<u64, ScriptObject>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .ok_or("global object range overflow")?;
        let b = self
            .bytes
            .get(self.at..end)
            .ok_or("global object chunk is truncated")?;
        self.at = end;
        Ok(b)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n > MAX_ITEMS {
            return Err("global object count exceeds limit".into());
        }
        Ok(n)
    }
}

fn names(r: &mut Reader<'_>) -> Result<Vec<String>, String> {
    let count = r.count()?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let declared = r.u32()? as usize;
    if declared > MAX_BYTES || r.u64()? != 0xc164_0000 {
        return Err("unsupported loader-global name batch".into());
    }
    r.take(count * 8)?; // serialized name hashes; identities are not inferred from them
    let headers = r.take(count * 2)?;
    let lengths: Vec<_> = headers
        .chunks_exact(2)
        .map(|p| {
            (
                p[0] & 0x80 != 0,
                ((p[0] as usize & 0x7f) << 8) | p[1] as usize,
            )
        })
        .collect();
    let packed = lengths
        .iter()
        .map(|(wide, n)| n * if *wide { 2 } else { 1 })
        .sum::<usize>();
    let base = r.at;
    let mut out = Vec::with_capacity(count);
    for (wide, n) in lengths {
        if wide && packed != declared && (r.at - base) % 2 == 1 {
            r.take(1)?;
        }
        let raw = r.take(n * if wide { 2 } else { 1 })?;
        let name = if wide {
            let words: Vec<_> = raw
                .chunks_exact(2)
                .map(|w| u16::from_le_bytes([w[0], w[1]]))
                .collect();
            String::from_utf16(&words).map_err(|_| "invalid UTF-16 global object name")?
        } else {
            std::str::from_utf8(raw)
                .map_err(|_| "invalid UTF-8 global object name")?
                .to_owned()
        };
        if name.is_empty() || name.contains('\0') {
            return Err("empty or embedded-NUL global object name".into());
        }
        out.push(name);
    }
    if r.at - base != declared {
        return Err("global name byte count disagrees with its batch".into());
    }
    Ok(out)
}

impl ScriptObjects {
    /// Read a global.utoc/global.ucas pair by its declared loader-global chunk.
    pub fn open(global_utoc: &Path) -> Result<Self, String> {
        let mut container = Container::open(global_utoc).map_err(|e| e.to_string())?;
        let chunks: Vec<_> = container
            .toc
            .chunks
            .iter()
            .enumerate()
            .filter(|(_, c)| c.kind == ChunkKind::LoaderGlobal && c.id == 0 && c.index == 0)
            .map(|(i, c)| (i, c.length))
            .collect();
        let [(index, length)] = chunks.as_slice() else {
            return Err("expected one loader-global script object chunk".into());
        };
        if *length > MAX_BYTES as u64 {
            return Err("global script object chunk exceeds byte limit".into());
        }
        let bytes = container.read_chunk(*index).map_err(|e| e.to_string())?;
        Self::read(&bytes)
    }

    /// Read an already decompressed UE5 script object chunk.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("global script object chunk exceeds byte limit".into());
        }
        let mut r = Reader { bytes, at: 0 };
        let names = names(&mut r)?;
        let count = r.count()?;
        if count.checked_mul(32) != Some(bytes.len().saturating_sub(r.at)) {
            return Err("global object row count does not consume its chunk".into());
        }
        let mut objects = BTreeMap::new();
        for _ in 0..count {
            let mapped = r.u32()?;
            let number = r.u32()?;
            if mapped >> 30 != 2 {
                return Err("global object FName does not use the global name map".into());
            }
            let base = names
                .get((mapped & 0x3fff_ffff) as usize)
                .ok_or("global object FName index out of range")?;
            let name = if number == 0 {
                base.clone()
            } else {
                format!("{base}_{}", number - 1)
            };
            let id = r.u64()?;
            let outer = r.u64()?;
            let cdo_class = r.u64()?;
            if id == NULL
                || id >> 62 != 1
                || (outer != NULL && outer >> 62 != 1)
                || (cdo_class != NULL && cdo_class >> 62 != 1)
            {
                return Err("global object row contains a non-script identity".into());
            }
            let row = ScriptObject {
                id,
                name,
                outer,
                cdo_class,
            };
            if objects.insert(id, row).is_some() {
                return Err("duplicate global script object identity".into());
            }
        }
        let result = Self { objects };
        for object in result.objects.values() {
            // Validate every hierarchy, including objects a later import does
            // not request. Missing parents and cycles never become path text.
            result.path(ObjectIndex { raw: object.id })?;
            if object.cdo_class != NULL && !result.objects.contains_key(&object.cdo_class) {
                return Err("global default object's class identity is absent".into());
            }
        }
        Ok(result)
    }

    /// Number of source object rows retained.
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    /// Whether the source contains no script object rows.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// Inspect a source row by its full serialized script identity.
    pub fn get(&self, index: ObjectIndex) -> Result<&ScriptObject, String> {
        if !matches!(index.resolve(), ObjectRef::ScriptImport(_)) {
            return Err("object index is not a script import".into());
        }
        self.objects
            .get(&index.raw)
            .ok_or_else(|| format!("unknown script object identity {:#018x}", index.raw))
    }

    /// Resolve a full script identity to its exact outer-qualified source path.
    pub fn path(&self, index: ObjectIndex) -> Result<String, String> {
        let mut row = self.get(index)?;
        let mut seen = BTreeSet::new();
        let mut parts = Vec::new();
        loop {
            if !seen.insert(row.id) {
                return Err("cycle in global script object outers".into());
            }
            if parts.len() >= 128 {
                return Err("global script object outer depth exceeds limit".into());
            }
            parts.push(row.name.as_str());
            if row.outer == NULL {
                break;
            }
            row = self
                .objects
                .get(&row.outer)
                .ok_or("global script object's outer is absent")?;
        }
        parts.reverse();
        Ok(parts.join("."))
    }

    /// Resolve the explicitly unpacked 62-bit payload returned by
    /// ObjectRef::ScriptImport. Full typed identities use [`Self::path`].
    pub fn path_from_payload(&self, payload: u64) -> Result<String, String> {
        if payload > MASK {
            return Err("script payload contains type bits".into());
        }
        self.path(ObjectIndex {
            raw: SCRIPT | payload,
        })
    }

    /// Resolve an export's native class through the loader's actual script
    /// table. Blueprint-local or package-import classes require package lookup.
    pub fn class_path(&self, class: ObjectIndex) -> Result<String, String> {
        let path = self.path(class)?;
        if !path.starts_with("/Script/") || !path.contains('.') {
            return Err("native class identity does not resolve below a script package".into());
        }
        Ok(path)
    }

    /// Find a full script identity by its outer-qualified path. UE FName
    /// identity permits ASCII case differences, but two matching source rows
    /// are an ambiguity rather than a reason to choose one by table order.
    pub fn index_of(&self, path: &str) -> Result<ObjectIndex, String> {
        let mut found = None;
        for id in self.objects.keys() {
            let index = ObjectIndex { raw: *id };
            if self.path(index)?.eq_ignore_ascii_case(path) {
                if found.replace(index).is_some() {
                    return Err(format!("ambiguous loader-global script path {path:?}"));
                }
            }
        }
        found.ok_or_else(|| format!("unknown loader-global script path {path:?}"))
    }

    /// Resolve the source class of a default object, if the loader declares one.
    pub fn cdo_class(&self, object: ObjectIndex) -> Result<Option<String>, String> {
        let row = self.get(object)?;
        if row.cdo_class == NULL {
            return Ok(None);
        }
        self.class_path(ObjectIndex { raw: row.cdo_class })
            .map(Some)
    }
}

#[cfg(test)]
#[path = "script_objects_tests.rs"]
mod tests;
