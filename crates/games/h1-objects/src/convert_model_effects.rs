use std::collections::HashMap;

use h1_convert::shad::program::force_field::{self, ForceField};
use h1_convert::shad::program::meter::{self, Meter};
use h1_convert::shad::program::model_effects::{self, Plasma};
use h1_convert::shad::{Bound, Library, ONE_ADD_ILLUM, Role, h1_lod_offset, h1_texture_kind};
use h1_map::{Group, Tag, bitmap::ImageKind};
use map::{FourCC, TagId};

use super::{Converter, local};
use crate::{Converted, Error, Result};

impl Converter<'_> {
    pub(super) fn model_effect_shader(
        &mut self,
        library: &Library,
        tag: &Tag,
    ) -> Result<Option<TagId>> {
        let bound = |conv: &mut Self, id| -> Result<Bound> {
            let bitmap = conv
                .bitmap(id)
                .ok_or_else(|| Error::Invalid(format!("unreadable bitmap {id}")))?;
            Ok(Bound {
                id: bitmap,
                scale: [1.0; 2],
                lod_offset: h1_lod_offset(conv.h1, id),
            })
        };
        let root = if let Some(default) = model_effects::chicago_default(self.h1, tag)? {
            let maps = HashMap::from([(Role::Base, bound(self, default)?)]);
            library.build(&ONE_ADD_ILLUM, &maps)?
        } else if let Some(source) = ForceField::read(self.h1, tag)? {
            let image = bound(self, source.bitmap)?;
            let first = self.tree.tags.len();
            let vertex = force_field::vertex_shader()?;
            let pass = force_field::pass(local(first))?;
            let stem = force_field::stem(local(first + 1))?;
            let root = source.instance(local(first + 2), image)?;
            self.tree.push(
                &tag.name,
                Converted {
                    group: FourCC(*b"vrtx"),
                    root: vertex,
                    raw: Vec::new(),
                },
            );
            self.install_model_program(tag, pass, stem);
            root
        } else if tag.group == Group::new(b"spla") {
            let source = Plasma::read(self.h1.tag_data(tag)?)?;
            let [first, second] = source.noise.map(|n| n.bitmap);
            for id in [first, second] {
                if h1_texture_kind(self.h1, id) != Some(ImageKind::D3) {
                    return Err(Error::Invalid(format!("plasma noise {id} is not a volume")));
                }
            }
            let vertex = self
                .base
                .find(b"vrtx", model_effects::PLASMA_VERTEX)
                .ok_or_else(|| Error::NoTemplate(model_effects::PLASMA_VERTEX.into()))?;
            let bitmaps = [bound(self, first)?, bound(self, second)?];
            let pass_id = local(self.tree.tags.len());
            let stem_id = local(self.tree.tags.len() + 1);
            let pass = model_effects::plasma_pass(vertex)?;
            let stem = model_effects::plasma_stem(pass_id)?;
            let root = source.instance(stem_id, bitmaps)?;
            self.install_model_program(tag, pass, stem);
            root
        } else if tag.group == Group::new(b"smet") {
            // A meter's own pass, stem and instance (`program::meter`).
            let source = Meter::read(self.h1.tag_data(tag)?)?;
            let vertex = self
                .base
                .find(b"vrtx", meter::METER_VERTEX)
                .ok_or_else(|| Error::NoTemplate(meter::METER_VERTEX.into()))?;
            let map = bound(self, source.map)?;
            let pass_id = local(self.tree.tags.len());
            let stem_id = local(self.tree.tags.len() + 1);
            let pass = source.pass(vertex)?;
            let stem = meter::meter_stem(pass_id)?;
            let root = source.instance(stem_id, map)?;
            self.install_model_program(tag, pass, stem);
            root
        } else {
            return Ok(None);
        };
        self.cached(
            tag,
            Converted {
                group: FourCC(*b"shad"),
                root,
                raw: Vec::new(),
            },
        )
        .map(Some)
    }

    fn install_model_program(
        &mut self,
        tag: &Tag,
        pass: map::build::Block,
        stem: map::build::Block,
    ) {
        for (group, tree) in [(b"spas", pass), (b"stem", stem)] {
            self.tree.push(
                &tag.name,
                Converted {
                    group: FourCC(*group),
                    root: tree,
                    raw: Vec::new(),
                },
            );
        }
    }
}
