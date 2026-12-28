//! What the structure in hand is made of, for the Level pane's Structure
//! rows and `structure.parts` (docs/apps/studio/design/world.md, "Structure"):
//! its rooms with their faces, how many openings join them and the
//! materials its faces wear. The structure in hand is the only one, or the
//! one the camera is in.
use std::sync::Arc;

use geometry_edit::Target;
use map::TagId;

use super::App;
use super::interact::list_at;
use super::tag_tree::leaf;

/// `sbsp +0x5c`: the openings between its rooms, a count and an address.
const OPENINGS: u32 = 0x5c;
/// `sbsp`: the shader's tag id within an entry of its materials.
const SHADER_AT: u32 = 0x8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    pub target: Target,
    /// `Room 12`, by the number the game knows it by.
    pub name: String,
    pub faces: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Material {
    /// The last part of its shader's name.
    pub name: String,
    /// The shader. None: the slot names no shader of this level.
    pub shader: Option<(TagId, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub tag: Option<TagId>,
    pub rooms: Vec<Room>,
    /// None: the structure does not say.
    pub openings: Option<usize>,
    pub materials: Option<Vec<Material>>,
}

type Key = (u64, u64, TagId);

/// The parts of one structure, until the level or a tag of it changes.
#[derive(Default)]
pub struct Cache(Option<(Key, Arc<Parts>)>);

/// What a room is called wherever ick names one.
pub(crate) fn room_words(index: u32) -> String {
    format!("Room {index}")
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What the structure in hand is made of. None: no structure is in
    /// hand, because the level has several and the camera is in none.
    pub fn structure_parts(&mut self) -> Option<Arc<Parts>> {
        let (_, tag) = self.inspected_structure()?;
        let groups = self.bsp_groups();
        let group = groups.iter().find(|g| g.tag == tag)?;
        let key = (self.session.world_rev(), self.tags.rev(), tag);
        if let Some((held, parts)) = &self.structure_cache.0
            && *held == key
        {
            return Some(parts.clone());
        }
        let rooms = group.clusters.iter().map(|row| Room { target: row.target, name: room_words(row.target.index), faces: row.faces }).collect();
        let parts = Arc::new(Parts { tag: Some(tag), rooms, openings: self.openings_of(tag), materials: self.structure_materials(tag) });
        self.structure_cache.0 = Some((key, parts.clone()));
        Some(parts)
    }

    fn openings_of(&self, tag: TagId) -> Option<usize> {
        let root = self.tags.tag(tag)?.address;
        self.tags.pair(tag, root + OPENINGS).map(|(count, _)| count as usize)
    }

    fn structure_materials(&self, tag: TagId) -> Option<Vec<Material>> {
        let (pair, entry) = list_at(&self.tags, tag, "materials").ok()?;
        let (count, first) = self.tags.block(tag, pair, &entry)?;
        (0..count)
            .map(|n| {
                let bytes = self.tags.read(tag, first + n * entry.size + SHADER_AT, 4)?;
                let id = TagId(u32::from_le_bytes(bytes.try_into().ok()?));
                let shader = self.tags.tag(id).map(|t| (id, t.name.clone()));
                let name = shader.as_ref().map_or_else(|| format!("Material {n}"), |(_, name)| leaf(name).to_owned());
                Some(Material { name, shader })
            })
            .collect()
    }
}
