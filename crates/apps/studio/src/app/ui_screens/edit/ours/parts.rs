//! The kit's parts among our screens' edits (docs/extensions/game/ui-parts.md):
//! one on a screen is moved, worded and taken off whole, and `parts.yaml`
//! itself is a file with unsaved edits and steps of Undo, as a screen's is.

use std::path::Path;
use std::sync::Arc;

use hostfs::{self as fs, PathExt};

use super::{Docs, Ours, PARTS, PARTS_FILE, Step, parse, to_yaml};
use crate::app::screen_kit::ui_kit::data::ScreenDoc;
use crate::app::screen_kit::ui_kit::parts::{self, IconTo, Part, Parts};
use crate::app::screen_kit::ui_kit::view::Widget;
use crate::app::ui_screens::edit::Change;

/// How far a copy is put from what it copies.
const ASIDE: i16 = 16;

/// The kit's parts, once they are not as ick came with them.
#[derive(Clone, Debug)]
pub(super) struct Kept {
    pub now: Arc<Parts>,
    /// As the file has them.
    pub base: Arc<Parts>,
}

/// The words piece `piece` of a part says by itself, `piece` as a page names
/// it (`server.label`).
pub fn own_words(doc: &ScreenDoc, part: &str, piece: &str) -> Option<String> {
    let of = parts::named(doc.parts.get(part)?.part.as_deref()?)?;
    of.pieces.get(own_name(part, piece)?)?.text.clone()
}

/// `label` of `server.label`.
fn own_name<'a>(part: &str, piece: &'a str) -> Option<&'a str> {
    piece.strip_prefix(part)?.strip_prefix('.')
}

/// `doc` with `change` of widget `w`, a piece of its part `part`. A part
/// moves as one.
pub(super) fn changed(doc: &ScreenDoc, part: &str, w: &Widget, change: &Change) -> Result<ScreenDoc, String> {
    let id = w.id.as_str();
    let piece = doc.placed.as_ref().and_then(|p| p.piece_named(id)).unwrap_or(id);
    let of = doc.parts.get(part).ok_or_else(|| format!("the screen has no part {part:?}"))?;
    match change {
        Change::Rect([top, left, bottom, right]) => {
            let [t, l, b, r] = w.rect;
            if (right.saturating_sub(*left), top.saturating_sub(*bottom)) != (r.saturating_sub(l), t.saturating_sub(b)) {
                return Err(format!("refused: {id} is of the part {part}, which sets its size"));
            }
            let [x, y] = doc.widget(piece).and_then(|p| p.at).ok_or_else(|| format!("refused: {id} has no place of its own"))?;
            let corner = [of.at[0].saturating_add(left.saturating_sub(x)), of.at[1].saturating_add(top.saturating_sub(y))];
            doc.with_part_at(part, corner)
        }
        Change::Text(_) if of.icon.is_some() => Err(format!("refused: {id} is an icon, which has no words. Take it off and put another there")),
        Change::Text(text) => {
            let name = own_name(part, piece).ok_or_else(|| format!("refused: {id} has no words"))?;
            let same = own_words(doc, part, piece).as_ref() == Some(text);
            doc.with_part_text(part, name, (!same).then_some(text.as_str()))
        }
    }
}

/// `doc` with its part `part` as `base` has it.
pub(super) fn reverted(screen: &str, doc: &ScreenDoc, base: &ScreenDoc, part: &str) -> Result<ScreenDoc, String> {
    let was = base.parts.get(part).ok_or_else(|| format!("{part} was put on since the file was saved: delete it to take it off"))?;
    let mut d = doc.bare();
    d.parts.insert(part.to_owned(), was.clone());
    parse(screen, &to_yaml(&d))
}

/// `doc` with another of its part or icon `part` beside it, and the id of it.
pub fn copied(doc: &ScreenDoc, part: &str) -> Result<(ScreenDoc, String), String> {
    let of = doc.parts.get(part).ok_or_else(|| format!("the screen has no part {part:?}"))?;
    let put = |by: i16| {
        let at = [of.at[0].saturating_add(by), of.at[1].saturating_sub(by)];
        match (&of.part, &of.icon) {
            (Some(name), _) => doc.with_part(name, at),
            (None, Some(name)) => doc.with_icon(name, &IconTo::Page(at)),
            (None, None) => Err(format!("{part} is neither a part nor an icon")),
        }
    };
    // Up and to the left where the page ends.
    let (mut copy, id) = put(ASIDE).or_else(|_| put(-ASIDE))?;
    for (piece, words) in &of.texts {
        copy = copy.with_part_text(&id, piece, Some(words))?;
    }
    Ok((copy, id))
}

fn has(doc: &ScreenDoc, name: &str) -> bool {
    doc.parts.values().any(|u| u.part.as_deref() == Some(name))
}

impl Ours {
    /// Every part, a package's beside the kit's own.
    pub fn parts(&self) -> Arc<Parts> {
        self.parts.as_ref().map_or_else(parts::active, |p| Arc::clone(&p.now))
    }

    /// Counts the changes of the parts, so what was drawn of one is known
    /// for an old one.
    pub fn parts_rev(&self) -> u64 {
        self.parts_rev
    }

    /// Why the checkout's `parts.yaml` is not the one in use, if it is not.
    pub fn parts_why(&self) -> Option<&str> {
        self.parts_why.as_deref()
    }

    pub(super) fn parts_dirty(&self) -> bool {
        self.parts.as_ref().is_some_and(|p| p.now != p.base)
    }

    /// `parts.yaml` as it is now, when that is not how ick comes with it.
    #[cfg(not(feature = "native"))]
    pub fn changed_parts(&self) -> Option<String> {
        self.parts.as_ref().map(|p| p.now.to_yaml(None))
    }

    /// Uses the parts the checkout's file has, when they are others.
    pub(super) fn read_parts(&mut self, checkout: &Path) {
        let path = checkout.join(PARTS_FILE);
        if !path.fs_is_file() {
            return;
        }
        self.read.insert(PARTS.to_owned(), Self::mtime(&path));
        let read = fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| Parts::parse(&text, None).map_err(|e| e.to_string()));
        let used = read.and_then(|mut file| {
            // Those of packages are in files of their own.
            for part in self.parts().all().filter(|p| p.name.contains('/')) {
                file.set((**part).clone());
            }
            let file = Arc::new(file);
            self.use_parts(&file)?;
            if let Some(kept) = &mut self.parts {
                kept.base = file;
            }
            Ok(())
        });
        self.parts_why = used.err().map(|why| format!("{PARTS_FILE} was not read. {why}"));
    }

    /// Lays out every screen that has a part that changes, then uses `to`.
    /// Refused, with nothing changed, where one can't have it.
    fn use_parts(&mut self, to: &Arc<Parts>) -> Result<(), String> {
        let now = self.parts();
        if now == *to {
            return Ok(());
        }
        let changed: Vec<String> = now.all().filter(|p| to.get(&p.name) != Some(*p)).map(|p| p.name.clone()).collect();
        let again = |docs: &Docs| -> Result<Vec<(String, ScreenDoc)>, String> {
            let of = docs.iter().filter(|(_, doc)| changed.iter().any(|name| has(doc, name)));
            of.map(|(screen, doc)| Ok((screen.clone(), parse(screen, &to_yaml(doc)).map_err(|why| format!("{screen}: {why}"))?))).collect()
        };
        let (docs, base) = parts::with_parts(Arc::clone(to), || Ok::<_, String>((again(&self.docs)?, again(&self.base)?)))?;
        parts::reload((**to).clone())?;
        self.docs.extend(docs);
        self.base.extend(base);
        let base = self.parts.take().map_or(now, |p| p.base);
        self.parts = Some(Kept { now: Arc::clone(to), base });
        self.parts_rev += 1;
        Ok(())
    }

    /// Uses `to` as one undo step.
    fn step_parts(&mut self, to: Parts, label: String) -> Result<String, String> {
        let (before, after) = (self.parts(), Arc::new(to));
        if before == after {
            return Ok(label);
        }
        self.use_parts(&after)?;
        self.redo.clear();
        self.sealed = true;
        let none = ScreenDoc::default;
        self.undo.push(Step { screen: PARTS.to_owned(), before: none(), after: none(), parts: Some([before, after]), label: label.clone(), merge: None });
        Ok(label)
    }

    /// Puts what step `s` changed as it was before (`back`) or after it.
    pub(super) fn replay(&mut self, s: &Step, back: bool) -> Result<(), String> {
        if let Some([before, after]) = &s.parts {
            return self.use_parts(if back { before } else { after });
        }
        self.docs.insert(s.screen.clone(), if back { &s.before } else { &s.after }.clone());
        Ok(())
    }

    /// Puts the parts back as the file has them.
    pub(super) fn discard_parts(&mut self) {
        if let Some(base) = self.parts.as_ref().map(|p| Arc::clone(&p.base)) {
            self.parts_why = self.use_parts(&base).err().map(|why| format!("The parts stay as they are. {why}"));
        }
    }

    /// The part the pieces `ids` of `screen` would make.
    pub fn part_of(&mut self, screen: &str, ids: &[String], name: &str, words: &str) -> Result<Part, String> {
        parts::part_from(self.doc(screen)?, ids, name, words)
    }

    /// Adds a part made of the pieces `ids` of `screen` to the kit, or puts it
    /// in place of the one of its name.
    pub fn make_part(&mut self, screen: &str, ids: &[String], name: &str, words: &str) -> Result<String, String> {
        if name.contains('/') {
            return Err("refused: a part of a package is changed in the package's own file".to_owned());
        }
        let part = self.part_of(screen, ids, name, words)?;
        let mut all = (*self.parts()).clone();
        let label = if all.get(name).is_some() { format!("the part {name} made again") } else { format!("the part {name} made") };
        all.set(part);
        self.step_parts(all, label)
    }

    /// Takes part `name` out of the kit, once no screen has it.
    pub fn drop_part(&mut self, name: &str) -> Result<String, String> {
        if name.contains('/') {
            return Err("refused: a part of a package is changed in the package's own file".to_owned());
        }
        let used = self.part_uses(name);
        if !used.is_empty() {
            return Err(format!("refused: {} {} it. Take it off there first", used.join(", "), if used.len() == 1 { "has" } else { "have" }));
        }
        let mut all = (*self.parts()).clone();
        all.remove(name).ok_or_else(|| format!("there is no part {name:?}"))?;
        self.step_parts(all, format!("the part {name} taken out of the kit"))
    }

    /// The screens that have part `name`, with their edits.
    pub fn part_uses(&self, name: &str) -> Vec<String> {
        let mut all: Vec<String> = self.docs.iter().filter(|(_, doc)| has(doc, name)).map(|(screen, _)| screen.clone()).collect();
        all.extend(parts::used_by(name).into_iter().filter(|screen| !self.docs.contains_key(screen)));
        all.sort();
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::screen_kit::ui_kit::data;
    use crate::app::screen_kit::ui_kit::views::OptionValue;

    const PAGE: &str = "layout.list";

    /// A list at the left, so the right has room.
    fn ours() -> Ours {
        let mut ours = Ours::default();
        ours.set_checkout(None);
        ours.edit_doc(PAGE, "a list at the left", |doc| {
            let left = OptionValue::Choice("left".to_owned());
            *doc = doc.with_view("list", [("place".to_owned(), left)].into_iter().collect())?;
            Ok(())
        })
        .unwrap();
        ours
    }

    #[test]
    fn a_copy_of_a_part_says_what_it_says_and_is_beside_it() {
        let mut ours = ours();
        let (doc, id) = ours.doc(PAGE).unwrap().with_part("fact", [39, 100]).unwrap();
        let doc = doc.with_part_text(&id, "label", Some("Server")).unwrap();
        let (two, copy) = copied(&doc, &id).unwrap();
        assert_ne!(copy, id);
        assert_eq!(two.parts[&copy].texts, two.parts[&id].texts);
        assert_ne!(two.parts[&copy].at, two.parts[&id].at);
        assert_eq!(own_words(&two, &id, "fact.label").as_deref(), parts::named("fact").unwrap().pieces["label"].text.as_deref());
    }

    /// The one test that changes the kit, which every thread shares: it
    /// leaves it as it was.
    #[test]
    fn a_part_made_is_one_step_and_goes_when_no_screen_has_it() {
        const NAME: &str = "made-in-a-test";
        let mut ours = ours();
        let (on, id) = ours.doc(PAGE).unwrap().with_part("fact", [39, 100]).unwrap();
        ours.edit_doc(PAGE, "a part", |doc| {
            *doc = on;
            Ok(())
        })
        .unwrap();
        let ids = [format!("{id}.label")];
        ours.make_part(PAGE, &ids, NAME, "Made").unwrap();
        assert!(ours.dirty_screens().contains(&PARTS.to_owned()));
        assert!(ours.parts().get(NAME).is_some_and(|p| p.pieces.len() == 1));
        assert!(ours.edits_json().to_string().contains(NAME));
        let kit = ours.parts();
        let used = parts::with_parts(kit, || ours.doc(PAGE).unwrap().with_part(NAME, [39, 20])).unwrap().0;
        ours.docs.insert(PAGE.to_owned(), used);
        assert_eq!(ours.part_uses(NAME), [PAGE]);
        assert!(ours.drop_part(NAME).unwrap_err().contains(PAGE));
        ours.docs.insert(PAGE.to_owned(), ours.base[PAGE].clone());
        ours.undo().unwrap();
        assert!(ours.parts().get(NAME).is_none());
        assert!(!ours.dirty_screens().contains(&PARTS.to_owned()));
        assert!(data::screen(PAGE).is_some());
    }

    #[test]
    fn the_kits_own_parts_are_taken_out_by_no_package() {
        let mut ours = ours();
        assert!(ours.drop_part("pack/one").unwrap_err().contains("package"));
        assert!(ours.drop_part("no-such-part").unwrap_err().contains("no part"));
    }
}
