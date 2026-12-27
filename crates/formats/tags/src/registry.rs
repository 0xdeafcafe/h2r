//! The field registry: every byte of every group's root and block elements
//! as a labelled, typed field, for editors (`h2studio`'s tag editor).
//!
//! Two sources merge here:
//!
//! - [`crate::schema`] gives the structure of every group seen on the
//!   retail disc: element sizes, blocks and data references with their
//!   child layouts, tag references, datums, string IDs and raw pointers.
//!   It has no names.
//! - [`crate::defs`] gives typed, named definitions for the groups the
//!   converters use (integers, floats, enums, flags, embedded structs),
//!   with the evidence for each name.
//!
//! Where a definition describes the bytes, its fields are used (and its
//! names, unless the name is only its type and offset, `string_1c`). Where
//! the schema knows a layout-dependent field the definition does not, the
//! schema's type is used. Every byte nothing describes becomes an
//! unnamed field labelled by its offset (`+0x14`), in words where the
//! alignment allows, so an editor can still show and change it. Unnamed
//! fields are marked ([`Field::named`] false) so names can grow.
//!
//! Field names, descriptions and their evidence come from the checked-in definitions.
pub use crate::defs::{FieldView, Title, Unit};
use crate::defs::{self, Defs, Kind as DefKind, StructDef};
use crate::repo::TagFormat;
use crate::schema::{self, Schema};
use map::FourCC;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

#[cfg(test)]
mod tests;

/// Read a fixed text field up to its first NUL. Some retail strings have
/// non-zero bytes after the terminator, which are outside the visible name.
pub fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Write printable ASCII, a terminating NUL and enough zeros to fill the field.
pub fn text_bytes(text: &str, len: u32) -> Result<Vec<u8>, String> {
    if let Some(c) = text.chars().find(|c| !(' '..='~').contains(c)) {
        return Err(format!("{c:?} cannot be stored: plain letters, digits and punctuation only"));
    }
    let most = len.checked_sub(1).ok_or("No room for a terminator")? as usize;
    if text.len() > most {
        return Err(format!("At most {most} characters"));
    }
    let mut out = text.as_bytes().to_vec();
    out.resize(len as usize, 0);
    Ok(out)
}

/// The root layouts of a group with engine extensions
/// (docs/formats/tags/tag-definitions.md, "Engine extensions").
#[derive(Clone, Debug)]
struct Extended {
    retail: Arc<Layout>,
    /// Of each format that has an area of its own.
    own: Vec<(TagFormat, Arc<Layout>)>,
}

/// Every group's root layout.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    /// Where a group has engine extensions, to the end of the last:
    /// [`Self::root`] is a tag's own.
    pub groups: BTreeMap<FourCC, Arc<Layout>>,
    /// The roots of the groups that have engine extensions.
    extended: BTreeMap<FourCC, Extended>,
    /// Definition fields dropped because the schema types the same bytes
    /// otherwise (`group+0xoffset: why`). Empty while the definitions
    /// agree with the schema (checked by a test).
    pub conflicts: Vec<String>,
}

/// One element layout: fields tiling `0..size` with no gap or overlap.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The definition's name for the element, else the group or the
    /// block's field name.
    pub name: String,
    pub size: u32,
    pub align: u32,
    pub fields: Vec<Field>,
    /// The definition's `title=`: the kind in words for a group, or the
    /// element field that titles each element of a block.
    pub title: Option<Title>,
    /// The `title="..."` of each embedded struct, by [`Field::section`]
    /// path (`unit.obje`). A struct without one is not listed.
    pub section_titles: BTreeMap<String, String>,
    /// The `doc="..."` of each embedded struct's line, by
    /// [`Field::section`] path: the note a form shows over the section's
    /// fields. A struct without one is not listed.
    pub section_notes: BTreeMap<String, String>,
}

/// One field of a [`Layout`].
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Byte offset in the element.
    pub offset: u32,
    /// The label: our name, or the field's type and offset when unnamed.
    pub name: String,
    /// The embedded structs the field sits in (`unit.obje`), empty at the
    /// element's top level.
    pub section: String,
    /// Whether `name` says what the field is (from a definition), not only
    /// where it is.
    pub named: bool,
    /// Named storage belonging to the cache format, preserved on edits.
    pub reserved: bool,
    pub kind: Kind,
    /// The definition's note: what it means and the evidence.
    pub meaning: String,
    /// Editor description from the definition.
    pub doc: Option<String>,
    /// When a live write shows: the field's own `applies=`, else the
    /// nearest one declared on the `block`, `struct` or `group` line above
    /// it, else `None`.
    pub applies: Option<&'static str>,
    /// The definition's `label="..."`, when the derived label is wrong.
    pub label: Option<String>,
    /// The definition's `unit=` of a numeric field.
    pub unit: Option<Unit>,
    /// The definition's `axes=`: one component letter per array element.
    pub axes: Vec<String>,
    /// The definition's `view=`: how a rich editor shows the field.
    pub view: Option<FieldView>,
    /// The definition's `min=`, `max=`, `step=`, in the unit the field is
    /// shown in (degrees for an angle).
    pub range: Option<defs::Range>,
}

impl Field {
    /// Why an editor must leave this storage untouched.
    pub fn storage_refusal(&self) -> Option<&'static str> {
        self.reserved.then_some("Reserved cache data. The editor preserves these bytes.")
    }
}

/// A field's type, as an editor shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// One fixed-width text value, including room for the terminating NUL.
    Text { len: u32 },
    /// `count` integers of 1, 2 or 4 bytes.
    Int { bytes: u8, signed: bool, count: u32 },
    /// `count` IEEE singles, with how to show them.
    Float { count: u32, hint: Hint },
    /// Enumeration; `values[i]` names value `i`.
    Enum { bytes: u8, values: Vec<String> },
    /// Flag bits; `bits[i]` names bit `i` (`_` or missing: unnamed).
    Flags { bytes: u8, bits: Vec<String> },
    /// 4 bytes: a string ID.
    StringId,
    /// 8 bytes: group, then datum; `groups` the allowed groups (empty: any).
    TagRef { groups: Vec<FourCC> },
    /// 4 bytes: a bare datum of a tag of `groups` (empty: any).
    Datum { groups: Vec<FourCC> },
    /// 8 bytes: count and address of elements of the child layout.
    Block(Arc<Layout>),
    /// 8 bytes: byte length and address of bytes.
    Data,
    /// 4 bytes: a raw-resource pointer.
    Raw,
    /// 4 bytes: the byte length of the raw resource at `of`.
    RawSize { of: u32 },
    /// 4 bytes of packed data that can look like an address.
    Word,
    /// 12 bytes: a scenario BSP descriptor.
    Bsp,
    /// Padding: zero everywhere and read by nothing found.
    Pad { len: u32 },
    /// 1, 2 or 4 bytes nothing describes yet: an editor guesses how to
    /// show them from the value.
    Unknown { len: u32 },
}

/// How to show a float array, from its name and note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    Plain,
    /// Radians, shown in degrees.
    Angle,
    /// Red, green, blue in `0..1`.
    Colour,
    /// A lower and an upper bound.
    Bounds,
}

impl Kind {
    /// Bytes the field occupies.
    pub fn width(&self) -> u32 {
        match self {
            Kind::Int { bytes, count, .. } => u32::from(*bytes) * count,
            Kind::Float { count, .. } => 4 * count,
            Kind::Enum { bytes, .. } | Kind::Flags { bytes, .. } => u32::from(*bytes),
            Kind::StringId | Kind::Datum { .. } | Kind::Raw | Kind::RawSize { .. } | Kind::Word => {
                4
            }
            Kind::TagRef { .. } | Kind::Block(_) | Kind::Data => 8,
            Kind::Bsp => 12,
            Kind::Text { len } | Kind::Pad { len } | Kind::Unknown { len } => *len,
        }
    }

    /// A short type label (`f32[3]`, `enum16`, `tagref`, ...).
    pub fn label(&self) -> String {
        let n = |c: u32| {
            if c == 1 {
                String::new()
            } else {
                format!("[{c}]")
            }
        };
        match self {
            Kind::Int {
                bytes,
                signed,
                count,
            } => format!(
                "{}{}{}",
                if *signed { "i" } else { "u" },
                bytes * 8,
                n(*count)
            ),
            Kind::Text { len } => format!("char[{len}]"),
            Kind::Float { count, hint } => match hint {
                Hint::Plain => format!("f32{}", n(*count)),
                Hint::Angle => format!("angle{}", n(*count)),
                Hint::Colour => "colour".into(),
                Hint::Bounds => "bounds".into(),
            },
            Kind::Enum { bytes, .. } => format!("enum{}", bytes * 8),
            Kind::Flags { bytes, .. } => format!("flags{}", bytes * 8),
            Kind::StringId => "string id".into(),
            Kind::TagRef { .. } => "tagref".into(),
            Kind::Datum { .. } => "datum".into(),
            Kind::Block(l) => format!("block {:#x}", l.size),
            Kind::Data => "data".into(),
            Kind::Raw => "raw".into(),
            Kind::RawSize { .. } => "raw size".into(),
            Kind::Word => "word".into(),
            Kind::Bsp => "bsp".into(),
            Kind::Pad { len } => format!("pad {len:#x}"),
            Kind::Unknown { len } => format!("? {len}"),
        }
    }

    /// The field holds an address, a count of a block or a resource size:
    /// changing it by hand would corrupt the map, so editors show it only.
    pub fn is_structural(&self) -> bool {
        matches!(
            self,
            Kind::Block(_) | Kind::Data | Kind::Raw | Kind::RawSize { .. } | Kind::Bsp
        )
    }
}

/// Bytes of the registry by what labels them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Fields with a name from a definition.
    pub named: u64,
    /// Fields whose type is known (a reference, string ID, block) but not
    /// their role.
    pub typed: u64,
    /// Padding.
    pub pad: u64,
    /// Bytes nothing describes.
    pub unknown: u64,
    /// Fields named, counted once per field.
    pub named_fields: u64,
    /// Fields not named, counted once per field.
    pub unnamed_fields: u64,
}

impl Coverage {
    pub fn add(&mut self, o: &Coverage) {
        self.named += o.named;
        self.typed += o.typed;
        self.pad += o.pad;
        self.unknown += o.unknown;
        self.named_fields += o.named_fields;
        self.unnamed_fields += o.unnamed_fields;
    }
    pub fn total(&self) -> u64 {
        self.named + self.typed + self.pad + self.unknown
    }
}

/// The fields of `layout` (the element `def` defines) in display order:
/// byte order, with each top-level field whose definition says
/// `beside=<field>` moved right after that field ([`StructDef::display_order`]).
/// The fields of `def`'s engine extension areas ([`StructDef::retail`]) are
/// left out unless `extension` names the format of a tag that has one, and
/// then only that format's area is listed. Indices into `layout.fields`.
/// Without a definition, every field in byte order.
pub fn display_order(layout: &Layout, def: Option<&StructDef>, extension: Option<crate::repo::TagFormat>) -> Vec<usize> {
    let cut = def.and_then(|d| d.retail);
    let shown = |f: &Field| match (def, cut) {
        (Some(d), Some(r)) if f.offset >= r => extension.is_some_and(|x| d.in_extension(x, f.offset)),
        _ => true,
    };
    let beside = |f: &Field| -> Option<&str> {
        if !f.section.is_empty() {
            return None;
        }
        def?.field(&f.name)?.beside.as_deref()
    };
    let mut out = Vec::with_capacity(layout.fields.len());
    for (i, f) in layout.fields.iter().enumerate() {
        if !shown(f) || beside(f).is_some() {
            continue;
        }
        out.push(i);
        if !f.section.is_empty() {
            continue;
        }
        out.extend(
            layout
                .fields
                .iter()
                .enumerate()
                .filter(|(_, g)| shown(g) && beside(g) == Some(f.name.as_str()))
                .map(|(j, _)| j),
        );
    }
    out
}

impl Layout {
    /// Flatten one text definition without supplying a pointer schema.
    pub fn from_definition(definition: &StructDef) -> Self {
        merge(
            &definition.name,
            Some(definition),
            None,
            None,
            &mut Vec::new(),
        )
    }

    /// The part of a root that ends at `end`, where no field crosses it.
    fn upto(&self, end: u32) -> Self {
        let mut part = self.clone();
        part.fields.retain(|f| f.offset < end);
        part.size = end;
        part
    }

    /// The field at `offset` exactly.
    pub fn field_at(&self, offset: u32) -> Option<&Field> {
        self.fields
            .binary_search_by_key(&offset, |f| f.offset)
            .ok()
            .map(|i| &self.fields[i])
    }

    /// The field covering byte `offset`.
    pub fn field_covering(&self, offset: u32) -> Option<&Field> {
        let i = self.fields.partition_point(|f| f.offset <= offset);
        let f = self.fields.get(i.checked_sub(1)?)?;
        (offset < f.offset + f.kind.width()).then_some(f)
    }

    /// Bytes by label, this element and every block's element once
    /// (a block counts its 8 bytes and its element's layout).
    pub fn coverage(&self) -> Coverage {
        let mut c = Coverage::default();
        for f in &self.fields {
            let w = u64::from(f.kind.width());
            match &f.kind {
                Kind::Pad { .. } => c.pad += w,
                Kind::Unknown { .. } => c.unknown += w,
                _ if f.named => c.named += w,
                _ => c.typed += w,
            }
            if matches!(f.kind, Kind::Pad { .. }) {
                continue;
            }
            if f.named {
                c.named_fields += 1;
            } else {
                c.unnamed_fields += 1;
            }
            if let Kind::Block(child) = &f.kind {
                c.add(&child.coverage());
            }
        }
        c
    }

    /// A fresh element: zero, with every tag reference, datum and string
    /// ID null (`0xffffffff` datums; string ID 0 is the empty string).
    pub fn blank(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.size as usize];
        for f in &self.fields {
            let at = f.offset as usize;
            match f.kind {
                Kind::TagRef { .. } => out[at..at + 8].fill(0xff),
                Kind::Datum { .. } => out[at..at + 4].fill(0xff),
                _ => {}
            }
        }
        out
    }
}

impl Registry {
    /// The built-in schema merged with the built-in definitions.
    pub fn builtin() -> &'static Registry {
        static R: OnceLock<Registry> = OnceLock::new();
        R.get_or_init(|| Registry::build(Schema::builtin(), Defs::builtin()))
    }

    /// Merge `schema` with `defs`. Every group of either gets a layout.
    pub fn build(schema: &Schema, defs: &Defs) -> Registry {
        let mut r = Registry::default();
        let mut groups: Vec<FourCC> = schema.groups.keys().copied().collect();
        groups.extend(defs.groups.keys().copied());
        groups.sort();
        groups.dedup();
        for g in groups {
            let name = defs::fourcc_text(g);
            let layout = merge(
                &name,
                defs.groups.get(&g),
                schema.groups.get(&g),
                None,
                &mut r.conflicts,
            );
            // A definition the schema disagrees with laid nothing out.
            if let Some(def) = defs.groups.get(&g).filter(|d| d.retail.is_some() && d.size == layout.size) {
                let cut = |format| Arc::new(layout.upto(def.root_len(format)));
                let own = defs::EXTENSION_FORMATS.into_iter().filter(|f| def.extension_end(*f).is_some());
                r.extended.insert(g, Extended { retail: cut(TagFormat::Halo2), own: own.map(|f| (f, cut(f))).collect() });
            }
            r.groups.insert(g, Arc::new(layout));
        }
        r
    }

    /// The root layout of `group`, to the end of its last engine extension.
    pub fn group(&self, group: FourCC) -> Option<&Arc<Layout>> {
        self.groups.get(&group)
    }

    /// The root layout of a tag of `group` in `format`: past the retail root
    /// it goes on only through the format's own engine extension. What lies
    /// past a root is another list's or another tag's.
    pub fn root(&self, group: FourCC, format: TagFormat) -> Option<&Arc<Layout>> {
        match self.extended.get(&group) {
            Some(e) => Some(e.own.iter().find(|(f, _)| *f == format).map_or(&e.retail, |(_, l)| l)),
            None => self.group(group),
        }
    }

    /// Every group's coverage, summed.
    pub fn coverage(&self) -> Coverage {
        let mut c = Coverage::default();
        for l in self.groups.values() {
            c.add(&l.coverage());
        }
        c
    }
}

/// One definition field with its offset from the element start and the
/// embedded structs it sits in.
struct Leaf<'a> {
    at: u32,
    section: String,
    def: &'a defs::FieldDef,
    doc: Option<String>,
    meaning: String,
    /// The field's `applies=`, else the nearest declared above it.
    applies: Option<&'static str>,
}

/// What [`flatten`] collects.
#[derive(Default)]
struct Flat<'a> {
    leaves: Vec<Leaf<'a>>,
    titles: BTreeMap<String, String>,
    notes: BTreeMap<String, String>,
}

fn evidence(context: &str, leaf: &str) -> String {
    match (context, leaf) {
        ("", text) | (text, "") => text.to_owned(),
        _ => format!("{context}\n{leaf}"),
    }
}

/// `inherit` is the `applies=` declared above `s` (its embedding line and
/// whatever encloses that); `s`'s own header is nearer to its fields.
fn flatten<'a>(
    s: &'a StructDef,
    base: u32,
    section: &str,
    context: Option<&str>,
    context_evidence: &str,
    inherit: Option<&'static str>,
    out: &mut Flat<'a>,
) {
    let here = s.applies.or(inherit);
    for f in &s.fields {
        let doc = match (context, f.doc.as_deref()) {
            (Some(outer), Some(inner)) => Some(format!("{outer} {inner}")),
            (outer, inner) => outer.or(inner).map(str::to_owned),
        };
        if let DefKind::Struct(sub) = &f.kind {
            let sec = if section.is_empty() {
                f.name.clone()
            } else {
                format!("{section}.{}", f.name)
            };
            let note = if f.doc.is_some() && !f.meaning.is_empty() {
                evidence(context_evidence, &format!("{sec}: {}", f.meaning))
            } else {
                context_evidence.to_owned()
            };
            if let Some(Title::Text(t)) = &sub.title {
                out.titles.insert(sec.clone(), t.clone());
            }
            if let Some(note) = f.doc.as_deref().filter(|d| !d.is_empty()) {
                out.notes.insert(sec.clone(), note.to_owned());
            }
            flatten(
                sub,
                base + f.offset,
                &sec,
                doc.as_deref(),
                &note,
                f.applies.or(here),
                out,
            );
        } else {
            out.leaves.push(Leaf {
                applies: f.applies.or(here),
                at: base + f.offset,
                section: section.to_owned(),
                def: f,
                doc,
                meaning: evidence(context_evidence, &f.meaning),
            });
        }
    }
}

/// Whether a definition field of `kind` can stand for the schema's `s`.
fn compatible(kind: &DefKind, s: &schema::Field) -> bool {
    use schema::Field as S;
    matches!(
        (kind, s),
        (DefKind::Block(_) | DefKind::Data { .. }, S::Block(_))
            | (DefKind::TagRef { .. }, S::TagRef)
            | (DefKind::Datum { .. }, S::TagId)
            | (DefKind::StringId, S::StringId)
            | (DefKind::Raw, S::Raw)
            | (DefKind::RawSize { .. }, S::RawSize(_))
            | (DefKind::Word, S::Word)
            | (DefKind::NodeData, S::NodeData)
            | (DefKind::Bsp, S::Bsp)
    )
}

/// A schema block of 1-byte elements with no fields is a data reference.
fn is_data(s: &schema::Struct) -> bool {
    s.size == 1 && s.fields.is_empty()
}

/// How to show a float array. A field with a `unit=` is shown by it, not
/// by a guess from its name: only `degrees` and `degrees_per_second` make
/// an angle.
fn hint(name: &str, meaning: &str, count: u32, unit: Option<Unit>) -> Hint {
    let n = name.to_ascii_lowercase();
    let m = meaning.to_ascii_lowercase();
    if count == 3 && (n.contains("colour") || n.contains("color")) {
        Hint::Colour
    } else if match unit {
        Some(u) => u.is_angle(),
        None => {
            n.contains("angle")
                || n.contains("field_of_view")
                || n.ends_with("_yaw")
                || n.ends_with("_pitch")
                || m.contains("radians")
        }
    } {
        Hint::Angle
    } else if count == 2 && (n.contains("bounds") || n.ends_with("_range")) {
        Hint::Bounds
    } else {
        Hint::Plain
    }
}

/// The element layout from a definition (when its size matches) and the
/// schema's structure.
fn merge(
    name: &str,
    def: Option<&StructDef>,
    schema: Option<&schema::Struct>,
    inherit: Option<&'static str>,
    conflicts: &mut Vec<String>,
) -> Layout {
    // A definition with an engine extension agrees with the schema on its
    // retail part, and its layout reaches past it to the extension's end.
    let def = def.filter(|d| schema.is_none_or(|s| s.size == d.retail.unwrap_or(d.size)));
    let size = match def {
        Some(d) if d.retail.is_some() => d.size,
        _ => schema.map(|s| s.size).or(def.map(|d| d.size)).unwrap_or(0),
    };
    let align = schema
        .map(|s| s.align)
        .or(def.map(|d| d.align))
        .unwrap_or(4);
    let empty = BTreeMap::new();
    let sfields = schema.map_or(&empty, |s| &s.fields);
    let mut fields: Vec<Field> = Vec::new();
    let mut unknown_docs = Vec::new();
    let mut section_titles = BTreeMap::new();
    let mut section_notes = BTreeMap::new();

    if let Some(d) = def {
        let mut flat = Flat::default();
        flatten(d, 0, "", None, "", inherit, &mut flat);
        section_titles = flat.titles;
        section_notes = flat.notes;
        for leaf in flat.leaves {
            let f = leaf.def;
            let (lo, hi) = (leaf.at, leaf.at + f.kind.width());
            if matches!(f.kind, DefKind::Unknown { .. }) {
                if let Some(doc) = leaf.doc {
                    unknown_docs.push((lo, hi, doc, leaf.meaning));
                }
                continue;
            }
            // Inline words mark non-pointer bytes. They can sit inside a
            // plain array (jmad, spas) or span two integers (stem).
            // Check every relocation even when a word comes before it.
            let clash = sfields.range(lo..hi).find(|(o, s)| {
                if matches!(s, schema::Field::Word)
                    && matches!(f.kind, DefKind::Int { .. } | DefKind::Text { .. })
                {
                    return false;
                }
                **o != lo || !compatible(&f.kind, s)
            });
            // ... and this field, if layout-dependent, must be the schema's
            // (or a field the schema never saw set: definition-only).
            if let Some((o, s)) = clash {
                conflicts.push(format!(
                    "{name}+{lo:#x} {}: the schema has {s:?} at {o:#x}",
                    f.name
                ));
                continue;
            }
            let named = !f.typed_only() && !f.name.starts_with("unknown");
            let kind = match &f.kind {
                DefKind::Int {
                    bytes,
                    signed,
                    count,
                } => Kind::Int {
                    bytes: *bytes,
                    signed: *signed,
                    count: *count,
                },
                DefKind::Text { len } => Kind::Text { len: *len },
                DefKind::Float { count } => Kind::Float {
                    count: *count,
                    hint: hint(&f.name, &f.meaning, *count, f.unit),
                },
                DefKind::Enum { bytes, values } => Kind::Enum {
                    bytes: *bytes,
                    values: values.clone(),
                },
                DefKind::Flags { bytes, bits } => Kind::Flags {
                    bytes: *bytes,
                    bits: bits.clone(),
                },
                DefKind::StringId => Kind::StringId,
                DefKind::TagRef { groups } => Kind::TagRef {
                    groups: groups.clone(),
                },
                DefKind::Datum { groups } => Kind::Datum {
                    groups: groups.clone(),
                },
                DefKind::Raw => Kind::Raw,
                DefKind::RawSize { of } => Kind::RawSize { of: *of },
                DefKind::Word => Kind::Word,
                // Shown as its bits; a tag atom's datum is the loose tag's
                // reference, which the field rows do not edit.
                DefKind::NodeData => Kind::Word,
                DefKind::Bsp => Kind::Bsp,
                DefKind::Data { .. } => Kind::Data,
                DefKind::Block(sub) => {
                    let child = match sfields.get(&lo) {
                        Some(schema::Field::Block(c)) => Some(&**c),
                        _ => None,
                    };
                    Kind::Block(Arc::new(merge(
                        &format!("{name}.{}", f.name),
                        Some(sub),
                        child,
                        leaf.applies,
                        conflicts,
                    )))
                }
                DefKind::Pad { len } => Kind::Pad { len: *len },
                DefKind::Struct(_) | DefKind::Unknown { .. } => unreachable!("flattened"),
            };
            let label = if named {
                f.name.clone()
            } else {
                unnamed_label(&kind, lo)
            };
            fields.push(Field {
                offset: lo,
                name: label,
                section: leaf.section,
                named,
                kind,
                meaning: leaf.meaning,
                doc: leaf.doc,
                applies: leaf.applies,
                label: f.label.clone(),
                unit: f.unit,
                reserved: f.reserved,
                axes: f.axes.clone(),
                view: f.view,
                range: f.range,
            });
        }
    }

    // Schema fields no definition field stands for.
    fields.sort_by_key(|f| f.offset);
    for (o, s) in sfields {
        let covered = covering(&fields, *o).is_some();
        if covered {
            continue;
        }
        let kind = match s {
            schema::Field::Block(c) if is_data(c) => Kind::Data,
            schema::Field::Block(c) => Kind::Block(Arc::new(merge(
                &format!("{name}+{o:#x}"),
                None,
                Some(c),
                None,
                conflicts,
            ))),
            schema::Field::TagRef => Kind::TagRef { groups: Vec::new() },
            schema::Field::TagId => Kind::Datum { groups: Vec::new() },
            schema::Field::StringId => Kind::StringId,
            schema::Field::Raw => Kind::Raw,
            schema::Field::Bsp => Kind::Bsp,
            schema::Field::Word | schema::Field::NodeData => Kind::Word,
            schema::Field::RawSize(of) => Kind::RawSize { of: *of },
        };
        let at = fields.partition_point(|f| f.offset < *o);
        fields.insert(
            at,
            Field {
                offset: *o,
                name: unnamed_label(&kind, *o),
                section: String::new(),
                named: false,
                kind,
                meaning: String::new(),
                doc: None,
                applies: None,
                label: None,
                unit: None,
                reserved: false,
                axes: Vec::new(),
                view: None,
                range: None,
            },
        );
    }

    // Gaps: unnamed words.
    let mut out = Vec::with_capacity(fields.len());
    let mut at = 0;
    for f in fields {
        if f.offset < at {
            // Overlap (a schema field inside a definition field was
            // refused above, so this is a definition bug): keep the first.
            conflicts.push(format!("{name}+{:#x} {}: overlaps", f.offset, f.name));
            continue;
        }
        fill(&mut out, at, f.offset);
        at = f.offset + f.kind.width();
        out.push(f);
    }
    if at > size {
        conflicts.push(format!("{name}: fields end at {at:#x}, element {size:#x}"));
        out.retain(|f| f.offset + f.kind.width() <= size);
        at = out.last().map_or(0, |f| f.offset + f.kind.width());
    }
    fill(&mut out, at, size);
    // An unnamed word can straddle two definition spans. Only carry the
    // description onto rows whose complete value belongs to that span.
    for (lo, hi, doc, meaning) in unknown_docs {
        let start = out.partition_point(|f| f.offset < lo);
        for f in &mut out[start..] {
            if f.offset + f.kind.width() > hi {
                break;
            }
            f.doc = Some(doc.clone());
            f.meaning.clone_from(&meaning);
        }
    }
    Layout {
        name: def.map_or_else(|| name.to_owned(), |d| d.name.clone()),
        size,
        align,
        fields: out,
        title: def.and_then(|d| d.title.clone()),
        section_titles,
        section_notes,
    }
}

fn covering(fields: &[Field], offset: u32) -> Option<&Field> {
    fields
        .iter()
        .find(|f| f.offset <= offset && offset < f.offset + f.kind.width())
}

/// `[lo, hi)` as unknown pieces: bytes up to 2-alignment, a half word up
/// to 4-alignment, words, then the tail.
fn fill(out: &mut Vec<Field>, mut lo: u32, hi: u32) {
    while lo < hi {
        let len = if lo % 4 == 0 && hi - lo >= 4 {
            4
        } else if lo % 2 == 0 && hi - lo >= 2 {
            2
        } else {
            1
        };
        let kind = Kind::Unknown { len };
        out.push(Field {
            offset: lo,
            name: unnamed_label(&kind, lo),
            section: String::new(),
            named: false,
            kind,
            meaning: String::new(),
            doc: None,
            applies: None,
            label: None,
            unit: None,
            reserved: false,
            axes: Vec::new(),
            view: None,
            range: None,
        });
        lo += len;
    }
}

/// The label of an unnamed field: its type and offset (`+0x14`,
/// `tagref +0x3c`).
fn unnamed_label(kind: &Kind, offset: u32) -> String {
    match kind {
        Kind::Unknown { .. } => format!("+{offset:#x}"),
        Kind::Block(_) => format!("block +{offset:#x}"),
        Kind::Data => format!("data +{offset:#x}"),
        Kind::TagRef { .. } => format!("tagref +{offset:#x}"),
        Kind::Datum { .. } => format!("datum +{offset:#x}"),
        Kind::StringId => format!("string +{offset:#x}"),
        Kind::Pad { .. } => format!("pad +{offset:#x}"),
        k => format!("{} +{offset:#x}", k.label()),
    }
}
