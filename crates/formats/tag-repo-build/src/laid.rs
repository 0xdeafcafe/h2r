//! A tag's tree laid out into blocks apart from any set: [`lay`] gives a
//! [`Laid`], which [`crate::build::to_tag_set_reusing`] turns into the
//! set's [`map::build::Block`]s. A laid tree names tags by key, raw
//! resources by their record and a BSP descriptor by the keys its element
//! names, so it follows from the tag alone and a build can keep it for the
//! next one (docs/tools/workspace/tag-workspace.md, "Build speed").
//!
//! Its sharing keys are salted with the tag's key where a block must not
//! be shared with another tag's ([`crate::build::IN_PLACE`] and
//! [`crate::build::OWN_BLOCKS`] groups, BSP descriptors), and with its
//! place in the tag too where each list is its own
//! ([`crate::build::APART`]), never with the tag's place in the set.
//!
//! The file form ([`Laid::encode`]): `LAID`, [`LAID_VERSION`] (u32), then
//! the root block. A block is its bytes (u32 length, bytes), its
//! alignment (u32), its sharing key (u64), its field count (u32), and per
//! field its offset (u32), a kind byte and the kind's body. Integers are
//! little-endian; text is a u32 length and UTF-8.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use map::FourCC;

use crate::build::{APART, IN_PLACE, OWN_BLOCKS};
use tags::repo::format::{file_code, file_of};
use tags::repo::{Error, Origin, RawRes, Result, TagKey, Tree, Value};

/// Raised when a laid tree of the same tag would differ, or its file form
/// changes.
pub const LAID_VERSION: u32 = 3;
const MAGIC: &[u8; 4] = b"LAID";

/// One block of a laid tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Laid {
    /// Element bytes; a dangling reference's word is filled when the set
    /// is known.
    pub bytes: Vec<u8>,
    /// Address alignment (at least 1).
    pub align: u32,
    /// Sharing key ([`map::build::Block::share`]); the root's is dropped.
    pub share: u64,
    /// Layout-dependent fields by byte offset, in the node's field order.
    pub fields: Vec<(u32, LaidField)>,
}

/// A layout-dependent field of a [`Laid`] block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaidField {
    /// A tag block of `count` elements.
    Block { count: u32, child: Laid },
    /// A data reference.
    Data(Laid),
    /// A datum of this tag.
    Ref(TagKey),
    /// A string ID.
    String(String),
    /// A raw-resource pointer.
    Raw(RawRes),
    /// A BSP descriptor: the `sbsp` and `ltmp` references of its element,
    /// in field order.
    Bsp(Vec<TagKey>),
}

/// `tree`, the tree of tag `key`, laid out.
pub fn lay(key: &TagKey, tree: &Tree) -> Result<Laid> {
    Layer {
        key,
        tree,
        hashes: HashMap::new(),
    }
    .block(0, 0, 0)
}

struct Layer<'a> {
    key: &'a TagKey,
    tree: &'a Tree,
    /// Content hash per node.
    hashes: HashMap<u32, u64>,
}

impl<'a> Layer<'a> {
    /// Content hash of node `n` and everything below it.
    fn hash(&mut self, n: u32, depth: u32) -> u64 {
        if let Some(&h) = self.hashes.get(&n) {
            return h;
        }
        let tree: &'a Tree = self.tree;
        let node = &tree.nodes[n as usize];
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (node.align, node.size, node.count, &node.bytes).hash(&mut h);
        for (o, v) in &node.fields {
            o.hash(&mut h);
            match v {
                Value::Block(c) | Value::Data(c) => {
                    (0u8, matches!(v, Value::Data(_))).hash(&mut h);
                    if depth < 64 {
                        self.hash(*c, depth + 1).hash(&mut h);
                    }
                }
                Value::Ref(k) => (1u8, k).hash(&mut h),
                Value::String(s) => (2u8, s).hash(&mut h),
                Value::Raw(r) => (3u8, &tree.raws[*r as usize]).hash(&mut h),
                // Descriptors are per scenario: never share them.
                Value::Bsp => (4u8, self.key, n).hash(&mut h),
            }
        }
        let h = h.finish();
        self.hashes.insert(n, h);
        h
    }

    /// Node `n` laid out. `place` names where the tree has it: the field
    /// offsets down to it from the root.
    fn block(&mut self, n: u32, depth: u32, place: u64) -> Result<Laid> {
        if depth > 64 {
            return Err(Error::Invalid(format!(
                "{}: blocks nested too deep (a cycle?)",
                self.key
            )));
        }
        let tree: &'a Tree = self.tree;
        let node = &tree.nodes[n as usize];
        let mut share = self.hash(n, 0);
        if IN_PLACE.contains(&&self.key.group.0) {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (share, b"rewritten at load", self.key).hash(&mut h);
            share = h.finish();
        } else if OWN_BLOCKS.contains(&&self.key.group.0) {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (share, b"inside its own tag", self.key).hash(&mut h);
            share = h.finish();
        } else if APART.contains(&&self.key.group.0) {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (share, b"one list of its own", self.key, place).hash(&mut h);
            share = h.finish();
        }
        let size = node.size.max(1);
        let mut fields = Vec::with_capacity(node.fields.len());
        for (o, v) in &node.fields {
            let o = *o;
            let below = || {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (place, o).hash(&mut h);
                h.finish()
            };
            let field = match v {
                Value::Block(c) => {
                    let count = u32::from_le_bytes(
                        node.bytes[o as usize..o as usize + 4]
                            .try_into()
                            .expect("4"),
                    );
                    LaidField::Block {
                        count,
                        child: self.block(*c, depth + 1, below())?,
                    }
                }
                Value::Data(c) => LaidField::Data(self.block(*c, depth + 1, below())?),
                Value::Ref(k) => LaidField::Ref(k.clone()),
                Value::String(s) => LaidField::String(s.clone()),
                Value::Raw(r) => LaidField::Raw(tree.raws[*r as usize].clone()),
                Value::Bsp => {
                    // The element's references name the BSP and lightmap.
                    let e = o - o % size;
                    let refs = node
                        .fields
                        .iter()
                        .filter(|(k, _)| (e..e + size).contains(k))
                        .filter_map(|(_, v)| match v {
                            Value::Ref(r) if matches!(&r.group.0, b"sbsp" | b"ltmp") => {
                                Some(r.clone())
                            }
                            _ => None,
                        })
                        .collect();
                    LaidField::Bsp(refs)
                }
            };
            fields.push((o, field));
        }
        Ok(Laid {
            bytes: node.bytes.clone(),
            align: node.align.max(1),
            share,
            fields,
        })
    }
}

impl Laid {
    /// The file form (module docs).
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&LAID_VERSION.to_le_bytes());
        self.put(&mut out);
        out
    }

    /// A laid tree from its file form; anything else is an error.
    pub fn decode(bytes: &[u8]) -> Result<Laid> {
        let mut r = Reader { b: bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return Err(bad("not a laid tree"));
        }
        let v = r.u32()?;
        if v != LAID_VERSION {
            return Err(bad(format!("version {v}, not {LAID_VERSION}")));
        }
        let laid = r.laid(0)?;
        if r.at != bytes.len() {
            return Err(bad("bytes after the tree"));
        }
        Ok(laid)
    }

    fn put(&self, out: &mut Vec<u8>) {
        put_bytes(out, &self.bytes);
        out.extend_from_slice(&self.align.to_le_bytes());
        out.extend_from_slice(&self.share.to_le_bytes());
        out.extend_from_slice(&(self.fields.len() as u32).to_le_bytes());
        for (o, f) in &self.fields {
            out.extend_from_slice(&o.to_le_bytes());
            match f {
                LaidField::Block { count, child } => {
                    out.push(0);
                    out.extend_from_slice(&count.to_le_bytes());
                    child.put(out);
                }
                LaidField::Data(child) => {
                    out.push(1);
                    child.put(out);
                }
                LaidField::Ref(k) => {
                    out.push(2);
                    put_key(out, k);
                }
                LaidField::String(s) => {
                    out.push(3);
                    put_bytes(out, s.as_bytes());
                }
                LaidField::Raw(r) => {
                    out.push(4);
                    match r.origin {
                        Origin::Local => out.push(0xff),
                        Origin::External { file, offset } => {
                            out.push(file_code(file));
                            out.extend_from_slice(&offset.to_le_bytes());
                        }
                    }
                    out.extend_from_slice(&r.len.to_le_bytes());
                    out.extend_from_slice(&r.hash);
                }
                LaidField::Bsp(refs) => {
                    out.push(5);
                    out.extend_from_slice(&(refs.len() as u32).to_le_bytes());
                    for k in refs {
                        put_key(out, k);
                    }
                }
            }
        }
    }
}

fn bad(why: impl Into<String>) -> Error {
    Error::Format(format!("laid tree: {}", why.into()))
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn put_key(out: &mut Vec<u8>, k: &TagKey) {
    out.extend_from_slice(&k.group.0);
    put_bytes(out, k.path.as_bytes());
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&e| e <= self.b.len())
            .ok_or_else(|| bad("cut short"))?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("8")))
    }
    fn bytes(&mut self) -> Result<Vec<u8>> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
    fn text(&mut self) -> Result<String> {
        String::from_utf8(self.bytes()?).map_err(|_| bad("text not UTF-8"))
    }
    fn key(&mut self) -> Result<TagKey> {
        let group: [u8; 4] = self.take(4)?.try_into().expect("4");
        let group = FourCC(group);
        Ok(TagKey::new(group, self.text()?))
    }
    fn laid(&mut self, depth: u32) -> Result<Laid> {
        if depth > 65 {
            return Err(bad("blocks nested too deep"));
        }
        let bytes = self.bytes()?;
        let align = self.u32()?;
        let share = self.u64()?;
        let n = self.u32()? as usize;
        let mut fields = Vec::with_capacity(n.min(self.b.len() - self.at));
        for _ in 0..n {
            let o = self.u32()?;
            let f = match self.u8()? {
                0 => {
                    let count = self.u32()?;
                    LaidField::Block {
                        count,
                        child: self.laid(depth + 1)?,
                    }
                }
                1 => LaidField::Data(self.laid(depth + 1)?),
                2 => LaidField::Ref(self.key()?),
                3 => LaidField::String(self.text()?),
                4 => {
                    let origin = match self.u8()? {
                        0xff => Origin::Local,
                        c => Origin::External {
                            file: file_of(c).ok_or_else(|| bad(format!("file code {c}")))?,
                            offset: self.u32()?,
                        },
                    };
                    let len = self.u32()?;
                    let hash: [u8; 32] = self.take(32)?.try_into().expect("32");
                    LaidField::Raw(RawRes { origin, len, hash })
                }
                5 => {
                    let n = self.u32()? as usize;
                    let mut refs = Vec::with_capacity(n.min(self.b.len() - self.at));
                    for _ in 0..n {
                        refs.push(self.key()?);
                    }
                    LaidField::Bsp(refs)
                }
                k => return Err(bad(format!("field kind {k}"))),
            };
            let width = match f {
                LaidField::Block { .. } | LaidField::Data(_) => 8,
                LaidField::Bsp(_) => 12,
                _ => 4,
            };
            if o as usize + width > bytes.len() {
                return Err(bad(format!("field at {o:#x} past the block's bytes")));
            }
            fields.push((o, f));
        }
        Ok(Laid {
            bytes,
            align,
            share,
            fields,
        })
    }
}
