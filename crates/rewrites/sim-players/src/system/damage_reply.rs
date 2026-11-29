//! Resolve the owner to credit for damage attributed to a player's unit.

use guest_layout::Datum;
use sim_objects::{ObjectCore, UnitPart};

use super::{NONE, Stores};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    pub player: Datum,
    pub object: Datum,
    pub team: i16,
}

/// Follow unit drivers to the actor or player responsible for the effect.
/// An absent source uses the image's default owner at the boundary.
pub fn owner(st: &Stores<'_>, mut source: u32) -> Option<Owner> {
    for _ in 0..=st.objects.capacity() {
        if source == NONE {
            return None;
        }
        let record = st.object(source).expect("damage reply requires a live source object");
        if record.field(ObjectCore::BODY_KIND) & 31 < 2 {
            let driver = record.unit_field(UnitPart::DRIVER);
            if !driver.is_none() {
                source = driver.raw();
                continue;
            }
            let player = record.unit_field(UnitPart::PLAYER);
            if !player.is_none() || !record.unit_field(UnitPart::ACTOR).is_none() {
                return Some(Owner {
                    player,
                    object: Datum(source),
                    team: record.unit_field(UnitPart::TEAM),
                });
            }
        }
        return Some(Owner {
            player: record.field(ObjectCore::DAMAGE_OWNER_PLAYER),
            object: record.field(ObjectCore::DAMAGE_OWNER_OBJECT),
            team: record.field(ObjectCore::DAMAGE_OWNER_TEAM),
        });
    }
    panic!("damage reply driver chain is cyclic");
}
