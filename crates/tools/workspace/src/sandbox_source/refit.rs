//! One taken vehicle on Halo 2's physics (`drive:` in a take's file,
//! docs/tools/workspace/tag-workspace.md, "Physics of a taken vehicle"): the
//! `vehicle.drive` refit of a level build ([`super::vehicle_drive`]), for one
//! vehicle and the donor its author picked, with no sandbox and none of a
//! sandbox's other changes.
use std::collections::BTreeSet;
use std::path::Path;

use level_store::key::Game;
use tags::facets::{DriveKind, Drives};
use tags::repo::{LooseTag, LowDetail, RawRes, Result, TagKey, TagRepo, TagSource};

use super::vehicle_drive::{FACET, NO_OWN_DRIVE, TURRET};
use super::{FourCC, SandboxSource, invalid};
use crate::donor::Layer;
use crate::facets::{Rung, Step};
use crate::sandbox::{Resolved, Row, Sandbox};

const VEHI: FourCC = FourCC(*b"vehi");

/// A take's tags, and Halo 2's own for the donor and its model.
struct WithDonor<S, D> {
    layer: S,
    halo2: D,
}

impl<S: TagSource, D: TagSource> TagSource for WithDonor<S, D> {
    fn keys(&self) -> Vec<TagKey> {
        self.layer.keys()
    }

    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        match self.layer.read(key)? {
            Some(tag) => Ok(Some(tag)),
            None if Game::of_key(key).is_none() => self.halo2.read(key),
            None => Ok(None),
        }
    }

    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> {
        self.layer.raw(raw)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.layer.groups()
    }

    fn low_detail_region(&mut self, key: &TagKey) -> Result<Option<LowDetail>> {
        self.layer.low_detail_region(key)
    }
}

/// The Halo 2 vehicle whose physics the converted `vehicle` runs when it is
/// asked to run Halo 2's: the one of its own role in `sandboxes`, when it is
/// of its type, else Halo 2's for the type (`donors`). Why there is none is
/// the error: a turret, a vehicle whose game's vehicles run Halo 2's as they
/// are.
pub fn halo2_physics(tree: &Path, sandboxes: &[Sandbox], vehicle: &TagKey) -> std::result::Result<TagKey, String> {
    let repo = TagRepo::open(tree).map_err(|e| e.to_string())?;
    donor_among(repo, sandboxes, vehicle, tags::facets::drives()).map_err(|e| e.to_string())
}

pub(crate) fn donor_among<S: TagSource>(tags: S, sandboxes: &[Sandbox], vehicle: &TagKey, drives: Drives) -> Result<TagKey> {
    let refuse = |why: &str| invalid(format!("{vehicle}: {why}"));
    let own = Game::of_key(vehicle).ok_or_else(|| refuse("it runs Halo 2's physics as it is"))?;
    let Some(reader) = drives.reader(own.dir()) else {
        return Err(refuse(&format!("{}'s vehicles run Halo 2's physics as they are", own.label())));
    };
    let mut source = SandboxSource::bare(tags, nothing()?, "halo2", vehicle.clone(), vehicle.clone(), drives);
    let tag = source.inner.read(vehicle)?.ok_or_else(|| refuse("it is not in the tag tree"))?;
    let kind = source.own_drive(reader, &tag)?.ok_or_else(|| refuse(NO_OWN_DRIVE))?.kind;
    if kind == DriveKind::Turret {
        return Err(refuse(TURRET));
    }
    let of = |id: &str| sandboxes.iter().find(|s| s.id == id);
    let halo2 = of("halo2").ok_or_else(|| refuse("the package set has no Halo 2 sandbox"))?;
    let role = of(own.dir()).and_then(|s| {
        let fills = |row: &Row| matches!(row, Row::Tag(p) if p.key == *vehicle || p.also.contains(vehicle));
        s.roles.iter().find(|(_, row)| fills(row)).map(|(role, _)| role.as_str())
    });
    let by_type = halo2.donors.get(&format!("vehicle.type{}", kind.word())).map(String::as_str);
    for role in role.into_iter().chain(by_type) {
        if let Some(Row::Tag(p)) = halo2.role_row(role)
            && source.vehicle_type(&p.key)? == Some(kind)
        {
            return Ok(p.key.clone());
        }
    }
    Err(refuse("Halo 2 has no vehicle of its type"))
}

/// A set of no sandboxes.
fn nothing() -> Result<Resolved> {
    crate::sandbox::resolve(Vec::new(), &BTreeSet::<TagKey>::new()).map_err(|e| invalid(e.to_string()))
}

/// A take's tags with its vehicle refit. It gives the layer's keys and no
/// other.
pub(crate) struct Refit<S = Layer, D = TagRepo> {
    source: SandboxSource<WithDonor<S, D>>,
    keys: BTreeSet<TagKey>,
}

impl Refit {
    /// [`Refit::new`] with the tag tree `tree` and the drives the process has
    /// registered.
    pub fn of(tree: &Path, layer: Layer, vehicle: &TagKey, donor: &TagKey) -> std::result::Result<Self, String> {
        let halo2 = TagRepo::open(tree).map_err(|e| e.to_string())?;
        Self::new(layer, halo2, vehicle, donor, tags::facets::drives()).map_err(|e| e.to_string())
    }
}

impl<S: TagSource, D: TagSource> Refit<S, D> {
    /// `layer`, with `vehicle` on `donor`'s drive. `halo2` is the tag tree
    /// the donor is read from. What cannot be refit is the error, named.
    pub fn new(layer: S, halo2: D, vehicle: &TagKey, donor: &TagKey, drives: Drives) -> Result<Self> {
        let refuse = |why: &str| invalid(format!("{vehicle} on the physics of {donor}: {why}"));
        if vehicle.group != VEHI || donor.group != VEHI || Game::of_key(donor).is_some() {
            return Err(refuse("a vehicle takes the physics of one of Halo 2's vehicles"));
        }
        let own = Game::of_key(vehicle).ok_or_else(|| refuse("it runs Halo 2's physics as it is"))?;
        let Some(reader) = drives.reader(own.dir()) else {
            return Err(refuse(&format!("{}'s vehicles have no physics of their own here to put on Halo 2's", own.label())));
        };
        let keys = layer.keys().into_iter().collect();
        let mut source = SandboxSource::bare(WithDonor { layer, halo2 }, nothing()?, "halo2", vehicle.clone(), vehicle.clone(), drives);
        let tag = source.inner.read(vehicle)?.ok_or_else(|| refuse("the take has no such vehicle"))?;
        let drive = source.own_drive(reader, &tag)?.ok_or_else(|| refuse(NO_OWN_DRIVE))?;
        if drive.kind == DriveKind::Turret {
            return Err(refuse(TURRET));
        }
        if source.vehicle_type(donor)? != Some(drive.kind) {
            return Err(refuse("the two are not vehicles of one type"));
        }
        let step = Step {
            facet: FACET.to_owned(),
            object: vehicle.clone(),
            role: String::new(),
            axis: "gameplay".to_owned(),
            sandbox: "halo2".to_owned(),
            rung: Rung::Donor,
            donor: Some(donor.clone()),
            home: "halo2".to_owned(),
        };
        source.refit_as(&tag, &drive, step)?;
        Ok(Self { source, keys })
    }
}

impl<S: TagSource, D: TagSource> TagSource for Refit<S, D> {
    fn keys(&self) -> Vec<TagKey> {
        self.keys.iter().cloned().collect()
    }

    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        if !self.keys.contains(key) {
            return Ok(None);
        }
        let Some(tag) = self.source.inner.read(key)? else { return Ok(None) };
        let (tag, _) = self.source.vehicle_drive(tag)?;
        self.source.drive_part(tag).map(Some)
    }

    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> {
        self.source.inner.raw(raw)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.source.inner.groups()
    }

    fn low_detail_region(&mut self, key: &TagKey) -> Result<Option<LowDetail>> {
        self.source.inner.low_detail_region(key)
    }
}
