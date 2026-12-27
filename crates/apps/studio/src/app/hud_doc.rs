//! The HUD tool on a HUD of the open level, or of a map being looked in.
//! The tag document has its edits, their Undo and their save, as every
//! other tag's: the tool draws the widgets the document has now and sends
//! its own edits there ([`App::hud_put`]). A HUD of a map nothing has open
//! is still the tool's own (`super::hud`).
//! docs/apps/studio/design/hud-ui.md.

use std::ops::Range;

use hud_edit::layout::{ROOT_BITMAPS, ROOT_TEXTS, offset_keys};
use hud_edit::model::Hud;
use hud_edit::place::Frame;
use hud_edit::{HudSession, Mode, Value, Widget, WidgetKey, WidgetKind};
use map::TagId;

use super::hud::Shot;
use super::{App, Doc, HudTool, TagAction, TagDoc, TagWrite, tag_api};

/// More widgets than this in one block is not a HUD.
const MOST: u32 = 1024;
/// The first number of the steps `hud.set` and `hud.move` join, clear of
/// the ones the window counts.
const STEPS: u64 = 0x6875_6400_0000;
/// What the game names the HUD of the player it starts with.
const PLAYER: &str = "masterchief";
/// Why a HUD does not open over edits that are only in the tool.
const UNSAVED: &str = "The HUD page has another map open, with changes that are not saved. Save it or close its tab first";

/// The HUD of a document that is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Follow {
    pub tag: TagId,
    pub name: String,
    /// The document it is in.
    place: String,
    /// The document as it was last read.
    rev: Option<u64>,
}

/// The widgets of HUD `tag` as `doc` has them.
fn widgets(doc: &TagDoc, tag: TagId) -> Option<Vec<Widget>> {
    let root = doc.tag(tag)?.address;
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let mut out = Vec::new();
    for (kind, at) in [(WidgetKind::Bitmap, ROOT_BITMAPS), (WidgetKind::Text, ROOT_TEXTS)] {
        let head = doc.read(tag, root + at as u32, 8)?;
        let (count, first, size) = (word(&head, 0), word(&head, 4), kind.size() as u32);
        if count > MOST {
            return None;
        }
        for index in 0..count {
            let address = first + index * size;
            let bytes = doc.read(tag, address, size)?;
            let name = doc.string(word(&bytes, 0)).unwrap_or_default().to_owned();
            out.push(Widget { key: WidgetKey { kind, index: index as usize }, address, original: bytes.clone(), bytes, name });
        }
    }
    Some(out)
}

/// The fields of a widget whose bytes differ, those beside each other as
/// one.
fn differing(kind: WidgetKind, was: &[u8], now: &[u8]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = kind.fields().iter().map(Widget::value_range).filter(|r| was.get(r.clone()) != now.get(r.clone())).collect();
    ranges.sort_by_key(|r| r.start);
    ranges.dedup_by(|next, last| {
        let joins = next.start <= last.end;
        if joins {
            last.end = last.end.max(next.end);
        }
        joins
    });
    ranges
}

/// What holds `w` to corner `anchor` and leaves it where it is in every
/// shape of the screen. `None` when the game does not place one of them.
pub(crate) fn held_to(w: &Widget, anchor: u16) -> Option<Vec<(&'static str, Value)>> {
    let mut out = vec![("anchor", Value::Int(anchor.into()))];
    for mode in Mode::ALL {
        let frame = Frame::for_mode(mode);
        let (from, to) = (frame.anchor_point(w.anchor())?, frame.anchor_point(anchor)?);
        let ((x, y), (across, down)) = (w.offset(mode), offset_keys(mode));
        let counted = |v: i16, i: usize| Value::Int((f32::from(v) + from[i] - to[i]).round() as i64);
        out.extend([(across, counted(x, 0)), (down, counted(y, 1))]);
    }
    Some(out)
}

impl HudTool {
    /// The HUD as its map has it, with no edit.
    pub fn was(&mut self) -> Option<&Hud> {
        if self.was.is_none() {
            self.was = self.session.as_mut()?.before();
        }
        self.was.as_ref()
    }

    /// The picture of [`HudTool::was`] at the state shown.
    pub fn before(&mut self) -> Option<&Shot> {
        if self.before.as_ref().is_none_or(|(state, _)| *state != self.state) {
            let picture = self.session.as_mut()?.draw_before(&self.state)?;
            self.rev += 1;
            self.before = Some((self.state.clone(), Shot { picture, findings: Vec::new(), rev: self.rev }));
        }
        self.before.as_ref().map(|(_, shot)| shot)
    }

    /// The number of the next step: the last one's while it `joins` that.
    fn step(&mut self, joins: bool) -> Option<u64> {
        self.steps += u64::from(!joins);
        Some(STEPS + self.steps)
    }
}

impl App {
    /// The document tags are shown from.
    fn hud_place(&self) -> String {
        format!("{:?} {:?}", self.browsing(), self.session.map_name())
    }

    /// Draw HUD `name` of the document shown, and follow it. `false` when
    /// the document has no such HUD.
    pub(crate) fn hud_show_tag(&mut self, name: &str) -> bool {
        let Some(tag) = tag_api::find_tag(self.shown_tags(), &format!("nhdt:{name}")) else { return false };
        let place = self.hud_place();
        self.hud.why = self.hud_open_place(&place, name).err();
        if self.hud.why.is_none() {
            self.hud.follows = Some(Follow { tag, name: name.to_owned(), place, rev: None });
        }
        if self.browsing().is_none() {
            self.hud.last = self.session.map_name().map(|level| (level.to_owned(), name.to_owned()));
        }
        self.hud_follow();
        true
    }

    /// Show HUD `id` of the map that is open. One of the level is shown as
    /// its document has it.
    pub(super) fn hud_pick(&mut self, id: TagId) {
        if self.hud.follows.is_none() {
            let r = self.hud.pick(id);
            return self.hud_result(r);
        }
        let name = self.hud.session.as_ref().and_then(|s| s.entry(id)).map(|h| h.name.clone());
        let shown = name.is_some_and(|name| self.hud_show_tag(&name));
        match self.hud.why.clone() {
            Some(why) => self.error(why),
            None if !shown => self.error("the map has no such HUD"),
            None => {}
        }
    }

    /// Whether the edits of the HUD shown can be undone, and done again.
    pub(super) fn hud_can(&self) -> (bool, bool) {
        match &self.hud.follows {
            Some(_) if self.browsing().is_some() => (self.shown_tags().can_undo(), self.shown_tags().can_redo()),
            Some(f) => self.doc_can(Doc::Tag(f.tag)),
            None => self.hud.session.as_ref().map_or((false, false), |s| (s.can_undo(), s.can_redo())),
        }
    }

    /// Undo or redo a step of the document of the HUD that is followed: what
    /// it was.
    pub(super) fn hud_doc_step(&mut self, undo: bool) -> Result<Option<String>, String> {
        let tag = self.hud.follows.as_ref().map(|f| f.tag).ok_or("no HUD of a level is shown")?;
        let done = if self.browsing().is_some() {
            let doc = self.shown_tags_mut();
            Ok(if undo { doc.undo() } else { doc.redo() })
        } else {
            self.doc_step(tag, undo).map(|step| step.map(|(_, label)| label))
        };
        self.hud_follow();
        done
    }

    /// The HUD of the open level its page opens on: the one last shown, else
    /// the player's. Nothing with no level open, or one that has no HUD.
    pub(crate) fn hud_level(&mut self) -> Option<String> {
        if !self.session.is_open() {
            return None;
        }
        self.sync_tags();
        let level = self.session.map_name()?.to_owned();
        let all: Vec<String> = self.tags.tags().iter().filter(|t| &t.group.0 == b"nhdt").map(|t| t.name.clone()).collect();
        let last = self.hud.last.as_ref().filter(|(on, name)| *on == level && all.contains(name));
        if let Some((_, name)) = last {
            return Some(name.clone());
        }
        if let Some(name) = all.iter().find(|name| super::tag_tree::leaf(name) == PLAYER) {
            return Some(name.clone());
        }
        // Another name: the one a player or a biped has, which the map says.
        let first = all.first()?.clone();
        self.set_browse(None);
        self.hud_show_tag(&first);
        let huds = self.hud.session.as_ref().filter(|_| self.hud.follows.is_some()).map(|s| s.huds.as_slice()).unwrap_or_default();
        let player = huds.iter().find(|h| h.category() == "Players and bipeds" && all.contains(&h.name));
        Some(player.map_or(first, |h| h.name.clone()))
    }

    /// The HUD of the tool's own map, by its name, while the HUD page shows
    /// it.
    pub(crate) fn hud_own_front(&self) -> Option<String> {
        let own = self.hud.own().filter(|_| self.hud_page())?;
        Some(own.hud()?.name.clone())
    }

    /// The HUD page itself is in front, not the page of a HUD's tag.
    pub(crate) fn hud_page(&self) -> bool {
        self.visible_doc() == Some(Doc::Hud) && self.frame.chain.current().is_none()
    }

    /// Open the map of `place` in the tool, unless it is, and pick `name`.
    fn hud_open_place(&mut self, place: &str, name: &str) -> Result<(), String> {
        if self.hud.own().is_some_and(HudSession::is_dirty) {
            return Err(UNSAVED.into());
        }
        if self.hud.session.is_none() || self.hud.follows.as_ref().is_none_or(|f| f.place != place) {
            let map = self.browsing().map(str::to_owned);
            let map = map.or_else(|| self.session.map_name().map(str::to_owned)).unwrap_or_default();
            let source = match self.browsing() {
                Some(_) => self.map_location(&map).ok_or("its map is not on the disc")?.map_err(|e| e.to_string())?,
                None => self.session.source().cloned().ok_or("no level is open")?,
            };
            let source = self.hud_source(source);
            self.hud.open(source, &map).map_err(|e| format!("{e:#}"))?;
        }
        let id = self.hud.session.as_ref().and_then(|s| s.huds.iter().find(|h| h.name == name)).map(|h| h.id);
        let picked = match id {
            Some(id) => self.hud.pick(id).map_err(|e| format!("{e:#}")),
            None => Err("it was added since the level was saved. Save the level to draw it".to_owned()),
        };
        // The map would be taken for one of the tool's own.
        if picked.is_err() {
            self.hud.let_go();
        }
        picked
    }

    /// Read the HUD again if its document changed.
    pub(crate) fn hud_follow(&mut self) {
        let Some(follow) = self.hud.follows.clone() else { return };
        if follow.place != self.hud_place() {
            self.hud.let_go();
            return;
        }
        let doc = self.shown_tags();
        let rev = Some(doc.rev());
        if follow.rev == rev {
            return;
        }
        let read = widgets(doc, follow.tag);
        let strings = doc.new_strings().iter().filter_map(|s| Some((doc.string_id(s)?, s.clone()))).collect();
        let id = self.hud.session.as_ref().and_then(|s| s.current);
        let (Some(read), Some(id)) = (read, id) else { return };
        if let Some(s) = self.hud.session.as_mut()
            && let Err(why) = s.adopt(id, read, strings)
        {
            self.hud.why = Some(format!("{why:#}"));
        }
        if let Some(f) = &mut self.hud.follows {
            f.rev = rev;
        }
        let gone = |key| self.hud.session.as_ref().and_then(|s| s.hud()).is_none_or(|h| h.widget(key).is_none());
        if self.hud.selected.is_some_and(gone) {
            self.hud.selected = None;
        }
        self.hud.redraw();
    }

    /// Why the HUD shown can't be changed.
    pub(crate) fn hud_refusal(&self) -> Option<&'static str> {
        self.shown_tags().refusal(self.hud.follows.as_ref()?.tag)
    }

    /// Set `fields` of widget `key`, by their keys in the field table, as
    /// one step. Steps with the same `run` are one.
    pub(crate) fn hud_put(&mut self, key: WidgetKey, fields: &[(&str, Value)], label: &str, run: Option<u64>) -> Result<(), String> {
        self.hud_follow();
        let w = self.hud.session.as_ref().and_then(|s| s.hud()?.widget(key)).ok_or("the HUD has no such piece")?;
        let mut bytes = w.bytes.clone();
        for (name, v) in fields {
            let f = key.kind.fields().iter().find(|f| f.key == *name).ok_or_else(|| format!("a piece has no {name}"))?;
            let new = Widget::encode(f, *v).ok_or_else(|| format!("{}: {v:?} does not fit", f.label))?;
            bytes[Widget::value_range(f)].copy_from_slice(&new);
        }
        self.hud_write(key, &bytes, label, run)
    }

    /// Put widget `key` back as its map has it.
    pub(crate) fn hud_put_back(&mut self, key: WidgetKey) -> Result<(), String> {
        self.hud_follow();
        let was = self.hud.was().and_then(|h| h.widget(key)).ok_or("the map has no such piece: delete it")?;
        let bytes = was.bytes.clone();
        self.hud_write(key, &bytes, "piece put back", None)
    }

    fn hud_write(&mut self, key: WidgetKey, bytes: &[u8], label: &str, run: Option<u64>) -> Result<(), String> {
        let w = self.hud.session.as_ref().and_then(|s| s.hud()?.widget(key)).ok_or("the HUD has no such piece")?;
        let (address, ranges) = (w.address, differing(key.kind, &w.bytes, bytes));
        let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else { return Ok(()) };
        let Some(tag) = self.hud.follows.as_ref().map(|f| f.tag) else {
            let (from, to) = (first.start, last.end);
            let session = self.hud.session.as_mut().ok_or("no HUD is open")?;
            session.write(address + from as u32, &bytes[from..to], label, run).map_err(|e| format!("{e:#}"))?;
            self.hud.redraw();
            if run.is_none() {
                self.hud_sync_patches();
            }
            return Ok(());
        };
        if let Some(why) = self.hud_refusal() {
            return Err(why.to_owned());
        }
        let merge = run.or_else(|| self.hud.step(false));
        for r in ranges {
            let write = TagWrite { tag, address: address + r.start as u32, bytes: bytes[r].to_vec(), label: label.to_owned(), merge };
            self.run_tag(TagAction::Write(write));
        }
        self.hud_follow();
        Ok(())
    }

    /// `hud_set` and `hud_move` on a HUD that is followed: whether it is.
    pub(super) fn hud_put_followed(&mut self, key: WidgetKey, fields: &[(&str, Value)], label: &str, joins: bool) -> bool {
        if self.hud.follows.is_none() {
            return false;
        }
        let run = self.hud.step(joins);
        if let Err(why) = self.hud_put(key, fields, label, run) {
            self.error(why);
        }
        true
    }
}

#[cfg(test)]
#[path = "hud_doc_tests.rs"]
mod tests;
