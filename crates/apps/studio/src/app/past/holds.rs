//! What a package changes of the game (docs/apps/studio/design/package.md,
//! "What it changes"): its changes by the thing they are of, each beside the
//! game's own. A thing here is a [`Thing`] of an entry, so it is drawn and
//! shown the same way (`super::shots`).
//!
//! Only the thing in front holds its two pictures. The others keep a small
//! one for their card, and all of them are on disk.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use ::workspace::patches::Patch;
use hostfs as fs;

use super::small::small;
use super::{Art, Drawing, KeptFile, Kind, Sides, Thing, Value, detail, level, says};
use crate::App;
use crate::app::changes_rows::{ItemRow, RowKey};
use crate::app::changes_view::Held;
use crate::app::frame::plural;
use crate::app::kept_read::Kept;
use crate::app::package_follow::Gave;
use crate::app::package_journal::dir_of;
use crate::app::patch_store::{block_words, what_words};

mod texture;

/// Before a package's id, whose things the pictures are of.
pub(super) const HOLDS: &str = "package:";

/// A thing the package changes, and which of its changes do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hold {
    pub thing: Thing,
    pub keys: Vec<RowKey>,
    /// It is a file or another item, by its kind's word.
    pub item: Option<String>,
}

/// What the package shown changes, by thing.
#[derive(Clone, Debug, Default)]
pub struct Holds {
    package: String,
    of: Option<Arc<Held>>,
    /// Counts the times the things were made of the package.
    turned: u64,
    /// The file that is read now, by that count and its thing.
    read: Kept<(u64, String), Thing>,
    things: Vec<Arc<Hold>>,
    /// The small picture of each, by its id.
    faces: HashMap<String, Art>,
    /// Those whose small picture was made, or that have none.
    pub(super) tried: HashSet<String>,
    /// The one whose two sides are held.
    front: Option<String>,
    /// Counts up when they are others.
    rev: u64,
    texture: texture::Cache,
    /// An invented one, which nothing on this machine changes.
    #[cfg(test)]
    fixed: bool,
}

impl Holds {
    pub fn things(&self) -> &[Arc<Hold>] {
        &self.things
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// The picture on the card of thing `id`.
    pub fn face(&self, id: &str) -> Option<&Art> {
        self.faces.get(id)
    }

    /// The thing that is in front while change `lead` is the one picked:
    /// `asked`, or the first it changes.
    pub fn front(&self, lead: Option<&RowKey>, asked: Option<&str>) -> Option<usize> {
        let lead = lead?;
        let of = |h: &Arc<Hold>| h.keys.contains(lead);
        let asked = asked.and_then(|id| self.things.iter().position(|h| h.thing.id == id && of(h)));
        asked.or_else(|| self.things.iter().position(of))
    }

    /// Other things. One that is as it was keeps its pictures.
    fn turn(&mut self, package: &str, held: Arc<Held>, things: Vec<Hold>) {
        let same = self.package == package;
        let mut was: HashMap<String, Arc<Hold>> = if same { self.things.drain(..).map(|h| (h.thing.id.clone(), h)).collect() } else { HashMap::new() };
        let mut kept = HashSet::new();
        self.things = things
            .into_iter()
            .map(|mut new| {
                if let Some(old) = was.remove(&new.thing.id).filter(|old| is_same(&old.thing, &new.thing)) {
                    kept.insert(new.thing.id.clone());
                    new.thing = old.thing.clone();
                }
                Arc::new(new)
            })
            .collect();
        self.faces.retain(|id, _| kept.contains(id));
        self.tried.retain(|id| kept.contains(id));
        self.front = self.front.take().filter(|id| kept.contains(id));
        self.package = package.to_owned();
        self.of = Some(held);
        self.rev += 1;
        self.turned += 1;
    }

    /// Changes thing `id` of `package`, where it is still the one shown.
    pub(super) fn edit(&mut self, package: &str, id: &str, edit: impl FnOnce(&mut Thing)) {
        if self.package == package
            && let Some(hold) = self.things.iter_mut().find(|h| h.thing.id == id)
        {
            edit(&mut Arc::make_mut(hold).thing);
        }
    }

    /// The pictures of thing `id` came. A card keeps a small one; only the
    /// thing in front keeps both sides.
    pub(super) fn drawn(&mut self, id: &str) {
        let front = self.front.as_deref() == Some(id);
        let Some(hold) = self.things.iter_mut().find(|h| h.thing.id == id) else { return };
        let art = match &hold.thing.sides {
            Sides::Pictures { before, after, .. } => after.as_ref().or(before.as_ref()),
            _ => hold.thing.face.as_ref(),
        };
        if let Some(art) = art {
            self.faces.insert(id.to_owned(), small(art));
        }
        if !front {
            let_go(&mut Arc::make_mut(hold).thing);
        }
    }

    /// Thing `id` is in front from here on, or none.
    fn look(&mut self, id: Option<&str>) {
        if self.front.as_deref() == id {
            return;
        }
        if let Some(was) = std::mem::replace(&mut self.front, id.map(str::to_owned))
            && let Some(hold) = self.things.iter_mut().find(|h| h.thing.id == was)
        {
            let_go(&mut Arc::make_mut(hold).thing);
        }
    }

    /// `things` of package `package`, which stand as they are.
    #[cfg(test)]
    pub(crate) fn invented(package: &str, things: Vec<Hold>) -> Self {
        let faces = things
            .iter()
            .filter_map(|h| match &h.thing.sides {
                Sides::Pictures { before, after, .. } => Some((h.thing.id.clone(), after.as_ref().or(before.as_ref())?.clone())),
                _ => Some((h.thing.id.clone(), h.thing.face.clone()?)),
            })
            .collect();
        Self { package: package.to_owned(), things: things.into_iter().map(Arc::new).collect(), faces, fixed: true, rev: 1, ..Self::default() }
    }
}

/// Whether what is known of a thing by its package's changes is the same.
/// What a file holds is read later, so one is known by its name alone.
fn is_same(a: &Thing, b: &Thing) -> bool {
    a.file.is_none() && b.file.is_none() && a.values == b.values && a.name == b.name
}

/// Drops the large pictures of `thing`. They are on disk when it is in front
/// again.
fn let_go(thing: &mut Thing) {
    if thing.file.as_ref().is_some_and(|f| f.read) {
        thing.file.iter_mut().for_each(|f| f.read = false);
        thing.sides = Sides::None;
    } else if matches!(thing.sides, Sides::Pictures { .. }) || thing.face.is_some() {
        (thing.sides, thing.face) = (Sides::None, None);
    }
    if !matches!(thing.drawing, Drawing::Failed(_)) {
        thing.drawing = Drawing::No;
    }
}

/// Every value `patch` sets, with the thing it is of. A value is known by its
/// patch and its line: `p-0001/2`.
fn values(patch: &Patch, levels: Option<&str>) -> Vec<(says::Of, Value)> {
    let whole = says::of_tag(&patch.tag, "");
    let one = |n: usize, name: String, was: String, is: String| Value {
        id: format!("{}/{n}", patch.id),
        name: levels.map_or_else(|| name.clone(), |l| format!("{name} ({l})")),
        was,
        is,
        ..Value::default()
    };
    if patch.set.is_empty() && patch.block.is_empty() {
        return vec![(whole, one(0, "All of it".into(), "As in the game".into(), what_words(patch)))];
    }
    let sets = patch.set.iter().enumerate().map(|(n, line)| {
        let said = |v| detail::said(&patch.tag, &line.path, v);
        let name = detail::field_words(&patch.tag, &line.path);
        let share = detail::scale(line.from.as_ref(), Some(&line.value));
        let value = Value { share, ..one(n, name, said(line.from.as_ref()), said(Some(&line.value))) };
        (says::of_tag(&patch.tag, &line.path), value)
    });
    let blocks = patch.block.iter().enumerate().map(|(n, line)| {
        let (list, what) = block_words(line);
        (says::of_tag(&patch.tag, &line.path), one(patch.set.len() + n, list, String::new(), what))
    });
    let mut out: Vec<(says::Of, Value)> = sets.chain(blocks).collect();
    // A value may be of an element that the same change adds.
    if !patch.block.is_empty() && out.len() > 1 {
        for (_, value) in &mut out {
            value.off = Some("It is one change with others, so it goes with them. Take out does".into());
        }
    }
    out
}

/// What `held` of package `package` changes, thing by thing: the tags of
/// `patches`, then its other items.
fn things(package: &str, held: &Held, patches: &[Patch]) -> Vec<Hold> {
    let mut out: Vec<Hold> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    let levels: BTreeMap<RowKey, &str> = held.parts.iter().flat_map(|p| &p.saved).map(|s| (s.key(), s.levels.as_str())).collect();
    for patch in patches {
        let key = RowKey::Patch(patch.id.clone());
        let on = levels.get(&key).copied().filter(|l| *l != EVERY);
        for (of, value) in values(patch, on) {
            let at = *places.entry(of.id.clone()).or_insert(out.len());
            if at == out.len() {
                out.push(Hold { thing: Thing { id: of.id, name: of.name, kind: of.kind, package: package.to_owned(), ..Thing::default() }, ..Hold::default() });
            }
            let hold = &mut out[at];
            if !hold.keys.contains(&key) {
                hold.keys.push(key.clone());
            }
            hold.thing.values.push(value);
        }
    }
    for hold in &mut out {
        hold.thing.note = plural(hold.thing.values.len(), "value", "values");
    }
    out.extend(held.items.iter().map(|item| of_item(package, item)));
    out
}

/// What a change for every level says of its levels.
const EVERY: &str = "every level";

fn of_item(package: &str, item: &ItemRow) -> Hold {
    let source = match &item.key {
        RowKey::Item(source) => source.as_str(),
        RowKey::Patch(id) => id.as_str(),
    };
    let of = says::of_file(source);
    let file = source.contains('.').then(|| KeptFile { name: source.to_owned(), ..KeptFile::default() });
    let kind = if item.kind.contains("sound") { Kind::Sound } else { of.kind };
    let name = if file.is_some() { of.name } else { item.name.clone() };
    Hold {
        thing: Thing { id: item.key.word(), name, kind, package: package.to_owned(), file, ..Thing::default() },
        keys: vec![item.key.clone()],
        item: Some(item.kind.clone()),
    }
}

/// Reads a file of the package as it is now into `thing`. The game has none
/// of its own beside it.
fn read(thing: &mut Thing, bytes: Option<Vec<u8>>) {
    let Some(file) = &mut thing.file else { return };
    file.read = true;
    if level::map_of(&file.name).is_some() {
        if let Some(changed) = bytes.as_deref().and_then(|b| level::changed(None, Some(b))) {
            (thing.places, thing.values, thing.note) = (changed.places, changed.values, changed.note);
        }
        return;
    }
    if bytes.is_some() {
        thing.sides = detail::sides_in(&file.name, [None, bytes]);
    }
}

/// Whether the card of a file shows the file itself.
fn is_picture(thing: &Thing) -> bool {
    thing.file.as_ref().is_some_and(|f| matches!(says::extension(&f.name).as_str(), "png" | "jpg" | "jpeg"))
}

impl App {
    /// Keeps what the package shown changes up with what it holds.
    pub fn holds_follow(&mut self) {
        #[cfg(test)]
        if self.past.holds.fixed {
            return;
        }
        self.past_heard();
        self.past_drawn();
        let (package, held) = (self.changes_package(), self.changes_held());
        let holds = &self.past.holds;
        if holds.package == package && holds.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, &held)) {
            return;
        }
        let patches = self.changes_patches();
        let things = things(&package, &held, &patches);
        self.past.holds.turn(&package, held, things);
    }

    /// Thing `front` is looked at, before and after, and the cards of
    /// `sight` can be seen. What of them has no picture yet is read or drawn,
    /// one a frame.
    pub fn holds_look(&mut self, front: Option<&str>, sight: &[String]) {
        #[cfg(test)]
        if self.past.holds.fixed {
            return;
        }
        self.past.holds.look(front);
        let of = |app: &Self, id: &str| app.past.holds.things.iter().find(|h| h.thing.id == id).map(|h| h.thing.clone());
        if let Some(thing) = front.and_then(|id| of(self, id)) {
            let unread = thing.file.as_ref().is_some_and(|f| !f.read);
            if unread {
                // The cards come after what is looked at.
                if !self.holds_read(&thing) {
                    return;
                }
            } else if thing.drawing == Drawing::No && thing.sides == Sides::None {
                self.holds_draw(&thing, true);
            }
        }
        let holds = &self.past.holds;
        let Some(id) = sight.iter().find(|id| Some(id.as_str()) != front && !holds.tried.contains(*id)).cloned() else { return };
        let Some(thing) = of(self, &id) else {
            self.past.holds.tried.insert(id);
            return;
        };
        let level = thing.file.as_ref().is_some_and(|f| level::map_of(&f.name).is_some());
        if (is_picture(&thing) || level) && !self.holds_read(&thing) {
            return;
        }
        self.past.holds.tried.insert(id.clone());
        // Where a level's things stand is known once its document is read.
        if let Some(thing) = of(self, &id).filter(|t| !is_picture(t)) {
            self.holds_draw(&thing, false);
        }
    }

    /// Reads the file `thing` is, beside the window where that is drawn.
    /// Whether it is in.
    fn holds_read(&mut self, thing: &Thing) -> bool {
        let Some(file) = &thing.file else { return true };
        let dir = dir_of(&self.data_root(), &thing.package).ok().flatten();
        let path = dir.map(|dir| dir.join(&file.name));
        let aside = self.reads_kept_aside();
        let holds = &mut self.past.holds;
        let of = (holds.turned, thing.id.clone());
        let mut made = thing.clone();
        let job = || {
            move || {
                crate::perf::reads_files("a file the package holds");
                read(&mut made, path.and_then(|path| fs::read(path).ok()));
                made
            }
        };
        let made = holds.read.get(&of, aside, job).filter(|(at, _)| **at == of).map(|(_, made)| Arc::clone(made));
        if made.is_none() && !holds.read.stopped(&of) {
            return false;
        }
        holds.edit(&thing.package, &thing.id, |thing| {
            let Some(made) = made else { return read(thing, None) };
            thing.sides = made.sides.clone();
            (thing.places, thing.values, thing.note) = (made.places.clone(), made.values.clone(), made.note.clone());
            thing.file.iter_mut().for_each(|file| file.read = true);
        });
        if is_picture(thing) {
            holds.drawn(&thing.id);
        }
        true
    }

    fn holds_draw(&mut self, thing: &Thing, looked_at: bool) {
        let shown = format!("{HOLDS}{}", thing.package);
        let drawing = match self.past_ask(&shown, &shown, thing, looked_at) {
            Some(Ok(())) => Drawing::Coming,
            Some(Err(why)) => Drawing::Failed(why),
            None => return,
        };
        self.past.holds.edit(&thing.package, &thing.id, |thing| thing.drawing = drawing);
    }

    /// Takes value `id` out of the package shown.
    pub fn holds_undo(&mut self, id: &str) -> Result<(), String> {
        let package = self.changes_package();
        self.value_out(&package, id)
    }

    /// Takes value `id` (`p-0001/0`) out of `package`: the game's own stands
    /// again. The rest of its change stays.
    pub fn value_out(&mut self, package: &str, id: &str) -> Result<(), String> {
        let (patch, line) = id.rsplit_once('/').and_then(|(patch, n)| Some((patch, n.parse::<usize>().ok()?))).ok_or("There is no such value")?;
        let gave = self.packages_gave();
        self.patches_edit(package, |list| take_line(list, patch, line))?;
        self.follow_packages(gave.map(Gave::of_tags), "take a value out of a package");
        Ok(())
    }

    /// Plays the sound in front from `along` it, a share of its length, or
    /// stops.
    pub fn holds_play(&mut self, from: Option<(usize, f32)>) -> Result<(), String> {
        let Some((side, along)) = from else { return self.past_play(None) };
        let gone = || "That sound is not kept".to_owned();
        let holds = &self.past.holds;
        let thing = holds.front.as_ref().and_then(|id| holds.things.iter().find(|h| h.thing.id == *id)).ok_or_else(gone)?;
        let file = thing.thing.file.as_ref().ok_or_else(gone)?;
        let dir = dir_of(&self.data_root(), &holds.package)?.ok_or_else(gone)?;
        let wave = sound_edit::Wave::import(&fs::read(dir.join(&file.name)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        self.past_play_wave(&wave, side, along)
    }
}

/// Takes line `n` out of patch `id`, and the patch when that was all of it.
fn take_line(list: &mut Vec<Patch>, id: &str, n: usize) -> Result<(), String> {
    let at = list.iter().position(|p| p.id == id).ok_or("It is not in the package by now")?;
    let patch = &mut list[at];
    let all = patch.set.len() + patch.block.len();
    if all > 1 && !patch.block.is_empty() {
        return Err("It is one change with others: take the whole change out".into());
    }
    if all > 1 {
        if n >= patch.set.len() {
            return Err("It is not in the package by now".into());
        }
        patch.set.remove(n);
    } else {
        list.remove(at);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use content::package::Maps;

    use super::*;
    use crate::app::changes_view::{Part, Saved};
    use crate::app::patch_store::PatchRow;
    use crate::app::patch_store::tests::{TAG, guarded, names};

    fn held(patches: &[Patch], levels: &[&str]) -> Held {
        let saved = |(p, levels): (&Patch, &&str)| Saved {
            row: PatchRow {
                id: p.id.clone(),
                label: None,
                tag: p.tag.clone(),
                group: None,
                name: String::new(),
                what: String::new(),
                reach: String::new(),
                op: "set",
                maps: String::new(),
                on: true,
                effect: "live",
                summary: String::new(),
                level_only: false,
            },
            levels: (*levels).to_owned(),
            lines: Vec::new(),
            over: Vec::new(),
            skipped: Vec::new(),
        };
        let part = Part { tag: TAG.into(), group: None, name: String::new(), saved: patches.iter().zip(levels).map(saved).collect() };
        let item = |source: &str, kind: &str| ItemRow { key: RowKey::Item(source.into()), kind: kind.into(), name: source.into(), maps: "all".into() };
        Held { parts: vec![part], items: vec![item("rules/slayer_pro.rules", "rules"), item("art/icon.png", "bitmap")], error: None }
    }

    #[test]
    fn a_tag_changed_twice_is_one_thing_and_every_file_is_one() {
        let patches = [guarded("p-0001", Maps::default()), guarded("p-0002", names(&["lockout"]))];
        let made = things("br", &held(&patches, &[EVERY, "lockout"]), &patches);
        let ids: Vec<&str> = made.iter().map(|h| h.thing.id.as_str()).collect();
        assert_eq!(ids, [TAG, "item:rules/slayer_pro.rules", "item:art/icon.png"]);
        assert_eq!(made[0].keys, [RowKey::Patch("p-0001".into()), RowKey::Patch("p-0002".into())]);
        let [every, lockout] = &made[0].thing.values[..] else { panic!("two values: {:?}", made[0].thing.values) };
        assert_eq!((every.id.as_str(), lockout.id.as_str()), ("p-0001/0", "p-0002/0"));
        assert!(!every.name.contains('(') && lockout.name.ends_with("(lockout)"), "{} {}", every.name, lockout.name);
        assert!(!every.was.is_empty() && every.was != every.is, "the game's own stands beside it");
        assert_eq!((made[1].thing.kind, made[2].thing.kind), (Kind::Script, Kind::Texture));
    }

    #[test]
    fn a_value_goes_alone_and_the_last_one_takes_its_change_along() {
        let mut patch = guarded("p-0001", Maps::default());
        let mut other = patch.set[0].clone();
        other.path = "damage upper bound".into();
        patch.set.push(other);
        let mut list = vec![patch];
        assert!(take_line(&mut list, "p-0001", 7).is_err());
        take_line(&mut list, "p-0001", 0).unwrap();
        assert_eq!((list[0].set.len(), list[0].set[0].path.as_str()), (1, "damage upper bound"));
        take_line(&mut list, "p-0001", 0).unwrap();
        assert!(list.is_empty());
        assert!(take_line(&mut list, "p-0001", 0).is_err());
    }

    #[test]
    fn what_did_not_change_keeps_its_picture_and_only_the_front_keeps_both_sides() {
        let patches = [guarded("p-0001", Maps::default())];
        let now = Arc::new(held(&patches, &[EVERY]));
        let mut holds = Holds::default();
        holds.turn("br", now.clone(), things("br", &now, &patches));
        let art: Art = Arc::new(crate::app::map_pack::Picture { width: 1, height: 1, rgba: vec![9; 4] });
        let sides = |thing: &mut Thing| thing.sides = Sides::Pictures { before: Some(art.clone()), after: Some(art.clone()), pixels: false, moved: Vec::new() };
        holds.look(Some(TAG));
        holds.edit("br", TAG, sides);
        holds.drawn(TAG);
        assert!(holds.face(TAG).is_some() && holds.things()[0].thing.sides != Sides::None);
        holds.turn("br", now.clone(), things("br", &now, &patches));
        assert!(holds.face(TAG).is_some() && holds.things()[0].thing.sides != Sides::None, "it is as it was");
        holds.look(None);
        assert!(holds.face(TAG).is_some() && holds.things()[0].thing.sides == Sides::None);
        let mut other = patches.clone();
        other[0].set[0].value = 99.0.into();
        holds.turn("br", now.clone(), things("br", &now, &other));
        assert!(holds.face(TAG).is_none(), "it is another by now");
        holds.edit("lockout-night", TAG, |thing| thing.name.clear());
        assert!(!holds.things()[0].thing.name.is_empty(), "a picture that comes late is of another package");
    }

    #[test]
    fn the_thing_asked_for_is_in_front_while_its_change_is_picked() {
        let hold = |id: &str, keys: &[&str]| Hold {
            thing: Thing { id: id.into(), ..Thing::default() },
            keys: keys.iter().map(|k| RowKey::Patch((*k).into())).collect(),
            item: None,
        };
        let holds = Holds::invented("br", vec![hold("a", &["p-1"]), hold("b", &["p-1", "p-2"])]);
        let key = |k: &str| RowKey::Patch(k.into());
        assert_eq!(holds.front(Some(&key("p-1")), None), Some(0));
        assert_eq!(holds.front(Some(&key("p-1")), Some("b")), Some(1));
        assert_eq!(holds.front(Some(&key("p-2")), Some("a")), Some(1));
        assert_eq!(holds.front(None, Some("a")), None);
    }
}
