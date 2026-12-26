//! The document.

use editor_core::UndoStack;
use map::FourCC;
use tags::defs::{self, Change, Record, StructDef, Target, Val};
use tags::effects::function::Function;
use tags::repo::{Body, LooseTag, Region, TagKey};

use crate::clip;
use crate::curve::{self, Line};
use crate::drive::CurveId;
use crate::edit::{self, Edit};
use crate::fields::{self, Field};
use crate::place::{Place, definition};
use crate::view::{
    self, CurveView, EmitterView, ItemId, Kind, List, Note, Reference, Timeline, emitter, item,
};
use crate::{Clip, Refused, Result, Template, refuse};

/// The effect group.
pub const EFFE: FourCC = FourCC(*b"effe");

/// An effect tag being read and changed.
#[derive(Clone, Debug)]
pub struct EffectTag {
    original: LooseTag,
    before: Record,
    record: Record,
    undo: UndoStack<Record>,
    /// The drag that is going on, and the effect as it was when it began.
    run: Option<(u64, Record)>,
}

impl EffectTag {
    pub fn open(tag: LooseTag) -> Result<Self> {
        if tag.key.group != EFFE {
            return refuse(format!("{} is not an effect", tag.key));
        }
        if let Body::Alias { owner, .. } = &tag.body {
            return refuse(format!(
                "this effect's bytes are part of {owner}, so open that tag instead"
            ));
        }
        let record = defs::decode(root()?, &tag)
            .map_err(|e| Refused(format!("this effect does not read: {e}")))?;
        Ok(Self {
            original: tag,
            before: record.clone(),
            record,
            undo: UndoStack::default(),
            run: None,
        })
    }

    /// A new effect, with what a template has in it. Its tags are not
    /// chosen yet: [`Template::wants`] says what each is for.
    pub fn new(path: impl Into<String>, template: Template) -> Result<Self> {
        let record = template.record()?;
        let tag = defs::encode(root()?, TagKey::new(EFFE, path), &record, Region::Metadata)
            .map_err(|e| Refused(format!("the new effect does not write: {e}")))?;
        Self::open(tag)
    }

    /// The tag's name.
    pub fn key(&self) -> &TagKey {
        &self.original.key
    }

    /// The decoded tag as it stands.
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// Every field that differs from the tag as opened, by the path
    /// `tag.set` takes.
    pub fn changes(&self) -> Vec<Change> {
        root().map_or_else(
            |_| Vec::new(),
            |def| defs::diff(def, &self.before, &self.record),
        )
    }

    /// The tag to save. With nothing changed, or everything undone, it is
    /// the tag that was opened, byte for byte.
    pub fn write(&self) -> Result<LooseTag> {
        let def = root()?;
        let Body::Tree(tree) = &self.original.body else {
            return refuse("an alias has no bytes of its own");
        };
        if defs::diff(def, &self.before, &self.record).is_empty() {
            return Ok(self.original.clone());
        }
        defs::encode_as(
            def,
            self.original.key.clone(),
            &self.record,
            tree.region,
            tree.format,
        )
        .map_err(|e| Refused(format!("this effect does not write: {e}")))
    }

    // ------------------------------------------------------------- changing

    /// Makes one edit, one undo step, and says where the items it was about
    /// are now. A refused one changes nothing.
    pub fn apply(&mut self, edit: &Edit) -> Result<Vec<ItemId>> {
        self.step(None, |r| edit::apply(r, edit))
    }

    /// Makes one edit of a drag. Each edit of the same `run` starts from the
    /// effect as it was when the run began, and replaces the one before it:
    /// send the whole move every time, with the items' names from the
    /// start. The run is one undo step.
    pub fn apply_run(&mut self, edit: &Edit, run: u64) -> Result<Vec<ItemId>> {
        self.step(Some(run), |r| edit::apply(r, edit))
    }

    /// Copies items with their curves, for pasting here or in another
    /// effect.
    pub fn copy(&self, items: &[ItemId]) -> Result<Clip> {
        clip::copy(&self.record, items)
    }

    /// Pastes a clip, its first items at `at`, one undo step.
    pub fn paste(&mut self, clip: &Clip, at: Place) -> Result<Vec<ItemId>> {
        self.step(None, |r| edit::apply_clip(r, clip, at))
    }

    /// Adds everything a template has, starting at `at`.
    pub fn paste_template(&mut self, template: Template, at: Place) -> Result<Vec<ItemId>> {
        let clip = template.clip()?;
        self.paste(&clip, at)
    }

    fn step(
        &mut self,
        run: Option<u64>,
        change: impl FnOnce(&mut Record) -> Result<Vec<ItemId>>,
    ) -> Result<Vec<ItemId>> {
        let def = root()?;
        let going = self.run.take().filter(|r| run == Some(r.0));
        let from = going.as_ref().map_or(&self.record, |r| &r.1);
        let mut next = from.clone();
        let items = match change(&mut next) {
            Ok(items) => items,
            Err(e) => {
                // The drag goes on from the last edit that worked.
                self.run = going;
                return Err(e);
            }
        };
        let still = defs::diff(def, from, &next).is_empty();
        match (going, run) {
            // The drag is back where it began.
            (Some(_), _) if still => {
                self.undo.take_back(&mut self.record);
            }
            (Some(going), _) => {
                self.record = next;
                self.run = Some(going);
            }
            (None, _) if still => {}
            (None, run) => {
                let before = std::mem::replace(&mut self.record, next);
                self.run = run.map(|run| (run, before.clone()));
                self.undo.record(before);
            }
        }
        Ok(items)
    }

    /// Ends a drag: the next edit is a step of its own.
    pub fn end_run(&mut self) {
        self.run = None;
    }

    pub fn undo(&mut self) -> bool {
        self.run = None;
        self.undo.undo(&mut self.record)
    }

    pub fn redo(&mut self) -> bool {
        self.run = None;
        self.undo.redo(&mut self.record)
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    // -------------------------------------------------------------- reading

    /// The effect laid out in time. `lasts` says how many seconds a tag an
    /// item names goes on by itself, such as a sound's length or a light's
    /// life, when the owner knows.
    pub fn timeline(&self, lasts: &dyn Fn(&Reference) -> Option<f64>) -> Result<Timeline> {
        view::timeline(&self.record, lasts)
    }

    /// One emitter of a particle system, with its curves.
    pub fn emitter(&self, item: ItemId, index: usize) -> Result<EmitterView> {
        view::emitter_view(&self.record, item, index)
    }

    /// One curve.
    pub fn curve(&self, id: CurveId) -> Result<CurveView> {
        view::curve_view(self.owner(id)?, id)
    }

    /// One curve as the game stores it.
    pub fn function(&self, id: CurveId) -> Result<Function> {
        view::function(self.owner(id)?, id.curve)
    }

    /// The game's own values along a curve, at `count` places from 2 to
    /// 1024: for a line behind its keys, a small picture of it, or a strip
    /// of its colours.
    pub fn line(&self, id: CurveId, count: usize) -> Result<Line> {
        Ok(curve::line(&self.function(id)?, id.curve.carries(), count))
    }

    fn owner(&self, id: CurveId) -> Result<&Record> {
        id.check()?;
        match id.emitter {
            Some(i) => emitter(&self.record, id.item, i),
            None => item(&self.record, id.item),
        }
    }

    /// An item's plain fields.
    pub fn fields(&self, id: ItemId) -> Result<Vec<Field>> {
        Ok(fields::of_item(id.list, item(&self.record, id)?))
    }

    /// What kind an item is.
    pub fn kind(&self, id: ItemId) -> Result<Kind> {
        Kind::of(id.list, item(&self.record, id)?)
    }

    /// The effect's own plain fields.
    pub fn effect_fields(&self) -> Vec<Field> {
        fields::of_effect(&self.record)
    }

    /// What keeps the effect, or a piece of it, from playing.
    pub fn notes(&self) -> Result<Vec<Note>> {
        view::notes(&self.record)
    }

    /// Every tag the effect names, once each, for whoever plays it to have
    /// loaded.
    pub fn needs(&self) -> Result<Vec<TagKey>> {
        let mut out: Vec<TagKey> = Vec::new();
        let mut take = |v: Option<&Val>| {
            if let Some(Val::Ref {
                target: Target::Key(k),
                ..
            }) = v
                && !out.contains(k)
            {
                out.push(k.clone());
            }
        };
        take(self.record.get("looping_sound"));
        for event in fields::block(&self.record, "events")? {
            for list in List::ALL {
                for r in fields::block(event, list.field())? {
                    take(list.reference().and_then(|f| r.get(f)));
                    if list == List::Particles {
                        for e in fields::block(r, "emitters")? {
                            take(e.get("movement"));
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

fn root() -> Result<&'static StructDef> {
    definition("")
}
