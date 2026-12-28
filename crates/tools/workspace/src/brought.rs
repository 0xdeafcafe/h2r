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
use crate::build::{Cx, Shading, State, Unpin};
use crate::model::{disc_donor, donor_loan, donor_refusal, leaf, planned};
use crate::onto::over;
use crate::unpin::MapUnpin;

mod slots;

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

/// Read a donor's physics without adding any tags or placements to the level.
pub fn vehicle_marks(
    base: Base<'_>,
    disc: &Path,
    vehicle: &str,
    asset: &asset_flow::Asset,
    shapes: &[asset_flow::Shaped],
) -> Result<asset_flow::Physics, String> {
    let mut map = base.map().map_err(|why| why.to_string())?;
    let unpin = MapUnpin::new(&mut map)?;
    let mut set = TagSet::from_map_streamed(&mut map).map_err(|why| why.to_string())?;
    let mut disc = Takes(disc.to_owned());
    if let Some((key, map)) = disc_donor(&set, vec![vehicle.to_owned()], &mut disc).map_err(|why| why.to_string())? {
        content_kit::kit::make_index_room(&mut set);
        let level = set.name.clone();
        disc.take(&mut set, &key, &map, None, &level, &mut crate::take::Brought::new()).map_err(|why| {
            match why { crate::take::Why::Broke(words) | crate::take::Why::Refused(words) => words }
        })?;
    }
    asset_compile::copy_vehicle_marks(&set, |id| match set.tag(id).map(|t| &t.payload) {
        Some(TagPayload::Built(block)) => Ok(block.clone()),
        _ => unpin.owned_tree(id),
    }, vehicle, asset, shapes).map_err(|why| why.to_string())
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
    build_reusing(base, meshes, disc, &[], 0)
}

/// Keep the draft's tag numbers when rebuilding a model changes how many
/// tags it makes. The unused numbers below `reserved` stay out of use.
pub fn build_reusing(
    base: Base<'_>,
    meshes: &[Mesh<'_>],
    disc: Option<&Path>,
    previous: &[(FourCC, String, TagId)],
    reserved: usize,
) -> Result<Built, Refusal> {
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
    let first_added = set.slots.len();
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
            let files = structure_import::model::vehicle_inputs(mesh.glb).map_err(|why| model(why.to_string()))?;
            let damaged = crate::vehicle_files::damage(asset, &files)?;
            let first = set.slots.len();
            let map_name = set.name.clone();
            let mut state = State::default();
            let mut cx = Cx::for_preview(&mut set, &mut state, &map_name, unpin.as_ref().ok().map(|u| u as &dyn Unpin));
            let asset = crate::vehicle_files::resolve(&mut cx, mesh.path, asset, &files)?;
            let added_files: Vec<_> = set.slots[first..].iter().filter_map(|s| {
                let tag = s.tag.as_ref()?;
                Some((tag.group, s.name.clone()?, tag.id))
            }).collect();
            let (mut added, mut report) = asset_compile::install_with_damage(&mut set, &shading, mesh.path, &plan.model, &asset, &donor, &damaged)?;
            added.tags.extend(added_files);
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
    let ids = slots::reuse(&mut set, first_added, previous, reserved).map_err(level)?;
    for (_, _, tag) in models.iter_mut().flatten().chain(&mut loaned) {
        *tag = ids.get(tag).copied().unwrap_or(*tag);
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
    fn adding_tags_before_an_existing_model_keeps_its_numbers_and_references() {
        let bytes = fixture(0);
        let glb = kept(&plain());
        let base = Base::Bytes(&bytes);
        let old = Mesh { path: r"mine\box", glb: &glb };
        let built = build(base, &[old]).unwrap();
        let fixed = &built.models[0];
        let added = Mesh { path: r"mine\new", glb: &glb };
        let rebuilt = build_reusing(base, &[added, old], None, fixed, 0).unwrap();
        assert_eq!(&rebuilt.models[1], fixed);
        assert!(rebuilt.models[0].iter().all(|(_, _, id)| !fixed.iter().any(|(_, _, prior)| prior == id)));
        let map = rebuilt.overlay.materialise(bytes);
        let read = Map::from_reader(Cursor::new(&map)).unwrap();
        for (group, path, id) in rebuilt.models.iter().flatten() {
            assert!(read.tags().iter().any(|tag| tag.id == *id && tag.group == *group && tag.name.as_ref() == Some(path)));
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
