//! An effect's edits on the tags the Tags tool shows
//! (docs/tools/effect-edit/effect-documents.md): the open map's `effe` as
//! an [`effect_edit::EffectTag`], through `app::tag_record`, so a batch is
//! one undo step and saves as any field edit does.

use effect_edit::{Clip, EFFE, Edit, EffectTag, ItemId, Place, Reference, Template};
use map::TagId;
use serde_json::{Value, json};

use super::{App, fx, tag_api};

/// What a paste puts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Paste {
    /// What [`App::copy_effect_items`] took.
    Copied,
    Template(Template),
}

/// One edit's words, or how many there are.
pub(super) fn batch_label(labels: &[String], many: &str) -> Result<String, String> {
    match labels {
        [] => Err("no edit was given".into()),
        [one] => Ok(one.clone()),
        many_of => Ok(format!("{} {many}", many_of.len())),
    }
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

    /// How long a tag an effect names goes on by itself, in seconds, when
    /// the map says: a decal's life and its fading.
    pub(crate) fn effect_lasts(&self, of: &Reference) -> Option<f64> {
        let doc = self.shown_tags();
        let id = tag_api::find_tag(doc, &format!("{}:{}", of.group, of.path))?;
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
