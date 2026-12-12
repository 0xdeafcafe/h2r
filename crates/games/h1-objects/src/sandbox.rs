//! The objects a converted multiplayer map's spawns name, converted with
//! [`Converter`], for `h1_convert::convert::halo1::prepare_halo1`.
//!
//! ```ignore
//! let base = Base::read(&mut base_map)?;
//! let mut objects = Objects::new(&h1, &base);
//! let p = h1_convert::convert::halo1::prepare_halo1(&h1, sha, &mut base_map, &mut objects)?;
//! ```

use h1_convert::convert::halo1::{Halo1Objects, HudTag, ObjectTags};
use h1_map::{Group, H1Map};

use crate::base::Base;
use crate::convert::{Converter, Tree, local};

/// Converts Halo 1 objects on demand, keeping every tag they need.
pub struct Objects<'a> {
    conv: Converter<'a>,
    for_store: bool,
}

impl<'a> Objects<'a> {
    /// Objects of `h1`, built on `base`'s templates (the base map the
    /// converted map is made from).
    pub fn new(h1: &'a H1Map, base: &'a Base) -> Self {
        Self {
            conv: Converter::new(h1, base),
            for_store: false,
        }
    }

    /// The store resolves audio by key and applies the selected sandbox's
    /// damage table when the scenario is built.
    pub fn for_store(h1: &'a H1Map, base: &'a Base) -> Self {
        Self { for_store: true, ..Self::new(h1, base) }
    }

    /// What has been converted so far ([`Halo1Objects::take`] hands it
    /// over and leaves it empty): the role audit reads the tags and their
    /// role values from it (`tests/role_audit_disc.rs`).
    pub fn tree(&self) -> &Tree {
        &self.conv.tree
    }
}

impl Halo1Objects for Objects<'_> {
    fn object(&mut self, group: [u8; 4], name: &str) -> Result<usize, String> {
        let tag = self
            .conv
            .h1
            .find(Group::new(&group), name)
            .ok_or_else(|| format!("no {} {name}", String::from_utf8_lossy(&group)))?;
        let id = self.conv.object(tag).map_err(|e| e.to_string())?;
        // A tree tag's placeholder datum holds its index.
        if id.0 & 0xffff_0000 != local(0).0 {
            return Err(format!("{name}: not a converted tag"));
        }
        Ok((id.0 & 0xffff) as usize)
    }

    fn fixture(
        &mut self,
        tag: &h1_map::Tag,
        lighting: Option<h1_convert::fixture::Lighting>,
    ) -> Result<usize, String> {
        let id = self
            .conv
            .fixture(tag, lighting)
            .map_err(|e| e.to_string())?;
        crate::convert::local_index(id)
            .ok_or_else(|| format!("{}: fixture is not rebuilt", tag.name))
    }

    fn first_person_arms(&mut self, id: h1_map::TagId) -> Result<usize, String> {
        let got = self.conv.first_person_arms(id).map_err(|e| e.to_string())?;
        if got.0 & 0xffff_0000 != local(0).0 {
            return Err("first-person arms: not a converted tag".into());
        }
        Ok((got.0 & 0xffff) as usize)
    }

    fn collision(
        &mut self,
        group: [u8; 4],
        name: &str,
    ) -> Result<Vec<tags::collision::Bsp>, String> {
        let h1 = self.conv.h1;
        let tag = h1
            .find(Group::new(&group), name)
            .ok_or_else(|| format!("no {} {name}", String::from_utf8_lossy(&group)))?;
        let bytes = h1.tag_data(tag).map_err(|e| e.to_string())?;
        let obj = crate::h1::Object::read(h1, bytes).map_err(|e| e.to_string())?;
        crate::coll::object_bsps(h1, &obj, &self.conv.base.materials).map_err(|e| e.to_string())
    }

    fn bounding_sphere(&mut self, group: [u8; 4], name: &str) -> Result<([f32; 3], f32), String> {
        let h1 = self.conv.h1;
        let tag = h1
            .find(Group::new(&group), name)
            .ok_or_else(|| format!("no {} {name}", String::from_utf8_lossy(&group)))?;
        let bytes = h1.tag_data(tag).map_err(|e| e.to_string())?;
        let obj = crate::h1::Object::read(h1, bytes).map_err(|e| e.to_string())?;
        crate::coll::bounding_sphere(h1, &obj).map_err(|e| e.to_string())
    }

    fn take(&mut self) -> ObjectTags {
        let tree = std::mem::take(&mut self.conv.tree);
        let notes = tree
            .reports
            .iter()
            .map(|r| {
                format!(
                    "{} {} on {} ({} values from Halo 1, {} template references kept)",
                    r.group,
                    r.source,
                    r.template,
                    r.tuning.len(),
                    r.stopgaps.len()
                )
            })
            .collect();
        let (tags, sounds, loops) = (tree.tags, tree.sounds, tree.loops);
        let for_store = self.for_store;
        let player_damage_scales = if for_store {
            Default::default()
        } else {
            tree.player_damage_scales
        };
        let tag = |id: map::TagId| match crate::convert::local_index(id) {
            Some(k) => HudTag::Added(k),
            None => HudTag::Base(id),
        };
        let hud_swaps = tree
            .hud_swaps
            .iter()
            .map(|s| [tag(s.owner), tag(s.halo1), tag(s.halo2)])
            .collect();
        ObjectTags {
            hud_swaps,
            hud_sensor: tree.hud_sensor,
            count: tags.len(),
            // The tags first, at the datums the placements name; the
            // sounds they play once the collections are in after them.
            install: Box::new(move |set| {
                Tree {
                    tags: tags.clone(),
                    model_shader_error: tree.model_shader_error.clone(),
                    player_damage_scales: player_damage_scales.clone(),
                    ..Tree::default()
                }
                .install_tags(set)
                .map_err(|e| e.to_string())
            }),
            after: Box::new(move |set, ids| {
                let mut audio = Tree {
                    sounds: sounds.clone(),
                    loops: loops.clone(),
                    ..Tree::default()
                };
                if for_store {
                    audio.install_audio_keys(set, ids)
                } else {
                    audio.install_audio_for(set, ids)
                }
                .map_err(|e| e.to_string())
            }),
            notes,
        }
    }
}
