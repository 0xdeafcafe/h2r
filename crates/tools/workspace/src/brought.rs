//! A map with models brought in as mesh files built into it, for an editor
//! to show before a package's build has them
//! (docs/apps/studio/structure-import.md, "In Studio"). It is the `model`
//! builder's work ([`crate::model`]) on one map with nothing else: the same
//! tags, under ids that go by the order the models are given in.
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use asset_compile::Refusal;
use content::patch::Overlay;
use map::build::{TagPayload, TagSet};
use map::{FourCC, Map, TagId};
use structure_import::model::{Plan, Skeleton};

use crate::assets::{Assets, Takes};
use crate::base::Base;
use crate::build::{Shading, Unpin};
use crate::model::{disc_donor, donor_loan, donor_refusal, leaf, planned};
use crate::onto::over;
use crate::unpin::MapUnpin;

/// A mesh file and the path of the model it is.
#[derive(Clone, Copy, Debug)]
pub struct Mesh<'a> {
    pub path: &'a str,
    pub glb: &'a [u8],
}

/// The map with the models in it.
#[derive(Debug)]
pub struct Built {
    /// The set it was laid out from: the tags of the models are blocks in it.
    pub set: TagSet,
    /// Where each raw resource of the set is in the file.
    pub raw: Vec<u32>,
    pub overlay: Overlay,
    /// The tags of each model: group, path and id.
    pub models: Vec<Vec<(FourCC, String, TagId)>>,
    /// Vehicle compilation reports in the same order as the models.
    pub vehicles: Vec<Option<asset_compile::Report>>,
    /// Tags added from disc for the vehicle reports, referenced by the
    /// models and kept by the preview overlay.
    pub loaned: Vec<(FourCC, String, TagId)>,
}

/// The skeleton of the model `tag` (`hlmt:<path>`) of a map, found with
/// `find` and laid out with `tree`.
fn skeleton(
    tag: &str,
    find: impl FnOnce(FourCC, &str) -> Option<TagId>,
    tree: impl FnOnce(TagId) -> Result<map::build::Block, String>,
) -> Result<Skeleton, String> {
    let (group, path) = crate::edit::parse_group_ref(tag)?;
    let id = find(group, &path).ok_or_else(|| format!("its bones are those of {tag}, which this map does not have"))?;
    Skeleton::of(leaf(&path), &tree(id)?).map_err(|e| e.to_string())
}

/// What `mesh` is as a model of the map `base`: its size, and what is
/// changed to make it one.
pub fn plan(base: Base<'_>, mesh: Mesh<'_>) -> Result<Plan, String> {
    let (plan, _, _) = planned(mesh.glb, mesh.path, |tag| {
        let mut map = Map::from_reader(base.reader()).map_err(|e| format!("not a map: {e}"))?;
        let unpin = MapUnpin::new(&mut map)?;
        let find = |group: FourCC, path: &str| map.tags().iter().find(|t| t.group == group && t.name.as_deref() == Some(path)).map(|t| t.id);
        skeleton(tag, find, |id| unpin.tree(id))
    })?;
    Ok(plan)
}

/// What stands for the map where a build sums it: all zeroes. The map is
/// looked at, and what looks at it checks no sum, so its raw data is not
/// read for one.
struct Unread {
    at: u64,
    len: u64,
}

impl Read for Unread {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.len.saturating_sub(self.at).min(buf.len() as u64) as usize;
        buf[..n].fill(0);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Unread {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// `base` with `meshes` built into it, in order. Its checksum is not the
/// file's.
pub fn build(base: Base<'_>, meshes: &[Mesh<'_>]) -> Result<Built, String> {
    build_reported(base, meshes, None).map_err(|e| e.to_string())
}

/// Build the preview and return the compiler's field, reason and fix.
/// The native tag tree supplies disc donors when the level has none.
pub fn build_reported(base: Base<'_>, meshes: &[Mesh<'_>], disc: Option<&Path>) -> Result<Built, Refusal> {
    let level = |why: String| Refusal::new("level", why, "Open a Halo 2 level with its model materials");
    let model = |why: String| Refusal::new("model.file", why, "Check the mesh and how it is brought into Studio");
    let mut map = base.map().map_err(|e| level(format!("the level does not read: {e}")))?;
    let shading = Shading::read(&mut map).map_err(|e| level(format!("the level's model materials do not read: {e:#}")))?;
    let unpin = MapUnpin::new(&mut map);
    let mut set = TagSet::from_map_streamed(&mut map).map_err(|e| level(format!("decomposing the map: {e}")))?;
    // It is looked at and never loaded by the game: the package's build is
    // what the limits are for.
    set.check_tag_memory = false;
    set.file_size_limit = Some(u64::from(map::writer::NATIVE_CAMPAIGN_FILE_LIMIT));
    if let Some(p) = set.pinned.as_mut() {
        p.clear_index_tail();
    }
    content_kit::kit::make_index_room(&mut set);
    let mut disc = disc.map(|root| Takes(root.to_owned()));
    let mut taken = crate::take::Brought::new();
    let mut loaned = Vec::new();
    let mut models = Vec::new();
    let mut vehicles = Vec::new();
    for mesh in meshes {
        let (plan, skeleton, take) = planned(mesh.glb, mesh.path, |tag| {
            skeleton(tag, |group, path| set.find(group, path), |id| match set.tag(id).map(|t| &t.payload) {
                Some(TagPayload::Built(root)) => Ok(root.clone()),
                _ => unpin.as_ref().map_err(Clone::clone)?.tree(id),
            })
        }).map_err(model)?;
        let (added, vehicle) = if let Some(asset) = take.vehicle.as_ref() {
            let mut loan = None;
            if let Some(disc) = &mut disc
                && let Some((key, map)) = disc_donor(&set, asset_compile::Donor::candidates(asset)?, disc)?
            {
                let first = set.slots.len();
                let level = set.name.clone();
                disc.take(&mut set, &key, &map, None, &level, &mut taken).map_err(|e| {
                    use crate::take::Why;
                    donor_refusal(match e {
                        Why::Broke(why) | Why::Refused(why) => why,
                    })
                })?;
                loaned.extend(set.slots[first..].iter().filter_map(|s| {
                    let tag = s.tag.as_ref()?;
                    Some((tag.group, s.name.clone()?, tag.id))
                }));
                loan = Some(donor_loan(&key, &map));
            }
            let donor = asset_compile::Donor::read(asset, &set, |id| match set.tag(id).map(|t| &t.payload) {
                Some(TagPayload::Built(root)) => Ok(root.clone()),
                _ => unpin.as_ref().map_err(Clone::clone)?.owned_tree(id),
            })?;
            let (added, mut report) = asset_compile::install(&mut set, &shading, mesh.path, &plan.model, asset, &donor)?;
            report.borrowed.extend(loan);
            (added, Some(report))
        } else {
            let animation = skeleton.and_then(|s| s.animation);
            let (added, _) = content_kit::brought::install(&mut set, &shading, mesh.path, &plan.model, animation)
                .map_err(|e| model(format!("{}: {e:#}", mesh.path)))?;
            (added, None)
        };
        models.push(added.tags);
        vehicles.push(vehicle);
    }
    let (built, layout) = set.build_streamed(&mut Unread { at: 0, len: base.len() }).map_err(|e| level(format!("building the map: {e}")))?;
    Ok(Built { overlay: over(base.len(), built), raw: layout.raw.clone(), set, models, vehicles, loaned })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use content_kit::fixture::fixture;

    use super::*;
    use crate::model::tests::{kept, plain};

    #[test]
    fn the_map_has_the_models_and_keeps_its_own_where_it_was() {
        let bytes = fixture(0);
        let glb = kept(&plain());
        let one = build(Base::Bytes(&bytes), &[Mesh { path: r"mine\crate", glb: &glb }]).unwrap();
        let both = build(Base::Bytes(&bytes), &[Mesh { path: r"mine\crate", glb: &glb }, Mesh { path: r"mine\box", glb: &glb }]).unwrap();
        // An id goes by the order: the first model has the same with one after it.
        assert_eq!(one.models[0], both.models[0]);
        let out = both.overlay.materialise(bytes.clone());
        let (was, now) = (Map::from_reader(Cursor::new(&bytes)).unwrap(), Map::from_reader(Cursor::new(&out)).unwrap());
        for (_, name, id) in both.models.iter().flatten() {
            assert_eq!(now.tags().iter().find(|t| t.id == *id).and_then(|t| t.name.as_ref()), Some(name));
        }
        for t in was.tags() {
            let same = now.tags().iter().find(|n| n.id == t.id).unwrap();
            assert_eq!((same.group, &same.name, same.location.map(|l| l.address)), (t.group, &t.name, t.location.map(|l| l.address)));
        }
    }

    #[test]
    fn a_plan_is_made_on_the_bones_of_a_model_of_the_map() {
        let bytes = fixture(0);
        let glb = kept(&plain());
        let plan_of = |glb: &[u8]| plan(Base::Bytes(&bytes), Mesh { path: r"mine\crate", glb });
        assert_eq!(plan_of(&glb).unwrap().size, [1.0; 3]);
        let take = structure_import::model::Take { bones: Some(r"hlmt:mine\nobody".into()), ..plain() };
        assert!(plan_of(&kept(&take)).unwrap_err().contains("does not have"));
    }
}
