//! `20d8c0` over speakers, patterns and vocalizations a probe host holds, in an engine mode that
//! asks the guest nothing.

use std::collections::BTreeMap;

use sim_objects::ObjectRecord;
use sim_world::Rng;

use super::*;
use crate::dialogue::test_support::{GuestBytes, with_engine_mode};
use crate::entry::{Args, Ret};
use crate::records::Actor;
use crate::store::Ai;
use crate::x::{Host, HostFuture, Stores};

/// The tag index and the speaker's `udlg`, its definition and its block of two sounds.
const TAGS: u32 = 0x0060_0000;
const UDLG: u32 = 0xe1a0_0003;
const UDLG_DEF: u32 = 0x0061_0000;
const UDLG_ELEMENTS: u32 = 0x0061_1000;
const SOUNDS: [u32; 2] = [0xe1a0_0004, 0xe1a0_0005];
/// The pattern's vocalizations block, its two elements, and the pattern.
const BLOCK: u32 = 0x0070_0000;
const ELEMENTS: u32 = 0x0070_1000;
const PATTERN: u32 = 0x0071_0000;
/// The unit's body offset of its `udlg` block.
const UDLG_AT: usize = 0x380;
/// The dialogue globals' address in the guest.
const GUEST_GLOBALS: u32 = 0x0090_0000;

#[derive(Default)]
struct Probe {
    calls: Vec<u32>,
    mem: BTreeMap<u32, u8>,
}

impl GuestBytes for Probe {
    fn bytes(&mut self) -> &mut BTreeMap<u32, u8> {
        &mut self.mem
    }
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push(addr);
        Box::pin(async move { Ret::eax(0) })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        self.read_bytes(addr, out);
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        self.write_bytes(addr, bytes);
    }
}

type World = crate::dialogue::test_support::World<Probe>;

/// What a call returns: the vocalization, the found sound and the weight.
type Answer = (u16, u32, f32);

impl World {
    /// The tables of a speaker that can say both links of a two-link chain (0, then 1) of the
    /// pattern's vocalization 0, with no skip chance, and no AI globals (the queue weight is 1).
    fn new() -> Self {
        let mut w = World::from_parts(Ai::new(), Probe::default());
        let p = &mut w.probe;
        p.put32(crate::dialogue::TAG_INDEX, TAGS);
        p.put32(TAGS + (UDLG & 0xffff) * 16 + 8, UDLG_DEF);
        p.put32(UDLG_DEF + 0xc, 2);
        p.put32(UDLG_DEF + 0x10, UDLG_ELEMENTS);
        for (i, s) in SOUNDS.iter().enumerate() {
            p.put32(UDLG_ELEMENTS + i as u32 * 16 + 0xc, *s);
        }
        p.put32(BLOCK, 2);
        p.put32(BLOCK + BLOCK_ADDRESS, ELEMENTS);
        p.put16(ELEMENTS + vocalization::NEXT, 1);
        p.put16(ELEMENTS + VOCALIZATION_BYTES + vocalization::NEXT, 0xffff);
        p.put16(PATTERN + pattern::VOCALIZATION, 0);
        w
    }

    /// A biped of team 1 (the player's) with the `udlg`, `actor` its actor and `player` its player.
    fn speaker(&mut self, actor: u32, player: u32) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0x12c..0x130].copy_from_slice(&actor.to_le_bytes());
        body[0x138..0x13a].copy_from_slice(&1u16.to_le_bytes());
        body[0x13c..0x140].copy_from_slice(&player.to_le_bytes());
        body[0x342..0x344].copy_from_slice(&(UDLG_AT as u16).to_le_bytes());
        body[UDLG_AT..UDLG_AT + 4].copy_from_slice(&UDLG.to_le_bytes());
        let record = ObjectRecord { kind: 0, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    /// Side 0's tick from which it may say vocalization `index` again.
    fn said_again_at(&mut self, index: usize, tick: i32) {
        self.ai.dialogue.bytes[index * 4..index * 4 + 4].copy_from_slice(&tick.to_le_bytes());
    }

    fn vocalize(&mut self, speaker: u32) -> Answer {
        with_engine_mode!(*self, 0, cx, {
            let mut s = SpeakerSearch::default();
            let v = dialogue_unit_can_vocalize(&mut cx, NONE, BLOCK, PATTERN, speaker, NONE, NONE, &mut s).await;
            (v, s.found, s.weight)
        })
    }

    /// Whether the call drew from the stream: its next word is the fresh stream's second.
    fn drew(&mut self) -> bool {
        let mut fresh = Rng::new(1);
        let first = fresh.next_u32();
        let next = self.rng.next_u32();
        assert!(next == first || next == fresh.next_u32(), "one draw at most");
        next != first
    }
}

#[test]
fn a_speaker_with_no_actor_says_the_first_link_at_the_weight_of_one_with_allies() {
    let mut w = World::new();
    let unit = w.speaker(NONE, NONE);
    // Team 1 stands with the player's, so the speaker has allies the pattern does not ask for.
    assert_eq!(w.vocalize(unit), (0, SOUNDS[0], LOWER));
    assert!(w.drew(), "the skip chance draws once");
    assert!(w.probe.calls.is_empty(), "nothing asks the guest");
}

#[test]
fn a_link_the_side_said_too_lately_passes_to_the_next_at_a_lower_weight() {
    let mut w = World::new();
    let unit = w.speaker(NONE, NONE);
    // The tick is 100; side 0 may say the vocalization 0 again from 101.
    w.said_again_at(0, 101);
    assert_eq!(w.vocalize(unit), (1, SOUNDS[1], LOWER * LATER_LINK));

    // With both links held back, the walk ends at the chain's end with nothing.
    let mut w = World::new();
    let unit = w.speaker(NONE, NONE);
    w.said_again_at(0, 101);
    w.said_again_at(1, 101);
    assert_eq!(w.vocalize(unit), (0xffff, NONE, 0.0));

    // From the tick itself it may.
    let mut w = World::new();
    let unit = w.speaker(NONE, NONE);
    w.said_again_at(0, 100);
    assert_eq!(w.vocalize(unit), (0, SOUNDS[0], LOWER));
}

#[test]
fn a_player_says_nothing_and_draws_nothing() {
    let mut w = World::new();
    let unit = w.speaker(NONE, 0);
    assert_eq!(w.vocalize(unit), (0xffff, NONE, 0.0));
    assert!(!w.drew());
}

#[test]
fn a_speaker_with_no_actor_holds_only_the_open_attitude() {
    let mut w = World::new();
    let unit = w.speaker(NONE, NONE);
    w.probe.put16(PATTERN + pattern::ATTITUDE, 3);
    assert_eq!(w.vocalize(unit), (0xffff, NONE, 0.0), "rejected: the vocalization is dropped");
    assert!(!w.drew());
}

#[test]
fn a_speaker_with_no_actor_fails_the_gates_that_ask_for_one_but_keeps_the_vocalization() {
    for flag in [PatternFlags::SEARCHING, PatternFlags::ORDERS] {
        let mut w = World::new();
        let unit = w.speaker(NONE, NONE);
        w.probe.put16(PATTERN + pattern::FLAGS, flag);
        assert_eq!(w.vocalize(unit), (0, NONE, 0.0), "flag {flag:#x}");
        assert!(!w.drew());
    }
    // A pattern that asks for allies the speaker has passes; the prop gates skip a speaker with no actor.
    for flag in [PatternFlags::WITH_ALLIES, PatternFlags::PROP_OF_SUBJECT, PatternFlags::PROP_OF_CAUSE] {
        let mut w = World::new();
        let unit = w.speaker(NONE, NONE);
        w.probe.put16(PATTERN + pattern::FLAGS, flag);
        let weight = if flag == PatternFlags::WITH_ALLIES { START } else { LOWER };
        assert_eq!(w.vocalize(unit), (0, SOUNDS[0], weight), "flag {flag:#x}");
    }
}

#[test]
fn an_engaged_actor_keeps_the_vocalization_and_says_nothing() {
    let mut w = World::new();
    let h = w.ai.actors.alloc(Actor::default()).expect("room");
    w.ai.actors.get_mut(h).expect("live").set_o223(1);
    let unit = w.speaker(h.raw(), NONE);
    assert_eq!(w.vocalize(unit), (0, NONE, 0.0));
    assert!(!w.drew());
}

#[test]
fn a_vocalization_outside_the_block_is_none() {
    let mut w = World::new();
    let unit = w.speaker(NONE, NONE);
    for index in [2u16, 0xffff] {
        w.probe.put16(PATTERN + pattern::VOCALIZATION, index);
        assert_eq!(w.vocalize(unit), (0xffff, NONE, 0.0), "index {index:#x}");
    }
}

#[test]
fn the_ticks_outside_the_store_are_read_from_the_guest() {
    let mut w = World::new();
    w.probe.put32(DIALOGUE_GLOBALS, GUEST_GLOBALS);
    w.said_again_at(3, 7);
    // Side 1's word 0 lies at the entry's size into the store.
    let side_1 = DialogueGlobals::ENTRY;
    w.ai.dialogue.bytes[side_1..side_1 + 4].copy_from_slice(&11i32.to_le_bytes());
    // A negative index reads before the globals; one past the second side reads after them.
    w.probe.put32(GUEST_GLOBALS.wrapping_sub(4), 21);
    let past = 2 * DialogueGlobals::ENTRY as u32;
    w.probe.put32(GUEST_GLOBALS + past, 31);
    let ticks = with_engine_mode!(w, 0, cx, {
        [next_said(&mut cx, 0, 3), next_said(&mut cx, 1, 0), next_said(&mut cx, 0, -1), next_said(&mut cx, 1, (DialogueGlobals::ENTRY / 4) as i16)]
    });
    assert_eq!(ticks, [7, 11, 21, 31]);
    // The lowest index reaches below the globals without overflowing.
    w.probe.put32(GUEST_GLOBALS.wrapping_sub(0x2_0000), 41);
    assert_eq!(with_engine_mode!(w, 0, cx, next_said(&mut cx, 0, i16::MIN)), 41);
}
