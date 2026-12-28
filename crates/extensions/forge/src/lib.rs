//! A local Forge host. The caller supplies the loaded map's palette, bounds,
//! teleporters and rows, and invokes edits at a game boundary after checking
//! session access.
#![forbid(unsafe_code)]

pub mod barrier;
pub mod body;
mod budget;
pub mod camera;
pub mod ext;
pub mod files;
pub mod jobs;
#[cfg(test)]
mod file_tests;
pub mod kit;
mod links;
pub mod look;
pub mod net;
pub mod palette;
pub mod piece;
pub mod props;
mod scene;
mod session;
mod things;
pub mod tool;

pub use budget::{Binds, Budget, noun};
pub use session::budget::{block_count, budget_of};
pub use files::load_prefabs;
pub use forge_doc::{BlockKind, Endpoint, OpId, TagKey, Value};
pub use forge_doc::{GroundClass, GroundLabel, GroundRecipe, Label, MIN_GROUP_MEMBERS, Prefab};
pub use forge_shapes::{Material, Materials, PieceDef, Shape};
pub use links::{AddedTeleporter, Linkable, Teleporter};
pub use piece::{PieceInfo, PieceState, PlacedBounds};
pub use session::{
    CopyKind, Goal, GroundBuilder, GroundClassCost, GroundProblem, GroundReceipt, GroundReport,
    GroundState, GroupInfo, NO_CLASSES, NavBuilder, NavLine, NavProblem, NavReport, NavState,
    Outgoing, PIECES_LOCAL_ONLY, PlacedMarker, Reopened, SHARED_PROPOSE, SHARED_REDO, Session, SessionAdmit,
    WAVES_HOST_ONLY, flag_label, live_form,
};
pub use things::{BaseRow, BaseRows, LEFT_OUT_SENTENCE, Thing, ThingKind};

/// Position in world units, and yaw, pitch and roll in radians, in scenario order.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
}

// Forge's canonical floats distinguish positive and negative zero. The
// current frame is also the source of the next typed field precondition.
impl PartialEq for Frame {
    fn eq(&self, other: &Self) -> bool {
        self.position.map(f32::to_bits) == other.position.map(f32::to_bits)
            && self.rotation.map(f32::to_bits) == other.rotation.map(f32::to_bits)
    }
}

/// A tag already referenced by the named scenario block's palette.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaletteItem {
    pub block: BlockKind,
    pub tag: TagKey,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedObject {
    /// Stable across moves, undo and reload. The engine handle can change.
    pub id: OpId,
    pub handle: u32,
    pub item: PaletteItem,
    pub frame: Frame,
}

/// Game-boundary operations. A refused call must leave the world untouched.
/// Handles are local to the current map and never enter the document or log.
///
/// The base calls edit the map's own entries
/// (docs/extensions/forge/forge-map-variants.md, "Applying an edit in a session"). They
/// name an entry by its block and the index the base map has it at: a
/// loaded block is never reordered under a running game, so the index holds
/// for the session. A world without them refuses each by name.
pub trait World {
    fn place(&mut self, item: &PaletteItem, frame: Frame) -> Result<u32, String>;
    fn move_object(&mut self, handle: u32, frame: Frame) -> Result<(), String>;
    fn delete(&mut self, handle: u32) -> Result<(), String>;
    fn respawn(&mut self, item: &PaletteItem, frame: Frame) -> Result<u32, String>;
    /// Whether the loaded map holds the block-out definition `name`
    /// (`PieceDef::name`), that is a `bloc` at `forge\blockout\<name>`
    /// (docs/extensions/forge/forge-blockout.md, "Reaching the game"). A piece whose
    /// definition is not loaded makes no engine call: it is pending until
    /// the map is rebuilt. A world that cannot tell holds none.
    fn piece_loaded(&self, name: &str) -> bool {
        let _ = name;
        false
    }
    /// Set a teleporter netgame flag's identifier, its channel. Flags are
    /// named by their index in the loaded scenario.
    fn channel(&mut self, flag: u32, channel: i16) -> Result<(), String> {
        let _ = (flag, channel);
        Err("This game cannot change teleporter channels.".into())
    }
    /// Give netgame item entry `index` of the loaded scenario spare clips,
    /// or none: each weapon the entry makes from now on, and the one it has
    /// out, takes `clips` clips in reserve
    /// (docs/extensions/forge/notes/2026-11-27-forge-spawner-rows.md).
    fn spare_clips(&mut self, index: u32, clips: Option<u8>) -> Result<(), String> {
        let _ = (index, clips);
        Err("This game cannot give a spawner spare clips.".into())
    }
    /// Give starting location `index` of the loaded scenario a weight, or
    /// Normal: the spawn chooser adds its bias to the location's weight
    /// (docs/extensions/forge/notes/2026-11-27-forge-spawner-rows.md).
    fn spawn_weight(
        &mut self,
        index: u32,
        weight: Option<forge_doc::SpawnWeight>,
    ) -> Result<(), String> {
        let _ = (index, weight);
        Err("This game cannot weigh a starting point.".into())
    }
    /// Hold netgame item entry `index` of the loaded scenario back at a
    /// round's start, or place it: the game zeroes a held entry's countdown
    /// after each round reset
    /// (docs/extensions/forge/notes/2026-11-27-forge-spawner-rows.md).
    fn place_at_start(&mut self, index: u32, held: bool) -> Result<(), String> {
        let _ = (index, held);
        Err("This game cannot hold a spawner back at the start.".into())
    }
    /// Move and turn own entry `index` of `block`: its position and
    /// orientation in the loaded scenario, and its live object when the
    /// block makes objects.
    fn base_move(&mut self, block: BlockKind, index: u32, frame: Frame) -> Result<(), String> {
        let _ = (block, index, frame);
        Err(NO_BASE.into())
    }
    /// Set one typed, editable field of the entry in the loaded scenario.
    fn base_field(
        &mut self,
        block: BlockKind,
        index: u32,
        field: &str,
        value: &Value,
    ) -> Result<(), String> {
        let _ = (block, index, field, value);
        Err(NO_BASE.into())
    }
    /// Make the entry's row inert and delete its live object.
    fn base_inert(&mut self, block: BlockKind, index: u32) -> Result<(), String> {
        let _ = (block, index);
        Err(NO_BASE.into())
    }
    /// Write the kept `row` back and make the entry's object again.
    fn base_restore(&mut self, block: BlockKind, index: u32, row: &[u8]) -> Result<(), String> {
        let _ = (block, index, row);
        Err(NO_BASE.into())
    }
    /// Add an entry of a kit block ([`kit::BLOCKS`]) as its row `index`,
    /// the first spare row: write the row, a zeroed one with `fields`, and
    /// raise the block's count to `index + 1`. A map without the kit has no
    /// spare row, and the call is refused by name.
    fn kit_add(
        &mut self,
        block: BlockKind,
        index: u32,
        fields: &[(&'static str, Value)],
    ) -> Result<(), String> {
        let _ = (block, index, fields);
        Err(NO_KIT.into())
    }
    /// Take the last entry of a kit block, row `index`, away: write the
    /// spare form back and lower the block's count to `index`.
    fn kit_drop(&mut self, block: BlockKind, index: u32) -> Result<(), String> {
        let _ = (block, index);
        Err(NO_KIT.into())
    }
}

const NO_BASE: &str = "This game cannot edit the map's own entries.";
const NO_KIT: &str = "This map has no kit, so this game cannot add entries to it.";

#[cfg(test)]
mod tests;

#[cfg(test)]
mod base_tests;

#[cfg(test)]
mod reload_tests;

#[cfg(test)]
mod ground_tests;

#[cfg(test)]
mod nav_tests;

#[cfg(test)]
mod budget_tests;

#[cfg(test)]
mod props_tests;

#[cfg(test)]
mod kit_tests;

#[cfg(test)]
mod waves_tests;

#[cfg(test)]
mod piece_tests;

#[cfg(test)]
mod ext_tests;
