//! An effect's edits on the tags the Tags tool shows
//! (docs/tools/effect-edit/effect-documents.md): the open map's `effe` as
//! an [`effect_edit::EffectTag`], through `app::tag_record`, so a batch is
//! one undo step and saves as any field edit does.

use effect_edit::{
    Carries, Clip, EFFE, Edit, EffectTag, ItemId, Place, Reference, Shape, Template,
};
use map::TagId;
use serde_json::{Value, json};
use tags::defs::{self, Defs, Record, StructDef, Val};
use tags::effects::function::Function;
use tags::repo::{Body, LooseTag};

use super::tag_record::{State, batch_label, loose_in};
use super::{App, fx, tag_api};

/// What a paste puts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paste {
    /// What [`App::copy_effect_items`] took.
    Copied,
    Template(Template),
}

/// What the Effect screen does to an effect, or to a particle's own curves.
#[derive(Clone, Debug, PartialEq)]
pub enum EffectAction {
    /// Changes to an effect, one undo step; `run` names a drag.
    Edit {
        tag: TagId,
        edits: Vec<Edit>,
        run: Option<u64>,
    },
    Copy {
        tag: TagId,
        items: Vec<ItemId>,
    },
    Paste {
        tag: TagId,
        what: Paste,
        at: Place,
    },
    /// A copy of items beside them, at the same times.
    Duplicate {
        tag: TagId,
        items: Vec<ItemId>,
    },
    /// Everything in it comes from a template.
    Start {
        tag: TagId,
        template: Template,
    },
    /// Everything in it comes from another effect of the map.
    StartFrom {
        tag: TagId,
        from: TagId,
    },
    /// One of a particle's own curves ([`OWN_CURVES`]).
    Curve {
        tag: TagId,
        field: &'static str,
        shape: Shape,
        run: Option<u64>,
    },
    /// One of them put back to the bytes it had.
    CurveBack {
        tag: TagId,
        field: &'static str,
        bytes: Vec<u8>,
    },
    /// Plays it once in the connected game, at a point facing `forward`.
    #[cfg(feature = "native")]
    Fire {
        tag: TagId,
        at: [f32; 3],
        forward: [f32; 3],
    },
}

/// The curves a particle tag (`prt3`) has of its own, over its life: the
/// field in its definition, and where that is.
pub const OWN_CURVES: [(&str, u32); 5] = [
    ("color", 0x1c),
    ("alpha", 0x2c),
    ("size", 0x3c),
    ("rotation", 0x4c),
    ("frame", 0x5c),
];

/// What a particle's own curve `field` gives.
pub fn own_carries(field: &str) -> Carries {
    if field == "color" {
        Carries::Colour
    } else {
        Carries::Number
    }
}

/// The bytes of the function `field` of a decoded particle.
fn own_function<'a>(particle: &'a mut Record, field: &str) -> Result<&'a mut Vec<u8>, String> {
    match particle.get_mut(field) {
        Some(Val::Struct(property)) => match property.get_mut("function") {
            Some(Val::Data(bytes)) => Ok(bytes),
            _ => Err(format!("the curve `{field}` has no bytes")),
        },
        _ => Err(format!("the particle has no curve `{field}`")),
    }
}

/// `loose` through its definition.
fn decoded(loose: &LooseTag) -> Result<(&'static StructDef, Record), String> {
    let def = Defs::builtin()
        .group(loose.key.group)
        .ok_or("no layout for this group")?;
    let record = defs::decode(def, loose).map_err(|e| e.to_string())?;
    Ok((def, record))
}

/// `loose` with the function of its curve `field` written from `shape`.
fn with_curve(loose: &LooseTag, field: &str, shape: &Shape) -> Result<LooseTag, String> {
    let Body::Tree(tree) = &loose.body else {
        return Err("its bytes are part of another tag, so change that one instead".into());
    };
    let (def, mut record) = decoded(loose)?;
    let bytes = own_function(&mut record, field)?;
    let was = Function::parse(bytes).map_err(|e| e.to_string())?;
    let written = effect_edit::fit(shape, &was, own_carries(field)).map_err(|e| e.to_string())?;
    *bytes = written.function.to_bytes();
    defs::encode_as(def, loose.key.clone(), &record, tree.region, tree.format)
        .map_err(|e| e.to_string())
}

impl App {
    fn is_effect(&self, tag: TagId) -> Result<(), String> {
        let t = self.shown_tags().tag(tag).ok_or("no such tag")?;
        if t.group == EFFE {
            Ok(())
        } else {
            Err(format!(
                "{} is not an effect (effe)",
                self.shown_tags().tag_label(tag.0)
            ))
        }
    }

    /// The effect `tag` with its unsaved edits.
    pub(crate) fn effect(&self, tag: TagId) -> Result<EffectTag, String> {
        self.is_effect(tag)?;
        EffectTag::open(self.loose_tag(tag)?).map_err(|e| e.to_string())
    }

    /// The tag `tag` before what it is now, the last state first: as it is
    /// saved when it has unsaved edits, and as the disc has it when a
    /// package changes it.
    fn loose_before(&self, tag: TagId) -> Vec<LooseTag> {
        let doc = self.shown_tags();
        let states = [
            (State::Saved, doc.is_changed(tag)),
            (State::Disc, doc.is_edited(tag)),
        ];
        let there = states.into_iter().filter(|(_, differs)| *differs);
        there
            .filter_map(|(state, _)| loose_in(doc, tag, state).ok())
            .collect()
    }

    /// The effect `tag` in each state before what it is now, the last first.
    pub(crate) fn effect_before(&self, tag: TagId) -> Vec<EffectTag> {
        let before = self.loose_before(tag).into_iter();
        before.filter_map(|t| EffectTag::open(t).ok()).collect()
    }

    /// The own curves of the particle `tag` in each state before what it is
    /// now, the last first: each by its field in [`OWN_CURVES`].
    pub(crate) fn own_curves_before(&self, tag: TagId) -> Vec<Vec<(&'static str, Function)>> {
        let curves = |loose: LooseTag| {
            let (_, mut record) = decoded(&loose).ok()?;
            let read = |(field, _): &(&'static str, u32)| {
                let f = Function::parse(own_function(&mut record, field).ok()?).ok()?;
                Some((*field, f))
            };
            Some(OWN_CURVES.iter().filter_map(read).collect())
        };
        self.loose_before(tag)
            .into_iter()
            .filter_map(curves)
            .collect()
    }

    /// How long a tag an effect names goes on by itself, in seconds, when
    /// the map says: a sound's longest take or a decal's life and fading.
    pub(crate) fn effect_lasts(&self, of: &Reference) -> Option<f64> {
        let doc = self.shown_tags();
        let id = tag_api::find_tag(doc, &format!("{}:{}", of.group, of.path))?;
        let tag = doc.tag(id)?;
        if tag.group.0 == *b"snd!" {
            use tags::sound::SoundHeader;
            let size = SoundHeader::SIZE as u32;
            let bytes = doc.read(id, tag.address, size.min(tag.size))?;
            let ms = SoundHeader::decode(&bytes).ok()?.max_play_time;
            return (ms != 0).then(|| f64::from(ms) / 1000.0);
        }
        match fx::read(doc, id).ok()? {
            fx::Read::Decal(d) => {
                let middle = |[a, b]: [f32; 2]| f64::from(a + b) / 2.0;
                Some((middle(d.lifetime) + middle(d.decay)).max(0.0))
            }
            _ => None,
        }
    }

    /// Every tag the effect names, and whether this map has it.
    pub(crate) fn effect_needs(&self, effect: &EffectTag) -> Result<Vec<Value>, String> {
        let needs = effect.needs().map_err(|e| e.to_string())?;
        let doc = self.shown_tags();
        let row = |k: &tags::repo::TagKey| {
            let name = format!("{}:{}", tags::defs::fourcc_text(k.group), k.path);
            let here = tag_api::find_tag(doc, &name).is_some();
            json!({"tag": name, "here": here})
        };
        Ok(needs.iter().map(row).collect())
    }

    /// Runs `edits` on the effect `tag` as one undo step, all or none.
    /// `run` names a drag. Answers where the last edit's items are.
    pub(crate) fn edit_effect(
        &mut self,
        tag: TagId,
        edits: &[Edit],
        run: Option<u64>,
    ) -> Result<Vec<ItemId>, String> {
        self.is_effect(tag)?;
        let labels: Vec<String> = edits.iter().map(Edit::label).collect();
        let label = batch_label(&labels, "effect edits")?;
        self.edit_loose(tag, label, run, |loose| {
            let mut effect = EffectTag::open(loose).map_err(|e| e.to_string())?;
            let mut items = Vec::new();
            for (i, edit) in edits.iter().enumerate() {
                items = effect.apply(edit).map_err(|e| format!("edit {i}: {e}"))?;
            }
            Ok((effect.write().map_err(|e| e.to_string())?, items))
        })
    }

    /// Copies items of the effect `tag`, with their curves, for
    /// [`Self::paste_effect`] here or in another effect: how many.
    pub(crate) fn copy_effect_items(
        &mut self,
        tag: TagId,
        items: &[ItemId],
    ) -> Result<usize, String> {
        let clip = self.effect(tag)?.copy(items).map_err(|e| e.to_string())?;
        if clip.is_empty() {
            return Err("no item was given".into());
        }
        let count = clip.len();
        self.effect_clip = Some(clip);
        Ok(count)
    }

    /// Pastes into the effect `tag` at `at`, one undo step. Answers where
    /// the new items are.
    pub(crate) fn paste_effect(
        &mut self,
        tag: TagId,
        what: Paste,
        at: Place,
    ) -> Result<Vec<ItemId>, String> {
        self.is_effect(tag)?;
        let copied: Option<Clip> = self.effect_clip.clone();
        let label = match what {
            Paste::Copied => "paste into an effect".to_owned(),
            Paste::Template(t) => format!("paste {}", t.label().to_lowercase()),
        };
        self.edit_loose(tag, label, None, |loose| {
            let mut effect = EffectTag::open(loose).map_err(|e| e.to_string())?;
            let items = match what {
                Paste::Copied => {
                    let clip = copied.ok_or("nothing is copied: copy items of an effect first")?;
                    effect.paste(&clip, at)
                }
                Paste::Template(t) => effect.paste_template(t, at),
            }
            .map_err(|e| e.to_string())?;
            Ok((effect.write().map_err(|e| e.to_string())?, items))
        })
    }

    /// Runs one of the Effect screen's commands. A refusal is an error in
    /// the log, in a sentence.
    pub(super) fn run_effect(&mut self, action: EffectAction) {
        let (tag, made) = match action {
            EffectAction::Edit { tag, edits, run } => (tag, self.edit_effect(tag, &edits, run)),
            EffectAction::Copy { tag, items } => {
                (tag, self.copy_effect_items(tag, &items).map(|_| Vec::new()))
            }
            EffectAction::Paste { tag, what, at } => (tag, self.paste_effect(tag, what, at)),
            EffectAction::Duplicate { tag, items } => (tag, self.duplicate_effect(tag, &items)),
            EffectAction::Start { tag, template } => {
                (tag, self.start_effect(tag, template).map(|()| Vec::new()))
            }
            EffectAction::StartFrom { tag, from } => {
                (tag, self.start_effect_from(tag, from).map(|()| Vec::new()))
            }
            EffectAction::Curve {
                tag,
                field,
                shape,
                run,
            } => (
                tag,
                self.edit_own_curve(tag, field, &shape, run)
                    .map(|()| Vec::new()),
            ),
            #[cfg(feature = "native")]
            EffectAction::Fire { tag, at, forward } => (
                tag,
                crate::api::effect::fire_on(self, tag, at, Some(forward))
                    .map(|_| Vec::new())
                    .map_err(|e| format!("Effect not played: {}", e.message)),
            ),
            EffectAction::CurveBack { tag, field, bytes } => (
                tag,
                self.put_own_curve_back(tag, field, bytes)
                    .map(|()| Vec::new()),
            ),
        };
        match made {
            Ok(items) if !items.is_empty() => self.effect_made = Some((tag, items)),
            Ok(_) => {}
            Err(why) => self.error(why),
        }
    }

    /// Writes the particle `tag`'s own curve `field`, one undo step or one
    /// drag's.
    pub(crate) fn edit_own_curve(
        &mut self,
        tag: TagId,
        field: &str,
        shape: &Shape,
        run: Option<u64>,
    ) -> Result<(), String> {
        let label = format!("change the particle's {field}");
        self.edit_loose(tag, label, run, |loose| {
            Ok((with_curve(&loose, field, shape)?, ()))
        })
    }

    /// Writes `bytes` over the particle `tag`'s own curve `field`, one undo
    /// step.
    fn put_own_curve_back(
        &mut self,
        tag: TagId,
        field: &str,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        let label = format!("put the particle's {field} back");
        self.edit_loose(tag, label, None, |loose| {
            let (def, mut record) = decoded(&loose)?;
            let Body::Tree(tree) = &loose.body else {
                return Err("its bytes are part of another tag, so change that one instead".into());
            };
            *own_function(&mut record, field)? = bytes;
            let new = defs::encode_as(def, loose.key.clone(), &record, tree.region, tree.format);
            Ok((new.map_err(|e| e.to_string())?, ()))
        })
    }

    /// Copies items of the effect `tag` beside themselves, one undo step,
    /// and leaves what was copied last as it is.
    pub(crate) fn duplicate_effect(
        &mut self,
        tag: TagId,
        items: &[ItemId],
    ) -> Result<Vec<ItemId>, String> {
        let effect = self.effect(tag)?;
        let clip = effect.copy(items).map_err(|e| e.to_string())?;
        let line = effect
            .timeline(&|r| self.effect_lasts(r))
            .map_err(|e| e.to_string())?;
        let first = line
            .items
            .iter()
            .filter(|i| items.contains(&i.id))
            .map(|i| i.start)
            .min_by(f64::total_cmp)
            .ok_or("no item was given")?;
        self.edit_loose(tag, "duplicate".to_owned(), None, |loose| {
            let mut effect = EffectTag::open(loose).map_err(|e| e.to_string())?;
            let items = effect
                .paste(&clip, Place::Time(first))
                .map_err(|e| e.to_string())?;
            Ok((effect.write().map_err(|e| e.to_string())?, items))
        })
    }

    /// Makes the effect `tag` over from the effect `from` of the same map.
    pub(crate) fn start_effect_from(&mut self, tag: TagId, from: TagId) -> Result<(), String> {
        self.is_effect(tag)?;
        self.is_effect(from)?;
        let body = self.loose_tag(from)?.body;
        if matches!(body, Body::Alias { .. }) {
            return Err("that effect's bytes are part of another one: start from that".into());
        }
        self.edit_loose(
            tag,
            "start again from another effect".to_owned(),
            None,
            |loose| {
                Ok((
                    LooseTag {
                        key: loose.key,
                        body,
                    },
                    (),
                ))
            },
        )
    }

    /// Makes the effect `tag` over from a template: everything in it goes.
    pub(crate) fn start_effect(&mut self, tag: TagId, template: Template) -> Result<(), String> {
        self.is_effect(tag)?;
        let label = format!("start again from {}", template.label().to_lowercase());
        self.edit_loose(tag, label, None, |loose| {
            let new = EffectTag::new(loose.key.path, template).map_err(|e| e.to_string())?;
            Ok((new.write().map_err(|e| e.to_string())?, ()))
        })
    }
}
