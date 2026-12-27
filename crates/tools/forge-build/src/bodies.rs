//! The Forge kit's bodies (docs/game/forge-design-slices.md, "The monitor
//! body"): the units a player flies as, transplanted from the player's own
//! campaign maps into the kit map.
//!
//! A kit build copies each body of `forge_doc::bodies::SPECS` in order,
//! the Monitor first: its unit tag (and the chair it sits in, for the
//! Prophet) with everything they reference, from the first donor map that
//! supplies a complete copy, with their sounds merged into the map's gestalt
//! (`firefight_kit::copy_unit`). The bodies go in before the block-out
//! set, so the starter set is what the cut order drops to make room for
//! them (docs/extensions/forge/forge-blockout.md, "The cut order").
//!
//! A body that does not go in is a [`Row::Refused`] with its reason, and
//! the build goes on: the Forge record names it (`record::BODY_REFUSED`),
//! and the game refuses that body by name, or Forge itself when it is the
//! Monitor. Nothing is swapped for another body.

#[cfg(test)]
use map::TagQuery;
use std::collections::BTreeMap;
use std::io::Cursor;

use content_kit::blockout::{Cost, cost_since};
use forge_doc::bodies::{Body, Refused, Spec, TagPath};
use map::build::TagSet;
use map::{FourCC, Map};

use crate::Error;

/// What became of one body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// In the kit, copied from `donor`.
    Carried { donor: String, cost: Cost },
    /// Left out, with why and the detail for the build's report.
    Refused { why: Refused, detail: String },
}

/// What [`install`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Each body in [`Body::ALL`] order.
    pub rows: Vec<(Body, Row)>,
    /// The tag memory the base had for them.
    pub headroom: u64,
}

impl Report {
    /// The bodies left out, for the Forge record.
    pub fn refused(&self) -> BTreeMap<Body, Refused> {
        self.rows
            .iter()
            .filter_map(|(body, row)| match row {
                Row::Refused { why, .. } => Some((*body, *why)),
                Row::Carried { .. } => None,
            })
            .collect()
    }
}

/// Copies a body's tags into a set: the donors in the tag tree
/// ([`Tree`]), or a test's.
pub trait Copier {
    /// Return the donor and a copy of `set` with the complete body added.
    /// Each candidate starts from the same set, even after a failed copy.
    fn copy(&mut self, set: &TagSet, spec: &Spec) -> Result<(String, TagSet), (Refused, String)>;
}

/// The donors' tags in the tag tree (`<data>/tags`), each read as its
/// donor map had it. A build given no tree refuses every body by name.
pub struct Tree<'a> {
    tree: Option<&'a std::path::Path>,
}

impl<'a> Tree<'a> {
    pub fn new(tree: Option<&'a std::path::Path>) -> Self {
        Self { tree }
    }
}

/// The tags `donor`'s manifest in the tree lists, `None` when the tree has
/// no manifest for it.
fn listed(tree: &std::path::Path, donor: &str) -> Option<std::collections::HashSet<tags::repo::TagKey>> {
    let manifest = tags::repo::TagRepo::open(tree).ok()?.manifest(donor).ok()?;
    Some(manifest.tags.into_iter().map(|(k, _)| k).collect())
}

impl Copier for Tree<'_> {
    fn copy(&mut self, set: &TagSet, spec: &Spec) -> Result<(String, TagSet), (Refused, String)> {
        let Some(tree) = self.tree else {
            return Err((
                Refused::NoDonor,
                format!(
                    "this build was given no tag tree, which holds the donors' tags ({})",
                    spec.donors.join(", ")
                ),
            ));
        };
        let tags: Vec<&TagPath> = spec.chair.iter().chain([&spec.unit]).collect();
        let mut failures = Vec::new();
        for &donor in spec.donors {
            let Some(held) = listed(tree, donor) else { continue };
            if !tags
                .iter()
                .all(|t| held.contains(&tags::repo::TagKey::new(FourCC(t.group), t.path)))
            {
                continue;
            }
            let mut trial = set.clone();
            let copy = tags.iter().try_for_each(|tag| {
                firefight_kit::copy_unit(
                    &mut trial,
                    tree,
                    &[donor],
                    spec.body.name(),
                    FourCC(tag.group),
                    tag.path,
                )
                .map(|_| ())
            });
            match copy {
                Ok(()) => return Ok((donor.to_owned(), trial)),
                Err(e) => failures.push(format!("{donor}: {e:#}")),
            }
        }
        if !failures.is_empty() {
            return Err((Refused::CannotCopy, failures.join("; ")));
        }
        Err((
            Refused::NoDonor,
            format!(
                "none of {} in the tag tree holds {}",
                spec.donors.join(", "),
                spec.unit.path
            ),
        ))
    }
}

/// Copies every body into `base` within `headroom` bytes of tag memory
/// (`crate::blockout::headroom`), in order, each into a copy of the set so
/// a refused one leaves nothing. The map with those that went in, or none
/// when none did, and the report. What follows the map in `base` (the areas
/// of its flags, its Forge record) follows the map it gives.
pub fn install(
    base: &[u8],
    headroom: u64,
    copier: &mut impl Copier,
) -> Result<(Option<Vec<u8>>, Report), Error> {
    let (base, after) = forge_doc::tail::split(base);
    let mut map = Map::from_reader(Cursor::new(base))?;
    let mut report = Report {
        headroom,
        ..Report::default()
    };
    // A base the tag set cannot take apart carries no body: each is
    // refused by name, and the build goes on, as the block-out set's
    // `unavailable` does.
    let mut set = match TagSet::from_map(&mut map) {
        Ok(set) => set,
        Err(e) => {
            let detail = format!("the base map cannot carry new tags: {e}");
            report.rows = Body::ALL
                .into_iter()
                .map(|body| {
                    let why = Refused::CannotCopy;
                    (body, Row::Refused { why, detail: detail.clone() })
                })
                .collect();
            return Ok((None, report));
        }
    };
    content_kit::blockout::make_index_room(&mut set);
    let mut used = 0;
    let mut carried = false;
    for body in Body::ALL {
        let spec = body.spec();
        let (slots, raw) = (set.slots.len(), set.raw.len());
        let row = match copier.copy(&set, spec) {
            Err((why, detail)) => Row::Refused { why, detail },
            Ok((donor, trial)) => {
                let cost = cost_since(&trial, slots, raw);
                if used + cost.tag_memory > headroom {
                    Row::Refused {
                        why: Refused::NoRoom,
                        detail: format!(
                            "it takes {} B of tag memory ({} tags), and {} B of the map's {} B \
                             headroom are left",
                            cost.tag_memory,
                            cost.tags,
                            headroom - used,
                            headroom
                        ),
                    }
                } else {
                    used += cost.tag_memory;
                    set = trial;
                    carried = true;
                    Row::Carried { donor, cost }
                }
            }
        };
        report.rows.push((body, row));
    }
    if !carried {
        return Ok((None, report));
    }
    let (mut bytes, _) = set.build()?;
    // A body is tags alone: the rows it names are where they were.
    bytes.extend_from_slice(after);
    Ok((Some(bytes), report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::build::{Block, TagPayload};

    /// Copies an invented tag of `size` bytes for each body it is given a
    /// size for, and refuses the rest as having no donor.
    struct Fake(Vec<(Body, Result<usize, Refused>)>);

    impl Copier for Fake {
        fn copy(&mut self, set: &TagSet, spec: &Spec) -> Result<(String, TagSet), (Refused, String)> {
            match self.0.iter().find(|(b, _)| *b == spec.body).map(|(_, r)| *r) {
                Some(Ok(size)) => {
                    let mut set = set.clone();
                    let block = Block::new(vec![0; size]);
                    // As `tags::schema::transplant` does: the group is
                    // declared before its tag.
                    set.add_group(FourCC(spec.unit.group), None, None);
                    set.add_tag(FourCC(spec.unit.group), spec.unit.path, TagPayload::Built(block))
                        .map_err(|e| (Refused::CannotCopy, e.to_string()))?;
                    Ok(("invented_donor".into(), set))
                }
                Some(Err(why)) => Err((why, "invented".into())),
                None => Err((Refused::NoDonor, "invented".into())),
            }
        }
    }

    fn base() -> Vec<u8> {
        content_kit::blockout::fixture::fixture()
    }

    #[test]
    fn a_donor_with_a_missing_unit_variant_cannot_leave_its_chair_behind() {
        let tree = firefight_kit::testkit::Tree::donor();
        let repo = tags::repo::TagRepo::open(tree.path()).unwrap();
        let mut manifest = repo.manifest("donor").unwrap();
        let unit = TagPath { group: *b"bipd", path: r"donor\units\grunt" };
        let chair = TagPath { group: *b"vehi", path: r"objects\vehicles\phantom\phantom" };
        manifest.map = "partial".into();
        let row = manifest.tags.iter_mut().find(|(key, _)| key.path == unit.path).unwrap();
        row.1 = Some("123456789abc".into());
        repo.write_manifest(&manifest).unwrap();
        let mut copier = Tree::new(Some(tree.path()));
        let mut map = Map::from_reader(Cursor::new(base())).unwrap();
        let mut set = TagSet::from_map(&mut map).unwrap();
        content_kit::blockout::make_index_room(&mut set);
        let spec = Spec { body: Body::Prophet, unit, chair: Some(chair), donors: &["partial"] };
        assert!(matches!(copier.copy(&set, &spec), Err((Refused::CannotCopy, _))));
        assert!(set.find(FourCC(chair.group), chair.path).is_none());
        let spec = Spec { donors: &["partial", "donor"], ..spec };
        let (donor, copied) = copier.copy(&set, &spec).unwrap();
        assert_eq!(donor, "donor");
        for tag in [unit, chair] {
            assert!(copied.find(FourCC(tag.group), tag.path).is_some());
        }
    }

    #[test]
    fn each_body_goes_in_or_is_refused_by_name_and_order() {
        let base = base();
        let mut fake = Fake(vec![
            (Body::Monitor, Ok(0x400)),
            (Body::Sentinel, Err(Refused::CannotCopy)),
            (Body::Prophet, Ok(0x10_0000)),
        ]);
        let (bytes, report) = install(&base, 0x2000, &mut fake).unwrap();
        assert_eq!(report.rows.len(), 3);
        assert!(matches!(&report.rows[0], (Body::Monitor, Row::Carried { donor, .. }) if donor == "invented_donor"));
        assert!(matches!(&report.rows[1], (Body::Sentinel, Row::Refused { why: Refused::CannotCopy, .. })));
        match &report.rows[2] {
            (Body::Prophet, Row::Refused { why: Refused::NoRoom, detail }) => {
                assert!(detail.contains("headroom are left"), "{detail}");
            }
            other => panic!("the Prophet does not fit: {other:?}"),
        }
        assert_eq!(
            report.refused(),
            BTreeMap::from([(Body::Sentinel, Refused::CannotCopy), (Body::Prophet, Refused::NoRoom)])
        );
        // The Monitor is in the map it gives, by its own path.
        let bytes = bytes.expect("a map");
        let map = Map::from_reader(Cursor::new(bytes.as_slice())).unwrap();
        let monitor = Body::Monitor.spec().unit;
        assert!(map.tag(TagQuery::NameInGroup(monitor.path, FourCC(monitor.group))).is_ok());
        let prophet = Body::Prophet.spec().unit;
        assert!(map.tag(TagQuery::NameInGroup(prophet.path, FourCC(prophet.group))).is_err());
    }

    /// A kit build puts the bodies in, then the pieces over what that gives:
    /// neither may lose what follows the map in its file, nor refuse it.
    #[test]
    fn the_bodies_and_the_pieces_go_in_before_the_maps_areas_and_its_forge_record() {
        use forge_doc::{record::ForgeRecord, tail};
        use game_markers::{Area, record};
        let areas = vec![record::Row {
            index: 0,
            flag_type: 11,
            identifier: 0,
            at: [1.0, 2.0, 3.0],
            area: Some(Area::sphere(2.0)),
            show: true,
        }];
        let forge = ForgeRecord { spare_clips: [(4, 3)].into(), held_back: [1].into(), ..ForgeRecord::default() };
        let alone = base();
        let mut whole = alone.clone();
        whole.extend(forge.encode());
        whole.extend(record::encode(&areas));
        let kept = |file: &[u8]| {
            assert_eq!(record::read_tail(&mut Cursor::new(file)).unwrap().as_ref(), Some(&areas));
            assert_eq!(ForgeRecord::read_tail(&mut Cursor::new(file)).unwrap().as_ref(), Some(&forge));
        };
        kept(&whole);

        let copy = |base: &[u8]| {
            let mut fake = Fake(vec![(Body::Monitor, Ok(0x400))]);
            install(base, 0x2000, &mut fake).unwrap().0.expect("the Monitor goes in")
        };
        let bodied = copy(&whole);
        kept(&bodied);
        assert!(tail::split(&bodied).0 == copy(&alone), "the map is the one it was with nothing after it");

        let piece = forge_shapes::PieceDef::dev(forge_shapes::Shape::Block, [96, 96, 96], 0);
        let build = |base: &[u8]| {
            let made = crate::blockout::install(base, std::slice::from_ref(&piece), true, u64::MAX).unwrap();
            made.bytes.expect("the piece goes in")
        };
        let built = build(&bodied);
        kept(&built);
        assert!(tail::split(&built).0 == build(&copy(&alone)), "and with the pieces in it");

        let mut map = tail::map_of(Cursor::new(built.as_slice())).unwrap();
        let monitor = Body::Monitor.spec().unit;
        assert!(map.tag(TagQuery::NameInGroup(monitor.path, FourCC(monitor.group))).is_ok());
        assert!(map.tag(TagQuery::NameInGroup(&piece.tag_path(), FourCC(*b"bloc"))).is_ok());
        TagSet::from_map(&mut map).expect("and it can be built on again");
    }

    /// A base the tag set cannot take apart (its index is not at the retail
    /// base) refuses every body by name, and the build goes on.
    #[test]
    fn a_base_that_cannot_take_tags_refuses_every_body() {
        let base = scenario_edit::fixture::fixture_at_end();
        let mut fake = Fake(vec![(Body::Monitor, Ok(0x400))]);
        let (bytes, report) = install(&base, 0x2000, &mut fake).unwrap();
        assert_eq!(bytes, None);
        assert_eq!(report.rows.len(), 3);
        for (_, row) in &report.rows {
            match row {
                Row::Refused { why: Refused::CannotCopy, detail } => {
                    assert!(detail.contains("cannot carry new tags"), "{detail}");
                }
                other => panic!("refused: {other:?}"),
            }
        }
    }

    #[test]
    fn no_body_leaves_the_base_as_it_is() {
        let base = base();
        let (bytes, report) = install(&base, 0x2000, &mut Fake(vec![])).unwrap();
        assert_eq!(bytes, None);
        assert!(
            report
                .rows
                .iter()
                .all(|(_, r)| matches!(r, Row::Refused { why: Refused::NoDonor, .. }))
        );
        assert_eq!(report.refused().len(), 3);
    }
}
