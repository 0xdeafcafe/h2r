//! The shared resource maps of Halo Custom Edition: `bitmaps.map`,
//! `sounds.map` and `loc.map`.
//!
//! A resource map is a small header, a table of resources and the bytes
//! they describe, in one uncompressed file. A cache file refers into it for
//! bitmap pixels, sound samples and the tags that are entirely external
//! (`bitm`, `font`, `ustr`, `hmt `). The layout, with its evidence, is in
//! `docs/tools/h1/assets/map-format.md`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::format::*;
use crate::{Error, Result};

/// Bytes per resource table entry (name offset, size, data offset).
pub const RESOURCE_ENTRY_LEN: usize = 0xc;
/// Most resources accepted in one map.
pub const MAX_RESOURCES: u32 = 0x10000;

/// Which shared resource map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    /// `bitmaps.map` (header type 1): bitmap tags and their pixels.
    Bitmaps,
    /// `sounds.map` (type 2): sound tags' pitch ranges, permutations and samples.
    Sounds,
    /// `loc.map` (type 3): `font`, `ustr` and `hmt ` tags.
    Loc,
}

impl ResourceKind {
    /// Every kind.
    pub const ALL: [ResourceKind; 3] = [Self::Bitmaps, Self::Sounds, Self::Loc];

    /// The type stored in the map's header.
    pub fn raw(self) -> u32 {
        match self {
            Self::Bitmaps => 1,
            Self::Sounds => 2,
            Self::Loc => 3,
        }
    }

    /// The file name Custom Edition gives the map.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Bitmaps => "bitmaps.map",
            Self::Sounds => "sounds.map",
            Self::Loc => "loc.map",
        }
    }

    /// The map a tag group's indexed data lives in, if any.
    pub fn of_group(group: Group) -> Option<Self> {
        match &group.0.to_be_bytes() {
            b"bitm" => Some(Self::Bitmaps),
            b"snd!" => Some(Self::Sounds),
            b"font" | b"ustr" | b"hmt " => Some(Self::Loc),
            _ => None,
        }
    }

    fn slot(self) -> usize {
        self.raw() as usize - 1
    }
}

/// One entry of a resource map's table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// Path (`+0x00` is its offset in the name block). A tag's resource has
    /// the tag's name; a bitmap's pixels or a sound's samples have it with
    /// `__pixels` or `__permutations` appended.
    pub name: String,
    /// Bytes (`+0x04`).
    pub size: u32,
    /// File offset of the bytes (`+0x08`).
    pub offset: u32,
}

/// A parsed resource map and its bytes.
#[derive(Debug)]
pub struct ResourceMap {
    kind: ResourceKind,
    data: Vec<u8>,
    resources: Vec<Resource>,
    by_name: HashMap<String, usize>,
}

impl ResourceMap {
    /// Parses a resource map of `kind` from its file's bytes: checks the
    /// header's type and that every resource lies inside the file.
    pub fn parse(kind: ResourceKind, data: Vec<u8>) -> Result<Self> {
        let at = |off: usize| {
            u32_at(&data, off).ok_or(Error::Bounds {
                what: "resource map header",
                offset: off as u64,
                size: 4,
                limit: data.len() as u64,
            })
        };
        let what = kind.file_name();
        let ty = at(0)?;
        if ty != kind.raw() {
            return Err(Error::Invalid(format!(
                "{what} has type {ty}, want {}",
                kind.raw()
            )));
        }
        let (names, table, count) = (at(4)? as usize, at(8)? as usize, at(12)?);
        if count > MAX_RESOURCES {
            return Err(Error::Invalid(format!("{what} has {count} resources")));
        }
        let mut resources = Vec::with_capacity(count as usize);
        let mut by_name = HashMap::with_capacity(count as usize);
        for i in 0..count as usize {
            let e = table + i * RESOURCE_ENTRY_LEN;
            let (name_at, size, offset) = (at(e)?, at(e + 4)?, at(e + 8)?);
            let start = names + name_at as usize;
            let window = data.get(start..).ok_or(Error::Bounds {
                what: "resource name",
                offset: start as u64,
                size: 1,
                limit: data.len() as u64,
            })?;
            let end = window.iter().position(|&c| c == 0).ok_or(Error::Invalid(
                format!("{what}: resource {i}'s name has no NUL"),
            ))?;
            let name = String::from_utf8_lossy(&window[..end]).into_owned();
            if offset as u64 + size as u64 > data.len() as u64 {
                return Err(Error::Bounds {
                    what: "resource",
                    offset: offset as u64,
                    size: size as u64,
                    limit: data.len() as u64,
                });
            }
            by_name.entry(name.to_ascii_lowercase()).or_insert(i);
            resources.push(Resource { name, size, offset });
        }
        Ok(Self {
            kind,
            data,
            resources,
            by_name,
        })
    }

    /// Which map this is.
    pub fn kind(&self) -> ResourceKind {
        self.kind
    }

    /// The whole file.
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    /// Every resource, in table order.
    pub fn resources(&self) -> &[Resource] {
        &self.resources
    }

    /// The resource at table index `index`.
    pub fn resource(&self, index: u32) -> Result<&Resource> {
        self.resources
            .get(index as usize)
            .ok_or(Error::Invalid(format!(
                "{} has no resource {index} ({} in all)",
                self.kind.file_name(),
                self.resources.len()
            )))
    }

    /// The index of the resource named `name` (case-insensitive).
    pub fn find(&self, name: &str) -> Option<u32> {
        self.by_name
            .get(&name.to_ascii_lowercase())
            .map(|&i| i as u32)
    }

    /// The bytes of the resource at `index`.
    pub fn data(&self, index: u32) -> Result<&[u8]> {
        let r = self.resource(index)?;
        self.range(r.offset, r.size)
    }

    /// `size` bytes at file offset `offset`.
    pub fn range(&self, offset: u32, size: u32) -> Result<&[u8]> {
        let at = offset as usize;
        self.data
            .get(at..at.saturating_add(size as usize))
            .ok_or(Error::Bounds {
                what: "resource map range",
                offset: offset as u64,
                size: size as u64,
                limit: self.data.len() as u64,
            })
    }
}

enum Source {
    None,
    Dir(PathBuf),
    Bytes(Vec<u8>),
}

struct Slot {
    kind: ResourceKind,
    source: Source,
    parsed: OnceLock<std::result::Result<ResourceMap, String>>,
}

/// Where a Custom Edition map's resource maps are: a directory holding
/// `bitmaps.map`, `sounds.map` and `loc.map`, or bytes in memory. Each map
/// is read the first time something needs it, and shared by clones.
#[derive(Clone)]
pub struct ResourceMaps {
    slots: [Arc<Slot>; 3],
}

impl std::fmt::Debug for ResourceMaps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = f.debug_struct("ResourceMaps");
        for slot in &self.slots {
            let how = match &slot.source {
                Source::None => "none".to_string(),
                Source::Dir(d) => d.display().to_string(),
                Source::Bytes(b) => format!("{} bytes", b.len()),
            };
            s.field(slot.kind.file_name(), &how);
        }
        s.finish()
    }
}

impl ResourceMaps {
    fn from_sources(sources: [Source; 3]) -> Self {
        let mut it = sources.into_iter();
        Self {
            slots: ResourceKind::ALL.map(|kind| {
                Arc::new(Slot {
                    kind,
                    source: it.next().expect("three sources"),
                    parsed: OnceLock::new(),
                })
            }),
        }
    }

    /// No resource maps: reading anything external is an error.
    pub fn none() -> Self {
        Self::from_sources([Source::None, Source::None, Source::None])
    }

    /// The three maps in `dir`, read when first needed.
    pub fn dir(dir: impl AsRef<Path>) -> Self {
        let d = dir.as_ref();
        Self::from_sources(ResourceKind::ALL.map(|k| Source::Dir(d.join(k.file_name()))))
    }

    /// These maps' bytes, the others absent.
    pub fn from_bytes(maps: impl IntoIterator<Item = (ResourceKind, Vec<u8>)>) -> Self {
        let mut sources = [Source::None, Source::None, Source::None];
        for (kind, bytes) in maps {
            sources[kind.slot()] = Source::Bytes(bytes);
        }
        Self::from_sources(sources)
    }

    /// The map of `kind`, read and parsed on first use.
    pub fn get(&self, kind: ResourceKind) -> Result<&ResourceMap> {
        let slot = &self.slots[kind.slot()];
        let parsed = slot.parsed.get_or_init(|| {
            let bytes = match &slot.source {
                Source::None => {
                    return Err(format!(
                        "no {}: this Custom Edition map needs its resource maps",
                        kind.file_name()
                    ));
                }
                Source::Dir(path) => {
                    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?
                }
                Source::Bytes(b) => b.clone(),
            };
            ResourceMap::parse(kind, bytes).map_err(|e| e.to_string())
        });
        parsed.as_ref().map_err(|e| Error::Invalid(e.clone()))
    }
}
