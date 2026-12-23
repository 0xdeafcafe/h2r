//! The sound lookup over the tags, the gestalt and the bitmap a probe host holds.

use std::collections::BTreeMap;

use sim_objects::ObjectRecord;

use super::*;
use crate::dialogue::test_support::{GuestBytes, with_engine_mode};
use crate::entry::{Args, Ret};
use crate::store::Ai;
use crate::x::{Host, HostFuture, Stores};

/// The tag index, and the tag handles in it: the unit's `udlg`, two sounds and the sound classes.
const TAGS: u32 = 0x0060_0000;
const UDLG: u32 = 0xe1a0_0003;
const SOUND_A: u32 = 0xe1a0_0004;
const SOUND_B: u32 = 0xe1a0_0005;
const CLASSES: u32 = 0xe1a0_0006;
/// Their definitions, and the `udlg`'s block.
const UDLG_DEF: u32 = 0x0061_0000;
const UDLG_ELEMENTS: u32 = 0x0061_1000;
const SOUND_A_DEF: u32 = 0x0062_0000;
const SOUND_B_DEF: u32 = 0x0062_1000;
const CLASSES_DEF: u32 = 0x0063_0000;
const CLASS_ROWS: u32 = 0x0063_1000;
/// The globals tag and its sound globals element, the gestalt and its ranges, and the bitmap.
const GLOBAL_TAG: u32 = 0x0064_0000;
const SOUND_GLOBALS: u32 = 0x0064_1000;
const GESTALT_AT: u32 = 0x0065_0000;
const RANGES: u32 = 0x0065_1000;
const BITS: u32 = 0x0066_0000;
/// The unit's body offset of its `udlg` block.
const UDLG_AT: usize = 0x380;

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

impl World {
    fn new() -> Self {
        World::from_parts(Ai::new(), Probe::default())
    }

    /// A biped whose `udlg` is `udlg`.
    fn unit(&mut self, udlg: u32) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0x342..0x344].copy_from_slice(&(UDLG_AT as u16).to_le_bytes());
        body[UDLG_AT..UDLG_AT + 4].copy_from_slice(&udlg.to_le_bytes());
        let record = ObjectRecord { kind: 0, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn tag(&mut self, handle: u32, def: u32) {
        self.probe.put32(TAGS + (handle & 0xffff) * 16 + 8, def);
    }

    /// The `udlg` with `sounds` its vocalizations' sounds; both sounds deterministic, of class 1 (a
    /// class the bitmap keeps), in the range 2, whose first flag index is `first` and whose count is
    /// `count`, with the sound globals present.
    fn tables(&mut self, sounds: &[u32], first: u16, count: i16) {
        self.probe.put32(crate::dialogue::TAG_INDEX, TAGS);
        self.tag(UDLG, UDLG_DEF);
        self.probe.put32(UDLG_DEF + UDLG_COUNT, sounds.len() as u32);
        self.probe.put32(UDLG_DEF + UDLG_BLOCK, UDLG_ELEMENTS);
        for (i, s) in sounds.iter().enumerate() {
            self.probe.put32(UDLG_ELEMENTS + i as u32 * UDLG_ELEMENT_BYTES + UDLG_SOUND, *s);
        }
        for (sound, def) in [(SOUND_A, SOUND_A_DEF), (SOUND_B, SOUND_B_DEF)] {
            self.tag(sound, def);
            self.probe.write_bytes(def + SOUND_CLASS, &[1]);
            self.probe.put16(def + SOUND_PITCH_RANGE, 2);
            self.probe.write_bytes(def + SOUND_DETERMINISTIC, &[1]);
        }
        self.probe.put32(GESTALT, GESTALT_AT);
        self.probe.put32(GESTALT_AT + GESTALT_PITCH_RANGES, RANGES);
        self.probe.put16(RANGES + 2 * PITCH_RANGE_BYTES + RANGE_FIRST_FLAG, first);
        self.probe.put16(RANGES + 2 * PITCH_RANGE_BYTES + RANGE_COUNT, count as u16);
        self.probe.put32(GLOBALS, GLOBAL_TAG);
        self.probe.put32(GLOBAL_TAG + GLOBALS_SOUND_COUNT, 1);
        self.probe.put32(GLOBAL_TAG + GLOBALS_SOUND_ADDRESS, SOUND_GLOBALS);
        self.probe.put32(SOUND_GLOBALS + SOUND_GLOBALS_CLASSES, CLASSES);
        self.tag(CLASSES, CLASSES_DEF);
        self.probe.put32(CLASSES_DEF + CLASSES_BLOCK, CLASS_ROWS);
        self.probe.write_bytes(CLASS_ROWS + CLASS_BYTES + CLASS_FLAGS, &[CLASS_DETERMINISTIC]);
        self.probe.put32(BITMAP, BITS);
    }

    /// Sets the bitmap's bit `bit`.
    fn set_bit(&mut self, bit: u32) {
        let at = BITS + (bit >> 5) * 4;
        let word = self.probe.get32(at);
        self.probe.put32(at, word | 1 << (bit & 31));
    }

    fn delayed(&mut self, sound: u32) -> bool {
        with_engine_mode!(*self, 0, cx, game_sound_deterministic_sound_delayed(&mut cx, sound))
    }

    fn can(&mut self, unit: u32, index: i16) -> (bool, u32) {
        with_engine_mode!(*self, 0, cx, unit_can_vocalize(&mut cx, unit, index))
    }
}

#[test]
fn ceiling_log2_counts_the_bits_of_the_highest_index_and_at_least_one() {
    let table = [(0, 1), (1, 1), (2, 1), (3, 2), (4, 2), (5, 3), (8, 3), (9, 4), (0x8000_0000, 31)];
    for (count, bits) in table {
        assert_eq!(ceiling_log2(count), bits, "count {count:#x}");
    }
    // A negative count, sign extended, is a count of 2^32 - 1.
    assert_eq!(ceiling_log2(-1i32 as u32), 32);
}

#[test]
fn a_sound_is_delayed_by_the_five_bits_from_its_first() {
    // The first index 10, the count 3 and its 2 bits: the bits 15 to 19.
    for (bit, delayed) in [(14, false), (15, true), (19, true), (20, false)] {
        let mut w = World::new();
        w.tables(&[SOUND_A], 10, 3);
        w.set_bit(bit);
        assert_eq!(w.delayed(SOUND_A), delayed, "bit {bit}");
    }
}

#[test]
fn the_five_bits_run_on_into_the_next_word() {
    // The first index 25: the bits 30 to 34, the last three in the bitmap's second word.
    let mut w = World::new();
    w.tables(&[SOUND_A], 25, 3);
    w.set_bit(34);
    assert!(w.delayed(SOUND_A));
}

#[test]
fn a_sound_the_bitmap_does_not_keep_is_never_delayed() {
    let mut w = World::new();
    w.tables(&[SOUND_A], 10, 3);
    w.set_bit(15);
    assert!(w.delayed(SOUND_A));
    assert!(!w.delayed(NONE), "no sound");

    // A range with no first flag index.
    w.probe.put16(RANGES + 2 * PITCH_RANGE_BYTES + RANGE_FIRST_FLAG, 0xffff);
    assert!(!w.delayed(SOUND_A));
    w.probe.put16(RANGES + 2 * PITCH_RANGE_BYTES + RANGE_FIRST_FLAG, 10);

    // A class the bitmap does not keep.
    w.probe.write_bytes(CLASS_ROWS + CLASS_BYTES + CLASS_FLAGS, &[!CLASS_DETERMINISTIC]);
    assert!(!w.delayed(SOUND_A));
    w.probe.write_bytes(CLASS_ROWS + CLASS_BYTES + CLASS_FLAGS, &[CLASS_DETERMINISTIC]);

    // A sound not marked deterministic.
    w.probe.write_bytes(SOUND_A_DEF + SOUND_DETERMINISTIC, &[2]);
    assert!(!w.delayed(SOUND_A));
}

#[test]
fn with_no_sound_globals_the_classes_tag_is_read_from_address_4() {
    let mut w = World::new();
    w.tables(&[SOUND_A], 10, 3);
    w.set_bit(15);
    w.probe.put32(GLOBAL_TAG + GLOBALS_SOUND_COUNT, 0);
    assert!(!w.delayed(SOUND_A), "address 4 names no tag yet");
    w.probe.put32(SOUND_GLOBALS_CLASSES, CLASSES);
    assert!(w.delayed(SOUND_A));
}

#[test]
fn a_unit_can_say_the_sounds_of_its_dialogue_that_are_not_delayed() {
    let mut w = World::new();
    w.tables(&[SOUND_A, SOUND_B], 10, 3);
    let unit = w.unit(UDLG);
    let silent = w.unit(NONE);
    assert_eq!(w.can(unit, 0), (true, SOUND_A));
    assert_eq!(w.can(unit, 1), (true, SOUND_B));
    assert_eq!(w.can(unit, 2), (false, NONE), "past the block");
    assert_eq!(w.can(unit, -1), (false, NONE), "a negative index");
    assert_eq!(w.can(silent, 0), (false, NONE), "no dialogue");

    // A delayed sound is still the found one.
    w.set_bit(17);
    assert_eq!(w.can(unit, 0), (false, SOUND_A));

    // A vocalization with no sound.
    w.probe.put32(UDLG_ELEMENTS + UDLG_ELEMENT_BYTES + UDLG_SOUND, NONE);
    assert_eq!(w.can(unit, 1), (false, NONE));
    assert!(w.probe.calls.is_empty(), "the lookup calls no guest function");
}
