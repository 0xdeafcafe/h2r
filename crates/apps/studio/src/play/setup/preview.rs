//! An explicit sandbox for Play and Playtest
//! (docs/apps/studio/editor-play.md, "Sandbox").
//!
//! The play copy in `H2_MAP_DIR` wins over the game's level backend, and
//! only the backend tells the game what a built image needs beside its
//! tags: the format table, health model, HUD and movement of its sandbox
//! (`boot::store_status::level_serve`, `game::sandbox::record`). A copy
//! composed with another game's sandbox would play those tags as Halo 2's,
//! so no copy is composed here. [`from_store`] keeps the copy when it already
//! is the sandbox asked for, and otherwise lets the game build the level
//! from the tag store, which holds no edit of Studio's:
//!
//! | The level under the sandbox ([`Serves`]) | Edits | The launch |
//! |---|---|---|
//! | `native`; a Halo 2 level in `halo2`; a store level in its own game's | any | the copy, edits included |
//! | a map the store lacks, in `halo2` | any | the copy (a Halo 2 map) |
//! | a map the store lacks, in another game's | | refused |
//! | not a campaign or multiplayer level | | refused |
//! | another game's sandbox | none | the game builds from its store, no override |
//! | another game's sandbox | unsaved, saved, a package's, a new map's | refused, naming them |
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use workspace::level_sandbox::{NATIVE, SandboxLevels, Serves};

/// What the launch plays.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Plan {
    /// The play copy, as written.
    Copy,
    /// The game's build of the level from the store.
    Built,
}

/// The open map's content the tag store does not hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Unstored {
    unsaved: bool,
    /// Changes saved from this session (to a map file or a package).
    saved: bool,
    package: Option<String>,
    derived: bool,
}

impl Unstored {
    fn of(session: &scenario_edit::Session) -> Self {
        let changed = session
            .scenario()
            .is_some_and(|s| s.changes() != scenario_edit::Changes::default());
        let unsaved = session.is_dirty();
        Self {
            unsaved,
            saved: changed && !unsaved,
            package: session.package_dir().map(str::to_owned),
            derived: session.is_derived(),
        }
    }

    /// What the store lacks, in words; `None` when the map is the store's.
    fn said(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.unsaved {
            parts.push("your unsaved edits".to_owned());
        }
        if self.saved {
            parts.push("the edits saved from this session".to_owned());
        }
        if let Some(p) = &self.package {
            parts.push(format!("the package {p}"));
        }
        if self.derived {
            parts.push("this new map's own tags".to_owned());
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// Recheck after launch too. Saving an edit clears the dirty bit without
/// updating the tag store that supplied the running image.
pub(super) fn omitted_edits(app: &crate::App) -> Option<String> {
    let mut changes = Unstored::of(&app.session);
    changes.unsaved |= app.textures.is_unsaved(changes.unsaved);
    changes.said()
}

/// The sandbox's name in the editor's words.
fn label(id: &str) -> &'static str {
    match id {
        "halo1" => "Halo 1",
        "halo2" => "Halo 2",
        "halo3" => "Halo 3",
        _ => "map native",
    }
}

fn plan(level: &str, id: &str, serves: &Serves, unstored: &Unstored) -> Result<Plan, String> {
    let name = label(id);
    match serves {
        Serves::Own | Serves::Built { native: true, .. } => Ok(Plan::Copy),
        Serves::NotInStore if id == "halo2" => Ok(Plan::Copy),
        Serves::NotInStore => Err(format!(
            "{level} is not a level of the tag store, so the game cannot build it in the {name} sandbox \
             and would play it in its own. Extract the disc into the store (h2 tags extract) or play it in Map native."
        )),
        Serves::NotALevel => Err(format!(
            "{level} is not a campaign or multiplayer level; the game builds the {name} sandbox only for those. \
             Play it in Map native."
        )),
        Serves::Built { native: false, .. } => match unstored.said() {
            None => Ok(Plan::Built),
            Some(what) => Err(format!(
                "The game builds {level} in the {name} sandbox from the tag store, which does not hold {what}. \
                 Play it in Map native to test them, or reopen the level unchanged from the disc to play it in {name}."
            )),
        },
    }
}

/// The game's level builds over the store at `data`, as the game boots them
/// (`boot::store_status::level_serve`): the key index `h2 import` stored
/// and the baked package set's sandboxes.
fn store_levels(data: &Path, name: &str) -> Result<SandboxLevels, String> {
    let store = content::store::tags_root(data);
    if !store.is_dir() {
        return Err(format!(
            "The {name} sandbox is built from the tag store, and there is none at {}. Import the games (h2 import) or play in Map native.",
            store.display()
        ));
    }
    let index = boot::finish_stamp::read_levels_index(data).ok_or_else(|| {
        format!(
            "The tag store at {} has no key index, so the game would serve every level in its own sandbox. Run h2 import again or play in Map native.",
            store.display()
        )
    })?;
    let keys = workspace::sandbox::keys_from_lines(&index);
    let (packages, _) = boot::packages::baked();
    let (levels, _) = SandboxLevels::for_set_keys(store, workspace::level::images_dir(data), packages, &keys)?;
    Ok(levels)
}

// Keep only the last resolved store. Re-read the level itself each time.
// An import replaces the index, invalidating the resolved sandbox choices.
struct CachedStore {
    path: PathBuf,
    stamp: (SystemTime, u64),
    levels: SandboxLevels,
}

fn serves(data: &Path, level: &str, sandbox: &str) -> Result<Serves, String> {
    thread_local! {
        static STORE: RefCell<Option<CachedStore>> = const { RefCell::new(None) };
    }
    let path = boot::finish_stamp::levels_index_path(data);
    let stamp = std::fs::metadata(&path).ok()
        .and_then(|m| Some((m.modified().ok()?, m.len())));
    STORE.with_borrow_mut(|store| {
        if let Some(cached) = store.as_ref()
            && cached.path == path && Some(cached.stamp) == stamp
        {
            return cached.levels.serves(level, sandbox);
        }
        let levels = store_levels(data, label(sandbox))?;
        let answer = levels.serves(level, sandbox);
        *store = stamp.map(|stamp| CachedStore { path, stamp, levels });
        answer
    })
}

/// True means let the child open its sandboxed level through the store.
/// Building happens in the game so the UI thread never assembles a level.
pub fn from_store(session: &scenario_edit::Session, data: &Path, level: &str, sandbox: &str) -> Result<bool, String> {
    if sandbox == NATIVE {
        return Ok(false);
    }
    let name = label(sandbox);
    let serves = serves(data, level, sandbox)
        .map_err(|why| format!("{level} cannot play in the {name} sandbox: {why}"))?;
    Ok(plan(level, sandbox, &serves, &Unstored::of(session))? == Plan::Built)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::testing::session;

    fn built(native: bool) -> Serves {
        Serves::Built {
            stem: "ascension".into(),
            target: "halo1".into(),
            native,
        }
    }

    #[test]
    fn the_copy_plays_where_it_already_is_the_sandbox() {
        let clean = Unstored::default();
        let dirty = Unstored {
            unsaved: true,
            ..Default::default()
        };
        for edits in [&clean, &dirty] {
            assert_eq!(plan("ascension", "halo2", &Serves::Own, edits), Ok(Plan::Copy));
            assert_eq!(plan("halo3_guardian", "halo3", &built(true), edits), Ok(Plan::Copy));
            assert_eq!(plan("made", "halo2", &Serves::NotInStore, edits), Ok(Plan::Copy));
        }
    }

    #[test]
    fn another_games_sandbox_builds_a_clean_map_and_refuses_each_edit_by_name() {
        assert_eq!(
            plan("ascension", "halo1", &built(false), &Unstored::default()),
            Ok(Plan::Built)
        );
        let cases = [
            (
                Unstored {
                    unsaved: true,
                    ..Default::default()
                },
                "your unsaved edits",
            ),
            (
                Unstored {
                    saved: true,
                    ..Default::default()
                },
                "the edits saved from this session",
            ),
            (
                Unstored {
                    package: Some("my-pack".into()),
                    ..Default::default()
                },
                "the package my-pack",
            ),
            (
                Unstored {
                    derived: true,
                    ..Default::default()
                },
                "this new map's own tags",
            ),
        ];
        for (edits, said) in cases {
            let why = plan("ascension", "halo1", &built(false), &edits).unwrap_err();
            assert!(
                why.contains(said) && why.contains("Halo 1") && why.contains("Map native"),
                "{why}"
            );
        }
    }

    #[test]
    fn a_sandbox_the_game_would_not_apply_is_refused() {
        let why = plan("made", "halo3", &Serves::NotInStore, &Unstored::default()).unwrap_err();
        assert!(
            why.contains("not a level of the tag store") && why.contains("Halo 3"),
            "{why}"
        );
        let why = plan("mainmenu", "halo1", &Serves::NotALevel, &Unstored::default()).unwrap_err();
        assert!(why.contains("campaign or multiplayer"), "{why}");
    }

    #[test]
    fn a_disc_map_is_clean_and_a_new_package_map_is_not() {
        let (t, s) = session("preview-clean");
        assert_eq!(Unstored::of(&s), Unstored::default());
        let source = t.map("anchor");
        let mut cache = scenario_edit::MapSource::file(&source);
        cache.bytes = Some(std::fs::read(&source).unwrap().into());
        let mut derived = scenario_edit::Session::new();
        derived
            .open_derived(cache, "renamed", Some("my-package".into()), "")
            .unwrap();
        let u = Unstored::of(&derived);
        assert!(u.derived && u.package.as_deref() == Some("my-package"), "{u:?}");
    }

    #[test]
    fn native_needs_no_store_and_a_foreign_sandbox_does() {
        let (t, s) = session("preview-prepare");
        assert!(!from_store(&s, &t.0, "example", "native").unwrap());
        let why = from_store(&s, &t.0, "example", "halo1").unwrap_err();
        assert!(why.contains("tag store") && why.contains("Halo 1"), "{why}");
    }
}
