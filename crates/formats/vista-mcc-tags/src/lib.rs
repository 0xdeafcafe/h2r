//! Halo 2 Vista and MCC tag layouts as an edit table over the Xbox
//! layouts of [`tags::schema`]. No game data, no unsafe code.
//!
//! `src/edits.txt` holds, per group and block path, how an element changes
//! from Xbox to Vista (`vista`) and from Vista to MCC (`mcc`): the new element
//! size, the byte spans that move, and the fields the Vista/MCC side adds. A group
//! whose Vista/MCC form is not a span edit has a `replace` entry with its whole Vista/MCC
//! layout, for reading only. [`schema`] applies the table to
//! [`Schema::builtin`]; [`convert_element`] and [`revert_element`] move one
//! element's bytes either way.
//!
//! See `docs/formats/tags/vista-mcc-layouts.md`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

/// A set of Vista/MCC-layout tags laid out as a Vista/MCC map ([`lay::to_vista_mcc_set`]).
pub mod lay;
#[cfg(test)]
mod lay_tests;
/// A whole tag between the Xbox and Vista/MCC layouts ([`convert::to_vista_mcc`],
/// [`convert::to_xbox`]).
pub mod convert;
#[cfg(test)]
mod convert_tests;
#[cfg(test)]
mod disc_tests;
/// A Vista map as an Xbox-layout map ([`import::VistaImport`],
/// [`import::to_xbox_map`]).
pub mod import;
#[cfg(test)]
mod import_tests;
/// A Vista map's own shader refitted onto an Xbox template
/// ([`import_shaders::to_xbox_shader`]).
pub mod import_shaders;
#[cfg(test)]
mod import_shaders_tests;
/// The own sounds of an imported Vista map settled into the map's sound
/// gestalt ([`import_sounds::settle`]).
pub mod import_sounds;
#[cfg(test)]
mod import_sounds_tests;
/// A tag's raw resources between the Xbox and Vista/MCC forms ([`raws::to_xbox`],
/// [`raws::to_vista_mcc`]).
pub mod raws;
#[cfg(test)]
mod raws_tests;
/// An Xbox-layout tag set exported as a Vista or MCC map
/// ([`export::to_vista_mcc_map`]).
pub mod export;
#[cfg(test)]
mod export_tests;
/// A Vista/MCC map's tags read into position-free trees ([`source::VistaMccSource`]).
pub mod source;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tests;

use map::FourCC;
use vista_mcc_map::VistaMccKind;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use tags::schema::{Field, Schema, Struct, hex_fourcc};

/// The checked-in edit table.
pub const EDITS: &str = include_str!("edits.txt");

/// One run of bytes an edit copies: `len` bytes at `src` in the source
/// element land at `dst` in the new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// Offset in the source element.
    pub src: u32,
    /// Length in bytes.
    pub len: u32,
    /// Offset in the new element.
    pub dst: u32,
}

/// How one element layout changes on one side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// `Vista` takes an Xbox element to Vista; `Mcc` takes a Vista element
    /// to MCC.
    pub kind: VistaMccKind,
    /// The tag group.
    pub group: FourCC,
    /// Block offsets from the group's root to the element (empty: the root),
    /// in the source layout's offsets.
    pub path: Vec<u32>,
    /// Source element size.
    pub from: u32,
    /// New element size.
    pub to: u32,
    /// Bytes copied, in file order. No two overlap on either side.
    pub spans: Vec<Span>,
    /// Fields the new element adds, by offset in the new element.
    pub fields: BTreeMap<u32, Field>,
}

/// A group whose Vista/MCC layout is given whole (its form is not a span edit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replace {
    /// The side the layout is for (`Mcc` entries override `Vista` ones).
    pub kind: VistaMccKind,
    /// The tag group.
    pub group: FourCC,
    /// The Vista/MCC root layout.
    pub layout: Struct,
}

/// The whole edit table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Span edits, in file order.
    pub edits: Vec<Edit>,
    /// Whole-layout replacements, in file order.
    pub replaces: Vec<Replace>,
}

impl Edit {
    /// Where a field of `width` bytes at `offset` in the source element lands:
    /// only when one span holds all of it.
    pub fn move_field(&self, offset: u32, width: u32) -> Option<u32> {
        self.spans
            .iter()
            .find(|s| offset >= s.src && offset + width <= s.src + s.len)
            .map(|s| s.dst + (offset - s.src))
    }

    /// The new layout of `element`: each field moves with the span that holds
    /// it, a field no span holds is dropped, then the edit's own fields are
    /// added. A [`Field::RawSize`] follows its raw pointer.
    pub fn apply(&self, element: &Struct) -> Result<Struct, String> {
        if element.size != self.from {
            return Err(format!(
                "{} {}: the element is {:#x} bytes, the edit expects {:#x}",
                hex_fourcc(self.group),
                path_text(&self.path),
                element.size,
                self.from
            ));
        }
        let mut fields = BTreeMap::new();
        for (&offset, field) in &element.fields {
            let Some(to) = self.move_field(offset, field.width()) else {
                continue;
            };
            let field = match field {
                Field::RawSize(raw) => match self.move_field(*raw, 4) {
                    Some(raw) => Field::RawSize(raw),
                    None => continue,
                },
                other => other.clone(),
            };
            fields.insert(to, field);
        }
        for (&offset, field) in &self.fields {
            let end = offset + field.width();
            if fields
                .range(..end)
                .next_back()
                .is_some_and(|(&o, f)| o + f.width() > offset)
            {
                return Err(format!(
                    "{} {}: the added field at {offset:#x} overlaps a moved one",
                    hex_fourcc(self.group),
                    path_text(&self.path)
                ));
            }
            fields.insert(offset, field.clone());
        }
        Ok(Struct {
            size: self.to,
            align: element.align,
            fields,
        })
    }
}

/// Copy one source element (`edit.from` bytes) into a new element
/// (`edit.to` bytes). Bytes no span covers are zero.
///
/// # Panics
///
/// When `src` is not `edit.from` bytes long.
pub fn convert_element(edit: &Edit, src: &[u8]) -> Vec<u8> {
    assert_eq!(src.len(), edit.from as usize, "source element size");
    let mut out = vec![0; edit.to as usize];
    for s in &edit.spans {
        let (a, b, n) = (s.src as usize, s.dst as usize, s.len as usize);
        out[b..b + n].copy_from_slice(&src[a..a + n]);
    }
    out
}

/// The inverse of [`convert_element`]: take a new element (`edit.to` bytes)
/// back to the source layout (`edit.from` bytes). Source bytes no span
/// covers are zero.
///
/// # Panics
///
/// When `src` is not `edit.to` bytes long.
pub fn revert_element(edit: &Edit, src: &[u8]) -> Vec<u8> {
    assert_eq!(src.len(), edit.to as usize, "new element size");
    let mut out = vec![0; edit.from as usize];
    for s in &edit.spans {
        let (a, b, n) = (s.src as usize, s.dst as usize, s.len as usize);
        out[a..a + n].copy_from_slice(&src[b..b + n]);
    }
    out
}

/// The Vista/MCC layouts: [`Schema::builtin`] with the checked-in table applied
/// (Vista's edits, then for MCC also MCC's).
///
/// # Panics
///
/// When the checked-in table does not apply (the tests prove it does).
pub fn schema(kind: VistaMccKind) -> Schema {
    layered(Schema::builtin(), Table::builtin(), kind)
        .expect("checked-in edits apply")
        .0
}

/// The checked-in edits for `kind` whose block the source layouts lack (no
/// retail Xbox map fills it), so [`schema`] leaves them out.
pub fn unplaced(kind: VistaMccKind) -> Vec<&'static Edit> {
    layered(Schema::builtin(), Table::builtin(), kind)
        .expect("checked-in edits apply")
        .1
}

/// Apply `table` to the Xbox layouts `xbox` for `kind`: Vista's entries,
/// then for MCC also MCC's. Returns the layouts and the edits whose block
/// the layouts lack.
pub fn layered<'t>(
    xbox: &Schema,
    table: &'t Table,
    kind: VistaMccKind,
) -> Result<(Schema, Vec<&'t Edit>), String> {
    let mut schema = xbox.clone();
    let mut unplaced = apply(table, VistaMccKind::Vista, &mut schema)?;
    if kind == VistaMccKind::Mcc {
        unplaced.extend(apply(table, VistaMccKind::Mcc, &mut schema)?);
    }
    Ok((schema, unplaced))
}

/// Apply one side's entries to `schema`, which holds that side's source
/// layouts (Xbox for `Vista`, Vista for `Mcc`). Edits apply innermost first,
/// so every path names source offsets; replacements apply last. Returns the
/// edits whose block `schema` lacks.
pub fn apply<'t>(
    table: &'t Table,
    kind: VistaMccKind,
    schema: &mut Schema,
) -> Result<Vec<&'t Edit>, String> {
    let mut by_path: BTreeMap<(FourCC, Vec<u32>), &Edit> = BTreeMap::new();
    for edit in table.edits.iter().filter(|e| e.kind == kind) {
        if by_path.insert((edit.group, edit.path.clone()), edit).is_some() {
            return Err(format!(
                "two {} edits for {} {}",
                kind_word(kind),
                hex_fourcc(edit.group),
                path_text(&edit.path)
            ));
        }
    }
    let mut placed = BTreeSet::new();
    for (group, root) in schema.groups.iter_mut() {
        let mut path = Vec::new();
        edit_struct(*group, root, &mut path, &by_path, &mut placed)?;
    }
    for r in table.replaces.iter().filter(|r| r.kind == kind) {
        schema.groups.insert(r.group, r.layout.clone());
    }
    Ok(by_path
        .into_iter()
        .filter(|(key, _)| !placed.contains(key))
        .map(|(_, edit)| edit)
        .collect())
}

fn edit_struct(
    group: FourCC,
    s: &mut Struct,
    path: &mut Vec<u32>,
    by_path: &BTreeMap<(FourCC, Vec<u32>), &Edit>,
    placed: &mut BTreeSet<(FourCC, Vec<u32>)>,
) -> Result<(), String> {
    for (offset, field) in s.fields.iter_mut() {
        if let Field::Block(child) = field {
            path.push(*offset);
            edit_struct(group, child, path, by_path, placed)?;
            path.pop();
        }
    }
    let key = (group, path.clone());
    if let Some(edit) = by_path.get(&key) {
        *s = edit.apply(s)?;
        placed.insert(key);
    }
    Ok(())
}

impl Table {
    /// The checked-in table.
    pub fn builtin() -> &'static Table {
        static TABLE: std::sync::OnceLock<Table> = std::sync::OnceLock::new();
        TABLE.get_or_init(|| Table::parse(EDITS).expect("checked-in edits parse"))
    }

    /// The edit for `kind`, `group` and `path`, if any.
    pub fn edit(&self, kind: VistaMccKind, group: FourCC, path: &[u32]) -> Option<&Edit> {
        self.edits
            .iter()
            .find(|e| e.kind == kind && e.group == group && e.path == path)
    }

    /// Parse the text form (see `src/edits.txt` for the syntax). Lines
    /// starting with `#` are comments. Every span must lie inside both
    /// element sizes, and no two spans may overlap on either side.
    pub fn parse(text: &str) -> Result<Table, String> {
        let lines: Vec<(usize, &str)> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
            .collect();
        let mut table = Table::default();
        let mut i = 0;
        while i < lines.len() {
            let (n, head) = lines[i];
            let err = |m: String| format!("line {}: {m}", n + 1);
            if head.starts_with(' ') {
                return Err(err("an indented line outside an entry".into()));
            }
            i += 1;
            let start = i;
            while i < lines.len() && lines[i].1.starts_with(' ') {
                i += 1;
            }
            let body = &lines[start..i];
            let words: Vec<&str> = head.split_whitespace().collect();
            match words[0] {
                "edit" => table.edits.push(parse_edit(&words, body).map_err(err)?),
                "replace" => table.replaces.push(parse_replace(&words, body).map_err(err)?),
                _ => return Err(err("expected `edit` or `replace`".into())),
            }
        }
        Ok(table)
    }

    /// The text form [`Table::parse`] reads: edits, then replacements.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for e in &self.edits {
            let _ = writeln!(
                out,
                "edit {} {} {} {:#x} -> {:#x}",
                kind_word(e.kind),
                hex_fourcc(e.group),
                path_text(&e.path),
                e.from,
                e.to
            );
            for s in &e.spans {
                let _ = writeln!(out, "  copy {:#x} {:#x} -> {:#x}", s.src, s.len, s.dst);
            }
            let added = Struct {
                size: e.to,
                align: 4,
                fields: e.fields.clone(),
            };
            out.push_str(&field_lines(e.group, &added));
        }
        for r in &self.replaces {
            let _ = writeln!(
                out,
                "replace {} {} {:#x} align {}",
                kind_word(r.kind),
                hex_fourcc(r.group),
                r.layout.size,
                r.layout.align
            );
            out.push_str(&field_lines(r.group, &r.layout));
        }
        out
    }
}

/// `edit <kind> <group> <path> <from> -> <to>` and its body.
fn parse_edit(words: &[&str], body: &[(usize, &str)]) -> Result<Edit, String> {
    if words.len() != 7 || words[5] != "->" {
        return Err("expected `edit <kind> <group> <path> <size> -> <size>`".into());
    }
    let kind = parse_kind(words[1])?;
    let group = parse_group(words[2])?;
    let path = parse_path(words[3])?;
    let (from, to) = (num(words[4])?, num(words[6])?);
    let mut spans = Vec::new();
    let mut field_text = String::new();
    for &(n, line) in body {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w[0] == "copy" {
            let indent = line.len() - line.trim_start().len();
            if indent != 2 || w.len() != 5 || w[3] != "->" {
                return Err(format!(
                    "line {}: expected `  copy <offset> <length> -> <offset>`",
                    n + 1
                ));
            }
            spans.push(Span {
                src: num(w[1])?,
                len: num(w[2])?,
                dst: num(w[4])?,
            });
        } else {
            field_text.push_str(line);
            field_text.push('\n');
        }
    }
    check_spans(&spans, from, to)?;
    let fields = parse_fields(group, to, 4, &field_text)?.fields;
    Ok(Edit {
        kind,
        group,
        path,
        from,
        to,
        spans,
        fields,
    })
}

/// `replace <kind> <group> <size> align <n>` and its field lines.
fn parse_replace(words: &[&str], body: &[(usize, &str)]) -> Result<Replace, String> {
    if words.len() != 6 || words[4] != "align" {
        return Err("expected `replace <kind> <group> <size> align <n>`".into());
    }
    let kind = parse_kind(words[1])?;
    let group = parse_group(words[2])?;
    let mut text = String::new();
    for &(_, line) in body {
        text.push_str(line);
        text.push('\n');
    }
    let layout = parse_fields(group, num(words[3])?, num(words[5])?, &text)?;
    Ok(Replace {
        kind,
        group,
        layout,
    })
}

/// Spans lie inside both sizes and overlap on neither side.
fn check_spans(spans: &[Span], from: u32, to: u32) -> Result<(), String> {
    for (i, s) in spans.iter().enumerate() {
        if s.len == 0 {
            return Err(format!("empty span at {:#x}", s.src));
        }
        if s.src.checked_add(s.len).is_none_or(|end| end > from) {
            return Err(format!("span at {:#x} runs past the source element", s.src));
        }
        if s.dst.checked_add(s.len).is_none_or(|end| end > to) {
            return Err(format!("span to {:#x} runs past the new element", s.dst));
        }
        for t in &spans[..i] {
            if s.src < t.src + t.len && t.src < s.src + s.len {
                return Err(format!("spans at {:#x} and {:#x} overlap", t.src, s.src));
            }
            if s.dst < t.dst + t.len && t.dst < s.dst + s.len {
                return Err(format!("spans to {:#x} and {:#x} overlap", t.dst, s.dst));
            }
        }
    }
    Ok(())
}

/// Field lines in layouts.txt syntax (indented two spaces per level, the
/// element's own fields at two) under an element of `size` bytes.
fn parse_fields(group: FourCC, size: u32, align: u32, lines: &str) -> Result<Struct, String> {
    let name = hex_fourcc(group);
    let text = format!("group {name} {size:#x} align {align}\n{lines}");
    let mut schema = Schema::parse(&text).map_err(|e| format!("in the fields: {e}"))?;
    Ok(schema.groups.remove(&group).unwrap_or_default())
}

/// The field lines of `s` as [`Schema::to_text`] writes them.
fn field_lines(group: FourCC, s: &Struct) -> String {
    let mut one = Schema::default();
    one.groups.insert(group, s.clone());
    let text = one.to_text();
    text.split_once('\n')
        .map(|(_, rest)| rest.to_string())
        .unwrap_or_default()
}

fn kind_word(kind: VistaMccKind) -> &'static str {
    match kind {
        VistaMccKind::Vista => "vista",
        VistaMccKind::Mcc => "mcc",
    }
}

fn parse_kind(word: &str) -> Result<VistaMccKind, String> {
    match word {
        "vista" => Ok(VistaMccKind::Vista),
        "mcc" => Ok(VistaMccKind::Mcc),
        _ => Err(format!("unknown side `{word}` (vista or mcc)")),
    }
}

/// A group as 4 characters, or 8 hex digits (see [`hex_fourcc`]).
fn parse_group(word: &str) -> Result<FourCC, String> {
    match word.len() {
        4 => Ok(FourCC(word.as_bytes().try_into().expect("4 bytes"))),
        8 => u32::from_str_radix(word, 16)
            .map(FourCC::from_u32)
            .map_err(|_| format!("bad group `{word}`")),
        _ => Err(format!("bad group `{word}`")),
    }
}

/// `root`, or block offsets separated by `/`.
fn parse_path(word: &str) -> Result<Vec<u32>, String> {
    if word == "root" {
        return Ok(Vec::new());
    }
    word.split('/').map(num).collect()
}

fn path_text(path: &[u32]) -> String {
    if path.is_empty() {
        return "root".into();
    }
    path.iter()
        .map(|o| format!("{o:#x}"))
        .collect::<Vec<_>>()
        .join("/")
}

fn num(word: &str) -> Result<u32, String> {
    let v = match word.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    };
    v.ok_or_else(|| format!("bad number `{word}`"))
}
