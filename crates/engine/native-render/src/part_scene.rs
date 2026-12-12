//! The sim's visual effect parts and the stages that own them
//! (docs/engine/sim-effects/effects-parts.md, "Scene events"). `FrameScene::part_events`
//! carries a decal, light or lens flare part the effects phase made. This
//! module decides, per event, which existing stage owns it and counts the
//! answer; it holds no GPU object, reads no guest memory and adds no
//! pipeline: the stages that draw are the decal stage (`decal_scene`), the
//! light stages and the flare stage.
//!
//! | Event | Owner | Drawn from the event |
//! |---|---|---|
//! | decal, `guest_made` | decal stage, from the guest's decal datum (`DecalItem`) | no: the event has no geometry, so drawing it would draw the decal twice |
//! | light, `guest_made` | light stages, from the guest's light datum | no, same |
//! | flare, not `guest_made` | none | no: retail draws no flare for `lens` and `MGS2` parts, so there is no retail draw to match |
//! | screen, not `guest_made` | the screen effect stage (`PartKind::Screen`: Halo 3's area screen effect, [`crate::screen_area`]) | by the stage, as a grade of the frame |
//!
//! Each event is counted by kind and owner (`scene_part_*`), so a run shows
//! which parts the sim made. A decal or light event the guest did not make
//! has no stage input to build (the decal vertex build is not ported) and
//! is counted `scene_part_<kind>_unowned`; it draws nothing.

use std::sync::atomic::{AtomicU64, Ordering};

use frame_scene::FrameScene;
use frame_scene::effect::{PartEvent, PartKind};

/// Who draws a part event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The guest's own datum, drawn by the decal or light stage.
    GuestDatum,
    /// A lens flare: no retail draw.
    NoRetailDraw,
    /// An area screen effect: the screen effect stage grades the frame.
    ScreenEffect,
    /// Nothing builds a stage input from the event.
    Unowned,
}

/// The owner of `event`.
pub fn owner(event: &PartEvent) -> Owner {
    match (event.kind, event.guest_made) {
        (PartKind::Decal | PartKind::Light, true) => Owner::GuestDatum,
        (PartKind::Flare, false) => Owner::NoRetailDraw,
        (PartKind::Screen, false) => Owner::ScreenEffect,
        _ => Owner::Unowned,
    }
}

const KINDS: [PartKind; 4] = [PartKind::Decal, PartKind::Light, PartKind::Flare, PartKind::Screen];
const OWNERS: [Owner; 4] = [Owner::GuestDatum, Owner::NoRetailDraw, Owner::Unowned, Owner::ScreenEffect];
const NAMES: [[&str; 4]; 4] = [
    ["scene_part_decal_guest_datum", "scene_part_decal_no_retail_draw", "scene_part_decal_unowned", "scene_part_decal_screen_effect"],
    ["scene_part_light_guest_datum", "scene_part_light_no_retail_draw", "scene_part_light_unowned", "scene_part_light_screen_effect"],
    ["scene_part_flare_guest_datum", "scene_part_flare_no_retail_draw", "scene_part_flare_unowned", "scene_part_flare_screen_effect"],
    ["scene_part_screen_guest_datum", "scene_part_screen_no_retail_draw", "scene_part_screen_unowned", "scene_part_screen_screen_effect"],
];

static COUNTS: [[AtomicU64; 4]; 4] = [const { [const { AtomicU64::new(0) }; 4] }; 4];

fn kind_index(kind: PartKind) -> usize {
    KINDS.iter().position(|&k| k == kind).expect("a part kind")
}

fn owner_index(owner: Owner) -> usize {
    OWNERS.iter().position(|&o| o == owner).expect("an owner")
}

/// Counts the scene's part events by kind and owner; returns this scene's
/// totals as `[guest datum, no retail draw, unowned, screen effect]`.
pub fn account(scene: &FrameScene) -> [u64; 4] {
    let mut totals = [0u64; 4];
    for event in &scene.part_events {
        // A decal or a light part is a place the engine made an effect at:
        // the water's ripples read it (`water::ripple::note_contact`).
        if matches!(event.kind, PartKind::Decal | PartKind::Light) {
            crate::water::ripple::note_contact(crate::water::ripple::Contact { position: event.position, scale: event.scale });
        }
        let o = owner_index(owner(event));
        totals[o] += 1;
        COUNTS[kind_index(event.kind)][o].fetch_add(1, Ordering::Relaxed);
    }
    totals
}

/// The part event counts, by name, for `render.scene`.
pub fn counters() -> impl Iterator<Item = (&'static str, u64)> {
    (0..4).flat_map(|k| (0..4).map(move |o| (NAMES[k][o], COUNTS[k][o].load(Ordering::Relaxed))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: PartKind, guest_made: bool) -> PartEvent {
        PartEvent {
            seq: 1,
            tick: 0,
            kind,
            tag: 0xe100_0001,
            effect: 0xe000_0001,
            position: [0.0; 3],
            direction: [0.0, 0.0, 1.0],
            scale: 1.0,
            guest_made,
        }
    }

    #[test]
    fn each_kind_has_its_owner() {
        assert_eq!(owner(&event(PartKind::Decal, true)), Owner::GuestDatum);
        assert_eq!(owner(&event(PartKind::Light, true)), Owner::GuestDatum);
        assert_eq!(owner(&event(PartKind::Flare, false)), Owner::NoRetailDraw);
        assert_eq!(owner(&event(PartKind::Decal, false)), Owner::Unowned);
        assert_eq!(owner(&event(PartKind::Light, false)), Owner::Unowned);
        assert_eq!(owner(&event(PartKind::Flare, true)), Owner::Unowned);
        assert_eq!(owner(&event(PartKind::Screen, false)), Owner::ScreenEffect);
        assert_eq!(owner(&event(PartKind::Screen, true)), Owner::Unowned);
    }

    #[test]
    fn names_follow_kind_and_owner() {
        assert_eq!(NAMES[kind_index(PartKind::Light)][owner_index(Owner::Unowned)], "scene_part_light_unowned");
        assert_eq!(counters().count(), 16);
    }
}
