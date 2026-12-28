//! Room ambience and collision materials in the level's tag document.

use map::TagId;

use crate::app::interact::list_at;
use crate::app::tag_api;
use crate::app::{TagDoc, TagWrite};

const AMBIENCE: &str = "room ambience";
const SURFACE_SOUND: &str = "surface sound";

pub(in crate::app) fn is_step(label: &str) -> bool {
    matches!(label, "set room ambience" | "set surface sound")
}

pub(crate) struct Entry {
    pub index: i16,
    pub name: String,
    pub tag: Option<TagId>,
}

pub(crate) struct Palette {
    tag: TagId,
    address: u32,
    label: &'static str,
    pub current: i16,
    pub entries: Vec<Entry>,
    pub off: Option<String>,
}

impl Palette {
    fn read(doc: &TagDoc, tag: TagId, path: &str, label: &'static str, entries: Vec<Entry>) -> Option<Self> {
        let (at, _, field) = tag_api::resolve(doc, tag, path).ok()?;
        let address = at + field.offset;
        let current = i16::from_le_bytes(doc.read(tag, address, 2)?.try_into().ok()?);
        let off = doc.write_refusal(tag, address, 2, false);
        Some(Self { tag, address, label, current, entries, off })
    }

    pub(crate) fn edit(&self, index: i16) -> Option<TagWrite> {
        (self.current != index && self.off.is_none() && (index == -1 || self.entries.iter().any(|e| e.index == index)))
            .then(|| TagWrite { tag: self.tag, address: self.address, bytes: index.to_le_bytes().to_vec(), label: self.label.into(), merge: None })
    }
}

fn rows(doc: &TagDoc, tag: TagId, block: &str) -> Option<(Vec<u8>, usize)> {
    let (pair, child) = list_at(doc, tag, block).ok()?;
    let (count, start) = doc.block(tag, pair, &child)?;
    let bytes = if count == 0 { Vec::new() } else { doc.read(tag, start, count.checked_mul(child.size)?)? };
    Some((bytes, usize::try_from(child.size).ok().filter(|&n| n > 0)?))
}

pub(crate) fn ambience(doc: &TagDoc, bsp: TagId, room: u32) -> Option<Palette> {
    let (bytes, stride) = rows(doc, bsp, "background_sound_palette")?;
    let entries = bytes.chunks_exact(stride).enumerate().filter_map(|(index, row)| {
        // sbsp.txt: a 32-byte name followed by a looping sound reference.
        let text = row.get(..32)?;
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        let name = std::str::from_utf8(&text[..end]).ok()?.trim().to_owned();
        let id = TagId(u32::from_le_bytes(row.get(0x24..0x28)?.try_into().ok()?));
        let tag = doc.tag(id).filter(|t| t.group.0 == *b"lsnd").map(|t| t.id);
        (!name.is_empty()).then_some(Entry { index: i16::try_from(index).ok()?, name, tag })
    }).collect();
    Palette::read(doc, bsp, &format!("clusters[{room}].background_sound_index"), AMBIENCE, entries)
}

pub(crate) fn sounds_like(doc: &TagDoc, bsp: TagId, shader: TagId) -> Option<Palette> {
    let (bytes, stride) = rows(doc, bsp, "collision_materials")?;
    // A render shader need not have a collision material. If several slots
    // use it, the selected render faces cannot name one of them.
    let mut matching = bytes.chunks_exact(stride).enumerate().filter(|(_, row)| {
        row.get(0x10..0x14) == Some(shader.0.to_le_bytes().as_slice())
    });
    let (slot, _) = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    let globals = doc.tags().iter().find(|t| t.group.0 == *b"matg")?.id;
    let (bytes, stride) = rows(doc, globals, "materials")?;
    let entries: Vec<_> = bytes.chunks_exact(stride).enumerate().filter_map(|(index, row)| {
        let name = doc.string(u32::from_le_bytes(row.get(..4)?.try_into().ok()?))?.replace('_', " ");
        Some(Entry { index: i16::try_from(index).ok()?, name, tag: None })
    }).collect();
    if entries.is_empty() {
        return None;
    }
    Palette::read(doc, bsp, &format!("collision_materials[{slot}].global_material_index"), SURFACE_SOUND, entries)
}
