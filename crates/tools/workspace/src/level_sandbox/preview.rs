//! What the game's level backend serves for a map under one sandbox, asked
//! before a launch: Studio's Play and Playtest with an explicit sandbox
//! (docs/apps/studio/editor-play.md, "Sandbox").
//!
//! | [`Serves`] | The game opens |
//! |---|---|
//! | `NotInStore` | the disc's (or the override's) file, in Halo 2's sandbox whatever was asked |
//! | `NotALevel` | the file: only campaign and multiplayer levels are built |
//! | `Own` | the file: a retail Halo 2 campaign level in Halo 2's own sandbox |
//! | `Built { native: true }` | the image of the level in its own game's sandbox (every multiplayer level is built) |
//! | `Built { native: false }` | the image built from the store under another game's sandbox |
//!
//! The answer is [`SandboxLevels::built_stem`]'s and [`target_of`]'s, the
//! same calls the backend makes at the open, so a launch can refuse what the
//! game would quietly serve as something else.
use super::{NATIVE, SandboxLevels, level_ref, retail_native, target_of};

/// What the backend serves for a map name under a sandbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Serves {
    /// The store has no level of the name.
    NotInStore,
    /// A level of the store the backend does not build (`mainmenu`,
    /// `shared`): served as its file.
    NotALevel,
    /// A retail Halo 2 level, not a multiplayer one, asked for in Halo 2's
    /// own sandbox: its file.
    Own,
    /// The image built for `target`. `native` when `target` is the level's
    /// own game's sandbox (what [`NATIVE`] resolves to).
    Built { stem: String, target: String, native: bool },
}

impl SandboxLevels {
    /// What the backend serves when the game opens the map file `name`
    /// (`ascension`, `halo3_guardian`, `guardian`) under `sandbox`. A
    /// sandbox the set does not offer is the error [`target_of`] gives.
    pub fn serves(&self, name: &str, sandbox: &str) -> Result<Serves, String> {
        let Some(stem) = self.stem_of(name)? else {
            return Ok(Serves::NotInStore);
        };
        let Some(built) = self.built_stem(name, sandbox)? else {
            return Ok(if retail_native(&self.store, &self.sandboxes, &stem, sandbox)? {
                Serves::Own
            } else {
                Serves::NotALevel
            });
        };
        let level = level_ref(&self.store, &built)?;
        let target = target_of(sandbox, &level, &self.sandboxes)?;
        let native = target_of(NATIVE, &level, &self.sandboxes)? == target;
        Ok(Serves::Built {
            stem: built,
            target,
            native,
        })
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod tests;
