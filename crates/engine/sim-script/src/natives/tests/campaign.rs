//! The campaign builtin bodies (`natives::campaign`) over the mock host.
//! The custom animation starts are checked against the guest's memory in
//! `engine::hs_runtime::host::campaign`, where the leaf they call lives.
use super::*;
use crate::natives::campaign::{CampaignHost, TRAINING_FLASHLIGHT, TRAINING_STEALTH};

/// What the campaign blocks hold, and what the bodies wrote to them.
#[derive(Default)]
pub(super) struct State {
    local: [u32; 4],
    profiles: BTreeMap<u32, i16>,
    training: Vec<(i16, u8)>,
    pitch: u32,
    threshold: u32,
    /// The flocks by name, and the (flock, on) writes.
    flocks: Vec<(u32, u32)>,
    running: Vec<(u32, bool)>,
    animations: Vec<(Vec<u32>, u32, u32, u8)>,
    animating: Option<u32>,
    seated: bool,
    seat_asked: Vec<(u32, u32, u32)>,
}

impl CampaignHost for Mock {
    fn animate_list(&mut self, objects: Vec<u32>, graph: u32, name: u32, boolean: u8) -> HostResult<bool> {
        self.campaign.animations.push((objects, graph, name, boolean));
        Ok(false)
    }
    fn local_players(&mut self) -> HostResult<[u32; 4]> {
        Ok(self.campaign.local)
    }
    fn player_profile(&mut self, player: u32) -> HostResult<i16> {
        Ok(self.campaign.profiles.get(&player).copied().unwrap_or(-1))
    }
    fn profile_training_or(&mut self, profile: i16, bits: u8) -> HostResult<()> {
        self.campaign.training.push((profile, bits));
        Ok(())
    }
    fn player0_look_pitch(&mut self) -> HostResult<u32> {
        Ok(self.campaign.pitch)
    }
    fn look_threshold(&mut self) -> HostResult<u32> {
        Ok(self.campaign.threshold)
    }
    fn find_flock(&mut self, name: u32) -> HostResult<u32> {
        Ok(self.campaign.flocks.iter().find(|f| f.0 == name).map_or(NONE, |f| f.1))
    }
    fn set_flock_running(&mut self, flock: u32, on: bool) -> HostResult<()> {
        self.campaign.running.push((flock, on));
        Ok(())
    }
    fn custom_animation_playing(&mut self, unit: u32) -> HostResult<bool> {
        Ok(self.campaign.animating == Some(unit))
    }
    fn unit_in_vehicle_seat(&mut self, name: u32, unit: u32, vehicle: u32) -> HostResult<bool> {
        self.campaign.seat_asked.push((name, unit, vehicle));
        Ok(self.campaign.seated)
    }
}

#[test]
fn custom_animation_list_preserves_order_and_forwards_the_result() {
    let mut m = Mock::default();
    m.lists.insert(7, vec![9, 2, 9]);
    assert_eq!(call(&mut m, 0x002a_36e0, &[NONE, NONE, 3, 0]), 1);
    assert_eq!(call(&mut m, 0x002a_36e0, &[7, 4, 3, 0x101]), 0);
    assert_eq!(m.campaign.animations, [(vec![9, 2, 9], 4, 3, 1)]);
}

#[test]
fn training_activation_walks_the_local_players_that_have_a_profile() {
    let mut m = Mock::default();
    m.campaign.local = [NONE, 7, NONE, 9];
    m.campaign.profiles.insert(7, 3);
    // Player 9 has no profile (-1): skipped. Slots holding none are not asked.
    call(&mut m, 0x002a_a890, &[]);
    call(&mut m, 0x002a_a8d0, &[]);
    assert_eq!(m.campaign.training, [(3, TRAINING_FLASHLIGHT), (3, TRAINING_STEALTH)]);
    assert_eq!((TRAINING_FLASHLIGHT, TRAINING_STEALTH), (1, 4));
}

#[test]
fn looking_up_is_the_pitch_at_the_threshold_and_down_is_its_negation() {
    let mut m = Mock::default();
    m.campaign.threshold = 0.5f32.to_bits();
    for (pitch, up, down) in [
        (0.5f32, 1, 0),
        (0.75, 1, 0),
        (0.25, 0, 0),
        (-0.5, 0, 1),
        (-0.25, 0, 0),
        (f32::NAN, 0, 0),
    ] {
        m.campaign.pitch = pitch.to_bits();
        assert_eq!(call(&mut m, 0x002a_9400, &[]), up, "up at {pitch}");
        assert_eq!(call(&mut m, 0x002a_9430, &[]), down, "down at {pitch}");
    }
    // A zero pitch (no player) passes a threshold of zero or less, in both
    // directions.
    m.campaign.pitch = 0;
    m.campaign.threshold = 0;
    assert_eq!((call(&mut m, 0x002a_9400, &[]), call(&mut m, 0x002a_9430, &[])), (1, 1));
    m.campaign.threshold = (-0.5f32).to_bits();
    assert_eq!((call(&mut m, 0x002a_9400, &[]), call(&mut m, 0x002a_9430, &[])), (1, 1));
}

#[test]
fn flocks_start_and_stop_answer_whether_one_was_found() {
    let mut m = Mock::default();
    m.campaign.flocks = vec![(0x10, 0x8000_0001)];
    assert_eq!(call(&mut m, 0x002a_6200, &[0x10]), 1);
    assert_eq!(call(&mut m, 0x002a_6270, &[0x10]), 1);
    assert_eq!(call(&mut m, 0x002a_6200, &[0x11]), 0);
    assert_eq!(call(&mut m, 0x002a_6270, &[0x11]), 0);
    assert_eq!(m.campaign.running, [(0x8000_0001, true), (0x8000_0001, false)], "a miss writes nothing");
}

#[test]
fn custom_animation_predicate_queries_the_supplied_unit_on_each_call() {
    let mut m = Mock::default();
    let unit = 0x8000_0004;
    m.campaign.animating = Some(unit);
    assert_eq!(call(&mut m, 0x002a_37a0, &[unit]), 1);
    assert_eq!(call(&mut m, 0x002a_37a0, &[unit + 1]), 0);
    m.campaign.animating = None;
    assert_eq!(call(&mut m, 0x002a_37a0, &[unit]), 0);
}

#[test]
fn vehicle_test_seat_asks_with_the_unit_the_name_and_the_vehicle_in_order() {
    let mut m = Mock::default();
    // The cells are (vehicle, seat name, unit).
    m.campaign.seated = true;
    assert_eq!(call(&mut m, 0x002a_3db0, &[0x8000_0003, 0x20, 0x8000_0004]), 1);
    m.campaign.seated = false;
    assert_eq!(call(&mut m, 0x002a_3db0, &[0x8000_0003, u32::MAX, 0x8000_0004]), 0);
    assert_eq!(
        m.campaign.seat_asked,
        [(0x20, 0x8000_0004, 0x8000_0003), (u32::MAX, 0x8000_0004, 0x8000_0003)]
    );
}
