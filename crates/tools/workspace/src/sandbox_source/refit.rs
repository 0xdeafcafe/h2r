//! A taken vehicle under the match's physics
//! (docs/tools/workspace/tag-workspace.md, "Physics of a taken vehicle"): the
//! `vehicle.drive` refit of a level build ([`super::vehicle_drive`]) for the
//! vehicles of a take, which is laid in a map in Halo 2's form, with none of
//! a sandbox's other changes.
use std::collections::BTreeSet;
use std::path::Path;

use level_store::key::Game;
use tags::facets::{DriveKind, Drives};
use tags::repo::{LooseTag, LowDetail, RawRes, Result, TagKey, TagRepo, TagSource};

use super::vehicle_drive::FACET;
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

/// Halo 1's, 2's and 3's own sandboxes, as this build ships them: whose
/// roles and donors a take's vehicles are fitted by. A take is built with no
/// package set at hand, and must come out the same on every machine.
const SHIPPED: [(&str, &str); 3] = [
    ("halo1.sandbox.yaml", include_str!("../../../../../content/halo1/sandboxes/halo1.sandbox.yaml")),
    ("halo2.sandbox.yaml", include_str!("../../../../../content/core/sandboxes/halo2.sandbox.yaml")),
    ("halo3.sandbox.yaml", include_str!("../../../../../content/halo3/sandboxes/halo3.sandbox.yaml")),
];

fn shipped() -> Result<Vec<Sandbox>> {
    let read = |(file, text): (&str, &str)| Sandbox::parse(file, text).map_err(|e| invalid(e.to_string()));
    SHIPPED.into_iter().map(read).collect()
}

/// A set of no sandboxes.
fn nothing() -> Result<Resolved> {
    crate::sandbox::resolve(Vec::new(), &BTreeSet::<TagKey>::new()).map_err(|e| invalid(e.to_string()))
}

/// A take's tags, every converted vehicle among them refit. It gives the
/// layer's keys and no other.
pub(crate) struct Refit<S = Layer, D = TagRepo> {
    source: SandboxSource<WithDonor<S, D>>,
    keys: BTreeSet<TagKey>,
}

impl Refit {
    /// [`Refit::new`] with the tag tree `tree`, the shipped sandboxes and the
    /// drives the process has registered.
    pub fn of(tree: &Path, layer: Layer) -> std::result::Result<Self, String> {
        let halo2 = TagRepo::open(tree).map_err(|e| e.to_string())?;
        let sandboxes = shipped().map_err(|e| e.to_string())?;
        Self::new(layer, halo2, &sandboxes, tags::facets::drives()).map_err(|e| e.to_string())
    }
}

impl<S: TagSource, D: TagSource> Refit<S, D> {
    /// `layer`, each converted vehicle in it on the drive of the Halo 2
    /// vehicle of its role in `sandboxes`, else of its type. `halo2` is the
    /// tag tree the donors are read from. A vehicle that cannot be refit is
    /// the error, named: a map holds none that the match's physics cannot
    /// move.
    pub fn new(layer: S, halo2: D, sandboxes: &[Sandbox], drives: Drives) -> Result<Self> {
        let keys: BTreeSet<TagKey> = layer.keys().into_iter().collect();
        let vehicles: Vec<TagKey> = keys.iter().filter(|k| k.group == VEHI).cloned().collect();
        // The scenario and globals a level build swaps: a take has neither.
        let none = || TagKey::new(VEHI, "");
        let mut source = SandboxSource::bare(WithDonor { layer, halo2 }, nothing()?, "halo2", none(), none(), drives);
        for vehicle in &vehicles {
            source.refit_taken(vehicle, sandboxes)?;
        }
        Ok(Self { source, keys })
    }

    /// What was done to `vehicle` ([`SandboxSource::drive_outcome`]).
    #[cfg(test)]
    pub fn outcome(&self, vehicle: &TagKey) -> Option<String> {
        self.source.drive_outcome(vehicle)
    }
}

impl<S: TagSource> SandboxSource<S> {
    /// Plans the refit of `vehicle`. One whose game's vehicles have no reader
    /// (Halo 2's, Halo 3's) runs Halo 2's physics as it is, and a turret or a
    /// vehicle with no drive has nothing to refit.
    fn refit_taken(&mut self, vehicle: &TagKey, sandboxes: &[Sandbox]) -> Result<()> {
        let refuse = |why: &str| invalid(format!("{vehicle} cannot run the match's physics: {why}"));
        let Some(own) = Game::of_key(vehicle) else { return Ok(()) };
        let Some(reader) = self.drive_set.reader(own.dir()) else { return Ok(()) };
        let tag = self.inner.read(vehicle)?.ok_or_else(|| refuse("the take has no such vehicle"))?;
        let Some(drive) = self.own_drive(reader, &tag)? else { return Ok(()) };
        if drive.kind == DriveKind::Turret {
            return Ok(());
        }
        let donor = self
            .taken_donor(vehicle, own, drive.kind, sandboxes)?
            .ok_or_else(|| refuse("Halo 2 has no vehicle of its type to fit it from"))?;
        let step = Step {
            facet: FACET.to_owned(),
            object: vehicle.clone(),
            role: String::new(),
            axis: "physics".to_owned(),
            sandbox: "halo2".to_owned(),
            rung: Rung::Donor,
            donor: Some(donor),
            home: "halo2".to_owned(),
        };
        self.refit_as(&tag, &drive, step)
    }

    /// The Halo 2 vehicle whose drive `vehicle` of `own` is fitted from: the
    /// one of its role in `sandboxes` when it is of its type, else Halo 2's
    /// for the type (`donors`).
    fn taken_donor(&mut self, vehicle: &TagKey, own: Game, kind: DriveKind, sandboxes: &[Sandbox]) -> Result<Option<TagKey>> {
        let of = |id: &str| sandboxes.iter().find(|s| s.id == id);
        let Some(halo2) = of("halo2") else { return Ok(None) };
        let role = of(own.dir()).and_then(|s| {
            let fills = |row: &Row| matches!(row, Row::Tag(p) if p.key == *vehicle || p.also.contains(vehicle));
            s.roles.iter().find(|(_, row)| fills(row)).map(|(role, _)| role.as_str())
        });
        let by_type = halo2.donors.get(&format!("vehicle.type{}", kind.word())).map(String::as_str);
        for role in role.into_iter().chain(by_type) {
            let Some(Row::Tag(p)) = halo2.role_row(role) else { continue };
            if self.vehicle_type(&p.key)? == Some(kind) {
                return Ok(Some(p.key.clone()));
            }
        }
        Ok(None)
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
