//! An object's kind (docs/engine/sim-world/sim-world-design.md, rows "2
//! objects" and "Kind part"): [`Kind`] is the type byte (body `+aa`,
//! header `+3`) as one variant per object type, with the type's ancestry
//! levels in retail order (the descriptor list at `+84`); [`KindState`] is
//! the same variant holding the type's kind part.
//!
//! | Type | [`Kind`] | Descriptor | Ancestry ([`Level`]) | Kind part |
//! |---:|---|---|---|---|
//! | 0 | `Biped` | `467a78` | obje, unit, bipd | [`BipedPart`] |
//! | 1 | `Vehicle` | `467b40` | obje, unit, vehi | [`VehiclePart`] |
//! | 2 | `Weapon` | `467cd0` | obje, item, weap | [`WeaponPart`] |
//! | 3 | `Equipment` | `467d98` | obje, item, eqip | [`EquipmentPart`] |
//! | 4 | `Garbage` | `467e60` | obje, item, garb | [`GarbagePart`] |
//! | 5 | `Projectile` | `467f28` | obje, proj | [`ProjectilePart`] |
//! | 6 | `Scenery` | `467ff0` | obje, scen | [`SceneryPart`] |
//! | 7 | `Machine` | `468310` | obje, devi, mach | [`MachinePart`] |
//! | 8 | `Control` | `4683d8` | obje, devi, ctrl | [`ControlPart`] |
//! | 9 | `LightFixture` | `4684a0` | obje, devi, lifi | [`LightFixturePart`] |
//! | 10 | `SoundScenery` | `4680b8` | obje, ssce | [`SoundSceneryPart`] |
//! | 11 | `Crate` | `468180` | obje, bloc | [`CratePart`] |
//! | 12 | `Creature` | `468568` | obje, crea | [`CreaturePart`] |
//!
//! The type dispatchers (`crate::object_update`) match on the object's
//! [`Kind`] to find the levels whose slot has a typed kernel here.

use guest_layout::RecordImage;

use crate::kind_part::PART;
use crate::kinds::parts::{
    ControlPart, CratePart, CreaturePart, EquipmentPart, GarbagePart, LightFixturePart, MachinePart, SceneryPart,
    SoundSceneryPart,
};
use crate::table::ObjectRecord;
use crate::weapon::part::WeaponPart;
use crate::{BipedPart, ProjectilePart, VehiclePart};

/// One level of a type's ancestry: a descriptor of the table at `468630`
/// or one of the four abstract ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    Object,
    Unit,
    Biped,
    Vehicle,
    Item,
    Weapon,
    Equipment,
    Garbage,
    Projectile,
    Scenery,
    Device,
    Machine,
    Control,
    LightFixture,
    SoundScenery,
    Crate,
    Creature,
}

impl Level {
    /// The retail descriptor's address.
    pub const fn descriptor(self) -> u32 {
        match self {
            Level::Object => 0x0046_78e8,
            Level::Unit => 0x0046_79b0,
            Level::Biped => 0x0046_7a78,
            Level::Vehicle => 0x0046_7b40,
            Level::Item => 0x0046_7c08,
            Level::Weapon => 0x0046_7cd0,
            Level::Equipment => 0x0046_7d98,
            Level::Garbage => 0x0046_7e60,
            Level::Projectile => 0x0046_7f28,
            Level::Scenery => 0x0046_7ff0,
            Level::Device => 0x0046_8248,
            Level::Machine => 0x0046_8310,
            Level::Control => 0x0046_83d8,
            Level::LightFixture => 0x0046_84a0,
            Level::SoundScenery => 0x0046_80b8,
            Level::Crate => 0x0046_8180,
            Level::Creature => 0x0046_8568,
        }
    }

    /// The descriptor's group tag (its FourCC at `+4`).
    pub const fn group(self) -> &'static str {
        match self {
            Level::Object => "obje",
            Level::Unit => "unit",
            Level::Biped => "bipd",
            Level::Vehicle => "vehi",
            Level::Item => "item",
            Level::Weapon => "weap",
            Level::Equipment => "eqip",
            Level::Garbage => "garb",
            Level::Projectile => "proj",
            Level::Scenery => "scen",
            Level::Device => "devi",
            Level::Machine => "mach",
            Level::Control => "ctrl",
            Level::LightFixture => "lifi",
            Level::SoundScenery => "ssce",
            Level::Crate => "bloc",
            Level::Creature => "crea",
        }
    }
}

/// An object's type: the type byte as one variant per object type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Biped = 0,
    Vehicle = 1,
    Weapon = 2,
    Equipment = 3,
    Garbage = 4,
    Projectile = 5,
    Scenery = 6,
    Machine = 7,
    Control = 8,
    LightFixture = 9,
    SoundScenery = 10,
    Crate = 11,
    Creature = 12,
}

impl Kind {
    /// Every type, in type byte order.
    pub const ALL: [Kind; 13] = [
        Kind::Biped,
        Kind::Vehicle,
        Kind::Weapon,
        Kind::Equipment,
        Kind::Garbage,
        Kind::Projectile,
        Kind::Scenery,
        Kind::Machine,
        Kind::Control,
        Kind::LightFixture,
        Kind::SoundScenery,
        Kind::Crate,
        Kind::Creature,
    ];

    /// The type a type byte names; `None` past the table (retail indexes
    /// `468630` with it anyway, as a signed byte).
    pub fn from_type(t: u8) -> Option<Kind> {
        Kind::ALL.get(usize::from(t)).copied()
    }

    /// The type byte.
    pub const fn type_byte(self) -> u8 {
        self as u8
    }

    /// The ancestry list at the type's descriptor `+84`, in retail order
    /// (`obje` first, the type's own descriptor last).
    pub const fn ancestry(self) -> &'static [Level] {
        match self {
            Kind::Biped => &[Level::Object, Level::Unit, Level::Biped],
            Kind::Vehicle => &[Level::Object, Level::Unit, Level::Vehicle],
            Kind::Weapon => &[Level::Object, Level::Item, Level::Weapon],
            Kind::Equipment => &[Level::Object, Level::Item, Level::Equipment],
            Kind::Garbage => &[Level::Object, Level::Item, Level::Garbage],
            Kind::Projectile => &[Level::Object, Level::Projectile],
            Kind::Scenery => &[Level::Object, Level::Scenery],
            Kind::Machine => &[Level::Object, Level::Device, Level::Machine],
            Kind::Control => &[Level::Object, Level::Device, Level::Control],
            Kind::LightFixture => &[Level::Object, Level::Device, Level::LightFixture],
            Kind::SoundScenery => &[Level::Object, Level::SoundScenery],
            Kind::Crate => &[Level::Object, Level::Crate],
            Kind::Creature => &[Level::Object, Level::Creature],
        }
    }

    /// Level `n` of the ancestry, `None` past its end.
    pub fn level(self, n: u32) -> Option<Level> {
        self.ancestry().get(n as usize).copied()
    }

    /// The type's own descriptor (`[468630 + 4 * type]` in retail).
    pub const fn descriptor(self) -> u32 {
        let a = self.ancestry();
        a[a.len() - 1].descriptor()
    }

    /// The runtime body size (descriptor `+8`, docs/formats/tags/objects.md).
    /// [`ProjectilePart`] runs four bytes past the projectile's `1ac`, to
    /// `1b0` (`crate::projectile_part::BODY_LEN`); which of the two is retail's is not settled.
    pub const fn body_size(self) -> u32 {
        match self {
            Kind::Biped => 0x464,
            Kind::Vehicle => 0x428,
            Kind::Weapon => 0x25c,
            Kind::Equipment => 0x184,
            Kind::Garbage => 0x170,
            Kind::Projectile => 0x1ac,
            Kind::Scenery => 0x13c,
            Kind::Machine => 0x1e0,
            Kind::Control => 0x1d4,
            Kind::LightFixture => 0x1e4,
            Kind::SoundScenery => 0x148,
            Kind::Crate => 0x130,
            Kind::Creature => 0x208,
        }
    }
}

/// An object's kind with its kind part: one variant per object type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KindState {
    Biped(BipedPart),
    Vehicle(VehiclePart),
    Weapon(WeaponPart),
    Equipment(EquipmentPart),
    Garbage(GarbagePart),
    Projectile(ProjectilePart),
    Scenery(SceneryPart),
    Machine(MachinePart),
    Control(ControlPart),
    LightFixture(LightFixturePart),
    SoundScenery(SoundSceneryPart),
    Crate(CratePart),
    Creature(CreaturePart),
}

/// The part `P` of `r`, `None` when the body is shorter than its end.
fn part<P: RecordImage>(r: &ObjectRecord) -> Option<P> {
    (r.body.len() >= PART as usize + P::SIZE).then(|| r.part::<P>())
}

impl KindState {
    /// The variant without its part.
    pub const fn kind(&self) -> Kind {
        match self {
            KindState::Biped(_) => Kind::Biped,
            KindState::Vehicle(_) => Kind::Vehicle,
            KindState::Weapon(_) => Kind::Weapon,
            KindState::Equipment(_) => Kind::Equipment,
            KindState::Garbage(_) => Kind::Garbage,
            KindState::Projectile(_) => Kind::Projectile,
            KindState::Scenery(_) => Kind::Scenery,
            KindState::Machine(_) => Kind::Machine,
            KindState::Control(_) => Kind::Control,
            KindState::LightFixture(_) => Kind::LightFixture,
            KindState::SoundScenery(_) => Kind::SoundScenery,
            KindState::Crate(_) => Kind::Crate,
            KindState::Creature(_) => Kind::Creature,
        }
    }

    /// The record's kind (its header's type byte) with the part copied out
    /// of its body; `None` for a type byte past the table or a body shorter
    /// than the part.
    pub fn of(r: &ObjectRecord) -> Option<KindState> {
        Some(match Kind::from_type(r.kind)? {
            Kind::Biped => KindState::Biped(part(r)?),
            Kind::Vehicle => KindState::Vehicle(part(r)?),
            Kind::Weapon => KindState::Weapon(part(r)?),
            Kind::Equipment => KindState::Equipment(part(r)?),
            Kind::Garbage => KindState::Garbage(part(r)?),
            Kind::Projectile => KindState::Projectile(part(r)?),
            Kind::Scenery => KindState::Scenery(part(r)?),
            Kind::Machine => KindState::Machine(part(r)?),
            Kind::Control => KindState::Control(part(r)?),
            Kind::LightFixture => KindState::LightFixture(part(r)?),
            Kind::SoundScenery => KindState::SoundScenery(part(r)?),
            Kind::Crate => KindState::Crate(part(r)?),
            Kind::Creature => KindState::Creature(part(r)?),
        })
    }

    /// Writes the part back over the record's body; the core and the bytes
    /// after the part are untouched. Panics as [`ObjectRecord::set_part`].
    pub fn store(&self, r: &mut ObjectRecord) {
        match self {
            KindState::Biped(p) => r.set_part(p),
            KindState::Vehicle(p) => r.set_part(p),
            KindState::Weapon(p) => r.set_part(p),
            KindState::Equipment(p) => r.set_part(p),
            KindState::Garbage(p) => r.set_part(p),
            KindState::Projectile(p) => r.set_part(p),
            KindState::Scenery(p) => r.set_part(p),
            KindState::Machine(p) => r.set_part(p),
            KindState::Control(p) => r.set_part(p),
            KindState::LightFixture(p) => r.set_part(p),
            KindState::SoundScenery(p) => r.set_part(p),
            KindState::Crate(p) => r.set_part(p),
            KindState::Creature(p) => r.set_part(p),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object_walks::DESCRIPTORS;

    /// The table at `468630` in type order, as docs/formats/tags/objects.md
    /// lists it.
    #[test]
    fn the_descriptors_are_retails() {
        let table = [
            0x0046_7a78, 0x0046_7b40, 0x0046_7cd0, 0x0046_7d98, 0x0046_7e60, 0x0046_7f28, 0x0046_7ff0, 0x0046_8310,
            0x0046_83d8, 0x0046_84a0, 0x0046_80b8, 0x0046_8180, 0x0046_8568,
        ];
        assert_eq!(DESCRIPTORS, 0x0046_8630);
        for (k, want) in Kind::ALL.into_iter().zip(table) {
            assert_eq!(k.descriptor(), want, "{k:?}");
            assert_eq!(Kind::from_type(k.type_byte()), Some(k));
            assert_eq!(k.ancestry()[0], Level::Object, "{k:?}: obje first");
        }
        assert_eq!(Kind::from_type(13), None);
        assert_eq!(Kind::from_type(0xff), None);
    }

    /// Each part is the bytes after the core: a body holds it, and it
    /// round-trips.
    #[test]
    fn a_body_of_each_type_holds_its_part() {
        for k in Kind::ALL {
            let mut r = ObjectRecord {
                flags: 0,
                kind: k.type_byte(),
                cluster: 0,
                body_size: 0x500,
                body_addr: 0,
                body: (0..0x500u32).map(|i| i as u8).collect(),
            };
            let s = KindState::of(&r).unwrap_or_else(|| panic!("{k:?}: the part fits the body"));
            assert_eq!(s.kind(), k);
            let before = r.body.clone();
            s.store(&mut r);
            assert_eq!(r.body, before, "{k:?}: the part round-trips");
        }
    }
}
