//! A Halo 3 tag as a tree of named values, and back to bytes.
//!
//! [`H3Map::read_typed`] reads a tag's root struct at its address and follows
//! every block and data pointer to the bytes it names, decoding each struct by
//! its [`StructDef`](crate::def::StructDef). [`Tag::segments`] writes the tree
//! back as the byte ranges of tag memory it came from, at their recorded
//! addresses, so a read followed by a write reproduces the tag's bytes.
//!
//! Tag memory is not one blob per tag: a block's elements may lie anywhere in
//! the tag image, and two blocks may name the same bytes. The tree keeps each
//! block's address; it does not lay blocks out afresh.

use std::fmt;
use std::io::{Read, Seek};

use crate::def::{self, Field, GroupDef, Kind, StructDef};
use crate::{Error, FourCc, H3Map, Result, TagId};

/// A source of tag memory by address.
pub trait TagMemory {
    /// `len` bytes at the tag-space address `addr`.
    fn read_addr(&mut self, addr: u32, len: usize) -> Result<Vec<u8>>;
}

impl<R: Read + Seek> TagMemory for H3Map<R> {
    fn read_addr(&mut self, addr: u32, len: usize) -> Result<Vec<u8>> {
        self.read_tag_addr(addr, len)
    }
}

/// A tag reference: a group and the datum of the tag it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagRef {
    /// The group, or the none code.
    pub group: FourCc,
    /// The two words between the group and the datum (zero in a cache file).
    pub words: [u32; 2],
    /// The tag it names, or the none datum.
    pub datum: TagId,
}

/// A data reference and the bytes it points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataRef {
    /// The recorded size.
    pub size: u32,
    /// The words at +4, +8 and +16 (zero in a cache file).
    pub words: [u32; 3],
    /// Where the bytes are in tag space.
    pub addr: u32,
    /// The bytes; empty when the size is zero.
    pub data: Vec<u8>,
}

/// A block: where its elements are, and the elements.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// Where the elements are in tag space; zero for an empty block.
    pub addr: u32,
    /// The block's third word (zero in a cache file).
    pub extra: u32,
    /// The elements in order.
    pub elements: Vec<Struct>,
}

/// A decoded field.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// An integer of any width and sign.
    Int(i64),
    /// A float.
    Float(f32),
    /// Several floats.
    Floats(Vec<f32>),
    /// Several 16-bit integers.
    Ints(Vec<i16>),
    /// An enum's raw value.
    Enum(u32),
    /// A flag word.
    Flags(u32),
    /// A string id, not decoded.
    StringId(u32),
    /// A datum or other opaque word.
    Datum(u32),
    /// Bytes kept as they are.
    Bytes(Vec<u8>),
    /// A tag reference.
    TagRef(TagRef),
    /// A data reference.
    DataRef(DataRef),
    /// A block.
    Block(Block),
}

/// A decoded struct: its definition and one value per field.
#[derive(Clone)]
pub struct Struct {
    /// The layout.
    pub def: &'static StructDef,
    /// One value per field of `def`, in order.
    pub values: Vec<Value>,
}

impl PartialEq for Struct {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.def, other.def) && self.values == other.values
    }
}

impl fmt::Debug for Struct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct(&self.def.name);
        for (field, v) in self.def.fields.iter().zip(&self.values) {
            if field.ty != "raw" {
                d.field(&field.name, v);
            }
        }
        d.finish()
    }
}

impl Struct {
    /// The value of the field with this name.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(self.def.index(name)?)
    }

    /// An integer, enum or flag field's value.
    pub fn int(&self, name: &str) -> Option<i64> {
        match self.get(name)? {
            Value::Int(v) => Some(*v),
            Value::Enum(v) | Value::Flags(v) | Value::StringId(v) | Value::Datum(v) => Some(*v as i64),
            _ => None,
        }
    }

    /// A float field's value.
    pub fn float(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            Value::Float(v) => Some(*v),
            _ => None,
        }
    }

    /// A multi-float field's components.
    pub fn floats(&self, name: &str) -> Option<&[f32]> {
        match self.get(name)? {
            Value::Floats(v) => Some(v),
            _ => None,
        }
    }

    /// A block's elements.
    pub fn block(&self, name: &str) -> Option<&[Struct]> {
        match self.get(name)? {
            Value::Block(b) => Some(&b.elements),
            _ => None,
        }
    }

    /// A tag reference field.
    pub fn tag_ref(&self, name: &str) -> Option<&TagRef> {
        match self.get(name)? {
            Value::TagRef(r) => Some(r),
            _ => None,
        }
    }

    /// A data reference field.
    pub fn data(&self, name: &str) -> Option<&DataRef> {
        match self.get(name)? {
            Value::DataRef(r) => Some(r),
            _ => None,
        }
    }

    /// A byte field (a colour, a hash, a fixed string).
    pub fn bytes(&self, name: &str) -> Option<&[u8]> {
        match self.get(name)? {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// An `ascii` field as text, up to its first NUL.
    pub fn text(&self, name: &str) -> Option<String> {
        let b = self.bytes(name)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Some(String::from_utf8_lossy(&b[..end]).into_owned())
    }

    /// The name of an enum field's value, if the definition names it.
    pub fn enum_name(&self, name: &str) -> Option<&'static str> {
        let def: &'static StructDef = self.def;
        let i = def.index(name)?;
        let Kind::Enum(_, options) = &def.fields[i].kind else { return None };
        let Value::Enum(v) = self.values[i] else { return None };
        options.iter().find(|(o, _)| *o == v).map(|(_, n)| n.as_str())
    }

    /// The names of the bits set in a flags field; a set bit the definition
    /// does not name is left out.
    pub fn flag_names(&self, name: &str) -> Option<Vec<&'static str>> {
        let def: &'static StructDef = self.def;
        let i = def.index(name)?;
        let Kind::Flags(_, bits) = &def.fields[i].kind else { return None };
        let Value::Flags(v) = self.values[i] else { return None };
        Some(bits.iter().filter(|(b, _)| *b < 32 && v & (1 << b) != 0).map(|(_, n)| n.as_str()).collect())
    }

    /// This struct and every struct below it, counted.
    pub fn count(&self) -> usize {
        1 + self
            .values
            .iter()
            .map(|v| match v {
                Value::Block(b) => b.elements.iter().map(Struct::count).sum(),
                _ => 0,
            })
            .sum::<usize>()
    }
}

/// A range of tag memory: what [`Tag::segments`] writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Where it is in tag space.
    pub addr: u32,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

/// A tag read through its definition.
#[derive(Debug, Clone)]
pub struct Tag {
    /// The tag's datum in its map.
    pub id: TagId,
    /// Where its root struct is in tag space.
    pub addr: u32,
    /// Its group's definition.
    pub def: &'static GroupDef,
    /// The root struct.
    pub root: Struct,
}

impl Tag {
    /// The tag as the ranges of tag memory it occupies, sorted by address:
    /// the root struct, every block's elements, every data reference's bytes.
    /// Two blocks that name the same bytes give two equal segments.
    pub fn segments(&self) -> Result<Vec<Segment>> {
        let mut segs = Vec::new();
        let mut root = Vec::with_capacity(self.def.root.size as usize);
        encode_struct(&self.root, &mut root, &mut segs)?;
        segs.push(Segment { addr: self.addr, bytes: root });
        segs.sort_by_key(|s| s.addr);
        Ok(segs)
    }

    /// The root struct's bytes alone.
    pub fn root_bytes(&self) -> Result<Vec<u8>> {
        let mut root = Vec::new();
        encode_struct(&self.root, &mut root, &mut Vec::new())?;
        Ok(root)
    }
}

impl<R: Read + Seek> H3Map<R> {
    /// Reads a tag through its group's definition: the root struct, and
    /// everything its blocks and data references point at.
    pub fn read_typed(&mut self, id: TagId) -> Result<Tag> {
        let code = self.tag_group(id)?;
        let def = def::group(code)
            .ok_or_else(|| Error::Unsupported(format!("no definition for group {code:?}")))?;
        let addr = self.tag(id)?.vaddr;
        read_root(self, id, addr, def)
    }
}

/// Reads a root struct of `def` at `addr` from tag memory.
pub fn read_root<M: TagMemory>(mem: &mut M, id: TagId, addr: u32, def: &'static GroupDef) -> Result<Tag> {
    let bytes = mem.read_addr(addr, def.root.size as usize)?;
    let root = decode_struct(mem, &def.root, &bytes)?;
    Ok(Tag { id, addr, def, root })
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn be_n(b: &[u8]) -> u32 {
    b.iter().fold(0u32, |a, &x| (a << 8) | x as u32)
}

/// Decodes one struct of `def` from exactly `def.size` bytes.
fn decode_struct<M: TagMemory>(mem: &mut M, def: &'static StructDef, bytes: &[u8]) -> Result<Struct> {
    debug_assert_eq!(bytes.len(), def.size as usize);
    let mut values = Vec::with_capacity(def.fields.len());
    for f in &def.fields {
        let b = &bytes[f.offset as usize..(f.offset + f.size) as usize];
        values.push(decode_field(mem, f, b)?);
    }
    Ok(Struct { def, values })
}

fn decode_field<M: TagMemory>(mem: &mut M, f: &'static Field, b: &[u8]) -> Result<Value> {
    Ok(match &f.kind {
        Kind::I8 => Value::Int(b[0] as i8 as i64),
        Kind::U8 => Value::Int(b[0] as i64),
        Kind::I16 => Value::Int(be16(b) as i16 as i64),
        Kind::U16 => Value::Int(be16(b) as i64),
        Kind::I32 => Value::Int(be32(b) as i32 as i64),
        Kind::U32 => Value::Int(be32(b) as i64),
        Kind::F32 => Value::Float(f32::from_bits(be32(b))),
        Kind::Floats(_) => Value::Floats(b.chunks_exact(4).map(|c| f32::from_bits(be32(c))).collect()),
        Kind::Ints16(_) => Value::Ints(b.chunks_exact(2).map(|c| be16(c) as i16).collect()),
        Kind::Enum(..) => Value::Enum(be_n(b)),
        Kind::Flags(..) => Value::Flags(be_n(b)),
        Kind::StringId => Value::StringId(be32(b)),
        Kind::Datum => Value::Datum(be32(b)),
        Kind::Bytes => Value::Bytes(b.to_vec()),
        Kind::TagRef => Value::TagRef(TagRef {
            group: FourCc(be32(b)),
            words: [be32(&b[4..]), be32(&b[8..])],
            datum: TagId(be32(&b[12..])),
        }),
        Kind::DataRef => {
            let (size, addr) = (be32(b), be32(&b[12..]));
            let data = if size == 0 {
                Vec::new()
            } else if addr == 0 {
                return Err(Error::Invalid(format!("data `{}` has {size} bytes and no address", f.name)));
            } else {
                mem.read_addr(addr, size as usize)?
            };
            Value::DataRef(DataRef { size, words: [be32(&b[4..]), be32(&b[8..]), be32(&b[16..])], addr, data })
        }
        Kind::Block(element) => {
            let (count, addr, extra) = (be32(b), be32(&b[4..]), be32(&b[8..]));
            let mut elements = Vec::new();
            if count > 0 {
                if addr == 0 {
                    return Err(Error::Invalid(format!("block `{}` has {count} elements and no address", f.name)));
                }
                let stride = element.size as usize;
                if stride == 0 {
                    return Err(Error::Invalid(format!("block `{}` has {count} elements of an unknown layout", f.name)));
                }
                let total = (count as usize)
                    .checked_mul(stride)
                    .ok_or_else(|| Error::Invalid(format!("block `{}` is too large", f.name)))?;
                let buf = mem.read_addr(addr, total)?;
                elements.reserve(count as usize);
                for chunk in buf.chunks_exact(stride) {
                    elements.push(decode_struct(mem, element, chunk)?);
                }
            }
            Value::Block(Block { addr, extra, elements })
        }
    })
}

fn mismatch(f: &Field) -> Error {
    Error::Invalid(format!("value of field `{}` does not fit its type `{}`", f.name, f.ty))
}

fn put_n(out: &mut Vec<u8>, v: u64, width: usize) {
    out.extend_from_slice(&v.to_be_bytes()[8 - width..]);
}

/// Appends a struct's bytes to `out`, and the ranges its blocks and data
/// occupy to `segs`.
fn encode_struct(s: &Struct, out: &mut Vec<u8>, segs: &mut Vec<Segment>) -> Result<()> {
    if s.values.len() != s.def.fields.len() {
        return Err(Error::Invalid(format!("struct `{}` has the wrong number of values", s.def.name)));
    }
    for (f, v) in s.def.fields.iter().zip(&s.values) {
        let before = out.len();
        match (&f.kind, v) {
            (Kind::I8 | Kind::U8 | Kind::I16 | Kind::U16 | Kind::I32 | Kind::U32, Value::Int(i)) => {
                put_n(out, *i as u64, f.size as usize)
            }
            (Kind::F32, Value::Float(x)) => out.extend_from_slice(&x.to_bits().to_be_bytes()),
            (Kind::Floats(n), Value::Floats(xs)) if xs.len() == *n as usize => {
                for x in xs {
                    out.extend_from_slice(&x.to_bits().to_be_bytes());
                }
            }
            (Kind::Ints16(n), Value::Ints(xs)) if xs.len() == *n as usize => {
                for x in xs {
                    out.extend_from_slice(&x.to_be_bytes());
                }
            }
            (Kind::Enum(..), Value::Enum(x)) | (Kind::Flags(..), Value::Flags(x)) => {
                put_n(out, *x as u64, f.size as usize)
            }
            (Kind::StringId, Value::StringId(x)) | (Kind::Datum, Value::Datum(x)) => {
                out.extend_from_slice(&x.to_be_bytes())
            }
            (Kind::Bytes, Value::Bytes(b)) if b.len() == f.size as usize => out.extend_from_slice(b),
            (Kind::TagRef, Value::TagRef(r)) => {
                out.extend_from_slice(&r.group.0.to_be_bytes());
                out.extend_from_slice(&r.words[0].to_be_bytes());
                out.extend_from_slice(&r.words[1].to_be_bytes());
                out.extend_from_slice(&r.datum.0.to_be_bytes());
            }
            (Kind::DataRef, Value::DataRef(d)) => {
                for w in [d.size, d.words[0], d.words[1], d.addr, d.words[2]] {
                    out.extend_from_slice(&w.to_be_bytes());
                }
                if !d.data.is_empty() {
                    segs.push(Segment { addr: d.addr, bytes: d.data.clone() });
                }
            }
            (Kind::Block(element), Value::Block(b)) => {
                for w in [b.elements.len() as u32, b.addr, b.extra] {
                    out.extend_from_slice(&w.to_be_bytes());
                }
                if !b.elements.is_empty() {
                    let mut buf = Vec::with_capacity(b.elements.len() * element.size as usize);
                    for e in &b.elements {
                        encode_struct(e, &mut buf, segs)?;
                    }
                    segs.push(Segment { addr: b.addr, bytes: buf });
                }
            }
            _ => return Err(mismatch(f)),
        }
        if out.len() - before != f.size as usize {
            return Err(mismatch(f));
        }
    }
    Ok(())
}
