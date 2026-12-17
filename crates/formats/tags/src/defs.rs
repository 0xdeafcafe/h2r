//! Typed tag definitions: every byte of a group's tags as a named field or
//! an explicit `unknown` span.
//!
//! [`crate::schema`] knows where the pointers, references, string IDs and
//! raw pointers are, and nothing else. A definition here knows every field:
//! its offset, its type (integer, float, enum, flags, string ID, tag
//! reference, block, data, raw, ...), our own name for it and what it
//! means, with the evidence for the name. Bytes nobody understands yet are
//! `unknown` spans, never left implicit, so a tag built from a definition
//! has a defined value in every byte.
//!
//! From a definition ([`StructDef`]) a tag can be decoded from its loose
//! form ([`crate::repo::LooseTag`]) into a value tree ([`Record`]), encoded
//! back ([`encode`]), built into a [`map::build::Block`] tree for the map
//! builder ([`to_built`]), read back from one ([`from_built`]), created
//! fresh with every field at its default ([`default_record`]) and compared
//! field by field with another ([`diff`]).
//!
//! The definitions are checked-in text files (`tag-defs-data/defs/*.txt`,
//! format in `docs/formats/tags/tag-definitions.md`), handed over at startup
//! ([`install`]). A field's evidence identifies the
//! source of its layout. Its name and editor description are our own.

use map::FourCC;
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub mod attrs;
pub mod skeleton;
pub mod value;
pub use attrs::{FieldView, Range, Title, Unit};
pub use value::*;

#[cfg(test)]
mod tests;

/// The definition files, `(name, text)` in parse order, as a binary hands
/// them over ([`install`]).
pub type Files = &'static [(&'static str, &'static str)];

static INSTALLED: OnceLock<Files> = OnceLock::new();

/// What a read of [`Defs::builtin`] says when no files were installed.
const NOT_INSTALLED: &str = "tag definitions are not installed: call \
    `tags::defs::install(tag_defs_data::FILES)` at the top of `main`, or put \
    `tag_defs_data::install_for_tests!();` in the test binary with `tag-defs-data` \
    as a dev-dependency (docs/formats/tags/tag-definitions.md, \"Installing the files\")";

/// Hands `tags` the definition files ([`Defs::builtin`] parses them on first
/// use). The files live in the `tag-defs-data` crate, so an edit to one
/// rebuilds that crate and the binaries, not every crate that depends on
/// `tags`. Every binary that reads definitions calls it at startup with
/// `tag_defs_data::FILES`; a test binary uses
/// `tag_defs_data::install_for_tests!()`.
///
/// Calling it again with the same files does nothing; with different files
/// it panics.
pub fn install(files: Files) {
    let held = *INSTALLED.get_or_init(|| files);
    assert!(
        std::ptr::eq(held, files) || held == files,
        "tags::defs::install: a second, different set of definition files"
    );
}

/// Whether [`install`] has run.
pub fn installed() -> bool {
    INSTALLED.get().is_some()
}

/// One array element's layout (a group's root, a block's element, or a
/// struct embedded in either).
#[derive(Clone, Debug, PartialEq)]
pub struct StructDef {
    /// Our name for it (a group's root is named after the group).
    pub name: String,
    /// Element size in bytes.
    pub size: u32,
    /// Alignment of an array of these.
    pub align: u32,
    /// Every field, by ascending offset, tiling `0..size` exactly.
    pub fields: Vec<FieldDef>,
    /// `title=` on the `group` or `struct` line (fixed words), or on the
    /// `block` line (the element field whose value titles each element).
    pub title: Option<Title>,
    /// `applies=` on the `group` or `struct` line: the timing of every
    /// field below that has none of its own.
    pub applies: Option<&'static str>,
    /// `retail=` on a `group` line: the root's size in retail tags. The
    /// fields from it to `size` are an engine extension
    /// (docs/formats/tags/tag-definitions.md, "Engine extensions"): the
    /// first is the `u32` `extension_signature`, written as
    /// [`EXTENSION_SIGNATURE`]. A group has at most one area per source
    /// format ([`EXTENSION_FORMATS`]): Halo 3's from `retail` and Halo 1's
    /// from [`Self::h1`]. A tag has only the area of its own format, and
    /// its root ends there ([`Self::extension_end`]); every other tag's
    /// root ends at `retail`.
    pub retail: Option<u32>,
    /// `h1=` on a `group` line: where Halo 1's area starts, in the bytes
    /// after Halo 3's (`retail..h1`, empty when `h1 == retail`) and
    /// running to `size`. It opens with the `u32` `h1_extension_signature`.
    /// Needs `retail`.
    pub h1: Option<u32>,
}

/// The first word of an engine extension area: the bytes `h2ex`, read as
/// the little-endian word the tags hold ([`StructDef::retail`]). Written
/// for a person reading the bytes; no reader tests it: the tag's format
/// marker says whether the area is there ([`StructDef::extension_end`]).
pub const EXTENSION_SIGNATURE: u32 = u32::from_le_bytes(*b"h2ex");

/// The formats whose tags carry an engine extension: Halo 1's area (the
/// `h1=` bytes) and Halo 3's (from `retail`). A Halo 2 tag never has one.
pub const EXTENSION_FORMATS: [crate::repo::TagFormat; 2] = [crate::repo::TagFormat::Halo1, crate::repo::TagFormat::Halo3];

/// The name the first field of Halo 3's engine extension area must have.
pub const EXTENSION_SIGNATURE_FIELD: &str = "extension_signature";

/// The name the first field of Halo 1's engine extension area must have.
pub const H1_EXTENSION_SIGNATURE_FIELD: &str = "h1_extension_signature";

impl FieldDef {
    /// A field whose type is known but whose role is not: by convention
    /// its name ends in `_<offset in hex>` (`string_1c`, `phys_ref_18`).
    /// An explicit label disambiguates a real ordinal such as `node_index_0`
    /// that happens to match the byte offset.
    pub fn typed_only(&self) -> bool {
        self.label.is_none() && self.name.ends_with(&format!("_{:x}", self.offset))
    }
}

/// One field of a [`StructDef`].
#[derive(Clone, Debug, PartialEq)]
pub struct FieldDef {
    /// Byte offset in the element.
    pub offset: u32,
    /// Our name. Unknown spans are `unknown_<offset>`, padding `pad_<offset>`.
    pub name: String,
    /// Type.
    pub kind: Kind,
    /// What it means, with any evidence for it (`E` engine code, `V`
    /// checked on the retail disc, `D` a choice made here).
    pub meaning: String,
    /// Description shown by editors, in the definition author's own words.
    pub doc: Option<String>,
    /// Default value text for a fresh tag (`default=` in the file), else
    /// zero, null or empty.
    pub default: Option<String>,
    /// When a live write shows, where the field has evidence. On a `block`
    /// or `struct` line it is also the timing of every field below that has
    /// none of its own.
    pub applies: Option<&'static str>,
    /// `label="..."`: the label when the derived one is wrong.
    pub label: Option<String>,
    /// `unit=<word>`: the unit of a numeric field.
    pub unit: Option<Unit>,
    /// `axes=a|b|c`: the component letters of an array, one per element.
    pub axes: Vec<String>,
    /// `view=<word>`: how a rich editor shows the field.
    pub view: Option<FieldView>,
    /// `min=`, `max=`, `step=`: the values a numeric field may take.
    pub range: Option<Range>,
    /// `runtime=1`: the game writes this field while it plays, so a decoded
    /// copy of the tag (docs/engine/sim-tags/tag-store.md) must not hold it.
    pub runtime: bool,
    /// Named cache storage, preserved in the tag but read-only in editors.
    pub reserved: bool,
    /// `beside=<field>`: the display group. Editors and dumps list this
    /// field right after the named field of the same element (in byte
    /// order among the fields beside it); the bytes stay where they are
    /// ([`StructDef::display_order`]).
    pub beside: Option<String>,
}

/// A field's type.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// NUL-terminated ASCII in a fixed byte span, including the terminator.
    Text { len: u32 },
    /// Integer of 1, 2 or 4 bytes, `count` of them in a row.
    Int { bytes: u8, signed: bool, count: u32 },
    /// IEEE single, `count` in a row (a point, vector, colour, bounds).
    Float { count: u32 },
    /// Enumeration of 1, 2 or 4 bytes; `values[i]` names value `i`.
    Enum { bytes: u8, values: Vec<String> },
    /// Flag bits of 1, 2 or 4 bytes; `bits[i]` names bit `i` (`_` unnamed).
    Flags { bytes: u8, bits: Vec<String> },
    /// 4 bytes: a string ID.
    StringId,
    /// 8 bytes: group word, then the datum of a tag of one of `groups`
    /// (empty: any).
    TagRef { groups: Vec<FourCC> },
    /// 4 bytes: a bare datum.
    Datum { groups: Vec<FourCC> },
    /// 4 bytes: a raw-resource pointer.
    Raw,
    /// 4 bytes: byte length of the raw resource whose pointer is at `of`
    /// in the same element.
    RawSize { of: u32 },
    /// 4 bytes of plain data that can look like an address (packed indices
    /// with flag bits).
    Word,
    /// 4 bytes: a script syntax node's data word. Plain bits (a call's
    /// first child datum, an atom's value), a tag datum or a string ID
    /// (docs/formats/hs/haloscript.md, "Syntax node wire record").
    NodeData,
    /// 12 bytes: a scenario BSP descriptor.
    Bsp,
    /// 8 bytes: count and address of an array of these elements.
    Block(Box<StructDef>),
    /// 8 bytes: byte length and address of bytes.
    Data { align: u32 },
    /// A struct embedded at this offset.
    Struct(Box<StructDef>),
    /// Bytes not understood yet. `seen` summarises the retail values
    /// (`zero`, `const`, `<n>` distinct, `many`), never the values.
    Unknown { len: u32, seen: String },
    /// Bytes zero in every retail instance and read by nothing found.
    Pad { len: u32 },
}

impl Kind {
    /// Width in the element.
    pub fn width(&self) -> u32 {
        match self {
            Kind::Int { bytes, count, .. } => u32::from(*bytes) * count,
            Kind::Float { count } => 4 * count,
            Kind::Enum { bytes, .. } | Kind::Flags { bytes, .. } => u32::from(*bytes),
            Kind::StringId
            | Kind::Datum { .. }
            | Kind::Raw
            | Kind::RawSize { .. }
            | Kind::Word
            | Kind::NodeData => 4,
            Kind::TagRef { .. } | Kind::Block(_) | Kind::Data { .. } => 8,
            Kind::Bsp => 12,
            Kind::Struct(s) => s.size,
            Kind::Text { len } | Kind::Unknown { len, .. } | Kind::Pad { len } => *len,
        }
    }

    /// Whether the field is an unknown span.
    pub fn is_unknown(&self) -> bool {
        matches!(self, Kind::Unknown { .. })
    }
}

/// Every definition: named structs and group roots.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Defs {
    /// Structs by name (`struct` lines), for embedding.
    pub structs: BTreeMap<String, StructDef>,
    /// Group roots (`group` lines).
    pub groups: BTreeMap<FourCC, StructDef>,
}

/// A definition file that does not parse.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{file}:{line}: {why}")]
pub struct ParseError {
    /// File name.
    pub file: String,
    /// 1-based line.
    pub line: usize,
    /// What is wrong.
    pub why: String,
}

impl Defs {
    /// The installed definitions ([`install`]), parsed on first use.
    ///
    /// # Panics
    ///
    /// When no files were installed, naming the fix.
    pub fn builtin() -> &'static Defs {
        static DEFS: OnceLock<Defs> = OnceLock::new();
        DEFS.get_or_init(|| {
            // This crate's unit tests install the files themselves; a
            // dependent's test binary uses `install_for_tests!`.
            #[cfg(test)]
            install(tag_defs_data::FILES);
            let files = INSTALLED.get().copied().unwrap_or_else(|| panic!("{NOT_INSTALLED}"));
            let mut d = Defs::default();
            for (name, text) in files {
                d.parse_into(name, text)
                    .unwrap_or_else(|e| panic!("built-in tag definitions: {e}"));
            }
            d
        })
    }

    /// Parses one file into these definitions (structs it uses must be
    /// defined already).
    pub fn parse_into(&mut self, file: &str, text: &str) -> Result<(), ParseError> {
        let lines = lex(file, text)?;
        let mut i = 0;
        while i < lines.len() {
            let l = &lines[i];
            let err = |why: String| ParseError {
                file: file.into(),
                line: l.number,
                why,
            };
            if l.indent != 0 {
                return Err(err("expected `group` or `struct` at column 0".into()));
            }
            let mut t = Vec::new();
            let mut attrs = BTreeMap::new();
            for w in &l.words {
                match w.split_once('=') {
                    Some((k, v)) => {
                        attrs.insert(k, v);
                    }
                    None => t.push(*w),
                }
            }
            if l.doc.is_some() || l.label.is_some() {
                return Err(err("a header takes no doc or label".into()));
            }
            let (is_group, name) = match t.first() {
                Some(&"group") => (true, t.get(1).copied()),
                Some(&"struct") => (false, t.get(1).copied()),
                _ => return Err(err("expected `group` or `struct`".into())),
            };
            let name = name.ok_or_else(|| err("missing name".into()))?;
            let size = t
                .get(2)
                .and_then(|s| parse_num(s))
                .ok_or_else(|| err("missing size".into()))?;
            let align = match (t.get(3), t.get(4)) {
                (Some(&"align"), Some(a)) => parse_num(a).ok_or_else(|| err("bad align".into()))?,
                (None, _) => 4,
                _ => return Err(err("expected `align <n>`".into())),
            };
            let mut title = l.title.clone().map(Title::Text);
            let mut applies = None;
            let mut retail = None;
            let mut h1 = None;
            for (k, v) in &attrs {
                match *k {
                    "applies" => applies = Some(parse_applies(v).map_err(&err)?),
                    "retail" if is_group => {
                        retail = Some(parse_num(v).ok_or_else(|| err(format!("bad retail={v}")))?)
                    }
                    "retail" => return Err(err("retail= is for a group line".into())),
                    "h1" if is_group => {
                        h1 = Some(parse_num(v).ok_or_else(|| err(format!("bad h1={v}")))?)
                    }
                    "h1" => return Err(err("h1= is for a group line".into())),
                    "title" => {
                        return Err(err(
                            "title on a group or struct is text: title=\"...\"".into()
                        ));
                    }
                    _ => return Err(err(format!("a header takes no {k}="))),
                }
            }
            if let Some(Title::Text(text)) = &title {
                attrs::check_text(text).map_err(|why| err(format!("title {why}")))?;
            } else {
                title = None;
            }
            i += 1;
            let fields = self.fields(file, &lines, &mut i, 2)?;
            let s = StructDef {
                name: name.to_owned(),
                size,
                align,
                fields,
                title,
                applies,
                retail,
                h1,
            };
            check(&s).map_err(err)?;
            check_extension(&s).map_err(err)?;
            if is_group {
                let g = parse_fourcc(name).ok_or_else(|| err(format!("bad group {name}")))?;
                self.groups.insert(g, s);
            } else {
                self.structs.insert(name.to_owned(), s);
            }
        }
        Ok(())
    }

    /// The fields at `indent`, starting at `lines[*i]`.
    fn fields(
        &self,
        file: &str,
        lines: &[Line<'_>],
        i: &mut usize,
        indent: usize,
    ) -> Result<Vec<FieldDef>, ParseError> {
        let mut out = Vec::new();
        while *i < lines.len() && lines[*i].indent >= indent {
            let l = &lines[*i];
            let err = |why: String| ParseError {
                file: file.into(),
                line: l.number,
                why,
            };
            if l.indent != indent {
                return Err(err(format!("indent {} where {indent} expected", l.indent)));
            }
            *i += 1;
            let t = &l.words;
            let offset = t
                .first()
                .and_then(|s| parse_num(s))
                .ok_or_else(|| err("expected an offset".into()))?;
            let ty = *t.get(1).ok_or_else(|| err("expected a type".into()))?;
            let mut params = BTreeMap::new();
            let mut words = Vec::new();
            for w in t.iter().skip(2) {
                match w.split_once('=') {
                    Some((k, v)) => {
                        params.insert(k.to_owned(), v.to_owned());
                    }
                    None => words.push(*w),
                }
            }
            let groups = |p: &BTreeMap<String, String>| -> Result<Vec<FourCC>, ParseError> {
                p.get("groups")
                    .map(|g| {
                        g.split('|')
                            .map(|x| parse_fourcc(x).ok_or_else(|| err(format!("bad group {x}"))))
                            .collect()
                    })
                    .unwrap_or(Ok(Vec::new()))
            };
            let align_of = |words: &[&str], at: usize| -> Result<u32, ParseError> {
                match (words.get(at), words.get(at + 1)) {
                    (Some(&"align"), Some(a)) => {
                        parse_num(a).ok_or_else(|| err("bad align".into()))
                    }
                    (None, _) => Ok(4),
                    _ => Err(err("expected `align <n>`".into())),
                }
            };
            let name_at = |k: usize| -> Result<String, ParseError> {
                words
                    .get(k)
                    .map(|s| (*s).to_owned())
                    .ok_or_else(|| err("missing name".into()))
            };
            let (name, kind) = match ty {
                "block" => {
                    let name = name_at(0)?;
                    let size = words
                        .get(1)
                        .and_then(|s| parse_num(s))
                        .ok_or_else(|| err("block needs an element size".into()))?;
                    let align = align_of(&words, 2)?;
                    let fields = self.fields(file, lines, i, indent + 2)?;
                    if l.title.is_some() {
                        return Err(err("a block's title is a field name: title=<field>".into()));
                    }
                    let title = match params.get("title") {
                        None => None,
                        Some(f) => {
                            let titled = fields.iter().find(|x| x.name == *f).ok_or_else(|| {
                                err(format!("title={f}: the element has no such field"))
                            })?;
                            if matches!(
                                titled.kind,
                                Kind::Block(_)
                                    | Kind::Data { .. }
                                    | Kind::Struct(_)
                                    | Kind::Unknown { .. }
                                    | Kind::Pad { .. }
                            ) {
                                return Err(err(format!(
                                    "title={f}: a title needs a field with a value"
                                )));
                            }
                            Some(Title::Field(f.clone()))
                        }
                    };
                    let s = StructDef {
                        name: name.clone(),
                        size,
                        align,
                        fields,
                        title,
                        applies: None,
                        retail: None,
                        h1: None,
                    };
                    check(&s).map_err(err)?;
                    (name, Kind::Block(Box::new(s)))
                }
                "data" => (
                    name_at(0)?,
                    Kind::Data {
                        align: align_of(&words, 1)?,
                    },
                ),
                "struct" => {
                    let name = name_at(0)?;
                    let s = words
                        .get(1)
                        .ok_or_else(|| err("struct needs a struct name".into()))?;
                    let def = self
                        .structs
                        .get(*s)
                        .ok_or_else(|| err(format!("no struct {s} defined before")))?;
                    (name, Kind::Struct(Box::new(def.clone())))
                }
                "unknown" => {
                    let len = words
                        .first()
                        .and_then(|s| parse_num(s))
                        .ok_or_else(|| err("unknown needs a length".into()))?;
                    (
                        format!("unknown_{offset:x}"),
                        Kind::Unknown {
                            len,
                            seen: params.get("seen").cloned().unwrap_or_default(),
                        },
                    )
                }
                "pad" => {
                    let len = words
                        .first()
                        .and_then(|s| parse_num(s))
                        .ok_or_else(|| err("pad needs a length".into()))?;
                    (format!("pad_{offset:x}"), Kind::Pad { len })
                }
                _ => {
                    let (base, count) = match ty.split_once('[') {
                        Some((b, n)) => (
                            b,
                            n.strip_suffix(']')
                                .and_then(parse_num)
                                .ok_or_else(|| err(format!("bad count in {ty}")))?,
                        ),
                        None => (ty, 1),
                    };
                    let list = |k: &str| -> Vec<String> {
                        params
                            .get(k)
                            .map(|v| v.split('|').map(str::to_owned).collect())
                            .unwrap_or_default()
                    };
                    let kind = match base {
                        "char" if ty != base && count > 0 => Kind::Text { len: count },
                        "char" => return Err(err("char needs a positive byte count".into())),
                        "u8" => Kind::Int {
                            bytes: 1,
                            signed: false,
                            count,
                        },
                        "i8" => Kind::Int {
                            bytes: 1,
                            signed: true,
                            count,
                        },
                        "u16" => Kind::Int {
                            bytes: 2,
                            signed: false,
                            count,
                        },
                        "i16" => Kind::Int {
                            bytes: 2,
                            signed: true,
                            count,
                        },
                        "u32" => Kind::Int {
                            bytes: 4,
                            signed: false,
                            count,
                        },
                        "i32" => Kind::Int {
                            bytes: 4,
                            signed: true,
                            count,
                        },
                        "f32" => Kind::Float { count },
                        "enum8" => Kind::Enum {
                            bytes: 1,
                            values: list("values"),
                        },
                        "enum16" => Kind::Enum {
                            bytes: 2,
                            values: list("values"),
                        },
                        "enum32" => Kind::Enum {
                            bytes: 4,
                            values: list("values"),
                        },
                        "flags8" => Kind::Flags {
                            bytes: 1,
                            bits: list("bits"),
                        },
                        "flags16" => Kind::Flags {
                            bytes: 2,
                            bits: list("bits"),
                        },
                        "flags32" => Kind::Flags {
                            bytes: 4,
                            bits: list("bits"),
                        },
                        "string" => Kind::StringId,
                        "tagref" => Kind::TagRef {
                            groups: groups(&params)?,
                        },
                        "datum" => Kind::Datum {
                            groups: groups(&params)?,
                        },
                        "raw" => Kind::Raw,
                        "rawsize" => Kind::RawSize {
                            of: params
                                .get("of")
                                .and_then(|s| parse_num(s))
                                .ok_or_else(|| err("rawsize needs of=<offset>".into()))?,
                        },
                        "word" => Kind::Word,
                        "nodedata" => Kind::NodeData,
                        "bsp" => Kind::Bsp,
                        _ => return Err(err(format!("unknown type {ty}"))),
                    };
                    if count != 1
                        && !matches!(kind, Kind::Int { .. } | Kind::Float { .. } | Kind::Text { .. })
                    {
                        return Err(err(format!("{base} takes no count")));
                    }
                    (name_at(0)?, kind)
                }
            };
            if (l.title.is_some() || params.contains_key("title"))
                && !matches!(kind, Kind::Block(_))
            {
                return Err(err("title is for a group, struct or block line".into()));
            }
            let label = l.label.clone();
            if let Some(text) = &label {
                if matches!(
                    kind,
                    Kind::Unknown { .. } | Kind::Pad { .. } | Kind::Struct(_)
                ) {
                    return Err(err(format!("{name} takes no label")));
                }
                attrs::check_text(text).map_err(|why| err(format!("label {why}")))?;
            }
            let numeric = matches!(kind, Kind::Int { .. } | Kind::Float { .. });
            let unit = match params.get("unit") {
                None => None,
                Some(_) if !numeric => return Err(err("unit needs a numeric field".into())),
                Some(w) => {
                    Some(Unit::from_word(w).ok_or_else(|| err(format!("unknown unit={w}")))?)
                }
            };
            let range = Range::parse(
                params.get("min").map(String::as_str),
                params.get("max").map(String::as_str),
                params.get("step").map(String::as_str),
                match kind {
                    Kind::Int { bytes, signed, .. } => Some((bytes, signed)),
                    _ => None,
                },
            )
            .map_err(&err)?;
            if range.is_some() && !numeric {
                return Err(err("min, max and step need a numeric field".into()));
            }
            let axes = match params.get("axes") {
                None => Vec::new(),
                Some(v) => {
                    let count = match kind {
                        Kind::Int { count, .. } | Kind::Float { count } if count > 1 => count,
                        _ => return Err(err("axes needs an array field".into())),
                    };
                    let axes: Vec<String> = v.split('|').map(str::to_owned).collect();
                    if axes.iter().any(|a| !attrs::check_word(a)) {
                        return Err(err(format!("axes={v}: each axis is a word")));
                    }
                    if axes.len() as u32 != count {
                        return Err(err(format!(
                            "axes={v}: {} names for {count} components",
                            axes.len()
                        )));
                    }
                    axes
                }
            };
            let view = match params.get("view") {
                None => None,
                Some(w) => {
                    let v =
                        FieldView::from_word(w).ok_or_else(|| err(format!("unknown view={w}")))?;
                    let fits = matches!(
                        (v, &kind),
                        (FieldView::Rgb | FieldView::HdrRgb, Kind::Float { count: 3 })
                            | (FieldView::Argb, Kind::Float { count: 4 })
                            | (
                                FieldView::Rgb8 | FieldView::Argb8 | FieldView::Xrgb8,
                                Kind::Int {
                                    bytes: 4,
                                    count: 1,
                                    ..
                                } | Kind::Word,
                            )
                            | (FieldView::Function, Kind::Data { .. })
                    );
                    if !fits {
                        return Err(err(format!(
                            "view={w} does not fit the field's type: {}",
                            view_needs(v)
                        )));
                    }
                    Some(v)
                }
            };
            let reserved = match params.get("reserved").map(String::as_str) {
                None => false,
                Some("1") if view.is_none() && matches!(kind,
                    Kind::Int { .. } | Kind::Float { .. } | Kind::Text { .. } | Kind::Word |
                    Kind::Enum { .. } | Kind::Flags { .. }
                ) => true,
                Some("1") => return Err(err("reserved=1 needs a plain numeric or text field".into())),
                Some(w) => return Err(err(format!("reserved={w}: write reserved=1"))),
            };
            out.push(FieldDef {
                reserved,
                offset,
                name,
                kind,
                meaning: l.meaning.to_owned(),
                doc: l.doc.clone(),
                default: params.get("default").cloned(),
                applies: match params.get("applies") {
                    None => None,
                    Some(w) => Some(parse_applies(w).map_err(&err)?),
                },
                label,
                unit,
                axes,
                view,
                range,
                runtime: match params.get("runtime").map(String::as_str) {
                    None => false,
                    Some("1") => true,
                    Some(w) => return Err(err(format!("runtime={w}: write runtime=1"))),
                },
                beside: match params.get("beside") {
                    None => None,
                    Some(w) if attrs::check_word(w) => Some(w.clone()),
                    Some(w) => return Err(err(format!("beside={w}: name a field"))),
                },
            });
        }
        Ok(out)
    }

    /// The root definition of `group`.
    pub fn group(&self, group: FourCC) -> Option<&StructDef> {
        self.groups.get(&group)
    }
}

/// The type a view word needs, for the parse error.
fn view_needs(v: FieldView) -> &'static str {
    match v {
        FieldView::Rgb | FieldView::HdrRgb => "f32[3]",
        FieldView::Argb => "f32[4]",
        FieldView::Rgb8 | FieldView::Argb8 | FieldView::Xrgb8 => "a 4-byte integer or word",
        FieldView::Function => "a data reference",
    }
}

/// Fields ascending, tiling `0..size` with no gap or overlap, names unique.
fn check(s: &StructDef) -> Result<(), String> {
    let mut at = 0;
    let mut names = std::collections::HashSet::new();
    for f in &s.fields {
        if f.offset != at {
            return Err(format!(
                "{}: field {} at {:#x}, but the previous field ends at {at:#x} (every byte needs a field or an unknown span)",
                s.name, f.name, f.offset
            ));
        }
        if !names.insert(f.name.as_str()) {
            return Err(format!("{}: field name {} twice", s.name, f.name));
        }
        at += f.kind.width();
    }
    if at != s.size {
        return Err(format!(
            "{}: fields end at {at:#x}, the element is {:#x}",
            s.name, s.size
        ));
    }
    for f in &s.fields {
        let Some(b) = &f.beside else { continue };
        match s.field(b) {
            None => {
                return Err(format!(
                    "{}: {} beside={b}: no field of that name in the element",
                    s.name, f.name
                ));
            }
            Some(t) if t.name == f.name => {
                return Err(format!("{}: {} beside itself", s.name, f.name));
            }
            Some(t) if t.beside.is_some() => {
                return Err(format!(
                    "{}: {} beside={b}, which is itself beside another field: name that one",
                    s.name, f.name
                ));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// A group's engine extension areas ([`StructDef::retail`], [`StructDef::h1`]):
/// inside the root, on field boundaries, each opened by its `u32` signature
/// field.
fn check_extension(s: &StructDef) -> Result<(), String> {
    let Some(r) = s.retail else {
        return match s.h1 {
            Some(_) => Err(format!("{}: h1= needs retail=", s.name)),
            None => Ok(()),
        };
    };
    if r >= s.size {
        return Err(format!(
            "{}: retail={r:#x} is not below the size {:#x}",
            s.name, s.size
        ));
    }
    if let Some(h) = s.h1
        && (h < r || h >= s.size)
    {
        return Err(format!(
            "{}: h1={h:#x} is not within the extension ({r:#x}..{:#x})",
            s.name, s.size
        ));
    }
    match s.h1 {
        Some(h) if h == r => check_signature(s, r, H1_EXTENSION_SIGNATURE_FIELD),
        Some(h) => {
            check_signature(s, r, EXTENSION_SIGNATURE_FIELD)?;
            check_signature(s, h, H1_EXTENSION_SIGNATURE_FIELD)
        }
        None => check_signature(s, r, EXTENSION_SIGNATURE_FIELD),
    }
}

/// The field at `at` is the `u32` signature `name`, and no field crosses `at`.
fn check_signature(s: &StructDef, at: u32, name: &str) -> Result<(), String> {
    match s.fields.iter().find(|f| f.offset + f.kind.width() > at) {
        Some(f)
            if f.offset == at
                && f.name == name
                && matches!(
                    f.kind,
                    Kind::Int {
                        bytes: 4,
                        signed: false,
                        count: 1
                    }
                ) =>
        {
            Ok(())
        }
        Some(f) if f.offset < at => Err(format!(
            "{}: {} crosses the extension area at {at:#x}",
            s.name, f.name
        )),
        _ => Err(format!(
            "{}: the extension area at {at:#x} opens with `{at:#x} u32 {name}`",
            s.name
        )),
    }
}

struct Line<'a> {
    number: usize,
    indent: usize,
    words: Vec<&'a str>,
    meaning: &'a str,
    doc: Option<String>,
    label: Option<String>,
    /// `title="..."`; a bare `title=<field>` stays among the words.
    title: Option<String>,
}

/// The `applies=` word, or why it is refused.
fn parse_applies(word: &str) -> Result<&'static str, String> {
    attrs::applies_word(word).ok_or_else(|| format!("unknown applies={word}"))
}

/// Read the contents after the opening quote of a doc attribute.
fn quoted_doc(input: &str) -> Result<(String, &str), &'static str> {
    let mut chars = input.chars();
    let mut value = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let rest = chars.as_str();
                if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                    return Err("expected a space after the field description");
                }
                return Ok((value, rest));
            }
            '\\' => match chars.next() {
                Some(c @ ('"' | '\\')) => value.push(c),
                _ => return Err("expected an escaped quote or backslash in the field description"),
            },
            _ => value.push(c),
        }
    }
    Err("unterminated field description")
}

fn lex<'a>(file: &str, text: &'a str) -> Result<Vec<Line<'a>>, ParseError> {
    let mut out = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let trimmed = raw.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - trimmed.len();
        if raw[..indent].contains('\t') {
            return Err(ParseError {
                file: file.into(),
                line: n + 1,
                why: "indent with spaces".into(),
            });
        }
        let err = |why: &str| ParseError {
            file: file.into(),
            line: n + 1,
            why: why.into(),
        };
        let mut rest = trimmed;
        let mut words = Vec::new();
        let mut doc = None;
        let mut label = None;
        let mut title = None;
        let mut meaning = "";
        while !rest.is_empty() {
            let quoted_key = [("doc=", 0), ("label=", 1), ("title=", 2)]
                .into_iter()
                .find_map(|(key, slot)| rest.strip_prefix(key).map(|v| (key, slot, v)))
                // A bare `title=<field>` is a word on a block line.
                .filter(|(_, slot, v)| *slot != 2 || v.starts_with('"'));
            if let Some((key, slot, value)) = quoted_key {
                let target = match slot {
                    0 => &mut doc,
                    1 => &mut label,
                    _ => &mut title,
                };
                if target.is_some() {
                    return Err(if slot == 0 {
                        err("duplicate field description")
                    } else {
                        err("duplicate attribute")
                    });
                }
                let quoted = value
                    .strip_prefix('"')
                    .ok_or_else(|| err(&format!("expected {key}\"...\"")))?;
                let (value, tail) = quoted_doc(quoted).map_err(err)?;
                *target = Some(value);
                rest = tail.trim_start();
            } else {
                let (word, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                if word == "--" {
                    meaning = tail.trim();
                    break;
                }
                words.push(word);
                rest = tail.trim_start();
            }
        }
        out.push(Line {
            number: n + 1,
            indent,
            words,
            meaning,
            doc,
            label,
            title,
        });
    }
    Ok(out)
}

fn parse_num(s: &str) -> Option<u32> {
    match s.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// A group as written in the files: four characters, or 8 hex digits when
/// it has a space or an unprintable byte (as in `schema/layouts.txt`).
pub fn parse_fourcc(s: &str) -> Option<FourCC> {
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return u32::from_str_radix(s, 16).ok().map(FourCC::from_u32);
    }
    let b: [u8; 4] = s.as_bytes().try_into().ok()?;
    Some(FourCC(b))
}

/// A group as the files write it.
pub fn fourcc_text(g: FourCC) -> String {
    if g.0.iter().all(|b| b.is_ascii_graphic()) {
        String::from_utf8_lossy(&g.0).into_owned()
    } else {
        format!("{:08x}", g.as_u32())
    }
}

impl StructDef {
    /// The definition as file text, fields at `indent` spaces (the header
    /// line is the caller's).
    pub fn fields_text(&self, indent: usize, out: &mut String) {
        use std::fmt::Write as _;
        let pad = " ".repeat(indent);
        for f in &self.fields {
            let _ = write!(out, "{pad}{:#x} ", f.offset);
            let list = |v: &[String]| v.join("|");
            let groups = |g: &[FourCC]| {
                if g.is_empty() {
                    String::new()
                } else {
                    format!(
                        " groups={}",
                        g.iter()
                            .map(|g| fourcc_text(*g))
                            .collect::<Vec<_>>()
                            .join("|")
                    )
                }
            };
            let count = |c: u32| {
                if c == 1 {
                    String::new()
                } else {
                    format!("[{c}]")
                }
            };
            match &f.kind {
                Kind::Int {
                    bytes,
                    signed,
                    count: c,
                } => {
                    let _ = write!(
                        out,
                        "{}{}{} {}",
                        if *signed { "i" } else { "u" },
                        bytes * 8,
                        count(*c),
                        f.name
                    );
                }
                Kind::Text { len } => {
                    let _ = write!(out, "char[{len}] {}", f.name);
                }
                Kind::Float { count: c } => {
                    let _ = write!(out, "f32{} {}", count(*c), f.name);
                }
                Kind::Enum { bytes, values } => {
                    let _ = write!(out, "enum{} {}", bytes * 8, f.name);
                    if !values.is_empty() {
                        let _ = write!(out, " values={}", list(values));
                    }
                }
                Kind::Flags { bytes, bits } => {
                    let _ = write!(out, "flags{} {}", bytes * 8, f.name);
                    if !bits.is_empty() {
                        let _ = write!(out, " bits={}", list(bits));
                    }
                }
                Kind::StringId => {
                    let _ = write!(out, "string {}", f.name);
                }
                Kind::TagRef { groups: g } => {
                    let _ = write!(out, "tagref {}{}", f.name, groups(g));
                }
                Kind::Datum { groups: g } => {
                    let _ = write!(out, "datum {}{}", f.name, groups(g));
                }
                Kind::Raw => {
                    let _ = write!(out, "raw {}", f.name);
                }
                Kind::RawSize { of } => {
                    let _ = write!(out, "rawsize {} of={of:#x}", f.name);
                }
                Kind::Word => {
                    let _ = write!(out, "word {}", f.name);
                }
                Kind::NodeData => {
                    let _ = write!(out, "nodedata {}", f.name);
                }
                Kind::Bsp => {
                    let _ = write!(out, "bsp {}", f.name);
                }
                Kind::Block(s) => {
                    let _ = write!(out, "block {} {:#x} align {}", f.name, s.size, s.align);
                }
                Kind::Data { align } => {
                    let _ = write!(out, "data {} align {align}", f.name);
                }
                Kind::Struct(s) => {
                    let _ = write!(out, "struct {} {}", f.name, s.name);
                }
                Kind::Unknown { len, seen } => {
                    let _ = write!(out, "unknown {len:#x}");
                    if !seen.is_empty() {
                        let _ = write!(out, " seen={seen}");
                    }
                }
                Kind::Pad { len } => {
                    let _ = write!(out, "pad {len:#x}");
                }
            }
            if let Some(u) = f.unit {
                let _ = write!(out, " unit={}", u.word());
            }
            if let Some(r) = f.range {
                for (key, v) in [("min", r.min), ("max", r.max), ("step", r.step)] {
                    if let Some(x) = v {
                        let _ = write!(out, " {key}={x}");
                    }
                }
            }
            if !f.axes.is_empty() {
                let _ = write!(out, " axes={}", f.axes.join("|"));
            }
            if let Kind::Block(s) = &f.kind
                && let Some(Title::Field(t)) = &s.title
            {
                let _ = write!(out, " title={t}");
            }
            if let Some(v) = f.view {
                let _ = write!(out, " view={}", v.word());
            }
            if let Some(b) = &f.beside {
                let _ = write!(out, " beside={b}");
            }
            if let Some(a) = f.applies {
                let _ = write!(out, " applies={a}");
            }
            if f.reserved {
                out.push_str(" reserved=1");
            }
            if f.runtime {
                out.push_str(" runtime=1");
            }
            if let Some(d) = &f.default {
                let _ = write!(out, " default={d}");
            }
            if let Some(label) = &f.label {
                let escaped = label.replace('\\', "\\\\").replace('"', "\\\"");
                let _ = write!(out, " label=\"{escaped}\"");
            }
            if let Some(doc) = &f.doc {
                let escaped = doc.replace('\\', "\\\\").replace('"', "\\\"");
                let _ = write!(out, " doc=\"{escaped}\"");
            }
            if !f.meaning.is_empty() {
                let _ = write!(out, " -- {}", f.meaning);
            }
            out.push('\n');
            if let Kind::Block(s) = &f.kind {
                s.fields_text(indent + 2, out);
            }
        }
    }

    /// The attributes of the `group` or `struct` line that declares this
    /// definition, as file text with a leading space (empty when it has
    /// none).
    pub fn header_attrs(&self) -> String {
        let mut out = String::new();
        if let Some(Title::Text(t)) = &self.title {
            let escaped = t.replace('\\', "\\\\").replace('"', "\\\"");
            out.push_str(&format!(" title=\"{escaped}\""));
        }
        if let Some(a) = self.applies {
            out.push_str(&format!(" applies={a}"));
        }
        if let Some(r) = self.retail {
            out.push_str(&format!(" retail={r:#x}"));
        }
        if let Some(h) = self.h1 {
            out.push_str(&format!(" h1={h:#x}"));
        }
        out
    }

    /// The field indices in display order: byte order, but each field
    /// with a `beside=` comes right after the field it names (those
    /// beside the same field keep their byte order). Every index once.
    pub fn display_order(&self) -> Vec<usize> {
        let mut out = Vec::with_capacity(self.fields.len());
        for (i, f) in self.fields.iter().enumerate() {
            if f.beside.is_some() {
                continue;
            }
            out.push(i);
            out.extend(
                self.fields
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.beside.as_deref() == Some(f.name.as_str()))
                    .map(|(j, _)| j),
            );
        }
        out
    }

    /// The root as retail tags hold it: the fields below
    /// [`Self::retail`] (the whole definition when it has no extension).
    pub fn retail_part(&self) -> StructDef {
        self.prefix(self.retail.unwrap_or(self.size))
    }

    /// The fields below `end` as a definition of its own: `end` is a field
    /// boundary (`retail`, the Halo 1 area's start or `size`). It keeps
    /// `retail` while it still holds Halo 3's area, so a Halo 3 root
    /// written from it opens with the signature.
    pub fn prefix(&self, end: u32) -> StructDef {
        if end >= self.size {
            return self.clone();
        }
        let keeps = self.retail.is_some_and(|r| end > r);
        StructDef {
            name: self.name.clone(),
            size: end,
            align: self.align,
            fields: self.fields.iter().filter(|f| f.offset < end).cloned().collect(),
            title: self.title.clone(),
            applies: self.applies,
            retail: if keeps { self.retail } else { None },
            h1: None,
        }
    }

    /// The byte range of the extension area a tag in `format` carries:
    /// Halo 3's is `retail..h1` (to `size` when there is no Halo 1 area),
    /// Halo 1's is `h1..size`. `None` for any other format, a group with
    /// no such area, or an empty one.
    pub fn extension_area(&self, format: crate::repo::TagFormat) -> Option<(u32, u32)> {
        use crate::repo::TagFormat;
        let r = self.retail?;
        let (from, to) = match (format, self.h1) {
            (TagFormat::Halo3, h1) => (r, h1.unwrap_or(self.size)),
            (TagFormat::Halo1, Some(h)) => (h, self.size),
            _ => return None,
        };
        (from < to).then_some((from, to))
    }

    /// The length of a root in `format` that has an area: where it ends
    /// (Halo 1's root also holds the zero bytes of Halo 3's area before
    /// its own).
    pub fn extension_end(&self, format: crate::repo::TagFormat) -> Option<u32> {
        self.extension_area(format).map(|(_, to)| to)
    }

    /// The length of a root in `format`: its area's end, else the retail
    /// root (`size` for a group with no extension).
    pub fn root_len(&self, format: crate::repo::TagFormat) -> u32 {
        match self.retail {
            None => self.size,
            Some(r) => self.extension_end(format).unwrap_or(r),
        }
    }

    /// Whether a tag in `format` whose root is `root` (the root element's
    /// bytes, as long as the tag holds) carries its own format's engine
    /// extension: the group has an area for that format and the root
    /// reaches its end. The signature word is not read.
    pub fn extension_present(&self, format: crate::repo::TagFormat, root: &[u8]) -> bool {
        self.extension_end(format).is_some_and(|e| root.len() >= e as usize)
    }

    /// Whether the field at `offset` is in the extension area of `format`.
    pub fn in_extension(&self, format: crate::repo::TagFormat, offset: u32) -> bool {
        self.extension_area(format).is_some_and(|(from, to)| (from..to).contains(&offset))
    }

    /// The field named `name`.
    pub fn field(&self, name: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// The element definition of the block or embedded struct at `path`
    /// (names joined by `.`: `regions.permutations`).
    pub fn child(&self, path: &str) -> Option<&StructDef> {
        let (first, rest) = match path.split_once('.') {
            Some((a, b)) => (a, Some(b)),
            None => (path, None),
        };
        let s = match &self.field(first)?.kind {
            Kind::Block(s) | Kind::Struct(s) => s,
            _ => return None,
        };
        match rest {
            Some(r) => s.child(r),
            None => Some(s),
        }
    }

    /// Bytes of one element by what its fields are (embedded structs
    /// counted through; a block or data field counts its own 8 bytes, not
    /// its elements).
    pub fn coverage(&self) -> Coverage {
        let mut c = Coverage::default();
        for f in &self.fields {
            match &f.kind {
                Kind::Struct(s) => c.add(&s.coverage()),
                Kind::Unknown { len, .. } => c.unknown += u64::from(*len),
                Kind::Pad { len } => c.pad += u64::from(*len),
                k if f.typed_only() => c.typed += u64::from(k.width()),
                k => c.named += u64::from(k.width()),
            }
        }
        c
    }

    /// Where the [`crate::schema`] puts its layout-dependent fields, as
    /// this definition describes them: offset in the element, then the
    /// schema field. Embedded structs are flattened.
    pub fn schema_fields(&self) -> Result<crate::schema::Struct, String> {
        use crate::schema::{Field, Struct};
        let mut out = Struct {
            size: self.size,
            align: self.align,
            fields: BTreeMap::new(),
        };
        fn walk(s: &StructDef, base: u32, out: &mut BTreeMap<u32, Field>) -> Result<(), String> {
            for f in &s.fields {
                let at = base + f.offset;
                let v = match &f.kind {
                    Kind::Struct(sub) => {
                        walk(sub, at, out)?;
                        continue;
                    }
                    Kind::Block(sub) => Field::Block(Box::new(sub.schema_fields()?)),
                    Kind::Data { align } => Field::Block(Box::new(Struct {
                        size: 1,
                        align: *align,
                        fields: BTreeMap::new(),
                    })),
                    Kind::TagRef { .. } => Field::TagRef,
                    Kind::Datum { .. } => Field::TagId,
                    Kind::StringId => Field::StringId,
                    Kind::Raw => Field::Raw,
                    Kind::RawSize { of } => Field::RawSize(*of),
                    Kind::Word => Field::Word,
                    Kind::NodeData => Field::NodeData,
                    Kind::Bsp => Field::Bsp,
                    _ => continue,
                };
                out.insert(at, v);
            }
            Ok(())
        }
        walk(self, 0, &mut out.fields)?;
        if let Ok(group) = self.name.as_bytes().try_into() {
            crate::schema::infer::mark_inline_words(FourCC(group), &mut out);
        }
        Ok(out)
    }
}

/// Bytes by what the definition says they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Named fields (blocks and data references count their 8 bytes).
    pub named: u64,
    /// Fields whose type is known (a reference, string ID, block, ...) but
    /// not their role: names ending in `_<offset>`.
    pub typed: u64,
    /// Padding: zero everywhere, read by nothing found.
    pub pad: u64,
    /// `unknown` spans.
    pub unknown: u64,
    /// Contents of data references (vertex buffers, compressed blobs):
    /// named as a whole, not field by field.
    pub data: u64,
}

impl Coverage {
    /// Adds `o`.
    pub fn add(&mut self, o: &Coverage) {
        self.named += o.named;
        self.typed += o.typed;
        self.pad += o.pad;
        self.unknown += o.unknown;
        self.data += o.data;
    }

    /// Every byte counted.
    pub fn total(&self) -> u64 {
        self.named + self.typed + self.pad + self.unknown + self.data
    }

    /// Named, padding and data bytes as a share of all, in percent.
    pub fn known_percent(&self) -> f64 {
        if self.total() == 0 {
            return 100.0;
        }
        100.0 * (self.total() - self.unknown) as f64 / self.total() as f64
    }
}

/// How a definition and the [`crate::schema`] layout of its group compare.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agreement {
    /// Schema fields the definition lacks or types otherwise (errors).
    pub missing: Vec<String>,
    /// Layout-dependent fields only the definition has: null in every
    /// retail instance of this group, so inference could not see them.
    pub extra: Vec<String>,
    /// Blocks whose alignment differs (the schema keeps the weakest
    /// alignment seen per group, which is sometimes stronger than the
    /// element needs).
    pub align: Vec<String>,
}

/// Compares `def` with the schema layout `s`.
pub fn agree(def: &StructDef, s: &crate::schema::Struct) -> Result<Agreement, String> {
    let mut a = Agreement::default();
    // An engine extension area is past every retail byte: the schema,
    // inferred from retail tags, knows the retail part.
    let d = def.retail_part().schema_fields()?;
    agree_into(&d, s, &def.name, &mut a);
    Ok(a)
}

fn agree_into(d: &crate::schema::Struct, s: &crate::schema::Struct, path: &str, a: &mut Agreement) {
    use crate::schema::Field;
    if d.size != s.size {
        a.missing.push(format!(
            "{path}: element {:#x}, schema {:#x}",
            d.size, s.size
        ));
        return;
    }
    if d.align != s.align {
        a.align
            .push(format!("{path}: align {}, schema {}", d.align, s.align));
    }
    for (o, sf) in &s.fields {
        let p = format!("{path}+{o:#x}");
        match (d.fields.get(o), sf) {
            (Some(Field::Block(dc)), Field::Block(sc)) => agree_into(dc, sc, &p, a),
            (Some(df), sf) if df == sf => {}
            (df, sf) => a
                .missing
                .push(format!("{p}: schema {sf:?}, definition {df:?}")),
        }
    }
    for (o, df) in &d.fields {
        if !s.fields.contains_key(o) {
            let kind = match df {
                Field::Block(_) => "block",
                Field::TagRef => "tagref",
                Field::TagId => "datum",
                Field::StringId => "string",
                Field::Raw => "raw",
                Field::RawSize(_) => "rawsize",
                Field::Bsp => "bsp",
                Field::Word => "word",
                Field::NodeData => "nodedata",
            };
            a.extra.push(format!("{path}+{o:#x} {kind}"));
        }
    }
}
