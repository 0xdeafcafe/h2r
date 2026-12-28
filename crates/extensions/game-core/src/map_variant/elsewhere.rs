//! A pick's map hashed and built outside the game
//! (docs/apps/web-runtime/web-forge.md, "The build"): the browser's game has
//! one thread, so the page's worker reads the map and builds it while the
//! game goes on.
//!
//! [`install_elsewhere`] gives the [`Elsewhere`] that is asked. Its answers
//! come between frames: [`hash_answered`] for a map's hash, [`says`] for what
//! a build is at, and [`build_answered`] for its package. A pick that waits
//! goes on from there exactly as the native build's thread takes it: opened
//! with the hash, its cached package used when there is one, else built.
//! An answer for a pick the lobby no longer holds changes no pick; the
//! package stays for the next time.

use std::path::PathBuf;
use std::sync::Mutex;

use content::MapId;
use content_hash::Sha256;
use forge_doc::ForgeDoc;

use super::{Maps, Picked, Prep, Refusal, SharedMaps, Work, known, with_maps, with_pick};

/// Who hashes and builds, and answers later.
pub trait Elsewhere: Send {
    /// Read the SHA-256 of this machine's map of that name (lower case);
    /// [`hash_answered`] takes it.
    fn hash(&self, map: &str);
    /// Build `doc`, whose package is `id`; [`build_answered`] takes it.
    fn build(&self, id: &MapId, doc: &ForgeDoc);
}

/// What a waiting pick waits for.
enum Step {
    /// Its map's hash.
    Hash(super::Open),
    /// The package of its id.
    Build(MapId),
}

struct Waiting {
    turn: u64,
    picked: Picked,
    step: Step,
}

#[derive(Default)]
struct State {
    ask: Option<Box<dyn Elsewhere>>,
    waiting: Vec<Waiting>,
    /// What the build under way is at.
    doing: Option<(MapId, String)>,
}

#[cfg(not(test))]
static STATE: Mutex<State> = Mutex::new(State { ask: None, waiting: Vec::new(), doing: None });

#[cfg(not(test))]
fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Each test thread has its own, as it has its own lobby.
#[cfg(test)]
fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    thread_local! {
        static STATE: Mutex<State> = const { Mutex::new(State { ask: None, waiting: Vec::new(), doing: None }) };
    }
    STATE.with(|s| f(&mut s.lock().unwrap_or_else(|e| e.into_inner())))
}

/// The maps and package library ([`super::install`]) with their hashes and
/// builds asked of `ask`: `maps` answers for the packages it has alone.
pub fn install_elsewhere(maps: Box<dyn Maps>, ask: Box<dyn Elsewhere>) {
    super::install(maps);
    with(|s| *s = State { ask: Some(ask), waiting: Vec::new(), doing: None });
}

/// Whether the maps are hashed and built elsewhere.
pub(super) fn installed() -> bool {
    with(|s| s.ask.is_some())
}

pub(super) fn ask_hash(map: &str) {
    with(|s| {
        if let Some(ask) = &s.ask {
            ask.hash(map);
        }
    });
}

/// What the build of `id` said last.
pub(super) fn doing(id: &MapId) -> Option<String> {
    with(|s| s.doing.as_ref().filter(|(of, _)| of == id).map(|(_, doing)| doing.clone()))
}

/// `picked` is the lobby's while `turn` is.
fn keep(turn: u64, picked: &Picked) {
    with_pick(|held| {
        if known::is_turn(&known::shared(), turn) {
            *held = Some(picked.clone());
        }
    });
}

/// The pick of `turn` waits for its hash, or its build is asked for.
pub(super) fn go_on(maps: &SharedMaps, turn: u64, picked: Picked, work: Work) {
    match work {
        // `known::hash` asked for it.
        Work::Open(open) => with(|s| s.waiting.push(Waiting { turn, picked, step: Step::Hash(open) })),
        Work::Build(doc) => build(maps, turn, picked, &doc),
    }
}

fn build(maps: &SharedMaps, turn: u64, mut picked: Picked, doc: &ForgeDoc) {
    let Some(id) = picked.id else { return keep(turn, &picked) };
    if let known::Found::Here(dir) = known::package(maps, &id) {
        picked.prep = Prep::Ready(dir);
        return keep(turn, &picked);
    }
    keep(turn, &picked);
    with(|s| {
        let asked = s.waiting.iter().any(|w| matches!(w.step, Step::Build(of) if of == id));
        s.waiting.push(Waiting { turn, picked, step: Step::Build(id) });
        if let (false, Some(ask)) = (asked, &s.ask) {
            ask.build(&id, doc);
        }
    });
}

/// The waiting picks `of` says, taken.
fn take(of: impl Fn(&Waiting) -> bool) -> Vec<Waiting> {
    with(|s| {
        let (taken, kept) = std::mem::take(&mut s.waiting).into_iter().partition(of);
        s.waiting = kept;
        taken
    })
}

/// The hash of this machine's map `map`; `None` when it has none. The picks
/// that waited for it are opened with it and built.
pub fn hash_answered(map: &str, hash: Option<Sha256>) {
    let Some(maps) = with_maps(|m| m.clone()) else { return };
    known::answer(&maps, map, hash);
    for w in take(|w| matches!(w.step, Step::Hash(_)) && w.picked.map.eq_ignore_ascii_case(map)) {
        let Step::Hash(open) = w.step else { continue };
        match open(w.picked, hash) {
            (picked, Some(doc)) => build(&maps, w.turn, picked, &doc),
            (picked, None) => keep(w.turn, &picked),
        }
    }
}

/// What the build of `id` is at, for the lobby's line.
pub fn says(id: &MapId, doing: &str) {
    with(|s| s.doing = Some((*id, doing.to_owned())));
}

/// The package of `id` is built and in the library, or why it is not.
pub fn build_answered(id: &MapId, built: Result<PathBuf, Refusal>) {
    with(|s| s.doing = None);
    let prep = match built {
        Ok(dir) => Prep::Ready(dir),
        Err(refusal) => Prep::Refused(refusal),
    };
    for w in take(|w| matches!(&w.step, Step::Build(of) if of == id)) {
        keep(w.turn, &Picked { prep: prep.clone(), ..w.picked });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_variant::{clear, hold, kit_start, pick_kit, picked};
    use std::sync::Arc;

    #[derive(Default)]
    struct Asked {
        hashes: Vec<String>,
        builds: Vec<MapId>,
    }

    struct Page(Arc<Mutex<Asked>>);

    impl Elsewhere for Page {
        fn hash(&self, map: &str) {
            self.0.lock().unwrap().hashes.push(map.to_owned());
        }
        fn build(&self, id: &MapId, _: &ForgeDoc) {
            self.0.lock().unwrap().builds.push(*id);
        }
    }

    /// The packages in the library.
    struct Library(Arc<Mutex<Vec<MapId>>>);

    impl Maps for Library {
        fn installed(&self, _: &str) -> Option<Sha256> {
            unreachable!("the page reads the maps")
        }
        fn cached(&self, id: &MapId) -> Option<PathBuf> {
            self.0.lock().unwrap().contains(id).then(|| "kept".into())
        }
        fn build(&mut self, _: &ForgeDoc) -> Result<PathBuf, Refusal> {
            unreachable!("the page builds the maps")
        }
    }

    fn page() -> (SharedMaps, Arc<Mutex<Asked>>, Arc<Mutex<Vec<MapId>>>) {
        clear();
        let (asked, kept) = (Arc::default(), Arc::default());
        install_elsewhere(Box::new(Library(Arc::clone(&kept))), Box::new(Page(Arc::clone(&asked))));
        (with_maps(|m| m.clone()).unwrap(), asked, kept)
    }

    #[test]
    fn a_kit_waits_for_its_hash_and_its_build_and_starts() {
        let (maps, asked, _) = page();
        assert!(pick_kit("fixture", Some(7), "Builder", &maps).is_none(), "no thread");
        assert_eq!(hold().as_deref(), Some("Building fixture\u{2026}"));
        assert_eq!(asked.lock().unwrap().hashes, ["fixture"]);
        assert!(asked.lock().unwrap().builds.is_empty());

        hash_answered("fixture", Some(Sha256::of(b"a map")));
        let id = picked().unwrap().id.expect("opened with the hash");
        assert_eq!(asked.lock().unwrap().builds, [id]);
        says(&id, "Adding the kit");
        assert_eq!(hold().as_deref(), Some("Building fixture\u{2026} Adding the kit"));
        assert_eq!(kit_start(), None);

        build_answered(&id, Ok("built".into()));
        assert_eq!((hold(), kit_start()), (None, Some(id)));
    }

    #[test]
    fn a_map_is_hashed_once_and_a_kept_package_is_not_built_again() {
        let (maps, asked, kept) = page();
        pick_kit("fixture", Some(7), "Builder", &maps);
        pick_kit("fixture", Some(7), "Builder", &maps);
        assert_eq!(asked.lock().unwrap().hashes.len(), 1);
        hash_answered("fixture", Some(Sha256::of(b"a map")));
        let id = picked().unwrap().id.unwrap();
        assert_eq!(asked.lock().unwrap().builds, [id], "one build for both picks");
        build_answered(&id, Ok("built".into()));
        kept.lock().unwrap().push(id);
        clear();
        pick_kit("fixture", Some(7), "Builder", &maps);
        assert_eq!(kit_start(), Some(id));
        assert_eq!(asked.lock().unwrap().builds.len(), 1);
    }

    #[test]
    fn a_map_the_disc_has_not_and_a_build_that_fails_are_refused_by_name() {
        let (maps, asked, _) = page();
        pick_kit("fixture", None, "Builder", &maps);
        hash_answered("fixture", None);
        assert!(hold().unwrap().starts_with("fixture is not installed"));
        assert!(asked.lock().unwrap().builds.is_empty());

        let (maps, _, _) = page();
        pick_kit("fixture", None, "Builder", &maps);
        hash_answered("fixture", Some(Sha256::of(b"a map")));
        let id = picked().unwrap().id.unwrap();
        build_answered(&id, Err(Refusal::new("variant_build", "No room.")));
        assert_eq!(hold().as_deref(), Some("No room."));
    }

    #[test]
    fn an_answer_for_a_pick_the_lobby_left_changes_nothing() {
        let (maps, _, _) = page();
        pick_kit("fixture", Some(7), "Builder", &maps);
        clear();
        hash_answered("fixture", Some(Sha256::of(b"a map")));
        assert_eq!(picked(), None);
    }
}
