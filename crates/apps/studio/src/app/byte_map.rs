//! A tag's bytes as the Bytes lens reads them (docs/apps/studio/bytes-lens.md):
//! the field map laid over them from the tag's definition, the values a
//! selection reads as, finding, copying and the bytes changed from the
//! file. Nothing here draws: the lens (`ui::bytes_view`) and `tag.bytes`
//! share it.
//!
//! The map walks the tag's root layout as the Tag data tab does
//! (`tag_api::resolve` paths): every field is a node, a block's pair has
//! its elements as children and each element its fields, a data
//! reference's pair has its payload as a child. The leaves (fields and
//! payloads) are what a byte belongs to.
use std::sync::Arc;

use map::TagId;
use serde_json::Value;
use tags::registry::{Field, Kind, Layout};

use super::field_addr::{FieldAddr, FieldPath, Region};
use super::tag_api;
use super::tag_doc::{TagAction, TagDoc, TagWrite};

/// Nodes a map holds at most; past it the rest of the tag is unclaimed
/// and [`ByteMap::truncated`] is set.
pub const MAX_NODES: usize = 250_000;
/// Blocks nest at most this deep (a block that points into itself stops
/// here).
const MAX_DEPTH: u16 = 24;

/// What a node of the map is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// A field's own bytes.
    Field,
    /// One element of a block: its fields are its children.
    Element,
    /// A data reference's bytes.
    Payload,
}

/// How a byte range is tinted: one tone per kind of field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Integers and floats.
    Number,
    /// Enums and flags.
    Choice,
    /// String IDs and fixed text.
    Text,
    /// Tag references and datums.
    Reference,
    /// Block and data pairs, raw pointers, BSP descriptors.
    Pointer,
    /// A data reference's bytes.
    Payload,
    /// Padding.
    Pad,
    /// Bytes nothing describes yet.
    Unknown,
}

impl Tone {
    pub const ALL: [Tone; 8] = [
        Tone::Number,
        Tone::Choice,
        Tone::Text,
        Tone::Reference,
        Tone::Pointer,
        Tone::Payload,
        Tone::Pad,
        Tone::Unknown,
    ];

    pub fn of(kind: &Kind) -> Tone {
        match kind {
            Kind::Int { .. } | Kind::Float { .. } => Tone::Number,
            Kind::Enum { .. } | Kind::Flags { .. } => Tone::Choice,
            Kind::StringId | Kind::Text { .. } => Tone::Text,
            Kind::TagRef { .. } | Kind::Datum { .. } => Tone::Reference,
            Kind::Block(_) | Kind::Data | Kind::Raw | Kind::RawSize { .. } | Kind::Bsp | Kind::Word => {
                Tone::Pointer
            }
            Kind::Pad { .. } => Tone::Pad,
            Kind::Unknown { .. } => Tone::Unknown,
        }
    }

    /// The id `tag.bytes` gives it.
    pub fn id(self) -> &'static str {
        match self {
            Tone::Number => "number",
            Tone::Choice => "choice",
            Tone::Text => "string_id",
            Tone::Reference => "reference",
            Tone::Pointer => "pointer",
            Tone::Payload => "payload",
            Tone::Pad => "pad",
            Tone::Unknown => "unknown",
        }
    }

    /// The legend's word.
    pub fn word(self) -> &'static str {
        match self {
            Tone::Number => "number",
            Tone::Choice => "enum, flags",
            Tone::Text => "text, string id",
            Tone::Reference => "reference",
            Tone::Pointer => "block, data",
            Tone::Payload => "data bytes",
            Tone::Pad => "padding",
            Tone::Unknown => "unknown",
        }
    }
}

/// One node of the map, in tree order.
#[derive(Clone, Debug)]
pub struct Node {
    pub kind: NodeKind,
    /// Virtual address and length of its bytes.
    pub address: u32,
    pub len: u32,
    pub depth: u16,
    /// The tree's label: the field's name, `[i]` for an element, `bytes`
    /// for a payload.
    pub label: String,
    /// The `tag.set` path (`parts[1].item`); an element's is `parts[1]`.
    pub path: String,
    /// The element layout holding the field and the field's index in it
    /// (a field), or the element's own layout (an element).
    pub layout: Option<Arc<Layout>>,
    pub index: usize,
    /// The address of the element the field is in.
    pub element: u32,
    /// Where a block's elements or a data reference's bytes start.
    pub target: Option<u32>,
    /// A block's element count or a data reference's length.
    pub count: u32,
    /// The index past this node's last descendant.
    pub end: usize,
}

impl Node {
    /// The field, for a field node.
    pub fn field(&self) -> Option<&Field> {
        match self.kind {
            NodeKind::Field => self.layout.as_ref()?.fields.get(self.index),
            _ => None,
        }
    }

    pub fn tone(&self) -> Tone {
        match self.kind {
            NodeKind::Payload => Tone::Payload,
            _ => self.field().map_or(Tone::Unknown, |f| Tone::of(&f.kind)),
        }
    }

    /// A short type label: `f32`, `block 0xc`, `element 0xc`, `data`.
    pub fn type_label(&self) -> String {
        match self.kind {
            NodeKind::Field => self.field().map_or_else(String::new, |f| f.kind.label()),
            NodeKind::Element => format!("element {:#x}", self.len),
            NodeKind::Payload => format!("{} bytes", self.len),
        }
    }

    pub fn has_children(&self, me: usize) -> bool {
        self.end > me + 1
    }

    pub fn contains(&self, address: u32) -> bool {
        address >= self.address && u64::from(address) < u64::from(self.address) + u64::from(self.len)
    }
}

/// A tag's field map.
#[derive(Clone, Debug, Default)]
pub struct ByteMap {
    pub tag: Option<TagId>,
    /// The tag's bytes: its payload address and size.
    pub base: u32,
    pub size: u32,
    pub nodes: Vec<Node>,
    /// Field and payload nodes by address (the bytes they own).
    leaves: Vec<usize>,
    /// Element nodes by address, for marking where each element starts.
    elements: Vec<usize>,
    pub truncated: bool,
}

impl ByteMap {
    /// The map of `tag` in `doc`: empty (every byte unclaimed) when its
    /// group has no layout here.
    pub fn build(doc: &TagDoc, tag: TagId) -> ByteMap {
        let Some(t) = doc.tag(tag) else {
            return ByteMap::default();
        };
        let mut m = ByteMap { tag: Some(tag), base: t.address, size: t.size, ..ByteMap::default() };
        if let Some(layout) = doc.layout(tag).cloned() {
            m.walk(doc, tag, t.address, &layout, "", 0);
        }
        m.leaves = (0..m.nodes.len())
            .filter(|&i| m.nodes[i].kind != NodeKind::Element && m.nodes[i].len > 0)
            .collect();
        m.leaves.sort_by_key(|&i| (m.nodes[i].address, i));
        m.elements = (0..m.nodes.len()).filter(|&i| m.nodes[i].kind == NodeKind::Element).collect();
        m.elements.sort_by_key(|&i| (m.nodes[i].address, i));
        m
    }

    fn full(&mut self) -> bool {
        if self.nodes.len() >= MAX_NODES {
            self.truncated = true;
        }
        self.truncated
    }

    fn walk(&mut self, doc: &TagDoc, tag: TagId, at: u32, layout: &Arc<Layout>, prefix: &str, depth: u16) {
        for (index, f) in layout.fields.iter().enumerate() {
            if self.full() {
                return;
            }
            let address = at.wrapping_add(f.offset);
            let path = format!("{prefix}{}", f.name);
            let me = self.nodes.len();
            self.nodes.push(Node {
                kind: NodeKind::Field,
                address,
                len: f.kind.width(),
                depth,
                label: f.name.clone(),
                path: path.clone(),
                layout: Some(layout.clone()),
                index,
                element: at,
                target: None,
                count: 0,
                end: me + 1,
            });
            match &f.kind {
                Kind::Block(child) if depth < MAX_DEPTH => {
                    if let Some((n, start)) = doc.block(tag, address, child) {
                        self.nodes[me].target = Some(start);
                        self.nodes[me].count = n;
                        for i in 0..n {
                            if self.full() {
                                break;
                            }
                            let e = start.wrapping_add(i.wrapping_mul(child.size));
                            let epath = format!("{path}[{i}]");
                            let ei = self.nodes.len();
                            self.nodes.push(Node {
                                kind: NodeKind::Element,
                                address: e,
                                len: child.size,
                                depth: depth + 1,
                                label: format!("[{i}]"),
                                path: epath.clone(),
                                layout: Some(child.clone()),
                                index: i as usize,
                                element: e,
                                target: None,
                                count: 0,
                                end: ei + 1,
                            });
                            self.walk(doc, tag, e, child, &format!("{epath}."), depth + 2);
                            self.nodes[ei].end = self.nodes.len();
                        }
                    }
                }
                Kind::Data => {
                    if let Some((n, start)) = doc.pair(tag, address)
                        && n > 0
                        && doc.read_source(tag, start, n).is_some()
                    {
                        self.nodes[me].target = Some(start);
                        self.nodes[me].count = n;
                        self.nodes.push(Node {
                            kind: NodeKind::Payload,
                            address: start,
                            len: n,
                            depth: depth + 1,
                            label: "bytes".into(),
                            path: path.clone(),
                            layout: None,
                            index: 0,
                            element: at,
                            target: None,
                            count: 0,
                            end: self.nodes.len() + 1,
                        });
                    }
                }
                _ => {}
            }
            self.nodes[me].end = self.nodes.len();
        }
    }

    /// The field or payload node that owns the byte at `address`.
    pub fn leaf_at(&self, address: u32) -> Option<usize> {
        let k = self.leaves.partition_point(|&i| self.nodes[i].address <= address);
        // A payload can start inside an earlier, longer one: look back a
        // few for the nearest that covers the byte.
        self.leaves[..k].iter().rev().take(8).copied().find(|&i| self.nodes[i].contains(address))
    }

    /// Whether an element starts at `address`.
    pub fn element_starts(&self, address: u32) -> bool {
        let k = self.elements.partition_point(|&i| self.nodes[i].address < address);
        self.elements.get(k).is_some_and(|&i| self.nodes[i].address == address)
    }

    /// The leaves that overlap `[address, address + len)`, by address.
    pub fn leaves_in(&self, address: u32, len: u32) -> impl Iterator<Item = usize> + '_ {
        let end = u64::from(address) + u64::from(len);
        let k = self.leaves.partition_point(|&i| {
            u64::from(self.nodes[i].address) + u64::from(self.nodes[i].len) <= u64::from(address)
        });
        // Sorted by start; a leaf ending before `address` may sit after
        // one that does not, so filter the run that starts before `end`.
        self.leaves[k.saturating_sub(8)..]
            .iter()
            .copied()
            .take_while(move |&i| u64::from(self.nodes[i].address) < end)
            .filter(move |&i| {
                u64::from(self.nodes[i].address) + u64::from(self.nodes[i].len) > u64::from(address)
            })
    }

    /// The node whose path is `path`.
    pub fn by_path(&self, path: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.path == path && n.kind != NodeKind::Payload)
    }

    /// The chain of nodes from the root down to `i` (its ancestors, then `i`).
    pub fn ancestors(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut lo = 0;
        let mut hi = self.nodes.len();
        while let Some(k) = (lo..hi).find(|&k| k <= i && i < self.nodes[k].end) {
            out.push(k);
            if k == i {
                break;
            }
            lo = k + 1;
            hi = self.nodes[k].end;
            // Skip siblings ending before `i`.
            while lo < hi && self.nodes[lo].end <= i {
                lo = self.nodes[lo].end;
            }
        }
        out
    }

    /// The offset of `address` from the tag's start.
    pub fn offset(&self, address: u32) -> u32 {
        address.wrapping_sub(self.base)
    }

    pub fn in_tag(&self, address: u32) -> bool {
        address >= self.base && address - self.base < self.size
    }
}

/// A node's value as a line: `2.5`, `auto`, `weap:objects\…`, `2 elements`.
pub fn value_text(doc: &TagDoc, tag: TagId, node: &Node) -> String {
    match node.kind {
        NodeKind::Element => node
            .layout
            .as_ref()
            .and_then(|l| l.title.as_ref().map(|_| tag_api::element_name(doc, tag, node.address, l)))
            .unwrap_or_default(),
        NodeKind::Payload => format!("{} bytes", node.len),
        NodeKind::Field => {
            let Some(f) = node.field() else {
                return String::new();
            };
            match &f.kind {
                Kind::Block(_) => match node.target {
                    Some(t) => format!("{} elements at {t:#010x}", node.count),
                    None => "outside the tag".into(),
                },
                Kind::Data => match node.target {
                    Some(t) => format!("{} bytes at {t:#010x}", node.count),
                    None => "empty".into(),
                },
                Kind::Pad { .. } => String::new(),
                _ => json_line(&tag_api::value(doc, tag, node.element, f)),
            }
        }
    }
}

/// Structure formats floats at their stored precision. Serialising the
/// `f32` directly gives the shortest round-trip digits, including for arrays.
pub(crate) fn structure_value_text(doc: &TagDoc, tag: TagId, node: &Node) -> String {
    if !node.field().is_some_and(|field| matches!(field.kind, Kind::Float { .. })) {
        return value_text(doc, tag, node);
    }
    let Some(bytes) = doc.read(tag, node.address, node.len) else {
        return "none".into();
    };
    let (words, _) = bytes.as_chunks::<4>();
    let text = if let [word] = words {
        let value = f32::from_le_bytes(*word);
        if !value.is_finite() {
            return "none".into();
        }
        serde_json::to_string(&value)
    } else {
        let values: Vec<_> = words.iter().copied().map(f32::from_le_bytes).collect();
        serde_json::to_string(&values)
    };
    text.expect("floats serialise to JSON")
}

fn json_line(v: &Value) -> String {
    match v {
        Value::Null => "none".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The tag a reference field's bytes name, when it names one of the map's.
pub fn reference_target(doc: &TagDoc, node: &Node, bytes: &[u8]) -> Option<TagId> {
    let f = node.field()?;
    let datum = match &f.kind {
        Kind::TagRef { .. } => bytes.get(4..8)?,
        Kind::Datum { .. } => bytes.get(..4)?,
        _ => return None,
    };
    let id = TagId(u32::from_le_bytes(datum.try_into().ok()?));
    doc.tag(id).map(|_| id)
}

// ---- The inspector's readings ----

/// A reading of the bytes at the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    /// An f32 of radians, shown in degrees.
    Angle,
    /// A string ID: the map's string when it has one.
    StringId,
    /// Eight bytes: a group then a datum, the tag's `group:name`.
    TagRef,
    /// A 32-bit tag datum, shown in hex.
    TagId,
    /// Four characters, as the map stores a group (a little-endian word).
    FourCC,
    /// Printable bytes up to a zero or the selection's end.
    Text,
}

impl Reading {
    pub const ALL: [Reading; 15] = [
        Reading::I8,
        Reading::U8,
        Reading::I16,
        Reading::U16,
        Reading::I32,
        Reading::U32,
        Reading::I64,
        Reading::U64,
        Reading::F32,
        Reading::Angle,
        Reading::StringId,
        Reading::TagRef,
        Reading::TagId,
        Reading::FourCC,
        Reading::Text,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Reading::I8 => "i8",
            Reading::U8 => "u8",
            Reading::I16 => "i16",
            Reading::U16 => "u16",
            Reading::I32 => "i32",
            Reading::U32 => "u32",
            Reading::I64 => "i64",
            Reading::U64 => "u64",
            Reading::F32 => "f32",
            Reading::Angle => "angle",
            Reading::StringId => "string id",
            Reading::TagRef => "tag ref",
            Reading::TagId => "tag id",
            Reading::FourCC => "fourcc",
            Reading::Text => "string",
        }
    }

    /// Bytes it reads; zero for text (the selection's length).
    /// The id `tag.bytes` takes for it (`i32`, `angle`, `string_id`).
    pub fn id(self) -> &'static str {
        match self {
            Reading::StringId => "string_id",
            Reading::TagRef => "tag_ref",
            Reading::TagId => "tag_id",
            r => r.label(),
        }
    }

    pub fn by_id(id: &str) -> Option<Reading> {
        Reading::ALL.into_iter().find(|r| r.id() == id)
    }

    pub fn width(self) -> usize {
        match self {
            Reading::I8 | Reading::U8 => 1,
            Reading::I16 | Reading::U16 => 2,
            Reading::Text => 0,
            Reading::I64 | Reading::U64 | Reading::TagRef => 8,
            _ => 4,
        }
    }
}

fn word(b: &[u8], big: bool) -> u64 {
    if big {
        b.iter().fold(0, |v, x| v << 8 | u64::from(*x))
    } else {
        b.iter().rev().fold(0, |v, x| v << 8 | u64::from(*x))
    }
}

fn to_bytes(v: u64, n: usize, big: bool) -> Vec<u8> {
    let le: Vec<u8> = (0..n).map(|k| (v >> (8 * k)) as u8).collect();
    if big { le.into_iter().rev().collect() } else { le }
}

/// `bytes` (from the cursor) read as `r`; none when too few.
pub fn read_as(r: Reading, bytes: &[u8], big: bool) -> Option<String> {
    let n = r.width();
    if r == Reading::Text {
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        return Some(bytes[..end].iter().map(|&b| printable(b)).collect());
    }
    let b = bytes.get(..n)?;
    let v = word(b, big);
    Some(match r {
        Reading::I8 => (v as u8 as i8).to_string(),
        Reading::U8 | Reading::U16 | Reading::U32 => v.to_string(),
        Reading::I16 => (v as u16 as i16).to_string(),
        Reading::I32 => (v as u32 as i32).to_string(),
        Reading::U64 => v.to_string(),
        Reading::I64 => (v as i64).to_string(),
        Reading::F32 => format_f32(f32::from_bits(v as u32)),
        Reading::Angle => format!("{}°", format_f32(f32::from_bits(v as u32).to_degrees())),
        Reading::StringId | Reading::TagId => format!("{:#010x}", v as u32),
        Reading::TagRef => {
            // Group, then datum, each its own word.
            let g = word(&b[..4], big) as u32;
            let d = word(&b[4..], big) as u32;
            format!("{}:{d:#010x}", fourcc_text(g))
        }
        Reading::FourCC => (v as u32).to_be_bytes().iter().map(|&c| printable(c)).collect(),
        Reading::Text => unreachable!(),
    })
}

/// `bytes` read as `r` with the map's names: a string ID's string, a
/// reference's `group:name` (`none` for an empty one).
pub fn read_in(doc: &TagDoc, r: Reading, bytes: &[u8], big: bool) -> Option<String> {
    let n = r.width();
    match r {
        Reading::StringId => {
            let v = word(bytes.get(..n)?, big) as u32;
            Some(doc.string(v).map_or_else(|| format!("{v:#010x}"), |s| format!("\"{s}\"")))
        }
        Reading::TagRef => {
            let b = bytes.get(..n)?;
            let d = word(&b[4..], big) as u32;
            if d == u32::MAX {
                return Some("none".into());
            }
            match doc.tag(TagId(d)) {
                Some(t) => Some(format!("{}:{}", fourcc_text(t.group.as_u32()), t.name)),
                None => read_as(r, b, big),
            }
        }
        Reading::TagId => {
            let v = word(bytes.get(..n)?, big) as u32;
            match doc.tag(TagId(v)) {
                Some(t) => Some(format!("{v:#010x} {}:{}", fourcc_text(t.group.as_u32()), t.name)),
                None => read_as(r, bytes, big),
            }
        }
        _ => read_as(r, bytes, big),
    }
}

/// A group code's four characters (`weap`), from its word.
fn fourcc_text(g: u32) -> String {
    if g == u32::MAX {
        return "none".into();
    }
    g.to_be_bytes().iter().map(|&c| printable(c)).collect()
}

fn format_f32(x: f32) -> String {
    if x.is_finite() && x != 0.0 && (x.abs() >= 1e9 || x.abs() < 1e-6) {
        format!("{x:e}")
    } else {
        format!("{x}")
    }
}

/// The ASCII column's character for a byte.
pub fn printable(b: u8) -> char {
    if (0x20..0x7f).contains(&b) { b as char } else { '.' }
}

/// The bytes `text` writes as `r`; `room` is the selection's length for
/// text (it is padded with zeros to it, and cut to it).
pub fn write_as(r: Reading, text: &str, big: bool, room: usize) -> Result<Vec<u8>, String> {
    let t = text.trim();
    let int = |lo: i128, hi: i128| -> Result<u64, String> {
        let v = parse_int(t)?;
        if v < lo || v > hi {
            return Err(format!("{t} does not fit {}", r.label()));
        }
        Ok(v as u64)
    };
    Ok(match r {
        Reading::I8 => to_bytes(int(-128, 255)?, 1, big),
        Reading::U8 => to_bytes(int(0, 255)?, 1, big),
        Reading::I16 => to_bytes(int(-32768, 65535)?, 2, big),
        Reading::U16 => to_bytes(int(0, 65535)?, 2, big),
        Reading::I32 => to_bytes(int(-(1 << 31), u32::MAX.into())?, 4, big),
        Reading::U32 | Reading::TagId | Reading::StringId => to_bytes(int(0, u32::MAX.into())?, 4, big),
        Reading::I64 => to_bytes(int(-(1 << 63), u64::MAX.into())?, 8, big),
        Reading::U64 => to_bytes(int(0, u64::MAX.into())?, 8, big),
        Reading::F32 => {
            let x: f32 = t.parse().map_err(|_| format!("{t} is not a number"))?;
            to_bytes(u64::from(x.to_bits()), 4, big)
        }
        Reading::Angle => {
            let x: f32 = t
                .trim_end_matches('°')
                .trim()
                .parse()
                .map_err(|_| format!("{t} is not a number of degrees"))?;
            to_bytes(u64::from(x.to_radians().to_bits()), 4, big)
        }
        Reading::TagRef => {
            // `group:0x<datum>`, as read_as writes it.
            let (g, d) = t.split_once(':').ok_or("a reference is group:name or none")?;
            let g = g.as_bytes();
            if g.len() != 4 {
                return Err("a group is four characters".into());
            }
            let d = u32::try_from(parse_int(d)?).map_err(|_| format!("{d} is not a datum"))?;
            let mut out = to_bytes(u64::from(u32::from_be_bytes([g[0], g[1], g[2], g[3]])), 4, big);
            out.extend(to_bytes(u64::from(d), 4, big));
            out
        }
        Reading::FourCC => {
            let b = t.as_bytes();
            if b.len() != 4 || !t.is_ascii() {
                return Err("a fourcc is four ASCII characters".into());
            }
            to_bytes(u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])), 4, big)
        }
        Reading::Text => {
            if !text.is_ascii() {
                return Err("text is ASCII".into());
            }
            let room = room.max(1);
            let mut out = text.as_bytes().to_vec();
            out.truncate(room);
            out.resize(room, 0);
            out
        }
    })
}

/// The bytes `text` writes as `r` with the map's names: a string ID by
/// its string, a reference by `group:name` or `none`; else as
/// [`write_as`].
pub fn write_in(doc: &TagDoc, r: Reading, text: &str, big: bool, room: usize) -> Result<Vec<u8>, String> {
    let t = text.trim();
    match r {
        Reading::StringId if parse_int(t).is_err() => {
            let s = t.trim_matches('"');
            let v = doc.string_id(s).ok_or_else(|| format!("the map has no string {s:?}"))?;
            Ok(to_bytes(u64::from(v), 4, big))
        }
        Reading::TagRef if t.eq_ignore_ascii_case("none") => Ok(vec![0xff; 8]),
        Reading::TagRef if t.split_once(':').is_none_or(|(_, d)| parse_int(d).is_err()) => {
            let id = tag_api::find_tag(doc, t).ok_or_else(|| format!("no tag {t}"))?;
            let g = doc.tag(id).map_or(u32::MAX, |e| e.group.as_u32());
            let mut out = to_bytes(u64::from(g), 4, big);
            out.extend(to_bytes(u64::from(id.0), 4, big));
            Ok(out)
        }
        Reading::TagId if parse_int(t).is_err() => {
            let id = tag_api::find_tag(doc, t).ok_or_else(|| format!("no tag {t}"))?;
            Ok(to_bytes(u64::from(id.0), 4, big))
        }
        _ => write_as(r, text, big, room),
    }
}

/// An integer: decimal, `-` signed, or `0x` hex.
pub fn parse_int(t: &str) -> Result<i128, String> {
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t),
    };
    let v = match body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        Some(h) => i128::from_str_radix(&h.replace('_', ""), 16),
        None => body.replace('_', "").parse::<i128>(),
    }
    .map_err(|_| format!("{t} is not a whole number"))?;
    Ok(if neg { -v } else { v })
}

/// Hex text as bytes: `de ad`, `DEAD`, `0xde,0xad`, `de-ad`.
pub fn parse_hex(text: &str) -> Result<Vec<u8>, String> {
    let mut digits = String::new();
    for tok in text.split(|c: char| c.is_whitespace() || c == ',' || c == '-' || c == ':') {
        let tok = tok.strip_prefix("0x").or_else(|| tok.strip_prefix("0X")).unwrap_or(tok);
        digits.push_str(tok);
    }
    if digits.is_empty() {
        return Err("no hex digits".into());
    }
    if digits.len() % 2 == 1 {
        return Err("an odd number of hex digits".into());
    }
    (0..digits.len())
        .step_by(2)
        .map(|k| u8::from_str_radix(&digits[k..k + 2], 16).map_err(|_| format!("{:?} is not hex", &digits[k..k + 2])))
        .collect()
}

/// The new byte when the nibble `digit` is typed into `old`.
pub fn type_nibble(old: u8, high: bool, digit: u8) -> u8 {
    if high { (old & 0x0f) | (digit << 4) } else { (old & 0xf0) | (digit & 0x0f) }
}

// ---- Find ----

/// What a find looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindMode {
    Hex,
    Text,
    Value(Reading),
}

impl FindMode {
    pub const ALL: [FindMode; 8] = [
        FindMode::Hex,
        FindMode::Text,
        FindMode::Value(Reading::I32),
        FindMode::Value(Reading::U32),
        FindMode::Value(Reading::F32),
        FindMode::Value(Reading::StringId),
        FindMode::Value(Reading::TagRef),
        FindMode::Value(Reading::TagId),
    ];

    /// The id `tag.bytes`'s `find_as` takes: `hex`, `text` or a reading's.
    pub fn id(self) -> &'static str {
        match self {
            FindMode::Hex => "hex",
            FindMode::Text => "text",
            FindMode::Value(r) => r.id(),
        }
    }

    pub fn by_id(id: &str) -> Option<FindMode> {
        match id {
            "hex" => Some(FindMode::Hex),
            "text" => Some(FindMode::Text),
            other => Reading::by_id(other).filter(|r| *r != Reading::Text).map(FindMode::Value),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FindMode::Hex => "hex",
            FindMode::Text => "text",
            FindMode::Value(r) => r.label(),
        }
    }
}

/// The bytes a find query looks for.
pub fn needle(doc: &TagDoc, mode: FindMode, text: &str, big: bool) -> Result<Vec<u8>, String> {
    match mode {
        FindMode::Hex => parse_hex(text),
        FindMode::Text if text.is_empty() => Err("no text".into()),
        FindMode::Text => Ok(text.as_bytes().to_vec()),
        FindMode::Value(r) => write_in(doc, r, text, big, 0),
    }
}

/// Every place `needle` starts in `hay`, at most `cap`.
pub fn find_all(hay: &[u8], needle: &[u8], cap: usize) -> Vec<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    hay.windows(needle.len())
        .enumerate()
        .filter(|(_, w)| *w == needle)
        .map(|(k, _)| k)
        .take(cap)
        .collect()
}

/// The next hit after `from` (before it, going back), wrapping round.
pub fn next_hit(hits: &[usize], from: usize, forward: bool) -> Option<usize> {
    if forward {
        hits.iter().copied().find(|&h| h > from).or_else(|| hits.first().copied())
    } else {
        hits.iter().rev().copied().find(|&h| h < from).or_else(|| hits.last().copied())
    }
}

// ---- Go to ----

/// Where **Go to** lands, as an offset from the tag's start: `40` and
/// `0x40` are hex offsets, `+10`/`-10` move from `cursor`, an address at or
/// past the tag's start is taken as one, and anything else is a field
/// path (`parts[1].value`).
pub fn go_to(map: &ByteMap, cursor: u32, text: &str) -> Result<u32, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("an offset, an address or a field path".into());
    }
    let hex = |s: &str| {
        let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
        u32::from_str_radix(s, 16).ok()
    };
    let out = if let Some(rest) = t.strip_prefix('+') {
        hex(rest).map(|d| cursor.saturating_add(d))
    } else if let Some(rest) = t.strip_prefix('-') {
        hex(rest).map(|d| cursor.saturating_sub(d))
    } else if let Some(v) = hex(t) {
        Some(if map.size > 0 && v >= map.base && map.in_tag(v) { v - map.base } else { v })
    } else {
        map.by_path(t).map(|i| map.offset(map.nodes[i].address))
    };
    match out {
        Some(o) if o < map.size.max(1) => Ok(o),
        Some(o) => Err(format!("{o:#x} is past the tag's {:#x} bytes", map.size)),
        None => Err(format!("no field {t}")),
    }
}

// ---- Copy ----

/// Bytes as `DE AD BE EF`.
pub fn hex_text(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

/// Bytes as a C array named `name`, twelve to a line.
pub fn c_array(b: &[u8], name: &str) -> String {
    let mut out = format!("unsigned char {name}[{}] = {{\n", b.len());
    for line in b.chunks(12) {
        let row: Vec<String> = line.iter().map(|x| format!("0x{x:02X}")).collect();
        out.push_str("    ");
        out.push_str(&row.join(", "));
        out.push_str(",\n");
    }
    out.push_str("};\n");
    out
}

/// A C identifier from a field path: `parts[1].item` → `parts_1_item`.
pub fn c_name(path: &str) -> String {
    let mut s: String = path
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches('_').to_owned();
    match s.chars().next() {
        None => "bytes".into(),
        Some(c) if c.is_ascii_digit() => format!("b_{s}"),
        Some(_) => s,
    }
}

// ---- Diff ----

/// The runs where `now` differs from `file`: `(offset, len)` from the start.
pub fn diff_runs(now: &[u8], file: &[u8]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (k, (a, b)) in now.iter().zip(file).enumerate() {
        if a == b {
            continue;
        }
        match out.last_mut() {
            Some((s, n)) if *s + *n == k as u32 => *n += 1,
            _ => out.push((k as u32, 1)),
        }
    }
    out
}

// ---- Writes ----

/// The lens's write of `bytes` at `address`, through the tag editor's own
/// command (one undo step, or merged into the last one by `merge`: the
/// two nibbles of one typed byte).
pub fn write(tag: TagId, address: u32, bytes: Vec<u8>, label: String, merge: Option<u64>) -> TagAction {
    TagAction::Write(TagWrite { tag, address, bytes, label, merge })
}

/// The undo label of a write: the field it starts in, else the offset.
pub fn write_label(map: &ByteMap, address: u32) -> String {
    match map.leaf_at(address) {
        Some(i) => format!("{} (bytes)", map.nodes[i].path),
        None => format!("bytes +{:#x}", map.offset(address)),
    }
}

/// Why the shown tag's bytes may not be written, if they may not.
pub fn refusal(doc: &TagDoc, tag: TagId) -> Option<&'static str> {
    doc.refusal(tag)
}

// ---- One address, the path bar and the three values ----

/// The storage region of `tag`'s bytes: a structure BSP's own, else the
/// map's metadata.
pub fn region_of(doc: &TagDoc, tag: TagId) -> Region {
    doc.tag(tag).and_then(|t| t.bsp).map_or(Region::Metadata, |b| Region::Bsp(b.space))
}

/// One crumb of the path bar: the node it selects and its words
/// (`Sequences 59`, `12 reticle_sniper`, `First bitmap index`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crumb {
    pub node: usize,
    pub text: String,
}

impl ByteMap {
    /// The node a [`FieldPath`] names: a field or an element by its path,
    /// a data reference's bytes by `path#data`.
    pub fn by_field_path(&self, path: &FieldPath) -> Option<usize> {
        if path.is_data() {
            let field = path.field();
            return self.nodes.iter().position(|n| n.kind == NodeKind::Payload && n.path == field);
        }
        self.by_path(path.as_str())
    }

    /// Node `i`'s [`FieldAddr`]: its path (with `#data` for a data
    /// reference's bytes) and the bytes it covers.
    pub fn addr(&self, i: usize, region: Region) -> Option<FieldAddr> {
        let n = self.nodes.get(i)?;
        let path = FieldPath::new(n.path.clone());
        let path = if n.kind == NodeKind::Payload { path.data() } else { path };
        Some(FieldAddr { tag: self.tag?, path, region, at: n.address, len: n.len })
    }

    /// A data reference's other half: a data field's bytes, or the data
    /// field of its bytes. None for any other node, or a data field with
    /// no bytes here.
    pub fn data_pair(&self, i: usize) -> Option<usize> {
        let n = self.nodes.get(i)?;
        match n.kind {
            NodeKind::Field if matches!(n.field().map(|f| &f.kind), Some(Kind::Data)) => self
                .nodes
                .get(i + 1)
                .filter(|p| n.has_children(i) && p.kind == NodeKind::Payload)
                .map(|_| i + 1),
            NodeKind::Payload => self.by_path(&n.path),
            _ => None,
        }
    }

    /// The path bar's crumbs down to node `i`: a list reads its name and
    /// count, an element its index and title, a field its name in words.
    /// A data reference's bytes end on the field's crumb.
    pub fn crumbs(&self, doc: &TagDoc, tag: TagId, i: usize) -> Vec<Crumb> {
        self.ancestors(i)
            .into_iter()
            .filter(|&k| self.nodes[k].kind != NodeKind::Payload)
            .map(|k| Crumb { node: k, text: self.words(doc, tag, k) })
            .collect()
    }

    /// Node `k` in words, as the tree and the path bar name it.
    pub fn words(&self, doc: &TagDoc, tag: TagId, k: usize) -> String {
        let n = &self.nodes[k];
        match n.kind {
            NodeKind::Element => element_words(n.index, &value_text(doc, tag, n)),
            NodeKind::Payload => "Data".to_owned(),
            NodeKind::Field => {
                let name = n.field().map_or_else(|| crate::fields::row::words(&n.label), crate::fields::row::label);
                match n.field().map(|f| &f.kind) {
                    Some(Kind::Block(_)) => format!("{name} {}", n.count),
                    _ => name,
                }
            }
        }
    }
}

/// An element's words: `12 reticle_sniper`, or `12` with no title.
pub fn element_words(index: usize, title: &str) -> String {
    if title.is_empty() { index.to_string() } else { format!("{index} {title}") }
}

/// The change run **change ›** (`forward`) or **‹ change** goes to from
/// the cursor: the first run starting past it, or the last ending at or
/// before it. None at either end. `runs` are `(offset, len)` by offset.
pub fn step_change(runs: &[(u32, u32)], cursor: u32, forward: bool) -> Option<(u32, u32)> {
    if forward {
        runs.iter().copied().find(|&(o, _)| o > cursor)
    } else {
        runs.iter().copied().rev().find(|&(o, n)| o.saturating_add(n) <= cursor)
    }
}

/// A field's three values (docs/apps/studio/bytes-lens.md, "How it
/// works"): Disc, the map as shipped; Saved, with the enabled packages;
/// Draft, what the tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Values {
    pub disc: Option<String>,
    pub saved: Option<String>,
    pub draft: String,
}

/// The three values of a field node; none for an element, a payload, a
/// list, a data reference or padding.
pub fn values(doc: &TagDoc, tag: TagId, node: &Node) -> Option<Values> {
    let f = node.field()?;
    if matches!(f.kind, Kind::Block(_) | Kind::Data | Kind::Pad { .. }) {
        return None;
    }
    let w = f.kind.width();
    let element = node.element;
    let line = |b: &[u8]| json_line(&tag_api::value_of(doc, tag, element, f, b));
    // The map as shipped, under the packages' patches.
    let disc = doc.element_origin(tag, element).ok().and_then(|from| doc.read_disc(tag, from + f.offset, w)).map(|b| line(&b));
    let saved = saved_bytes(doc, tag, element, f.offset, w).map(|b| line(&b));
    let draft = doc.read(tag, node.address, w)?;
    Some(Values { disc, saved, draft: line(draft.as_slice()) })
}

/// The Saved bytes of a field: the disc's with the enabled packages'
/// patches. The loaded file is the baseline a tag's draft is compared
/// with (`fields::row::unsaved`), so it is Saved here; lane A's change
/// records (`tag_changes::Record::saved`) answer it per field.
fn saved_bytes(doc: &TagDoc, tag: TagId, element: u32, offset: u32, len: u32) -> Option<Vec<u8>> {
    doc.read_origin(tag, element, offset, len).ok().flatten().map(<[u8]>::to_vec)
}

/// The change runs of a tag's bytes, `(offset, len)` from its start: the
/// runs that differ from the loaded file. Lane A's change records replace
/// this with one run per changed field.
pub fn change_runs(doc: &TagDoc, map: &ByteMap) -> Vec<(u32, u32)> {
    let Some(tag) = map.tag else {
        return Vec::new();
    };
    match (doc.read(tag, map.base, map.size), doc.read_source(tag, map.base, map.size)) {
        (Some(now), Some(file)) => diff_runs(&now, file),
        _ => Vec::new(),
    }
}

// ---- tag.bytes ----

/// Bytes a `tag.bytes` range gives at most.
pub const RANGE_MAX: u32 = 0x10000;
/// Fields a `tag.bytes` answer lists at most.
pub const FIELDS_MAX: usize = 2000;
/// Hits a `tag.bytes` find lists at most.
pub const HITS_MAX: usize = 1000;

/// What `tag.bytes` asks for beyond an element's or a field's bytes.
#[derive(Clone, Debug, Default)]
pub struct Query<'a> {
    /// An element or a field (`tag_api::bytes_of`), when `range` is none.
    pub path: &'a str,
    /// A range from the tag's start: the offset and the length (to the
    /// tag's end, at most [`RANGE_MAX`]).
    pub range: Option<(u32, Option<u32>)>,
    /// List the fields over the bytes, as the lens tints them.
    pub fields: bool,
    /// Read the bytes at this offset from the tag's start as every type.
    pub at: Option<u32>,
    pub big: bool,
    /// Find this in the whole tag, read as the mode.
    pub find: Option<(&'a str, FindMode)>,
}

/// `tag.bytes`: the bytes of an element, a field or a range, with what
/// the Bytes lens shows of them: `{address, offset, size, hex, file_hex,
/// spans, changed: [{offset, len}]}`, plus `fields` (`[{offset, len,
/// path, tone, type, value, target?, tag?}]`, `fields_truncated`),
/// `readings` (`{at, big, field, values: {<reading>: text}}`) and
/// `find` (`{hits, truncated}`) when asked. Offsets in `spans`,
/// `changed` and `fields` are from `address`; `readings.at` and the hits
/// are from the tag's start.
pub fn bytes_json(doc: &TagDoc, tag: TagId, q: &Query) -> Result<Value, String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    let (base, tag_size) = (t.address, t.size);
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let mut out = match q.range {
        Some((offset, len)) => {
            if offset >= tag_size {
                return Err(format!("+{offset:#x} is past the tag's {tag_size:#x} bytes"));
            }
            let len = len.unwrap_or(RANGE_MAX).min(RANGE_MAX).min(tag_size - offset);
            if len == 0 {
                return Err("len: at least one byte".into());
            }
            let address = base + offset;
            let now = doc.read(tag, address, len).ok_or("outside the tag's address space")?;
            let file = doc.read_source(tag, address, len);
            serde_json::json!({
                "address": address,
                "size": len,
                "hex": hex(&now),
                "file_hex": file.map(hex),
                "spans": [],
            })
        }
        None if FieldPath::new(q.path).is_data() => data_bytes(doc, tag, FieldPath::new(q.path).field())?,
        None => tag_api::bytes_of(doc, tag, q.path)?,
    };
    let address = out["address"].as_u64().unwrap_or_default() as u32;
    let size = out["size"].as_u64().unwrap_or_default() as u32;
    out["offset"] = serde_json::json!(address.wrapping_sub(base));
    let changed: Vec<Value> = match (doc.read(tag, address, size), doc.read_source(tag, address, size)) {
        (Some(now), Some(file)) => diff_runs(&now, file)
            .into_iter()
            .map(|(o, n)| serde_json::json!({ "offset": o, "len": n }))
            .collect(),
        _ => Vec::new(),
    };
    out["changed"] = Value::Array(changed);
    if !q.fields && q.at.is_none() && q.find.is_none() {
        return Ok(out);
    }
    let map = ByteMap::build(doc, tag);
    if q.fields {
        let mut fields = Vec::new();
        let mut truncated = false;
        for i in map.leaves_in(address, size) {
            if fields.len() >= FIELDS_MAX {
                truncated = true;
                break;
            }
            let n = &map.nodes[i];
            let mut f = serde_json::json!({
                "offset": i64::from(n.address) - i64::from(address),
                "len": n.len,
                "path": n.path,
                "tone": n.tone().id(),
                "type": n.type_label(),
                "value": value_text(doc, tag, n),
            });
            if let Some(target) = n.target {
                f["target"] = serde_json::json!({ "offset": map.offset(target), "count": n.count });
            }
            if let Some(bytes) = doc.read(tag, n.address, n.len)
                && let Some(id) = reference_target(doc, n, &bytes)
                && let Some(e) = doc.tag(id)
            {
                f["tag"] = serde_json::json!(format!("{}:{}", fourcc_text(e.group.as_u32()), e.name));
            }
            fields.push(f);
        }
        out["fields"] = Value::Array(fields);
        out["fields_truncated"] = serde_json::json!(truncated || map.truncated);
    }
    if let Some(at) = q.at {
        if at >= tag_size {
            return Err(format!("at: +{at:#x} is past the tag's {tag_size:#x} bytes"));
        }
        let bytes = doc.read(tag, base + at, (tag_size - at).min(64)).unwrap_or_default();
        let mut values = serde_json::Map::new();
        for r in Reading::ALL {
            let text = if r == Reading::Text { read_as(r, &bytes, q.big) } else { read_in(doc, r, &bytes, q.big) };
            values.insert(r.id().to_owned(), text.map_or(Value::Null, Value::String));
        }
        let field = map.leaf_at(base + at).map(|i| map.nodes[i].path.clone());
        out["readings"] = serde_json::json!({ "at": at, "big": q.big, "field": field, "values": values });
    }
    if let Some((text, mode)) = q.find {
        let needle = needle(doc, mode, text, q.big).map_err(|e| format!("find: {e}"))?;
        let hay = doc.read(tag, base, tag_size).ok_or("outside the tag's address space")?;
        let hits = find_all(&hay, &needle, HITS_MAX + 1);
        let truncated = hits.len() > HITS_MAX;
        out["find"] = serde_json::json!({
            "hits": hits.into_iter().take(HITS_MAX).collect::<Vec<_>>(),
            "truncated": truncated,
        });
    }
    Ok(out)
}

/// `tag.bytes` of `path#data`: a data reference's bytes (at most
/// [`RANGE_MAX`]) rather than its descriptor.
fn data_bytes(doc: &TagDoc, tag: TagId, path: &str) -> Result<Value, String> {
    let (at, _, f) = tag_api::resolve(doc, tag, path)?;
    if !matches!(f.kind, Kind::Data) {
        return Err(format!("{path} is not a data reference: #data names a data reference's bytes"));
    }
    let (n, start) = doc.pair(tag, at + f.offset).ok_or("the data reference points outside the map")?;
    let size = n.min(RANGE_MAX);
    let now = if size == 0 { Vec::new() } else { doc.read(tag, start, size).ok_or("the data's bytes are outside the map")? };
    let file = if size == 0 { Some(&[][..]) } else { doc.read_source(tag, start, size) };
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    Ok(serde_json::json!({
        "address": start,
        "size": size,
        "hex": hex(&now),
        "file_hex": file.map(hex),
        "spans": [],
    }))
}

#[cfg(test)]
#[path = "byte_map_tests.rs"]
mod tests;
