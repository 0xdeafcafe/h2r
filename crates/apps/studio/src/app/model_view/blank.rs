//! A thing that has no model yet (docs/apps/studio/design/model.md,
//! "States"): what it still lacks ([`App::model_needs`]), and starting it
//! from the model of another ([`App::start_model`]).
use map::{FourCC, TagId};
use serde_json::json;

use super::drives::same_list;
use super::{Setup, named, set};
#[cfg(feature = "native")]
use crate::app::forge_mode::HIDDEN;
use crate::app::tag_doc::{BlockOp, TagDoc};
use crate::app::tag_structure::Op;
use crate::app::{App, edit_lines, tag_api, tag_structure};
use crate::fields::reference::datum;

/// Shared with make.kinds. The test provider emits fixture bytes, never a playable model.
pub(crate) const NO_MODEL_MAKER: &str = "No model generator is available";

/// What a thing is made of, in the order it is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Shape,
    Shots,
    Moves,
    Clips,
    Seats,
}

impl What {
    /// The field of the model that names it, and the tags it takes.
    pub(crate) fn field(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::Shape => ("render_model", "mode"),
            Self::Shots => ("collision_model", "coll"),
            Self::Moves => ("physics_model", "phmo"),
            Self::Clips => ("animation", "jmad"),
            Self::Seats => return None,
        })
    }

    /// The word the API has for it.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Shape => "shape",
            Self::Shots => "shots",
            Self::Moves => "moves",
            Self::Clips => "clips",
            Self::Seats => "seats",
        }
    }
}

/// One thing it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Need {
    pub what: What,
    /// The tag it has for it, or how many seats; none while it lacks it.
    pub has: Option<String>,
}

/// What a thing of `group` is not whole without.
fn wants(group: FourCC) -> &'static [What] {
    use What::{Clips, Moves, Seats, Shape, Shots};
    match &group.0 {
        b"vehi" => &[Shape, Shots, Moves, Clips, Seats],
        b"bipd" => &[Shape, Shots, Moves, Clips],
        b"weap" | b"eqip" | b"bloc" | b"mach" => &[Shape, Shots, Moves],
        _ => &[Shape, Shots],
    }
}

/// The tag the reference at `path` of `tag` names: `Some(None)` for none,
/// `None` when that can't be told from the document.
pub(super) fn reference(doc: &TagDoc, tag: TagId, path: &str) -> Option<Option<TagId>> {
    let (at, _, f) = tag_api::resolve(doc, tag, path).ok()?;
    let bytes = doc.read(tag, at + f.offset, f.kind.width())?;
    match TagId(datum(&f.kind, &bytes)?) {
        TagId::NULL | TagId(0) => Some(None),
        id => doc.tag(id).map(|_| Some(id)),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// `tag`'s model: itself, or the one it names.
    pub(crate) fn model_of(&self, tag: TagId) -> Option<TagId> {
        let doc = self.shown_tags();
        match &doc.tag(tag)?.group.0 {
            b"hlmt" => Some(tag),
            b"mode" => None,
            _ => named(doc, tag, "model"),
        }
    }

    /// Whether `tag` is a thing with nothing to draw yet: it names no model,
    /// or its model names no render model.
    pub(crate) fn nothing_to_draw(&self, tag: TagId) -> bool {
        let doc = self.shown_tags();
        let Some(group) = doc.tag(tag).map(|t| t.group) else { return false };
        let model = match &group.0 {
            b"mode" => return false,
            b"hlmt" => Some(Some(tag)),
            _ => reference(doc, tag, "model"),
        };
        match model {
            None => false,
            Some(None) => true,
            Some(Some(hlmt)) => reference(doc, hlmt, "render_model") == Some(None),
        }
    }

    /// Whether `tag` is a thing a package adds that is not whole.
    pub(crate) fn lacks_of_its_own(&self, tag: TagId) -> bool {
        self.shown_tags().copied(tag).is_some() && self.model_needs(tag).iter().any(|n| n.has.is_none())
    }

    /// Why `setup`'s model takes no look more.
    pub(crate) fn no_room_for_a_look(&self, setup: &Setup) -> Option<String> {
        let (doc, hlmt) = (self.shown_tags(), setup.target.hlmt?);
        let list = tag_structure::list(doc, hlmt, "variants").ok()?;
        let op = match setup.variant {
            Some(from) if list.count > 0 => BlockOp::Duplicate(from as u32),
            _ => BlockOp::Add,
        };
        let why = tag_structure::refusal(doc, hlmt, &list, &Op::Block(op))?;
        Some(format!("There is no room for another look: {why}"))
    }

    /// What `tag` needs to be whole, and what of it it has.
    pub(crate) fn model_needs(&self, tag: TagId) -> Vec<Need> {
        let doc = self.shown_tags();
        let Some(group) = doc.tag(tag).map(|t| t.group) else { return Vec::new() };
        let hlmt = self.model_of(tag);
        let has = |what: What| match what.field() {
            Some((path, _)) => named(doc, hlmt?, path).and_then(|id| edit_lines::tag_ref(doc, id)),
            None => tag_structure::list(doc, tag, "seats").ok().filter(|l| l.count > 0).map(|l| l.count.to_string()),
        };
        wants(group).iter().map(|what| Need { what: *what, has: has(*what) }).collect()
    }

    /// The thing `tag` was made from, where it still has `need` as that
    /// does: the same tag, or the same seats. A vehicle with nothing to move
    /// by yet has how another drives.
    pub(crate) fn need_from(&self, tag: TagId, need: &Need) -> Option<TagId> {
        let doc = self.shown_tags();
        let from = doc.copied(tag).map(|c| c.like).filter(|id| *id != tag && doc.tag(*id).is_some());
        let Some((path, _)) = need.what.field() else {
            let from = from.filter(|_| need.has.is_some())?;
            return same_list(doc, tag, from, "seats").then_some(from);
        };
        if need.has.is_none() {
            return (need.what == What::Moves).then(|| self.drives_like(tag)).flatten();
        }
        let of = |id: TagId| named(doc, self.model_of(id)?, path);
        // A copied model names the same tags, or copies of them.
        from.filter(|from| of(tag).zip(of(*from)).is_some_and(|(mine, theirs)| mine == theirs || doc.root_like(mine) == theirs))
    }

    /// Why nothing of a model can be changed: it is not the open level's, or
    /// Forge mode is on (`app::forge_mode`).
    pub(crate) fn model_locked(&self) -> Option<String> {
        #[cfg(feature = "native")]
        if self.forge_mode.on {
            return Some(format!("Forge mode: {}", HIDDEN[2].1));
        }
        self.browsing().is_some().then(|| "It is in a map that is only being looked at. Open that map to change it".into())
    }

    /// Has `tag`'s model take the tag `from` (`coll:<path>`) for `what`. One
    /// step of Undo.
    pub(crate) fn fill_need(&mut self, tag: TagId, what: What, from: &str) -> Result<(), String> {
        if let Some(why) = self.model_locked() {
            return Err(why);
        }
        let model = self.model_of(tag).ok_or("It has no model yet")?;
        let (path, _) = what.field().ok_or("That is not a tag of its model")?;
        self.tag_step(format!("{} from {from}", what.word()), |app| set(app, model, path, json!(from)))
    }

    /// Why `tag` can't start from another thing's model.
    pub(crate) fn no_model_start(&self, tag: TagId) -> Option<String> {
        if let Some(why) = self.model_locked() {
            return Some(why);
        }
        let doc = self.shown_tags();
        if doc.tag(tag).is_none_or(|t| matches!(&t.group.0, b"hlmt" | b"mode")) {
            return Some("Open the vehicle, weapon or character that wears it, and start that from one".into());
        }
        tag_api::resolve(doc, tag, "model").is_err().then(|| "It takes no model".into())
    }

    /// Give `tag` the model of `from`, an object or a model. A thing the
    /// package adds gets a copy of it, with the looks and the damage; one of
    /// the level's own names that model, as the map file can't name a copy,
    /// and so does one that starts from a model brought in from a file.
    /// It starts with the look `from` does. One step of Undo. The model it
    /// has then, and whether that is a copy.
    pub(crate) fn start_model(&mut self, tag: TagId, from: TagId) -> Result<(TagId, bool), String> {
        if let Some(why) = self.no_model_start(tag) {
            return Err(why);
        }
        let doc = &self.tags;
        let model = self.model_of(from).filter(|h| *h != tag).ok_or("That has no model to start from")?;
        if named(doc, model, "render_model").is_none() {
            return Err("That has nothing to draw either".into());
        }
        let name = |id: TagId| doc.tag(id).map(|t| t.name.rsplit('\\').next().unwrap_or(&t.name).to_owned()).unwrap_or_default();
        let (mine, theirs) = (name(tag), name(from));
        let look = tag_api::read_tag(doc, from).ok().and_then(|t| t["fields"]["default_variant"].as_str().map(str::to_owned)).unwrap_or_default();
        let copies = doc.copied(tag).is_some() && doc.brought_as(model).is_none();
        let starts = tag_api::resolve(doc, tag, "default_variant").is_ok();
        let mut has = model;
        self.tag_step(format!("{mine} starts from {theirs}"), |app| {
            if copies {
                has = app.copy_as_it_stands(model, &super::own_health::end_of(&mine))?;
            }
            let path = edit_lines::tag_ref(&app.tags, has).ok_or("the model has no name")?;
            set(app, tag, "model", json!(path))?;
            if starts && !look.is_empty() { set(app, tag, "default_variant", json!(look)) } else { Ok(()) }
        })?;
        Ok((has, copies))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_thing_wants_goes_by_what_it_is() {
        assert_eq!(wants(FourCC(*b"vehi")).last(), Some(&What::Seats));
        assert!(!wants(FourCC(*b"weap")).contains(&What::Clips));
        assert_eq!(wants(FourCC(*b"scen")), [What::Shape, What::Shots]);
        for what in wants(FourCC(*b"vehi")) {
            assert_eq!(what.field().is_none(), *what == What::Seats, "{}", what.word());
        }
    }
}
