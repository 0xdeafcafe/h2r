//! The page's half of Forge mode (docs/apps/studio/studio-flow.md, "Forge
//! mode"): the mode, the variant and the palette are the native build's own
//! files (`app::forge_mode`, `app::forge_variants`, `app::forge_palette`).
//! What differs here is where the palette's tags come from, how a variant
//! leaves the page, and that no game elsewhere takes the edits as they are
//! made (docs/apps/studio-web/web-editor.md, "A Forge map").

use std::path::{Path, PathBuf};

use forge_doc::{BlockKind, Op, Print};
use serde_json::{Value, json};

use super::forge_variants::BLOCKOUT;
use super::shell::Page;
use super::{Action, App, Doc};
use crate::web::start::Ask;

/// Why the monitor's own tools are off here.
const NO_MONITOR: &str = "The monitor of a running Forge game does this, and the browser runs none";

/// Why nothing of the level itself is written while the mode is on.
pub(super) const LEAVE_FIRST: &str = "Leave Forge first: the level is shown as the variant changes it";

impl App {
    pub(crate) fn forge_tool_off(&self) -> Option<&str> {
        Some(NO_MONITOR)
    }

    /// No game takes the edits here: Play plays the variant as it is then.
    pub fn forge_game(&self) -> bool {
        false
    }

    pub(super) fn forge_propose(&mut self, _op: Op) {}

    pub(super) fn forge_propose_batch(&mut self, _ops: Vec<Op>) {}

    pub(super) fn forge_kinds() -> Value {
        json!([])
    }

    /// Why Forge does not open on the level.
    pub(crate) fn forge_off(&self) -> Option<&'static str> {
        if self.forge_mode_on() {
            return None;
        }
        if !self.session.is_open() {
            return Some("Open a level first");
        }
        if self.opened_package().is_some() {
            return Some("A variant is of a level as the disc has it, and this one was built here");
        }
        self.blockout.on.then_some("Turn Block-out off before Forge mode")
    }

    /// The level's own edits, as [`super::forge_mode::ForgeMode`] keeps
    /// them while it shows the variant's over them.
    pub(super) fn level_edited(&self) -> bool {
        self.session.is_level_dirty()
    }

    /// The prints come from what the page read of the map as it is on the
    /// disc.
    pub fn base_print(&self, block: BlockKind, index: u32) -> Result<Print, String> {
        let scenario = self.session.scenario().ok_or("no map is open")?;
        forge_build::scenario_print(scenario, block, index).map_err(|e| e.to_string())
    }

    /// Whether Undo, Redo and Save are the variant's: its page is in front,
    /// or its level with the variant shown on it.
    pub(crate) fn forge_takes_keys(&self) -> bool {
        match self.front_page() {
            Page::Doc(Doc::Forge) => self.forge_variants.open.is_some(),
            Page::World => self.forge_mode_on(),
            _ => false,
        }
    }

    /// `action` past Forge mode's gate, or `None` when it was refused or
    /// done. Undo, Redo and Save of another page in front are that page's.
    pub(super) fn forge_gate(&mut self, action: Action) -> Option<Action> {
        if matches!(action, Action::Undo | Action::Redo | Action::Save) && !self.forge_takes_keys() {
            return Some(action);
        }
        match self.forge_mode_gate(action)? {
            // The mode is off, and its document is in front.
            Action::Undo if self.forge_takes_keys() => Some(Action::UndoDoc(Doc::Forge)),
            Action::Redo if self.forge_takes_keys() => Some(Action::RedoDoc(Doc::Forge)),
            Action::Save if self.forge_takes_keys() => Some(Action::Forge(super::forge_variants::ForgeAction::Save)),
            action => Some(action),
        }
    }

    /// The variant as a file the visitor downloads, by the name of `path`.
    pub fn forge_export(&mut self, path: &Path) -> Result<PathBuf, String> {
        let bytes = self.forge_file()?.into_bytes();
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).ok_or("the file has no name")?;
        self.info(format!("Your browser downloads {name}"));
        self.start.ask(Ask::Download { name, bytes });
        Ok(path.to_owned())
    }

    /// The variant Play plays in place of the level, as a file holds it, when
    /// Forge mode shows it.
    pub(crate) fn forge_played(&self) -> Option<Result<String, String>> {
        self.forge_mode_on().then(|| self.forge_file())
    }

    pub(crate) fn forge_items_of(&self) -> PathBuf {
        PathBuf::from(self.loaded_map().unwrap_or_default())
    }

    /// The tags Forge places that the open level holds, which are the ones a
    /// variant of it is built with, and the block-out pieces.
    pub(super) fn forge_items(&self) -> Result<Value, String> {
        let pieces = forge_shapes::starter().into_iter().map(|def| {
            let name = def.name();
            json!({ "name": name, "path": format!("{BLOCKOUT}{name}"), "group": "bloc", "forge": { "source": "blockout" } })
        });
        let held = self.session.scenario().map(|s| placeable(s.tags.values().filter_map(|t| {
            Some((tags::defs::fourcc_text(t.group).trim().to_owned(), t.name.clone()?))
        })));
        let rows: Vec<Value> = held.unwrap_or_default().into_iter().chain(pieces).collect();
        Ok(json!({ "rows": rows, "problems": [] }))
    }
}

/// The rows of those of `tags`, each a group and a path, that Forge places,
/// by path.
fn placeable(tags: impl Iterator<Item = (String, String)>) -> Vec<Value> {
    let mut held: Vec<(String, String)> = tags.filter(|(group, _)| super::forge_palette::tag_block(group).is_some()).collect();
    held.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
    held.dedup();
    held.into_iter()
        .map(|(group, path)| {
            let name = path.rsplit('\\').next().unwrap_or(&path);
            json!({ "name": name, "path": path, "asset": format!("tag:{group}:{path}"), "group": group, "forge": { "source": "disc" } })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_has_the_levels_things_and_no_others() {
        let tags = [("weap", r"objects\weapons\rifle\magnum"), ("bitm", r"ui\reticle"), ("itmc", r"multiplayer\magnum"), ("weap", r"objects\weapons\rifle\magnum")];
        let rows = placeable(tags.into_iter().map(|(g, p)| (g.to_owned(), p.to_owned())));
        let shown: Vec<_> = rows.iter().map(|r| (r["name"].as_str().unwrap(), r["asset"].as_str().unwrap())).collect();
        assert_eq!(shown, [("magnum", r"tag:itmc:multiplayer\magnum"), ("magnum", r"tag:weap:objects\weapons\rifle\magnum")]);
    }
}
