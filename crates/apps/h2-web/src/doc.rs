//! The web editor's document (docs/apps/studio-web/web-editor.md): one map's tags,
//! its ordinary metadata held in memory, the field edits as a byte overlay
//! on it, and their undo stack. Nothing here touches the browser, so the
//! host tests cover it.
//!
//! It is the subset of Studio's tag document
//! (`crates/apps/studio/src/app/tag_doc.rs`, `TagDoc`) the browser needs
//! first: fixed-length writes in the ordinary metadata, saved through the
//! lossless `MapEditor` (`MapEditor::patch_metadata`). Blocks do not grow,
//! strings are not added, and BSP regions are read only.

use map::{FourCC, Map, TagId};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, Write};
use std::sync::Arc;
use tags::registry::{Layout, Registry};

/// Why the scenario tag is shown and not written.
pub const SCENARIO_OWNED: &str =
    "the scenario's bytes belong to the Scenario tool, which the web editor does not have yet";
/// Why a tag has no fields here.
pub const NO_DATA: &str = "no data in this map: the tag lives in a shared map";
pub const NO_LAYOUT: &str = "no layout for this group in the registry";
pub const TOO_SHORT: &str = "shorter than its group's root layout";
/// Why a structure BSP or lightmap tag is shown and not written.
pub const BSP_REGION: &str = "the tag lives in a structure BSP region, which the web editor reads only";

/// What may be done with a tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// Fields shown and written.
    Edit,
    /// Fields shown, not written: why.
    Read(&'static str),
    /// Nothing to show: why.
    None(&'static str),
}

/// One tag of the open map.
#[derive(Clone, Debug)]
pub struct TagEntry {
    pub id: TagId,
    pub group: FourCC,
    /// Its path, or `#<index>` when the map has none.
    pub name: String,
    /// Payload virtual address and size (zero without data).
    pub address: u32,
    pub size: u32,
    pub access: Access,
}

/// One undo step: the bytes at `address` before and after.
#[derive(Clone, Debug)]
struct Step {
    address: u32,
    before: Vec<u8>,
    after: Vec<u8>,
    label: String,
}

/// The open map.
pub struct WebDoc {
    registry: &'static Registry,
    pub name: String,
    pub scenario_path: String,
    tags: Vec<TagEntry>,
    by_id: HashMap<TagId, usize>,
    /// Each group's parent and grandparent, from the map's group table.
    parents: HashMap<FourCC, [Option<FourCC>; 2]>,
    strings: Vec<Option<String>>,
    /// Value of each string the map has, by its text.
    string_ids: HashMap<String, u32>,
    /// Virtual address of `meta[0]`.
    base: u32,
    /// The source's ordinary metadata.
    meta: Arc<Vec<u8>>,
    /// Edited bytes by address, only where they differ from `meta`.
    overlay: BTreeMap<u32, u8>,
    /// The scenario's payload range, which is not written.
    scenario: Option<(u32, u32)>,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

fn u32_at(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

impl WebDoc {
    /// Read `map`'s tags and ordinary metadata through `registry`.
    pub fn load<R: Read + Seek>(map: &mut Map<R>, registry: &'static Registry) -> map::Result<Self> {
        let space = map.metadata_space();
        let meta = match space {
            Some(s) => map.read_file_range(s.file_offset, u64::from(s.size))?,
            None => Vec::new(),
        };
        let scenario = map
            .scenario()
            .and_then(|t| t.location)
            .map(|l| (l.address, l.address.saturating_add(l.size)));
        let mut tags = Vec::new();
        for t in map.tags() {
            let (address, size, access) = match t.location {
                None => (0, 0, Access::None(NO_DATA)),
                Some(l) if l.size == 0 => (l.address, 0, Access::None(NO_DATA)),
                Some(l) if Some(l.space) != space => (l.address, l.size, Access::None(BSP_REGION)),
                Some(l) if t.group.0 == *b"scnr" => (l.address, l.size, Access::Read(SCENARIO_OWNED)),
                Some(l) => {
                    let access = match registry.group(t.group) {
                        None => Access::Read(NO_LAYOUT),
                        Some(r) if l.size < r.size => Access::Read(TOO_SHORT),
                        _ => Access::Edit,
                    };
                    (l.address, l.size, access)
                }
            };
            tags.push(TagEntry {
                id: t.id,
                group: t.group,
                name: t.name.clone().unwrap_or_else(|| format!("#{}", t.id.index())),
                address,
                size,
                access,
            });
        }
        let by_id = tags.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let parents = map.groups().iter().map(|g| (g.class, [g.parent, g.grandparent])).collect();
        let strings = map.strings().to_vec();
        let string_ids = strings
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let s = s.as_ref()?;
                let len = u32::try_from(s.len()).ok().filter(|l| *l < 256)?;
                Some((s.clone(), i as u32 | len << 24))
            })
            .collect();
        let h = map.header();
        Ok(Self {
            registry,
            name: h.name.clone(),
            scenario_path: h.scenario_path.clone(),
            tags,
            by_id,
            parents,
            strings,
            string_ids,
            base: space.map_or(0, |s| s.virtual_base),
            meta: Arc::new(meta),
            overlay: BTreeMap::new(),
            scenario,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    pub fn tags(&self) -> &[TagEntry] {
        &self.tags
    }

    pub fn tag(&self, id: TagId) -> Option<&TagEntry> {
        self.tags.get(*self.by_id.get(&id)?)
    }

    /// The root layout of a tag's group, when the tag has fields here.
    pub fn layout(&self, id: TagId) -> Option<&Arc<Layout>> {
        let t = self.tag(id)?;
        if matches!(t.access, Access::None(_)) {
            return None;
        }
        self.registry.group(t.group).filter(|l| l.size <= t.size)
    }

    /// A tag by `0x<datum>`, `group:name`, or a name alone when one tag has it.
    pub fn find(&self, text: &str) -> Option<TagId> {
        if let Some(hex) = text.strip_prefix("0x")
            && let Ok(v) = u32::from_str_radix(hex, 16)
        {
            return self.tag(TagId(v)).map(|t| t.id);
        }
        if let Some((g, name)) = text.split_once(':')
            && let Some(t) = self
                .tags
                .iter()
                .find(|t| tags::defs::fourcc_text(t.group) == g && t.name == name)
        {
            return Some(t.id);
        }
        let mut named = self.tags.iter().filter(|t| t.name == text);
        match (named.next(), named.next()) {
            (Some(t), None) => Some(t.id),
            _ => None,
        }
    }

    /// The source's bytes at `address`, when they lie in the metadata.
    fn source(&self, address: u32, len: u32) -> Option<&[u8]> {
        let lo = address.checked_sub(self.base)? as usize;
        let hi = lo.checked_add(len as usize)?;
        self.meta.get(lo..hi)
    }

    /// The bytes at `address` with the edits applied.
    pub fn read(&self, address: u32, len: u32) -> Option<Vec<u8>> {
        let mut out = self.source(address, len)?.to_vec();
        for (&a, &b) in self.overlay.range(address..address.saturating_add(len)) {
            out[(a - address) as usize] = b;
        }
        Some(out)
    }

    /// The source's bytes at `address`, as the file has them.
    pub fn read_source(&self, address: u32, len: u32) -> Option<Vec<u8>> {
        self.source(address, len).map(<[u8]>::to_vec)
    }

    /// A block or data reference's `(count, address)` at `pair`.
    pub fn pair(&self, pair: u32) -> Option<(u32, u32)> {
        let b = self.read(pair, 8)?;
        Some((u32_at(&b), u32_at(&b[4..])))
    }

    /// The block at `pair`: its count and first element's address, when
    /// every element lies in the metadata.
    pub fn block(&self, pair: u32, layout: &Layout) -> Option<(u32, u32)> {
        let (n, a) = self.pair(pair)?;
        if n == 0 {
            return Some((0, a));
        }
        self.source(a, n.checked_mul(layout.size)?).map(|_| (n, a))
    }

    /// Whether a tag of `group` may stand in a reference that allows
    /// `allowed` (empty: any), counting the group's parents.
    pub fn fits(&self, group: FourCC, allowed: &[FourCC]) -> bool {
        allowed.is_empty()
            || allowed.contains(&group)
            || self
                .parents
                .get(&group)
                .is_some_and(|ps| ps.iter().flatten().any(|p| allowed.contains(p)))
    }

    /// The text of a string ID's value, when the map has it.
    pub fn string(&self, value: u32) -> Option<&str> {
        tags::StringId(value).resolve(&self.strings).ok().flatten()
    }

    /// The value of the string ID for `text`, when the map has the string.
    pub fn string_id(&self, text: &str) -> Option<u32> {
        self.string_ids.get(text).copied()
    }

    /// Why `tag` may not be written, if it may not.
    pub fn refusal(&self, tag: TagId) -> Option<&'static str> {
        match &self.tag(tag)?.access {
            Access::Edit => None,
            Access::Read(why) | Access::None(why) => Some(why),
        }
    }

    /// Write `bytes` at `address` for `tag`, as one undo step labelled
    /// `label`. Refused for a tag that is not written, outside the
    /// metadata, and over the scenario's bytes.
    pub fn write(&mut self, tag: TagId, address: u32, bytes: &[u8], label: &str) -> Result<(), String> {
        if self.tag(tag).is_none() {
            return Err("no such tag".into());
        }
        if let Some(why) = self.refusal(tag) {
            return Err(why.into());
        }
        let len = u32::try_from(bytes.len()).map_err(|_| "too long")?;
        let before = self
            .read(address, len)
            .ok_or_else(|| format!("{address:#x} is outside the map's metadata"))?;
        if let Some((lo, hi)) = self.scenario
            && address < hi
            && u64::from(lo) < u64::from(address) + u64::from(len)
        {
            return Err(SCENARIO_OWNED.into());
        }
        if before == bytes {
            return Ok(());
        }
        self.put(address, bytes);
        self.undo.push(Step { address, before, after: bytes.to_vec(), label: label.to_owned() });
        self.redo.clear();
        Ok(())
    }

    fn put(&mut self, address: u32, bytes: &[u8]) {
        let meta = Arc::clone(&self.meta);
        let lo = (address - self.base) as usize;
        for (k, (&b, &src)) in bytes.iter().zip(&meta[lo..lo + bytes.len()]).enumerate() {
            let a = address + k as u32;
            if b == src {
                self.overlay.remove(&a);
            } else {
                self.overlay.insert(a, b);
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undo the last step; its label.
    pub fn undo(&mut self) -> Option<String> {
        let s = self.undo.pop()?;
        self.put(s.address, &s.before);
        let label = s.label.clone();
        self.redo.push(s);
        Some(label)
    }

    /// Redo the last undone step; its label.
    pub fn redo(&mut self) -> Option<String> {
        let s = self.redo.pop()?;
        self.put(s.address, &s.after);
        let label = s.label.clone();
        self.undo.push(s);
        Some(label)
    }

    /// Whether any byte of the tag's payload differs from the file.
    pub fn is_changed(&self, tag: TagId) -> bool {
        self.tag(tag).is_some_and(|t| {
            t.size != 0 && self.overlay.range(t.address..t.address.saturating_add(t.size)).next().is_some()
        })
    }

    /// Every changed run: `(address, bytes)`, ascending.
    pub fn patches(&self) -> Vec<(u32, Vec<u8>)> {
        let mut out: Vec<(u32, Vec<u8>)> = Vec::new();
        for (&a, &b) in &self.overlay {
            match out.last_mut() {
                Some((start, run)) if *start + run.len() as u32 == a => run.push(b),
                _ => out.push((a, vec![b])),
            }
        }
        out
    }

    /// Write `map` (the source this document was loaded from) with the
    /// edits applied to `out`, through the lossless writer: every other
    /// byte is the source's, and the header checksum is refreshed.
    /// Returns the bytes written.
    pub fn save<R: Read + Seek>(
        &self,
        map: &mut Map<R>,
        out: &mut (impl Write + Seek),
    ) -> Result<u64, String> {
        let mut e = map.edit();
        for (address, bytes) in self.patches() {
            e.patch_metadata(address, &bytes).map_err(|err| format!("{address:#x}: {err}"))?;
        }
        e.write_to(out).map_err(|e| e.to_string())
    }
}
