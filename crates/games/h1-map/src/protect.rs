//! Protected maps: Custom Edition maps a protection tool rewrote so the
//! community's tag extractors could not read them, while the game still
//! loads them.
//!
//! The engine finds a tag by ID and reads its fields by the layout the
//! referencing field expects; it never reads a tag's name, the group the tag
//! array stores, or a reference field's name address. A protector rewrites
//! those: some tags' groups become a word that is no Halo 1 group (`ztpt` on
//! Yoyorast Island V2), their parents are dropped, names point at one shared
//! string or past the end of the tag data, and reference fields' name
//! addresses no longer point at the target's name.
//!
//! What the engine reads is enough to put the groups back:
//!
//! | Evidence | Gives |
//! |---|---|
//! | the index header's scenario | `scnr` |
//! | a reference field (Halo 1 group, any name, the tag's exact ID) in the tag data or a structure BSP region | that group, or a parent group (`obje`, `item`, `unit`, `devi`, `shdr`) |
//! | a parent group (a reference's or the stored parent) and the type the tools write at the start of the definition: object type at `+0x00`, shader type at `+0x24` | the object or shader group |
//!
//! Every piece of evidence for a tag must agree, or the map is refused by
//! name. A tag none speaks for keeps its stored group: nothing references
//! it, so no conversion reaches it, and [`Protection::unknown`] lists it.
//! A stripped name gets a made-up path ([`made_up_name`]), listed in
//! [`Protection::renamed`]. docs/games/h1/assets/map-format.md, "Protected
//! maps", has the evidence.

use std::collections::{BTreeMap, BTreeSet};

use crate::format::*;
use crate::{Error, Result};

/// Every Halo 1 tag group (Xbox and Custom Edition: the same 83).
pub const GROUPS: [&[u8; 4]; 83] = [
    b"actr", b"actv", b"ant!", b"antr", b"bipd", b"bitm", b"boom", b"cdmg", b"coll", b"colo",
    b"cont", b"ctrl", b"deca", b"DeLa", b"devc", b"devi", b"dobc", b"effe", b"elec", b"eqip",
    b"flag", b"fog ", b"font", b"foot", b"garb", b"glw!", b"grhi", b"hmt ", b"hud#", b"hudg",
    b"item", b"itmc", b"jpt!", b"lens", b"lifi", b"ligh", b"lsnd", b"mach", b"matg", b"metr",
    b"mgs2", b"mod2", b"mode", b"mply", b"ngpr", b"obje", b"part", b"pctl", b"phys", b"plac",
    b"pphy", b"proj", b"rain", b"sbsp", b"scen", b"scex", b"schi", b"scnr", b"senv", b"sgla",
    b"shdr", b"sky ", b"smet", b"snd!", b"snde", b"soso", b"sotr", b"Soul", b"spla", b"ssce",
    b"str#", b"swat", b"tagc", b"trak", b"udlg", b"unhi", b"unit", b"ustr", b"vcky", b"vehi",
    b"weap", b"wind", b"wphi",
];

/// The object groups by the object type at `+0x00` of an object definition.
pub const OBJECT_TYPES: [&[u8; 4]; 12] = [
    b"bipd", b"vehi", b"weap", b"eqip", b"garb", b"proj", b"scen", b"mach", b"ctrl", b"lifi",
    b"plac", b"ssce",
];

/// The shader groups by the shader type at `+0x24` of a shader definition
/// (0 to 2 are unused).
pub const SHADER_TYPES: [Option<&[u8; 4]>; 12] = [
    None,
    None,
    None,
    Some(b"senv"),
    Some(b"soso"),
    Some(b"sotr"),
    Some(b"schi"),
    Some(b"scex"),
    Some(b"swat"),
    Some(b"sgla"),
    Some(b"smet"),
    Some(b"spla"),
];

/// Where an object definition's type is.
pub const OBJECT_TYPE_AT: usize = 0x00;
/// Where a shader definition's type is.
pub const SHADER_TYPE_AT: usize = 0x24;

const OBJE: Group = Group::new(b"obje");
const ITEM: Group = Group::new(b"item");
const UNIT: Group = Group::new(b"unit");
const DEVI: Group = Group::new(b"devi");
const SHDR: Group = Group::new(b"shdr");

/// Whether `g` is a Halo 1 tag group.
pub fn is_group(g: Group) -> bool {
    GROUPS.iter().any(|c| Group::new(c) == g)
}

/// The parent and grandparent the tools write for group `g`
/// ([`Group::NONE`] where there is none).
pub fn parents(g: Group) -> (Group, Group) {
    let is = |list: &[&[u8; 4]]| list.iter().any(|c| Group::new(c) == g);
    if is(&[b"bipd", b"vehi"]) {
        (UNIT, OBJE)
    } else if is(&[b"weap", b"eqip", b"garb"]) {
        (ITEM, OBJE)
    } else if is(&[b"mach", b"ctrl", b"lifi"]) {
        (DEVI, OBJE)
    } else if is(&[
        b"proj", b"scen", b"plac", b"ssce", b"unit", b"item", b"devi",
    ]) {
        (OBJE, Group::NONE)
    } else if SHADER_TYPES.iter().flatten().any(|c| Group::new(c) == g) {
        (SHDR, Group::NONE)
    } else {
        (Group::NONE, Group::NONE)
    }
}

/// Whether `g` is `family` or derives from it.
fn derives(g: Group, family: Group) -> bool {
    let (p, gp) = parents(g);
    g == family || p == family || gp == family
}

/// How a protected tag's group was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Evidence {
    /// It is the index header's scenario.
    Scenario,
    /// A reference field names it with that group.
    Reference,
    /// A parent group and the type field at the start of its definition.
    TypeField,
}

/// One tag whose stored group was not a Halo 1 group, given one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Regrouped {
    /// The tag.
    pub id: TagId,
    /// The group the tag array stores.
    pub stored: Group,
    /// The group found.
    pub group: Group,
    /// What found it.
    pub by: Evidence,
}

/// What the reader put back in a protected map ([`crate::H1Map::protection`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Protection {
    /// Tags given their group back.
    pub regrouped: Vec<Regrouped>,
    /// Tags whose stored group is no Halo 1 group and that no evidence
    /// speaks for: nothing references them. They keep the stored group.
    pub unknown: Vec<TagId>,
    /// Tags whose name was stripped (shared with another tag, past the tag
    /// data, or empty), with the made-up path each has now.
    pub renamed: Vec<(TagId, String)>,
}

impl Protection {
    /// One line: what was put back.
    pub fn line(&self) -> String {
        let mut by: BTreeMap<Evidence, usize> = BTreeMap::new();
        for r in &self.regrouped {
            *by.entry(r.by).or_default() += 1;
        }
        let by: Vec<String> = by
            .iter()
            .map(|(e, n)| {
                let what = match e {
                    Evidence::Scenario => "the scenario",
                    Evidence::Reference => "references",
                    Evidence::TypeField => "type fields",
                };
                format!("{n} by {what}")
            })
            .collect();
        format!(
            "protected map: {} group(s) put back ({}), {} unreferenced tag(s) left with no Halo 1 \
             group, {} stripped name(s) made up",
            self.regrouped.len(),
            if by.is_empty() {
                "none".into()
            } else {
                by.join(", ")
            },
            self.unknown.len(),
            self.renamed.len()
        )
    }
}

/// The path a tag with a stripped name gets: `protected\<map>\<group>\<index>`,
/// `<map>` the header's map name in lower case. Unique in the map, and
/// apart from another map's tags.
pub fn made_up_name(map_name: &str, group: Group, index: u16) -> String {
    let map: String = map_name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c == '\\' || c == '/' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let map = if map.is_empty() {
        "unnamed".to_string()
    } else {
        map
    };
    let group = group.to_string();
    format!("protected\\{map}\\{}\\{index:04}", group.trim_end())
}

/// One tag array entry as stored.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry {
    pub group: Group,
    pub parent: Group,
    pub grandparent: Group,
    pub id: TagId,
    pub data_address: u32,
}

/// The reads recovery needs from the map.
pub(crate) trait Source {
    /// `len` bytes at a tag data address.
    fn read(&self, address: u32, len: usize) -> Result<&[u8]>;
    /// The tag data after the tag array, as `(bytes, address of bytes[0])`.
    fn tag_data_after_array(&self) -> (&[u8], u32);
    /// `len` bytes at a file offset.
    fn file_range(&self, offset: usize, len: usize) -> Result<&[u8]>;
}

/// Each entry's group, parent and grandparent, with what was put back, for
/// a map where some entry's group is no Halo 1 group. `scenario` is the
/// index header's scenario entry.
pub(crate) fn regroup(
    src: &impl Source,
    entries: &[Entry],
    scenario: usize,
) -> Result<(Vec<(Group, Group, Group)>, Vec<Regrouped>, Vec<TagId>)> {
    let lost: Vec<bool> = entries.iter().map(|e| !is_group(e.group)).collect();
    let mut seen: BTreeMap<usize, BTreeSet<Group>> = BTreeMap::new();
    let mut scan = |bytes: &[u8], address: u32| {
        // Fields are 4-aligned in the address space.
        let skip = (address.wrapping_neg() & 3) as usize;
        let mut at = skip;
        while at + TAG_REF_LEN <= bytes.len() {
            let id = TagId(u32_at(bytes, at + 12).expect("in range"));
            let i = id.index() as usize;
            if i < entries.len() && lost[i] && entries[i].id == id {
                let g = Group(u32_at(bytes, at).expect("in range"));
                if is_group(g) {
                    seen.entry(i).or_default().insert(g);
                }
            }
            at += 4;
        }
    };
    let (data, address) = src.tag_data_after_array();
    scan(data, address);
    for (offset, len, address) in bsp_regions(src, &entries[scenario])? {
        scan(src.file_range(offset, len)?, address);
    }

    let families = [OBJE, ITEM, UNIT, DEVI, SHDR];
    let mut out = Vec::with_capacity(entries.len());
    let mut regrouped = Vec::new();
    let mut unknown = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if !lost[i] {
            out.push((e.group, e.parent, e.grandparent));
            continue;
        }
        let refs = seen.remove(&i).unwrap_or_default();
        let mut found: BTreeMap<Group, Evidence> = BTreeMap::new();
        for &g in refs.iter().filter(|g| !families.contains(g)) {
            found.insert(g, Evidence::Reference);
        }
        if i == scenario {
            found.insert(Group::new(b"scnr"), Evidence::Scenario);
        }
        let mut family: BTreeSet<Group> = refs
            .iter()
            .copied()
            .filter(|g| families.contains(g))
            .collect();
        family.extend(
            [e.parent, e.grandparent]
                .into_iter()
                .filter(|g| families.contains(g)),
        );
        // An object or shader group a reference names is checked against its
        // type field too.
        let typed =
            !family.is_empty() || found.keys().any(|&g| derives(g, SHDR) || derives(g, OBJE));
        if typed {
            let shader = family.contains(&SHDR) || found.keys().any(|&g| derives(g, SHDR));
            let g = type_field(src, e, shader)?;
            found.entry(g).or_insert(Evidence::TypeField);
        }
        let name = |g: &BTreeMap<Group, Evidence>| {
            g.keys()
                .map(|g| g.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let group = match found.len() {
            0 => {
                unknown.push(e.id);
                out.push((e.group, e.parent, e.grandparent));
                continue;
            }
            1 => *found.keys().next().expect("one"),
            _ => {
                return Err(Error::Invalid(format!(
                    "protected map: tag {} (stored group {}) is read as {}",
                    e.id,
                    e.group,
                    name(&found)
                )));
            }
        };
        if let Some(f) = family.iter().find(|&&f| !derives(group, f)) {
            return Err(Error::Invalid(format!(
                "protected map: tag {} (stored group {}) is read as {group} and as a {f}",
                e.id, e.group
            )));
        }
        let (p, gp) = parents(group);
        out.push((group, p, gp));
        regrouped.push(Regrouped {
            id: e.id,
            stored: e.group,
            group,
            by: found[&group],
        });
    }
    Ok((out, regrouped, unknown))
}

/// The object or shader group the type field at the start of `e`'s
/// definition names.
fn type_field(src: &impl Source, e: &Entry, shader: bool) -> Result<Group> {
    let at = if shader {
        SHADER_TYPE_AT
    } else {
        OBJECT_TYPE_AT
    };
    let b = src.read(e.data_address.wrapping_add(at as u32), 2)?;
    let t = u16::from_le_bytes([b[0], b[1]]) as usize;
    let g = if shader {
        SHADER_TYPES.get(t).copied().flatten()
    } else {
        OBJECT_TYPES.get(t).copied()
    };
    g.map(Group::new).ok_or_else(|| {
        Error::Invalid(format!(
            "protected map: tag {} (stored group {}) has {} type {t}, which no group has",
            e.id,
            e.group,
            if shader { "shader" } else { "object" }
        ))
    })
}

/// The scenario's structure BSP regions as `(file offset, length, load
/// address)`, read without checking groups (the scenario's may be the one
/// being put back).
fn bsp_regions(src: &impl Source, scenario: &Entry) -> Result<Vec<(usize, usize, u32)>> {
    let field = src.read(
        scenario
            .data_address
            .wrapping_add(SCNR_STRUCTURE_BSPS as u32),
        BLOCK_LEN,
    )?;
    let block = Block::read(field, 0).expect("12 bytes");
    if block.count == 0 {
        return Ok(Vec::new());
    }
    let len = (block.count as usize)
        .checked_mul(SCNR_BSP_LEN)
        .filter(|&n| n <= MAX_FILE_LEN as usize)
        .ok_or(Error::Bounds {
            what: "scenario structure BSP block",
            offset: block.address as u64,
            size: u64::MAX,
            limit: MAX_FILE_LEN as u64,
        })?;
    let elems = src.read(block.address, len)?;
    Ok(elems
        .as_chunks::<SCNR_BSP_LEN>()
        .0
        .iter()
        .map(|e| {
            let u = |at| u32_at(e.as_slice(), at).expect("in range");
            (u(0) as usize, u(4) as usize, u(8))
        })
        .collect())
}
