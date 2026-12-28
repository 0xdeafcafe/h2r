//! An owned list entry. Addresses belong to one document and never travel.
//! A cut can outlive both its source slot and the map that contained it.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{BlockOp, Copied, Kind, Layout, TagDoc, TagId, TagWrite, tag_api};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(with = "hex")]
    pub bytes: Vec<u8>,
    #[serde(default)]
    pub contents: Contents,
}

/// Indexed by field offset, including when two fields have the same name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Contents {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    children: BTreeMap<u32, Child>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    names: BTreeMap<u32, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Child {
    List { layout: String, entries: Vec<Entry> },
    Data(#[serde(with = "hex")] Vec<u8>),
}

mod hex {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        use std::fmt::Write;
        let mut text = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            write!(text, "{b:02x}").unwrap();
        }
        s.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        text.is_ascii()
            .then(|| crate::fields::parse_hex(&text))
            .flatten()
            .ok_or_else(|| serde::de::Error::custom("expected hex bytes"))
    }
}

impl From<Vec<u8>> for Entry {
    fn from(bytes: Vec<u8>) -> Self {
        Self { bytes, ..Self::default() }
    }
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

impl Entry {
    pub(crate) fn read(doc: &TagDoc, tag: TagId, at: u32, layout: &Layout) -> Result<Self, String> {
        Self::capture(doc, tag, at, layout, 0)
    }

    fn capture(doc: &TagDoc, tag: TagId, at: u32, layout: &Layout, depth: usize) -> Result<Self, String> {
        if depth >= 16 {
            return Err(format!("{}: its lists go too deep to copy", layout.name));
        }
        let mut bytes = doc.read(tag, at, layout.size).ok_or("the element is outside the tag")?;
        let mut contents = Contents::default();
        for f in &layout.fields {
            let i = f.offset as usize;
            let name = match &f.kind {
                Kind::Block(_) | Kind::Data => {
                    let n = word(&bytes, i);
                    let a = word(&bytes, i + 4);
                    bytes[i + 4..i + 8].fill(0);
                    if n == 0 {
                        continue;
                    }
                    let outside = || format!("{}: its contents are outside the tag", f.name);
                    let payload = if let Kind::Block(child) = &f.kind {
                        doc.block(tag, at + f.offset, child).ok_or_else(outside)?;
                        let entries = (0..n)
                            .map(|j| Self::capture(doc, tag, a + j * child.size, child, depth + 1))
                            .collect::<Result<_, _>>()?;
                        Child::List {
                            layout: child.name.clone(),
                            entries,
                        }
                    } else {
                        Child::Data(doc.read(tag, a, n).ok_or_else(outside)?)
                    };
                    contents.children.insert(f.offset, payload);
                    continue;
                }
                Kind::StringId => doc.string(word(&bytes, i)).map(str::to_owned),
                Kind::TagRef { .. } | Kind::Datum { .. } => {
                    let id = word(&bytes, if matches!(f.kind, Kind::TagRef { .. }) { i + 4 } else { i });
                    doc.tag(TagId(id))
                        .filter(|t| !t.name.starts_with('#'))
                        .map(|t| format!("{}:{}", tags::defs::fourcc_text(t.group), t.name))
                }
                _ => continue,
            };
            if let Some(name) = name {
                contents.names.insert(f.offset, name);
            }
        }
        Ok(Self { bytes, contents })
    }

    /// Check the entire envelope against the receiving layout before any
    /// writes. In particular, an old clip with live counts but no payloads
    /// cannot be pasted as a collection of empty lists.
    pub(crate) fn check(&self, layout: &Layout, plan: &mut Copied) -> Result<(), String> {
        if self.bytes.len() != layout.size as usize {
            return Err(format!("a copied element is not laid out as {}'s are", layout.name));
        }
        let mut found = 0;
        for f in &layout.fields {
            if !matches!(f.kind, Kind::Block(_) | Kind::Data) {
                continue;
            }
            let n = word(&self.bytes, f.offset as usize);
            if n == 0 {
                continue;
            }
            found += 1;
            match (&f.kind, self.contents.children.get(&f.offset)) {
                (Kind::Data, Some(Child::Data(data))) if data.len() == n as usize => plan.data += 1,
                (Kind::Block(child), Some(Child::List { layout, entries })) if layout == &child.name && entries.len() == n as usize => {
                    plan.lists += 1;
                    plan.elements += n;
                    for entry in entries {
                        entry.check(child, plan)?;
                    }
                }
                _ => return Err(format!("{}: missing or incompatible copied contents. Copy the entry again", f.name)),
            }
        }
        if found != self.contents.children.len() {
            return Err(format!("{}: the copied children do not fit this layout", layout.name));
        }
        Ok(())
    }

    /// Resolve only named fields, never an address or an arbitrary word
    /// that happens to be a valid ID in the other map.
    pub(crate) fn rebind(&mut self, doc: &TagDoc, tag: TagId, layout: &Layout, path: &str, missing: &mut Vec<String>) {
        for f in &layout.fields {
            let i = f.offset as usize;
            let name = self.contents.names.get(&f.offset);
            let at = match &f.kind {
                Kind::Block(child) => {
                    if let Some(Child::List { entries, .. }) = self.contents.children.get_mut(&f.offset) {
                        for (j, e) in entries.iter_mut().enumerate() {
                            e.rebind(doc, tag, child, &format!("{path}.{}[{j}]", f.name), missing);
                        }
                    }
                    continue;
                }
                Kind::Raw if !matches!(word(&self.bytes, i), 0 | u32::MAX) => {
                    // A resource offset is meaningful only in its cache.
                    // The clipboard has no resource file to resolve it in.
                    self.bytes[i..i + 4].fill(0xff);
                    for size in &layout.fields {
                        if matches!(size.kind, Kind::RawSize { of } if of == f.offset) {
                            let j = size.offset as usize;
                            self.bytes[j..j + 4].fill(0);
                        }
                    }
                    missing.push(format!("{path}.{} (resource in the source cache)", f.name));
                    continue;
                }
                Kind::Bsp => {
                    let descriptor = &mut self.bytes[i..i + f.kind.width() as usize];
                    if descriptor.iter().any(|b| *b != 0) {
                        descriptor.fill(0);
                        missing.push(format!("{path}.{} (source level structure)", f.name));
                    }
                    continue;
                }
                Kind::StringId | Kind::Datum { .. } => i,
                Kind::TagRef { .. } => i + 4,
                _ => continue,
            };
            let old = word(&self.bytes, at);
            if old == u32::MAX || (old == 0 && matches!(f.kind, Kind::StringId)) {
                continue;
            }
            let id = match (&f.kind, name) {
                (Kind::StringId, Some(s)) => doc.string_id(s).or_else(|| {
                    // The writer adds this name in the same undo step.
                    doc.check_new_string(s).ok().map(|_| u32::MAX)
                }),
                (Kind::TagRef { groups } | Kind::Datum { groups }, Some(s)) => s
                    .split_once(':')
                    .and_then(|(group, path)| Some(tags::repo::TagKey::new(tags::defs::parse_fourcc(group)?, path)))
                    .and_then(|key| tag_api::find_key(doc, &key))
                    .and_then(|id| doc.tag(id))
                    .filter(|t| doc.fits(t.group, groups) && doc.naming_refusal(tag, t.id).is_none())
                    .map(|t| {
                        if at != i {
                            self.bytes[i..at].copy_from_slice(&t.group.as_u32().to_le_bytes());
                        }
                        t.id.0
                    }),
                _ => None,
            };
            if id.is_none() {
                let what = name.cloned().unwrap_or_else(|| format!("{old:#010x}"));
                missing.push(format!("{path}.{} ({what})", f.name));
                self.contents.names.remove(&f.offset);
            }
            self.bytes[at..at + 4].copy_from_slice(&id.unwrap_or(u32::MAX).to_le_bytes());
        }
    }

    pub(crate) fn unchecked(&self, group: map::FourCC, place: &str, layout: &Layout, only: Option<&str>) -> usize {
        let mut count = super::entry_numbers(group, place, layout, &self.bytes, only);
        for f in &layout.fields {
            if let (Kind::Block(child), Some(Child::List { entries, .. })) = (&f.kind, self.contents.children.get(&f.offset)) {
                let nested = format!("{place}.{}", f.name);
                count += entries.iter().map(|e| e.unchecked(group, &nested, child, only)).sum::<usize>();
            }
        }
        count
    }

    /// When a full child disappears, record the structural change even
    /// though no subsequent allocation will announce it to list views.
    pub(crate) fn replace(&self, doc: &mut TagDoc, tag: TagId, to: u32, layout: &Layout) -> Result<(), String> {
        for f in &layout.fields {
            if !matches!(f.kind, Kind::Block(_) | Kind::Data) || self.contents.children.contains_key(&f.offset) {
                continue;
            }
            let pair = to + f.offset;
            if doc.pair(tag, pair).is_some_and(|(n, _)| n > 0) {
                match &f.kind {
                    Kind::Block(child) => doc.block_op(tag, pair, child, &BlockOp::Clear)?,
                    Kind::Data => doc.resize_data(tag, to, layout, f.offset, &[], &f.name)?,
                    _ => unreachable!(),
                }
            }
        }
        self.write(doc, tag, to, layout)
    }

    /// Duplicate, Paste and Paste over all allocate children here. Start
    /// with blank pairs, even when replacing an entry with live children.
    pub(crate) fn write(&self, doc: &mut TagDoc, tag: TagId, to: u32, layout: &Layout) -> Result<(), String> {
        let mut bytes = self.bytes.clone();
        for f in &layout.fields {
            if matches!(f.kind, Kind::Block(_) | Kind::Data) {
                let i = f.offset as usize;
                bytes[i..i + 8].fill(0);
            }
        }
        doc.write(TagWrite {
            tag,
            address: to,
            bytes,
            label: format!("copy {}", layout.name),
            merge: None,
        })?;
        for f in &layout.fields {
            match (&f.kind, self.contents.children.get(&f.offset)) {
                (Kind::Block(child), Some(Child::List { entries, .. })) => {
                    let pair = to + f.offset;
                    for _ in entries {
                        doc.block_op(tag, pair, child, &BlockOp::Add)?;
                    }
                    let (_, a) = doc.block(tag, pair, child).ok_or("the copy's nested list moved")?;
                    for (j, e) in entries.iter().enumerate() {
                        e.write(doc, tag, a + j as u32 * child.size, child)?;
                    }
                }
                (Kind::Data, Some(Child::Data(data))) => doc.resize_data(tag, to, layout, f.offset, data, &f.name)?,
                (Kind::StringId, _) if word(&self.bytes, f.offset as usize) == u32::MAX => {
                    if let Some(name) = self.contents.names.get(&f.offset) {
                        doc.set_string(tag, to + f.offset, name, &f.name)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
