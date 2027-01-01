//! Tag definitions: the layout of a Halo 3 tag group's structs, from the
//! checked-in text files in `src/defs/`.
//!
//! A definition names every field of a group's root struct and of each block's
//! element: its offset, its type and our name for it. Bytes no field names are
//! filled in as raw spans, so a struct's fields always tile its size exactly
//! and a decoded struct re-encodes to the bytes it came from.
//!
//! The text format is documented in `docs/games/h3/tags.md`.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::FourCc;

/// The checked-in definition files, one per group.
const FILES: &[(&str, &str)] = &[
    ("bitm", include_str!("defs/bitm.txt")),
    ("sbsp", include_str!("defs/sbsp.txt")),
    ("sLdT", include_str!("defs/sLdT.txt")),
    ("scnr", include_str!("defs/scnr.txt")),
    ("mode", include_str!("defs/mode.txt")),
    ("rmsh", include_str!("defs/rmsh.txt")),
    ("rmtr", include_str!("defs/rmtr.txt")),
    ("rmd_", include_str!("defs/rmd_.txt")),
    ("decs", include_str!("defs/decs.txt")),
    ("dctr", include_str!("defs/dctr.txt")),
    ("ligh", include_str!("defs/ligh.txt")),
    ("foot", include_str!("defs/foot.txt")),
    ("rmhg", include_str!("defs/rmhg.txt")),
    ("rmfl", include_str!("defs/rmfl.txt")),
    ("rmcs", include_str!("defs/rmcs.txt")),
    ("rmw_", include_str!("defs/rmw_.txt")),
    ("rmt2", include_str!("defs/rmt2.txt")),
    ("rmdf", include_str!("defs/rmdf.txt")),
    ("rmop", include_str!("defs/rmop.txt")),
    ("pixl", include_str!("defs/pixl.txt")),
    ("vtsh", include_str!("defs/vtsh.txt")),
    ("skya", include_str!("defs/skya.txt")),
    ("sddt", include_str!("defs/sddt.txt")),
    ("coll", include_str!("defs/coll.txt")),
    ("phmo", include_str!("defs/phmo.txt")),
    ("scen", include_str!("defs/scen.txt")),
    ("ssce", include_str!("defs/ssce.txt")),
    ("mach", include_str!("defs/mach.txt")),
    ("ctrl", include_str!("defs/ctrl.txt")),
    ("lens", include_str!("defs/lens.txt")),
    ("lsnd", include_str!("defs/lsnd.txt")),
    ("snd!", include_str!("defs/snd!.txt")),
    ("ugh!", include_str!("defs/ugh!.txt")),
    ("snde", include_str!("defs/snde.txt")),
    ("cfxs", include_str!("defs/cfxs.txt")),
    ("jmad", include_str!("defs/jmad.txt")),
    ("chdt", include_str!("defs/chdt.txt")),
    ("chgd", include_str!("defs/chgd.txt")),
    ("weap", include_str!("defs/weap.txt")),
    ("eqip", include_str!("defs/eqip.txt")),
    ("proj", include_str!("defs/proj.txt")),
    ("jpt!", include_str!("defs/jpt!.txt")),
    ("vehi", include_str!("defs/vehi.txt")),
    ("effe", include_str!("defs/effe.txt")),
    ("prt3", include_str!("defs/prt3.txt")),
    ("matg", include_str!("defs/matg.txt")),
    ("bipd", include_str!("defs/bipd.txt")),
    ("char", include_str!("defs/char.txt")),
    ("hlmt", include_str!("defs/hlmt.txt")),
    ("lswd", include_str!("defs/lswd.txt")),
    ("mffn", include_str!("defs/mffn.txt")),
    ("crea", include_str!("defs/crea.txt")),
    ("flck", include_str!("defs/flck.txt")),
    ("beam", include_str!("defs/beam.txt")),
    ("cntl", include_str!("defs/cntl.txt")),
    ("efsc", include_str!("defs/efsc.txt")),
    ("drdf", include_str!("defs/drdf.txt")),
    ("trak", include_str!("defs/trak.txt")),
    ("unic", include_str!("defs/unic.txt")),
    ("mdlg", include_str!("defs/mdlg.txt")),
    ("cine", include_str!("defs/cine.txt")),
    ("cisc", include_str!("defs/cisc.txt")),
    ("nclt", include_str!("defs/nclt.txt")),
];

/// Bytes of a block field in a struct: count, address, one more word.
pub const BLOCK_LEN: u32 = 12;
/// Bytes of a tag reference field: group, two words, datum.
pub const TAG_REF_LEN: u32 = 16;
/// Bytes of a data reference field: size, two words, address, one more word.
pub const DATA_REF_LEN: u32 = 20;

/// What a field holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Signed 8-bit integer.
    I8,
    /// Unsigned 8-bit integer.
    U8,
    /// Signed 16-bit integer.
    I16,
    /// Unsigned 16-bit integer.
    U16,
    /// Signed 32-bit integer.
    I32,
    /// Unsigned 32-bit integer.
    U32,
    /// 32-bit float.
    F32,
    /// This many 32-bit floats: a point, vector, plane, range, colour or angle set.
    Floats(u8),
    /// This many signed 16-bit integers: a short point, range, rectangle or quaternion.
    Ints16(u8),
    /// An enum of this many bytes, with its named values.
    Enum(u8, Vec<(u32, String)>),
    /// A flag word of this many bytes, with its named bits (bit index, name).
    Flags(u8, Vec<(u32, String)>),
    /// A string id (not decoded).
    StringId,
    /// A tag datum or other opaque 32-bit identifier.
    Datum,
    /// Bytes kept as they are: a colour, a hash, a fixed string, or a gap
    /// no field names.
    Bytes,
    /// A tag reference.
    TagRef,
    /// A data reference.
    DataRef,
    /// A block of elements of this layout.
    Block(Box<StructDef>),
}

/// One named field of a struct.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// Byte offset in the struct.
    pub offset: u32,
    /// Width in bytes.
    pub size: u32,
    /// Our name for it.
    pub name: String,
    /// The type word in the definition file (`point3`, `ascii`, ...), which
    /// says more than [`Kind`] does.
    pub ty: String,
    /// What it holds.
    pub kind: Kind,
}

/// The layout of one struct: a group's root or a block's element.
#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    /// The block's name, or the group's.
    pub name: String,
    /// Size in bytes (the element stride for a block).
    pub size: u32,
    /// Every field by ascending offset, tiling `0..size` exactly.
    pub fields: Vec<Field>,
}

impl StructDef {
    /// Index of the field with this name.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }

    /// Bytes no field names (the raw gap fields).
    pub fn raw_bytes(&self) -> u32 {
        self.fields.iter().filter(|f| f.ty == "raw").map(|f| f.size).sum()
    }
}

/// The definition of one tag group.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupDef {
    /// The group's FourCC.
    pub code: FourCc,
    /// Our name for the group.
    pub label: String,
    /// The root struct.
    pub root: StructDef,
}

/// Every checked-in definition, parsed once.
pub fn all() -> &'static [GroupDef] {
    static ALL: OnceLock<Vec<GroupDef>> = OnceLock::new();
    ALL.get_or_init(|| {
        FILES
            .iter()
            .map(|(name, text)| parse(text).unwrap_or_else(|e| panic!("defs/{name}.txt: {e}")))
            .collect()
    })
}

/// The definition of a group, if one is checked in.
pub fn group(code: FourCc) -> Option<&'static GroupDef> {
    static BY_CODE: OnceLock<HashMap<u32, usize>> = OnceLock::new();
    let index = BY_CODE.get_or_init(|| all().iter().enumerate().map(|(i, g)| (g.code.0, i)).collect());
    index.get(&code.0).map(|&i| &all()[i])
}

fn parse_num(s: &str) -> Result<u32, String> {
    let r = match s.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16),
        None => s.parse(),
    };
    r.map_err(|_| format!("bad number `{s}`"))
}

/// Width and shape of a scalar or composite type word.
fn simple(ty: &str) -> Option<(u32, Kind)> {
    Some(match ty {
        "i8" => (1, Kind::I8),
        "u8" => (1, Kind::U8),
        "i16" => (2, Kind::I16),
        "u16" => (2, Kind::U16),
        "i32" => (4, Kind::I32),
        "u32" => (4, Kind::U32),
        "f32" | "degree" => (4, Kind::F32),
        "stringid" => (4, Kind::StringId),
        "datum" => (4, Kind::Datum),
        "color32" => (4, Kind::Bytes),
        "point2" | "vector2" | "rangef" | "ranged" | "degree2" => (8, Kind::Floats(2)),
        "point3" | "vector3" | "degree3" | "colorf" | "plane2" => (12, Kind::Floats(3)),
        "vector4" | "plane3" => (16, Kind::Floats(4)),
        "rect16" | "quat16" => (8, Kind::Ints16(4)),
        "range16" | "point16" => (4, Kind::Ints16(2)),
        "tagref" => (TAG_REF_LEN, Kind::TagRef),
        "dataref" => (DATA_REF_LEN, Kind::DataRef),
        _ => return None,
    })
}

struct Line<'a> {
    depth: usize,
    no: usize,
    tokens: Vec<&'a str>,
}

/// Parses one definition file.
pub fn parse(text: &str) -> Result<GroupDef, String> {
    let mut lines = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let body = raw.trim_start_matches(' ');
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        let indent = raw.len() - body.len();
        if indent % 2 != 0 {
            return Err(format!("line {}: odd indent", i + 1));
        }
        lines.push(Line { depth: indent / 2, no: i + 1, tokens: body.split_whitespace().collect() });
    }
    let head = lines.first().ok_or("empty file")?;
    if head.depth != 0 || head.tokens[0] != "group" || head.tokens.len() != 4 {
        return Err("first line must be `group code size label`".into());
    }
    // A space in the FourCC (`rmd `) is written as `_`.
    let code_text = head.tokens[1].replace('_', " ");
    let code = FourCc::new(&code_text).ok_or_else(|| format!("bad FourCC `{code_text}`"))?;
    let size = parse_num(head.tokens[2])?;
    let label = head.tokens[3].to_owned();
    let mut pos = 1;
    let root = parse_struct(&lines, &mut pos, 1, &label, size)?;
    if pos != lines.len() {
        return Err(format!("line {}: unexpected indent", lines[pos].no));
    }
    Ok(GroupDef { code, label, root })
}

fn parse_struct(lines: &[Line], pos: &mut usize, depth: usize, name: &str, size: u32) -> Result<StructDef, String> {
    let mut fields: Vec<Field> = Vec::new();
    while *pos < lines.len() && lines[*pos].depth >= depth {
        let line = &lines[*pos];
        let err = |m: String| format!("line {}: {m}", line.no);
        if line.depth != depth || line.tokens.len() < 3 {
            return Err(err("malformed field".into()));
        }
        *pos += 1;
        let offset = parse_num(line.tokens[0]).map_err(&err)?;
        let ty = line.tokens[1];
        let fname = line.tokens[2].to_owned();
        let args = &line.tokens[3..];
        let (width, kind) = match ty {
            "block" => {
                let esize = parse_num(args.first().ok_or_else(|| err("block needs an element size".into()))?).map_err(&err)?;
                let element = parse_struct(lines, pos, depth + 1, &fname, esize)?;
                (BLOCK_LEN, Kind::Block(Box::new(element)))
            }
            "hexstring" | "ascii" => {
                let n = parse_num(args.first().ok_or_else(|| err("needs a width".into()))?).map_err(&err)?;
                (n, Kind::Bytes)
            }
            "enum8" | "enum16" | "enum32" | "flags8" | "flags16" | "flags32" => {
                let width = match ty.as_bytes()[ty.len() - 1] {
                    b'8' => 1,
                    b'6' => 2,
                    _ => 4,
                };
                let mut named = Vec::new();
                for a in args {
                    let (v, n) = a.split_once('=').ok_or_else(|| err(format!("bad option `{a}`")))?;
                    named.push((v.parse::<u32>().map_err(|_| err(format!("bad option value `{v}`")))?, n.to_owned()));
                }
                let kind = if ty.starts_with("enum") { Kind::Enum(width as u8, named) } else { Kind::Flags(width as u8, named) };
                (width, kind)
            }
            _ => simple(ty).ok_or_else(|| err(format!("unknown type `{ty}`")))?,
        };
        fields.push(Field { offset, size: width, name: fname, ty: ty.to_owned(), kind });
    }
    // Sorted, inside the struct, not overlapping; then the gaps become raw spans.
    fields.sort_by_key(|f| f.offset);
    let mut out = Vec::with_capacity(fields.len());
    let mut at = 0u32;
    for f in fields {
        if f.offset < at {
            return Err(format!("{name}: field `{}` at {:#x} overlaps the one before", f.name, f.offset));
        }
        if f.offset > at {
            out.push(raw(at, f.offset - at));
        }
        at = f.offset.checked_add(f.size).ok_or("field past the end")?;
        if at > size {
            return Err(format!("{name}: field `{}` ends at {at:#x}, past the size {size:#x}", f.name));
        }
        out.push(f);
    }
    if at < size {
        out.push(raw(at, size - at));
    }
    let mut seen = std::collections::HashSet::new();
    for f in &out {
        if !seen.insert(f.name.as_str()) {
            return Err(format!("{name}: duplicate field name `{}`", f.name));
        }
    }
    Ok(StructDef { name: name.to_owned(), size, fields: out })
}

fn raw(offset: u32, size: u32) -> Field {
    Field { offset, size, name: format!("raw_{offset:x}"), ty: "raw".into(), kind: Kind::Bytes }
}
