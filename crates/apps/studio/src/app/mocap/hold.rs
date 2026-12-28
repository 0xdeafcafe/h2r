//! The weapon he holds on the last part of the page: the ones a player of
//! this level can hold, and the one that is chosen, in his right hand as the
//! game puts it there. Both are read from the level beside the page, or in
//! the browser in the frame that asks, once the level's bytes are there.

use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use map::{FourCC, TagId};
use scenario_edit::native_view::preview::{self, Matrix, ModelMarker, Piece};
use scenario_edit::native_view::rest_nodes;
use scenario_edit::object_collision::resolve;
use tags::object::Context;

use crate::app::App;
#[cfg(not(feature = "native"))]
use crate::app::art_reads::is_reading;
use crate::app::in_hands::{UNIT_RIGHT_HAND, held, hold};
use crate::app::tag_browse::ShownMap;
use crate::app::tag_raw::{string_at, tag_data};

const COMING: &str = "The weapons of this level are still being read. Try again in a moment";

/// A weapon a player can hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Weapon {
    /// Its tag's path.
    pub path: String,
    pub name: String,
    /// What the game asks his clips for with it.
    pub class: String,
    pub kind: String,
}

/// A weapon's model, and the marker of his that it hangs on.
pub(crate) struct Gun {
    pub piece: Arc<Piece>,
    hand: ModelMarker,
}

impl Gun {
    /// Where its nodes are while his are at `nodes`.
    pub fn nodes(&self, nodes: &[Matrix]) -> Vec<Matrix> {
        rest_nodes(&self.piece.model.model, &preview::posed_marker_frame(&self.hand, nodes))
    }
}

type Read<T> = Result<Arc<T>, String>;
#[cfg(feature = "native")]
type Job<T> = Box<dyn FnOnce() -> Read<T> + Send>;

/// Something that is read once, for one key.
struct Reading<K, T: ?Sized> {
    got: Option<(K, Read<T>)>,
    #[cfg(feature = "native")]
    waits: Option<(K, Receiver<Read<T>>)>,
}

impl<K, T: ?Sized> Default for Reading<K, T> {
    fn default() -> Self {
        Self {
            got: None,
            #[cfg(feature = "native")]
            waits: None,
        }
    }
}

#[cfg(not(feature = "native"))]
impl<K: Clone + PartialEq, T: ?Sized> Reading<K, T> {
    /// What was read for `key`, by `read`. None while its bytes are on their
    /// way.
    fn here(&mut self, key: &K, read: impl FnOnce() -> Read<T>) -> Option<Read<T>> {
        if let Some((_, got)) = self.got.as_ref().filter(|(of, _)| of == key) {
            return Some(got.clone());
        }
        let got = read();
        if got.as_ref().is_err_and(|why| is_reading(why)) {
            return None;
        }
        self.got = Some((key.clone(), got.clone()));
        Some(got)
    }
}

#[cfg(feature = "native")]
impl<K: Clone + PartialEq, T: ?Sized + Send + Sync + 'static> Reading<K, T> {
    /// What was read for `key`; `job` reads it when nothing did. None while
    /// it is read.
    fn ask(&mut self, key: &K, job: impl FnOnce() -> Result<Job<T>, String>) -> Option<Read<T>> {
        if let Some((of, waits)) = &self.waits {
            match waits.try_recv() {
                Ok(got) => (self.got, self.waits) = (Some((of.clone(), got)), None),
                Err(TryRecvError::Empty) => crate::perf::keep_drawing("motion capture weapons"),
                Err(TryRecvError::Disconnected) => (self.got, self.waits) = (Some((of.clone(), Err("It could not be read".to_owned()))), None),
            }
        }
        if let Some((_, got)) = self.got.as_ref().filter(|(of, _)| of == key) {
            return Some(got.clone());
        }
        if self.waits.is_none() {
            let job = match job() {
                Ok(job) => job,
                Err(why) => return Some(Err(why)),
            };
            let (send, waits) = channel();
            let made = std::thread::Builder::new().name("motion capture weapons".into()).spawn(move || {
                // Nobody waits for it when the page was closed.
                let _ = send.send(job());
            });
            match made {
                Ok(_) => self.waits = Some((key.clone(), waits)),
                Err(e) => return Some(Err(e.to_string())),
            }
        }
        None
    }
}

#[derive(Default)]
pub(crate) struct Armoury {
    all: Reading<String, [Weapon]>,
    gun: Reading<(String, u32, String), Gun>,
}

/// `objects\weapons\rifle\battle_rifle\battle_rifle` in words.
fn name_of(path: &str) -> String {
    let words = path.rsplit('\\').next().unwrap_or(path).replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn weapon_of(ctx: &Context, path: &str) -> Option<TagId> {
    let same = |name: &str| name.eq_ignore_ascii_case(path);
    ctx.catalog.tags.values().find(|t| t.group == FourCC(*b"weap") && t.name.as_deref().is_some_and(same)).map(|t| t.id)
}

/// The weapons of `map`, by name. It opens the map, so it is for a worker.
fn all(map: ShownMap) -> Result<Arc<[Weapon]>, String> {
    let (mut map, _) = map.open()?;
    let ctx = Context::read(&mut map).map_err(|e| e.to_string())?;
    let known = held::weapons(&ctx).into_iter().filter_map(|path| {
        let (class, kind) = hold::labels(&ctx, weapon_of(&ctx, &path)?).ok()?;
        Some(Weapon { name: name_of(&path), path, class, kind })
    });
    let mut known: Vec<Weapon> = known.collect();
    known.sort_by(|a, b| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
    known.dedup_by(|a, b| a.path == b.path);
    Ok(known.into())
}

/// `weapon` in the hand of `unit`. It opens the map, so it is for a worker.
fn gun(map: ShownMap, unit: TagId, weapon: &str) -> Result<Arc<Gun>, String> {
    let (mut map, mut files) = map.open()?;
    let ctx = Context::read(&mut map).map_err(|e| e.to_string())?;
    let weapon = weapon_of(&ctx, weapon).ok_or("This level has no such weapon")?;
    let (definition, _) = resolve(&ctx, unit).map_err(|e| e.to_string())?;
    let hand = tag_data(&ctx, definition).and_then(|d| string_at(&ctx, d, UNIT_RIGHT_HAND));
    let body = preview::object(&mut map, &ctx, &mut files, unit, None)?;
    let markers = preview::markers(&ctx, body.mode)?;
    let hand = markers.into_iter().find(|m| hand.as_ref() == Some(&m.name)).ok_or("He has no hand for a weapon")?;
    let piece = preview::object(&mut map, &ctx, &mut files, weapon, None)?;
    Ok(Arc::new(Gun { piece: Arc::new(piece), hand }))
}

impl App {
    /// The weapons he can be given. None while they are read.
    pub(crate) fn mocap_weapons(&mut self) -> Option<Result<Arc<[Weapon]>, String>> {
        let level = self.shown_map_name().unwrap_or_default().to_owned();
        let mut armoury = std::mem::take(&mut self.mocap.put.armoury);
        #[cfg(not(feature = "native"))]
        let got = armoury.all.here(&level, || self.disc().read(("motion capture weapons", 0), || all(self.shown_map()?)));
        #[cfg(feature = "native")]
        let got = armoury.all.ask(&level, || self.shown_map().map(|map| Box::new(move || all(map)) as Job<[Weapon]>));
        self.mocap.put.armoury = armoury;
        got
    }

    /// The one in his hands.
    pub(crate) fn mocap_weapon(&mut self) -> Option<Weapon> {
        let path = self.mocap.joined().holding.clone()?;
        self.mocap_weapons()?.ok()?.iter().find(|w| w.path == path).cloned()
    }

    /// The class and the type the game asks his clips for with it.
    pub(super) fn mocap_held(&mut self) -> Option<(String, String)> {
        self.mocap_weapon().map(|w| (w.class, w.kind))
    }

    /// Whether this level has the weapon `path`.
    pub(super) fn mocap_weapon_known(&mut self, path: &str) -> Result<(), String> {
        let all = self.mocap_weapons().ok_or(COMING)??;
        let there = all.iter().any(|w| w.path == path);
        there.then_some(()).ok_or_else(|| format!("No player of this level holds {path}"))
    }

    /// It, to be drawn in his hand. None while it is read, and when he holds
    /// none.
    pub(crate) fn mocap_gun(&mut self) -> Option<Result<Arc<Gun>, String>> {
        let path = self.mocap.joined().holding.clone()?;
        let unit = self.pose_character().ok()?.object;
        let level = self.shown_map_name().unwrap_or_default().to_owned();
        let key = (level, unit.0, path.clone());
        let mut armoury = std::mem::take(&mut self.mocap.put.armoury);
        #[cfg(not(feature = "native"))]
        let got = armoury.gun.here(&key, || self.disc().read(("motion capture weapon", unit.0.into()), || gun(self.shown_map()?, unit, &path)));
        #[cfg(feature = "native")]
        let got = armoury.gun.ask(&key, || self.shown_map().map(|map| Box::new(move || gun(map, unit, &path)) as Job<Gun>));
        self.mocap.put.armoury = armoury;
        got
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_weapon_is_named_in_words() {
        assert_eq!(name_of(r"objects\weapons\rifle\battle_rifle\battle_rifle"), "Battle rifle");
        assert_eq!(name_of(""), "");
    }

    #[test]
    fn what_was_read_for_one_is_not_given_for_another() {
        let mut reading: Reading<u32, u32> = Reading::default();
        reading.got = Some((1, Ok(Arc::new(7))));
        assert_eq!(reading.ask(&1, || Err("not asked".to_owned())), Some(Ok(Arc::new(7))));
        assert_eq!(reading.ask(&2, || Err("no level".to_owned())), Some(Err("no level".to_owned())));
    }
}
