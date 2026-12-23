//! The typed-record ratchet (docs/engine/sim-world/sim-world.md, "Typed records"):
//! `untyped-bytes.toml` bounds the bytes of each `record!` record that no
//! field names. Add a record to [`RECORDS`] when it is declared.

use guest_layout::RecordImage;
use sim_effects::Effect;
use sim_objects::damage_update::{ActorRecord, DamageBody, DamageInfo, DamageSection, SectionDefinition};
use sim_objects::device::{DeviceAnimation, DeviceBody, DeviceDefinition};
use sim_objects::kinds::parts::{
    ControlPart, CratePart, CreaturePart, EquipmentPart, GarbagePart, LightFixturePart, MachinePart, SceneryPart,
    SoundSceneryPart,
};
use sim_objects::machine::{MachineDefinition, MachineDoor, MachineState};
use sim_objects::mover_record::{MoverBody, MoverComponent, MoverRecord, MoverRigid, MoverState};
use sim_objects::scenery::AnimationBlock;
use sim_objects::item::ItemPart;
use sim_objects::weapon::part::WeaponPart;
use sim_objects::{BipedPart, LightRecord, ObjectCore, ProjectilePart, UnitPart, VehiclePart};
use sim_players::{Player, PlayerGlobals};

/// Every typed record the simulation holds: its name and untyped bytes.
const RECORDS: &[(&str, usize)] = &[
    (ObjectCore::NAME, ObjectCore::UNTYPED),
    (UnitPart::NAME, UnitPart::UNTYPED),
    (ProjectilePart::NAME, ProjectilePart::UNTYPED),
    (WeaponPart::NAME, WeaponPart::UNTYPED),
    (ItemPart::NAME, ItemPart::UNTYPED),
    (LightRecord::NAME, LightRecord::UNTYPED),
    (Effect::NAME, Effect::UNTYPED),
    (VehiclePart::NAME, VehiclePart::UNTYPED),
    (BipedPart::NAME, BipedPart::UNTYPED),
    (AnimationBlock::NAME, AnimationBlock::UNTYPED),
    (DeviceBody::NAME, DeviceBody::UNTYPED),
    (DeviceDefinition::NAME, DeviceDefinition::UNTYPED),
    (DeviceAnimation::NAME, DeviceAnimation::UNTYPED),
    (MachineState::NAME, MachineState::UNTYPED),
    (MachineDoor::NAME, MachineDoor::UNTYPED),
    (MachineDefinition::NAME, MachineDefinition::UNTYPED),
    (MoverRecord::NAME, MoverRecord::UNTYPED),
    (MoverComponent::NAME, MoverComponent::UNTYPED),
    (MoverRigid::NAME, MoverRigid::UNTYPED),
    (MoverBody::NAME, MoverBody::UNTYPED),
    (MoverState::NAME, MoverState::UNTYPED),
    (DamageBody::NAME, DamageBody::UNTYPED),
    (DamageInfo::NAME, DamageInfo::UNTYPED),
    (ActorRecord::NAME, ActorRecord::UNTYPED),
    (DamageSection::NAME, DamageSection::UNTYPED),
    (SectionDefinition::NAME, SectionDefinition::UNTYPED),
    (Player::NAME, Player::UNTYPED),
    (PlayerGlobals::NAME, PlayerGlobals::UNTYPED),
    (EquipmentPart::NAME, EquipmentPart::UNTYPED),
    (GarbagePart::NAME, GarbagePart::UNTYPED),
    (SceneryPart::NAME, SceneryPart::UNTYPED),
    (MachinePart::NAME, MachinePart::UNTYPED),
    (ControlPart::NAME, ControlPart::UNTYPED),
    (LightFixturePart::NAME, LightFixturePart::UNTYPED),
    (SoundSceneryPart::NAME, SoundSceneryPart::UNTYPED),
    (CratePart::NAME, CratePart::UNTYPED),
    (CreaturePart::NAME, CreaturePart::UNTYPED),
];

/// The `[records]` table of `untyped-bytes.toml`, as `(name, allowed)`.
fn allowed() -> Vec<(String, usize)> {
    let mut in_table = false;
    let mut out = Vec::new();
    for line in include_str!("../untyped-bytes.toml")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if line.starts_with('[') {
            in_table = line == "[records]";
        } else if in_table {
            let (name, n) = line.split_once('=').expect("record = number");
            out.push((name.trim().to_owned(), n.trim().parse().expect("a count")));
        }
    }
    out
}

/// Each record's untyped bytes are at or under its line, and the file and
/// [`RECORDS`] name the same records: the ratchet only falls.
#[test]
fn untyped_ratchet_does_not_grow() {
    let allowed = allowed();
    for (name, untyped) in RECORDS {
        let Some((_, max)) = allowed.iter().find(|(n, _)| n == name) else {
            panic!("{name} is not in untyped-bytes.toml: add its line");
        };
        assert!(
            untyped <= max,
            "{name}: {untyped} untyped bytes, untyped-bytes.toml allows {max}"
        );
    }
    for (name, _) in &allowed {
        assert!(
            RECORDS.iter().any(|(n, _)| n == name),
            "{name} is in untyped-bytes.toml but not in RECORDS: remove the line or list the record"
        );
    }
}
