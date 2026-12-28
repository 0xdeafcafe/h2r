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
//! | `native` | any | the copy, edits included |
//! | explicit own sandbox | clean store original | build with fitted HUD pictures |
//! | explicit own sandbox | edited or foreign | the copy, edits included |
//! | a map the store lacks, in `halo2` | any | the copy (a Halo 2 map) |
//! | a map the store lacks, in another game's | | refused |
//! | not a campaign or multiplayer level | | refused |
//! | another game's sandbox | none | the game builds from its store, no override |
//! | another game's sandbox | unsaved, saved, a package's, a new map's, a file that is not the game's own | refused, naming them |
//!
//! The game's own file for a level ([`stock_source`]) is the disc's map of
//! that name, from the image or an extracted folder, or the Map Pack's
//! beside the disc, matched by header checksum; or a file of the store
//! under the data root. A file saved from Studio, a mod or any other copy
//! is not, whatever level its header names: the store holds none of it.
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use workspace::level_sandbox::{SandboxLevels, Serves};

use super::Sandbox;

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
    /// The open file is not the game's own for the level ([`stock_source`]).
    foreign: bool,
}

/// A derived map is "new" (its tags are not in the store) unless it is a
/// store level opened through the import: the store serves that one.
fn new_map(derived: bool, store_import: bool) -> bool {
    derived && !store_import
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
            derived: new_map(session.is_derived(), session.is_store_import()),
            foreign: false,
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
        if self.foreign {
            parts.push(
                "this map file's own content (it is not the disc's copy of the level)".to_owned(),
            );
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

fn plan(level: &str, sandbox: &Sandbox, serves: &Serves, unstored: &Unstored) -> Result<Plan, String> {
    let name = sandbox.label();
    match serves {
        Serves::Own | Serves::Built { native: true, .. } => Ok(Plan::Copy),
        Serves::NotInStore if *sandbox == Sandbox::Halo2 => Ok(Plan::Copy),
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

/// The game's level builds over the store at `data`, using the enabled
/// package set and the optional tag index written by import.
pub(super) fn with_levels<T>(
    app: &crate::App,
    data: &Path,
    read: impl FnOnce(&SandboxLevels) -> Result<T, String>,
) -> Result<T, String> {
    let store = content::store::tags_root(data);
    if !store.is_dir() {
        return Err("Import the games to install sandbox sources in the tag store".into());
    }
    let packages = if app.data_root() == data {
        app.package_set()
    } else {
        std::sync::Arc::new(crate::app::package_set::read_set(data))
    };
    thread_local! {
        static STORE: RefCell<Option<CachedStore>> = const { RefCell::new(None) };
    }
    let path = boot::finish_stamp::levels_index_path(data);
    let stamp = std::fs::metadata(&path).ok()
        .and_then(|m| Some((m.modified().ok()?, m.len())));
    let key = stamp.zip(packages.content_hash);
    STORE.with_borrow_mut(|cache| {
        if let Some(cached) = cache.as_ref()
            && cached.path == path && Some(cached.key) == key
        {
            return read(&cached.levels);
        }
        let loaded: Vec<_> = packages.on.iter().map(|p| p.loaded.clone()).collect();
        let images = workspace::level::images_dir(data);
        let (levels, _) = if let Some(index) = boot::finish_stamp::read_levels_index(data) {
            let keys = workspace::sandbox::keys_from_lines(&index);
            SandboxLevels::for_set_keys(store, images, loaded, &keys)?
        } else {
            SandboxLevels::for_set(store, images, loaded)?
        };
        let answer = read(&levels);
        *cache = key.map(|key| CachedStore { path, key, levels });
        answer
    })
}

struct CachedStore {
    path: PathBuf,
    key: ((SystemTime, u64), content_hash::Sha256),
    levels: SandboxLevels,
}

fn serves(app: &crate::App, data: &Path, level: &str, sandbox: &Sandbox) -> Result<Serves, String> {
    with_levels(app, data, |levels| levels.serves(level, sandbox.id()))
        .map_err(|why| format!("{level} cannot play in {}: {why}", sandbox.label()))
}

/// The header checksum of the map `stem` in the disc at `disc`: an XISO
/// image, or an extracted disc's `maps` folder (names in any case).
fn disc_checksum(disc: &Path, stem: &str) -> Option<u32> {
    if !disc.is_dir() {
        let image = editor_core::Disc::open(disc).ok()?;
        return Some(image.open_map(stem).ok()?.header().checksum);
    }
    let maps = std::fs::read_dir(disc)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir() && p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("maps")))?;
    let file = std::fs::read_dir(&maps).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.is_file()
            && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map"))
            && p.file_stem().is_some_and(|s| s.eq_ignore_ascii_case(stem))
    })?;
    Some(map::Map::open(&file).ok()?.header().checksum)
}

fn inside(path: &Path, root: &Path) -> bool {
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(path), Ok(root)) => path.starts_with(root),
        _ => false,
    }
}

/// Whether the open map is the game's own file for `level`, so the store's
/// build of the level holds what it holds. The disc's copy (or the Map
/// Pack's beside it) is matched by header checksum, so the image and an
/// extracted folder of one disc agree. A level of neither must be a file of
/// the store under `data`.
fn stock_source(session: &scenario_edit::Session, disc: &Path, data: &Path, level: &str) -> bool {
    let Some(source) = session.source() else { return false };
    if let Some(stem) = source.store_name() {
        return stem.eq_ignore_ascii_case(level) && session.maps_dir().parent() == Some(data);
    }
    let Some(checksum) = source.open().ok().map(|m| m.header().checksum) else {
        return false;
    };
    let discs = std::iter::once(disc.to_owned()).chain(editor_core::mappack::beside(disc));
    let mut listed = false;
    for disc in discs {
        if let Some(own) = disc_checksum(&disc, level) {
            if own == checksum {
                return true;
            }
            listed = true;
        }
    }
    !listed && source.bytes.is_none() && inside(&source.path, data)
}

/// True means let the child open its sandboxed level through the store.
/// Building happens in the game so the UI thread never assembles a level.
pub fn from_store(
    app: &crate::App,
    disc: &Path,
    data: &Path,
    level: &str,
    sandbox: &Sandbox,
) -> Result<bool, String> {
    if *sandbox == Sandbox::Native {
        return Ok(false);
    }
    let serves = serves(app, data, level, sandbox)?;
    let mut unstored = Unstored::of(&app.session);
    // Even the map's own explicit HUD needs the fitter, for instance on
    // a blank pistol panel. Keep an editor copy whenever it has its own data.
    if matches!(serves, Serves::Built { native: true, .. })
        && omitted_edits(app).is_none()
        && stock_source(&app.session, disc, data, level)
    {
        return Ok(true);
    }
    // Only a store build drops the file. Check its source in that case.
    if matches!(serves, Serves::Built { native: false, .. }) {
        unstored.foreign = !stock_source(&app.session, disc, data, level);
    }
    Ok(plan(level, sandbox, &serves, &unstored)? == Plan::Built)
}

/// A package preview plays its exact build. A store substitution would
/// discard those bytes, so it is only valid when the copy already fits.
pub fn check_package(
    app: &crate::App,
    data: &Path,
    level: &str,
    sandbox: &Sandbox,
) -> Result<(), String> {
    if *sandbox == Sandbox::Native {
        return Ok(());
    }
    let serves = serves(app, data, level, sandbox)?;
    let unstored = Unstored { package: Some("preview".into()), ..Unstored::default() };
    plan(level, sandbox, &serves, &unstored).map(drop)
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
            assert_eq!(plan("ascension", &Sandbox::Halo2, &Serves::Own, edits), Ok(Plan::Copy));
            assert_eq!(plan("halo3_guardian", &Sandbox::Halo3, &built(true), edits), Ok(Plan::Copy));
            assert_eq!(plan("made", &Sandbox::Halo2, &Serves::NotInStore, edits), Ok(Plan::Copy));
        }
    }

    #[test]
    fn another_games_sandbox_builds_a_clean_map_and_refuses_each_edit_by_name() {
        assert_eq!(
            plan("ascension", &Sandbox::Halo1, &built(false), &Unstored::default()),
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
            let why = plan("ascension", &Sandbox::Halo1, &built(false), &edits).unwrap_err();
            assert!(
                why.contains(said) && why.contains("Halo 1") && why.contains("Map native"),
                "{why}"
            );
        }
    }

    #[test]
    fn a_sandbox_the_game_would_not_apply_is_refused() {
        let why = plan("made", &Sandbox::Halo3, &Serves::NotInStore, &Unstored::default()).unwrap_err();
        assert!(
            why.contains("not a level of the tag store") && why.contains("Halo 3"),
            "{why}"
        );
        let why = plan("mainmenu", &Sandbox::Halo1, &Serves::NotALevel, &Unstored::default()).unwrap_err();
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
    fn an_imported_store_level_is_not_a_new_map() {
        assert!(!new_map(true, true), "the store serves it");
        assert!(new_map(true, false), "a new map still refuses");
        assert!(!new_map(false, false));
        let built = Serves::Built { stem: "riverworld".into(), target: "halo3".into(), native: false };
        let clean = Unstored { derived: new_map(true, true), ..Default::default() };
        assert_eq!(plan("halo3_riverworld", &Sandbox::Halo3, &built, &clean), Ok(Plan::Built));
    }

    #[test]
    fn native_needs_no_store_and_a_foreign_sandbox_does() {
        let (t, session) = session("preview-prepare");
        let mut app = crate::App::new();
        *app.session = session;
        assert!(!from_store(&app, &t.0, &t.0, "example", &Sandbox::Native).unwrap());
        let why = from_store(&app, &t.0, &t.0, "example", &Sandbox::Halo1).unwrap_err();
        assert!(why.contains("tag store") && why.contains("Halo 1"), "{why}");
    }

    #[test]
    fn a_mix_uses_the_store_only_when_the_active_mode_needs_a_different_image() {
        let mut mix = vfs::level_map::Mix::uniform("native");
        mix.campaign_overrides.weapons = Some("halo1".into());
        let sandbox = Sandbox::from_mix(&mix).unwrap();
        let clean = Unstored::default();
        assert_eq!(plan("ascension", &sandbox, &built(true), &clean), Ok(Plan::Copy));
        assert_eq!(plan("outskirts", &sandbox, &built(false), &clean), Ok(Plan::Built));
        let package = Unstored { package: Some("example".into()), ..Unstored::default() };
        assert!(plan("outskirts", &sandbox, &built(false), &package).unwrap_err().contains("example"));
    }

    #[test]
    fn another_games_sandbox_refuses_a_file_that_is_not_the_games_own() {
        let foreign = Unstored {
            foreign: true,
            ..Default::default()
        };
        let why = plan("ascension", &Sandbox::Halo1, &built(false), &foreign).unwrap_err();
        assert!(
            why.contains("not the disc's copy") && why.contains("Map native"),
            "{why}"
        );
        // The copy plays where it is the sandbox, whatever the file is.
        assert_eq!(plan("ascension", &Sandbox::Halo2, &Serves::Own, &foreign), Ok(Plan::Copy));
    }

    #[test]
    fn the_discs_own_map_is_stock_and_a_saved_copy_is_not() {
        use crate::play::testing::Temp;
        use scenario_edit::{BlockKind, Command, MapSource, Session, Value as FieldValue};
        let t = Temp::new("preview-stock");
        // An extracted disc, its folder named in another case.
        let disc = t.0.join("disc");
        let maps = disc.join("Maps");
        std::fs::create_dir_all(&maps).unwrap();
        let on_disc = maps.join("example.map");
        std::fs::copy(t.map("example"), &on_disc).unwrap();
        let data = t.0.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let open = |path: &Path| {
            let mut s = Session::new();
            s.open(MapSource::file(path)).unwrap();
            s
        };
        assert!(stock_source(&open(&on_disc), &disc, &data, "example"), "the disc's file");
        assert!(
            stock_source(&open(&t.map("loose")), &disc, &data, "example"),
            "the same bytes opened from elsewhere"
        );

        // Saved with an edit, then opened again: no edit in the session,
        // but not the disc's bytes.
        let mut edited = open(&on_disc);
        edited
            .apply(Command::set(BlockKind::NetgameFlags, 0, "position", FieldValue::Vec3([4.0, 5.0, 6.0])))
            .unwrap();
        let saved = t.0.join("example_mine.map");
        edited.save_as(&saved).unwrap();
        let reopened = open(&saved);
        assert_eq!(Unstored::of(&reopened), Unstored::default(), "the session alone looks clean");
        assert!(!stock_source(&reopened, &disc, &data, "example"));

        // A level the disc lacks is the game's own only as a store file.
        assert!(!stock_source(&open(&on_disc), &disc, &data, "elsewhere"));
        let stored = data.join("elsewhere.map");
        std::fs::copy(&on_disc, &stored).unwrap();
        assert!(stock_source(&open(&stored), &disc, &data, "elsewhere"));
    }
}
